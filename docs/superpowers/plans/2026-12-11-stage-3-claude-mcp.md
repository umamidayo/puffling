# Kanban Stage 3 — Claude (MCP) — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Claude can drive the board. `kanban.exe mcp` runs a stdio MCP server with every tool from spec §8.2, filtered by the access level and the visible boards. The open app reloads when files change on disk, shows Claude's changes with a violet glow, a "Claude" tag and an Undo toast, and has a Connect Claude window that sets up Claude Desktop safely.

**Architecture:** The MCP server is a module of the existing binary (`crates/kanban/src/mcp/`), not a new crate. It opens a `kanban_core::store::Store` with `Author::Claude`, so every tool is a `Store::execute` / `create_board` / `delete_board` call, exactly as the UI makes them. Access settings live in `Prefs` (`prefs.json`), and the server re-reads them on every request, so a change in the Connect Claude window applies without restarting Claude. The GUI watches the data folder (`notify` + `notify-debouncer-mini`, 200 ms), reloads the open board, and diffs the old and new board to decide what to highlight. New activity entries tell it who made the change.

**Tech Stack:** existing (`iced =0.14.0`, `kanban-core`, `serde`, `jiff`), plus `rmcp = "3.13.0"` (features `server`, `macros`, `schemars`, `transport-io`, `client`, `transport-child-process`), `schemars = "1.2.3"`, `tokio = "1.54.1"` (features `rt-multi-thread`, `macros`, `io-std`, `process`, `time`), `serde_json = { version = "1.0.157", features = ["preserve_order"] }`, `notify = "9.0.0"`, `notify-debouncer-mini = "0.8.0"`.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md`. Read §6.4 (two processes), §6.5 (undo), §8 (Claude / MCP) and §5.2's "Claude changes something" before starting.

**Not in this stage:** the Activity panel and the filter bar (stage 4; this stage builds the filter logic in core because `search_cards` needs it), the doc editor and its "Claude changed this page" bar (stage 6), Windows notifications and sounds for Claude changes (stage 7).

## Global Constraints

- `rust-version` in both crate manifests goes from `1.89` to **`1.91`**, which `notify 9.0.0` requires. The installed toolchain is 1.99.1.
- rmcp is **3.13.0**. Check its API against the crate source in `~/.cargo/registry/src/index.crates.io-*/rmcp-3.13.0/` (its `tests/` folder has working examples). Do not use web examples for older 0.x versions. The relevant API: `#[tool_router]`, `#[tool(description = …)]`, `Parameters<T>` with `T: JsonSchema + Deserialize`, `ToolRouter::list_all()`, `ToolRouter::call(ToolCallContext)`, `ServiceExt::serve`, `rmcp::transport::stdio()`, `TokioChildProcess`, client `list_all_tools()` and `call_tool(CallToolRequestParams::new(name).with_arguments(map))`.
- Server name is `kanban`, and its version is `env!("CARGO_PKG_VERSION")`.
- Access levels (spec §8.3): `read_only`, `edit` (the **default**), `full`. Read only lists read tools. Edit lists read and write tools but no delete tools. Full lists everything. Tools a level forbids are **not listed** and also refused if called anyway.
- Hidden boards "don't exist" for the server: they're missing from `list_boards`, and naming one gives the same error as an unknown board.
- Addressing (§8.2): every board, column, card, type, priority and tag parameter accepts an **id or a name**. The id is tried first, then a case-insensitive exact name. Zero matches or several matches are errors that list the candidates. The card name is its title.
- Tool results are compact JSON (`serde_json::to_string`, not pretty). A failure is a tool error whose text is one plain sentence. Every write result includes the activity entry's `text`.
- Every change the server makes goes through `Store` opened with `Author::Claude`, so it is locked, logged with `by: claude` and undoable. The server never writes board files itself.
- Data folder: `paths::data_dir()` (`KANBAN_DATA_DIR` or `%APPDATA%\Kanban`) for both processes. `prefs.json` and `mcp-status.json` live there.
- Claude glow: violet (`#a78bfa`) outer glow for **1100 ms**, ease-out, disabled when `Anims.enabled` is false. Outside changes: neutral grey toast **"Changed outside the app"**, no glow.
- Claude Desktop config paths: `%APPDATA%\Claude\claude_desktop_config.json` and `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude\claude_desktop_config.json`. The entry is `"kanban": {"command": "<exe>", "args": ["mcp"]}` under `mcpServers`.
- Claude Code command (§8.4), verbatim: `claude mcp add kanban --scope user -- "<exe path>" mcp`, plus `claude mcp list`.

