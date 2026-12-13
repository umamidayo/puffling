# Working together, part 1: shared rules. Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `kanban-core` can order, fit, merge and replay several people's changes, with no network, no database and no new looks.

**Architecture:** Pages and files move behind a `Shelf` trait, so the same `apply` runs on a folder (app) and in memory or a database (server). A new `sync` module holds the change message, the pure merge and fitting rules, the server's decision (`Referee`) and the app's state (`Mirror`). Everything is a plain function or struct tested in memory.

**Tech Stack:** Rust 2024, serde, jiff, nanoid, as already in `kanban-core`. No new dependencies.

**Spec:** `docs/superpowers/specs/2026-12-13-collaboration-design.md` (§4 to §7 and §11).

**Comes after:** the links and media work is committed on `redesign`; it changes `model.rs`, `ops/cards.rs`, `ops/docs.rs`, `ops/mod.rs` and `markdown.rs` too. Later parts, each with its own plan: 2 the server, 3 sending and receiving, 4 the screens, 5 files, AI access and who's here, 6 the trial.

## Global Constraints

- Working alone stays exactly as it is: every existing test passes unchanged, and a local board saved again has the same bytes as before. New fields use `#[serde(default, skip_serializing_if = …)]`.
- `apply(ctx, op, by, now)` keeps its signature; the app and the MCP program aren't touched in this part.
- No new dependencies. The crate must also build for Linux (`trash` stays behind `Folder` and `store.rs`).
- Comments only for a why the code can't show. Shortcuts as `shortcut: <limit>, <when to upgrade>`.
- Test builds: `cargo test -p kanban-core --target-dir target/film`.
- Commits on `redesign`, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. No merge, no push.

## Review Focus

1. The same change arrives twice, the second time after others were applied: same answer, applied once (Task 7).
2. Two people edit paragraphs directly next to each other: both count, no clash (Task 3).
3. A page with Windows line ends, or no line end at its end, is merged: no paragraph is glued to the next, and line ends stay as they were (Task 3).
4. A checklist from before ids existed has two items with the same text: ticking one never removes or ticks the other (Task 4).
5. A waiting change stops applying because of someone else's change, then applies again after a third one: it's shown again and not lost (Task 7).

---

### Task 1: Pages and files behind `Shelf`

**Files:**
- Create: `crates/kanban-core/src/shelf.rs`
- Modify: `crates/kanban-core/src/lib.rs`, `ops/mod.rs`, `ops/docs.rs`, `ops/files.rs`, `describe.rs`
- Test: in `shelf.rs`

**Interfaces:**
- Produces:
```rust
pub trait Shelf {
    fn titles(&self) -> Result<Vec<String>, OpError>;             // sorted ignoring case
    fn page(&self, title: &str) -> Result<String, OpError>;       // DocNotFound when missing
    fn put_page(&mut self, title: &str, text: Option<&str>) -> Result<(), OpError>; // None removes
    fn move_page(&mut self, from: &str, to: &str) -> Result<(), OpError>;
    fn files(&self) -> Vec<String>;
    fn bin_file(&mut self, name: &str) -> Result<(), OpError>;
    fn unbin_file(&mut self, name: &str) -> Result<(), OpError>;
}
pub struct Folder(pub PathBuf);      // the board's docs folder, exactly today's behaviour
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Memory { pub pages: BTreeMap<String, String>, pub files: BTreeSet<String>, pub binned: BTreeSet<String> }
pub struct Stamp<'a> { pub by: Author, pub who: Option<&'a str>, pub now: Timestamp }
pub fn apply_on(ctx: &mut BoardCtx, shelf: &mut dyn Shelf, op: &Op, stamp: &Stamp) -> Result<Option<Op>, OpError>; // ops/mod.rs
pub fn describe_on(op: &Op, before: &BoardCtx, shelf: &dyn Shelf) -> (String, Option<String>);                    // describe.rs
```
- `apply` and `describe` call these with `Folder(ctx.docs_dir.clone())`. `who` is carried but unused until Task 2.

