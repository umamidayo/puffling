# Stage 7: Windows Notifications and Sounds — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Kanban tells you about due cards, Claude's changes and full columns through Windows notifications, and plays short built-in or uploaded sounds, all adjustable in Preferences.

**Architecture:** Three new files in the app. `sound.rs` plays and imports sounds, `winnotify.rs` shows Windows notifications and reports clicks, and `app/alerts.rs` decides what deserves either. While handling a message, the app only *queues* cues and notes. `App::update` turns the queue into at most one sound and a few notifications, run off the UI thread. Tests can therefore check every decision without making a noise or touching Windows.

**Tech Stack:** Rust, iced =0.14.0, `rodio` 0.23.0 (already used), `windows` 0.62.2 (already in the build through `rodio` and `trash`; now used directly), `windows-sys` 0.52 (already used).

**Spec:** `docs/superpowers/specs/2026-12-11-kanban-design.md` §6.2, §7.2, §7.3 (WIP limits), §7.7, §12, §13 (6, 13, 14)

## Global Constraints

- `iced = "=0.14.0"`; no web tech; edition 2024, rust-version 1.91.
- New dependency line, under `[target.'cfg(windows)'.dependencies]`: `windows = { version = "0.62.2", features = ["Data_Xml_Dom", "Foundation", "UI_Notifications"] }`. Also add `"Win32_System_Registry"` to the `windows-sys` features. Nothing else.
- Uploaded sounds are WAV, MP3, OGG or FLAC, at most 10 MB, decoded before they're accepted, and copied to `<data>/sounds/<id>.<ext>`. Playback stops at 10 s with a fade.
- Never crash on a bad file or a missing sound device.
- Nothing here blocks the UI thread: sounds, notifications and imports run through `blocking(…)` (move it from `docs/mod.rs` to `app/mod.rs`).
- Tests never play a sound, show a notification or write to the registry. The ones that must are `#[ignore]`d and run by hand.
- `cargo test --workspace` passes and `cargo clippy --workspace --all-targets -- -D warnings` is clean at every commit. Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Calls made here (please check)

The spec leaves these open. Each is easy to change.

1. **Everything starts on**, at 50% volume, except quiet hours (off; 22:00–08:00 once turned on).
2. **Claude and WIP notifications appear only when Kanban isn't the active window.** While you're looking at it, its own messages already say so. Due-date notifications always appear.
3. **Due today counts too**, not only tomorrow and overdue.
4. **Cards in a board's last column never count as due.** That column means done.
5. **Each card is announced once per stage** (tomorrow, today, overdue), even after a restart. Changing its date starts over. Several due cards share one notification.
6. **A burst of Claude changes makes one pop-up and one sound per 30 seconds.** Later changes update the same notification quietly.
7. **Quiet hours** stop notifications and the two sounds you don't cause yourself (Claude, notification). Moving a card yourself still makes its sound. Due cards wait until quiet hours end; Claude and WIP ones are dropped, since Activity lists them.
8. **One sound at a time.** The order when several apply: reached the last column, Claude, card moved, notification. A sound that's switched off gives way to the next.
9. **If Kanban plays no sound, Windows plays its own** with a notification. That follows the spec.

## What the spike showed (binding)

Checked on 2026-12-12 with throwaway code, on this machine:

- `ToastNotificationManager::CreateToastNotifierWithId` + `Show` works for a plain exe, from any thread, in about 10 ms. `<audio silent="true"/>` is accepted.
- Without registration, `Setting()` returns "Element not found" although `Show` works. With the value `DisplayName` under `HKCU\Software\Classes\AppUserModelId\<id>` it returns `Enabled` (0). So register first, and treat an *error* from `Setting()` as fine.
- `LoadXml` refuses control characters ("An invalid character was found in text content"). Strip them; escape `& < > "`.
- **`Player` reports empty while the end of the sound is still in the device's buffer** (a 90 ms tone "ended" after 58 ms). Keep the sink alive 250 ms longer, or short sounds lose their tail.
- Opening the sound device takes about 20 ms.
- **Not checked:** clicking a notification, and whether Windows then lets Kanban come to the front. Task 6 checks both. If Windows refuses, the taskbar button flashes instead.

