//! What deserves a sound or a Windows notification. Handling a message only queues them;
//! `flush_alerts` then plays at most one sound and shows the notifications.
use super::{App, BoardTab, Editing, Message, Modal, blocking};
use crate::prefs::{CloudDue, Prefs, SoundEvent};
use crate::sound;
use crate::winnotify::{self, Note, Target};
use iced::Task;
use jiff::civil::{Date, DateTime};
use kanban_core::model::{Author, Board};
use kanban_core::ops::Op;
use kanban_core::storage::{load_json, save_json};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Claude's changes to a board make one pop-up and one sound in this time.
const BURST: Duration = Duration::from_secs(30);
/// Older changes by Claude arrived late (a sync, a trimmed log) and aren't news.
const NEWS: jiff::SignedDuration = jiff::SignedDuration::from_mins(5);
const ANNOUNCED_FILE: &str = "due-announced.json";

pub struct State {
    /// What happened while handling this message.
    pub cues: Vec<SoundEvent>,
    /// An uploaded sound that couldn't play, shown in Preferences until it's closed.
    pub sound_error: Option<String>,
    /// Events whose broken sound was already reported.
    pub told: HashSet<SoundEvent>,
    /// Windows notifications to show after this message.
    pub notes: Vec<Note>,
    /// Whether Kanban is the active window.
    pub focused: bool,
    /// The AI's recent changes that were looked at, per board.
    seen: HashMap<String, HashSet<String>>,
    /// Claude's changes from before this aren't news.
    started: jiff::Timestamp,
    /// Per board: when Claude last made a pop-up or sound, and how many changes came since.
    burst: HashMap<String, (Instant, usize)>,
    announced: Announced,
    /// The cards in the last due note, until Windows has shown it.
    due_sent: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        State {
            cues: Vec::new(),
            sound_error: None,
            told: HashSet::new(),
            notes: Vec::new(),
            focused: true,
            seen: HashMap::new(),
            started: jiff::Timestamp::now(),
            burst: HashMap::new(),
            announced: Announced::new(),
            due_sent: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Overdue,
    Today,
    Tomorrow,
}

impl Stage {
    fn text(self) -> &'static str {
        match self {
            Stage::Overdue => "overdue",
            Stage::Today => "due today",
            Stage::Tomorrow => "due tomorrow",
        }
    }
}

struct DueCard {
    board: String,
    board_name: String,
    card: String,
    title: String,
    due: Date,
    stage: Stage,
}

impl DueCard {
    fn key(&self) -> String {
        format!("{}/{}", self.board, self.card)
    }
}

/// What each card was last announced for, by "board/card".
type Announced = BTreeMap<String, (Date, Stage)>;

fn stage(due: Date, today: Date) -> Option<Stage> {
    if due < today {
        Some(Stage::Overdue)
    } else if due == today {
        Some(Stage::Today)
    } else if today.tomorrow().is_ok_and(|t| t == due) {
        Some(Stage::Tomorrow)
    } else {
        None
    }
}

/// The cards not announced yet at this stage. Also forgets cards that are no longer due.
fn newly_due(announced: &mut Announced, found: Vec<DueCard>) -> Vec<DueCard> {
    let before = std::mem::take(announced);
    found
        .into_iter()
        .filter(|c| {
            let key = c.key();
            let now = (c.due, c.stage);
            let known = before.get(&key) == Some(&now);
            announced.insert(key, now);
            !known
        })
        .collect()
}

/// `title` cut short, so what follows it still fits.
fn short(title: &str, max: usize) -> String {
    let mut out: String = title.chars().take(max).collect();
    if out.len() < title.len() {
        out.push('…');
    }
    out
}

/// One notification for all of `cards` (at least one).
fn due_note(cards: &[DueCard], now: DateTime) -> Note {
    const LINES: usize = 3;
    let first = &cards[0];
    let (title, body, card) = if cards.len() == 1 {
        (format!("“{}” is {}", short(&first.title, 60), first.stage.text()), first.board_name.clone(), Some(first.card.clone()))
    } else {
        let line = |c: &DueCard| format!("{} — {}", short(&c.title, 40), c.stage.text());
        let mut lines: Vec<String> = cards.iter().take(LINES).map(line).collect();
        if cards.len() > LINES {
            lines.push(format!("and {} more", cards.len() - LINES));
        }
        (format!("{} cards need attention", cards.len()), lines.join("\n"), None)
    };
    // Its own tag: a later note mustn't replace one that wasn't seen yet.
    Note { tag: format!("due-{}-{}", now.date(), now.hour()), title, body, target: Some(Target { board: first.board.clone(), card }), quietly: false }
}

