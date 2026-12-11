# Kanban Stage 2 — Board screen — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The first window you can open: a Midnight-themed Iced app with a board sidebar, columns and cards, animated drag-and-drop, a card editor, board settings with a color picker and an icon picker (built-in and uploaded), column and board reordering, undo toasts and Ctrl+Z/Ctrl+Shift+Z, and full keyboard control. All of it is built on `kanban-core`.

**Architecture:** A new binary crate `crates/kanban` (`kanban.exe`). The UI never changes data itself: every change is a `kanban_core::ops::Op` sent through `Store::execute`, and the board is reloaded from the store afterwards. UI logic that can be tested without a window lives in plain functions and state machines: drag-and-drop (`drag.rs`), keyboard mapping (`keys.rs`), color math (`color.rs`), icon import (`icons.rs`) and the app's `update` function. Views only render state. Animations use `iced::Animation` and a `window::frames()` subscription that runs **only while something is animating**, honoring the owner's dislike of per-frame redraws.

**Tech Stack:** `iced = "=0.14.0"` (features `tokio`, `canvas`, `svg`, `image`, `advanced`), `typed-lucide = "1.40.0"` (MIT/ISC; every Lucide icon with its SVG and a scored search), `rfd = "0.18.0"` (native Windows file dialog for uploads), `image = "0.25.10"` (resize uploaded raster icons), `kanban-core` (path). Dev: `tempfile 3.27.0`.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md`. Read §5 (look, motion, interaction), §6.5 (undo), §7.1–7.2 (board, columns, cards, customization) before starting. **Behaviour reference:** `.superpowers/brainstorm/35805-1797010867/content/prototype-v5.html`. Open it in a browser to see every interaction. Where it disagrees with the spec, the spec wins.

**Not in this stage** (later plans): file watching and Claude highlighting (stage 3), search, filters, WIP warnings, archive tab, activity panel, swimlanes (stage 4), layouts other than one row, the Preferences window and themes other than Midnight (stage 5), docs and code snippets (stage 6), sounds and notifications (stage 7). The card editor shows comments as plain text here; snippet rendering comes in stage 6.

## Global Constraints

- `iced` pinned to `=0.14.0`. Use only APIs present in 0.14 (checked against the crate source: `iced::application(boot, update, view)`, `iced::Animation<T>` with `.go_mut(state, now)`, `.interpolate(a, b, now)`, `.is_animating(now)`, `iced::window::frames()`, `iced::event::listen_with`, `iced::keyboard::listen`, and widgets `float` (scale + translate), `pin`, `stack`, `sensor`, `mouse_area` (with `on_move` giving a position relative to the widget), `grid`, `canvas`, `svg`). Don't copy pre-0.14 examples from the web.
- **No redraw loop:** subscribe to `window::frames()` only while `App::is_animating(now)` is true.
- The UI changes data only through `Store::execute`, `Store::undo`, `create_board`, `delete_board` and `move_board`. No direct file writes for board data.
- Data folder: `%APPDATA%\Kanban`, overridable with env var `KANBAN_DATA_DIR` (used by tests and for running a scratch copy). `prefs.json` lives in the same folder.
- Midnight tokens (spec §5.1): `bg #0f1117`, `side #0b0d12`, `panel #151925`, `card #1e2333`, `line #262c40`, `accent #7c6cf6`, `text #e6e8ee`, `muted #6b7186`. Palette: violet `#a78bfa`, blue `#60a5fa`, cyan `#22d3ee`, green `#34d399`, yellow `#facc15`, orange `#fb923c`, red `#f87171`, pink `#f472b6`, slate `#94a3b8`. Radii: cards 9, columns 12, pills fully rounded. Font: Segoe UI, base size 13.
- Motion (spec §5.2): 150–260 ms, ease-out (`iced::animation::Easing::EaseOut`), never blocks input. Drag starts after **5 px**. The lifted card is scaled **1.03** with a deep shadow and an accent outline. The drop settle takes **180 ms**. Column slides take **260 ms**.
- Card widths come from the layout's `card_width`: S 220 / M 276 / L 360 / XL 460 px. Stage 2 renders `LayoutMode::Row` only, and other modes fall back to Row.
- Destructive actions don't ask first. They act, then show an **Undo** toast (spec §5.3). The exceptions ask inline: deleting a priority, type or tag that cards use ("used by N cards"), and deleting a non-empty column (refused, spec §7.1).
- Keyboard (spec §5.3): arrows select, Shift+arrows move, Enter edits, N new card, Del deletes, Ctrl+Z undo, Ctrl+Shift+Z redo, Esc closes or cancels. (`/` and Ctrl+F search arrive in stage 4.)
- Icons are `builtin:<lucide-name>` or `custom:<file name>`. Custom icons live in `<data>/icons/`, PNG/SVG/ICO/JPG, **max 2 MB**. Raster files are square-cropped and scaled to **64 px** PNG.

## Review Focus

