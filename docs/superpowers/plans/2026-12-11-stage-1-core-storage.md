# Kanban Stage 1 — Core model, storage and undo — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A tested Rust library, `kanban-core`, that holds the whole Kanban data model, saves it safely to plain files shared by two processes, and records every change with its inverse so any change (yours or Claude's) can be undone, even after a restart.

**Architecture:** One Cargo workspace. This stage creates only `crates/kanban-core`, a library with no UI. Every mutation is an `Op` value. `ops::apply` performs it and returns the inverse `Op`. `Store` wraps each op in a board lock, a load-apply-save cycle and an activity-log append. Later stages add the Iced app (stage 2) and the `kanban mcp` server (stage 3), and both call `Store::execute` only.

**Tech Stack:** Rust (edition 2024, rust-version 1.88), serde 1.0.230 + serde_json 1.0.157, jiff 1.1.1 (feature `serde`), fd-lock 4.0.4, nanoid 0.5.0, trash 5.4.0, thiserror 2.0.21. Dev: tempfile 3.27.0.

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md` (read §6 in full before starting; §6.5 is the undo contract)

**Later plans:** one per design stage (§10). Stage 2 (board UI) is written after this stage lands, against the real `kanban-core` API.

## Global Constraints

- Windows 10 (19045)+ is the only target. Paths use `std::path`, never string concatenation.
- `iced` is pinned to `=0.14.0` when it's added in stage 2. Nothing in `kanban-core` may depend on iced.
- Every save is atomic (write temp file → rename over the original), and the previous version is kept as `<file>.bak` (spec §6.1).
- The GUI never holds unsaved changes. Each op is saved immediately (§6.1).
- **One lock per board:** `boards/<id>/board.lock` covers `board.json`, `archive.json`, `activity.jsonl` and `docs/`. `<data>/boards.lock` covers `boards.json` and the root `activity.jsonl` (§6.4).
- A change is Claude's only when written with `Author::Claude` (§6.4).
- Activity is kept for **90 days or 5,000 entries per board, whichever is larger** (§6.5).
- Colors are a palette name (`violet blue cyan green yellow orange red pink slate`) or `#rrggbb` (§5.1). Icons are `builtin:<name>` or `custom:<id>` (§6.3).
- No network access in this crate.

## Review Focus