## Review Focus

1. Claude makes 40 changes in a minute → one or two pop-ups and sounds, not 40. *(Task 4)*
2. An uploaded sound was deleted, is damaged, or the data folder changed → the built-in sound plays, and Preferences says why, once. *(Task 2)*
3. Quiet hours across midnight, and a card that becomes due during them → announced after they end, not lost. *(Tasks 1, 4)*
4. Restarting Kanban, or leaving it open for days → an overdue card isn't announced again. *(Task 4)*
5. A card title with `<`, `&`, control characters or 5,000 letters → the notification still shows. *(Task 3)*
6. Clicking a notification while a card or page has unsaved typing → nothing typed is lost. *(Task 4)*

## File map

| File | Responsibility |
|---|---|
| `crates/kanban/src/prefs.rs` | `SoundPrefs`, `NotifyPrefs`, quiet hours |
| `crates/kanban/src/sound.rs` (new) | built-in sounds, import, playing one sound |
| `crates/kanban/src/winnotify.rs` (new) | showing a Windows notification, click events |
| `crates/kanban/src/app/alerts.rs` (new) | what to announce, the queue, due cards |
| `crates/kanban/src/app/mod.rs` | hooks: `run_op_on`, `on_disk`, `set_ctx`, `update`, `subscription`, `boot` |
| `crates/kanban/src/app/preferences.rs` | tabs: General, Notifications, Sounds |

---

### Task 1: Preferences and the sound engine

**Files:**
- Modify: `crates/kanban/src/prefs.rs`, `crates/kanban/src/main.rs`, `crates/kanban/Cargo.toml`
- Create: `crates/kanban/src/sound.rs`

**Interfaces:**
- Consumes: `media::decoder(&Path) -> Result<Decoder<_>, String>`, `kanban_core::ids::new_id`, `kanban_core::storage::atomic_write`
- Produces, in `prefs.rs` (all `#[serde(default)]`):
  - `enum SoundEvent { Moved, Done, Claude, Notification }` with `const ALL: [SoundEvent; 4]` (derive `Copy, Eq, Hash`)
  - `struct SoundChoice { on: bool, file: Option<String>, name: String }` — `file` is the name inside `sounds/`, `name` what the user's file was called
  - `struct SoundPrefs { on: bool, volume: u8, moved: SoundChoice, done: SoundChoice, claude: SoundChoice, notification: SoundChoice }`, with `choice(&self, SoundEvent) -> &SoundChoice` and `choice_mut`
  - `struct NotifyPrefs { due: bool, claude: bool, wip: bool, quiet: bool, quiet_from: jiff::civil::Time, quiet_to: jiff::civil::Time }`, with `is_quiet(&self, now: jiff::civil::Time) -> bool`
  - `Prefs { …, sounds: SoundPrefs, notify: NotifyPrefs }`
- Produces, in `sound.rs`:
  - `pub const MAX_BYTES: u64 = 10 * 1024 * 1024;` and `pub const MAX_PLAY: Duration` (10 s)
  - `pub fn import(src: &Path, data_dir: &Path) -> Result<String, String>`
  - `pub fn file(data_dir: &Path, name: &str) -> Option<PathBuf>` — only a plain name without `/ \ :` or a leading dot
  - `fn builtin(e: SoundEvent) -> SamplesBuffer`, `fn gain(at: Duration) -> f32`
  - `pub fn play(e: SoundEvent, custom: Option<PathBuf>, volume: u8) -> Result<Option<String>, String>` — blocks until done. `Ok(Some(why))` means the built-in sound was used because the custom one failed. `Err` means there's no sound device.

- [ ] **Step 1: Write the failing tests**

`prefs.rs`:

