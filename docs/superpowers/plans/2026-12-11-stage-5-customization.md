# Stage 5: Customization Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let the user change how boards are arranged (one row, rows, stacked; card width and height) and how the app looks and where it keeps data (theme, accent, text size, animations, data folder).

**Architecture:** Board layout already lives in `board.json` (`Layout { mode, per_row, card_width, card_height }`) and changes through the undoable `Op::SetLayout`. This stage adds the Layout menu and renders the `Wrap` and `Stack` modes. App-wide preferences move to a fixed prefs folder (`%USERPROFILE%\Kanban`), which can now point at a different data folder. The colours and text sizes, today the `MIDNIGHT` constant and literal `.size(N)` calls, become runtime lookups so a theme or text-size change applies at once.

**Tech Stack:** Rust, iced =0.14.0, rfd 0.18 (folder dialog), kanban-core.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md` (§5.1 tokens, §5.2 motion, §6.2 folder layout, §6.4 synced folders, §7 Layout per board and Preferences, §10 stage 5).

## Global Constraints

- Themes shipped: **Midnight, Nord, Forest, Ember**, all dark, plus an accent override. Token values (bg, side, panel, card, line, accent):
  - Midnight `#0f1117 #0b0d12 #151925 #1e2333 #262c40 #7c6cf6`
  - Nord `#2e3440 #272c36 #353c4a #434c5e #4c566a #5e81ac`
  - Forest `#0e1411 #0a0f0c #142019 #1c2b22 #2a3d31 #10b981`
  - Ember `#14100e #0e0b09 #1d1714 #2a211c #3b2f28 #ea580c`
  - text `#e6e8ee` and muted `#6b7186` in every theme.
- Text size choices: **12 (Small), 13 (Normal, default), 15 (Large)**.
- Layout: arrangement **One row / Rows (2–6 columns per row) / Stacked**; card width **Narrow, Normal, Wide, Extra wide (220/276/360/460 px)**; card height **Compact, Comfortable, Tall**. Swimlanes always use the one-row arrangement.
- Synced folders (OneDrive, Dropbox) and network drives aren't supported as the data folder; choosing one shows a warning (the user may still go ahead).
- Preferences are not stored in the data folder. Ruling (spec §6.2 says `%APPDATA%`): they live in `%USERPROFILE%\Kanban\prefs.json`, because processes started by the Store-packaged Claude app see a private copy of `%APPDATA%` (the reason for commit 78fb414). That file is already where prefs are today, so nothing moves for existing users.
- Sounds and notifications in Preferences are stage 7; not here.
- Rust + iced =0.14.0, no new dependencies.

## Review Focus

1. **The saved data folder is gone** (USB drive unplugged, folder deleted or renamed). The app must still start, on the default folder, and say so. It must not crash or quietly create an empty board at the old path. → Task 4 test `missing_data_folder_falls_back_with_notice`.
2. **A `prefs.json` from before this stage** (no theme, accent, text size or data folder fields). It must load with the defaults, keep Claude's access settings, and not be treated as corrupt. → Task 1 test `old_prefs_load_with_defaults`.
3. **Choosing a folder that can't be written** (read-only, a system folder) or the folder already in use. The first is refused with a message and the prefs stay unchanged; the second does nothing. → Task 4 tests `unwritable_folder_is_refused`, `choosing_current_folder_is_a_no_op`.
4. **Dragging in the Stacked grid**, where cards flow left to right and wrap. A drop must land at the slot under the pointer (decided by the horizontal half of the card), including while a filter hides some cards. → Task 6 test `stacked_drop_uses_horizontal_half`.
5. **A hand-edited or old `board.json` with `per_row` outside 2–6**, or Rows with fewer columns than `per_row`. No panic, the value is clamped, and the last row is partial. → Task 5 test `per_row_out_of_range_is_clamped`.

---

### Task 1: Prefs location and new fields

**Files:**
- Modify: `crates/kanban/src/prefs.rs`, `crates/kanban/src/paths.rs`, `crates/kanban/src/app/mod.rs` (`App::open`, test helper), `crates/kanban/src/mcp/mod.rs` (`Server::new`, `run`)

