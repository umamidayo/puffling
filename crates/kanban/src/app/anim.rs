//! Animation bookkeeping for drag-and-drop: the opening/closing gap and the drop settle.
use super::drag::Target;
use iced::{Animation, Color, Vector};
use iced::animation::Easing;
use std::time::{Duration, Instant};

const SLOT: Duration = Duration::from_millis(190);
/// What is let go drops into its place, ms.
pub const FALL: u64 = 150;
const SETTLE: Duration = Duration::from_millis(FALL);
/// Its neighbours give way a little as it lands.
const NUDGE: Duration = Duration::from_millis(160);
/// A column a card came to lights up.
const GLOW: Duration = Duration::from_millis(600);
/// Claude's changes: the card fades out, in at its new place, and loses its violet wash.
pub const FADE_OUT: Duration = Duration::from_millis(140);
const FADE_IN: Duration = Duration::from_millis(180);
const WASH: Duration = Duration::from_millis(2600);
/// A card just added pops.
const POP: Duration = Duration::from_millis(190);
/// Opening another board: the light in the list glides to it, and the board slides in.
const HOP: Duration = Duration::from_millis(200);
const SLIDE: Duration = Duration::from_millis(170);

thread_local! {
    static ON: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Preferences → Animations, for the controls that move on their own (they are only ever used on the UI thread).
pub fn set_on(on: bool) {
    ON.with(|o| o.set(on));
}

pub fn on() -> bool {
    ON.with(|o| o.get())
}

/// A movement between two states that lasts `ms`, or none at all with animations off.
pub fn motion(at: bool, ms: u64) -> Animation<bool> {
    Animation::new(at).easing(Easing::EaseOut).duration(Duration::from_millis(if on() { ms } else { 0 }))
}

/// From 0 to 1 with a slight overshoot, for things that pop. `t` is 0 to 1.
pub fn pop(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + 2.7 * t * t * t + 1.7 * t * t
}

/// A number on its way to another, slowing down as it arrives.
#[derive(Debug, Clone, Copy, Default)]
pub struct Glide {
    from: f32,
    to: f32,
    start: Option<Instant>,
    ms: u64,
}

impl Glide {
    pub fn target(&self) -> f32 {
        self.to
    }

    pub fn at(&self, now: Instant) -> f32 {
        self.from + (self.to - self.from) * self.start.map_or(1.0, |s| out(now, s, Duration::from_millis(self.ms)))
    }

    /// Sets off to `to` from where it is now; with 0 ms it is there at once.
    pub fn go(&mut self, to: f32, ms: u64, now: Instant) {
        if to == self.to && ms > 0 {
            return;
        }
        self.from = self.at(now);
        (self.to, self.ms) = (to, ms);
        self.start = (ms > 0 && on()).then_some(now);
    }

    /// Changes where it is going without starting again.
    pub fn steer(&mut self, to: f32) {
        self.to = to;
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.start.is_some_and(|s| now.saturating_duration_since(s).as_millis() < u128::from(self.ms))
    }
}

/// How far something that began at `start` has come, 0 to 1, slowing down.
pub fn out(now: Instant, start: Instant, lasts: Duration) -> f32 {
    let t = (now.saturating_duration_since(start).as_secs_f32() / lasts.as_secs_f32().max(0.001)).min(1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Something was just let go, held `grab` from its top left corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fall {
    pub at: Instant,
    pub grab: Vector,
}

/// A card came to another column, of this `color`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub at: Instant,
    pub color: Color,
    /// It is the board's last one.
    pub last: bool,
}

/// Why a card looks different for a moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Moment {
    /// The user just added it.
    Added,
    /// Claude is taking it away from here.
    Leaving,
    /// Claude changed it, and (`moved`) put it here.
    Claude { moved: bool },
}

/// How a card looks in its moment, each 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Seen {
    pub hidden: f32,
    pub wash: f32,
    /// Still missing from its full size, below 0 while overshooting.
    pub small: f32,
}