```rust
#[test]
fn old_prefs_get_sounds_and_notifications() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("prefs.json"), r#"{"animations":false,"sounds":{"volume":20}}"#).unwrap();
    let p = Prefs::try_load(d.path()).unwrap();
    assert!(!p.animations && p.sounds.on && p.sounds.claude.on && p.notify.due && !p.notify.quiet);
    assert_eq!(p.sounds.volume, 20);
    assert_eq!(Prefs::default().sounds.volume, 50);
}

#[test]
fn quiet_hours_cross_midnight() {
    use jiff::civil::time;
    let mut n = NotifyPrefs { quiet: true, ..Default::default() }; // 22:00–08:00
    assert!(n.is_quiet(time(23, 0, 0, 0)) && n.is_quiet(time(0, 0, 0, 0)) && n.is_quiet(time(7, 59, 0, 0)));
    assert!(!n.is_quiet(time(8, 0, 0, 0)) && !n.is_quiet(time(21, 59, 0, 0)));
    (n.quiet_from, n.quiet_to) = (time(12, 0, 0, 0), time(13, 0, 0, 0));
    assert!(n.is_quiet(time(12, 30, 0, 0)) && !n.is_quiet(time(23, 0, 0, 0)));
    n.quiet_to = n.quiet_from; // an empty range is never quiet
    assert!(!n.is_quiet(time(12, 0, 0, 0)));
    n = NotifyPrefs::default();
    assert!(!n.is_quiet(time(23, 0, 0, 0)), "off");
}
```

`sound.rs` (use `media::wav(seconds)` for real audio):

- `import_copies_under_a_new_name`: `Ding.WAV` is accepted, the result ends in `.wav`, and `file(data_dir, &it)` is a file with the same bytes.
- `import_refuses_bad_files`: text named `x.mp3`, a `.txt`, and an 11 MB file each give an error that names the problem, and `sounds/` stays empty.
- `names_outside_sounds_are_refused`: `file` is `None` for `..\x.wav`, `a/b.wav`, `C:x.wav`, `.x` and `""`.
- `long_sounds_fade_and_stop`: `gain` is `1.0` at 0 s and 9 s, between 0 and 1 at 9.75 s, and `0.0` at 10 s and 60 s.
- `builtin_sounds_are_short_and_different`: each is 80–600 ms long with no sample above 1.0, starts and ends below 0.01 (no click), and no two have the same samples.

Run: `cargo test -p kanban sound prefs`. Expected: doesn't compile.

- [ ] **Step 2: Implement**

- Built-in sounds are made in code from sine notes, so there are no sound files to ship or license. At 44,100 Hz mono, each note gets a 5 ms rise and then fades to zero over its length, at a peak of 0.5: `Moved` 520 Hz for 90 ms; `Done` 523, 659, 784 Hz for 110 ms each; `Claude` 880 then 1175 Hz for 120 ms each; `Notification` 740 then 587 Hz for 160 ms each.
- `gain`: 1 until 9.5 s, then straight down to 0 at 10 s.
- `play`: open the device (`log_on_drop(false)`), append the custom decoder or the built-in buffer, then loop every 20 ms setting `volume / 100 × gain(elapsed)` until the player is empty or 10 s have passed. A newer `play` ends an older one: a static `AtomicU64` counter goes up on each call, and the loop stops when it no longer holds its own number. Sleep 250 ms before dropping the sink after a normal end.

- [ ] **Step 3: Add `plays_builtin_and_falls_back`, ignored with `needs a sound device; run by hand`**

It plays all four at volume 10. It then plays with a missing custom file and asserts `Ok(Some(_))`.

- [ ] **Step 4: Run everything, then commit**

Run: the workspace tests, clippy, then `cargo test -p kanban plays_builtin -- --ignored`. Expected: pass, clean.

```bash
git add -A Cargo.lock crates && git commit -m "feat(app): sound engine and the preferences for sounds and notifications"
```

---

### Task 2: Sounds for your own moves

**Files:**
- Create: `crates/kanban/src/app/alerts.rs`
- Modify: `crates/kanban/src/app/mod.rs`, `crates/kanban/src/app/docs/mod.rs` (uses the moved `blocking`)

