# Collaboration, part 4: the screens — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

## Status: built on 2026-12-16

| Part | State |
|------|-------|
| 1. Shared rules (`kanban-core`) | Built |
| 2. Server (`puffling-server`) | Built, tried on Windows and on Linux in Docker. Not tried: Caddy with a real web address |
| 3. The app connects, sends and receives | Built |
| 4. The screens (this plan) | Built, reviewed, tried with two windows. What's left is at the end |
| 5. Files, and AI access in Cloud | No plan yet |
| 6. Trial with the team on a real host | No plan yet |

Everything is on the local branch `redesign`. It isn't merged into `main` and isn't pushed; both need the owner's yes.

**Goal:** Everything a team needs can be done by clicking: switch to Cloud, join, invite, give cards to people, answer messages, and see who's here and where they type.

**Architecture:** The window keeps one `Place` for the cloud: the running line's `Handle`, its state, the messages and who's here. It's carried over when the window switches between the two folders. Owner actions and new boards are asked of the server through the `Handle`; everything else stays an `Op` in the folder, as it is. Who's here is a new pair of messages that the server passes on and never stores.

**Tech Stack:** Nothing new. Rust, iced 0.14, the crates that are there.

**Spec:** `docs/superpowers/specs/2026-12-13-collaboration-design.md` (§3, §4, §6). **Looks:** `docs/superpowers/specs/2026-12-13-collaboration-mockups/team.html`, and `profiles.html` (A). Where the spec and a mockup differ, the mockup was picked later and counts.

## Global Constraints

- No click waits for the network. What needs the server shows at once that it's on its way, and is off with "You're offline" while there's no connection.
- The local profile looks and works as it does today, except that the boards list is headed by the profile. Nothing that happens in Cloud changes a byte in the local folder.
- Menus, the drawer and popovers use the parts that exist (strips, circles, round buttons, `popup`, `live`). Drawer: 350 px wide, 190 ms. Nothing new blocks while it moves, and all of it stands still when animations are off.
- A window left alone uses no processor time. Only a person who is typing right now may keep it drawing.
- Say "AI", not "Claude". Short, friendly words; no "sync", "conflict" or "server error" where plain words do.
- `FORMAT` stays 1, as nothing was released yet. Trial servers from before this part are thrown away.
- The key is never in a file, a log or an error message. An invite link is shown and copied, never logged.
- Comments only for a why; shortcuts as `shortcut: <limit>, <when to upgrade>`.
- Tests: `cargo test --workspace --no-fail-fast --target-dir ../target/film` from `crates/`. Commits on `redesign`, ending with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. No merge, no push.
- The owner's own data folder is never used. Trials run with `KANBAN_DATA_DIR` in a temporary folder.

## Review Focus

1. The window switches profiles while the line is connected: the connection, its state and the messages survive, and nothing is asked twice (Task 1).
2. A new link is used on a computer whose key the server forgot, with changes still waiting: the boards stay and the changes are sent (Task 1).
3. You're removed from the team while the Team list, a card or a message is open: they close, what was typed is kept, and Local shows (Task 3).
4. "Keep mine" or "Bring it back" after the page or card has changed once more: the words are never lost, and nobody's newer change is overwritten in silence (Task 6).
5. Someone's cursor is in a line that differs from yours, has accents or emoji, or was just deleted: no crash, and the cursor is at the nearest sensible place or not shown (Task 7).

## Where things are

| File (`kanban/src/app/` unless said) | What it does |
|---|---|
| `cloud.rs` | `Place`; what the line says; asking the server |
| `profile.rs` (new) | The switcher that heads the boards list, and the joining screen |
| `people.rs` (new) | Names, faces, who did it |
| `team.rs` (new) | The Team list |
| `messages.rs` (new) | The messages behind the three dots, "which one stays?", the sending row |
| `here.rs` (new) | Where I am, where others are |
| `../widgets/drawer.rs` (new) | A panel that slides in from the right |
| `../widgets/carets.rs` (new) | Others' cursors and washes over a text block |
| `kanban-core/src/cloud/settle.rs` (new) | What a message's buttons do |
| `kanban-core/src/cloud/share.rs` | Also a blank board, and a copy to this computer |
| `kanban-core/src/sync/wire.rs`, `puffling-server/src/{desk,people,db}.rs` | A person's color; who's here |