#[derive(Debug)]
pub struct Anims {
    slot: Option<(Target, Animation<bool>)>,
    closing: Option<(Target, Animation<bool>)>,
    settle: Option<(String, Animation<bool>)>,
    moments: Vec<(String, Moment, Instant)>,
    fall: Option<(String, Fall)>,
    /// What lies before and after the thing that was dropped, and when it lands.
    nudged: Option<([Option<String>; 2], Instant)>,
    /// Cards that just changed column.
    landings: Vec<(String, Landing)>,
    /// Columns they came to, lit from then on.
    glows: Vec<(String, Instant)>,
    /// Another page slides in from the right (1) or the left (-1).
    turn: Option<(f32, Instant)>,
    /// The distance in the list between the board that was open and the one that is now.
    hop: Option<(f32, Instant)>,
    /// Off: everything jumps to its end state (Preferences, stage 5).
    pub enabled: bool,
}

impl Moment {
    fn lasts(self) -> Duration {
        match self {
            Moment::Added => POP,
            // Stays hidden until the board is read again.
            Moment::Leaving => FADE_OUT * 4,
            Moment::Claude { .. } => WASH,
        }
    }
}

impl Default for Anims {
    fn default() -> Self {
        Anims { slot: None, closing: None, settle: None, moments: Vec::new(), fall: None, nudged: None, landings: Vec::new(), glows: Vec::new(), turn: None, hop: None, enabled: true }
    }
}

impl Anims {
    pub fn with_enabled(enabled: bool) -> Anims {
        Anims { enabled, ..Anims::default() }
    }

    fn anim(&self, d: Duration) -> Animation<bool> {
        Animation::new(false).easing(Easing::EaseOut).duration(if self.enabled { d } else { Duration::ZERO })
    }

    /// Open a gap at `t` and close the previous one.
    pub fn set_target(&mut self, t: Option<Target>, now: Instant) {
        if self.slot.as_ref().map(|s| &s.0) == t.as_ref() {
            return;
        }
        if let Some((old, mut a)) = self.slot.take() {
            a.go_mut(false, now);
            self.closing = Some((old, a));
        }
        if let Some(t) = t {
            let a = match self.closing.take() {
                Some((c, mut a)) if c == t => {
                    a.go_mut(true, now);
                    a
                }
                other => {
                    self.closing = other;
                    self.anim(SLOT).easing(Easing::Custom(pop)).go(true, now)
                }
            };
            self.slot = Some((t, a));
        }
    }

    /// Current size of the gap at `t`, from 0 to `full`.
    pub fn slot_size(&self, t: &Target, full: f32, now: Instant) -> f32 {
        [&self.slot, &self.closing]
            .into_iter()
            .flatten()
            .find(|(s, _)| s == t)
            .map_or(0.0, |(_, a)| a.interpolate(0.0, full, now).max(0.0))
    }

    /// Drop everything at once (a drop or cancel).
    pub fn clear(&mut self) {
        self.slot = None;
        self.closing = None;
    }

    /// `id` was let go and drops into its place.
    pub fn start_fall(&mut self, id: String, grab: Vector, now: Instant) {
        self.settle = Some((id.clone(), self.anim(SETTLE).go(true, now)));
        self.fall = self.enabled.then_some((id, Fall { at: now, grab }));
    }

    /// For a short while only, or something shown again later would fall once more.
    pub fn fall(&self, id: &str, now: Instant) -> Option<Fall> {
        self.fall.as_ref().filter(|(f, at)| f == id && now.saturating_duration_since(at.at) < GLOW).map(|f| f.1)
    }

    /// What lies beside the thing that is falling.
    pub fn nudge(&mut self, beside: [Option<String>; 2], now: Instant) {
        self.nudged = self.enabled.then_some((beside, now + Duration::from_millis(FALL * 2 / 3)));
    }

    /// How far `id` gives way: below 0 towards the start.
    pub fn nudged(&self, id: &str, now: Instant) -> f32 {
        let Some(([before, after], at)) = &self.nudged else { return 0.0 };
        let t = (now.saturating_duration_since(*at).as_secs_f32() / NUDGE.as_secs_f32()).min(1.0);
        let by = 3.0 * (t * std::f32::consts::PI).sin();
        match id {
            _ if before.as_deref() == Some(id) => -by,
            _ if after.as_deref() == Some(id) => by,
            _ => 0.0,
        }
    }