#[derive(Debug, Clone)]
pub enum Msg {
    Played(SoundEvent, Result<Option<String>, String>),
    Hourly,
    Clicked(Target),
    Focus(bool),
    /// The notifications went out: the tags of those that failed, and the sound to play now.
    Shown { failed: Vec<String>, then: Option<SoundEvent> },
}

pub fn event_name(e: SoundEvent) -> &'static str {
    match e {
        SoundEvent::Moved => "Card moved",
        SoundEvent::Done => "Card reaches the last column",
        SoundEvent::Claude => "AI changed something",
        SoundEvent::Notification => "Notification arrived",
    }
}

/// The sound for `op`, given the board as it was before it.
pub fn cue(op: &Op, board: &Board) -> Option<SoundEvent> {
    match op {
        Op::MoveCard { card_id, to_column, .. } => {
            let last = board.columns.len().checked_sub(1)?;
            let from = board.find_card(card_id)?.0;
            Some(if from != last && board.columns[last].id == *to_column { SoundEvent::Done } else { SoundEvent::Moved })
        }
        Op::Batch { ops } => ops.iter().find_map(|o| cue(o, board)),
        _ => None,
    }
}

/// The one sound to play: the most telling one that's switched on. In quiet hours, only your own moves.
pub fn pick(cues: &[SoundEvent], prefs: &Prefs, quiet: bool) -> Option<SoundEvent> {
    use SoundEvent::*;
    [Done, Claude, Moved, Notification]
        .into_iter()
        .filter(|e| prefs.sounds.on && prefs.sounds.choice(*e).on && !(quiet && matches!(e, Claude | Notification)))
        .find(|e| cues.contains(e))
}

impl App {
    /// The uploaded file for `e`. A name that isn't a plain file name gives a path that can't be opened.
    pub(super) fn custom_sound(&self, e: SoundEvent) -> Option<PathBuf> {
        let name = self.prefs.sounds.choice(e).file.as_deref()?;
        Some(sound::file(&self.local_folder(), name).unwrap_or_default())
    }

    pub(super) fn start_alerts(&mut self) {
        self.alerts.announced = load_json(&self.prefs_dir.join(ANNOUNCED_FILE)).unwrap_or_default();
    }

    /// Announces cards that became due tomorrow, due today or overdue, on every board.
    pub(super) fn check_due(&mut self, now: DateTime) {
        let n = &self.prefs.notify;
        if n.is_quiet(now.time()) {
            return;
        }
        let (mut found, mut read) = (Vec::new(), HashSet::new());
        let shown = Some(self.store.clone());
        let (local, cloud) = if self.shows_cloud() { (self.other_store(), shown) } else { (shown, self.other_store()) };
        let me = cloud.as_ref().and_then(|s| s.me().ok().flatten());
        let local = local.filter(|_| n.due).map(|s| (s, false));
        let cloud = cloud.filter(|_| n.cloud_due != CloudDue::Off).map(|s| (s, n.cloud_due == CloudDue::Mine));
        let boards = local.into_iter().chain(cloud).flat_map(|(s, mine)| s.list_boards_lenient().unwrap_or_default().0.into_iter().map(move |b| (b, mine)));
        for (b, mine) in boards {
            read.insert(b.id.clone());
            // The last column means done.
            let open = if b.columns.len() > 1 { &b.columns[..b.columns.len() - 1] } else { &b.columns[..] };
            for card in open.iter().flat_map(|c| &c.cards).filter(|c| !mine || c.people.iter().any(|p| Some(p) == me.as_ref())) {
                if let Some(due) = card.due
                    && let Some(stage) = stage(due, now.date())
                {
                    found.push(DueCard { board: b.id.clone(), board_name: b.name.clone(), card: card.id.clone(), title: card.title.clone(), due, stage });
                }
            }
        }
        found.sort_by_key(|c| c.due);
        let before = self.alerts.announced.clone();
        let new = newly_due(&mut self.alerts.announced, found);
        // Boards that can't be read right now or live in another data folder keep what was announced.
        let kept = before.iter().filter(|(k, _)| k.split_once('/').is_some_and(|(b, _)| !read.contains(b)));
        self.alerts.announced.extend(kept.map(|(k, v)| (k.clone(), *v)));
        if !new.is_empty() {
            self.alerts.notes.push(due_note(&new, now));
            self.alerts.due_sent = new.iter().map(DueCard::key).collect();
        }
        if self.alerts.announced != before {
            self.save_announced();
        }
    }