- [ ] **Step 1: Write the failing test.** `both_shelves_behave_alike`: run the same list of ops on a `Folder` in a temp folder and on `Memory`, comparing after each op the result (inverse or error), `titles()` and every page's text. The ops: write "Guide", write "guide" (one page, not two), write "Notes" containing `[[Guide]]`, rename "Guide" to "Notes" (becomes "Notes (2)", and the link follows), rename to a title with `?`, remove a missing page, remove "Notes", and apply the last inverse.
- [ ] **Step 2: Run it.** `cargo test -p kanban-core --target-dir target/film shelf` → fails to compile: `shelf` doesn't exist.
- [ ] **Step 3: Implement.** Move the folder code of `write_doc`, `rename_doc`, `remove_file`, `restore_file` into `Folder`; the choice of a free name and the relinking stay in the op and use the trait. `Memory` compares titles and names with `to_lowercase()`, as Windows does, and keeps the spelling of the first write. A failed `Batch` must still reverse page changes on either shelf.
- [ ] **Step 4: Run all core tests.** Same command without `shelf` → all pass, none changed.
- [ ] **Step 5: Commit** `refactor(core): pages and files behind one small interface`.

### Task 2: People in the data

**Files:**
- Modify: `model.rs`, `activity.rs`, `ops/mod.rs` (`CardPatch`, `still_current`), `ops/cards.rs`, `store.rs`, `describe.rs`; constructors of `Card`, `Comment`, `CardPatch`, `ActivityEntry`, `ChecklistItem` across both crates
- Test: in `model.rs` and `ops/cards.rs`

**Interfaces:**
- Produces: `Card.people: Vec<String>`, `Card.last_moved_who: Option<String>`, `CardPatch.people: Option<Vec<String>>`, `Comment.who: Option<String>`, `ActivityEntry.who: Option<String>`, `ChecklistItem.id: Option<String>`; `pub fn sign(op: &mut Op, stamp: &Stamp)` in `ops/mod.rs`.

- [ ] **Step 1: Write the failing tests.**
  - `a_local_board_is_saved_as_before`: a board JSON written before this change (a checked-in string with a checklist, a comment and a moved card) read and written again equals the input exactly.
  - `a_move_is_signed`: `apply_on` with `who: Some("p1")` sets `last_moved_who == Some("p1")`; with `apply` it's `None`.
  - `nobody_signs_for_someone_else`: `sign` on `AddComment`, on `AddCard` holding comments, and on both inside a `Batch`, replaces `author`, `who` and `last_moved_who` with the stamp's. `RestoreCard` and undo of `RemoveCard` aren't signed this way: the caller passes the stored inverse, not the sender's.
- [ ] **Step 2: Run them** → fail to compile: no field `people`.
- [ ] **Step 3: Implement.** All new fields are skipped when empty. `describe` names the `people` field "people".
- [ ] **Step 4: Run** `cargo test --workspace --target-dir target/film` → all pass.
- [ ] **Step 5: Commit** `feat(core): who did it, who a card is for, and lasting checklist items`.

### Task 3: Merging text

**Files:**
- Create: `crates/kanban-core/src/sync/mod.rs`, `crates/kanban-core/src/sync/text.rs`
- Test: in `text.rs`