    /// A card came to another column. When it was dropped there, that shows once it has fallen.
    pub fn land(&mut self, card: String, column: String, color: Color, last: bool, now: Instant) {
        self.landings.retain(|(_, l)| now.saturating_duration_since(l.at) < GLOW);
        self.glows.retain(|(c, at)| *c != column && now.saturating_duration_since(*at) < GLOW);
        if self.enabled {
            let lit = if self.fall(&card, now).is_some_and(|f| f.at == now) { now + Duration::from_millis(FALL) } else { now };
            self.landings.push((card, Landing { at: now, color, last }));
            self.glows.push((column, lit));
        }
    }

    pub fn landing(&self, card: &str, now: Instant) -> Option<Landing> {
        self.landings.iter().find(|(c, l)| c == card && now.saturating_duration_since(l.at) < GLOW).map(|l| l.1)
    }

    /// How much of the light of a landing is on `column`, 0 to 1.
    pub fn glow(&self, column: &str, now: Instant) -> f32 {
        self.glows.iter().find(|(c, at)| c == column && *at <= now).map_or(0.0, |(_, at)| 1.0 - (now.saturating_duration_since(*at).as_secs_f32() / GLOW.as_secs_f32()).min(1.0))
    }

    /// The page to the right (1) or left (-1) was opened.
    pub fn start_turn(&mut self, way: f32, now: Instant) {
        self.turn = self.enabled.then_some((way, now));
    }

    /// How much of the page's way in is left, 1 (or -1) to 0.
    pub fn turn(&self, now: Instant) -> f32 {
        self.turn.map_or(0.0, |(way, at)| way * (1.0 - out(now, at, SLIDE)))
    }

    /// How "lifted" a just-dropped card still looks: 1.0 at the drop, 0.0 at rest.
    pub fn settle(&self, card_id: &str, now: Instant) -> f32 {
        match &self.settle {
            Some((id, a)) if id == card_id => a.interpolate(1.0, 0.0, now),
            _ => 0.0,
        }
    }

    pub fn moment(&mut self, card_id: String, m: Moment, now: Instant) {
        self.moments.retain(|(id, m, at)| *id != card_id && now.saturating_duration_since(*at) < m.lasts());
        // Animations off: the message and the "Claude" tag still say what happened.
        if self.enabled {
            self.moments.push((card_id, m, now));
        }
    }

    pub fn seen(&self, card_id: &str, now: Instant) -> Seen {
        let Some((_, m, at)) = self.moments.iter().find(|(id, ..)| id == card_id) else { return Seen::default() };
        let since = now.saturating_duration_since(*at);
        if since >= m.lasts() {
            return Seen::default();
        }
        let t = |d: Duration| (since.as_secs_f32() / d.as_secs_f32()).min(1.0);
        match m {
            Moment::Added => Seen { small: 1.0 - pop(t(POP)), ..Seen::default() },
            Moment::Leaving => Seen { hidden: t(FADE_OUT), ..Seen::default() },
            Moment::Claude { moved } => Seen { hidden: if *moved { 1.0 - t(FADE_IN) } else { 0.0 }, wash: (1.0 - t(WASH)).powi(2), small: 0.0 },
        }
    }

    /// Another board was opened, whose row is `down` pixels below (or, negative, above) the last one's.
    pub fn start_hop(&mut self, down: f32, now: Instant) {
        self.hop = self.enabled.then_some((down, now));
    }

