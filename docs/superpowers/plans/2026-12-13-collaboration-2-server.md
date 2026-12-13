# Collaboration, part 2: the server — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `puffling-server`, a program a team can run anywhere: people join with a link, their changes are put in order, stored and passed on, and it backs itself up.

**Architecture:** A new crate, `crates/puffling-server`. The network (tokio, axum) only checks and passes messages. One thread, the *desk*, owns the database and every loaded board, and handles one request at a time, so each change is one database transaction and nothing needs locking. A board is stored as a snapshot plus the answers since; loading replays them with part 1's `Space::play` and `touch`. Messages are defined in `kanban-core`, for the app to share in part 3.

**Tech Stack:** Rust 2024; new in the server only: axum 0.8 (with `ws`), rusqlite 0.44 (`bundled`, `backup`), sha2, getrandom, tokio. Tests: tokio-tungstenite 0.30.

**Spec:** `docs/superpowers/specs/2026-12-13-collaboration-design.md` (§4, §5, §9, §10, §11). Part 1: `2026-12-13-collaboration-1-shared-rules.md`, whose last section lists what this part must pick up.

## Global Constraints

- The app doesn't change: no new dependency in `kanban` or `kanban-core`, and `cargo tree -p kanban` is the same as before. Local boards stay as they are.
- `who` comes only from the key used, never from a message. Owner actions are checked on the server.
- Keys and codes: 32 random bytes as hex. Only their SHA-256 is stored. They're never logged; nor is anything from a board.
- Everything is in one folder: `puffling.db`, `files/`, `backups/`. Two settings: the folder and the port.
- Limits: 20 MB for a change, 5 MB for a page, 50 changes a second for each computer, 10 tries a minute at joining from one address, 1,000 parts in a batch.
- An answer is sent only after its transaction is committed.
- Builds for Linux and Windows. Comments only for a why; shortcuts as `shortcut: <limit>, <when to upgrade>`.
- Test: `cargo test -p puffling-server --target-dir target/film`. Commits on `redesign`, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. No merge, no push, no image published.

## Review Focus

1. The server is killed between storing a change and answering it: after a restart the change counts once, and its sender gets the answer (Task 7).
2. An old backup is put back: the numbers are used again for other changes. A computer that has the old ones must be told, not silently kept on a board of its own (Tasks 4 and 7).
3. Someone is removed while connected, or while a change of theirs is on its way: nothing after the removal counts, and their key says "removed" for good, also after a restart (Task 3).
4. A computer on a slow line falls far behind: it's cut off and catches up later, and doesn't hold up the others or fill the memory (Task 5).
5. The disk is full, or the database can't be written: the sender gets no answer, the board in memory isn't ahead of the stored one, and the server says so in its log (Task 2).

## Files

| File | What it does |
|---|---|
| `kanban-core/src/sync/wire.rs` | The messages, the format number, the limits |
| `kanban-core/src/sync/referee.rs` | Changed: looks up earlier answers through a trait |
| `puffling-server/src/main.rs` | The commands and settings |
| `…/db.rs` | Opening and upgrading the database, its tables, backups |
| `…/boards.rs` | Loading, storing, copying, deleting and trimming boards |
| `…/people.rs` | Invites, keys, roles, removing |
| `…/desk.rs` | The one thread; who's connected; what each request does |
| `…/net.rs` | The web address, the live connection, limits |
| `…/tests/team.rs` | Real connections, cuts, kills and restores |

---

### Task 1: Core: messages, and a referee that can look things up

**Files:** Create `sync/wire.rs`. Modify `sync/referee.rs`, `sync/mirror.rs`, `sync/space.rs`, `sync/fit.rs`, `ops/mod.rs` (`sign`).