1. **Corrupt or hand-edited `board.json`** (a bad git merge, a half-written file from a crash): load must fall back to `board.json.bak`, and must **never** save over the corrupt file. If both are bad it returns an error and leaves both files untouched. → Task 2 tests `load_falls_back_to_bak` and `corrupt_without_bak_is_error_and_untouched`.
2. **Two processes writing at once** (GUI and `kanban mcp`): no lost update and no torn file. → Task 6 test `two_processes_never_lose_writes`.
3. **Undo after the world moved on** (the card's column was deleted, the card was deleted, or undo was already done): it must do the closest safe thing or refuse with a reason, and never clobber unrelated later changes. → Task 7 tests `undo_move_when_column_gone_goes_to_first_column`, `undo_update_on_deleted_card_is_gone_error`, `undo_twice_is_already_undone_error`, `undo_keeps_unrelated_later_change`.
4. **Doc titles that aren't legal Windows file names** (`a/b`, `CON`, `notes.`, `what?`) or that collide after cleaning. → Task 5 tests `sanitize_title_cases` and `rename_collision_gets_suffix`.
5. **Garbage lines in `activity.jsonl`** (a hand edit or a crash mid-append): reading skips the bad line and keeps the rest, and appending still works. → Task 6 test `activity_skips_bad_lines`.

---

## File Structure

```
Cargo.toml                         workspace root (members = ["crates/*"])
.gitignore                         target/, .superpowers/
crates/kanban-core/
  Cargo.toml
  src/lib.rs                       pub mod + re-exports
  src/ids.rs                       new_id()
  src/model.rs                     Board, Column, Card, Settings, Entry, Layout, ArchivedCard, Author…
  src/presets.rs                   Preset enum → Settings, default columns
  src/storage.rs                   atomic_write, load_json (with .bak fallback), Lock
  src/ops/mod.rs                   Op enum, BoardCtx, apply(), OpError
  src/ops/cards.rs                 card + column ops
  src/ops/settings.rs              entry/settings/layout/rename ops
  src/ops/docs.rs                  doc ops + sanitize_title
  src/describe.rs                  human activity text for an op
  src/activity.rs                  ActivityEntry, append, read, trim
  src/store.rs                     Store: data dir, boards index, execute, board-level ops
  src/undo.rs                      Store::undo, last_undoable
  tests/two_process.rs             cross-process contention test
```

---

### Task 1: Workspace, model types and presets

**Files:**
- Create: `Cargo.toml`, `.gitignore`, `crates/kanban-core/Cargo.toml`, `crates/kanban-core/src/{lib.rs,ids.rs,model.rs,presets.rs}`
- Test: inline `#[cfg(test)]` in `model.rs` and `presets.rs`

**Interfaces:**
- Produces:
  - `ids::new_id() -> String`: 10 chars from `0-9a-z` (nanoid with that alphabet).
  - `model::Author { User, Claude }`, serialized `"user"`/`"claude"`.
  - `model::Entry { id: String, name: String, color: String, icon: Option<String> }` is used for priorities, types and tags. The order in the Vec is the order shown (and, for priorities, the importance).
  - `model::Settings { priorities: Vec<Entry>, types: Vec<Entry>, tags: Vec<Entry> }`
  - `model::EntryKind { Priority, Type, Tag }` and `Settings::list_mut(kind) -> &mut Vec<Entry>`, `Settings::list(kind) -> &Vec<Entry>`.
  - `model::Layout { mode: LayoutMode, per_row: u8, card_width: CardWidth, card_height: CardHeight }`, with `LayoutMode { Row, Wrap, Stack }`, `CardWidth { S, M, L, Xl }`, `CardHeight { Compact, Comfortable, Tall }`. `Default` = Row / 3 / M / Comfortable. Serde lowercase.
  - `model::ChecklistItem { text: String, done: bool }`
  - `model::Comment { id: String, author: Author, text: String, at: jiff::Timestamp }`
  - `model::Card { id, title: String, description: String, card_type: Option<String> (serde rename "type"), priority: Option<String>, tags: Vec<String>, color: Option<String>, due: Option<jiff::civil::Date>, checklist: Vec<ChecklistItem>, comments: Vec<Comment>, linked_doc: Option<String>, last_moved_by: Author, created: Timestamp, updated: Timestamp }` and `Card::new(title: &str, now: Timestamp) -> Card`.
  - `model::Column { id, name: String, color: String, icon: Option<String>, wip_limit: Option<u32>, cards: Vec<Card> }`
  - `model::Board { id, name: String, icon: Option<String>, settings: Settings, layout: Layout, columns: Vec<Column> }`, with `Board::find_card(&self, card_id) -> Option<(usize, usize)>` (column index, card index) and `Board::column_index(&self, column_id) -> Option<usize>`.
  - `model::ArchivedCard { card: Card, archived_at: Timestamp, from_column_id: String, from_column_name: String }`
  - `presets::Preset { Software, Personal, Simple }` (Default = Software), `Preset::settings(self) -> Settings` (fresh ids each call), `presets::default_columns() -> Vec<Column>`.
  - All model structs derive `Debug, Clone, PartialEq, Serialize, Deserialize`. `#[serde(default)]` is on optional and Vec fields, so a hand-written `board.json` that leaves them out still loads.

- [ ] **Step 1: Create the workspace.** Run `git init` in `G:\Repositories\Kanban`. Root `Cargo.toml` is `[workspace] members = ["crates/*"] resolver = "3"`. `.gitignore` holds `target/` and `.superpowers/`. The crate `Cargo.toml` lists the dependency versions from the header (jiff with `features = ["serde"]`, serde with `derive`), `edition = "2024"`, `rust-version = "1.88"`.

- [ ] **Step 2: Write the failing tests**

```rust
// model.rs
#[test] fn board_round_trips_json() {
    let now = jiff::Timestamp::now();
    let mut b = Board { id: "b1".into(), name: "x".into(), icon: None,
        settings: crate::presets::Preset::Software.settings(), layout: Layout::default(),
        columns: crate::presets::default_columns() };
    b.columns[0].cards.push(Card::new("hello", now));
    let s = serde_json::to_string(&b).unwrap();
    assert!(s.contains("\"type\":null") || s.contains("\"type\""));
    assert_eq!(serde_json::from_str::<Board>(&s).unwrap(), b);
}
#[test] fn minimal_hand_written_card_loads() {
    let c: Card = serde_json::from_str(r#"{"id":"c1","title":"t","last_moved_by":"user",
        "created":"2026-12-11T00:00:00Z","updated":"2026-12-11T00:00:00Z"}"#).unwrap();
    assert!(c.tags.is_empty() && c.due.is_none() && c.card_type.is_none());
}
#[test] fn ids_are_10_lowercase_alnum() {
    let id = crate::ids::new_id();
    assert_eq!(id.len(), 10);
    assert!(id.chars().all(|c| c.is_ascii_digit() || c.is_ascii_lowercase()));
}
// presets.rs
#[test] fn software_preset_matches_spec() {
    let s = Preset::Software.settings();
    let n = |v: &Vec<Entry>| v.iter().map(|e| e.name.as_str()).collect::<Vec<_>>();
    assert_eq!(n(&s.priorities), ["Urgent", "High", "Medium", "Low"]);
    assert_eq!(n(&s.types), ["Task", "Feature", "Bug", "Docs", "Research"]);
    assert!(s.tags.is_empty());
    assert_eq!(s.types[2].icon.as_deref(), Some("builtin:bug"));
}
#[test] fn personal_and_simple_presets() {
    let p = Preset::Personal.settings();
    assert_eq!(p.priorities.iter().map(|e| &*e.name).collect::<Vec<_>>(), ["Today", "This week", "Someday"]);
    assert_eq!(p.types.iter().map(|e| &*e.name).collect::<Vec<_>>(), ["Errand", "Bill", "Idea"]);
    let s = Preset::Simple.settings();
    assert_eq!(s.priorities.len(), 2); assert!(s.types.is_empty());
}
#[test] fn default_columns_are_todo_doing_done() {
    assert_eq!(default_columns().iter().map(|c| &*c.name).collect::<Vec<_>>(), ["To Do", "Doing", "Done"]);
}
```

- [ ] **Step 3: Run** `cargo test -p kanban-core`. Expected: compile errors / FAIL.

- [ ] **Step 4: Implement the types above.** Preset values (from the prototype; the icons are Lucide names):
  - **Software:** priorities Urgent/red, High/orange, Medium/yellow, Low/blue. Types Task/slate/`builtin:diamond`, Feature/violet/`builtin:sparkles`, Bug/red/`builtin:bug`, Docs/cyan/`builtin:pencil`, Research/yellow/`builtin:search`.
  - **Personal:** priorities Today/red, This week/yellow, Someday/slate. Types Errand/green/`builtin:house`, Bill/orange/`builtin:mail`, Idea/violet/`builtin:lightbulb`.
  - **Simple:** priorities High/red, Low/blue. No types.
  - All presets have no tags. `default_columns()`: To Do/blue, Doing/yellow, Done/green, with no WIP limits. *(Plan call: the spec doesn't name the default columns.)*

- [ ] **Step 5: Run** `cargo test -p kanban-core`. Expected: 6 passed.

- [ ] **Step 6: Commit.** `git add -A && git commit -m "feat(core): workspace, data model and presets"` (the spec and this plan are included in the first commit).

---

### Task 2: Atomic storage and locks

**Files:**
- Create: `crates/kanban-core/src/storage.rs`
- Test: inline

**Interfaces:**
- Produces:
  - `storage::StorageError` (thiserror): `Io(std::io::Error)`, `Corrupt { path: PathBuf, detail: String }`, `NotFound(PathBuf)`.
  - `storage::atomic_write(path: &Path, bytes: &[u8]) -> Result<(), StorageError>`: if `path` exists, copy it to `<path>.bak` first, then write `<path>.tmp`, `sync_all`, and `std::fs::rename` it over `path`. Creates parent directories.
  - `storage::load_json<T: DeserializeOwned>(path: &Path) -> Result<T, StorageError>`: parse `path`. If it's missing, return `NotFound`. If it doesn't parse, try `<path>.bak`. If that parses, return its value **without writing anything**. If both fail, return `Corrupt` for the main path.
  - `storage::save_json<T: Serialize>(path, value) -> Result<(), StorageError>`: pretty JSON, then `atomic_write`.
  - `storage::Lock`: `Lock::acquire(lock_path: &Path) -> Result<LockGuard, StorageError>`. It opens or creates the file, takes an exclusive `fd_lock::RwLock` write lock (blocking), and releases it on drop. Keep the `RwLock<File>` and the guard together in one owned struct (`Box` the RwLock so the guard's borrow stays valid, or use `fd_lock`'s owned pattern). The lock file's contents are never read.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn atomic_write_keeps_previous_as_bak() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("board.json");
    atomic_write(&p, b"one").unwrap(); atomic_write(&p, b"two").unwrap();
    assert_eq!(std::fs::read(&p).unwrap(), b"two");
    assert_eq!(std::fs::read(d.path().join("board.json.bak")).unwrap(), b"one");
    assert!(!d.path().join("board.json.tmp").exists());
}
#[test] fn load_falls_back_to_bak() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("x.json");
    save_json(&p, &vec![1, 2]).unwrap(); save_json(&p, &vec![3]).unwrap(); // bak = [1,2]
    std::fs::write(&p, b"{ broken").unwrap();
    assert_eq!(load_json::<Vec<i32>>(&p).unwrap(), vec![1, 2]);
    assert_eq!(std::fs::read(&p).unwrap(), b"{ broken"); // untouched
}
#[test] fn corrupt_without_bak_is_error_and_untouched() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("x.json");
    std::fs::write(&p, b"nope").unwrap();
    assert!(matches!(load_json::<Vec<i32>>(&p), Err(StorageError::Corrupt { .. })));
    assert_eq!(std::fs::read(&p).unwrap(), b"nope");
}
#[test] fn missing_is_not_found() {
    let d = tempfile::tempdir().unwrap();
    assert!(matches!(load_json::<Vec<i32>>(&d.path().join("no.json")), Err(StorageError::NotFound(_))));
}
#[test] fn lock_is_exclusive_across_handles() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("board.lock");
    let g = Lock::acquire(&p).unwrap();
    let (tx, rx) = std::sync::mpsc::channel(); let p2 = p.clone();
    std::thread::spawn(move || { let _g = Lock::acquire(&p2).unwrap(); tx.send(()).unwrap(); });
    assert!(rx.recv_timeout(std::time::Duration::from_millis(200)).is_err());
    drop(g);
    assert!(rx.recv_timeout(std::time::Duration::from_secs(2)).is_ok());
}
```

- [ ] **Step 2: Run** `cargo test -p kanban-core storage`. Expected: FAIL (not defined).
- [ ] **Step 3: Implement `storage.rs`** as specified in Interfaces.
- [ ] **Step 4: Run** `cargo test -p kanban-core storage`. Expected: 5 passed.
- [ ] **Step 5: Commit** `feat(core): atomic json storage with .bak fallback and file locks`.

---

### Task 3: Op model, card and column ops

**Files:**
- Create: `crates/kanban-core/src/ops/mod.rs`, `crates/kanban-core/src/ops/cards.rs`
- Test: inline in `cards.rs`

**Interfaces:**
- Consumes: the model from Task 1.
- Produces:
  - `ops::BoardCtx { board: Board, archive: Vec<ArchivedCard>, docs_dir: PathBuf }`
  - `ops::OpError` (thiserror): `CardNotFound(String)`, `ColumnNotFound(String)`, `EntryNotFound(String)`, `DocNotFound(String)`, `ColumnNotEmpty(String)`, `Invalid(String)`, `Io(String)`.
  - `ops::Op`: serde `#[serde(tag = "op", rename_all = "snake_case")]`. This task adds:
    - `AddColumn { column: Column, index: usize }` / `RemoveColumn { column_id }` (error `ColumnNotEmpty` if it has cards)
    - `UpdateColumn { column_id, patch: ColumnPatch }`
    - `MoveColumn { column_id, to_index: usize }`
    - `AddCard { column_id, index: usize, card: Card }` / `RemoveCard { card_id }`
    - `UpdateCard { card_id, patch: CardPatch }`
    - `MoveCard { card_id, to_column: String, to_index: usize }`
    - `Batch { ops: Vec<Op> }`
  - `ColumnPatch { name: Option<String>, color: Option<String>, icon: Option<Option<String>>, wip_limit: Option<Option<u32>> }` and `CardPatch { title, description: Option<String>, card_type, priority, color, linked_doc: Option<Option<String>>, tags: Option<Vec<String>>, due: Option<Option<Date>>, checklist: Option<Vec<ChecklistItem>> }`. `None` means unchanged. Both derive `Default`, and serde skips `None`.
  - `ops::apply(ctx: &mut BoardCtx, op: &Op, by: Author, now: Timestamp) -> Result<Option<Op>, OpError>`. It returns the inverse (`None` only for ops that can't be undone). A failed op leaves `ctx` unchanged. `Batch` applies in order, and on error rolls back the already-applied ops using their inverses before returning the error. Its inverse is `Batch` of the inverses in reverse order.
  - Rules:
    - Indexes are clamped to the valid range.
    - The inverse of a patch contains only the fields the patch set, holding their old values.
    - `MoveCard` and `AddCard` set `last_moved_by = by`.
    - Any card mutation sets `updated = now`.
    - **Undo tolerance:** if `MoveCard`'s `to_column` no longer exists, move to the first column. If there are no columns, return `ColumnNotFound`. `AddCard` falls back the same way.

- [ ] **Step 1: Write the failing tests** (helper `ctx()` builds a BoardCtx with `default_columns()` and two cards `a`,`b` in "To Do").

```rust
#[test] fn move_card_and_inverse_round_trip() {
    let mut c = ctx(); let before = c.board.clone();
    let doing = c.board.columns[1].id.clone();
    let inv = apply(&mut c, &Op::MoveCard { card_id: "a".into(), to_column: doing.clone(), to_index: 0 }, Author::Claude, now()).unwrap().unwrap();
    assert_eq!(c.board.columns[1].cards[0].id, "a");
    assert_eq!(c.board.columns[1].cards[0].last_moved_by, Author::Claude);
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(c.board.columns[0].cards.iter().map(|x| &*x.id).collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(c.board.columns.len(), before.columns.len());
}
#[test] fn move_to_missing_column_goes_to_first() {
    let mut c = ctx();
    apply(&mut c, &Op::MoveCard { card_id: "b".into(), to_column: "gone".into(), to_index: 99 }, Author::User, now()).unwrap();
    assert_eq!(c.board.columns[0].cards.last().unwrap().id, "b");
}
#[test] fn update_card_inverse_only_touches_patched_fields() {
    let mut c = ctx();
    let inv = apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { title: Some("new".into()), ..Default::default() } }, Author::User, now()).unwrap().unwrap();
    let Op::UpdateCard { patch, .. } = &inv else { panic!() };
    assert_eq!(patch.title.as_deref(), Some("a")); assert!(patch.description.is_none());
}
#[test] fn remove_nonempty_column_fails_and_changes_nothing() {
    let mut c = ctx(); let before = c.board.clone(); let id = c.board.columns[0].id.clone();
    assert!(matches!(apply(&mut c, &Op::RemoveColumn { column_id: id }, Author::User, now()), Err(OpError::ColumnNotEmpty(_))));
    assert_eq!(c.board, before);
}
#[test] fn remove_card_inverse_restores_position() {
    let mut c = ctx();
    let inv = apply(&mut c, &Op::RemoveCard { card_id: "a".into() }, Author::User, now()).unwrap().unwrap();
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(c.board.columns[0].cards[0].id, "a");
}
#[test] fn failed_batch_rolls_back() {
    let mut c = ctx(); let before = c.board.clone(); let doing = c.board.columns[1].id.clone();
    let r = apply(&mut c, &Op::Batch { ops: vec![
        Op::MoveCard { card_id: "a".into(), to_column: doing, to_index: 0 },
        Op::RemoveCard { card_id: "nope".into() } ] }, Author::User, now());
    assert!(r.is_err()); assert_eq!(c.board, before);
}
#[test] fn move_column_and_wip_patch() {
    let mut c = ctx(); let done = c.board.columns[2].id.clone();
    apply(&mut c, &Op::MoveColumn { column_id: done.clone(), to_index: 0 }, Author::User, now()).unwrap();
    assert_eq!(c.board.columns[0].id, done);
    let inv = apply(&mut c, &Op::UpdateColumn { column_id: done.clone(), patch: ColumnPatch { wip_limit: Some(Some(3)), ..Default::default() } }, Author::User, now()).unwrap().unwrap();
    assert_eq!(c.board.columns[0].wip_limit, Some(3));
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(c.board.columns[0].wip_limit, None);
}
#[test] fn op_json_is_tagged() {
    let s = serde_json::to_string(&Op::RemoveCard { card_id: "a".into() }).unwrap();
    assert_eq!(s, r#"{"op":"remove_card","card_id":"a"}"#);
}
```

- [ ] **Step 2: Run** `cargo test -p kanban-core ops`. Expected: FAIL.
- [ ] **Step 3: Implement** `Op`, the patch types, `BoardCtx`, `OpError` and `apply` for these variants. `apply` matches on `op` and dispatches to `cards::apply_*` functions. Variants added in Tasks 4 and 5 are dispatched to their own modules.
- [ ] **Step 4: Run** `cargo test -p kanban-core ops`. Expected: 8 passed.
- [ ] **Step 5: Commit** `feat(core): ops with inverses for cards and columns`.

---

### Task 4: Comments, archive, settings, layout and rename ops

**Files:**
- Create: `crates/kanban-core/src/ops/settings.rs`
- Modify: `crates/kanban-core/src/ops/mod.rs` (new variants), `crates/kanban-core/src/ops/cards.rs` (comments, archive)
- Test: inline

**Interfaces:**
- Produces new `Op` variants:
  - `AddComment { card_id, comment: Comment }` / `RemoveComment { card_id, comment_id }`
  - `ArchiveCard { card_id }`: moves the card to `ctx.archive` with `archived_at = now` and the from-column. Its inverse is `RestoreCard`.
  - `RestoreCard { card_id, to_column: Option<String>, to_index: Option<usize> }`: `None` means the original column (or the first column if that's gone), at the end. Its inverse is `ArchiveCard`.
  - `PurgeArchived { card_id }`: inverse `None` (can't be undone, spec §6.5).
  - `AddEntry { kind: EntryKind, entry: Entry, index: usize, restore_on: Vec<String> }`: `restore_on` lists card ids to re-point at this entry (for type and priority, set the field; for a tag, push it). `#[serde(default)]` on `restore_on`.
  - `RemoveEntry { kind, entry_id }`: clears the entry from every card that uses it. Its inverse is `AddEntry` with those card ids in `restore_on` and the old index.
  - `UpdateEntry { kind, entry_id, name: Option<String>, color: Option<String>, icon: Option<Option<String>> }`
  - `MoveEntry { kind, entry_id, to_index }`
  - `SetSettings { settings: Settings }`: replaces all three lists. Card references to ids no longer present are cleared. The inverse is `Batch[SetSettings(old), UpdateCard patches restoring the cleared refs]`. Applying a preset in the UI is `SetSettings { settings: preset.settings() }`.
  - `SetLayout { layout: Layout }`, `RenameBoard { name: String }`, `SetBoardIcon { icon: Option<String> }`
- Validation: `SetLayout` with `per_row` outside `2..=6` → `Invalid`. A color that isn't a palette name or `#rrggbb` → `Invalid` (applies to `UpdateColumn`, `UpdateCard`, entries). Add `model::is_valid_color(&str) -> bool` and call it from every op that sets a color.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn archive_restore_round_trip_to_original_column() {
    let mut c = ctx(); let doing = c.board.columns[1].id.clone();
    apply(&mut c, &Op::MoveCard { card_id: "a".into(), to_column: doing.clone(), to_index: 0 }, Author::User, now()).unwrap();
    let inv = apply(&mut c, &Op::ArchiveCard { card_id: "a".into() }, Author::Claude, now()).unwrap().unwrap();
    assert_eq!(c.archive[0].from_column_id, doing); assert!(c.board.find_card("a").is_none());
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(c.board.find_card("a").unwrap().0, 1); assert!(c.archive.is_empty());
}
#[test] fn restore_when_column_gone_goes_to_first() {
    let mut c = ctx(); let done = c.board.columns[2].id.clone();
    apply(&mut c, &Op::MoveCard { card_id: "a".into(), to_column: done.clone(), to_index: 0 }, Author::User, now()).unwrap();
    apply(&mut c, &Op::ArchiveCard { card_id: "a".into() }, Author::User, now()).unwrap();
    apply(&mut c, &Op::RemoveColumn { column_id: done }, Author::User, now()).unwrap();
    apply(&mut c, &Op::RestoreCard { card_id: "a".into(), to_column: None, to_index: None }, Author::User, now()).unwrap();
    assert_eq!(c.board.find_card("a").unwrap().0, 0);
}
#[test] fn purge_has_no_inverse() {
    let mut c = ctx();
    apply(&mut c, &Op::ArchiveCard { card_id: "a".into() }, Author::User, now()).unwrap();
    assert!(apply(&mut c, &Op::PurgeArchived { card_id: "a".into() }, Author::User, now()).unwrap().is_none());
}
#[test] fn removing_used_priority_clears_cards_and_undo_restores() {
    let mut c = ctx(); let p = c.board.settings.priorities[1].id.clone();
    apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { priority: Some(Some(p.clone())), ..Default::default() } }, Author::User, now()).unwrap();
    let inv = apply(&mut c, &Op::RemoveEntry { kind: EntryKind::Priority, entry_id: p.clone() }, Author::User, now()).unwrap().unwrap();
    assert_eq!(c.board.columns[0].cards[0].priority, None);
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(c.board.columns[0].cards[0].priority, Some(p.clone()));
    assert_eq!(c.board.settings.priorities[1].id, p);
}
#[test] fn set_settings_clears_dangling_refs_and_undo_restores() {
    let mut c = ctx(); let t = c.board.settings.types[2].id.clone();
    apply(&mut c, &Op::UpdateCard { card_id: "b".into(), patch: CardPatch { card_type: Some(Some(t.clone())), ..Default::default() } }, Author::User, now()).unwrap();
    let inv = apply(&mut c, &Op::SetSettings { settings: Preset::Simple.settings() }, Author::User, now()).unwrap().unwrap();
    assert_eq!(c.board.columns[0].cards[1].card_type, None);
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(c.board.columns[0].cards[1].card_type, Some(t));
}
#[test] fn comment_add_and_undo() {
    let mut c = ctx();
    let cm = Comment { id: "m1".into(), author: Author::Claude, text: "```ps1\nls\n```".into(), at: now() };
    let inv = apply(&mut c, &Op::AddComment { card_id: "a".into(), comment: cm }, Author::Claude, now()).unwrap().unwrap();
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert!(c.board.columns[0].cards[0].comments.is_empty());
}
#[test] fn invalid_layout_and_color_rejected() {
    let mut c = ctx();
    let bad = Layout { per_row: 9, ..Default::default() };
    assert!(matches!(apply(&mut c, &Op::SetLayout { layout: bad }, Author::User, now()), Err(OpError::Invalid(_))));
    let col = c.board.columns[0].id.clone();
    assert!(apply(&mut c, &Op::UpdateColumn { column_id: col, patch: ColumnPatch { color: Some("#12345".into()), ..Default::default() } }, Author::User, now()).is_err());
    assert!(crate::model::is_valid_color("#a78bfa") && crate::model::is_valid_color("pink"));
}
```

- [ ] **Step 2: Run** `cargo test -p kanban-core ops`. Expected: the new tests FAIL.
- [ ] **Step 3: Implement** the variants and `is_valid_color`.
- [ ] **Step 4: Run** `cargo test -p kanban-core`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(core): archive, comments, settings and layout ops`.