## Review Focus

1. **Claude names something ambiguous or hidden.** "Move *Fix login* to *Done*" when two cards are titled "Fix login", or a board that's hidden: the tool must refuse with the candidates' ids (or "no board named …"), never pick one silently and never reveal the hidden board. → Task 2 test `ambiguous_name_lists_ids`, Task 2 test `hidden_board_is_unknown`.
2. **The GUI writes, the watcher fires for the GUI's own write.** The app must not toast or glow for its own changes (no "Changed outside the app" after every drag). → Task 7 test `own_write_is_silent`.
3. **A Claude change arrives mid-drag or while a column name is being typed.** The reload waits until the drag or edit ends, then applies, and the user's in-progress action isn't lost. → Task 7 test `reload_waits_for_drag`.
4. **A malformed or unusual Claude Desktop config:** invalid JSON, a file with comments, `mcpServers` that isn't an object, or other servers present. Invalid input is refused and the file is left byte-identical. Other servers and keys survive. → Task 8 tests `invalid_json_refused_untouched`, `non_object_servers_refused`, `other_servers_kept`.
5. **The access level is changed while Claude is connected.** A cached tool list on the client must not let a delete through after the level drops to Edit. → Task 5 test `forbidden_call_refused_even_if_unlisted`.

---

## File Structure

```
crates/kanban-core/src/
  search.rs          NEW  Filter, DueFilter, matches(): the card filter shared by search_cards and stage 4's filter bar
  activity.rs        MOD  entries_after()
crates/kanban/src/
  main.rs            MOD  `kanban mcp` runs mcp::run()
  prefs.rs           MOD  Prefs.mcp: McpPrefs { level, hidden_boards }
  mcp/
    mod.rs           NEW  Server (ServerHandler impl, level filtering), run() over stdio, test harness
    access.rs        NEW  Level, tool classes, allowed()
    resolve.rs       NEW  id-or-name lookups for boards, columns, cards, entries
    out.rs           NEW  compact JSON shapes (BoardOut, CardOut, …)
    tools.rs         NEW  every #[tool] (read, write, delete)
    status.rs        NEW  mcp-status.json heartbeat (written by the server, read by the GUI)
    connect.rs       NEW  Claude Desktop config discovery and safe merge
  app/
    watch.rs         NEW  data-folder watcher subscription → DiskEvent
    reload.rs        NEW  changed_cards() diff and classify() (Claude / outside / own)
    connect.rs       NEW  Connect Claude window (status, tabs, access)
    anim.rs          MOD  glow(card_id)
    mod.rs           MOD  DiskChanged handling, deferred reload, Connect modal
    sidebar.rs       MOD  "Claude connected" / "Connect Claude" pill
    board_view.rs    MOD  glow on cards
crates/kanban/tests/
  mcp_stdio.rs       NEW  spawns the real exe over stdio
```

---

### Task 1: Card filter and "entries since" in core

**Files:**
- Create: `crates/kanban-core/src/search.rs` (and `pub mod search;` in `lib.rs`)
- Modify: `crates/kanban-core/src/activity.rs`

**Interfaces:**
- Produces:
  - `pub enum DueFilter { Overdue, Next7Days, NoDate }`
  - `#[derive(Debug, Clone, Default, PartialEq)] pub struct Filter { pub text: Option<String>, pub priorities: Vec<Option<String>>, pub types: Vec<Option<String>>, pub tags: Vec<Option<String>>, pub due: Option<DueFilter>, pub touched_by_claude: bool }`. Lists hold entry **ids**, and `None` in a list means "has none".
  - `pub fn matches(card: &Card, f: &Filter, today: jiff::civil::Date) -> bool`
  - `pub fn entries_after<'a>(entries: &'a [ActivityEntry], last_id: Option<&str>) -> &'a [ActivityEntry]` in `activity.rs`