    /// If this fails, the copy in memory still prevents repeats until the app closes.
    fn save_announced(&self) {
        let _ = save_json(&self.prefs_dir.join(ANNOUNCED_FILE), &self.alerts.announced);
    }

    /// Announces what Claude changed on `board` since the last look.
    pub(super) fn claude_changed(&mut self, board: &str, now: Instant) {
        // A log that can't be read right now changes nothing; the next event looks again.
        let (Ok(log), Ok(me)) = (self.store.activity(board), self.store.me()) else { return };
        // A log that can't be read right now changes nothing; the next event looks again.
        if log.is_empty() {
            return;
        }
        let since = self.alerts.started.max(jiff::Timestamp::now() - NEWS);
        let mut news: Vec<_> = log.iter().filter(|e| e.by == Author::Claude && e.who == me && e.at >= since).collect();
        // By id: on a shared board, what others did may come in before what one's own AI did.
        let seen = self.alerts.seen.insert(board.into(), news.iter().map(|e| e.id.clone()).collect()).unwrap_or_default();
        news.retain(|e| !seen.contains(&e.id));
        let Some(newest) = news.last() else { return };
        let running = self.alerts.burst.get(board).filter(|(at, _)| now.saturating_duration_since(*at) < BURST).copied();
        let (start, count) = running.map_or((now, news.len()), |(at, n)| (at, n + news.len()));
        self.alerts.burst.insert(board.into(), (start, count));
        if running.is_none() {
            self.alerts.cues.push(SoundEvent::Claude);
        }
        if self.prefs.notify.claude && !self.alerts.focused {
            // From disk: the sidebar's list may not have Claude's new board yet.
            let mut body = self.store.load_board(board).map(|c| c.board.name).unwrap_or_default();
            if count > 1 {
                body.push_str(&format!("\nand {} more", count - 1));
            }
            self.alerts.notes.push(Note {
                tag: format!("claude-{board}"),
                title: format!("{}: {}", self.signed(newest).words(), newest.text),
                body,
                target: Some(Target { board: board.into(), card: None }),
                quietly: running.is_some(),
            });
        }
    }

    /// `text` says who gave the card.
    pub(super) fn given_note(&mut self, board: &str, card: &str, text: String, body: String) {
        if self.prefs.notify.given && !self.alerts.focused {
            // Cards' ids are too long to stand in the tag beside the board's.
            self.alerts.notes.push(Note { tag: format!("given-{card}"), title: text, body, target: Some(Target { board: board.into(), card: Some(card.into()) }), quietly: false });
        }
    }

    /// `text` says which column of `board` just went over its limit.
    pub(super) fn wip_note(&mut self, board: &Board, text: String) {
        if self.prefs.notify.wip && !self.alerts.focused {
            self.alerts.notes.push(Note {
                tag: format!("wip-{}", board.id),
                title: text,
                body: board.name.clone(),
                target: Some(Target { board: board.id.clone(), card: None }),
                quietly: false,
            });
        }
    }

    /// Turns what was queued into at most one sound and the notifications.
    pub(super) fn flush_alerts(&mut self) -> Task<Message> {
        let mut cues = std::mem::take(&mut self.alerts.cues);
        let mut notes = std::mem::take(&mut self.alerts.notes);
        if cues.is_empty() && notes.is_empty() {
            return Task::none();
        }
        let quiet = self.prefs.notify.is_quiet(jiff::ZonedDateTime::now().time());
        if quiet {
            notes.clear();
        }
        if notes.iter().any(|n| !n.quietly) {
            cues.push(SoundEvent::Notification);
        }
        let sound = pick(&cues, &self.prefs, quiet);
        if notes.is_empty() {
            return self.play_cue(sound);
        }
        // The notification's own sound waits until Windows has shown one.
        let (after, at_once) = if sound == Some(SoundEvent::Notification) { (sound, None) } else { (None, sound) };
        let show = move || {
            let total = notes.len();
            let failed: Vec<String> = notes.into_iter().filter(|n| winnotify::show(n, sound.is_some()).is_err()).map(|n| n.tag).collect();
            Msg::Shown { then: after.filter(|_| failed.len() < total), failed }
        };
        let show = Task::future(blocking(show)).and_then(|m| Task::done(Message::Alerts(m)));
        Task::batch([show, self.play_cue(at_once)])
    }