**Interfaces:**
- Produces:
  - `prefs::ThemeName { Midnight, Nord, Forest, Ember }` (serde lowercase, default Midnight).
  - `Prefs` gains `#[serde(default)]` fields: `theme: ThemeName`, `accent: Option<String>` (a hex colour as `#rrggbb`; `None` = the theme's own), `text_size: u8` (default 13), `data_folder: Option<PathBuf>`.
  - `paths::prefs_dir() -> PathBuf`: `KANBAN_DATA_DIR` if set (keeps tests and scratch runs isolated), else `%USERPROFILE%\Kanban`.
  - `paths::resolve_data_dir(env: Option<OsString>, prefs_dir: &Path) -> (PathBuf, Option<PathBuf>)`: the env value if set; else the prefs' `data_folder` if it exists; else `prefs_dir`. The second value is the saved folder that was missing (for the start-up notice in Task 4).
  - `paths::data_dir() -> PathBuf` = `resolve_data_dir(env::var_os("KANBAN_DATA_DIR"), &prefs_dir()).0` (used by `kanban mcp`).
  - `App::open(data: PathBuf, prefs_dir: PathBuf)`; `App.prefs_dir: PathBuf`. Prefs are read and written there, never in the data folder. `main` calls it with `resolve_data_dir(..)`'s folder and `prefs_dir()`.
  - `mcp::Server::new(data: PathBuf, prefs_dir: PathBuf)`. Claude's access settings are read from `prefs_dir`.

- [ ] **Step 1: Failing tests**
  - `old_prefs_load_with_defaults`: write `{"recent_colors":[],"animations":true,"mcp":{"level":"read_only","hidden_boards":["b1"]}}`, then `Prefs::load` gives `theme == Midnight`, `accent == None`, `text_size == 13`, `data_folder == None`, and keeps `mcp.hidden_boards == ["b1"]`.
  - `data_dir_follows_prefs`: `resolve_data_dir(Some(x), p).0 == x`; with no env, a saved existing `data_folder` wins; with none saved, the result is `(p, None)`; with a saved folder that doesn't exist, the result is `(p, Some(that folder))`.
  - `mcp_reads_access_from_prefs_dir`: a `Server::new(data, prefs)` with two different temp dirs and `level: read_only` saved in `prefs` lists no write tools.
- [ ] **Step 2: Run** `cargo test -p kanban prefs data_dir mcp_reads`. Expected: FAIL (fields and fns missing).
- [ ] **Step 3: Implement.** `data_dir()` calls `resolve_data_dir(env::var_os("KANBAN_DATA_DIR"), &prefs_dir())`. Every existing `Prefs::load/save(dir)` caller now passes `app.prefs_dir` (connect.rs, mod.rs). The test helper `test_app()` passes the same temp dir for both.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat: prefs folder separate from the data folder, new preference fields`

### Task 2: Runtime theme tokens and text size

**Files:**
- Modify: `crates/kanban/src/theme.rs`, every file that uses `MIDNIGHT` or a literal text `.size(N)` (`app/*.rs`, `widgets/*.rs`), `crates/kanban/src/main.rs` (`.theme(..)`)

**Interfaces:**
- Consumes: Task 1 `ThemeName`, `Prefs.accent`, `Prefs.text_size`.
- Produces:
  - `theme::THEMES: [(ThemeName, Tokens); 4]` with the Global Constraints values.
  - `theme::apply(theme: ThemeName, accent: Option<Color>, text_size: u8)` sets the active tokens and text scale.
  - `theme::t() -> Tokens`, the active tokens (`Tokens: Copy`).
  - `theme::ts(base: f32) -> f32`, which returns `base * text_size / 13`.
  - `app_theme()` builds the iced palette from `t()`.
  - `MIDNIGHT` stays as the first `THEMES` entry, for tests only.
- Ruling: the active tokens are a process-wide `RwLock` (or atomic) in `theme.rs`. Style functions run at draw time with no app reference, so a global is the smallest way to make a switch apply everywhere at once. The cost: tests that call `apply` must reset to Midnight.

- [ ] **Step 1: Failing tests** (theme.rs):
  - `apply_switches_tokens`: `apply(Nord, None, 13)` gives `t().bg == rgb(0x2e3440)` and `t().accent == rgb(0x5e81ac)`; `apply(Nord, Some(red), 13)` gives `t().accent == red` and `t().bg` unchanged. Reset with `apply(Midnight, None, 13)`.
  - `text_scale`: `apply(Midnight, None, 15)` gives `ts(13.0) == 15.0` and `ts(26.0) == 30.0`; at 12, `ts(13.0) == 12.0`.
  - Both tests share one `#[test]` (or a mutex), because the state is global.
- [ ] **Step 2: Run** `cargo test -p kanban theme`. Expected: FAIL.
- [ ] **Step 3: Implement.**
  - Replace `MIDNIGHT.` with `t().` across the crate, and `.size(N)` / `.size(N.0)` on text and text inputs with `.size(ts(N.0))`. Icons keep their fixed size.
  - `App::open` calls `theme::apply` from the loaded prefs. `main.rs` passes `|_| theme::app_theme()`, so iced's palette follows too.
- [ ] **Step 4: Run** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS, clean.
- [ ] **Step 5: Commit** `feat: switchable theme tokens and text size`

### Task 3: Preferences window

**Files:**
- Create: `crates/kanban/src/app/preferences.rs`
- Modify: `crates/kanban/src/app/mod.rs` (`Modal::Preferences`, `Message::Prefs(preferences::Msg)`, `ColorTarget::Accent`), `crates/kanban/src/app/sidebar.rs` (a "Preferences" button beside Connect Claude)

**Interfaces:**
- Consumes: Task 2 `theme::apply`, `THEMES`; the existing colour picker (`Modal::ColorPicker { target: ColorTarget::Accent, .. }`).
- Produces: `preferences::Msg { Theme(ThemeName), Accent(Option<String>), PickAccent, TextSize(u8), Animations(bool), ChangeFolder, FolderChosen(Option<PathBuf>), ConfirmFolder, ResetFolder, CancelFolder }`. Each one saves `prefs.json` at once and re-applies the theme; there's no OK button.

Rules:
- Theme: four cards, each showing its bg, panel, card and accent colours. Accent: a "Theme default" swatch, the quick palette, and "Custom…" which opens the colour picker. Text size: Small / Normal / Large. Animations: a toggle that also sets `app.anims.enabled`.
- The data folder row shows the current path, a "Change…" button and "Use default"; the switching itself is Task 4.

- [ ] **Step 1: Failing tests:** `theme_choice_saves_and_applies` (saved prefs and `theme::t()` both change); `accent_default_clears_override`; `text_size_saves_and_scales`; `animations_toggle_reaches_anims`; `custom_accent_from_picker_saves_hex`.
- [ ] **Step 2: Run** `cargo test -p kanban preferences`. Expected: FAIL.
- [ ] **Step 3: Implement.** If saving fails, show an error toast and leave what's on screen as it is.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): preferences window`

### Task 4: Choosing the data folder

**Files:**
- Modify: `crates/kanban/src/app/preferences.rs`, `crates/kanban/src/paths.rs`, `crates/kanban/src/app/mod.rs`

**Interfaces:**
- Consumes: Task 1 `Prefs.data_folder`, `resolve_data_dir`; Task 3 `Msg::ChangeFolder` etc.
- Produces:
  - `paths::folder_warning(p: &Path) -> Option<&'static str>`. It returns `Some("OneDrive …")`, `Some("Dropbox …")` or `Some("network drive …")` when the folder is under the `OneDrive`, `OneDriveConsumer` or `OneDriveCommercial` env path, has a `Dropbox` path component, or is a UNC path (`\\`).
  - `App::switch_data_folder(&mut self, p: Option<PathBuf>) -> Result<(), String>`. It creates the folder if needed, checks it can be written (write and delete a probe file), saves the pref, then reopens the store, boards and open board on it. `None` means the default. The file watcher follows on its own, because its subscription is keyed by the folder.

Rules:
- "Change…" opens `rfd::AsyncFileDialog::pick_folder`. If `folder_warning` returns something, the window shows it with "Use it anyway" / "Cancel" before switching.
- Switching doesn't copy or move boards. The new folder shows whatever boards it holds, or a fresh "My board" if it's empty, exactly like a first start. The window says so ("Boards stay where they are; this folder's boards are shown").
- On start, if the saved folder no longer exists, the app opens the default folder and shows a toast naming the missing path. The pref is kept, so plugging the drive back in and restarting returns to it.
- Claude: `kanban mcp` reads the data folder when it starts. A note under the setting says Claude picks up the change in a new chat.

- [ ] **Step 1: Failing tests:**
  - `folder_warning_detects_synced_and_network`: OneDrive via env, a `…\Dropbox\…` path and `\\server\share` give `Some`; `C:\Work\kb` gives `None`.
  - `switching_folder_shows_its_boards_and_saves_pref`.
  - `choosing_current_folder_is_a_no_op` (no reload, no toast).
  - `unwritable_folder_is_refused`: a path under a file, so it can't be created, gives an error and the prefs and store are unchanged.
  - `missing_data_folder_falls_back_with_notice`: `App::start(prefs_dir)` (new: resolves with no env, opens, and toasts "Data folder <path> wasn't found; showing the default folder") with a saved `data_folder` that doesn't exist opens `prefs_dir`, and its last toast contains the path. `main` uses `App::start(prefs_dir())` unless `KANBAN_DATA_DIR` is set.
- [ ] **Step 2: Run** `cargo test -p kanban folder`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): choose the data folder`

### Task 5: Layout menu and the Rows arrangement

**Files:**
- Modify: `crates/kanban/src/app/board_view.rs`, `crates/kanban/src/app/mod.rs`

**Interfaces:**
- Consumes: `Op::SetLayout { layout }`, `Layout { mode, per_row, card_width, card_height }`, `LayoutMode { Row, Wrap, Stack }`.
- Produces:
  - `Message::SetLayout(Layout)` runs `Op::SetLayout`, so it's undoable and saved.
  - `Message::LayoutMenu(bool)` opens and closes the menu.
  - `board_view::per_row(layout: &Layout) -> usize`, clamped to 2..=6.

Rules:
- A "Layout" button (icon `layout-grid`) next to the Lanes dropdown opens a small panel with:
  - Arrangement: One row / Rows / Stacked.
  - Columns per row: − n + (2–6), shown only for Rows.
  - Card width: Narrow / Normal / Wide / Extra wide.
  - Card height: Compact / Comfortable / Tall.
- With swimlanes on, the arrangement row is shown but disabled, with "Swimlanes use one row".
- Esc or a click outside closes the menu, like the filter panel.
- Rows: columns go into rows of `per_row` (the last row may be partial). Each column keeps its normal width, and the rows stack vertically in the board's scroll area. Column drag works across rows; `HoverColumn { idx }` already carries the real index, and the opening gap shows before the hovered column in its own row.

- [ ] **Step 1: Failing tests:** `layout_menu_changes_are_saved_and_undoable` (set Wrap with per_row 4, then one Ctrl+Z goes back to Row); `per_row_out_of_range_is_clamped` (`per_row` of 0, 1, 9 gives 2, 2, 6); `rows_layout_drag_moves_column_across_rows` (drop column 0 onto slot 4 of 5 with per_row 2 and check the order).
- [ ] **Step 2: Run** `cargo test -p kanban layout per_row rows_layout`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `feat(app): layout menu and rows arrangement`

### Task 6: Stacked arrangement, then the manual check

**Files:**
- Modify: `crates/kanban/src/app/board_view.rs`, `crates/kanban/src/app/drag.rs`

**Interfaces:**
- Consumes: Task 5 layout menu; `card_list` / `card_gap` from stage 4.
- Produces: in Stack mode, each column is a full-width band: a header row, then its cards in a wrapping grid at the chosen card width. Card hover events report the horizontal position. Ruling: reuse `HoverCard { y, height }` with `y = pointer x` and `height = card width`, so `half()` decides before/after horizontally with no new event type. The drop gap is a card-sized box in the grid.

- [ ] **Step 1: Failing test:** `stacked_drop_uses_horizontal_half`. On a Stack board with cards a, b, c, hovering card b at x = 10 of 276 gives target slot 1, and at x = 200 gives slot 2. With a filter hiding b, a drop next to c still uses c's real index.
- [ ] **Step 2: Run** `cargo test -p kanban stacked`. Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace` and clippy. Expected: PASS, clean.
- [ ] **Step 5: Commit** `feat(app): stacked arrangement`
- [ ] **Step 6: Manual check** on a scratch `KANBAN_DATA_DIR`:
  - Each theme and a custom accent.
  - All three text sizes (nothing clipped in the top bar, sidebar or card editor).
  - Animations off: drag drops instantly and there's no glow.
  - Drag cards and columns in all three arrangements and in swimlanes.
  - Card width and height changes.
  - Switch the data folder to a second scratch folder and back.