Semantics: the fields are ANDed together, and values within one list are ORed. `text` matches the title or description, case-insensitively. A card is in `tags` if any of its tags is listed (`None` = the card has no tags). Overdue = `due < today`. Next7Days = `today <= due <= today + 7 days`. A card is touched by Claude if `last_moved_by == Claude` or any comment's author is Claude. `entries_after` returns everything when `last_id` is `None` or no longer in the log (trimmed). Otherwise it returns the entries after that id.

- [ ] **Step 1: Write failing tests** in `search.rs`:
  - `empty_filter_matches_all`
  - `text_matches_title_or_description_case_insensitive`
  - `priority_none_means_no_priority`: a filter of `[None]` matches a card without a priority and rejects one with `p1`.
  - `lists_or_within_and_across`: types `[t1, t2]` with tags `[g1]` matches a t2 card tagged g1, and rejects a t2 card without g1.
  - `due_filters`: today 2026-12-11. Due 12-10 is Overdue. 12-18 is Next7Days, but 12-19 is not. No due date is NoDate.
  - `touched_by_claude_via_move_or_comment`

  In `activity.rs`:
  - `entries_after_unknown_id_returns_all`
  - `entries_after_returns_tail`: given ids a, b, c, `Some("b")` returns `[c]`.
- [ ] **Step 2:** `cargo test -p kanban-core search entries_after`. Expected: does not compile (`search` missing).
- [ ] **Step 3:** Implement as specified.
- [ ] **Step 4:** `cargo test -p kanban-core`. Expected: all pass.
- [ ] **Step 5:** Commit `feat(core): card filter and activity tail`.

---

### Task 2: MCP server skeleton, access levels, lookups, first read tools

**Files:**
- Modify: `crates/kanban/Cargo.toml` (deps from Tech Stack; `rust-version = "1.91"`, also in `kanban-core/Cargo.toml`), `crates/kanban/src/main.rs`, `crates/kanban/src/prefs.rs`
- Create: `crates/kanban/src/mcp/{mod.rs, access.rs, resolve.rs, out.rs, tools.rs}`

**Interfaces:**
- Consumes: `Store::open(dir, Author::Claude)`, `Store::list_boards`, `Store::load_board`, `Prefs::load(dir)`.
- Produces:
  - `prefs.rs`:
    - `#[derive(Default)] pub enum Level { ReadOnly, #[default] Edit, Full }` (serde `snake_case`)
    - `#[derive(Default)] pub struct McpPrefs { pub level: Level, pub hidden_boards: Vec<String> }`
    - `Prefs.mcp: McpPrefs`, with `#[serde(default)]` so old prefs files still load
  - `access.rs`:
    - `pub const READ_TOOLS: &[&str]` (7 names)
    - `pub const DELETE_TOOLS: &[&str]` (7 names)
    - `pub fn allowed(level: Level, tool: &str) -> bool`: anything in neither list is a write tool.
  - `resolve.rs`. Each returns `Result<_, String>`, and the error is the user-facing sentence:
    - `pub fn board(store: &Store, hidden: &[String], key: &str) -> Result<String /*id*/, String>`
    - `pub fn column(b: &Board, key: &str) -> Result<String, String>`
    - `pub fn card(b: &Board, key: &str) -> Result<String, String>`
    - `pub fn entry(s: &Settings, kind: EntryKind, key: &str) -> Result<String, String>`
  - `mod.rs`:
    - `pub struct Server { store: Store, dir: PathBuf, router: ToolRouter<Server> }`
    - `pub fn Server::new(dir: PathBuf) -> Result<Server, String>`
    - `pub fn run() -> !`: builds a tokio runtime, serves on `rmcp::transport::stdio()`, waits, and exits 0 or 1.
    - `#[cfg(test)] pub async fn test_client(dir: &Path) -> RunningService<RoleClient, ()>`: an in-process server and client over `tokio::io::duplex`, using the pattern in rmcp's `tests/test_tool_macros.rs`.
  - `out.rs`:
    - `BoardOut { id, name, columns: Vec<ColumnOut>, types, priorities, tags: Vec<EntryOut> }`
    - `ColumnOut { id, name, wip_limit, cards: Vec<CardOut> }`
    - `CardOut { id, title, column, r#type, priority: Option<String /*name*/>, tags: Vec<String /*names*/>, due, checklist: Option<String /*"2/5"*/>, comments: usize }`
    - `CardFull` = `CardOut` + `description`, `checklist_items`, `comment_list`, `linked_doc`
    - `EntryOut { id, name, color }`
    - Use `skip_serializing_if` for empty or `None` fields to keep results short.
  - Tools in this task: `list_boards` → `[{id,name}]`, `get_board{board}` → `BoardOut`, `get_card{board, card}` → `CardFull`.

