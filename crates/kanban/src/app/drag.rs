//! Drag-and-drop as a state machine, independent of the window.
//!
//! `mouse_area::on_press` carries no position and the cursor isn't tracked while idle,
//! so the first `Move` after `Press` sets the origin and the 4 px threshold is measured from there.
use iced::Point;
use kanban_core::lanes;
use kanban_core::model::Board;
use kanban_core::ops::Op;
use kanban_core::ops::docs::moved_to;

pub const THRESHOLD: f32 = 4.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Card { id: String, from_col: usize, from_idx: usize },
    Column { id: String, from_idx: usize },
    Board { id: String, from_idx: usize },
    /// A priority, type or tag in board settings.
    Entry { id: String, from_idx: usize },
    /// A doc page; its id is its title.
    Page { id: String },
}

impl Item {
    pub fn id(&self) -> &str {
        match self {
            Item::Card { id, .. } | Item::Column { id, .. } | Item::Board { id, .. } | Item::Entry { id, .. } | Item::Page { id } => id,
        }
    }
}

/// A gap between items: slot `i` is just before item `i`; slot `len` is the end.
#[allow(clippy::enum_variant_names)]
#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    /// `lane`: index into `lanes(..)` when the board shows swimlanes.
    CardSlot { col: usize, idx: usize, lane: Option<usize> },
    ColumnSlot(usize),
    BoardSlot(usize),
    EntrySlot(usize),
    /// Into a folder of pages, or out of them all.
    Folder(Option<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Press(Item),
    Move(Point),
    /// The pointer is over card `idx` of column `col`, `y` px from its top.
    HoverCard { col: usize, idx: usize, y: f32, height: f32, lane: Option<usize> },
    /// The pointer is below the last card of column `col` (which has `len` cards).
    HoverColumnEnd { col: usize, len: usize, lane: Option<usize> },
    /// The pointer is somewhere on or below column `col`, over a card of it or not.
    HoverColumnArea { col: usize, len: usize, lane: Option<usize> },
    HoverColumn { idx: usize, x: f32, width: f32 },
    HoverBoard { idx: usize, y: f32, height: f32 },
    HoverEntry { idx: usize, y: f32, height: f32 },
    HoverFolder(Option<String>),
    /// The pointer left the list of pages.
    LeaveFolders,
    Release,
    Cancel,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum State {
    #[default]
    Idle,
    Pressed { item: Item, origin: Option<Point> },
    Dragging { item: Item, target: Option<Target> },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    None,
    Started,
    /// Released before moving 4 px.
    Click(Item),
    Drop(Item, Target),
    Cancelled,
}

#[derive(Debug, Clone, Default)]
pub struct Drag {
    pub state: State,
}

impl Drag {
    pub fn is_idle(&self) -> bool {
        self.state == State::Idle
    }

    pub fn is_dragging(&self) -> bool {
        matches!(self.state, State::Dragging { .. })
    }

    pub fn item(&self) -> Option<&Item> {
        match &self.state {
            State::Dragging { item, .. } => Some(item),
            _ => None,
        }
    }

    pub fn target(&self) -> Option<&Target> {
        match &self.state {
            State::Dragging { target, .. } => target.as_ref(),
            _ => None,
        }
    }

    pub fn handle(&mut self, ev: Event) -> Outcome {
        let state = std::mem::take(&mut self.state);
        let (next, out) = match (state, ev) {
            (_, Event::Press(item)) => (State::Pressed { item, origin: None }, Outcome::None),
            (State::Pressed { item, origin: None }, Event::Move(p)) => (State::Pressed { item, origin: Some(p) }, Outcome::None),
            (State::Pressed { item, origin: Some(o) }, Event::Move(p)) => {
                if o.distance(p) > THRESHOLD {
                    (State::Dragging { item, target: None }, Outcome::Started)
                } else {
                    (State::Pressed { item, origin: Some(o) }, Outcome::None)
                }
            }
            (State::Pressed { item, .. }, Event::Release) => (State::Idle, Outcome::Click(item)),
            (State::Dragging { item, target }, Event::Release) => match target {
                Some(t) => (State::Idle, Outcome::Drop(item, t)),
                None => (State::Idle, Outcome::Cancelled),
            },
            (State::Idle, Event::Cancel) => (State::Idle, Outcome::None),
            (_, Event::Cancel) => (State::Idle, Outcome::Cancelled),
            (State::Dragging { item: item @ Item::Page { .. }, .. }, Event::LeaveFolders) => (State::Dragging { item, target: None }, Outcome::None),
            (State::Dragging { item, target }, hover) => {
                // A slot already picked in this column stays.
                let picked = matches!((&hover, &target), (Event::HoverColumnArea { col, lane, .. }, Some(Target::CardSlot { col: c, lane: l, .. })) if c == col && (lane.is_none() || l == lane));
                let target = slot_for(&item, &hover).filter(|_| !picked).or(target);
                (State::Dragging { item, target }, Outcome::None)
            }
            (state, _) => (state, Outcome::None),
        };
        self.state = next;
        out
    }
}

/// The slot a hover event points at, if it's the right kind for the dragged item.
fn slot_for(item: &Item, ev: &Event) -> Option<Target> {
    let half = |idx: usize, pos: f32, size: f32| if pos > size / 2.0 { idx + 1 } else { idx };
    match (item, ev) {
        (Item::Card { .. }, Event::HoverCard { col, idx, y, height, lane }) => Some(Target::CardSlot { col: *col, idx: half(*idx, *y, *height), lane: *lane }),
        (Item::Card { .. }, Event::HoverColumnEnd { col, len, lane }) => Some(Target::CardSlot { col: *col, idx: *len, lane: *lane }),
        // On its own column a card stays where it was.
        (Item::Card { from_col, from_idx, .. }, Event::HoverColumnArea { col, len, lane }) => Some(Target::CardSlot { col: *col, idx: if col == from_col { *from_idx } else { *len }, lane: *lane }),
        (Item::Column { .. }, Event::HoverColumn { idx, x, width }) => Some(Target::ColumnSlot(half(*idx, *x, *width))),
        (Item::Board { .. }, Event::HoverBoard { idx, y, height }) => Some(Target::BoardSlot(half(*idx, *y, *height))),
        (Item::Entry { .. }, Event::HoverEntry { idx, y, height }) => Some(Target::EntrySlot(half(*idx, *y, *height))),
        (Item::Page { .. }, Event::HoverFolder(f)) => Some(Target::Folder(f.clone())),
        _ => None,
    }
}

/// Index to move to when an item at `from` is dropped in `slot` of the same list; `None` if it stays put.
pub fn board_drop_index(from: usize, slot: usize) -> Option<usize> {
    match slot {
        s if s == from || s == from + 1 => None,
        s if s > from => Some(s - 1),
        s => Some(s),
    }
}

/// The op for a card or column drop; `None` when nothing would change. Board drops use `board_drop_index`.
pub fn drop_op(item: &Item, target: &Target, board: &Board) -> Option<Op> {
    match (item, target) {
        (Item::Card { id, from_col, from_idx }, Target::CardSlot { col, idx, lane }) => {
            let to_column = board.columns.get(*col)?.id.clone();
            let to_index = if col == from_col { board_drop_index(*from_idx, *idx) } else { Some(*idx) };
            let mv = to_index.map(|to_index| Op::MoveCard { card_id: id.clone(), to_column, to_index });
            // Dropped into another swimlane: the card also takes that lane's value, in the same undo step.
            let field = board.layout.swimlanes.zip(*lane).and_then(|(by, li)| {
                let key = lanes::lanes(&board.settings, by).into_iter().nth(li)?.key;
                let (c, i) = board.find_card(id)?;
                let card = &board.columns[c].cards[i];
                (lanes::lane_of(card, &board.settings, by) != key.as_ref()).then(|| Op::UpdateCard { card_id: id.clone(), patch: lanes::lane_patch(card, by, key.as_deref()) })
            });
            match (mv, field) {
                (Some(m), Some(f)) => Some(Op::Batch { ops: vec![m, f] }),
                (m, f) => m.or(f),
            }
        }
        (Item::Column { id, from_idx }, Target::ColumnSlot(slot)) => {
            Some(Op::MoveColumn { column_id: id.clone(), to_index: board_drop_index(*from_idx, *slot)? })
        }
        (Item::Page { id }, Target::Folder(f)) => {
            let to = moved_to(id, f.as_deref());
            (to != *id).then(|| Op::RenameDoc { from: id.clone(), to })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kanban_core::model::{Board, Card, Layout};
    use kanban_core::presets::{Preset, default_columns};

    fn card(col: usize, idx: usize) -> Item {
        Item::Card { id: "a".into(), from_col: col, from_idx: idx }
    }

    fn dragging(item: Item) -> Drag {
        let mut d = Drag::default();
        d.handle(Event::Press(item));
        d.handle(Event::Move(Point::new(0.0, 0.0)));
        assert!(matches!(d.handle(Event::Move(Point::new(20.0, 0.0))), Outcome::Started));
        d
    }

    /// col0 = [a, b, c], col1 = [d], col2 = []
    fn test_board() -> Board {
        let mut columns = default_columns();
        let now = jiff::Timestamp::now();
        for (col, ids) in [(0, vec!["a", "b", "c"]), (1, vec!["d"])] {
            for id in ids {
                let mut c = Card::new(id, now);
                c.id = id.into();
                columns[col].cards.push(c);
            }
        }
        Board { id: "b".into(), name: "B".into(), icon: None, color: None, settings: Preset::Simple.settings(), layout: Layout::default(), looks: Default::default(), columns }
    }

    #[test]
    fn small_move_is_click() {
        let mut d = Drag::default();
        d.handle(Event::Press(card(0, 0)));
        assert!(matches!(d.handle(Event::Move(Point::new(10.0, 10.0))), Outcome::None));
        assert!(matches!(d.handle(Event::Move(Point::new(13.0, 12.0))), Outcome::None));
        assert!(matches!(d.handle(Event::Release), Outcome::Click(_)));
        assert!(d.is_idle());
    }

    #[test]
    fn passing_threshold_starts_drag() {
        let mut d = Drag::default();
        d.handle(Event::Press(card(0, 0)));
        d.handle(Event::Move(Point::new(10.0, 10.0)));
        assert!(matches!(d.handle(Event::Move(Point::new(16.0, 10.0))), Outcome::Started));
        assert!(d.is_dragging());
    }

    #[test]
    fn release_without_any_move_is_click() {
        let mut d = Drag::default();
        d.handle(Event::Press(card(0, 0)));
        assert!(matches!(d.handle(Event::Release), Outcome::Click(_)));
    }

    #[test]
    fn hover_halves_pick_slot() {
        let mut d = dragging(card(0, 0));
        d.handle(Event::HoverCard { col: 1, idx: 2, y: 10.0, height: 60.0, lane: None });
        assert_eq!(d.target(), Some(&Target::CardSlot { col: 1, idx: 2, lane: None }));
        d.handle(Event::HoverCard { col: 1, idx: 2, y: 40.0, height: 60.0, lane: None });
        assert_eq!(d.target(), Some(&Target::CardSlot { col: 1, idx: 3, lane: None }));
        d.handle(Event::HoverColumnEnd { col: 2, len: 0, lane: None });
        assert_eq!(d.target(), Some(&Target::CardSlot { col: 2, idx: 0, lane: None }));
    }

    #[test]
    fn a_column_area_only_picks_a_slot_when_none_is_picked_there() {
        let mut d = dragging(card(0, 1));
        let area = |col, len, lane| Event::HoverColumnArea { col, len, lane };
        let mut after = |ev| {
            d.handle(ev);
            let Some(Target::CardSlot { col, idx, lane }) = d.target() else { panic!() };
            (*col, *idx, *lane)
        };
        assert_eq!(after(area(0, 3, None)), (0, 1, None), "its own place");
        assert_eq!(after(area(2, 0, None)), (2, 0, None));
        assert_eq!(after(area(1, 4, None)), (1, 4, None));
        after(Event::HoverCard { col: 1, idx: 2, y: 10.0, height: 60.0, lane: Some(0) });
        assert_eq!(after(area(1, 4, Some(0))), (1, 2, Some(0)));
        assert_eq!(after(area(1, 4, None)), (1, 2, Some(0)), "the heads above the lanes");
        assert_eq!(after(area(1, 4, Some(1))), (1, 4, Some(1)), "another lane");
    }

    #[test]
    fn drop_on_own_slot_is_noop() {
        let b = test_board();
        let a = Item::Card { id: "a".into(), from_col: 0, from_idx: 0 };
        assert_eq!(drop_op(&a, &Target::CardSlot { col: 0, idx: 0, lane: None }, &b), None);
        assert_eq!(drop_op(&a, &Target::CardSlot { col: 0, idx: 1, lane: None }, &b), None);
    }

    #[test]
    fn move_down_same_column_index_is_adjusted() {
        let b = test_board();
        let a = Item::Card { id: "a".into(), from_col: 0, from_idx: 0 };
        let op = drop_op(&a, &Target::CardSlot { col: 0, idx: 3, lane: None }, &b);
        assert_eq!(op, Some(Op::MoveCard { card_id: "a".into(), to_column: b.columns[0].id.clone(), to_index: 2 }));
        let c = Item::Card { id: "c".into(), from_col: 0, from_idx: 2 };
        let op = drop_op(&c, &Target::CardSlot { col: 0, idx: 0, lane: None }, &b);
        assert_eq!(op, Some(Op::MoveCard { card_id: "c".into(), to_column: b.columns[0].id.clone(), to_index: 0 }));
    }

    #[test]
    fn move_to_other_column_keeps_index() {
        let b = test_board();
        let a = Item::Card { id: "a".into(), from_col: 0, from_idx: 0 };
        let op = drop_op(&a, &Target::CardSlot { col: 1, idx: 0, lane: None }, &b);
        assert_eq!(op, Some(Op::MoveCard { card_id: "a".into(), to_column: b.columns[1].id.clone(), to_index: 0 }));
    }

    #[test]
    fn column_drop_maps_to_move_column() {
        let b = test_board();
        let first = Item::Column { id: b.columns[0].id.clone(), from_idx: 0 };
        let op = drop_op(&first, &Target::ColumnSlot(3), &b);
        assert_eq!(op, Some(Op::MoveColumn { column_id: b.columns[0].id.clone(), to_index: 2 }));
        assert_eq!(drop_op(&first, &Target::ColumnSlot(1), &b), None);
    }

    #[test]
    fn board_drop_index_rules() {
        assert_eq!(board_drop_index(0, 0), None);
        assert_eq!(board_drop_index(0, 1), None);
        assert_eq!(board_drop_index(0, 3), Some(2));
        assert_eq!(board_drop_index(2, 0), Some(0));
    }

    #[test]
    fn esc_cancels() {
        let mut d = dragging(card(0, 0));
        assert!(matches!(d.handle(Event::Cancel), Outcome::Cancelled));
        assert!(d.is_idle());
        assert!(matches!(d.handle(Event::Release), Outcome::None));
    }

    #[test]
    fn release_without_target_cancels() {
        let mut d = dragging(card(0, 0));
        assert!(matches!(d.handle(Event::Release), Outcome::Cancelled));
    }

    #[test]
    fn wrong_kind_hover_ignored() {
        let mut d = dragging(Item::Column { id: "x".into(), from_idx: 0 });
        d.handle(Event::HoverCard { col: 1, idx: 0, y: 1.0, height: 10.0, lane: None });
        assert_eq!(d.target(), None);
        d.handle(Event::HoverColumn { idx: 2, x: 1.0, width: 10.0 });
        assert_eq!(d.target(), Some(&Target::ColumnSlot(2)));
    }

    #[test]
    fn hover_before_threshold_ignored() {
        let mut d = Drag::default();
        d.handle(Event::Press(card(0, 0)));
        d.handle(Event::HoverCard { col: 1, idx: 0, y: 1.0, height: 10.0, lane: None });
        assert_eq!(d.target(), None);
    }
}