1. **Dropping a card back on its own spot, or one slot below itself in the same column:** this must be a no-op (no op, no activity entry, no toast), and moving down within a column must land exactly where the slot showed, not one lower. → Task 4 tests `drop_on_own_slot_is_noop` and `move_down_same_column_index_is_adjusted`.
2. **Store errors surfaced as toasts, never panics:** undo refused (`ChangedSince`, `AlreadyUndone`), a board deleted while it's open, or a corrupt `board.json` loaded from `.bak`. → Task 3 tests `undo_refusal_shows_toast` and `deleted_board_falls_back_to_first`, and Task 1 test `backup_load_is_reported`.
3. **Bad uploads** (a 3 MB PNG, a `.exe` renamed `.png`, an SVG that isn't SVG, a file name with unicode or spaces): they must be rejected with a clear message and must never crash the app or leave a partial file in `icons/`. → Task 9 tests `rejects_oversize`, `rejects_undecodable`, `import_names_are_unique_and_safe`.
4. **Keyboard focus in text fields:** typing "N" or pressing Del while renaming a column or editing a card must not trigger shortcuts. → Task 6 test `shortcuts_ignored_while_editing_text`.
5. **Invalid hex in the color picker** (`#12`, `zzzzzz`, empty): the input stays editable, nothing is applied, and no op is sent. → Task 8 test `invalid_hex_sends_nothing`.

---

## File Structure

```
crates/kanban-core/src/storage.rs   + load_json_checked
crates/kanban-core/src/store.rs     + load_board_checked, trim_activity
crates/kanban/
  Cargo.toml
  src/main.rs              arg dispatch: GUI, or `mcp` (placeholder until stage 3)
  src/paths.rs             data_dir()
  src/prefs.rs             Prefs { recent_colors } load/save
  src/theme.rs             tokens, palette lookup, style fns for containers/buttons/inputs
  src/color.rs             hex parse/format, HSV<->RGB
  src/icons.rs             builtin lookup + search, custom import/list/delete
  src/app/mod.rs           App state, Message, boot, update, view, subscription
  src/app/drag.rs          drag-and-drop state machine (cards + columns + boards)
  src/app/keys.rs          keyboard → Message mapping
  src/app/anim.rs          animation bookkeeping (slot gaps, settle, column slide)
  src/app/sidebar.rs       board list view
  src/app/board_view.rs    columns + card faces
  src/app/card_editor.rs   card editor modal (state + view)
  src/app/settings.rs      board settings modal (state + view)
  src/app/toasts.rs        toast queue
  src/widgets/color_picker.rs   palette + canvas SV square + hue slider + hex input
  src/widgets/icon_picker.rs    built-in grid with search + "My icons" tab
```

---

### Task 1: App skeleton, paths, theme, and core additions

**Files:**
- Create: `crates/kanban/{Cargo.toml,src/main.rs,src/paths.rs,src/theme.rs}`, `crates/kanban/src/app/mod.rs` (minimal)
- Modify: `crates/kanban-core/src/storage.rs`, `crates/kanban-core/src/store.rs`
- Test: inline

**Interfaces:**
- Produces (core):
  - `storage::load_json_checked<T>(path) -> Result<(T, bool /*from .bak*/), StorageError>`. `load_json` becomes a thin wrapper around it.
  - `Store::load_board_checked(id) -> Result<(BoardCtx, bool), StoreError>`. The bool is true if `board.json` or `archive.json` came from `.bak`.
  - `Store::trim_activity(id) -> Result<usize, StoreError>`: `activity::trim` under the board lock (closes the stage 1 deferred minor).
- Produces (app):
  - `paths::data_dir() -> PathBuf`: `KANBAN_DATA_DIR` if set and non-empty, else `%APPDATA%\Kanban`.
  - `theme::Tokens { bg, side, panel, card, line, accent, text, muted: iced::Color }`, `theme::MIDNIGHT: Tokens`.
  - `theme::resolve(color: &str) -> iced::Color`: a palette name or `#rrggbb`. An unknown value gives `muted`.
  - `theme::mix(a: Color, b: Color, t: f32) -> Color` for derived shades (hover = mix(card, text, 0.06), selected = mix(card, accent, 0.18)).
  - `theme::app_theme() -> iced::Theme` via `Theme::custom("Midnight", Palette { background: bg, text, primary: accent, success: green, warning: yellow, danger: red })`.
  - Style functions used by every view: `theme::panel(&Theme) -> container::Style`, `card_style(color: Option<Color>, selected: bool, lifted: bool)`, `pill(color)`, `button_primary`, `button_ghost`, `text_input_style`.
  - `main`: `kanban` (no args) runs the GUI. `kanban mcp` prints `MCP server arrives in stage 3` to stderr and exits with code 2. Any other argument prints usage and exits with code 2.

- [ ] **Step 1: Write the failing tests**

```rust
// kanban-core storage.rs
#[test] fn load_checked_reports_bak_use() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("x.json");
    save_json(&p, &vec![1]).unwrap(); save_json(&p, &vec![2]).unwrap();
    assert_eq!(load_json_checked::<Vec<i32>>(&p).unwrap(), (vec![2], false));
    std::fs::write(&p, b"{").unwrap();
    assert_eq!(load_json_checked::<Vec<i32>>(&p).unwrap(), (vec![1], true));
}
// kanban-core store.rs
#[test] fn backup_load_is_reported() {
    // create board, execute one op (so .bak exists), corrupt board.json → load_board_checked().1 == true
}
// kanban paths.rs
#[test] fn data_dir_honors_env() {
    // SAFETY: single-threaded test binary section; set then remove
    unsafe { std::env::set_var("KANBAN_DATA_DIR", "C:\\tmp\\kb") };
    assert_eq!(data_dir(), std::path::PathBuf::from("C:\\tmp\\kb"));
    unsafe { std::env::remove_var("KANBAN_DATA_DIR") };
    assert!(data_dir().ends_with("Kanban"));
}
// kanban theme.rs
#[test] fn resolve_palette_and_hex() {
    assert_eq!(resolve("violet"), iced::Color::from_rgb8(0xa7, 0x8b, 0xfa));
    assert_eq!(resolve("#102030"), iced::Color::from_rgb8(0x10, 0x20, 0x30));
    assert_eq!(resolve("nope"), MIDNIGHT.muted);
}
```

  Write `backup_load_is_reported` in full from its comment.

- [ ] **Step 2: Run** `cargo test --workspace`. Expected: FAIL (missing items).
- [ ] **Step 3: Implement.** The crate `Cargo.toml` uses `edition = "2024"`, `rust-version = "1.89"`, and the dependencies from the header. `app/mod.rs` has a minimal `App` with `boot() -> (App, Task<Message>)` that opens `Store::open(data_dir(), Author::User)`. If the store has no boards, it creates one named "My board" from `Preset::Software`. The view shows the board name, and `main` runs it with `iced::application(App::boot, App::update, App::view).title("Kanban").theme(|_| theme::app_theme()).default_font(Font::with_name("Segoe UI")).window_size((1280.0, 800.0)).run()`.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: all pass. Then `cargo run -p kanban` with `KANBAN_DATA_DIR` set to a temp folder. Expected: a dark window titled "Kanban" showing "My board". Close it.
- [ ] **Step 5: Commit** `feat(app): window skeleton, data dir, Midnight theme; core: report .bak loads, locked trim`.

---

### Task 2: App state, messages and update (headless)

**Files:**
- Modify: `crates/kanban/src/app/mod.rs`
- Create: `crates/kanban/src/app/toasts.rs`
- Test: inline in `app/mod.rs` (`#[cfg(test)] mod tests`, helper `test_app() -> (TempDir, App)` that boots against a temp data dir)

**Interfaces:**
- Produces:
  - `App { store: Store, boards: Vec<(String, String)>, current: Option<String>, ctx: Option<BoardCtx>, selected: Option<String /*card id*/>, editing: Editing, toasts: Toasts, drag: drag::Drag, anim: anim::Anims, cursor: Point, modal: Modal, prefs: Prefs, recovered_from_backup: bool }`
  - `enum Editing { None, ColumnName { column_id: String, value: String }, BoardName { board_id: String, value: String }, NewCard { column_id: String, value: String }, NewColumn { value: String } }`
  - `enum Modal { None, CardEditor(card_editor::State), Settings(settings::State), ColorPicker { target: ColorTarget, picker: color_picker::State }, IconPicker { target: IconTarget, picker: icon_picker::State } }`
  - `enum ColorTarget { Column(String), Card(String), Entry(EntryKind, String) }`, `enum IconTarget { Board(String), Column(String), Entry(EntryKind, String) }`
  - `Message` (one enum, grouped by comments): `SelectBoard(String)`, `AddBoard`, `DeleteBoard(String)`, `StartEdit(Editing)`, `EditChanged(String)`, `CommitEdit`, `CancelEdit`, `SelectCard(Option<String>)`, `OpenCard(String)`, `DeleteCard(String)`, `MoveSelected(Dir)`, `AddColumn`, `ArchiveColumn(String)`, `DeleteColumn(String)`, `SetWip(String, Option<u32>)`, `Undo`, `Redo`, `UndoEntry(String /*entry id*/)`, `DismissToast(u64)`, `CursorMoved(Point)`, `Drag(drag::Event)`, `Frame(Instant)`, `Card(card_editor::Msg)`, `Settings(settings::Msg)`, `Color(color_picker::Msg)`, `Icon(icon_picker::Msg)`, `OpenColorPicker(ColorTarget)`, `OpenIconPicker(IconTarget)`, `CloseModal`, `Key(keys::Action)`, `Noop`.
  - `App::update(&mut self, Message) -> Task<Message>`
  - `App::run_op_on(&mut self, board_id: &str, op: Op) -> Option<ActivityEntry>` and `App::run_op(op)` (= on the current board): call `store.execute`, reloads `ctx`, and pushes a toast with `entry.text` and an Undo action. On error it pushes an error toast and returns `None`. **Every data change in the UI goes through this function.**
  - `Toasts { items: Vec<Toast> }`, `Toast { id: u64, text: String, undo: Option<String /*entry id*/>, error: bool, until: Instant }`. Toasts last 5 s (errors 8 s) and stack, with at most 3 visible. `Toasts::push`, `Toasts::expire(now)`.
- Rules:
  - `SelectBoard` loads with `load_board_checked`, and if it came from `.bak`, pushes the toast `“{board}” was damaged on disk; loaded the last good copy`.
  - `Undo` → `last_undoable(User)` → `undo`, and `Redo` → `last_redoable(User)` → `undo`. Refusals (`ChangedSince`, `AlreadyUndone`, `NotUndoable`, op errors) become error toasts using the error's `Display` text.
  - `DeleteBoard` calls `store.delete_board` and shows a toast whose Undo calls `undo_root`. If the deleted board was current, it selects the first remaining board, or creates "My board" if none are left.
  - `AddBoard` creates "New board" (Software preset) and starts `Editing::BoardName` on it.
  - `CommitEdit` with an empty or whitespace value cancels instead of sending an op.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn boot_creates_first_board() { let (_d, app) = test_app(); assert_eq!(app.boards.len(), 1); assert!(app.ctx.is_some()); }
#[test] fn add_card_via_edit_flow() {
    let (_d, mut app) = test_app(); let col = first_col(&app);
    app.update(Message::StartEdit(Editing::NewCard { column_id: col.clone(), value: String::new() }));
    app.update(Message::EditChanged("Write tests".into()));
    app.update(Message::CommitEdit);
    assert_eq!(app.ctx.as_ref().unwrap().board.columns[0].cards[0].title, "Write tests");
    assert!(app.toasts.items.last().unwrap().undo.is_some());
}
#[test] fn empty_commit_sends_nothing() { /* StartEdit NewCard, EditChanged("  "), CommitEdit → no cards, no toast */ }
#[test] fn ctrl_z_then_redo() { /* add card, Undo → 0 cards, Redo → 1 card */ }
#[test] fn undo_refusal_shows_toast() { /* Undo with empty history → error toast, no panic; then a ChangedSince case via two UpdateCard checklist ops → error toast text contains "changed again" */ }
#[test] fn deleted_board_falls_back_to_first() {
    // two boards, select second, DeleteBoard(second) → current == first; toast has undo
}
#[test] fn delete_last_board_creates_my_board() { /* one board, DeleteBoard → boards.len()==1, name "My board" */ }
#[test] fn toasts_expire_and_cap_at_three() { /* push 5, visible() == 3 newest; expire(now+9s) → empty */ }
```

  Write each test in full from its comment. Use helpers `first_col(&App) -> String` and `card_ids(&App, col_index) -> Vec<String>`.

- [ ] **Step 2: Run** `cargo test -p kanban`. Expected: FAIL.
- [ ] **Step 3: Implement** the state, `Message`, `update` for the messages above (the drag, modal and key messages can be stubs that return `Task::none()` until their tasks), `run_op` and `Toasts`.
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(app): state, messages, store-backed update with undo toasts`.