**Interfaces:**
- Consumes: `markdown::parse` (a block's raw text is `source` + `gap`).
- Produces:
```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Clash { pub block: usize, pub mine: String, pub theirs: String } // place in the merged text; "" = removed
pub struct Merged { pub text: String, pub clashes: Vec<Clash> }
pub fn merge_text(base: &str, mine: &str, now: &str) -> Merged;
```

The rule, which the tests alone don't settle:
1. Cut all three into blocks. Blocks are equal when their `source` is, whatever the blank lines after them.
2. Find the changes base→mine and base→now with a longest common subsequence, as replacements of a range of base blocks. A replacement of n blocks by n blocks is split into n single ones.
3. Changes whose base ranges don't overlap both count. Two insertions at one place both count, now's first. Two equal changes count once.
4. Overlapping different changes: now's stays, mine becomes a `Clash`.
5. When joining, a block that isn't last and has no line break after it gets the default separator, in now's kind of line ends.

- [ ] **Step 1: Write the failing tests.** With `m(base, mine, now)`:
  - `neighbours_both_count`: `"a\n\nb\n"`, mine `"A\n\nb\n"`, now `"a\n\nB\n"` → `"A\n\nB\n"`, no clash.
  - `both_add_at_one_place`: `"a\n"`, `"a\n\nmine\n"`, `"a\n\nnow\n"` → `"a\n\nnow\n\nmine\n"`.
  - `the_same_paragraph_clashes`: `"a\n"`, `"mine\n"`, `"now\n"` → text `"now\n"`, one clash `{ block: 0, mine: "mine", theirs: "now" }`.
  - `removed_here_changed_there`: `"a\n\nb\n"`, `"a\n"`, `"a\n\nB\n"` → text keeps `B`, clash with `mine: ""`.
  - `nothing_new_changes_nothing`: for samples with code fences holding blank lines, media lines, callouts, lists, tables, CRLF and no final line end: `m(x, x, y) == y` and `m(x, y, x) == y` byte for byte, with no clash.
  - `line_ends_and_last_line`: base `"a\r\n\r\nb"`, mine `"a\r\n\r\nb\r\n\r\nc"`, now `"A\r\n\r\nb"` → `"A\r\n\r\nb\r\n\r\nc"`.
  - `nothing_typed_disappears`: 2,000 seeded random edits of a 12-block page by both sides (change, add, remove, swap); every block that mine added or changed is in `text` or in a clash's `mine`, and every one of now's is in `text`.
- [ ] **Step 2: Run** `… sync::text` → fails to compile.
- [ ] **Step 3: Implement `merge_text`.** The table of the subsequence is quadratic: `shortcut: pages up to a few thousand blocks; a faster comparison once a page takes longer than 50 ms`. Trim equal blocks at both ends first.
- [ ] **Step 4: Run it** → passes.
- [ ] **Step 5: Commit** `feat(core): merge a page paragraph by paragraph`.

### Task 4: Merging lists

**Files:**
- Create: `crates/kanban-core/src/sync/list.rs`
- Test: in `list.rs`

**Interfaces:**
- Produces:
```rust
pub fn merge_set(was: &[String], mine: &[String], now: &[String]) -> Vec<String>; // tags, people, links
pub fn merge_checklist(was: &[ChecklistItem], mine: &[ChecklistItem], now: &[ChecklistItem]) -> Vec<ChecklistItem>;
pub fn give_ids(list: &mut [ChecklistItem]); // for items without one
```

Rules: what mine added against `was` is added after the item it follows in mine (at the end if that's gone); what mine removed goes; the order is mine's if now still has `was`'s order, otherwise now's. Checklist items are matched by id. Items without one are matched by text and by how many equal ones came before. For a matched item, text and tick are each mine's if mine changed them, otherwise now's. An item removed on one side and only ticked on the other stays removed; if its text was changed, it stays.

- [ ] **Step 1: Write the failing tests.** `both_add_a_tag` (`[x]`, `[x,a]`, `[x,b]` → `[x,b,a]`), `one_removes_one_adds`, `two_people_tick_two_items`, `tick_and_rename_of_one_item_both_count`, `twins_without_ids_stay_apart` (two items "Test", mine ticks the second: only the second is ticked), `a_removed_item_stays_removed_unless_reworded`, `reordering_survives_a_tick`.
- [ ] **Step 2: Run** → fails to compile. **Step 3: Implement.** **Step 4: Run** → passes.
- [ ] **Step 5: Commit** `feat(core): merge tags, people and checklists item by item`.

### Task 5: The change, and fitting it to a card

**Files:**
- Create: `crates/kanban-core/src/sync/change.rs`, `crates/kanban-core/src/sync/fit.rs`
- Test: in `fit.rs`

**Interfaces:**
- Consumes: `merge_text`, `merge_set`, `merge_checklist`.
- Produces:
```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub op: Op,
    /// What it replaced on the sender's board: the op's inverse. For a page, the text it was based on.
    pub was: Option<Op>,
    /// The last numbered change the sender had.
    pub seen: u64,
    /// For each card or column put somewhere, in the op's order: what it was put after (`None`: first).
    pub after: Vec<Option<String>>,
    /// Ids of the pages and files it names, by name.
    pub ids: BTreeMap<String, String>,
    pub at: Timestamp,
    pub ai: bool,
    /// The change this one takes back.
    pub undoes: Option<String>,
}
impl Change { pub fn new(op: Op, was: Option<Op>, seen: u64, after_apply: &BoardCtx, ai: bool, at: Timestamp) -> Change } // works out `after`
pub enum Thing { Card(String), Page(String), File(String) }
/// The last change to a thing by someone other than the sender: its number and who.
pub type Touched<'a> = &'a dyn Fn(&Thing) -> Option<(u64, String)>;
pub struct Replaced { pub card: String, pub value: CardPatch } // another's value the sender never saw
pub struct Fitted { pub op: Op, pub replaced: Vec<Replaced>, pub clashes: Vec<(Thing, Clash)> }
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Refusal { Gone { what: String }, ChangedSince { what: String, who: String }, NotShared, Invalid(String) }
pub fn fit(change: &Change, ctx: &BoardCtx, shelf: &dyn Shelf, touched: Touched) -> Result<Fitted, Refusal>;
```

Rules for this task:
- `UpdateCard`: tags, people, links and checklist are merged, the description goes through `merge_text` (its clashes name `Thing::Card`), other fields take the sender's value. A field goes into `replaced` when the board's value is neither the sender's old one nor the new one.
- `MoveCard`, `AddCard`, `RestoreCard`, `MoveColumn`, `AddColumn`: the index is worked out from `after`; if that neighbour isn't in the target column any more, the op's own index counts. A missing column is left to `apply` (the first column).
- A card that isn't on the board: `Gone` with its title from the archive, or else from `was`.
- `SetLayout` is `NotShared`.
- With `undoes`, a single-value field whose board value isn't the one being taken back is `ChangedSince`. Lists and text merge.
- A `Batch` is fitted op by op against a copy that has the earlier ones applied; one refusal refuses it all.

- [ ] **Step 1: Write the failing tests**, one for each rule and for each card row of the design's §6 table: `different_fields_both_count`, `the_last_title_wins_and_the_other_is_reported`, `an_unchanged_board_reports_nothing`, `a_card_lands_after_its_neighbour`, `a_lost_neighbour_falls_back_to_the_number`, `first_stays_first`, `a_change_to_an_archived_card_is_refused`, `a_card_for_a_lost_column_goes_to_the_first`, `my_layout_is_not_shared`, `undo_refuses_a_value_changed_since`, `undo_of_a_tag_keeps_the_others_tag`, `a_batch_is_all_or_nothing`.
- [ ] **Step 2: Run** → fails to compile. **Step 3: Implement.** **Step 4: Run** → passes.
- [ ] **Step 5: Commit** `feat(core): fit a change to a board that moved on`.

### Task 6: Fitting pages, files and deletes

**Files:**
- Modify: `sync/fit.rs`, `sync/change.rs`, `ops/mod.rs` (new `Op::AddFile { name: String, size: u64, hash: String }`, inverse `RemoveFile`), `ops/files.rs`, `describe.rs`, `shelf.rs` (`fn note_file(&mut self, name: &str) -> Result<(), OpError>`)
- Test: in `fit.rs`

**Interfaces:**
- Produces:
```rust
pub enum Named { Page, File }
/// Renames a page or file in a waiting change: its op, `was`, `ids`, card links, `[[Page]]` and `![[file]]` in its texts.
pub fn rename_in(change: &mut Change, what: Named, from: &str, to: &str);
pub struct Fitted { /* as before */ pub renamed: Vec<(Named, String, String)> }
```
- `fit` gets the names by id from the caller: `titles: &dyn Fn(&str) -> Option<String>` (page or file id → its name now).

Rules:
- A write to a page finds it by id. Renamed: it goes to the new name. Gone: the page comes back with the sender's whole text. No such id yet but the name is taken: the new page gets the next free name, reported in `renamed`. The same for `AddFile`.
- A page write is merged with `merge_text(was text, new text, text now)`.
- `RemoveCard`, `PurgeArchived`, `WriteDoc` without text, `RemoveFile`: `ChangedSince` when `touched` gives a number above `seen`.
- On a `Folder`, `AddFile` only checks that the file is there: the app has already copied it.

- [ ] **Step 1: Write the failing tests**: `two_paragraphs_of_a_page_both_count`, `a_page_clash_names_the_page`, `writing_follows_a_rename` (also when a new page took the old name since), `a_deleted_page_comes_back_with_my_text`, `two_new_pages_called_notes`, `two_new_photos_keep_their_own_picture` (with `rename_in` on the waiting page write), `a_late_delete_is_refused` for all four kinds, `a_delete_that_saw_everything_counts`, `rename_in_leaves_code_and_other_names_alone` (a `[[Guide]]` in a code block and a page "Guide 2" stay).
- [ ] **Step 2: Run** → fails. **Step 3: Implement**, using the relinking of `ops/docs.rs` where it fits. **Step 4: Run** → passes.
- [ ] **Step 5: Commit** `feat(core): fit pages, files and late deletes`.

### Task 7: The server's decision and the app's state

**Files:**
- Create: `crates/kanban-core/src/sync/referee.rs`, `crates/kanban-core/src/sync/mirror.rs`
- Modify: `docs/superpowers/specs/2026-12-13-collaboration-design.md` (§6, row "A card dropped among cards": the change carries the neighbour's id, not the op)
- Test: `crates/kanban-core/tests/together.rs`

**Interfaces:**
- Produces:
```rust
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Numbered { pub seq: u64, pub change: String, pub entry: ActivityEntry } // entry.op is the fitted op
pub enum Answer { Done { numbered: Numbered, replaced: Vec<Replaced>, clashes: Vec<(Thing, Clash)>, renamed: Vec<(Named, String, String)> }, Refused(Refusal) }
pub struct Referee<S: Shelf> { pub ctx: BoardCtx, pub shelf: S, pub seq: u64, /* names by id, last touches, answers by change id */ }
impl<S: Shelf> Referee<S> { pub fn take(&mut self, change: Change, who: &str, now: Timestamp) -> Answer; }
pub struct Mirror { pub confirmed: BoardCtx, pub confirmed_shelf: Memory, pub seq: u64, pub pending: Vec<Change> }
impl Mirror {
    pub fn make(&mut self, op: Op, ai: bool, now: Timestamp) -> Result<Change, OpError>; // applies here and adds to `pending`
    pub fn hear(&mut self, n: &Numbered) -> Result<(), Lost>;   // Lost: a number is missing, fetch the whole board
    pub fn answered(&mut self, id: &str, a: &Answer) -> Option<Change>; // gives back a refused change to show
    pub fn replace(&mut self, whole: (BoardCtx, Memory, u64));
    pub fn shown(&self) -> (BoardCtx, Memory);                  // confirmed plus every pending change that applies
}
pub fn checksum(board: &Board, archive: &[ArchivedCard], shelf: &dyn Shelf) -> String; // layout left out
```
- `take` signs the op (`sign`), fits it, applies it with `apply_on`, and remembers the answer by the change's id. A refused change is remembered too.
- The checksum must be the same on every computer and Rust version: FNV-1a (64 bit) over the JSON of board and archive and the pages in order. It finds mistakes, it isn't protection.

- [ ] **Step 1: Write the failing tests** in `together.rs`:
  - `a_repeated_change_counts_once`: send, let another person change the same card, send the first again → equal answers, `seq` grew by 2.
  - `a_waiting_change_hides_and_comes_back`: A's waiting tag on a card; B archives the card (A's `shown` doesn't have it, `pending` still does); B brings it back → A's tag shows again.
  - `a_missing_number_is_noticed`: `hear(5)` after 3 → `Lost`, nothing changed.
  - `three_people_end_up_alike`: 300 seeded runs of 200 steps. Each step: one of three mirrors makes a random op (cards, columns, tags, checklist, people, pages, renames, deletes, archive), sends its oldest waiting change, gets its next answer, or loses a message and sends again; a mirror sometimes restarts from its JSON. At the end all is delivered. Asserts: all four checksums are equal, nothing is pending, and every change made was answered `Done` or `Refused`. A failing run prints its seed.
- [ ] **Step 2: Run** `cargo test -p kanban-core --target-dir target/film --test together` → fails to compile.
- [ ] **Step 3: Implement** both, then correct the design's row.
- [ ] **Step 4: Run** it, then `cargo test --workspace --target-dir target/film` and `cargo clippy --workspace --all-targets --target-dir target/film` → all pass, no warnings. The random test takes under 30 s.
- [ ] **Step 5: Commit** `feat(core): several people's changes end up as one board`.

## Not in this part
The network, keys and invites, the database, history limits, backups and size limits (part 2); `confirmed/` and `pending.jsonl` on disk, edits from outside, recovery after a restored server (part 3); anything you can see (part 4).

## Left for the later parts
Found in the review of this part:
- **Part 2:** limit the number of parts in a batch (each copies the board), keep answers and their log in the database, and limit a comment's time to the server's clock as entries already are.
- **Part 3:** merge what others wrote into an open editor before saving it, as `Mirror::make` compares with the board shown at that moment. Keep the log for undo on disk. Drop an undo quietly when the change before it was refused. To undo a redone change, pass its newest link.
- **Undoing a deleted priority or a preset** overwrites what someone chose since, as it does today on one computer. Applying a preset also removes a tag someone else just added.
- **Names of columns, tags and priorities:** the last one counts, without a notice.
- **Not checked:** building for Linux, which the server needs (part 2).