`ServerHandler` is implemented by hand, not with `#[tool_handler]`. `list_tools` returns `router.list_all()` filtered by `allowed(prefs.mcp.level, name)`. `call_tool` re-reads `Prefs::load(dir)`, refuses a forbidden tool with "Kanban's access level for Claude doesn't allow <tool>. Change it in the app's Connect Claude window.", and otherwise dispatches through the router. Pass the current hidden list to the tools through a field the tool reads, or re-read prefs inside `resolve::board`; either is fine.

- [ ] **Step 1: Write failing tests.** In `access.rs`:
  - `edit_level_hides_delete_tools`: Edit allows `move_card`, not `delete_card`.
  - `read_only_allows_only_reads`
  - `tool_lists_cover_every_tool`: every name the router lists is either a read, a write or a delete tool, and the router has **34** tools once Task 5 is done. Until Task 5, assert that every listed name is classified, and leave a `// count = 34 after Task 5` note.

  In `resolve.rs`:
  - `id_wins_over_name`
  - `name_is_case_insensitive`
  - `ambiguous_name_lists_ids`: the error contains both ids.
  - `hidden_board_is_unknown`: the error equals the unknown-board error for a made-up name.

  In `mod.rs` (`#[tokio::test]` via `test_client` on a tempdir seeded with `Store::create_board("Work", Preset::Software)`):
  - `lists_tools_by_level`: default prefs show `get_board` and `move_card` and hide `delete_card`. After writing prefs with `full`, `delete_card` appears.
  - `get_board_returns_columns_and_names`: the JSON parses, has the "Work" columns, and shows type names rather than ids.
- [ ] **Step 2:** `cargo test -p kanban mcp`. Expected: does not compile.
- [ ] **Step 3:** Implement. `main.rs`: `Some("mcp") => mcp::run()`.
- [ ] **Step 4:** `cargo test -p kanban`. Expected: all pass, including the stage 2 tests.
- [ ] **Step 5:** Commit `feat(mcp): server skeleton, access levels, board reads`.

---

### Task 3: Remaining read tools

**Files:** Modify `crates/kanban/src/mcp/tools.rs` and `out.rs`.

**Interfaces:**
- Consumes: `search::{Filter, DueFilter, matches}`, `ops::docs::{list_docs, read_doc}`, `BoardCtx.archive`.
- Produces tools:
  - `search_cards{board, text?, priorities?, types?, tags?, due?: "overdue"|"next_7_days"|"no_date", touched_by_claude?}` → `[CardOut]`. Entry names are resolved to ids, and the name `"none"` maps to `None`.
  - `list_archive{board}` → `[{id,title,archived_at,from_column}]`
  - `list_docs{board}` → `[title]`
  - `read_doc{board, title}` → `{title, markdown}`

- [ ] **Step 1: Write failing tests** (via `test_client`):
  - `search_by_priority_name_and_text`
  - `search_unknown_tag_name_is_error`
  - `list_archive_after_archiving`
  - `read_doc_round_trip`: create the page with `Store::execute(WriteDoc)`, then read it.
- [ ] **Step 2:** Run. Expected: FAIL (unknown tool).
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p kanban mcp`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(mcp): search, archive and doc reads`.

---

### Task 4: Board, column and card write tools

**Files:** Modify `crates/kanban/src/mcp/tools.rs`.