---

### Task 3: Board screen view (sidebar, columns, card faces, toasts)

**Files:**
- Create: `crates/kanban/src/app/sidebar.rs`, `crates/kanban/src/app/board_view.rs`
- Modify: `crates/kanban/src/app/mod.rs` (`view`)
- Test: inline (pure helpers + a view smoke test)

**Interfaces:**
- Produces pure helpers in `board_view.rs`, tested:
  - `due_state(due: Option<Date>, today: Date) -> DueState { None, Normal, Soon /*≤2 days*/, Overdue }`
  - `checklist_progress(&[ChecklistItem]) -> Option<(usize, usize)>`: `None` when empty.
  - `excerpt(description: &str, max_lines: usize) -> String`: the first lines, with an ellipsis if cut.
  - `wip_state(count: usize, limit: Option<u32>) -> WipState { None, Under, At, Over }`
- Card face (spec §7.1): type icon (svg, tinted with the type color), title, description excerpt (2 lines at Comfortable, none at Compact, 4 at Tall), a **3 px priority stripe** on the left edge in the priority color plus an uppercase priority label, tag chips, a due chip (yellow when Soon, red when Overdue), comment count, a checklist bar `done/total`, and a small "Claude" tag when `last_moved_by == Claude`. A card `color` tints the card background (`mix(card, color, 0.10)`).
- Column: color dot (click → `OpenColorPicker(Column)`), name (double-click → `StartEdit(ColumnName)`), count `n` or `n / limit` colored by `wip_state`, a `⋯` button opening a small menu (Set WIP limit…, Archive all cards, Delete column), the cards, and "+ Add card". At the end of the row: "+ Add column".
- Sidebar (`side` background): "BOARDS" heading, board rows (selected = accent-soft background, double-click to rename), "+ New board". The footer is empty in stage 2 (Connect Claude and Preferences arrive later).
- Top bar: the board icon (click → `OpenIconPicker(Board)`; shows a faint placeholder when there's none), the board name, and "⚙ Board settings" (→ open the settings modal). The column `⋯` menu also has **Icon…** (→ `OpenIconPicker(Column)`), and the column icon renders before its name. The sidebar shows each board's icon.
- Toasts: a bottom-center `stack` layer showing `text` and an "Undo" button (→ `UndoEntry(id)`) and ✕.
- The view is a `stack![main, drag ghost layer (Task 5), modal layer (Tasks 7–9), toast layer]`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn due_states() {
    let today = jiff::civil::date(2026, 12, 11);
    assert_eq!(due_state(None, today), DueState::None);
    assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 13)), today), DueState::Soon);
    assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 14)), today), DueState::Normal);
    assert_eq!(due_state(Some(jiff::civil::date(2026, 12, 10)), today), DueState::Overdue);
}
#[test] fn wip_states() {
    assert_eq!(wip_state(2, None), WipState::None); assert_eq!(wip_state(2, Some(3)), WipState::Under);
    assert_eq!(wip_state(3, Some(3)), WipState::At); assert_eq!(wip_state(4, Some(3)), WipState::Over);
}
#[test] fn excerpt_cuts_with_ellipsis() { assert_eq!(excerpt("a\nb\nc", 2), "a\nb…"); assert_eq!(excerpt("a", 2), "a"); }
#[test] fn checklist_progress_counts() { /* [] → None; [done, not] → Some((1,2)) */ }
#[test] fn view_builds_for_busy_board() {
    // test_app + add cards with every face feature (type, priority, tags, due, checklist, comment, claude) → app.view() doesn't panic
}
```

- [ ] **Step 2: Run** `cargo test -p kanban`. Expected: FAIL.
- [ ] **Step 3: Implement** the helpers and views. Card width is `CW[layout.card_width]` (220/276/360/460).
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass. Then `cargo run -p kanban` (temp data dir) and compare with prototype v5 at one-row layout. Expected: the same structure (sidebar, colored column headers, card faces with stripe, chips and bars). Take a screenshot into the ledger notes.
- [ ] **Step 5: Commit** `feat(app): board screen — sidebar, columns, card faces, toasts`.

---

### Task 4: Drag-and-drop state machine (headless)

**Files:**
- Create: `crates/kanban/src/app/drag.rs`
- Test: inline

**Interfaces:**
- Produces:
  - `enum Item { Card { id: String, from_col: usize, from_idx: usize }, Column { id: String, from_idx: usize }, Board { id: String, from_idx: usize } }`
  - `enum Target { CardSlot { col: usize, idx: usize }, ColumnSlot(usize), BoardSlot(usize) }`
  - `enum Event { Press(Item), Move(Point), HoverCard { col: usize, idx: usize, y: f32, height: f32 }, HoverColumnEnd(usize), HoverColumn { idx: usize, x: f32, width: f32 }, HoverBoard { idx: usize, y: f32, height: f32 }, Release, Cancel }`
  - `struct Drag { state: State }`, `enum State { Idle, Pressed { item: Item, origin: Option<Point> }, Dragging { item: Item, target: Option<Target> } }`. `mouse_area::on_press` carries no position and the cursor isn't tracked while idle, so the first `Move` after `Press` sets `origin` and the 5 px threshold is measured from there (plan call). The ghost is drawn with a fixed grab point (half the card width, 18 px from the top).
  - `Drag::handle(&mut self, ev: Event) -> Outcome`, `enum Outcome { None, Started, Click(Item) /*released before 5 px*/, Drop(Item, Target), Cancelled }`
  - `pub const THRESHOLD: f32 = 5.0`
  - `drop_op(item: &Item, target: &Target, board: &Board) -> Option<Op>`: maps a drop to `Op::MoveCard` or `Op::MoveColumn`, or `None` when it's a no-op. Board drops return `None` here: the app calls `store.move_board` instead (helper `board_drop_index(from, slot) -> Option<usize>` with the same rules).
- Rules:
  - A hover over a card's top half gives slot `idx`, and the bottom half gives `idx + 1`. `HoverColumnEnd` gives slot = the column's card count. Hover events of the wrong kind for the item are ignored (columns only accept `HoverColumn`, boards only `HoverBoard`).
  - **Same-column adjustment:** moving down within the same column, slot `s > from_idx` becomes `to_index = s - 1`. Slot `from_idx` or `from_idx + 1` in the same column is a no-op. The same rule applies to columns and boards.
  - `Esc` → `Cancel` → back to Idle with no op.

- [ ] **Step 1: Write the failing tests**

```rust
fn card(col: usize, idx: usize) -> Item { Item::Card { id: "a".into(), from_col: col, from_idx: idx } }
#[test] fn small_move_is_click() {
    let mut d = Drag::default();
    d.handle(Event::Press(card(0, 0)));
    assert!(matches!(d.handle(Event::Move(Point::new(10.0, 10.0))), Outcome::None)); // sets origin
    assert!(matches!(d.handle(Event::Move(Point::new(13.0, 12.0))), Outcome::None));
    assert!(matches!(d.handle(Event::Release), Outcome::Click(_)));
}
#[test] fn passing_threshold_starts_drag() { /* Press, Move(10,10), Move(16,10) → Outcome::Started, state Dragging */ }
#[test] fn release_without_any_move_is_click() { /* Press, Release → Click */ }
#[test] fn hover_halves_pick_slot() {
    // dragging card(0,0); HoverCard{col:1, idx:2, y:10, height:60} → target CardSlot{1,2}; y:40 → CardSlot{1,3}
}
#[test] fn drop_on_own_slot_is_noop() {
    // board with col0 [a,b,c]; item card a (0,0); targets CardSlot{0,0} and CardSlot{0,1} → drop_op None
}
#[test] fn move_down_same_column_index_is_adjusted() {
    // a at (0,0) dropped at CardSlot{0,3} → MoveCard{a, col0, to_index:2}
}
#[test] fn move_to_other_column_keeps_index() { /* a (0,0) → CardSlot{1,0} → MoveCard{a, col1, 0} */ }
#[test] fn column_drop_maps_to_move_column() { /* Column{from_idx:0} → ColumnSlot(3) on 3 columns → MoveColumn{to_index:2}; ColumnSlot(1) → None */ }
#[test] fn esc_cancels() { /* Dragging → Cancel → Outcome::Cancelled, state Idle */ }
#[test] fn wrong_kind_hover_ignored() { /* dragging a Column, HoverCard → target stays None */ }
```

  Write them in full from the comments (build boards with `kanban_core::presets::default_columns()` and fixed card ids).

- [ ] **Step 2: Run** `cargo test -p kanban drag`. Expected: FAIL.
- [ ] **Step 3: Implement** `drag.rs`.
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(app): drag-and-drop state machine with same-column index rules`.

