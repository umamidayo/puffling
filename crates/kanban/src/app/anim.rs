//! Animation bookkeeping for drag-and-drop: the opening/closing gap and the drop settle.
use super::drag::Target;
use iced::Animation;
use iced::animation::Easing;
use std::time::{Duration, Instant};

const SLOT: Duration = Duration::from_millis(150);
const SETTLE: Duration = Duration::from_millis(180);
/// Claude's violet glow on a card it changed (spec §5.2).
const GLOW: Duration = Duration::from_millis(1100);
const PANEL: Duration = Duration::from_millis(180);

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

#[derive(Debug)]
pub struct Anims {
    slot: Option<(Target, Animation<bool>)>,
    closing: Option<(Target, Animation<bool>)>,
    settle: Option<(String, Animation<bool>)>,
    glows: Vec<(String, Animation<bool>)>,
    panel: Option<Animation<bool>>,
    /// Off: everything jumps to its end state (Preferences, stage 5).
    pub enabled: bool,
}

impl Default for Anims {
    fn default() -> Self {
        Anims { slot: None, closing: None, settle: None, glows: Vec::new(), panel: None, enabled: true }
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
                    self.anim(SLOT).go(true, now)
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
            .map_or(0.0, |(_, a)| a.interpolate(0.0, full, now))
    }

    /// Drop everything at once (a drop or cancel).
    pub fn clear(&mut self) {
        self.slot = None;
        self.closing = None;
    }

    pub fn start_settle(&mut self, card_id: String, now: Instant) {
        self.settle = Some((card_id, self.anim(SETTLE).go(true, now)));
    }

    /// How "lifted" a just-dropped card still looks: 1.0 at the drop, 0.0 at rest.
    pub fn settle(&self, card_id: &str, now: Instant) -> f32 {
        match &self.settle {
            Some((id, a)) if id == card_id => a.interpolate(1.0, 0.0, now),
            _ => 0.0,
        }
    }

    /// Start (or restart) a card's glow.
    pub fn glow(&mut self, card_id: String, now: Instant) {
        self.glows.retain(|(id, a)| *id != card_id && a.is_animating(now));
        // Animations off: no glow at all, the toast and the "Claude" tag still say what happened.
        if self.enabled {
            self.glows.push((card_id, self.anim(GLOW).go(true, now)));
        }
    }

    /// 1.0 when a glow starts, fading to 0.0.
    pub fn glow_amount(&self, card_id: &str, now: Instant) -> f32 {
        self.glows.iter().find(|(id, _)| id == card_id).map_or(0.0, |(_, a)| a.interpolate(1.0, 0.0, now))
    }

    /// Slide the Activity panel in or out.
    pub fn set_panel(&mut self, open: bool, now: Instant) {
        let a = match self.panel.take() {
            Some(a) => a.go(open, now),
            None => self.anim(PANEL).go(open, now),
        };
        self.panel = Some(a);
    }

    /// The panel's current width, sliding between 0 and `full`.
    pub fn panel_width(&self, full: f32, now: Instant) -> f32 {
        self.panel.as_ref().map_or(0.0, |a| a.interpolate(0.0, full, now))
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.panel.as_ref().is_some_and(|a| a.is_animating(now))
            || self.slot.as_ref().is_some_and(|s| s.1.is_animating(now))
            || self.closing.as_ref().is_some_and(|s| s.1.is_animating(now))
            || self.settle.as_ref().is_some_and(|s| s.1.is_animating(now))
            || self.glows.iter().any(|g| g.1.is_animating(now))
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
        a.start_settle("c".into(), t0);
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
    fn idle_means_no_frames() {
        assert!(!Anims::default().is_animating(Instant::now()));
    }
}