    fn play_cue(&self, sound: Option<SoundEvent>) -> Task<Message> {
        sound.map_or_else(Task::none, |e| self.play_sound(e, move |r| Message::Alerts(Msg::Played(e, r))))
    }

    pub(super) fn play_sound(&self, e: SoundEvent, done: impl FnOnce(Result<Option<String>, String>) -> Message + Send + 'static) -> Task<Message> {
        let (custom, volume) = (self.custom_sound(e), self.prefs.sounds.volume);
        Task::perform(sound::start(e, custom, volume), done)
    }

    pub(super) fn broken_sound(&self, e: SoundEvent, why: &str) -> String {
        format!("{}: couldn't play “{}” ({why}), so the built-in sound is used", event_name(e), self.prefs.sounds.choice(e).name)
    }

    pub(super) fn alerts_msg(&mut self, m: Msg) -> Task<Message> {
        match m {
            Msg::Played(e, Ok(Some(why))) => {
                if self.alerts.told.insert(e) {
                    self.alerts.sound_error = Some(self.broken_sound(e, &why));
                }
            }
            // Without a sound device there's nothing to hear; the ▶ button in Preferences says so.
            Msg::Played(..) => {}
            Msg::Hourly => self.check_due(jiff::ZonedDateTime::now().datetime()),
            // Windows has Kanban's notifications turned off, say. The test button in Preferences tells why.
            Msg::Shown { failed, then } => {
                if failed.iter().any(|tag| tag.starts_with("due-")) {
                    for key in std::mem::take(&mut self.alerts.due_sent) {
                        self.alerts.announced.remove(&key);
                    }
                    self.save_announced();
                }
                return self.play_cue(then);
            }
            Msg::Focus(on) => {
                self.alerts.focused = on;
                // Someone may have worked on the project meanwhile.
                if on {
                    return self.read_branches();
                }
            }
            Msg::Clicked(target) => {
                let there = self.open_target(target);
                return Task::batch([there, self.show()]);
            }
        }
        Task::none()
    }

    /// Goes to what a notification was about, unless something is being edited.
    fn open_target(&mut self, t: Target) -> Task<Message> {
        if !matches!(self.modal, Modal::None) || self.editing != Editing::None || self.docs.rename.is_some() || self.docs.naming.is_some() || !self.drag.is_idle() || !self.leave_doc() {
            return Task::none();
        }
        let there = self.show_board(&t.board);
        if self.current.as_ref() == Some(&t.board) {
            self.tab = BoardTab::Board;
            if let Some(card) = t.card {
                self.open_card(card);
            }
        }
        there
    }