---

### Task 5: Drag rendering and animations

**Files:**
- Create: `crates/kanban/src/app/anim.rs`
- Modify: `crates/kanban/src/app/mod.rs` (wire `Drag` events, `subscription`), `board_view.rs`, `sidebar.rs`
- Test: inline in `anim.rs`

**Interfaces:**
- Consumes: `drag::{Drag, Event, Outcome, Target}`.
- Produces:
  - `Anims { slot: Option<(Target, Animation<bool>)>, closing_slot: Option<(Target, Animation<bool>)>, settle: Option<(String /*card id*/, Animation<bool>)>, column_gap: Option<(usize, Animation<bool>)> }`
  - `Anims::set_target(&mut self, t: Option<Target>, now: Instant)`: the old slot animates closed while the new one opens (both 150 ms ease-out).
  - `Anims::slot_height(&self, t: &Target, full: f32, now: Instant) -> f32` (interpolates 0 → `full`).
  - `Anims::start_settle(&mut self, card_id, now)` (180 ms), `Anims::settle_scale(&self, card_id, now) -> f32` (1.03 → 1.0).
  - `Anims::is_animating(&self, now) -> bool`
  - `App::subscription()`: `event::listen_with` → `CursorMoved` **only while `drag` is not Idle** (no cursor messages at all when idle), `keyboard::listen` → `keys` (Task 6), and `window::frames().map(Message::Frame)` **only while `anims.is_animating(Instant::now())`**.