**Interfaces:**
- Consumes: Task 1
- Produces, in `alerts.rs`:
  - `#[derive(Default)] pub struct State { pub cues: Vec<SoundEvent>, pub sound_error: Option<String>, told: HashSet<SoundEvent> }` as `App::alerts`
  - `pub fn cue(op: &Op, board: &Board) -> Option<SoundEvent>` — `board` as it was before the op
  - `pub fn pick(cues: &[SoundEvent], prefs: &Prefs, quiet: bool) -> Option<SoundEvent>`
  - `App::flush_alerts(&mut self) -> Task<Message>`, batched into `App::update` next to `load_media`; clears the queue every time
  - `alerts::Msg::Played(SoundEvent, Result<Option<String>, String>)` as `Message::Alerts`

- [ ] **Step 1: Write the failing tests**

```rust
#[test]
fn moves_have_a_sound_and_reaching_the_end_has_its_own() {
    let (_d, mut app) = test_app();
    let a = add_card(&mut app, 0, "a");
    let b = board(&app).clone();
    let (mid, last) = (b.columns[1].id.clone(), b.columns.last().unwrap().id.clone());
    let go = |to: &str| Op::MoveCard { card_id: a.clone(), to_column: to.into(), to_index: 0 };
    assert_eq!(cue(&go(&mid), &b), Some(SoundEvent::Moved));
    assert_eq!(cue(&go(&last), &b), Some(SoundEvent::Done));
    // A drop into another lane moves and edits in one step.
    assert_eq!(cue(&Op::Batch { ops: vec![go(&last)] }, &b), Some(SoundEvent::Done));
    assert_eq!(cue(&Op::RemoveCard { card_id: a.clone() }, &b), None);
    // Sorting within the last column isn't reaching it.
    let mut done = b.clone();
    let card = done.columns[0].cards.remove(0);
    done.columns.last_mut().unwrap().cards.push(card);
    assert_eq!(cue(&go(&last), &done), Some(SoundEvent::Moved));
}

#[test]
fn one_sound_and_only_if_wanted() {
    use SoundEvent::*;
    let mut p = Prefs::default();
    assert_eq!(pick(&[Notification, Claude], &p, false), Some(Claude));
    assert_eq!(pick(&[Moved, Done], &p, false), Some(Done));
    p.sounds.claude.on = false;
    assert_eq!(pick(&[Notification, Claude], &p, false), Some(Notification));
    // Quiet hours: only what you did yourself.
    assert_eq!(pick(&[Notification, Claude, Moved], &p, true), Some(Moved));
    p.sounds.on = false;
    assert_eq!(pick(&[Moved], &p, false), None);
}
```

- `failed_moves_are_silent`: `run_op` with an unknown card leaves `alerts.cues` empty; a real move leaves `[Moved]`.
- `broken_sound_is_reported_once`: two `Played(Claude, Ok(Some("…")))` messages set `sound_error` the first time; after it's cleared, the second leaves it `None`. `Played(_, Err(_))` adds no toast.

Run: `cargo test -p kanban alerts`. Expected: doesn't compile.

- [ ] **Step 2: Implement**

`run_op_on` works out the cue from `self.ctx` when that's the board being changed, and queues it only when the op succeeds. Undo and redo stay silent. `flush_alerts` takes the queue, calls `pick`, and returns a `Task` running `sound::play` with `sound::file(…)`. A custom name that isn't a safe file name counts as broken, not as built-in. A sound that fails with no device is ignored here; only the ▶ button (Task 5) says so.

- [ ] **Step 3: Run everything, then commit**

```bash
git add -A crates && git commit -m "feat(app): sounds when you move cards"
```

---

### Task 3: Windows notifications

**Files:**
- Create: `crates/kanban/src/winnotify.rs`
- Modify: `crates/kanban/src/main.rs`, `crates/kanban/Cargo.toml`