---

### Task 1: Two profiles, and joining

**Files:** Create `profile.rs`. Modify `cloud.rs`, `mod.rs`, `sidebar.rs`, `panels.rs` (`head`), `preferences.rs`, `../prefs.rs`, `../cloud/{mod,line}.rs`, `../main.rs`. Test: in `profile.rs`, `cloud_tests.rs`, `puffling-server/tests/team/lines.rs`.

**Interfaces — produces:**
- `Say::Line(Handle)`, sent first by `cloud::subscription`.
- `cloud::Place { folder, aside, line: Option<Handle>, state: line::State }`, carried over by `show_folder`.
- `Prefs.cloud: bool` (default `false`): Cloud was showing last.
- `App::show_profile(&mut self, cloud: bool) -> Task<Message>`
- `App.join: Option<profile::Join>`; `struct Join { link: String, name: String, busy: bool, why: Option<String> }`
- `App::in_cloud(&self) -> bool`: Cloud is showing, joined or not. `shows_cloud()` stays: its boards are showing.

- [x] **Step 1: Write the failing tests**
  - `switching_keeps_the_connection`: an app with a joined cloud folder gets `Say::Line` and `Say::State(On)`; `show_profile(true)`, then `show_profile(false)`: `cloud.line` is still `Some`, the state is still `On`.
  - `the_last_profile_opens_first`: after `show_profile(true)`, `App::start` shows the cloud folder. With `cloud.json` gone it shows the local one, without an error.
  - `cloud_without_a_team_asks_for_a_link`: `show_profile(true)` with no cloud folder gives `join: Some`, and no folder is made; the local store's files are the same bytes as before.
  - `typing_comes_along_or_holds_the_switch`: a page that can't be saved makes `show_profile` leave everything as it is, and says so.
  - `the_data_folder_choice_stays_local`: `switch_data_folder` while Cloud shows changes the choice and keeps Cloud showing.
  - `a_link_is_judged_while_typing`: `profile::judge("")` is `None`; `"https://boards.example.com/join/abc"` gives `Ok("boards.example.com")`; `"boards.example.com/join/abc"` too; `"https://example.com/x"` gives `Err("That isn't an invite link. It has “/join/” in it.")`; `http://` to another computer is an `Err` as well.
  - In `lines.rs`, `a_new_link_brings_a_forgotten_computer_back`: the server forgets the key, the app has a change waiting, joins with a new link for the same person: the board is the same folder, and the change reaches the server.
- [x] **Step 2: Run them.** `cargo test --workspace profile` etc. Expected: they don't compile, as the names don't exist.
- [x] **Step 3: The line's `Handle` reaches the window.** `show_folder` moves `cloud` into the new `App`. While joining, `App.cloud` is `None`, which ends the old line; `line::join_at` waits up to 3 s for the folder's lock instead of refusing at once.
- [x] **Step 4: The switcher**, look A of `profiles.html`: it takes the place of the "Boards" heading in `sidebar::view`. A round laptop and "This computer", or a round cloud and "Cloud"; a click opens two strips, each with who sees it: "Only you", and the names, or "Join your team". Folded, the round picture stays and opens the same menu. Dragging the panel by its header still works.
- [x] **Step 5: The joining screen**, as in `team.html`: shown in place of the board when Cloud is showing without a team, and, with the boards still in the list, when the state is `Stopped(UnknownKey)`. The name is filled in from the account when there is one. Join is on once the link is good and a name is there. While busy the button says "Joining…". An error shows under the link and keeps both boxes.
- [x] **Step 6: Remove `kanban cloud join`, `share`, `ask` and `open`** with `cloud::command`. `line::ask_all` goes to the server's tests if only they use it.
- [x] **Step 7: Run all tests.** Expected: 0 failed. Plant: leave `cloud` behind in `show_folder`; the first test must notice.
- [x] **Step 8: Commit** `feat(app): switch between this computer and the cloud`