**Interfaces:**
- Consumes: `Store::{execute, create_board}`, `Op::*`, `Card::new`, `Column` (as stage 1 builds it in `presets::default_columns`).
- Produces tools, each returning `{"done": <entry.text>, ...ids}`:
  - `create_board{name, preset?: "software"|"personal"|"simple"}`: the default preset is `simple`. Returns the id.
  - `rename_board{board, name}`
  - `add_column{board, name, position?}`: appends when no position is given. Returns the id.
  - `rename_column{board, column, name}`
  - `move_column{board, column, position}`
  - `set_wip_limit{board, column, limit: u32 | null}`: 0 is refused with "WIP limit must be 1 or more, or null to clear".
  - `create_card{board, column, title, description?, type?, priority?, tags?, due?, position?}`: one `Op::AddCard`, with the card's fields set before adding. Returns the id.
  - `update_card{board, card, title?, description?, type?, priority?, tags?, color?, due?, checklist?, linked_doc?}`: one `Op::UpdateCard` with a `CardPatch`. JSON `null` clears a field and an absent field leaves it alone. Use the same `double_option` approach as `CardPatch`.
  - `move_card{board, card, column, position?}`: appends to the end by default. Positions are 0-based in the target column, as the column looks before the move.
  - `add_comment{board, card, text}`
  - `archive_card{board, card}`
  - `restore_card{board, card, column?, position?}`: the card is looked up in the archive.

Positions are 0-based everywhere and clamped to the end. Dates are `YYYY-MM-DD`; an invalid date is an error, not a panic. All of these are write tools.

- [ ] **Step 1: Write failing tests:**
  - `create_card_by_names_is_claudes`: the card exists, `last_moved_by == Claude` after a `move_card`, and the activity log's last entry has `by == Claude`.
  - `update_card_null_clears_due`
  - `move_card_position_and_append`
  - `set_wip_limit_zero_refused`
  - `edits_are_undoable_by_user`: `Store::open(dir, Author::User).undo(board, last_entry.id)` restores the card's column.
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p kanban mcp`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(mcp): board, column and card edits`.

---

### Task 5: Entry, doc and delete tools

**Files:** Modify `crates/kanban/src/mcp/tools.rs` and `access.rs`.

**Interfaces:**
- Produces tools:
  - `add_priority|add_type|add_tag{board, name, color?, icon?}`: the default color is the next palette color, as the card editor's `new_entry` picks it. `icon` applies to types only.
  - `update_priority|update_type|update_tag{board, entry, name?, color?, icon?}`
  - `write_doc{board, title, markdown}` and `append_to_doc{board, title, markdown}`. Append reads the page (or `""`), joins with `"\n\n"`, and does one `WriteDoc`.
  - Delete tools:
    - `delete_card{board, card}` → `Op::RemoveCard`
    - `delete_column{board, column}`: a non-empty column is refused with "Column <name> still has N cards; move or archive them first".
    - `delete_board{board}` → `Store::delete_board` (Recycle Bin)
    - `delete_doc{board, title}` → `WriteDoc{text: None}`
    - `delete_priority|delete_type|delete_tag{board, entry}`
- The three `*_priority|type|tag` variants share one helper per action, parameterized by `EntryKind`.

- [ ] **Step 1: Write failing tests:**
  - `router_has_34_tools`: turn Task 2's note into the assertion.
  - `forbidden_call_refused_even_if_unlisted`: with level `edit`, calling `delete_card` directly returns an error mentioning "Connect Claude", and the card still exists.
  - `delete_column_nonempty_refused`
  - `append_to_doc_creates_then_appends`
  - `add_tag_then_use_by_name`
- [ ] **Step 2:** Run. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test -p kanban`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(mcp): entries, docs and delete tools`.

---

### Task 6: Heartbeat and the real stdio process

**Files:**
- Create: `crates/kanban/src/mcp/status.rs`, `crates/kanban/tests/mcp_stdio.rs`
- Modify: `crates/kanban/src/mcp/mod.rs`

**Interfaces:**
- Produces:
  - `#[derive(Default, Serialize, Deserialize)] pub struct McpStatus { pub clients: Vec<ClientSeen> }`
  - `pub struct ClientSeen { pub name: String, pub version: String, pub last_seen: Timestamp }`
  - `pub fn record(dir: &Path, name: &str, version: &str, now: Timestamp) -> Result<(), StorageError>`: read-modify-write of `<data>/mcp-status.json` with `save_json`. It replaces the entry with the same name and keeps at most 10 entries, newest first.
  - `pub fn load(dir: &Path) -> McpStatus`: a missing or bad file gives the default.
  - `pub fn connected_recently(s: &McpStatus, now: Timestamp) -> Option<&ClientSeen>`: the newest entry seen within **15 minutes**.