    /// How far the list's light still is from the open board's row, and how much of the board's way in is
    /// left (1 to 0, negative when it comes from above).
    pub fn hop(&self, now: Instant) -> (f32, f32) {
        self.hop.map_or((0.0, 0.0), |(down, at)| (-down * (1.0 - out(now, at, HOP)), down.signum() * (1.0 - out(now, at, SLIDE))))
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.hop.is_some_and(|h| now.saturating_duration_since(h.1) < HOP)
            || self.turn.is_some_and(|h| now.saturating_duration_since(h.1) < SLIDE)
            || self.nudged.as_ref().is_some_and(|n| now < n.1 + NUDGE)
            || self.glows.iter().any(|g| now < g.1 + GLOW)
            || self.slot.as_ref().is_some_and(|s| s.1.is_animating(now))
            || self.closing.as_ref().is_some_and(|s| s.1.is_animating(now))
            || self.settle.as_ref().is_some_and(|s| s.1.is_animating(now))
            || self.moments.iter().any(|(_, m, at)| now.saturating_duration_since(*at) < m.lasts())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn slot_opens_then_settles() {
        let t0 = Instant::now();
        let mut a = Anims::default();
        let t = Target::CardSlot { col: 0, idx: 1, lane: None };
        a.set_target(Some(t.clone()), t0);
        assert!(a.is_animating(t0 + MS(50)));
        assert_eq!(a.slot_size(&t, 60.0, t0), 0.0);
        assert_eq!(a.slot_size(&t, 60.0, t0 + MS(400)), 60.0);
        assert!(!a.is_animating(t0 + MS(400)));
    }

    #[test]
    fn retarget_closes_old_slot() {
        let t0 = Instant::now();
        let mut a = Anims::default();
        let (x, y) = (Target::CardSlot { col: 0, idx: 1, lane: None }, Target::CardSlot { col: 1, idx: 0, lane: None });
        a.set_target(Some(x.clone()), t0);
        a.set_target(Some(y.clone()), t0 + MS(200));
        let mid = a.slot_size(&x, 60.0, t0 + MS(260));
        assert!(mid > 0.0 && mid < 60.0, "{mid}");
        assert_eq!(a.slot_size(&x, 60.0, t0 + MS(600)), 0.0);
        assert_eq!(a.slot_size(&y, 60.0, t0 + MS(600)), 60.0);
    }

    #[test]
    fn same_target_is_not_restarted() {
        let t0 = Instant::now();
        let mut a = Anims::default();
        let t = Target::ColumnSlot(1);
        a.set_target(Some(t.clone()), t0);
        a.set_target(Some(t.clone()), t0 + MS(300));
        assert_eq!(a.slot_size(&t, 10.0, t0 + MS(300)), 10.0);
    }

    #[test]
    fn settle_goes_to_rest() {
        let t0 = Instant::now();
        let mut a = Anims::default();
        a.start_fall("c".into(), Vector::ZERO, t0);
        assert!((a.settle("c", t0) - 1.0).abs() < 1e-6);
        assert_eq!(a.settle("c", t0 + MS(300)), 0.0);
        assert_eq!(a.settle("other", t0), 0.0);
    }

    #[test]
    fn disabled_jumps() {
        let t0 = Instant::now();
        let mut a = Anims { enabled: false, ..Anims::default() };
        let t = Target::BoardSlot(0);
        a.set_target(Some(t.clone()), t0);
        assert_eq!(a.slot_size(&t, 30.0, t0), 30.0);
        assert!(!a.is_animating(t0));
    }

    #[test]
    fn a_card_claude_moved_fades_in_and_its_wash_clears() {
        let t0 = Instant::now();
        let mut a = Anims::default();
        a.moment("c".into(), Moment::Leaving, t0);
        assert_eq!(a.seen("c", t0 + MS(150)).hidden, 1.0, "gone from its old place");
        a.moment("c".into(), Moment::Claude { moved: true }, t0);
        assert_eq!(a.seen("c", t0).hidden, 1.0);
        let shown = a.seen("c", t0 + MS(200));
        assert!(shown.hidden == 0.0 && shown.wash > 0.5, "{shown:?}");
        assert!(a.is_animating(t0 + MS(2000)));
        assert_eq!(a.seen("c", t0 + MS(2600)), Seen::default());
        assert!(!a.is_animating(t0 + MS(2600)));
    }

    #[test]
    fn a_glide_turns_around_where_it_is() {
        let t0 = Instant::now();
        let mut g = Glide::default();
        g.go(100.0, 190, t0);
        let mid = g.at(t0 + MS(60));
        assert!(mid > 10.0 && mid < 100.0 && g.is_animating(t0 + MS(60)), "{mid}");
        g.go(0.0, 190, t0 + MS(60));
        assert!((g.at(t0 + MS(60)) - mid).abs() < 0.01);
        assert_eq!(g.at(t0 + MS(260)), 0.0);
        assert!(!g.is_animating(t0 + MS(260)));
        g.go(50.0, 0, t0);
        assert_eq!(g.at(t0), 50.0);
    }

    #[test]
    fn idle_means_no_frames() {
        assert!(!Anims::default().is_animating(Instant::now()));
    }
}