### Task 2: Names and faces

**Files:** Create `people.rs`. Modify `kanban-core/src/sync/wire.rs`, `cloud/tell.rs`, `puffling-server/src/{people,db,desk}.rs`, `activity_panel.rs`, `card_editor.rs`, `board_view.rs`, `top_bar.rs`, `watch.rs`, `mod.rs`.

**Interfaces — produces:**
- `wire::Person.color: String`, a name from `model::PALETTE`. `Ask::Look { name: String, color: String }` replaces `Ask::Rename`.
- `App.account: Option<Account>`, read again when `cloud.json` changes (`DiskEvent::Team`).
- `struct Who { name: String, letter: String, color: Color, me: bool, ai: bool }`, `Who::words(&self) -> String`
- `App::who(&self, by: Author, who: Option<&str>) -> Who`
- `people::face<'a, M: 'a>(w: &Who, across: f32) -> Element<'a, M>`; `people::faces(list: &[Who], across: f32)`, overlapping by a quarter.

- [x] **Step 1: Write the failing tests**
  - Server, `everyone_gets_a_color_of_their_own`: three people who join have three different colors; a tenth one still gets one. `a_look_can_be_changed`: `Ask::Look` with an unknown color or an empty name is refused; a good one reaches the others' `Team`.
  - `names_say_who_did_it`: `words()` is `"You"`, `"AI"`, `"Sam"`, `"Sam's AI"`, and `"Someone"` for an unknown id. On a local board only `"You"` and `"AI"`.
  - `the_big_undo_is_my_own`: on a shared board whose newest entry is Sam's, `activity_panel::last_undoable` is my own newest one.
  - `others_changes_can_be_put_back`: the button on Sam's entry says "Put back"; a click makes a new entry of mine with the earlier value, and Ctrl+Z takes that one back.
- [x] **Step 2: Run them.** Expected: FAIL or missing names.
- [x] **Step 3: Build it.** The color is a column in `people`, given at joining: the first of the palette that nobody who's here has. `letter` is the name's first letter as a capital.
- [x] **Step 4: Show it**: in Activity (rows and folded strip), on comments, in the card window's last change and history, and on a card's "AI" chip. A shared board has the blue cloud before its name, with "Your team sees this".
- [x] **Step 5: Run all tests.** Expected: 0 failed; local boards' tests unchanged.
- [x] **Step 6: Commit** `feat: people have a name and a color`

### Task 3: The Team list

**Files:** Create `team.rs`, `../widgets/drawer.rs`. Modify `mod.rs` (`Modal::Team`, `modal_layer`, `covered`), `sidebar.rs`, `cloud.rs`.

**Interfaces — consumes:** `Place.line`, `App.account`, `face`. **Produces:**
- `App::ask(&self, what: Ask, then: fn(Result<Value, String>) -> Message) -> Task<Message>`; without a line it answers `Err("You're offline")`.
- `App::can_ask(&self) -> bool`: the state is `On`.
- `team::State { person: Option<String>, part: Option<Part>, link: Option<String>, sure: Option<Act>, busy: bool, look: Option<(String, String)> }`
- `enum Act { Look, Computers(String), NewLink(String), MakeOwner(String), Remove(String), Leave, DropLink(String), DropComputer(String), RestoreBoard(String) }`
- `fn acts(team: &Team, me: &str, person: &str) -> Vec<Act>`
- `drawer::drawer<'a, M>(content, open: bool, leave: M) -> Element<'a, M>`