The server calls `record` when a client initializes (name and version from `peer_info().client_info`, or `"unknown"`), and on a tool call if its last write was over **30 s** ago. Record failures are ignored, because the heartbeat is status only.

- [ ] **Step 1: Write failing tests:**
  - In `status.rs`: `record_replaces_same_client_and_caps`, `connected_recently_uses_15_minutes`
  - In `tests/mcp_stdio.rs`: `real_process_round_trip` spawns `env!("CARGO_BIN_EXE_kanban")` with arg `mcp` and `KANBAN_DATA_DIR` set to a tempdir, through rmcp's `TokioChildProcess`. It runs `create_board` and `create_card`, then `list_all_tools().len() == 27` (34 minus 7 delete tools at the default level). It then asserts that `mcp-status.json` names the client and that the board folder holds the card.
- [ ] **Step 2:** Run `cargo test -p kanban --test mcp_stdio`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5:** Commit `feat(mcp): heartbeat and stdio process test`.

---

### Task 7: The app reloads on disk changes and highlights Claude's

**Files:**
- Create: `crates/kanban/src/app/watch.rs`, `crates/kanban/src/app/reload.rs`
- Modify: `crates/kanban/src/app/{mod.rs, anim.rs, board_view.rs}`

**Interfaces:**
- Consumes: `activity::{read, entries_after}`, `Store::write_id()`, `Store::undo`, `UndoTarget::Board`.
- Produces:
  - `watch.rs`:
    - `pub enum DiskEvent { Board(String), Boards, Status, Prefs }`
    - `pub fn classify_path(data_dir: &Path, path: &Path) -> Option<DiskEvent>`. It ignores `*.tmp`, `*.lock` and `*.bak`. `<dir>/<id>/…` gives `Board(id)`, `boards.json` gives `Boards`, `mcp-status.json` gives `Status`, and `prefs.json` gives `Prefs`.
    - `pub fn subscription(dir: PathBuf) -> Subscription<Vec<DiskEvent>>`: uses `Subscription::run_with(dir, …)` around `notify_debouncer_mini::new_debouncer(Duration::from_millis(200), …)` watching `dir` recursively, and yields deduplicated events per debounce batch.
  - `reload.rs`:
    - `pub fn changed_cards(old: &Board, new: &Board) -> Vec<String>`: ids of cards that are new, moved to another column or index, or have any field changed.
    - `pub enum Source { Own, Claude(Vec<ActivityEntry>), Outside }`
    - `pub fn classify(new_entries: &[ActivityEntry], own_write_id: &str) -> Source`. Entries written by our own `write_id` alone give `Own`. Any entry with `by == Claude` gives `Claude` with those entries. Otherwise, or with no entries at all, the result is `Outside`.
  - `anim.rs`:
    - `pub fn glow(&mut self, card_id: String, now: Instant)` and `pub fn glow_amount(&self, card_id: &str, now: Instant) -> f32` (1 → 0 over 1100 ms). Several cards can glow at once, kept in a `Vec`. `is_animating` covers glows.
  - `App` fields:
    - `last_entry: Option<String>`: the newest activity id seen for the current board, set on select and on every reload.
    - `reload_pending: bool`
    - `mcp_status: McpStatus`
  - `Message::Disk(Vec<DiskEvent>)`

Behaviour of `Disk`:
- `Boards` → `refresh_boards()`.
- `Status` → reload `mcp_status`.
- `Prefs` → reload `prefs.mcp` only. Don't overwrite UI prefs mid-session.
- `Board(id)` for the current board:
  - If `!drag.is_idle()` or `editing != Editing::None`, set `reload_pending` and stop. The pending reload runs when the drag ends (drop or cancel) or the edit commits or cancels.
  - Otherwise, load the board. If it equals `ctx`, only advance `last_entry`, with no toast. If it differs, read the new entries with `entries_after` and classify them:
    - `Own`: silent.
    - `Claude`: glow every card in `changed_cards` and push one toast per entry (at most 3, with the newest last). The toast text is `"Claude: " + entry.text`, and its Undo is `UndoTarget::Board`.
    - `Outside`: one grey toast, "Changed outside the app", with no Undo and no glow.