**Interfaces, produced:**
```rust
// referee.rs
pub trait Records {
    /// Who sent the change with this id, and its answer. `None` in place of the answer: trimmed long ago.
    fn answer(&self, id: &str) -> Option<(String, Option<Answer>)>;
    /// Whether a change that counts has taken this one back.
    fn undone(&self, id: &str) -> bool;
}
impl Records for HashMap<String, (String, Answer)> { … }   // for tests
pub enum Answer { Done { … }, Refused(Refusal), /* it was settled, but nobody remembers how */ Old }
impl<S: Shelf> Referee<S> { pub fn take(&mut self, change: Change, who: &str, now: Timestamp, records: &dyn Records) -> Answer; } // storing is the caller's

// space.rs: a board that someone sends to be shared
impl Space { pub fn received(ctx: BoardCtx, pages: Vec<(Named, String)>, files: Vec<Named>) -> Result<Space, Refusal>; }

// wire.rs
pub const FORMAT: u32 = 1;
pub struct Have { pub board: String, pub seq: u64, pub last: Option<String> } // the last change's id
pub struct Person { pub id: String, pub name: String, pub owner: bool, pub gone: bool }
pub struct Computer { pub id: String, pub person: String, pub name: String, pub seen: Option<Timestamp> }
pub struct Invite { pub id: String, pub by: String, pub until: Timestamp, pub person: Option<String> }
pub struct Team { pub people: Vec<Person>, pub computers: Vec<Computer>, pub invites: Vec<Invite>, pub deleted: Vec<(String, String, Timestamp)> }
#[serde(tag = "is", rename_all = "snake_case")]
pub enum ToServer {
    // The first message is one of these two; their shape never changes.
    Hello { format: u32, key: String, boards: Vec<Have> },
    Join { format: u32, code: String, name: String, computer: String },
    Change { board: String, change: Change },
    Fetch { board: String },
    Ask { number: u64, what: Ask },
}
pub enum Ask {
    StartBoard { id: String, ctx: BoardCtx, pages: Vec<Named>, files: Vec<Named> }, // answered with the ids of pages it already has
    Page { board: String, id: String, text: String },
    FinishBoard { id: String }, DeleteBoard { id: String }, RestoreBoard { id: String },
    Invite, InviteFor { person: String }, DropInvite { id: String },
    RemovePerson { id: String }, RemoveComputer { id: String }, HandOver { to: String }, Rename { name: String }, Leave,
}
#[serde(tag = "is", rename_all = "snake_case")]
pub enum FromServer {
    WrongFormat { format: u32 }, UnknownKey, Removed, Moved { address: String },   // each ends the connection
    Welcome { me: String, key: Option<String>, team: Team },                       // the key only after Join
    Team { team: Team },
    Board { board: String, seq: u64, space: Space, pages: usize, parted: bool },    // without page texts, which follow
    Page { board: String, id: String, text: String },
    News { board: String, numbered: Box<Numbered> },
    Answer { board: String, id: String, answer: Answer },
    Checksum { board: String, seq: u64, sum: String },
    BoardGone { board: String, by: Option<String> },
    Reply { number: u64, said: Result<serde_json::Value, String> },
    Ready,                                                                         // all that was missed has been sent
}
```
- `Mirror::answered` with `Old`: the change is dropped quietly.
- `sign` limits a comment's time to `stamp.now`. `fit` refuses a batch with more than 1,000 parts, nested ones counted.
- `received` refuses: two pages whose names differ only in capitals, a page over 5 MB, a name that `sanitize_title` would change, two cards or columns with one id. It clears every `who` and `people`, which a sender could make up.

- [ ] **Step 1: Failing tests.** `an_old_answer_lets_go_of_the_change`; `a_comment_from_the_future_gets_todays_time`; `a_batch_of_1001_is_refused`; `a_shared_board_cant_bring_names` (a comment with `who: "sam"` comes out with none); `pages_that_differ_in_capitals_are_refused`; `messages_read_back_as_written` (one of each kind, through JSON); `the_first_message_keeps_its_shape` (the exact JSON text of `Hello` and `Join`).
- [ ] **Step 2: Run** `cargo test -p kanban-core --target-dir target/film sync` → fails to compile. **Step 3: Implement.** **Step 4: Run** → all pass, part 1's too.
- [ ] **Step 5: Commit** `feat(core): the messages between the app and the server`.

### Task 2: The database and the boards in it

**Files:** Create the crate with `db.rs`, `boards.rs`.