- [x] **Step 1: Write the failing tests**
  - `the_owner_sees_more`: `acts` for the owner on Sam is `[Computers, NewLink, MakeOwner, Remove]`; for a member on Sam it's empty, and such a row has no three dots; on oneself `[Look, Computers, Leave]`; an owner who isn't alone has no `Leave` until someone else is the owner.
  - `a_link_is_made_and_copied`: "Invite" sends `Ask::Invite`; the reply `{"code":"abc"}` shows `https://boards.example.com/join/abc`.
  - `removing_asks_once`: the first click on "Remove from team" sends nothing and turns into "Remove Sam? Their boards go from their computer"; the second sends `RemovePerson`. The same for `Leave`, `MakeOwner`, `DropComputer`.
  - `offline_says_so`: with the state `Waiting`, nothing is sent, and the buttons are off.
  - `removed_while_the_list_is_open`: `Say::Gone` closes the list and shows Local.
  - `the_server_can_be_moved_by_hand`: a new address goes through `address()`; a refused one changes nothing.
- [x] **Step 2: Run them.** Expected: FAIL.
- [x] **Step 3: Build it** after `team.html`, scene Team. "Team" is a row above "Preferences", only in Cloud. Escape and a click beside it close it. The second line under a name: "Here now" (from Task 7), else "Owner", else "Last here yesterday" if the server tells, else "Member". The invite box says "Works once, for 7 days. Send it to one person."; a link for someone's other computer, yours or theirs, says "Works once, for a day."
- [x] **Step 4: The quiet buttons** at the bottom: Open links, My computers, Deleted boards (with "Bring back" for the owner), Server (address, state, "Whoever runs it can read these boards", change the address).
- [x] **Step 5: Run all tests; commit** `feat(app): the Team list`

### Task 4: Boards between the two

**Files:** Modify `kanban-core/src/cloud/share.rs`, `sidebar.rs`, `start.rs`, `menus.rs` (`board_strips`), `cloud.rs`. Test: `kanban-core/src/cloud/tests.rs`, `cloud_tests.rs`, `lines.rs`.

**Interfaces — produces:**
- `share(from: &Store, board: &str) -> Result<Vec<Ask>, String>` (is there); `blank(name: &str, t: Template) -> Vec<Ask>`
- `keep(cloud: &Store, board: &str, to: &Store) -> Result<String, StoreError>`: the new local board's id.
- `App::ask_all(&self, asks: Vec<Ask>, then: fn(Result<Value, String>) -> Message) -> Task<Message>`: one after the other; the first refusal ends it.
- `Place.opens: Option<String>`: the board to show once it has arrived.

- [x] **Step 1: Write the failing tests**
  - `a_copy_on_this_computer_is_my_own`: cards, archive and pages are the same; board and pages have new ids; `people` and every `who` are gone; Sam's comment begins with `Sam: `; the cloud board is unchanged.
  - `a_new_cloud_board_opens_when_it_comes`: "New board" in Cloud sends `StartBoard` and `FinishBoard`, and the board opens on arrival, not before.
  - `only_the_owner_deletes_boards`: the strip "Delete board" is there for the owner only, asks once, and sends `DeleteBoard`.
  - `copying_says_what_stays`: a board with 3 files: "Your team has a copy now. Its 3 files stay on this computer for now."; a page over 5 MB is named and nothing is sent.
  - In `lines.rs`, `a_copy_that_was_cut_off_never_shows`: the connection ends between two pages; nobody gets the board, and copying again works.
- [x] **Step 2: Run them.** Expected: FAIL.
- [x] **Step 3: Build it.** In a board's menu: "Copy to cloud" in Local (off, with the reason, when there's no team or no connection), "Copy to this computer" in Cloud. While a board is on its way, its row is in the list, faded, with "Copying…".
- [x] **Step 4: Run all tests; commit** `feat: copy boards to the cloud and back`

### Task 5: Cards have people

**Files:** Modify `details.rs`, `card_editor.rs`, `board_view.rs`, `filter_bar.rs`, `menus.rs`, `alerts.rs`, `../prefs.rs`, `preferences.rs`, `../winnotify.rs`, `kanban-core/src/search.rs`, `cloud/{session,tell}.rs`.