- `Board(id)` for another board refreshes the sidebar names only.

`board_view.rs`: a glowing card gets a `#a78bfa` shadow with `blur_radius = 18 * glow_amount` and a border of the same color with alpha = `glow_amount`. The existing "Claude" tag already shows from `last_moved_by`.

> Ruling taken in planning: the spec's "card glides to its new place" is **not** built. Stage 2 has no card position tweening (only the slot gap and the lift settle), and adding FLIP for remote moves means measuring card rects. The glow, the tag and the toast carry the cue. Cost: Claude's moves jump rather than glide.

- [ ] **Step 1: Write failing tests:**
  - In `watch.rs`: `classify_paths` (board file, `.tmp` ignored, `boards.json`, a nested `docs/x.md` gives `Board`)
  - In `reload.rs`: `changed_cards_detects_move_edit_and_new`, `classify_own_claude_outside`
  - In `app/mod.rs` (`review_fixes`-style module `disk_reload`):
    - `own_write_is_silent`: `run_op` a move, then `update(Disk([Board(id)]))`. No new toast beyond the op's own, and no glow.
    - `claude_change_glows_and_toasts_with_undo`: a second `Store` with `Author::Claude` moves a card, then `Disk`. The card glows, and the toast starts with "Claude:" and undoes the move when used.
    - `outside_change_is_grey_without_undo`: write `board.json` directly, renaming a card.
    - `reload_waits_for_drag`: start a card drag, a Claude change arrives, the board is unchanged. Release the drag and the change is applied, and the dropped card's move is also applied.
- [ ] **Step 2:** Run `cargo test -p kanban watch reload disk_reload`. Expected: FAIL.
- [ ] **Step 3:** Implement. Add `watch::subscription(store.data_dir())` to `App::subscription`, always on. It's event-driven, so there's no polling.
- [ ] **Step 4:** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS and clean.
- [ ] **Step 5:** Commit `feat(app): reload on disk changes, Claude glow and toasts`.

---

### Task 8: Safe Claude Desktop config merge

**Files:** Create `crates/kanban/src/mcp/connect.rs`.

**Interfaces:**
- Produces:
  - `#[derive(Debug, PartialEq, thiserror::Error)] pub enum MergeError { #[error("…isn't valid JSON…")] InvalidJson(String), #[error("…mcpServers isn't an object…")] NotAnObject, #[error(transparent)] Io(String) }`
  - `pub fn server_entry(exe: &Path) -> serde_json::Value`: `{"command": exe, "args": ["mcp"]}`
  - `pub fn snippet(exe: &Path) -> String`: pretty `{"mcpServers":{"kanban":…}}` for manual pasting
  - `pub fn merge(existing: Option<&str>, exe: &Path) -> Result<String, MergeError>`: `None` or whitespace-only becomes `{"mcpServers":{}}`. The root must be an object. It adds or replaces only `mcpServers.kanban` and preserves key order (`preserve_order`). Output is pretty with 2-space indent and a trailing newline.
  - `pub fn desktop_configs(appdata: &Path, localappdata: &Path) -> Vec<PathBuf>`: `appdata/Claude/claude_desktop_config.json` if `appdata/Claude` exists, plus each `localappdata/Packages/Claude_*/LocalCache/Roaming/Claude/claude_desktop_config.json` whose `Claude` folder exists.
  - `pub fn install(config: &Path, exe: &Path) -> Result<(), MergeError>`: read, `merge`, copy the old file to `claude_desktop_config.json.bak` if it existed, then `atomic_write`. On a merge error nothing is written, not even the `.bak`.