- Rendering (no tests beyond `anim.rs`; verified manually):
  - Each card is `mouse_area(sensor(card_face).key(card_id).on_show(..).on_resize(..))`, with `on_press → Drag(Press(Card{..}))` and `on_move(p) → Drag(HoverCard { col, idx, y: p.y, height })` (`on_move` positions are relative to the card). Heights come from `sensor` sizes cached in `App::card_heights: HashMap<String, f32>`.
  - Column bodies have `mouse_area(..).on_move(..)` below the last card → `HoverColumnEnd(col)`. Column headers start column drags, and sidebar rows start board drags.
  - While dragging, the card being dragged renders at 35% opacity in place, and an empty `Space` with height `slot_height` renders at the target with a dashed accent outline (container border, 1.5 px, accent at 60%). Other cards move because the gap grows. **This is the "slide out of the way" effect without measuring positions** (plan call).
  - The ghost layer: `pin(float(card_face).scale(1.03)).x(cursor.x - grab.x).y(cursor.y - grab.y)` inside the top `stack`, with the lifted style (deep shadow `Shadow { offset: (0, 14), blur: 30, color: black 55% }` and a 1.5 px accent border). **Iced 0.14's `float` has scale and translate but no rotation, so the −2.5° tilt from §5.2 is dropped** (plan call; recorded for the owner).
  - On `Outcome::Drop`: `run_op(drop_op(..))`, then `anims.start_settle(card_id)`. The dropped card renders with `float(..).scale(settle_scale)`. Columns and boards animate their gap the same way using `column_gap` and 260 ms.
  - On `Outcome::Click(Item::Card)`, open the card editor (Task 7).
  - Every animation respects `prefs.animations` (stage 5 adds the toggle; the field exists now and defaults to `true`). When it's off, there are no gap or settle animations: target changes jump instantly.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn slot_opens_then_settles() {
    let t0 = Instant::now(); let mut a = Anims::default(); let t = Target::CardSlot { col: 0, idx: 1 };
    a.set_target(Some(t.clone()), t0);
    assert!(a.is_animating(t0 + Duration::from_millis(50)));
    assert_eq!(a.slot_height(&t, 60.0, t0 + Duration::from_millis(400)), 60.0);
    assert!(!a.is_animating(t0 + Duration::from_millis(400)));
}
#[test] fn retarget_closes_old_slot() { /* set A, then B at +200ms → closing_slot is A, its height decreases toward 0 */ }
#[test] fn settle_scale_goes_to_one() { /* start_settle at t0 → scale(t0) ≈ 1.03, scale(t0+300ms) == 1.0 */ }
#[test] fn idle_means_no_frames() { assert!(!Anims::default().is_animating(Instant::now())); }
```

- [ ] **Step 2: Run** `cargo test -p kanban anim`. Expected: FAIL.
- [ ] **Step 3: Implement** `anim.rs`, then wire up the rendering described above.
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass. **Manual check** (`cargo run -p kanban` on a temp data dir with 3 columns × 4 cards), recorded in the ledger:
  - (a) Drag a card down within a column, across columns, and into an empty column: it lifts, the others slide, and it settles where the slot showed.
  - (b) Drop it back on its own spot: nothing changes and no toast appears.
  - (c) Esc during a drag cancels.
  - (d) Drag a column header to a new position.
  - (e) Drag a board in the sidebar.
  - (f) Ctrl+Z after each step.
  - (g) Check CPU when idle: Task Manager shows about 0% (no frame loop).
- [ ] **Step 5: Commit** `feat(app): animated drag-and-drop for cards, columns and boards`.

---

### Task 6: Keyboard control

**Files:**
- Create: `crates/kanban/src/app/keys.rs`
- Modify: `crates/kanban/src/app/mod.rs`
- Test: inline

**Interfaces:**
- Produces:
  - `enum Action { Select(Dir), Move(Dir), Edit, New, Delete, Undo, Redo, Escape }`, `enum Dir { Up, Down, Left, Right }`
  - `keys::map(key: &keyboard::Key, mods: keyboard::Modifiers, text_focused: bool, modal_open: bool) -> Option<Action>`
  - `App::text_focused() -> bool`: true when `editing != Editing::None` or the open modal has a focused text field (each modal state exposes `fn text_focused(&self) -> bool`).
- Rules:
  - When `text_focused`, only `Escape` and Ctrl+Z / Ctrl+Shift+Z are mapped, and the latter go to the text field (return `None`).
  - When a modal is open, only `Escape` is mapped.
  - Select moves through cards: Up/Down within a column, Left/Right to the same index (clamped) in the neighbouring column. With nothing selected, any arrow selects the first card of the first non-empty column.
  - Move = `MoveCard`: Up/Down by one within the column, Left/Right to the end of the neighbouring column. It's a no-op at the edges.
  - Delete = `RemoveCard` with an Undo toast. Edit opens the card editor. New starts `Editing::NewCard` in the selected card's column (or the first column).

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn arrows_and_shift_arrows() { /* ArrowDown no mods → Select(Down); with SHIFT → Move(Down) */ }
#[test] fn ctrl_z_and_redo() { /* "z"+CTRL → Undo; "z"+CTRL+SHIFT → Redo */ }
#[test] fn shortcuts_ignored_while_editing_text() {
    for k in [Key::Character("n".into()), Key::Named(Named::Delete), Key::Named(Named::ArrowDown)] {
        assert_eq!(map(&k, Modifiers::empty(), true, false), None);
    }
    assert_eq!(map(&Key::Named(Named::Escape), Modifiers::empty(), true, false), Some(Action::Escape));
}
#[test] fn modal_only_escape() { /* modal_open → "n" None, Escape Some */ }
#[test] fn shift_right_moves_to_end_of_next_column() {
    // test_app: col0 [a,b], col1 [c]; select a; Key(Move(Right)) → col1 == [c, a]; one toast with undo
}
#[test] fn select_wraps_nothing_at_edges() { /* select last card, Select(Down) → stays */ }
```

- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.** In `subscription`, `keyboard::listen()` maps `Event::KeyPressed { key, modifiers, .. }` → `Message::Key(action)` via `keys::map` with the current focus flags. Iced subscriptions can't read app state, so map in `update`: subscribe to raw `KeyPressed` as `Message::RawKey(Key, Modifiers)`, and `update` calls `keys::map` with `self.text_focused()` and `self.modal != Modal::None`.
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(app): keyboard selection, moves and shortcuts`.

---

### Task 7: Card editor modal

**Files:**
- Create: `crates/kanban/src/app/card_editor.rs`
- Modify: `crates/kanban/src/app/mod.rs`
- Test: inline

**Interfaces:**
- Produces:
  - `card_editor::State { card_id: String, draft: Card, new_comment: String, new_check: String, inline_new: Option<(EntryKind, String)>, focus: Field }`. It starts from a clone of the card.
  - `card_editor::Msg`: `Title(String)`, `Description(text_editor::Action)` (the description uses `text_editor` with its own `Content`), `SetType(Option<String>)`, `SetPriority(Option<String>)`, `ToggleTag(String)`, `SetColor(Option<String>)`, `Due(String)` (text `YYYY-MM-DD`, empty = none), `CheckToggle(usize)`, `CheckText(usize, String)`, `CheckAdd`, `CheckRemove(usize)`, `NewCheck(String)`, `NewComment(String)`, `PostComment`, `StartNewEntry(EntryKind)`, `NewEntryName(String)`, `CommitNewEntry`, `Save`, `Cancel`, `Archive`, `Delete`.
  - `card_editor::save_ops(original: &Card, draft: &Card) -> Option<Op>`: a single `UpdateCard` with **only the fields that differ** (so the undo refuses only on real conflicts). `None` if nothing changed.
  - Behaviour:
    - Post comment → `AddComment` immediately (author `User`, id `new_id()`, `at` now).
    - "+ New…" for a type, priority or tag → `AddEntry` immediately with a palette color cycling through `PALETTE` by list length, and the new entry is selected in the draft.
    - Save → `save_ops`, then close. Cancel or Esc closes without saving (comments and new entries already sent stay, each undoable).
    - Archive → `ArchiveCard`, and Delete → `RemoveCard`, both closing with an Undo toast.
    - The due field shows an inline "Use YYYY-MM-DD" hint when it's invalid, and Save is disabled while it's invalid.
    - The card's history list shows the newest 20 activity entries with `card_id == card`.
  - Layout follows prototype v5's card editor: two columns of fields, then the checklist, comments and history.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn save_ops_only_changed_fields() {
    let a = sample_card(); let mut b = a.clone(); b.title = "T2".into();
    let Some(Op::UpdateCard { patch, .. }) = save_ops(&a, &b) else { panic!() };
    assert_eq!(patch.title.as_deref(), Some("T2")); assert!(patch.checklist.is_none() && patch.tags.is_none());
    assert!(save_ops(&a, &a.clone()).is_none());
}
#[test] fn clearing_due_is_some_none() { /* a.due=Some(d), b.due=None → patch.due == Some(None) */ }
#[test] fn invalid_due_blocks_save() { /* editor state with Due("2026-13-40") → can_save() false; Due("") → true */ }
#[test] fn post_comment_is_immediate_and_undoable() { /* test_app: open card, NewComment("hi"), PostComment → store card has 1 comment; toast undo */ }
#[test] fn inline_new_type_is_added_and_selected() { /* StartNewEntry(Type), NewEntryName("Spike"), CommitNewEntry → settings.types has "Spike"; draft.card_type == its id */ }
#[test] fn cancel_discards_draft() { /* change title, Cancel → store title unchanged, modal None */ }
```

- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement** the state, update and view. The modal renders in the stack's modal layer: a dimmed scrim (`bg` at 60%), with a click on the scrim → `CloseModal`.
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass. Manual check: open a card by click and by Enter, edit every field, save, then Ctrl+Z.
- [ ] **Step 5: Commit** `feat(app): card editor with checklist, comments and inline new entries`.