**Interfaces:**
- Produces:
  - `pub struct Target { pub board: String, pub card: Option<String> }` (derive `Clone, Debug, PartialEq`)
  - `pub struct Note { pub tag: String, pub title: String, pub body: String, pub target: Option<Target>, pub quietly: bool }` — the same `tag` replaces the earlier note; `quietly` updates it without a pop-up
  - `fn xml(n: &Note, silent: bool) -> String`
  - `pub fn show(n: &Note, silent: bool) -> Result<(), String>` — blocking
  - `pub fn clicks() -> Subscription<Target>`

- [ ] **Step 1: Write the failing tests**

- `any_text_makes_valid_xml`: for titles `a <b> & "c"`, `tab\u{1}\u{0}end`, 5,000 × `é`, and `🎉`, parse `xml(…)` with `XmlDocument::LoadXml` (this shows nothing). Assert that it loads and that the first `<text>` node's `InnerText` is the title without control characters, cut to 200 characters. Never cut inside a character.
- `silent_only_when_asked`: the `<audio silent="true"/>` element appears only when `silent` is true.
- `#[ignore = "shows a real notification; run by hand"] notification_shows`: `show` returns `Ok` for a note with a tag, and again for the same tag with `quietly`.

Run: `cargo test -p kanban winnotify`. Expected: doesn't compile.

- [ ] **Step 2: Implement**

- The app id is `Kanban.Desktop`. Before the first notification of a run, register it with one `RegSetKeyValueW` call: `HKEY_CURRENT_USER`, `Software\Classes\AppUserModelId\Kanban.Desktop`, `DisplayName` = `Kanban`.
- `show` uses the `ToastGeneric` template with two `<text>` lines, `SetTag`, `SetGroup("kanban")` and `SetSuppressPopup(quietly)`. Windows limits tags to 64 characters.
- If `Setting()` returns `Ok` with anything but `Enabled`, return `Err("Windows has notifications turned off for Kanban")`. Carry on when it returns an error.
- Keep each shown `ToastNotification` in a static map by tag; otherwise its click handler is dropped. Its `Activated` handler sends the `Target` to whichever sender `clicks()` last registered.
- Other platforms aren't supported (spec §2), so no fallback is needed.

- [ ] **Step 3: Run everything, then commit**

Run: the workspace tests, clippy, then `cargo test -p kanban notification_shows -- --ignored`. Expected: pass, clean.

```bash
git add -A Cargo.lock crates && git commit -m "feat(app): show Windows notifications"
```

---

### Task 4: What gets announced

**Files:**
- Modify: `crates/kanban/src/app/alerts.rs`, `crates/kanban/src/app/mod.rs`

**Interfaces:**
- Consumes: Tasks 1–3, `activity::entries_after`, `Store::{list_boards_lenient, load_board}`
- Produces:
  - `State` gains `notes: Vec<Note>`, `focused: bool` (starts `true`, so `Default` is written by hand), `seen: HashMap<String, Option<String>>` (board id → newest entry seen), `burst: HashMap<String, Instant>` (board id → when a Claude change last made a pop-up or sound), `announced: Announced`
  - `enum Stage { Overdue, Today, Tomorrow }`, `fn stage(due: Date, today: Date) -> Option<Stage>`
  - `struct DueCard { board: String, board_name: String, card: String, title: String, due: Date, stage: Stage }`
  - `type Announced = BTreeMap<String, (Date, Stage)>` keyed `"<board>/<card>"`, saved as `<prefs dir>/due-announced.json`
  - `fn newly_due(announced: &mut Announced, found: Vec<DueCard>) -> Vec<DueCard>` — also forgets cards that are no longer due
  - `fn due_note(cards: &[DueCard]) -> Note`
  - `App::check_due(&mut self, now: jiff::civil::DateTime)` and `App::claude_changed(&mut self, board: &str, now: Instant)`
  - `alerts::Msg::{Hourly, Clicked(Target), Focus(bool)}`

- [ ] **Step 1: Write the failing tests**