> Ruling taken in planning: "formatting preserved as far as practical" means key order and 2-space pretty printing are kept, but comments and custom spacing are not (`serde_json` doesn't keep them). JSON with comments doesn't parse, so it is refused, not rewritten.

- [ ] **Step 1: Write failing tests:**
  - `missing_file_creates_servers`
  - `empty_file_creates_servers`
  - `other_servers_kept`: `{"mcpServers":{"git":{…}},"theme":"dark"}` keeps `git` and `theme`, in order.
  - `existing_kanban_replaced`
  - `invalid_json_refused_untouched`: through `install` on a tempfile. The bytes are identical afterwards and no `.bak` exists.
  - `non_object_servers_refused`
  - `install_writes_backup`
  - `finds_both_installs`: a fake appdata with `Claude/` and a fake localappdata with `Packages/Claude_abc123/LocalCache/Roaming/Claude/` give 2 paths, and neither present gives 0.
- [ ] **Step 2:** Run `cargo test -p kanban connect`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run again. Expected: PASS.
- [ ] **Step 5:** Commit `feat(mcp): safe Claude Desktop config merge`.

---

### Task 9: Connect Claude window

**Files:**
- Create: `crates/kanban/src/app/connect.rs`
- Modify: `crates/kanban/src/app/{mod.rs, sidebar.rs}`

**Interfaces:**
- Consumes: `mcp::connect::*`, `mcp::status::{load, connected_recently}`, `Prefs.mcp`, `Level`.
- Produces:
  - `pub enum Tab { Desktop, Code, Other }`
  - `pub struct State { tab: Tab, result: Option<Result<String, String>>, testing: bool }`
  - `pub enum Msg { Tab(Tab), SetUp, Copy(String), Test, Tested(Result<usize, String>), Level(Level), ToggleBoard(String), Close }`
  - `Modal::Connect(connect::State)`
  - `Message::{OpenConnect, Connect(connect::Msg)}`
  - `App.claude_dirs: (PathBuf, PathBuf)`: appdata and localappdata from the environment, replaced in tests.

Window content:
- **Status line:**
  - Connected: "Connected: <client name>, last request <ago>", using card_editor's `ago`.
  - Otherwise: "Not connected yet".
  - A **Test connection** button runs `Task::perform`, which spawns `current_exe() mcp` with `TokioChildProcess`, then calls `list_all_tools()` and `cancel()`. It shows "Works: N tools available" or the error.
- **Tabs:**
  - Claude Desktop:
    - A **Set it up for me** button. It runs `install` for each path from `desktop_configs`.
    - Result line, success: "Set up <standard|Microsoft Store> Claude Desktop. Restart Claude Desktop to connect."
    - Result line, no install: "Claude Desktop isn't installed for this user".
    - Result line, error: the error text.
    - The `snippet` JSON is shown with a Copy button.
  - Claude Code: the two commands, each with a Copy button (`iced::clipboard::write`).
  - Other apps: the command `<exe>`, the argument `mcp`, and the generic snippet.
- **Access section:**
  - Three radio-style chips: Read only / Edit, but never delete / Full access.
  - A checklist of boards: checked = visible. Unchecking adds the board id to `hidden_boards`.
  - Every change saves prefs at once.

Sidebar: the bottom row is a pill.
- **"Claude connected"** (accent dot) when `connected_recently` is true.
- Otherwise **"Connect Claude"**.
- Either one opens the window.

The exe path shown is `std::env::current_exe()`.

- [ ] **Step 1: Write failing tests** (in `connect.rs`, driving `App::update`):
  - `level_change_saves_prefs`: choose Full, and `Prefs::load(dir).mcp.level == Full`.
  - `toggle_board_hides_and_unhides`
  - `set_up_writes_each_found_config`: `claude_dirs` point at temp folders with both installs, and both files contain `mcpServers.kanban.args == ["mcp"]`.
  - `set_up_without_claude_says_so`
  - `pill_reflects_status`: a status recorded 1 min ago gives "Claude connected", and 20 min ago gives "Connect Claude". Test the label function `sidebar::claude_pill_label(&McpStatus, now) -> &'static str`.
- [ ] **Step 2:** Run `cargo test -p kanban connect`. Expected: FAIL.
- [ ] **Step 3:** Implement. Esc closes the window (it joins the existing Escape order as a modal).
- [ ] **Step 4:** `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS and clean.
- [ ] **Step 5:** Commit `feat(app): Connect Claude window and status pill`.
- [ ] **Step 6: Manual check** (the owner's screen, by hand or with permission):
  1. In the window, Claude Code tab: run the copied command in a terminal.
  2. Ask Claude Code to "move a card to Done" on a scratch data folder.
  3. The open app glows the card, toasts "Claude: …", and Undo puts it back.
  4. Record the result in the ledger.