**Interfaces — produces:**
- `Detail::People` ("Who", icon `users`), in the list of details only on a shared board: `details::all(shared: bool) -> &'static [Detail]` replaces `Detail::ALL`. `Pick::Person(String)` adds or takes off.
- `Filter.people: Vec<String>`; `filter_bar::Msg::Person(String)`
- `What::Given { card: String, title: String, by: Option<String>, ai: bool }`
- `NotifyPrefs.cloud_due: CloudDue`, `enum CloudDue { Mine, All, Off }`, default `Mine`
- `App::show_board(&mut self, id: &str) -> Task<Message>`: also when it's in the other profile.

- [x] **Step 1: Write the failing tests**
  - `a_card_is_given_to_people`: `Pick::Person` twice adds and removes; the circles don't offer someone who's gone; a local board has no "Who".
  - `mine_finds_my_cards`: the filter's group "Who" has "Mine" first, then everyone else; two people chosen shows cards of either; it counts in `active_count`; `prune` drops someone who's gone.
  - Core, `i_am_told_when_i_get_a_card`: Sam's `UpdateCard`, `AddCard` or batch that puts me on a card leaves one `Given`; my own, my AI's, a card I already had, and the same news heard twice leave none.
  - `reminders_come_from_both`: Local shows, a cloud card of mine and one of Sam's are due: one note with the local ones and mine. With `All` also Sam's, with `Off` neither. Clicking the note shows Cloud with that card open.
  - `faces_are_on_the_card`: a card with people shows their faces at the end of its last line, also when the card is compact and has nothing else.
- [x] **Step 2: Run them.** Expected: FAIL.
- [x] **Step 3: Build it.** `check_due` reads both folders; keys stay `board/card`. `Given` pops up as "Mika gave you “Pick a host”" and, when Puffling isn't in front, as a Windows notification under the switch "When someone gives me a card". Preferences, Notifications: "Cards on this computer" and "Cloud cards: given to me / all / none".
- [x] **Step 4: Run all tests; commit** `feat: give cards to people`

### Task 6: Messages, and what waits

**Files:** Create `messages.rs`, `kanban-core/src/cloud/settle.rs`. Modify `top_bar.rs`, `sidebar.rs`, `cloud.rs`, `docs/pages.rs`, `kanban-core/src/store.rs`, `cloud/tell.rs`.

**Interfaces — produces:**
- `enum Settle { Drop, Theirs, Mine, Both, Again, BringBack }`
- `Notice::ways(&self) -> &'static [Settle]`; `Store::settle(&self, notice: &str, how: Settle) -> Result<(), StoreError>`
- `Store::waiting(&self) -> Result<Vec<Waits>, StoreError>`, `struct Waits { board: String, text: String, at: Timestamp }`
- `Place.notices: Vec<Notice>`, newest first; `Place.waits: Vec<Waits>`

| Message | Buttons |
|---|---|
| Both changed the same part of a page or description | **See both**: a window with the two versions; a click keeps one, "Keep both" puts yours under theirs |
| You also changed the title and yours came later | **Use Sam's**, **Keep mine** |
| Sam deleted it, your change wasn't saved | **Bring it back** (with your change), x |
| It changed since, so it wasn't deleted | **Delete it anyway**, x |
| Refused for another reason | **Try again**, x |
| Mika gave you a card | **Open it**, x |
| A file was moved to Documents | **Show it**, x |
| Renamed, not shared any more | x |