**Interfaces, produced:**
```rust
pub fn open(folder: &Path) -> Result<Connection, Error>;       // makes or upgrades it; refuses a newer format
pub struct Boards { /* loaded: HashMap<String, Referee<Memory>> */ }
impl Boards {
    pub fn take(&mut self, db: &mut Connection, board: &str, change: Change, who: &str, now: Timestamp) -> Result<(Answer, bool), Error>; // bool: new, so others must hear
    pub fn since(&self, db: &Connection, have: &Have) -> Result<Missed, Error>;
    pub fn start/page/finish/delete/restore(…); pub fn trim(&mut self, db, now); pub fn save_all(&mut self, db);
}
pub enum Missed { Nothing, News(Vec<Numbered>), Whole { parted: bool }, Gone { by: Option<String> } }
```
```sql
meta(key PRIMARY KEY, value);
boards(id PRIMARY KEY, space TEXT, space_seq, seq, made_at, deleted_at, deleted_by, ready);   -- ready 0: still being copied
board_pages(board, id, name, text, PRIMARY KEY(board, id));                                    -- only while being copied
changes(board, id, who, seq, at, undoes, answer TEXT, PRIMARY KEY(board, id));                 -- seq NULL: refused; answer NULL: trimmed
CREATE UNIQUE INDEX changes_seq ON changes(board, seq) WHERE seq IS NOT NULL;
```
- `open` puts a backup in `backups/` before it upgrades older data, and doesn't upgrade if that fails.
- WAL, `synchronous=FULL`: an answered change survives a power cut.
- `take`: the referee decides in memory, then one transaction stores the answer and `boards.seq`. If that fails, the board is dropped from memory, so that the next change loads the stored one, and the error goes up.
- A snapshot is written every 100 changes, when trimming, and when the server stops. Loading replays what came after `space_seq`.
- `since`: a board it doesn't know is `Gone`. If `last` isn't the id stored at `seq`, or `seq` is larger than the board's: `Whole { parted: true }`. If an entry in between is trimmed: `Whole { parted: false }`.
- `trim`: an answer older than 90 days that isn't among the board's newest 5,000 becomes `NULL`. Its id stays for good. Boards deleted more than 30 days ago, and copies begun more than a day ago, are removed.

- [ ] **Step 1: Failing tests.** `a_change_survives_a_restart` (answer and checksum equal after opening again); `the_same_change_after_a_restart_counts_once`; `a_board_loads_the_same_from_any_snapshot` (300 random changes; opened after 99, 100 and 101); `a_failed_write_leaves_the_board_as_stored` (a trigger that fails the insert: an error, no number used, the next change gets it); `a_computer_gets_what_it_missed`; `other_changes_under_the_same_numbers_are_parted`; `old_answers_are_trimmed_but_not_repeated`; `a_deleted_board_comes_back_for_30_days`; `half_a_copy_is_not_a_board`; `a_newer_database_is_refused`; `an_older_database_is_backed_up_before_its_upgrade`.
- [ ] **Step 2: Run** → fails. **Step 3: Implement.** **Step 4: Run** → passes. **Step 5: Commit** `feat(server): boards that survive a restart`.

### Task 3: People

**Files:** Create `people.rs`.

```sql
people(id PRIMARY KEY, name, owner, joined_at, gone_at);
computers(id PRIMARY KEY, person, name, key_hash UNIQUE, seen_at, gone_at);
invites(id PRIMARY KEY, code_hash UNIQUE, by, person, makes_owner, until, used_at);
```
**Interfaces, produced:**
```rust
pub enum Key { Unknown, Removed, Of { person: String, computer: String, owner: bool } }
pub fn key(db, key: &str) -> Key;
pub fn join(db, code: &str, name: &str, computer: &str, now) -> Result<(String /*person*/, String /*key*/), JoinError>; // NotValid, for wrong, used and expired alike
pub fn invite(db, by: &str, person: Option<&str>, now) -> Result<(Invite, String /*code*/), Refused>;
pub fn owner_link(db, now) -> String; // the first person, or another computer for the owner
pub fn remove_person / remove_computer / hand_over / rename / team(…)
```
- A new member's link: 7 days. One for another computer of someone who's already in: 1 day; their name stays. Each works once, checked and marked in one transaction.
- The owner makes links for anyone; a member only for themself. The owner can't leave before handing over.
- A name is trimmed, 1 to 40 characters, without control characters. Two people may share one.
- Removing a person ends all their computers and unused links. Their row stays as `gone`, so the history keeps their name. The desk then takes them off their cards: one change on each board, in the owner's name (several when over 1,000 cards).