    /// Shows this board, also when it's in the other profile.
    pub fn show_board(&mut self, id: &str) -> Task<Message> {
        let mut there = Task::none();
        if !self.boards.iter().any(|b| b.0 == id) && self.other_store().is_some_and(|s| s.load_board(id).is_ok()) {
            there = self.show_profile(!self.in_cloud());
        }
        if self.current.as_deref() != Some(id) {
            self.select_board(id.into());
        }
        there
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::{add_card, board, test_app};
    use crate::app::watch::DiskEvent;
    use crate::app::{BoardTab, Editing, Modal};
    use jiff::civil::date;
    use kanban_core::ops::{CardPatch, ColumnPatch};
    use kanban_core::presets::Preset;
    use kanban_core::store::Store;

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

    #[test]
    fn failed_moves_are_silent() {
        let (_d, mut app) = test_app();
        let to_column = board(&app).columns[1].id.clone();
        app.run_op(Op::MoveCard { card_id: "nope".into(), to_column: to_column.clone(), to_index: 0 });
        assert!(app.alerts.cues.is_empty());
        let card_id = add_card(&mut app, 0, "a");
        app.run_op(Op::MoveCard { card_id, to_column, to_index: 0 }).unwrap();
        assert_eq!(app.alerts.cues, [SoundEvent::Moved]);
        // Nothing is left over for the next message.
        let _ = app.update(Message::Frame);
        assert!(app.alerts.cues.is_empty());
    }

    #[test]
    fn broken_sound_is_reported_once() {
        let (_d, mut app) = test_app();
        let toasts = app.toasts.items.len();
        let broken = || Message::Alerts(Msg::Played(SoundEvent::Claude, Ok(Some("gone".into()))));
        let _ = app.update(broken());
        assert!(app.alerts.sound_error.take().unwrap().contains("gone"));
        let _ = app.update(broken());
        let _ = app.update(Message::Alerts(Msg::Played(SoundEvent::Moved, Err("no device".into()))));
        assert_eq!(app.alerts.sound_error, None);
        assert_eq!(app.toasts.items.len(), toasts);
    }

    fn claude(app: &App) -> Store {
        Store::open(app.store.data_dir().to_path_buf(), Author::Claude).unwrap()
    }
    fn claude_adds(app: &App, board: &str, titles: &[&str]) {
        let store = claude(app);
        let column_id = store.load_board(board).unwrap().board.columns[1].id.clone();
        for t in titles {
            let card = kanban_core::model::Card::new(t, jiff::Timestamp::now());
            store.execute(board, Op::AddCard { column_id: column_id.clone(), index: 0, card }).unwrap();
        }
    }
    fn set_due(app: &mut App, card: &str, due: Option<Date>) {
        let patch = CardPatch { due: Some(due), ..Default::default() };
        app.run_op(Op::UpdateCard { card_id: card.into(), patch }).unwrap();
    }
    fn notes(app: &mut App) -> Vec<Note> {
        std::mem::take(&mut app.alerts.notes)
    }
    fn secs(t: Instant, s: u64) -> Instant {
        t + Duration::from_secs(s)
    }

    #[test]
    fn due_stages() {
        let today = date(2026, 12, 12);
        assert_eq!(stage(date(2026, 12, 11), today), Some(Stage::Overdue));
        assert_eq!(stage(today, today), Some(Stage::Today));
        assert_eq!(stage(date(2026, 12, 13), today), Some(Stage::Tomorrow));
        assert_eq!(stage(date(2026, 12, 14), today), None);
    }

    #[test]
    fn due_cards_are_announced_once() {
        let (d, mut app) = test_app();
        let (a, b) = (add_card(&mut app, 0, "Pay rent"), add_card(&mut app, 0, "Fix login"));
        set_due(&mut app, &a, Some(date(2026, 12, 1)));
        set_due(&mut app, &b, Some(date(2026, 12, 13)));
        let noon = |day| date(2026, 12, day).at(12, 0, 0, 0);
        app.check_due(noon(12));
        let n = notes(&mut app);
        assert_eq!(n.len(), 1);
        assert_eq!(n[0].title, "2 cards need attention");
        assert_eq!(n[0].body, "Pay rent — overdue\nFix login — due tomorrow");
        app.check_due(noon(12));
        assert_eq!(notes(&mut app), []);
        let (mut again, _) = App::open(d.path().into(), d.path().into());
        again.check_due(noon(12));
        assert_eq!(notes(&mut again), []);
        app.check_due(noon(13));
        assert_eq!(notes(&mut app)[0].title, "“Fix login” is due today");
        set_due(&mut app, &a, Some(date(2026, 12, 2)));
        app.check_due(noon(13));
        assert_eq!(notes(&mut app)[0].title, "“Pay rent” is overdue");
    }

    #[test]
    fn one_due_card_opens_that_card() {
        let (_d, mut app) = test_app();
        let card = add_card(&mut app, 0, "Fix login");
        set_due(&mut app, &card, Some(date(2026, 12, 13)));
        app.check_due(date(2026, 12, 12).at(12, 0, 0, 0));
        let n = notes(&mut app).remove(0);
        assert_eq!((n.title.as_str(), n.body.as_str()), ("“Fix login” is due tomorrow", "My board"));
        assert_eq!(n.target, Some(Target { board: app.current.clone().unwrap(), card: Some(card) }));
    }

    #[test]
    fn long_title_still_says_its_overdue() {
        let (_d, mut app) = test_app();
        let card = add_card(&mut app, 0, &"é".repeat(300));
        set_due(&mut app, &card, Some(date(2026, 12, 1)));
        app.check_due(date(2026, 12, 12).at(12, 0, 0, 0));
        let title = notes(&mut app).remove(0).title;
        assert!(title.ends_with("…” is overdue") && title.chars().count() < 80, "{title}");
    }

    #[test]
    fn later_due_note_leaves_the_earlier_one() {
        let (_d, mut app) = test_app();
        let (a, b) = (add_card(&mut app, 0, "a"), add_card(&mut app, 0, "b"));
        set_due(&mut app, &a, Some(date(2026, 12, 11)));
        app.check_due(date(2026, 12, 12).at(9, 0, 0, 0));
        set_due(&mut app, &b, Some(date(2026, 12, 11)));
        app.check_due(date(2026, 12, 12).at(10, 0, 0, 0));
        let n = notes(&mut app);
        assert!(n.len() == 2 && n[0].tag != n[1].tag, "{n:?}");
    }

    #[test]
    fn many_due_cards_are_cut_off() {
        let (_d, mut app) = test_app();
        for i in 0..5 {
            let c = add_card(&mut app, 0, &format!("c{i}"));
            set_due(&mut app, &c, Some(date(2026, 12, 12)));
        }
        app.check_due(date(2026, 12, 12).at(12, 0, 0, 0));
        let n = notes(&mut app).remove(0);
        assert_eq!(n.title, "5 cards need attention");
        assert!(n.body.ends_with("\nand 2 more") && n.body.lines().count() == 4, "{}", n.body);
    }

    #[test]
    fn done_and_archived_cards_are_not_due() {
        let (_d, mut app) = test_app();
        let noon = date(2026, 12, 12).at(12, 0, 0, 0);
        let last = board(&app).columns.len() - 1;
        let (done, gone) = (add_card(&mut app, last, "done"), add_card(&mut app, 0, "gone"));
        for c in [&done, &gone] {
            set_due(&mut app, c, Some(date(2026, 12, 1)));
        }
        app.run_op(Op::ArchiveCard { card_id: gone }).unwrap();
        app.check_due(noon);
        assert_eq!(notes(&mut app), []);
        // With a single column, nothing says "done". The board doesn't have to be open either.
        let first = app.current.clone().unwrap();
        for c in board(&app).columns[..last].iter().map(|c| c.id.clone()).collect::<Vec<_>>() {
            app.run_op(Op::RemoveColumn { column_id: c }).unwrap();
        }
        let other = app.store.create_board("Other", Preset::Software).unwrap();
        app.refresh_boards();
        app.select_board(other);
        app.check_due(noon);
        assert_eq!(notes(&mut app)[0].target, Some(Target { board: first, card: Some(done) }));
    }

    #[test]
    fn unreadable_board_keeps_what_was_announced() {
        let (_d, mut app) = test_app();
        let noon = date(2026, 12, 12).at(12, 0, 0, 0);
        let card = add_card(&mut app, 0, "a");
        set_due(&mut app, &card, Some(date(2026, 12, 1)));
        app.check_due(noon);
        assert_eq!(notes(&mut app).len(), 1);
        let dir = app.store.board_dir(app.current.as_ref().unwrap());
        let (file, good) = (dir.join("board.json"), std::fs::read(dir.join("board.json")).unwrap());
        let _ = std::fs::remove_file(dir.join("board.json.bak"));
        std::fs::write(&file, "damaged").unwrap();
        app.check_due(noon);
        assert!(app.store.load_board(app.current.as_ref().unwrap()).is_err());
        std::fs::write(&file, good).unwrap();
        app.check_due(noon);
        assert_eq!(notes(&mut app), []);
    }

    #[test]
    fn due_waits_for_quiet_hours() {
        let (_d, mut app) = test_app();
        let card = add_card(&mut app, 0, "a");
        set_due(&mut app, &card, Some(date(2026, 12, 12)));
        app.prefs.notify.quiet = true;
        app.check_due(date(2026, 12, 12).at(23, 0, 0, 0));
        app.prefs.notify.due = false;
        app.check_due(date(2026, 12, 13).at(8, 0, 0, 0));
        assert_eq!(notes(&mut app), []);
        app.prefs.notify.due = true;
        app.check_due(date(2026, 12, 13).at(8, 0, 0, 0));
        assert_eq!(notes(&mut app)[0].title, "“a” is overdue");
    }

    #[test]
    fn claude_changes_come_in_bursts() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let _ = app.handle(Message::Alerts(Msg::Focus(false)));
        let now = Instant::now();
        claude_adds(&app, &id, &["a", "b", "c"]);
        app.claude_changed(&id, now);
        let n = notes(&mut app);
        assert_eq!(n.len(), 1);
        assert!(n[0].title.starts_with("AI: ") && n[0].title.contains('c'), "{}", n[0].title);
        assert!(n[0].body.contains("My board") && n[0].body.contains("and 2 more"), "{}", n[0].body);
        assert!(!n[0].quietly);
        assert_eq!(std::mem::take(&mut app.alerts.cues), [SoundEvent::Claude]);
        claude_adds(&app, &id, &["d"]);
        app.claude_changed(&id, secs(now, 10));
        let n = notes(&mut app);
        assert!(n[0].quietly && n[0].body.contains("and 3 more"), "{}", n[0].body);
        assert!(app.alerts.cues.is_empty());
        claude_adds(&app, &id, &["e"]);
        app.claude_changed(&id, secs(now, 40));
        assert!(!notes(&mut app)[0].quietly);
        assert_eq!(app.alerts.cues, [SoundEvent::Claude]);
        app.claude_changed(&id, secs(now, 90));
        assert_eq!(notes(&mut app), [], "nothing new");
    }