Drive them through `app.handle(…)` or the methods above, so the queue can be read before `update` empties it. "Claude" is a second `Store` with `Author::Claude` on the same folder, as in `activity_panel`'s tests.

- `due_stages`: today is 2026-12-12. The 11th is `Overdue`, the 12th `Today`, the 13th `Tomorrow`, the 14th `None`.
- `due_cards_are_announced_once`: an overdue card and one due tomorrow give one note whose title is `2 cards need attention` and whose body names both. A second check queues nothing. Neither does a new `App` on the same folder. The next day, the one due tomorrow is announced again as `Today`. Changing a card's date announces it again.
- `one_due_card_opens_that_card`: the title is `“Fix login” is due tomorrow`, the body is the board's name, and `target.card` is that card.
- `done_and_archived_cards_are_not_due`: cards in the last column or in the archive aren't announced, on any board. On a board with a single column they are.
- `due_waits_for_quiet_hours`: with quiet hours on, a check at 23:00 queues nothing, and the one at 08:00 does. The same goes for `notify.due` being off and then turned on.
- `claude_changes_come_in_bursts`: with the window unfocused, Claude adds 3 cards → one note, `Claude: <newest change>` with `and 2 more` in the body, not `quietly`, and one `Claude` cue. Another change 10 s later → a note with `quietly`, and no cue. One 40 s later → a normal note and a cue.
- `claude_on_another_board_is_announced`: same, for a board that isn't open; the target is that board. Opening the app with old Claude entries in the log announces nothing.
- `focused_window_gets_no_claude_or_wip_notes`: focused → the `Claude` cue but no note.
- `wip_note_when_a_column_overfills`: unfocused, Claude overfills a column on the open board → a note with `“Doing” is over its WIP limit (2 / 1)`.
- `click_never_drops_typing`: with the card editor open and changed, `Clicked(target)` leaves the modal as it was. With nothing open, it selects the board and opens the card. For a card that's gone, only the board opens.

Run: `cargo test -p kanban alerts`. Expected: doesn't compile, or the new tests fail.

- [ ] **Step 2: Implement**

- `App::open` fills `seen` with the newest entry of every board. `on_disk` calls `claude_changed` for every `DiskEvent::Board(id)`, open or not, *before* the reload, so a board that's waiting for a drag or an edit to end is still announced.
- `claude_changed` reads the entries after `seen`, updates `seen`, and keeps Claude's entries from the last 5 minutes. (A board that arrives by sync or from a trimmed log must not announce old history.) Nothing left → return.
- WIP notes are queued in `set_ctx`, where the in-app message already is. The tag is `wip-<board>`; Claude's is `claude-<board>`; due cards use `due`.
- `flush_alerts`: during quiet hours, drop the notes. If any are left, add the `Notification` cue unless all are `quietly`. Show each with `silent = pick(…).is_some()`. Ignore errors; the test button in Task 5 reports them.
- `check_due` returns early if `notify.due` is off or it's quiet, *without* marking anything as announced. It runs from `App::boot`, from a `time::every(1 h)` subscription, and after `switch_data_folder`. If saving `due-announced.json` fails, carry on; the in-memory copy still prevents repeats.
- Due note wording: one card → as tested. Several → the title `N cards need attention`, the body up to three lines `<title> — overdue | due today | due tomorrow`, then `and N more`.
- `Focus` comes from `window::Event::{Focused, Unfocused}` in the existing event listener.
- `Clicked`: un-minimize and focus the window (`window::minimize(id, false)`, `window::gain_focus`, plus `window::request_user_attention` in case Windows refuses). Then, only if no modal is open and `leave_doc()` succeeds, select the board, switch to the Board tab and open the card.

- [ ] **Step 3: Run everything, then commit**

```bash
git add -A crates && git commit -m "feat(app): notifications for due cards, Claude's changes and full columns"
```

---

### Task 5: Preferences

**Files:**
- Modify: `crates/kanban/src/app/preferences.rs`