---

### Task 8: Color picker

**Files:**
- Create: `crates/kanban/src/color.rs`, `crates/kanban/src/widgets/color_picker.rs`, `crates/kanban/src/prefs.rs`
- Modify: `crates/kanban/src/app/mod.rs`
- Test: inline

**Interfaces:**
- Produces:
  - `color::parse_hex(&str) -> Option<[u8; 3]>`: accepts `#rrggbb` or `rrggbb`, case-insensitive, and nothing else.
  - `color::to_hex([u8; 3]) -> String`: lowercase `#rrggbb`.
  - `color::hsv_to_rgb(h: f32 /*0..360*/, s: f32, v: f32) -> [u8; 3]` and `rgb_to_hsv([u8;3]) -> (f32, f32, f32)`.
  - `prefs::Prefs { recent_colors: Vec<String>, animations: bool }`, plus `Prefs::load(dir) -> Prefs` (missing or invalid → default with `animations: true`), `Prefs::save(&self, dir) -> io::Result<()>` (via `kanban_core::storage::save_json`), and `Prefs::push_recent(&mut self, hex)` (dedupes, newest first, keeps 8).
  - `color_picker::State { hue: f32, sat: f32, val: f32, hex_input: String, initial: Option<String> }`, plus `State::new(current: Option<&str>)`.
  - `color_picker::Msg`: `Palette(&'static str)`, `Recent(String)`, `SvDrag(f32, f32)` (0..1 each), `Hue(f32)`, `Hex(String)`, `Apply`, `Clear` (only for targets that allow none, i.e. card color), `Cancel`.
  - The view: a row of the 9 palette swatches, a row of up to 8 recent colors, a 220×160 `canvas` saturation/brightness square (`canvas::Program` drawing a horizontal white→hue gradient and a vertical transparent→black gradient, with a ring at the current point; press and drag → `SvDrag`), a hue `slider` (0–360), a hex `text_input`, a preview swatch, and Apply / Cancel.
  - On Apply, the color string is the palette name if a palette swatch was chosen, otherwise the hex. It maps the target to an op: `Column` → `UpdateColumn{color}`, `Card` → `UpdateCard{color: Some(Some(c))}`, `Entry` → `UpdateEntry{color}`. Custom hex colors are pushed to `prefs.recent_colors` and saved.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn hex_round_trip() { assert_eq!(parse_hex("#A78BFA"), Some([0xa7,0x8b,0xfa])); assert_eq!(to_hex([0xa7,0x8b,0xfa]), "#a78bfa"); }
#[test] fn invalid_hex_rejected() { for s in ["", "#12", "zzzzzz", "#1234567", "#12345g"] { assert_eq!(parse_hex(s), None, "{s}"); } }
#[test] fn hsv_round_trip_within_one() { for rgb in [[255,0,0],[124,108,246],[15,17,23]] { let (h,s,v)=rgb_to_hsv(rgb); let back=hsv_to_rgb(h,s,v); for i in 0..3 { assert!((back[i] as i16 - rgb[i] as i16).abs() <= 1); } } }
#[test] fn recents_dedupe_and_cap() { /* push 10 distinct + a repeat → len 8, repeat first */ }
#[test] fn invalid_hex_sends_nothing() { /* test_app: OpenColorPicker(Column), Color(Hex("#12")), Color(Apply) → column color unchanged, no new toast, modal still open */ }
#[test] fn palette_pick_applies_name() { /* OpenColorPicker(Column), Palette("pink"), Apply → column.color == "pink" */ }
#[test] fn prefs_missing_or_bad_is_default() { /* tempdir no file → default; "garbage" → default */ }
```

- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass. Manual check: drag in the SV square, move the hue slider, type a hex, apply to a column, a card and a priority.
- [ ] **Step 5: Commit** `feat(app): color picker with palette, SV square, hue, hex and recents`.

---

### Task 9: Icon picker — built-in and uploaded

**Files:**
- Create: `crates/kanban/src/icons.rs`, `crates/kanban/src/widgets/icon_picker.rs`
- Modify: `crates/kanban/src/app/mod.rs`
- Test: inline (with tempdir and generated test images)

**Interfaces:**
- Produces:
  - `icons::MAX_BYTES: u64 = 2 * 1024 * 1024`
  - `icons::handle(icon_ref: &str, data_dir: &Path) -> Option<IconHandle>`, where `enum IconHandle { Svg(svg::Handle), Image(image::Handle) }`. `builtin:<name>` → `typed_lucide::Icon::from_str(name)` → `svg::Handle::from_memory(icon.svg().into_bytes())`. `custom:<file>` → `<data>/icons/<file>` (svg → Svg, other → Image). An unknown or missing icon gives `None` (render nothing).
  - `icons::search(query: &str, limit: usize) -> Vec<&'static str>`: empty query → the first `limit` of `typed_lucide::Icon::ALL` names; otherwise `typed_lucide::search(query)` sorted by relevance → `hit.icon.name()`.
  - `icons::import(src: &Path, data_dir: &Path) -> Result<String /*icon ref*/, ImportError>`:
    - Extension must be png, jpg, jpeg, ico or svg (case-insensitive), and the size at most `MAX_BYTES`.
    - Raster files are decoded with `image::open`, center-cropped to a square, resized to 64×64 (`FilterType::Lanczos3`) and saved as `<data>/icons/<id>.png`.
    - SVG files must parse as UTF-8 and contain `<svg`. They're copied as `<id>.svg`.
    - `<id>` is `kanban_core::ids::new_id()`. The original name is never used on disk.
    - The output is written via `kanban_core::storage::atomic_write`, so a failure leaves no partial file.
    - Returns `custom:<id>.<ext>`.
  - `ImportError` (thiserror, user-facing text): `UnsupportedType(String)`, `TooLarge { mb: f32 }`, `Unreadable(String)`, `Io(String)`.
  - `icons::list_custom(data_dir) -> Vec<String>` (icon refs, newest first by modified time). `icons::delete_custom(data_dir, icon_ref) -> io::Result<()>`: stage 2 just deletes the file (spec §5.1: items using it fall back to no icon).
  - `icon_picker::State { tab: Tab /*BuiltIn | Mine*/, query: String, results: Vec<&'static str>, error: Option<String> }`
  - `icon_picker::Msg`: `Tab(Tab)`, `Query(String)`, `Pick(String /*icon ref*/)`, `Upload`, `Uploaded(Result<String, String>)`, `DeleteMine(String)`, `None`, `Cancel`.
  - `Upload` → `Task::perform(rfd::AsyncFileDialog::new().add_filter("Icons", &["png","jpg","jpeg","ico","svg"]).pick_file(), …)` → `icons::import` → `Uploaded`.
  - On Pick, the target maps to an op: `Board` → `SetBoardIcon`, `Column` → `UpdateColumn{icon}`, `Entry` → `UpdateEntry{icon}`. `None` clears the icon.
  - Built-in grid: 8 columns of 28 px tinted icons, showing the first 120 results. A search box filters, and the filter updates on every keystroke.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn builtin_handles_resolve() { let d = tempdir(); assert!(handle("builtin:bug", d.path()).is_some()); assert!(handle("builtin:not-an-icon", d.path()).is_none()); }
