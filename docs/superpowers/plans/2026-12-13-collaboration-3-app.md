# Collaboration, part 3: sending and receiving in the app — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Puffling keeps cloud boards in a folder of their own, changes them instantly with or without a connection, and exchanges the changes with a server.

**Architecture:** `kanban-core` learns what a cloud folder is. `Store` stays the one way to read and change boards, for the app and for the AI program; in a cloud folder it goes through `Mirror` and leaves each change waiting on disk. A `Session`, also in the core and without any network, does what the server says. The app adds only the *line*: one task that connects, passes messages, and writes to the folder like any other program. The window notices that through the watcher it already has. The server's tests then use the real `Store` and `Session` in place of the stand-in app.

**Tech Stack:** New in the app: tokio-tungstenite 0.29 with `native-tls` (Windows' own encryption). More features of `windows-sys` 0.52, which is there already: Credential Manager and the network signal.

**Spec:** `docs/superpowers/specs/2026-12-13-collaboration-design.md` (§4 to §6, §10, §11). Parts 1 and 2 each end with notes for this part.

## Global Constraints

- The local profile stays exactly as it is: same files, same behaviour. With no cloud folder, nothing connects and nothing new is written.
- No click waits for the network. A change on a board of 1,000 cards and 200 pages takes at most 1.5 times as long as on a local one; the line never holds a board's lock for over 50 ms.
- No new looks. What has to be said uses the toasts and the page's conflict bar that exist. The screens are part 4.
- Nothing typed is lost without being told: a refused change, a replaced text and a moved file are all kept on disk.
- The key is only in Windows Credential Manager. It's never in a file, a log or an error message.
- Addresses without `https://` are refused, except `localhost` and `127.0.0.1`.
- Limits: 20 MB for a change, 5 MB for a page, 1,000 parts. Checked before a change is made.
- Say "AI", not "Claude", in the app. Comments only for a why; shortcuts as `shortcut: <limit>, <when to upgrade>`.
- Tests: `cargo test --workspace --target-dir target/film`. Commits on `redesign`, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. No merge, no push.
- The owner's own data folder is never used. Trials run with `KANBAN_DATA_DIR` in a temporary folder.

## Review Focus

1. The app or the computer stops between writing the waiting change and the board's files: the change is still there, and the half-written files aren't taken for someone's edits (Task 2).
2. The AI program and the app change the same board at the same moment, while the line writes what others did: all three count (Task 2).
3. Someone types in a page while others change it: the caret stays, nothing typed disappears, and a page renamed meanwhile isn't written a second time under its old name (Task 5).
4. A server that keeps saying the boards differ, or an address that leads in a circle: the app doesn't fetch or connect without end (Tasks 3 and 4).
5. An invite to another team is pasted while changes for the first one still wait: they're saved as a readable file before anything is removed (Task 3).

## Where things are

The cloud folder is beside the preferences folder, with " Cloud" after its name: `%USERPROFILE%\Kanban Cloud`. It's an ordinary data folder, plus:

| File | What's in it |
|---|---|
| `cloud.json` | The address, who I am, the team, and why it's read-only, if it is. Its presence makes the folder a cloud folder |
| `notices.jsonl` | What has to be said: refusals, replaced values, clashes, files moved aside. Part 4 shows them as a list |
| `line.lock` | Held by the one program that's connected |
| `boards/<id>/sync/confirmed.json` | The board as the server had it at a number, with its pages |
| `boards/<id>/sync/heard.jsonl` | The numbered changes since, and older ones for Activity and undo. Kept as long as Activity is |
| `boards/<id>/sync/pending.jsonl` | Own changes without an answer, each with its line for Activity |
| `gone/<id>/` | A deleted board's `sync/`, for 30 days |

`board.json`, `archive.json` and `docs/` hold what's shown, so reading a board is the same for both profiles.

| Code | What it does |
|---|---|
| `kanban-core/src/sync/mirror.rs` | Changed: changes made from what was on screen, joined page saves |
| `kanban-core/src/cloud/mod.rs` | The folder: loading, changing, writing what's shown |
| `kanban-core/src/cloud/session.rs` | What to do with each message |
| `kanban-core/src/cloud/share.rs` | A local board as requests that make a cloud copy |
| `kanban-core/src/store.rs`, `undo.rs` | Changed: the way into a cloud folder |
| `kanban/src/cloud/line.rs` | The connection; knows only the core, so the server's tests can use it |
| `kanban/src/cloud/key.rs`, `mod.rs` | Credential Manager; the network signal; starting the line; commands |
| `kanban/src/app/docs/editor.rs`, `docs/mod.rs`, `reload.rs`, `alerts.rs`, `mod.rs` | Changed: what others did arrives in the window |

---

### Task 1: Core: a change made from what was on screen

Someone drops a card or saves a page that they saw a moment ago; others' changes may have arrived since. Then their change must be fitted, as on the server.

**Files:** Modify `sync/mirror.rs`, `sync/change.rs`, and the callers of `hear`.

**Interfaces, produced:**
```rust
// change.rs: a stage between Waiting and Heard. Like Waiting, but it may have reached the server, so it's never joined.
Stage::Sent

// mirror.rs
pub struct Seen<'a> { pub ctx: &'a BoardCtx, /* the open page's text */ pub page: Option<&'a str> }
pub struct Made { pub change: Change, pub clashes: Vec<(Thing, Clash)> }
impl Mirror {
    /// `None`: it was made from the newest board.
    pub fn make(&mut self, op: Op, seen: Option<Seen>, by: Author, now: Timestamp) -> Result<Made, Refusal>;
    /// Several at once, and shows the board once.
    pub fn hear(&mut self, news: &[Numbered]) -> Result<(), Lost>;
    /// Joins saves of one page that follow each other, and gives what hasn't been sent, marked as sent.
    /// `again`: after a new connection, also what was sent without an answer.
    pub fn to_send(&mut self, again: bool) -> Vec<Change>;
}
```
With `Seen`, `was` and `after` come from applying the op to a copy of `seen.ctx`. For `WriteDoc`, `was` is `seen.page`. For other ops that touch pages or files, `Seen` is ignored.

- [ ] **Step 1: Write the failing tests** (`together.rs` style)
  - `a_drop_goes_after_the_card_it_was_dropped_after`: the screen has a, b, c; a new card came in at the top since; moving c to after a gives new, a, c, b.
  - `tags_added_since_stay`: the screen has tags [x]; now they're [x, y]; setting [x, z] gives [x, y, z].
  - `a_save_merges_with_what_came_since`: seen "a\n\nb\n", now "A\n\nb\n", saving "a\n\nB\n" gives "A\n\nB\n" and no clash. Both changing `a` keeps theirs and gives one clash with mine.
  - `saves_that_wait_are_joined`: three saves of one page become one change with the first one's `was` and the last one's text. Not joined: saves with another change between them, one that was `Sent`, one that an undo names, an undo.
  - `sent_again_after_a_cut`: `to_send(false)` twice gives a change once; `to_send(true)` gives it again, with the same id.
  - `heard_together_is_heard_one_by_one`: the same board and the same pending either way; a gap in the middle gives `Lost`, with the ones before it counted.
- [ ] **Step 2: Run** `cargo test -p kanban-core --target-dir target/film sync`. Expected: they don't compile, then fail.
- [ ] **Step 3: Implement.** `hear` treats `Sent` as it does `Waiting`.
- [ ] **Step 4: Run the workspace's tests.** Expected: all pass, the 1,000 random rounds included (`--ignored` in release).
- [ ] **Step 5: Commit** `feat(core): changes made from what was on screen`

### Task 2: Core: the cloud folder

**Files:** Create `cloud/mod.rs`, `cloud/tests.rs`. Modify `store.rs`, `undo.rs`, `lib.rs`.

**Interfaces, produced:**
```rust
// store.rs. `Store` is `Clone`; clones share what's loaded.
impl Store {
    /// As `open`, for a folder with `cloud.json`. Files that aren't as they were left go to `aside`.
    /// `open` on such a folder does the same with `aside` = `<folder>/aside`.
    pub fn open_cloud(dir: PathBuf, by: Author, aside: PathBuf) -> Result<Store, StoreError>;
    pub fn me(&self) -> Option<String>;              // None: a local folder
    pub fn execute_seen(&self, board: &str, op: Op, seen: Seen) -> Result<ActivityEntry, StoreError>; // local: same as execute
    pub fn activity(&self, board: &str) -> Result<Vec<ActivityEntry>, StoreError>;   // heard, then waiting
    pub fn page_id(&self, board: &str, title: &str) -> Option<String>;
    pub fn page_called(&self, board: &str, id: &str) -> Option<String>;
}
// New errors: StoreError::Refused(String), NeedsServer, ReadOnly(String)

// cloud/mod.rs
pub struct Account { pub address: String, pub me: String, pub team: Team, pub stopped: Option<Stopped> } // cloud.json
pub enum Stopped { AppTooOld, ServerTooOld, UnknownKey }
pub struct Notice { pub id: String, pub at: Timestamp, pub board: Option<String>, pub what: What }
pub enum What {
    Refused { change: Change, why: Refusal, text: String },
    Replaced(Replaced),
    Clash { change: Change, parts: Vec<(Thing, Clash)> },
    Renamed { from: String, to: String },
    MovedAside { name: String, to: PathBuf },
    /// What still waited was written to this file.
    Removed { unsent: Option<PathBuf> },
    SharedNoMore { board: String },      // UnknownBoard
}
```

**Rules:**
- Everything happens under the board's lock. Order: `pending.jsonl`, then a marker `sync/writing`, the shown files that differ, and away with the marker.
- What's loaded is kept in memory with the contents of `sync/rev`, a random id written last each time. Another program's change makes it load again.
- Loading: `confirmed.json`, the entries of `heard.jsonl` after its number, then `pending.jsonl`. A torn last line is dropped. `confirmed.json` is written again after every 100 changes heard.
- Before a file is overwritten or removed, and for all files when a board is loaded: one that isn't as it was left is moved to `aside` under a free name, with a notice. This includes pages that nobody in the app made. If the marker is there, files are simply written again: `shortcut: an outside edit at the moment of a crash is lost; compare with both versions once that happens`.
- `SetLayout` is one's own: it changes `board.json` only, and loading takes the layout from there.
- `create_board`, `create_from`, `delete_board`: `NeedsServer`. `move_board` works as before. Ops with files: `Refused("files can't be added to cloud boards yet")`, until part 5.
- `ReadOnly` while `stopped` is set. Reading goes on.
- `last_undoable` and `last_redoable` look at entries of `me` by that author. An undo of a change that's refused later is dropped without a notice.

- [ ] **Step 1: Write the failing tests**
  - `a_change_shows_and_waits`: `execute` changes `board.json` and adds one line to `pending.jsonl`; a second `Store` reads both.
  - `two_programs_and_the_line`: 3 threads, each with its own `Store` (user, AI, hearing numbered changes), 200 changes each: none lost, files equal `shown`.
  - `stopped_at_every_point`: a hook stops after each write in turn; opening again gives the whole change or none of it, no notice, and the files equal `shown`.
  - `an_edit_from_outside_is_kept`: a page edited with another editor, then changed by someone else: the edit is in `aside`, the page has the other's text, one `MovedAside`. The same for a page changed while the app was closed, for `board.json`, and for a page dropped in.
  - `undo_reaches_back_after_a_restart`, `undo_is_only_for_mine`, `a_redone_change_can_be_undone_again`.
  - `my_layout_stays_mine`, `boards_need_the_server`, `nothing_changes_while_stopped`.
  - `too_much_is_said_at_once`: a page over 5 MB and a batch over 1,000 parts are refused and leave no trace.
  - `a_local_folder_is_as_before`: 50 ops of every kind on a local folder. Write this test first and run it on the code as it is; its expected list of files and contents, without ids and times, is what that run gives.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Measure** with an ignored test `how_long_it_takes` in release: 1,000 cards, 200 pages of 20 KB. Expected: within the limits under Global Constraints. If writing to the disk is what takes long, say so in the ledger before changing how files are written.
- [ ] **Step 5: Run the workspace's tests, commit** `feat(core): a folder for cloud boards`

### Task 3: Core: what to do with each message, proved with the real server

**Files:** Create `cloud/session.rs`, `cloud/share.rs`. Modify `puffling-server/src/test_app.rs`, `test_net.rs`, `tests/team/*`.

**Interfaces, produced:**
```rust
pub struct Session { /* a Store, the board that's arriving, what was checked */ }
#[derive(Default)]
pub struct Heard {
    pub send: Vec<ToServer>,
    pub key: Option<String>,                         // new: keep it
    pub replies: Vec<(u64, Result<Value, String>)>,
    pub end: Option<End>,
}
pub enum End { Moved(String), CantJoin(String), Stopped(Stopped), Removed }
impl Session {
    pub fn open(dir: PathBuf, aside: PathBuf) -> Result<Option<Session>, StoreError>; // None: nobody joined yet
    pub fn join(link: &str, name: &str, computer: &str) -> Result<(String, ToServer), String>; // the address, the first message
    /// Makes the folder for a first `Welcome`, or the same team's again.
    pub fn welcomed(dir: PathBuf, aside: PathBuf, address: &str, first: FromServer) -> Result<(Session, Heard), StoreError>;
    pub fn hello(&mut self, key: &str) -> Result<ToServer, StoreError>;
    /// What came together is written once.
    pub fn hear(&mut self, messages: Vec<FromServer>) -> Result<Heard, StoreError>;
    pub fn to_send(&mut self) -> Result<Vec<ToServer>, StoreError>;                  // empty until Ready
}
/// A new id for the board and its pages. Cards keep theirs, so links go on working. People and history stay behind.
pub fn share(from: &Store, board: &str) -> Result<Vec<Ask>, String>;                 // StartBoard, Page…, FinishBoard
```

**Rules,** beside what `test_app.rs` does today:
- `Checksum` that differs, or `Lost`: fetch once. If it differs again on the same connection: keep the server's board, and don't ask again until the next connection.
- `parted`: own entries in `heard.jsonl` of the last 30 days are sent again with `seen: 0`. Others' entries stay for Activity, without their inverse, as their numbers now mean something else.
- `BoardGone`: `sync/` moves to `gone/`, the rest is removed. When the board comes back, what waited is taken from there. After 30 days it's written to a file in `aside` and removed.
- `UnknownBoard`: the board stays, with `SharedNoMore`.
- `Removed`: what waits is written as readable Markdown to `aside` (`Puffling, not sent 2026-12-13.md`: for each board the lines of Activity, with the full text of pages, descriptions and comments), then the folder goes. Nothing else ever removes it.
- Joining with a new link while there's a cloud folder: known by `Ready`. If at least one board that was here has arrived, it's the same team: what waits goes on under the new `me`, and boards that haven't arrived are treated as `UnknownBoard`. If none has, it's another team: the same file first, then the old boards go.
- `Answer`: a refusal, what it replaced, clashes and new names become notices. `Old` is taken as done.
- The page being shared is over 5 MB: `share` says which one.

- [ ] **Step 1: Put the real thing under the existing tests.** `test_app::App` becomes a thin cover over a `Session` in a temporary folder, with the same names for what tests read. Expected: the desk and team tests compile against it and fail at `todo!()`.
- [ ] **Step 2: Add the tests that only a folder makes possible**
  - In the random team test: the app itself also stops (the `Session` is dropped and opened again), and one person's AI changes boards through a second `Store`. At the end all have the same checksum, the files on disk equal it, and every change made is in the server's log, in a notice, or waiting.
  - `a_restored_server_gets_todays_changes_back`, `a_deleted_board_comes_back_with_what_waited`, `being_removed_keeps_the_unsent_as_a_file`, `an_unknown_key_removes_nothing`, `another_team_keeps_the_unsent_as_a_file`, `a_new_link_to_the_same_team_goes_on` (also as a new person), `a_board_that_always_differs_is_fetched_once`, `two_pages_and_one_name`, `a_shared_copy_is_the_same_board` (cards, archive, pages, links between cards).
  - `the_local_folder_never_changes`: byte for byte the same before and after a full random round and a removal.
- [ ] **Step 3: Implement until they pass.**
- [ ] **Step 4: Run** the whole workspace, and the random test 20 times in release. Expected: all pass.
- [ ] **Step 5: Commit** `feat(core): does what the server says`

### Task 4: The line

**Files:** Create `kanban/src/cloud/{mod,line,key}.rs`. Modify `kanban/Cargo.toml`, `paths.rs`, `main.rs`. Test: `puffling-server/tests/team/line.rs`, which takes in `line.rs` by `#[path]`.

**Interfaces, produced:**
```rust
// line.rs
pub enum Say { State(State), Notices(Vec<Notice>), Gone }
pub enum State { Off, Connecting, On, Waiting { until: Instant }, Stopped(Stopped) }
pub trait Keys: Send + 'static { fn get(&self) -> Option<String>; fn put(&self, key: Option<&str>) -> Result<(), String>; }
pub struct Handle { /* Clone */ }
impl Handle {
    pub async fn ask(&self, what: Ask) -> Result<Value, String>;   // "You're offline" without a connection
    pub fn try_now(&self);                                         // Windows says the network is back
}
pub fn run(dir: PathBuf, aside: PathBuf, keys: impl Keys) -> (Handle, impl Stream<Item = Say>);
pub async fn join(dir: PathBuf, aside: PathBuf, link: &str, name: &str, keys: &impl Keys) -> Result<(), String>;
// key.rs: a generic credential "Puffling: <cloud folder>", kept on this computer only
// paths.rs
pub fn cloud_dir(prefs_dir: &Path) -> PathBuf;
```

**Rules:**
- It holds `line.lock`. A second program waits for it, and takes over when the first one ends.
- It watches `pending.jsonl` and `notices.jsonl` (debounced 50 ms), so a change by the app or the AI program goes out without anyone telling it.
- All messages that are there are handled together, off the window's thread.
- Waits 1 s after a lost connection, doubling to 60 s, with up to a quarter more at random; back to 1 s after `Ready`. `try_now` cuts the wait short. Nothing from the server for 90 s (it pings every 30 s): the connection is dead.
- `Moved`: one try at the new address. `Welcome` there saves it. Anything else: back to the old one, and no second try for an hour.
- Largest message taken: 256 MB.
- Errors name what happened in plain words, never the link or the key.

- [ ] **Step 1: Write the failing tests** (keys in memory)
  - `changes_travel_both_ways`: two folders and a real server; a change by each, and one by an AI `Store`, is on the other within a second.
  - `made_offline_sent_later`: the server is killed, 20 changes are made, it starts again: all arrive, once.
  - `it_tries_again_at_once_when_told`, `it_waits_longer_each_time` (tokio's paused clock against a port nobody listens on).
  - `a_silent_server_is_left`: a listener that accepts and says nothing.
  - `it_follows_a_move`, `a_circle_of_moves_ends`: two servers, each naming the other.
  - `only_one_line_for_a_folder`.
  - `plain_addresses_are_refused`: `http://example.com/join/…` no; `http://127.0.0.1:…` yes; a link with more after the code, spaces around it, or `puffling.example/join/…` without `https://` taken as `https://`.
  - In `key.rs`: put, get, replace, remove, under a name only the test uses.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.** The network signal is `NotifyNetworkConnectivityHintChange`.
- [ ] **Step 4: Try the encryption once by hand** with an ignored test: `wss://example.com/live` answers with a web page's refusal, which shows that Windows' encryption works. Nothing about the owner is sent.
- [ ] **Step 5: Run the workspace's tests, commit** `feat(cloud): a connection that comes back by itself`

### Task 5: The window

**Files:** Modify `app/mod.rs`, `app/reload.rs`, `app/alerts.rs`, `app/watch.rs`, `app/docs/mod.rs`, `app/docs/editor.rs`, `cloud/mod.rs`, `main.rs`.

**Interfaces, produced:**
```rust
// docs/editor.rs
/// Takes over the blocks that differ in `text`. The focused block keeps its content, caret and selection.
pub fn take(&mut self, text: &str);
// reload.rs
pub enum Source { Own, Claude(Vec<ActivityEntry>), Others, Outside }
pub fn classify(new: &[ActivityEntry], own_write_id: &str, me: Option<&str>) -> Source;
// app/mod.rs
Message::Cloud(Say)
```

**What happens:**
- `App::subscription` runs the line when there's a cloud folder, whichever folder is showing. `kanban cloud open` starts the app on it.
- Every change goes through `execute_seen` with the board on the screen; `save_doc` adds `saved_text`.
- What others did appears without a toast or a sound, after a drag or an edit in progress, as today. An AI's entries count as "AI" only when they're one's own AI's. New entries are found by their ids, not by "after the last one", as waiting ones move behind those of others.
- The open page in the cloud: what came since is merged with `merge_text(saved_text, typed, now)`. Without a clash the editor takes it, and unsaved typing stays unsaved. With one, today's conflict bar comes up. The same when a save reports clashes. Local pages keep today's behaviour.
- A save that can't succeed (page over 5 MB, read-only) says so once and waits for the next typing, instead of trying every 2 seconds. Leaving the page then asks as it does for a conflict.
- The open page is remembered by its id: a new name is taken over, also with unsaved typing.
- A notice becomes a toast. Texts:
  - `Sam deleted “Fix login”. Your change wasn't saved.`
  - `Sam changed “Fix login” since, so it wasn't deleted.`
  - `Sam also changed the title of “Fix login”.`
  - `Sam changed the same part of “Plan”. Your version is kept.`
  - `“Plan” is now called “Plan (2)”, as there was one already.`
  - `“Plan.md” was changed outside Puffling. That version is now in Documents.`
  - `You're no longer in this team. What wasn't sent is in Documents.` / without the second sentence if nothing waited
- `kanban cloud join <link> <name>` and `kanban cloud share <board>` are for trying it before part 4 has the screens, which then removes all three. `share` connects for itself, only asks, and writes nothing, so it can run beside the app.

- [ ] **Step 1: Write the failing tests** (iced_test and plain, as beside the code)
  - `typing_stays_while_others_write`: typed in block 2 with the caret in the middle, unsaved; block 1 changes and a block is added above: caret, selection and typing are the same, and the save has all three.
  - `the_same_block_asks`, `a_page_renamed_by_someone_is_followed` (one page at the end, with the typing), `a_page_deleted_by_someone_comes_back_with_typing`.
  - `others_are_silent`, `someone_elses_ai_isnt_mine`, `news_behind_a_waiting_change_is_seen`.
  - `a_drag_lands_where_it_was_dropped`: others insert a card during it.
  - `ctrl_z_leaves_others_alone`, `a_page_too_long_is_said_once`.
  - `each_notice_has_its_words`.
  - `no_cloud_folder_no_line`: a start and 50 changes make no file outside the local folder, and nothing connects.
- [ ] **Step 2: Run them.** Expected: FAIL.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Run the workspace's tests and clippy.** Expected: all pass, 0 warnings.
- [ ] **Step 5: Commit** `feat(app): cloud boards in the window`

### Task 6: The whole thing, for real

- [ ] **Step 1: Two people on this computer.** A server in a temporary folder and two apps with their own `KANBAN_DATA_DIR`, their windows put side by side with the owner's yes to use the screen. Share a board, then move, edit, write in one page together, pull the server away and bring it back, undo, delete what the other is editing, remove one person.
- [ ] **Step 2: Numbers.** The time from a click to the other window; a click while 500 changes arrive; memory and processor use when idle for 10 minutes; the size of the app and the installer against before. Expected: the limits under Global Constraints, no processor use when idle, and at most 1 MB more.
- [ ] **Step 3: Fix what turns up**, each with a failing test first.
- [ ] **Step 4: Remove** the temporary folders and credentials. Write "Built, and left for later" at the end of this plan. Commit.

## For part 4 and later
- The screens: the switcher, joining, Team, the state of sending, the list of notices with its buttons, names in Activity, Copy to cloud and back, reminders from both profiles.
- A computer that joins gets boards without their earlier Activity, as the server doesn't send it.
- Part 5: files and icons, AI access to the cloud, who's here. Until then an AI only sees local boards.

## Built, and left for later
Built on 2026-12-13 and tried with two windows and a server on one computer.

| Measured | |
|---|---|
| From a change to the other person's folder | 94 ms (median of 20), at most 101 ms |
| The window that receives 500 changes in 17 s | answers within 0.2 ms mostly, 103 ms at worst |
| The window whose own folder another program changes 500 times in 17 s | 246 ms for 1 in 100, 722 ms at worst |
| A connected window left alone | 0.00 s of processor time in 80 s, 268 MB of memory (273 MB before this part) |
| The app | 30.9 MB; 36.6 MB before this part. The libraries are 0.2 MB, our own code 2.6 MB, and whole-program optimization takes 8.6 MB off |

Left for later:
- **Who's typing, and where their cursor is**, with name and color (asked for by the owner during this part). It needs a message that the server only passes on, and a mockup first.
- `kanban cloud join`, `share`, `ask` and `open` are for trying it out. They go when part 4 has screens.
- A notice shows for about ten seconds. The list to look them up in is part 4's.
- Many waiting changes are played again at every answer from the server. Fine for hundreds, slow for thousands.
- A card dropped on an empty column only lands over "+ Add card". It was so before.