**Interfaces:**
- Consumes: Tasks 1–4
- Produces: `State.tab: Tab` (`General`, `Notifications`, `Sounds`); `Msg::{Tab, NotifyDue(bool), NotifyClaude(bool), NotifyWip(bool), Quiet(bool), QuietFrom(Time), QuietTo(Time), TestNotification, Tested(Result<(), String>), SoundsOn(bool), Volume(u8), VolumeDone, SoundOn(SoundEvent, bool), PickSound(SoundEvent), SoundPicked(SoundEvent, Option<PathBuf>), SoundImported(SoundEvent, Result<(String, String), String>), BuiltinSound(SoundEvent), Preview(SoundEvent), Previewed(Result<Option<String>, String>)}`

- [ ] **Step 1: Write the failing tests**

- `notification_choices_save`: each toggle and both quiet times are in `Prefs::load` afterwards.
- `uploaded_sound_is_saved_and_replaced`: after `SoundImported(Claude, Ok(("id1.wav", "Ding.wav")))` the choice is saved. After a second import, the first copy in `sounds/` is gone and the other events are untouched. `BuiltinSound(Claude)` removes the copy and clears the choice.
- `refused_sound_changes_nothing`: `SoundImported(Claude, Err("…"))` shows the message in the window and keeps the old choice.
- `volume_saves_when_released`: `Volume(80)` changes `app.prefs` but not the file; `VolumeDone` writes it. Closing the window with the slider still held also writes it.
- `broken_sound_note_shows_until_closed`: with `alerts.sound_error` set, `Close` clears it.

Run: `cargo test -p kanban preferences`. Expected: doesn't compile.

- [ ] **Step 2: Implement**

Three tabs, styled like the tabs in Board settings, so the window stays short at Large text size. What's there now goes under **General**.

- **Notifications:** checkboxes for `Due cards` ("The day before, on the day, and once overdue"), `Claude changed something` and `Column over its WIP limit` (both "When Kanban isn't the active window"); `Quiet hours` with two `pick_list`s of half hours, and "Kanban stays silent, apart from sounds for your own moves"; a `Send a test` button. The test ignores quiet hours and the checkboxes, and shows any error under itself.
- **Sounds:** a master checkbox, a volume slider 0–100 in steps of 5, then a row per event: checkbox, name (`Card moved`, `Card reaches the last column`, `Claude changed something`, `Notification arrived`), what plays (`Built-in` or the file's name, cut off), ▶, `Choose file…`, and `Use built-in` when a file is set. `sound_error` shows at the bottom.
- The file dialog filters on `wav, mp3, ogg, flac`. The import runs off the UI thread. The old copy is deleted only after the new choice is saved.
- ▶ plays even if that event or the master switch is off, and reports a missing sound device.

- [ ] **Step 3: Run everything, then commit**

```bash
git add -A crates && git commit -m "feat(app): notification and sound preferences"
```

---

### Task 6: A hands-on check

- [ ] Run it in a test copy with scratch data. Never use the owner's data folder or stop their running app. Ask before taking the screen. Check:

  - the test notification, its text, and that it's silent while Kanban plays its own sound
  - clicking it with Kanban behind another window, and minimized; with a half-edited card open
  - Claude (through `kanban mcp`) making one change and then twenty, with Kanban in the background and in front
  - an overdue card at startup; none on the next start
  - all four built-in sounds by ear (ask the owner: they're the judge), an uploaded MP3, a file over 10 s, and a deleted sound file
  - quiet hours covering the current time
  - Preferences at Small and Large text size
  - notifications turned off for Kanban in Windows Settings: ask the owner to flip that switch

## Left out on purpose

- Kanban must be running. There's no tray icon or background service (spec §13.6), and clicking an old notification after Kanban was closed does nothing.
- WIP notifications cover the board that's open; Claude overfilling a column on another board shows only as a Claude change.
- Notifications use Windows' default icon, because the app has no icon file yet.
- No buttons (such as Undo) on notifications.
- Creating, renaming or deleting a whole board by Claude isn't announced.
- Two open Kanban windows would each announce Claude's changes.