    #[test]
    fn claude_on_another_board_is_announced() {
        let (d, app) = test_app();
        let other = app.store.create_board("Other", Preset::Software).unwrap();
        claude_adds(&app, &other, &["old"]);
        let (mut app, _) = App::open(d.path().into(), d.path().into());
        app.alerts.focused = false;
        let _ = app.handle(Message::Disk(vec![DiskEvent::Board(other.clone())]));
        assert_eq!(notes(&mut app), [], "from before the app opened");
        claude_adds(&app, &other, &["new"]);
        let _ = app.handle(Message::Disk(vec![DiskEvent::Board(other.clone())]));
        assert_eq!(notes(&mut app)[0].target, Some(Target { board: other.clone(), card: None }));
        // When Windows loses track of what changed, every board is looked at.
        claude_adds(&app, &other, &["newer"]);
        let _ = app.handle(Message::Disk(vec![DiskEvent::All]));
        assert_eq!(notes(&mut app).len(), 1);
    }

    #[test]
    fn another_data_folder_keeps_what_was_announced() {
        let (_d, mut app) = test_app();
        let other = tempfile::tempdir().unwrap();
        let now = jiff::ZonedDateTime::now().datetime();
        let card = add_card(&mut app, 0, "a");
        set_due(&mut app, &card, Some(date(2026, 12, 1)));
        app.check_due(now);
        assert_eq!(notes(&mut app).len(), 1);
        app.switch_data_folder(Some(other.path().into())).unwrap();
        app.switch_data_folder(None).unwrap();
        assert_eq!(notes(&mut app), []);
    }