---

### Task 5: Doc ops

**Files:**
- Create: `crates/kanban-core/src/ops/docs.rs`
- Modify: `crates/kanban-core/src/ops/mod.rs`
- Test: inline (tempdir as `docs_dir`)

**Interfaces:**
- Produces:
  - `docs::sanitize_title(title: &str) -> String`: replace `< > : " / \ | ? *` and control characters with `-`, trim trailing dots and spaces, and turn an empty result into `Untitled`. If the stem (case-insensitive) is `CON PRN AUX NUL COM1-9 LPT1-9`, append `_`. Truncate to 120 chars.
  - `docs::doc_path(docs_dir, title) -> PathBuf` = `docs_dir/<sanitize_title(title)>.md`.
  - `docs::list_docs(docs_dir) -> Result<Vec<String>, OpError>`: the file stems of `*.md`, sorted case-insensitively.
  - `docs::read_doc(docs_dir, title) -> Result<String, OpError>` (`DocNotFound` if missing).
  - `Op::WriteDoc { title: String, text: Option<String> }`: `Some` means write (atomic) and `None` means delete. The inverse is `WriteDoc` with the previous text (`None` if the page didn't exist).
  - `Op::RenameDoc { from: String, to: String }`: the destination name gets ` (2)`, ` (3)`… appended if it's taken. The inverse renames back from the **actual** destination name. Card `linked_doc` values equal to `from` are updated to the new name, and the inverse restores them.
  - Doc text is stored byte-for-byte. Don't normalize line endings.

- [ ] **Step 1: Write the failing tests**

```rust
#[test] fn sanitize_title_cases() {
    assert_eq!(sanitize_title("a/b"), "a-b");
    assert_eq!(sanitize_title("what?"), "what-");
    assert_eq!(sanitize_title("notes. "), "notes");
    assert_eq!(sanitize_title("CON"), "CON_");
    assert_eq!(sanitize_title("   "), "Untitled");
}
#[test] fn write_doc_inverse_restores_previous_text_exactly() {
    let mut c = ctx_with_docs();
    apply(&mut c, &Op::WriteDoc { title: "Guide".into(), text: Some("v1\r\n| t |".into()) }, Author::User, now()).unwrap();
    let inv = apply(&mut c, &Op::WriteDoc { title: "Guide".into(), text: Some("v2".into()) }, Author::Claude, now()).unwrap().unwrap();
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(read_doc(&c.docs_dir, "Guide").unwrap(), "v1\r\n| t |");
}
#[test] fn undo_of_new_doc_deletes_it() {
    let mut c = ctx_with_docs();
    let inv = apply(&mut c, &Op::WriteDoc { title: "New".into(), text: Some("x".into()) }, Author::User, now()).unwrap().unwrap();
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert!(list_docs(&c.docs_dir).unwrap().is_empty());
}
#[test] fn rename_collision_gets_suffix() {
    let mut c = ctx_with_docs();
    for t in ["A", "B"] { apply(&mut c, &Op::WriteDoc { title: t.into(), text: Some(t.into()) }, Author::User, now()).unwrap(); }
    apply(&mut c, &Op::UpdateCard { card_id: "a".into(), patch: CardPatch { linked_doc: Some(Some("A".into())), ..Default::default() } }, Author::User, now()).unwrap();
    let inv = apply(&mut c, &Op::RenameDoc { from: "A".into(), to: "B".into() }, Author::User, now()).unwrap().unwrap();
    assert_eq!(list_docs(&c.docs_dir).unwrap(), ["B", "B (2)"]);
    assert_eq!(c.board.columns[0].cards[0].linked_doc.as_deref(), Some("B (2)"));
    apply(&mut c, &inv, Author::User, now()).unwrap();
    assert_eq!(list_docs(&c.docs_dir).unwrap(), ["A", "B"]);
    assert_eq!(c.board.columns[0].cards[0].linked_doc.as_deref(), Some("A"));
}
```

- [ ] **Step 2: Run** `cargo test -p kanban-core docs`. Expected: FAIL.
- [ ] **Step 3: Implement `docs.rs`.** Writes go through `storage::atomic_write`.
- [ ] **Step 4: Run** `cargo test -p kanban-core`. Expected: all pass.
- [ ] **Step 5: Commit** `feat(core): doc page ops with lossless inverse`.

---

### Task 6: Activity log and Store

**Files:**
- Create: `crates/kanban-core/src/activity.rs`, `crates/kanban-core/src/describe.rs`, `crates/kanban-core/src/store.rs`, `crates/kanban-core/tests/two_process.rs`
- Test: inline + `tests/two_process.rs`

**Interfaces:**
- Consumes: `storage::*`, `ops::{apply, Op, BoardCtx}`.
- Produces:
  - `activity::ActivityEntry { id: String, at: Timestamp, by: Author, write_id: String, text: String, card_id: Option<String>, kind: String, op: Op, inverse: Option<Op>, undoes: Option<String> }`. `kind` is the op tag (`"move_card"`…) or `"undo"`.
  - `activity::append(path, &ActivityEntry) -> Result<(), StorageError>`: one JSON line plus `\n`, opened in append mode.
  - `activity::read(path) -> Result<Vec<ActivityEntry>, StorageError>`: skips lines that don't parse, and a missing file gives an empty Vec.
  - `activity::trim(path, now: Timestamp) -> Result<usize, StorageError>`: keep an entry if it's among the last 5,000 **or** newer than 90 days. Rewrite atomically and return the count removed.
  - `describe::describe(op: &Op, before: &BoardCtx) -> (String, Option<String>)` returns human text and the card id. Exact formats (curly quotes):
    - `Moved “{title}” from {from} to {to}` (same column: `Reordered “{title}” in {col}`)
    - `Created “{title}” in {col}`, `Deleted “{title}”`, `Edited “{title}”`, `Commented on “{title}”`
    - `Archived “{title}”`, `Restored “{title}”`, `Deleted “{title}” forever`
    - `Added column {name}`, `Removed column {name}`, `Moved column {name} to position {n}` (1-based), `Changed column {name}`
    - `Added {kind} {name}`, `Removed {kind} {name}`, `Changed {kind} {name}`, `Reordered {kind}s` (kind = priority/type/tag)
    - `Replaced priorities, types and tags`, `Changed layout`, `Renamed board to {name}`, `Changed board icon`
    - `Edited doc {title}` / `Created doc {title}` / `Deleted doc {title}`, `Renamed doc {from} to {to}`
    - `Batch` → `{n} changes`.
  - `store::Store`:
    - `Store::open(data_dir: PathBuf, by: Author) -> Result<Store, StoreError>` creates the dir, sets `write_id = new_id()`, and creates `boards.json` (`{"order": []}`) if it's missing.
    - `store.write_id() -> &str`, `store.data_dir() -> &Path`, `store.board_dir(id) -> PathBuf`
    - `list_boards() -> Result<Vec<(String /*id*/, String /*name*/)>, StoreError>` in index order. It skips ids whose folder is missing.
    - `load_board(id) -> Result<BoardCtx, StoreError>` loads `board.json` + `archive.json` (missing archive = empty) without locking.
    - `execute(board_id, op: Op) -> Result<ActivityEntry, StoreError>`: takes the board lock, loads, computes `describe` on the pre-state, `apply`, saves `board.json` and `archive.json` (only the files that changed), appends the entry with `by`, `write_id`, op and inverse, and returns it. On error nothing is written.
    - `create_board(name: &str, preset: Preset) -> Result<String, StoreError>`, `delete_board(id) -> Result<(), StoreError>` (`trash::delete` on the folder), `move_board(id, to_index) -> Result<(), StoreError>`. All three run under `boards.lock` and append to `<data>/activity.jsonl` with root ops `RootOp { CreateBoard { id }, DeleteBoard { id, index }, MoveBoard { id, to_index }, RestoreBoard { id, index } }`. Inverses: Create→Delete, Delete→Restore (via `trash::os_limited::list()` filtered by original path, then `restore_all`), Move→Move.
  - `store::StoreError` (thiserror): `Storage(#[from] StorageError)`, `Op(#[from] OpError)`, `BoardNotFound(String)`, `AlreadyUndone(String)`, `NotUndoable(String)`, `Trash(String)`.

- [ ] **Step 1: Write the failing tests**

```rust
// store.rs
#[test] fn execute_saves_and_logs_with_inverse() {
    let d = tempfile::tempdir().unwrap(); let s = Store::open(d.path().into(), Author::Claude).unwrap();
    let b = s.create_board("Proj", Preset::Software).unwrap();
    let col = s.load_board(&b).unwrap().board.columns[0].id.clone();
    let e = s.execute(&b, Op::AddCard { column_id: col, index: 0, card: Card::new("Write docs", jiff::Timestamp::now()) }).unwrap();
    assert_eq!(e.text, "Created “Write docs” in To Do"); assert_eq!(e.by, Author::Claude);
    assert!(matches!(e.inverse, Some(Op::RemoveCard { .. })));
    assert_eq!(s.load_board(&b).unwrap().board.columns[0].cards[0].title, "Write docs");
    assert_eq!(activity::read(&s.board_dir(&b).join("activity.jsonl")).unwrap().len(), 1);
}
#[test] fn failed_execute_writes_nothing() {
    let d = tempfile::tempdir().unwrap(); let s = Store::open(d.path().into(), Author::User).unwrap();
    let b = s.create_board("P", Preset::Simple).unwrap();
    let before = std::fs::read(s.board_dir(&b).join("board.json")).unwrap();
    assert!(s.execute(&b, Op::RemoveCard { card_id: "x".into() }).is_err());
    assert_eq!(std::fs::read(s.board_dir(&b).join("board.json")).unwrap(), before);
    assert!(activity::read(&s.board_dir(&b).join("activity.jsonl")).unwrap().is_empty());
}
#[test] fn boards_list_in_order_and_move() {
    let d = tempfile::tempdir().unwrap(); let s = Store::open(d.path().into(), Author::User).unwrap();
    let a = s.create_board("A", Preset::Simple).unwrap(); let b = s.create_board("B", Preset::Simple).unwrap();
    s.move_board(&b, 0).unwrap();
    assert_eq!(s.list_boards().unwrap(), vec![(b, "B".into()), (a, "A".into())]);
}
// activity.rs
#[test] fn activity_skips_bad_lines() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("activity.jsonl");
    append(&p, &sample_entry("1")).unwrap();
    std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"{garbage\n").unwrap();
    append(&p, &sample_entry("2")).unwrap();
    assert_eq!(read(&p).unwrap().iter().map(|e| &*e.id).collect::<Vec<_>>(), ["1", "2"]);
}
#[test] fn trim_keeps_last_5000_or_90_days() {
    // 6000 entries: first 1000 are 100 days old, rest are 1 day old → keeps 5000
    // then: 6000 entries all 1 day old → keeps 6000 (inside 90 days)
}
```

  Write the two `trim_keeps_last_5000_or_90_days` scenarios with real loops, asserting `trim` returns 1000 and then 0.

```rust
// tests/two_process.rs: re-exec pattern
#[test] fn two_processes_never_lose_writes() {
    // parent: create store + board with one column; spawn 2 children of this same test exe
    // (std::env::current_exe, args ["--exact", "child_writer", "--nocapture", "--include-ignored"],
    //  env KANBAN_TEST_DIR, KANBAN_TEST_BOARD, KANBAN_TEST_TAG=c1|c2); each child executes 50 AddCard ops.
    // wait both; assert board has exactly 100 cards, 50 per tag, and activity has 100 entries, and board.json parses.
}
#[test] #[ignore] fn child_writer() { /* reads env, loops 50 × store.execute(AddCard) */ }
```

- [ ] **Step 2: Run** `cargo test -p kanban-core`. Expected: the new tests FAIL.
- [ ] **Step 3: Implement** `activity.rs`, `describe.rs` and `store.rs`. In `execute`, hold the `LockGuard` from before `load` until after the activity append.
- [ ] **Step 4: Run** `cargo test -p kanban-core`. Expected: all pass, including `two_processes_never_lose_writes`. Run it 3 times to rule out flakiness: `cargo test -p kanban-core --test two_process` ×3.
- [ ] **Step 5: Commit** `feat(core): store with locked execute, activity log and board index`.

---

### Task 7: Undo from history

**Files:**
- Create: `crates/kanban-core/src/undo.rs`
- Test: inline

**Interfaces:**
- Consumes: `Store`, `activity::*`, `ops::apply`.
- Produces:
  - `Store::undo(&self, board_id, entry_id) -> Result<ActivityEntry, StoreError>`: under the board lock, find the entry.
    - Error `NotUndoable` if `inverse` is `None`.
    - Error `AlreadyUndone` if a later entry has `undoes == Some(entry_id)` that isn't itself undone.
    - Otherwise apply the `inverse` with the undo-tolerance rules from Task 3. Log a new entry with `kind: "undo"`, `undoes: Some(entry_id)`, `op: <the inverse>`, `inverse: Some(<the original op>)` and text `Undid: {original text}`.
    - Redo is undoing that undo entry: it's allowed, and its text is `Redid: {original text}`.
  - `Store::last_undoable(&self, board_id, by: Author) -> Result<Option<ActivityEntry>, StoreError>`: the newest entry by `by` that has an inverse, isn't an undo, and isn't already undone. Used for Ctrl+Z.
  - `Store::last_redoable(&self, board_id, by: Author) -> Result<Option<ActivityEntry>, StoreError>`: the newest undo entry by `by` that isn't itself undone and has no newer non-undo entry by `by` after it. Used for Ctrl+Shift+Z.
  - `Store::undo_root(&self, entry_id)`: the same for root activity (board create, delete, move).

- [ ] **Step 1: Write the failing tests.** Helper `setup_as(by: Author) -> (TempDir, Store, String /*board*/, Vec<String> /*column ids*/)` creates a Software board and adds cards with fixed ids `a`, `b` to To Do via `execute`. `setup()` = `setup_as(Author::User)`. Test helpers in Tasks 3–5 (`ctx()`, `ctx_with_docs()`, `now()`) likewise build cards with fixed ids `a`, `b` in the first column.

```rust
#[test] fn claude_change_undone_by_user_after_restart() {
    let (d, claude, b, cols) = setup_as(Author::Claude);
    let e = claude.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[2].clone(), to_index: 0 }).unwrap();
    drop(claude);
    let user = Store::open(d.path().into(), Author::User).unwrap(); // "restart"
    user.undo(&b, &e.id).unwrap();
    assert_eq!(user.load_board(&b).unwrap().board.find_card("a").unwrap().0, 0);
}
#[test] fn undo_keeps_unrelated_later_change() {
    let (_d, s, b, cols) = setup();
    let e1 = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
    s.execute(&b, Op::UpdateCard { card_id: "b".into(), patch: CardPatch { title: Some("B!".into()), ..Default::default() } }).unwrap();
    s.undo(&b, &e1.id).unwrap();
    let ctx = s.load_board(&b).unwrap();
    assert_eq!(ctx.board.find_card("a").unwrap().0, 0);
    assert_eq!(ctx.board.columns[0].cards.iter().find(|c| c.id == "b").unwrap().title, "B!");
}
#[test] fn undo_move_when_column_gone_goes_to_first_column() {
    let (_d, s, b, cols) = setup();
    s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
    let e = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[2].clone(), to_index: 0 }).unwrap();
    s.execute(&b, Op::RemoveColumn { column_id: cols[1].clone() }).unwrap();
    s.undo(&b, &e.id).unwrap();
    assert_eq!(s.load_board(&b).unwrap().board.find_card("a").unwrap().0, 0);
}
#[test] fn undo_update_on_deleted_card_is_gone_error() {
    let (_d, s, b, _) = setup();
    let e = s.execute(&b, Op::UpdateCard { card_id: "a".into(), patch: CardPatch { title: Some("x".into()), ..Default::default() } }).unwrap();
    s.execute(&b, Op::RemoveCard { card_id: "a".into() }).unwrap();
    assert!(matches!(s.undo(&b, &e.id), Err(StoreError::Op(OpError::CardNotFound(_)))));
}
#[test] fn undo_twice_is_already_undone_error() {
    let (_d, s, b, cols) = setup();
    let e = s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
    s.undo(&b, &e.id).unwrap();
    assert!(matches!(s.undo(&b, &e.id), Err(StoreError::AlreadyUndone(_))));
}
#[test] fn ctrl_z_then_ctrl_shift_z() {
    let (_d, s, b, cols) = setup();
    s.execute(&b, Op::MoveCard { card_id: "a".into(), to_column: cols[1].clone(), to_index: 0 }).unwrap();
    let last = s.last_undoable(&b, Author::User).unwrap().unwrap();
    let u = s.undo(&b, &last.id).unwrap(); assert!(u.text.starts_with("Undid: Moved"));
    let r = s.last_redoable(&b, Author::User).unwrap().unwrap(); assert_eq!(r.id, u.id);
    let rr = s.undo(&b, &r.id).unwrap(); assert!(rr.text.starts_with("Redid: Moved"));
    assert_eq!(s.load_board(&b).unwrap().board.find_card("a").unwrap().0, 1);
}
#[test] fn purge_is_not_undoable() {
    let (_d, s, b, _) = setup();
    s.execute(&b, Op::ArchiveCard { card_id: "a".into() }).unwrap();
    let e = s.execute(&b, Op::PurgeArchived { card_id: "a".into() }).unwrap();
    assert!(matches!(s.undo(&b, &e.id), Err(StoreError::NotUndoable(_))));
}
#[test] fn undo_board_create_and_move() {
    // create board → undo_root → list_boards empty (folder in Recycle Bin).
    // two boards, move → undo_root → original order.
}
```

  Write `undo_board_create_and_move` in full with the asserts described in its comments. Don't test restoring from the Recycle Bin in CI, since it changes the real Recycle Bin: mark `undo_board_delete_restores_from_bin` `#[ignore]` with a comment saying to run it manually.

- [ ] **Step 2: Run** `cargo test -p kanban-core undo`. Expected: FAIL.
- [ ] **Step 3: Implement `undo.rs`.**
- [ ] **Step 4: Run** `cargo test -p kanban-core`. Expected: all pass. Then run once manually: `cargo test -p kanban-core -- --ignored undo_board_delete_restores_from_bin`. Expected: PASS.
- [ ] **Step 5: Run** `cargo clippy -p kanban-core -- -D warnings`. Expected: no warnings.
- [ ] **Step 6: Commit** `feat(core): undo and redo from activity history`.

---

## Done when

- `cargo test -p kanban-core` passes on Windows, including `two_processes_never_lose_writes` three times in a row.
- Every `Op` variant has at least one round-trip test (apply → inverse → back to the original state), except `PurgeArchived`.
- No UI, MCP or network code exists yet. Stage 2's plan is written next, against this API.