- [x] **Step 1: Write the failing tests** (core)
  - `bringing_back_keeps_my_change`: Sam deletes a card I rename; `BringBack` restores it with my title, as two changes of mine; the message is gone. Also for an archived card and a page.
  - `mine_goes_in_the_right_place`: `Mine` puts my version where theirs is, also when blocks were added above; `Both` puts it below.
  - `a_version_is_never_lost`: their version isn't on the page any more: `Mine` adds my block at that place and leaves everything else.
  - `theirs_only_if_it_still_fits`: the title was changed a third time: `Theirs` is refused with "It was changed again since", and the message stays.
  - `dealt_with_stays_so`: a settled message doesn't come back after a restart, and one added meanwhile by the line isn't lost.
- [x] **Step 2: Write the failing tests** (app)
  - `the_number_is_on_the_dots`: 4 messages: the folded dots show 4 in amber; with the tools out, "Messages" has it and the dots don't. With no messages, the dots show the number of filters as they do today. Local shows none, and has no "Messages".
  - `a_message_goes_once_it_is_dealt_with`; `the_last_one_closes_the_list`; `open_it_opens_the_card`.
  - `only_what_lasts_is_shown`: `sending(state, waits, now)` is `None` when connected and the oldest change is under 2 s old; `"3 waiting"` after that; `"Offline"` when `Waiting`; `"Update needed"` or `"New link needed"` when `Stopped`.
- [x] **Step 3: Run them.** Expected: FAIL.
- [x] **Step 4: Build `settle`.** `notices.jsonl` is written anew without the settled line, under its lock, through a temporary file. `BringBack` takes back the newest entry that removed the thing, then makes the refused change again.
- [x] **Step 5: Build the screens** after `team.html`, scene Messages. "Messages" is the fifth tool, a bell. Messages also pop up once, as they do now. A page with an unanswered one has an amber dot in the list. The row for what waits is above "Team"; a click shows the changes in words and "Try now".
- [x] **Step 6: Run all tests; commit** `feat: messages with their own buttons`

### Task 7: Who's here, and where they type

**Files:** Create `here.rs`, `../widgets/carets.rs`. Modify `wire.rs`, `desk.rs`, `line.rs`, `cloud.rs`, `top_bar.rs`, `board_view.rs`, `docs/{mod,editor,pages}.rs`, `mod.rs`. Test: there, and `desk_tests.rs`, `lines.rs`.

**Interfaces — produces:**
- `ToServer::Here { spot: Option<Spot> }`, `FromServer::Here { computer: String, person: String, spot: Option<Spot> }`
- `struct Spot { board: String, on: On }`, `enum On { Board, Card { id: String }, Page { id: String, caret: Option<Caret> } }`
- `struct Caret { block: usize, at: usize, near: String, typing: bool }`: `at` counts characters; `near` is up to 24 characters before it.
- `Handle::here(&self, spot: Option<Spot>)`, `Say::Here(Vec<(String, Spot)>)`: person and place, one for each person.
- `here::find(caret: &Caret, blocks: &[Block]) -> Option<(usize, usize)>`: block and byte.
- `carets<'a, M>(content, text: &str, spans, size: f32, font: Font, wraps: bool, marks: Vec<Mark>) -> Element<'a, M>`; `enum Mark { Caret { at: usize, name: String, color: Color, typing: bool }, Wash { range: Range<usize>, color: Color, since: Instant } }`

- [x] **Step 1: Write the failing tests**
  - Server, `places_are_passed_on_and_forgotten`: Robin hears where Sam is; someone who connects later hears it at once; when Sam's line ends, everyone hears `None`; the database file doesn't have it. `a_place_is_small`: over 4 KB is dropped without cutting the line. A board that isn't there is dropped as well.
  - Line, `places_dont_flood`: 100 calls in 1 s send at most 6 messages, the last one among them. After a reconnect the place is sent again; while offline `Say::Here` is empty.
  - `a_cursor_finds_its_words`: same text: exact; three letters typed before it on my side: it moves along; a block added above: it's found in the next one; `"añ🎉b"` at 3: byte 7; text gone: the end of that block; no such block: `None`.
  - `i_am_where_i_look`: board, open card, open page with caret; in Local, or in the tray, `None`. Two seconds after the last key `typing` is `false`.
  - `carets.rs`, `it_is_where_the_editor_has_it`: for a wrapped text with bold words, the drawn place at 5 offsets is within 1 px of iced's own caret there.
  - `nobody_typing_draws_nothing`: with only resting cursors the widget asks for no redraw.