    #[test]
    fn due_cards_that_couldnt_be_shown_are_tried_again() {
        let (d, mut app) = test_app();
        let noon = date(2026, 12, 12).at(12, 0, 0, 0);
        let card = add_card(&mut app, 0, "a");
        set_due(&mut app, &card, Some(date(2026, 12, 1)));
        app.check_due(noon);
        let tag = notes(&mut app).remove(0).tag;
        // Another note failing says nothing about this one.
        let _ = app.update(Message::Alerts(Msg::Shown { failed: vec!["claude-x".into()], then: None }));
        app.check_due(noon);
        assert_eq!(notes(&mut app), []);
        let _ = app.update(Message::Alerts(Msg::Shown { failed: vec![tag], then: None }));
        app.check_due(noon);
        let tag = notes(&mut app).remove(0).tag;
        // Also after a restart.
        let _ = app.update(Message::Alerts(Msg::Shown { failed: vec![tag], then: None }));
        let (mut again, _) = App::open(d.path().into(), d.path().into());
        again.check_due(noon);
        assert_eq!(notes(&mut again).len(), 1);
    }

    #[test]
    fn unreadable_log_repeats_nothing() {
        let (_d, mut app) = test_app();
        app.alerts.focused = false;
        let id = app.current.clone().unwrap();
        claude_adds(&app, &id, &["a"]);
        app.claude_changed(&id, Instant::now());
        assert_eq!(notes(&mut app).len(), 1);
        let log = app.store.activity_path(&id);
        let away = log.with_extension("away");
        std::fs::rename(&log, &away).unwrap();
        app.claude_changed(&id, Instant::now());
        std::fs::create_dir(&log).unwrap(); // a folder can't be read as a file
        app.claude_changed(&id, Instant::now());
        std::fs::remove_dir(&log).unwrap();
        std::fs::rename(&away, &log).unwrap();
        app.claude_changed(&id, Instant::now());
        assert_eq!(notes(&mut app), []);
    }

    #[test]
    fn log_unreadable_at_startup_repeats_nothing() {
        let (d, app) = test_app();
        let id = app.current.clone().unwrap();
        claude_adds(&app, &id, &["old"]);
        let log = app.store.activity_path(&id);
        let away = log.with_extension("away");
        std::fs::rename(&log, &away).unwrap();
        let (mut app, _) = App::open(d.path().into(), d.path().into());
        app.alerts.focused = false;
        std::fs::rename(&away, &log).unwrap();
        app.claude_changed(&id, Instant::now());
        assert_eq!(notes(&mut app), []);
    }