- [ ] **Step 1: Failing tests.** `a_link_works_once`; `a_link_ends_after_seven_days`; `my_other_computer_is_still_me`; `a_member_cannot_invite_others`; `a_removed_key_stays_removed` (also after opening again); `an_unknown_key_is_not_removed`; `the_owner_hands_over_and_leaves`; `nothing_secret_is_stored` (neither key nor code is found in the database file's bytes).
- [ ] **Step 2–4.** **Step 5: Commit** `feat(server): invites, keys and roles`.

### Task 4: The desk

**Files:** Create `desk.rs`.

**Interfaces, produced:**
```rust
pub enum Letter { Open { hello: ToServer, to: Outbox, done: oneshot::Sender<Option<Conn>> }, Said { conn: Conn, what: ToServer }, Closed { conn: Conn }, Night, Stop { done: … } }
pub struct Outbox(mpsc::UnboundedSender<Arc<str>>); // messages already written as JSON, shared by everyone who gets them
pub fn start(folder: &Path) -> Result<Desk, Error>; // Desk is Clone: the way to send it letters
```
- `Hello`: format, then `Moved`, then the key. Then `Welcome`, what's missed on each board, boards the computer doesn't have, a checksum for each board, `Ready`. From then on it gets everything new.
- A change that counts goes to everyone as `News`, the sender included, and then to the sender as `Answer`. Every 100th is followed by `Checksum`.
- A change for a deleted board gets `BoardGone`, not an answer: it stays waiting, as the board may come back.
- Every change of people, invites or deleted boards sends `Team`. Members get only their own computers and invites; the owner gets all.
- Removing someone sends `Removed` to their computers and closes them, before the next letter is read.
- A letter that fails is logged with its kind and board id, without its content; the connection is closed. The desk itself goes on.
- After `parted`, a computer sends its own changes of the last 30 days again with `seen: 0`. Known ids are answered as before.

- [ ] **Step 1: Failing tests**, with outboxes and no network: `everyone_hears_and_the_sender_gets_an_answer`; `what_was_missed_comes_before_what_is_new`; `a_wrong_format_is_said_before_anything_else`; `removing_someone_ends_their_connection_and_takes_them_off_cards`; `a_member_is_refused_every_owner_action` (a list of all of them); `a_board_appears_for_others_only_when_finished`; `a_stopped_copy_goes_on` (two of three pages sent, a new connection, the answer names those two); `a_restored_server_gets_todays_changes_back`; `a_change_for_a_deleted_board_counts_once_its_back`.
- [ ] **Step 2–4.** **Step 5: Commit** `feat(server): one desk that decides and passes on`.

### Task 5: The network

**Files:** Create `net.rs`.

- `GET /` says "Puffling server". `GET /join/<code>` says in one short page to paste this address into Puffling; it doesn't check the code. `GET /live` is the WebSocket.
- A message is read up to 24 MB, a change over 20 MB is refused with a reason. Anything before a first message over 64 KB, or no first message in 10 s, closes the connection. Binary messages close it: files come in part 5.
- Over 50 changes a second, the server waits before reading on; nothing is refused.
- Joining: 10 tries a minute for an address. Behind a web server on the same machine or network, the last `X-Forwarded-For` is the address.
- A ping every 30 s. Closed when nothing at all has arrived for 5 minutes, or when one message can't be handed over in 5 minutes.
- Plain `http`: the host puts HTTPS in front. The program says so when it starts.

- [ ] **Step 1: Failing tests** over real sockets on 127.0.0.1: `a_person_joins_and_makes_a_board`; `the_eleventh_try_waits`; `a_huge_first_message_is_cut_off`; `rubbish_closes_only_its_own_connection`; `a_reader_that_stops_reading_holds_nobody_up` (with the time limit set low); `fast_changes_all_count` (200 at once: all answered, taking at least 3 s).
- [ ] **Step 2–4.** **Step 5: Commit** `feat(server): the live connection`.

### Task 6: Running it

**Files:** Create `main.rs`; add backups to `db.rs`.

```
puffling-server [--folder <folder>] [--port <port>]   run it; or PUFFLING_FOLDER and PUFFLING_PORT. Default: ./puffling-data, 8484
puffling-server owner-link                            a new link for the owner, also while it runs
puffling-server moved-to <https address>              tell apps the new address; `moved-to --clear` takes it back
puffling-server check <backup>                        open a backup, replay every board, say what's in it
```
- The first start prints `/join/<code>`, to put after the server's address.
- A second server on the same folder says so and stops (`File::try_lock`).
- A backup every 24 hours: `VACUUM INTO backups/puffling-<date>.db.part`, then renamed. The newest 14 stay. The same hour trims. A failed backup is logged and tried again an hour later.
- `check` works on a copy, so it never changes the backup.
- Ctrl+C or SIGTERM: no new connections, the desk finishes its letters, saves snapshots, stops; at most 20 s.

- [ ] **Step 1: Failing tests** that run the built program: `it_starts_prints_a_link_and_stops_cleanly`; `a_second_one_on_the_folder_stops`; `owner_link_works_while_it_runs`; `a_backup_passes_the_check_and_a_damaged_one_doesnt`; `fourteen_backups_stay`.
- [ ] **Step 2–4.** **Step 5: Commit** `feat(server): starting, stopping and backups`.

### Task 7: A team on real connections

**Files:** Create `tests/team.rs`. Uses `Mirror`s, tokio-tungstenite and the built program.

- [ ] **Step 1: Tests.**
  - `three_people_through_a_bad_network`: three mirrors make 300 random changes each, while connections are cut at random moments and the program is killed (not stopped) 5 times. At the end: nothing pending, four equal checksums, each change told once.
  - `yesterdays_backup`: 50 changes, a copy of the folder, 50 more by two people; the copy is put back; both connect, one after the other. All 100 changes count, both end alike, nobody is told "removed".
  - `the_folder_moves`: stopped, the folder copied, started on another port: the same key works. With `moved-to`, the old one tells the new address.
  - `someone_removed_while_sending`: changes after the removal aren't on the board.
- [ ] **Step 2: Run** each → fix what they show, with a test nearer the cause where there's a bug. All together in under 60 s.
- [ ] **Step 3: Run** `cargo test --workspace --target-dir target/film` and clippy → all pass, no warnings. `cargo tree -p kanban` is unchanged.
- [ ] **Step 4: Commit** `test(server): a team through cuts, kills and restores`.

### Task 8: Linux, the container, and the host's guide

**Files:** Create `crates/puffling-server/Dockerfile`, `docs/hosting/README.md`, `docs/hosting/compose.yml`, `docs/hosting/Caddyfile`.

- Dockerfile: two stages, the official `rust:slim` to build and `debian:stable-slim` to run, as a user without rights, with `/data` as the folder.
- The guide, in plain words, for someone who has never run a server: what it needs; with Docker and Caddy on a rented server, which gets HTTPS by itself; on an own computer; without Docker; the first link; moving; backups and copying them off the machine; checking one; putting one back, then looking at the list of people; updating. It names no host as the only choice.

- [ ] **Step 1: Run** `cargo check -p kanban-core --target x86_64-unknown-linux-gnu --target-dir target/linux` → no errors.
- [ ] **Step 2: Run** the tests inside the build stage: `docker build --target test …` → all pass on Linux.
- [ ] **Step 3:** Start the container, join, make a change, `docker restart`, see it's still there. Follow the guide word for word on this computer, as far as it goes without a web address.
- [ ] **Step 4: Commit** `feat(server): a container and a guide for hosts`.

If Docker can't be used here, steps 2 and 3 stay open and are named as unchecked in the report.

## Not in this part
Anything in the app (part 3) and on screen (part 4); file contents, fetching and cleaning them up, and who's here (part 5); `AddFile` already works, so a file's name travels but its content doesn't. A host and a web address for the team (part 6). Publishing an image anywhere.

## Built, and left for later
Built 2026-12-13. Different from the plan: a command `restore <backup>`; a first message may be 1 MB; `UnknownBoard` beside `BoardGone`; asking for a whole board is answered as `parted`; batches go at most 8 deep; ids are lower case and safe as file names.

**Tried on Linux** in Docker the same day: all tests, the container, and each command in the guide. **Not tried:** Caddy with a real web address, the `chown` step on a Linux host, and running without Docker on Linux.

**For part 3 (the app).** `crates/puffling-server/src/test_app.rs` shows what to do with each message.
- Don't make a change over 20 MB: the server refuses it, and cuts the line over 24 MB.
- A checksum that differs: ask for the board. On `parted`, send one's own changes of the last 30 days again with `seen: 0`.
- `UnknownBoard`: keep the copy, and offer to share it again. Only `Removed` takes the cloud boards away.
- Give a shared copy new ids: the server takes only lower-case ones.

**Small things known:**
- If the server stops while removing someone, they can stay on some cards. Archived cards always keep them.
- If the line breaks at the moment of joining, the link is used up; the owner makes a new one.
- The nightly tidying stops at the first damaged board.
- A page of 4 MB keeps the server busy for up to a second.