#[test] fn search_finds_bug() { assert!(search("bug", 20).contains(&"bug")); assert_eq!(search("", 5).len(), 5); }
#[test] fn import_png_is_64px() { /* write a 300x120 PNG via image::RgbaImage → import → file is 64x64 png under icons/, ref starts "custom:" */ }
#[test] fn rejects_oversize() { /* 3 MB file named big.png → TooLarge; icons/ has no new files */ }
#[test] fn rejects_undecodable() { /* "MZ..." bytes named fake.png → Unreadable; "hello" named x.svg → Unreadable; nothing written */ }
#[test] fn rejects_unsupported_extension() { /* a.gif → UnsupportedType */ }
#[test] fn import_names_are_unique_and_safe() { /* import "my icon ü.png" twice → two different refs, both match ^custom:[0-9a-z]{10}\.png$ */ }
#[test] fn delete_custom_removes_file_and_list() { /* import, delete → list_custom empty */ }
#[test] fn pick_sets_entry_icon() { /* test_app: OpenIconPicker(Entry(Type, id)), Pick("builtin:rocket") → entry icon == Some("builtin:rocket") */ }
```

- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test -p kanban`. Expected: all pass. Manual check: search "bug", pick it for a type, upload a PNG, use it for a board, delete it, and confirm the board shows no icon without crashing.
- [ ] **Step 5: Commit** `feat(app): icon picker with Lucide library, search and uploads`.

---

### Task 10: Board settings modal and column menu

**Files:**
- Create: `crates/kanban/src/app/settings.rs`
- Modify: `crates/kanban/src/app/mod.rs`, `board_view.rs`, `drag.rs` (adds `Item::Entry { id, from_idx }`, `Event::HoverEntry { idx, y, height }`, `Target::EntrySlot(usize)`, with the same index rules as boards)
- Test: inline

**Interfaces:**
- Produces:
  - `settings::State { tab: EntryKind, new_name: String, renaming: Option<(String, String)>, confirm_delete: Option<String /*entry id*/>, confirm_preset: Option<Preset>, drag: drag::Drag }`
  - `settings::Msg`: `Tab(EntryKind)`, `NewName(String)`, `Add`, `StartRename(String)`, `RenameText(String)`, `CommitRename`, `Delete(String)`, `ConfirmDelete`, `CancelDelete`, `Preset(Preset)`, `ConfirmPreset`, `Drag(drag::Event)`, `Close`.
  - `settings::usage(board: &Board, kind: EntryKind, id: &str) -> usize` counts board cards that use the entry.
  - Rows: drag handle (reorder → `MoveEntry`; reuses `drag.rs` with `Item::Board`-style index rules via a new `Item::Entry { id, from_idx }` and `HoverEntry`, mirroring boards), color chip (→ color picker, `ColorTarget::Entry`), icon chip for types (→ icon picker), inline-editable name, usage count ("used by 3 cards"), delete. Delete asks inline only when usage > 0: `“Low” is used by 3 cards. Remove it from them?` [Remove] [Keep].
  - Add: type a name and press Enter → `AddEntry` with the next palette color. Duplicate names (case-insensitive, within the kind) are refused inline: "Already exists".
  - "Start over from a preset": Software / Personal / Simple → an inline confirm (`Replaces all priorities, types and tags. Cards keep their other fields.`) → `SetSettings`.
  - Column `⋯` menu (from Task 3):
    - **Set WIP limit…**: an inline number input, where empty clears it → `UpdateColumn{wip_limit}`.
    - **Archive all cards**: `Op::Batch` of `ArchiveCard` for each card, as one undo.
    - **Delete column**: disabled with the tooltip "Move or archive its cards first" when the column isn't empty, otherwise `RemoveColumn`.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn add_entry_uses_next_palette_color_and_refuses_duplicates() { /* Add "Blocked" → new tag; Add "blocked" → refused, error shown, count unchanged */ }
#[test] fn delete_unused_is_immediate_used_asks() { /* unused → gone + toast; used by 1 card → confirm_delete set, nothing removed until ConfirmDelete */ }
#[test] fn preset_needs_confirmation() { /* Preset(Simple) → no change; ConfirmPreset → settings replaced; Undo restores */ }
#[test] fn usage_counts_cards() { /* two cards with priority p → usage == 2 */ }
#[test] fn archive_all_is_one_undo() { /* column with 3 cards → ArchiveColumn → 0 cards; Undo → 3 cards */ }
#[test] fn delete_nonempty_column_refused() { /* DeleteColumn on column with cards → no op, error toast */ }
#[test] fn set_wip_limit_and_clear() { /* SetWip(col, Some(3)) → 3; SetWip(col, None) → None */ }
```

- [ ] **Step 2: Run.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: all pass, no warnings. Then do a **full manual pass** against prototype v5 (one-row layout), and record each item in the ledger:
  - Settings tabs: reorder, rename, recolor, icon, delete with confirm, presets.
  - Column menu: WIP, archive all, delete.
  - Everything from Task 5's manual check, once more.
- [ ] **Step 5: Commit** `feat(app): board settings and column menu`.

---

## Done when

- `cargo test --workspace` passes and `cargo clippy --workspace --all-targets -- -D warnings` is clean.
- `cargo run -p kanban` opens the board screen. Every manual check in Tasks 5, 7, 8, 9 and 10 is recorded as done in the ledger.
- Idle CPU is about 0%: no frame subscription and no cursor subscription while nothing is dragging or animating.
- Every data change made in the UI appears in `activity.jsonl` and can be undone.