- [x] **Step 2: Run them.** Expected: FAIL.
- [x] **Step 3: The messages.** The server keeps a place only in its `Line`. The line sends the newest place at most every 200 ms.
- [x] **Step 4: The cursors**, look A of "Typing together": a 2 px line in the person's color with a flag above it (below in the first line of the page, if there's no room). Dots hop while typing; the flag fades 2 s after the last key, and comes back under the pointer. The place comes from a paragraph laid out like the editor's text, with `span_bounds` of the piece before the cursor. Words that came in shine in the writer's color for 1.6 s: the piece of each block that `Editor::take` changed, with the person from the page's newest entry.
- [x] **Step 5: The rest**: faces at the top right with the popover ("Typing in Guide", "Has “Pick a host” open", "Looking at the board"); a ring and "Robin has this open" on a card; a small face on a page in the list; "Here now" in Team.
- [x] **Step 6: Run all tests; commit** `feat: see who's here and where they type`

### Task 8: Try it, measure it, review it

- [x] **Step 1: Trial** with a server and two windows on this computer, in temporary folders, after asking the owner for the screen: join by link, invite, give a card, type in one page together, two changes to one line, delete under an edit, go offline and back, remove a person, switch profiles while connected.
- [x] **Step 2: Measure** with release builds, and compare with part 3:

| What | At most |
|---|---|
| Switching profiles, 10 boards | 100 ms |
| A key typed here until the cursor moves there | 400 ms |
| Longest wait in a window while someone types in the same page | 16 ms |
| Connected, someone's cursor resting, window left alone | 0.00 s of processor time in 60 s |
| The app's size | 1 MB more |

- [x] **Step 3: Independent review** by a fresh reviewer on the most capable model, with the Review Focus and the rulings. One pass of fixes, each with a test that failed first.
- [x] **Step 4: Remove** the temporary folders and credentials. Write "Built, and left for later" at the end of this plan. Commit.

## Not in this part

- Files and own icons on cloud boards, and an AI's access to them: part 5.
- The trial with the team on a real host: part 6.
- Clashes shown in their place on the page, as §6 of the spec had it: they're in Messages, as picked from the mockup.
- Own pictures as faces, and telling people who are away from the keyboard from those who aren't: nobody asked.

## Built, and left for later
Built on 2026-12-16 and tried with two windows and a server on one computer: joining, inviting, giving a card, one page written together, two changes to one line, deleting what someone else changed, offline and back, switching profiles, removing someone while they type.

| Measured (release) | |
|---|---|
| Switching profiles, 10 boards | 15 to 24 ms |
| A key typed until it and the cursor show in the other window | 0.35 s. It was 0.8 to 1.25 s: the page waited for autosave, then for the file watcher |
| Moving the cursor without typing | about 10 ms |
| Someone else's words coming into an open page | 7 ms; 13.5 ms after 900 saves |
| Connected, left alone for 60 s | 0.0 s of processor time, for both windows and the server. Measured before the last fix, which changes nothing at rest |
| The app | 31.6 MB, 0.7 MB more |

The trial also found that no board opened after joining. That's fixed.

Left for later:
- While someone types without a pause, the others see the dots; the words come at the first pause of 0.2 s.
- Copying a board to or from the cloud reads all its pages on the window's thread; big boards stop it for a moment.
- If the connection drops just after a copy finished, it says it failed although the board arrives. Trying again makes a second one.
- An invite link isn't shown if the Team list is closed before it comes. It's under Open links. After someone used it, the open list still shows it.
- If Documents can't be written when one is removed from the team, what was being typed is lost, with an error.
- A copied board gets another default color.
- The name under a tool of the top bar is half hidden by its open menu. It was so before.