    #[test]
    fn new_board_by_claude_is_named() {
        let (_d, mut app) = test_app();
        app.alerts.focused = false;
        let new = claude(&app).create_board("Trip", Preset::Software).unwrap();
        claude_adds(&app, &new, &["a"]);
        // Its change can arrive before the board list is read again.
        app.claude_changed(&new, Instant::now());
        assert_eq!(notes(&mut app)[0].body, "Trip");
    }

    #[test]
    fn focused_window_gets_no_claude_or_wip_notes() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let column_id = board(&app).columns[1].id.clone();
        app.run_op(Op::UpdateColumn { column_id, patch: ColumnPatch { wip_limit: Some(Some(1)), ..Default::default() } }).unwrap();
        claude_adds(&app, &id, &["a", "b"]);
        let _ = app.handle(Message::Disk(vec![DiskEvent::Board(id)]));
        assert_eq!(notes(&mut app), []);
        assert_eq!(app.alerts.cues, [SoundEvent::Claude]);
    }

    #[test]
    fn wip_note_when_a_column_overfills() {
        let (_d, mut app) = test_app();
        let id = app.current.clone().unwrap();
        let col = board(&app).columns[1].clone();
        app.run_op(Op::UpdateColumn { column_id: col.id, patch: ColumnPatch { wip_limit: Some(Some(1)), ..Default::default() } }).unwrap();
        app.alerts.focused = false;
        claude_adds(&app, &id, &["a", "b"]);
        let _ = app.handle(Message::Disk(vec![DiskEvent::Board(id.clone())]));
        let n = notes(&mut app).into_iter().find(|n| n.tag.starts_with("wip")).unwrap();
        assert_eq!(n.title, format!("“{}” is over its WIP limit (2 / 1)", col.name));
        assert_eq!(n.target, Some(Target { board: id.clone(), card: None }));
        app.prefs.notify.wip = false;
        app.prefs.notify.claude = false;
        app.run_op(Op::RemoveCard { card_id: board(&app).columns[1].cards[0].id.clone() }).unwrap();
        claude_adds(&app, &id, &["c"]);
        let _ = app.handle(Message::Disk(vec![DiskEvent::Board(id)]));
        assert_eq!(notes(&mut app), []);
    }

    #[test]
    fn notes_are_not_kept_for_later() {
        let (_d, mut app) = test_app();
        app.alerts.focused = false;
        let id = app.current.clone().unwrap();
        claude_adds(&app, &id, &["a"]);
        app.prefs.notify.quiet = true;
        (app.prefs.notify.quiet_from, app.prefs.notify.quiet_to) = (jiff::civil::Time::MIN, jiff::civil::Time::MAX);
        let _ = app.update(Message::Disk(vec![DiskEvent::Board(id)]));
        assert_eq!(notes(&mut app), []);
    }

    #[test]
    fn click_never_drops_typing() {
        let (_d, mut app) = test_app();
        let first = app.current.clone().unwrap();
        let card = add_card(&mut app, 0, "a");
        let other = app.store.create_board("Other", Preset::Software).unwrap();
        app.refresh_boards();
        app.select_board(other.clone());
        let click = |app: &mut App, card: &str| {
            let target = Target { board: first.clone(), card: Some(card.into()) };
            let _ = app.update(Message::Alerts(Msg::Clicked(target)));
        };
        // A card being edited, or a title being typed on the board, stays as it is.
        let mine = add_card(&mut app, 0, "mine");
        app.open_card(mine);
        click(&mut app, &card);
        assert!(matches!(&app.modal, Modal::CardEditor(_)) && app.current.as_ref() == Some(&other));
        app.modal = Modal::None;
        let _ = app.update(Message::StartEdit(Editing::BoardName { board_id: other.clone(), value: "half typ".into() }));
        assert!(app.editing != Editing::None);
        click(&mut app, &card);
        assert!(app.editing != Editing::None && app.current.as_ref() == Some(&other));
        app.editing = Editing::None;
        app.docs.rename = Some(("Page".into(), "half typ".into()));
        click(&mut app, &card);
        assert!(app.docs.rename.is_some() && app.current.as_ref() == Some(&other));
        app.docs.rename = None;
        click(&mut app, &card);
        assert!(matches!(&app.modal, Modal::CardEditor(s) if s.card.id == card));
        assert_eq!(app.current.as_ref(), Some(&first));
        app.modal = Modal::None;
        app.tab = BoardTab::Docs;
        click(&mut app, "gone");
        assert!(matches!(app.modal, Modal::None) && app.tab == BoardTab::Board);
    }
}
