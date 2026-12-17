//! Turning pages with two fingers on a trackpad.
//!
//! A trackpad that reports when the fingers land and lift (macOS, Wayland)
//! moves the page with the fingers, like dragging its corner: far enough, or a
//! quick flick, turns it, and otherwise it falls back. Windows reports only
//! sideways scrolling, without saying when the fingers lift, so there one
//! swipe turns one page with the usual animation.
//!
//! Distances are logical pixels. Positive `x` moves the content to the right,
//! which in a right-to-left book lifts the left page: the next page. The
//! system's own scrolling direction setting is already applied to them.

/// How far the fingers travel before a gesture counts as sideways or not.
const DECIDE: f64 = 10.;
/// Finger travel that carries a page all the way over.
pub const FULL_TURN: f64 = 520.;
/// Letting go past this part of a turn finishes it.
const COMMIT: f64 = 0.22;
/// Letting go while moving at least this fast (pixels per ms) finishes it too.
const FLICK: f64 = 0.45;
/// macOS keeps scrolling after the fingers lift, starting straight away.
const MOMENTUM_GAP_MS: f64 = 90.;
/// One line of wheel scrolling, in pixels.
const LINE: f64 = 40.;
/// Sideways travel that turns a page when the fingers are not reported.
const STEP: f64 = 60.;
/// A pause this long means the next scrolling is a new swipe.
const STEP_PAUSE_MS: f64 = 140.;
/// Three swipes let go within this time are somebody racing through the book:
/// they come faster than pages can be seen to turn, one after the other.
const RACING_SPAN_MS: f64 = 800.;
/// Racing goes on until the fingers rest this long.
pub const RACING_REST_MS: f64 = 650.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Started,
    Moved,
    Ended,
    Cancelled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    None,
    /// Lift the page for this direction (1 next, -1 previous).
    Begin(i32),
    /// The lifted page has come this far, 0 to 1.
    Progress(f32),
    /// Let go: finish the turn, or let the page fall back.
    End(bool),
    /// Turn one page with the usual animation.
    Step(i32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Gesture {
    #[default]
    Idle,
    Deciding {
        x: f64,
        y: f64,
    },
    /// `held` is false when the page could not be lifted (another turn is
    /// still running); letting go then asks for a whole turn instead.
    Turning {
        direction: i32,
        travel: f64,
        speed: f64,
        held: bool,
    },
    /// Vertical scrolling, or scrolling left over after a swipe.
    Ignored,
}

#[derive(Default)]
pub struct Swipe {
    gesture: Gesture,
    last_ms: f64,
    lifted_ms: Option<f64>,
    /// Sideways travel of a swipe whose fingers are not reported.
    step_travel: f64,
    step_began_ms: f64,
    stepped: bool,
    /// How fast the fingers moved when the last turn was let go.
    release_speed: f64,
    /// When the last swipe that turned a page was let go, and the one before.
    turned_ms: [Option<f64>; 2],
    racing: bool,
}

impl Swipe {
    /// Scrolling by whole or part lines, which never says when it ends.
    pub fn lines(&mut self, x: f64, y: f64, now_ms: f64) -> Action {
        if now_ms - self.last_ms > STEP_PAUSE_MS {
            self.step_travel = 0.;
            self.step_began_ms = now_ms;
            self.stepped = false;
        }
        self.last_ms = now_ms;
        // Vertical scrolling, or the tail of a swipe that already turned.
        if self.stepped || x.abs() <= y.abs() {
            return Action::None;
        }
        self.step_travel += x * LINE;
        if self.step_travel.abs() < STEP {
            return Action::None;
        }
        self.stepped = true;
        self.release_speed = self.step_travel.abs() / (now_ms - self.step_began_ms).max(16.);
        self.count_turn(now_ms);
        Action::Step(if self.step_travel > 0. { 1 } else { -1 })
    }

    /// Scrolling by pixels, with the fingers' landing and lifting reported.
    pub fn pixels(&mut self, x: f64, y: f64, phase: Phase, now_ms: f64) -> Action {
        let elapsed = (now_ms - self.last_ms).max(1.);
        self.last_ms = now_ms;
        match phase {
            Phase::Started => {
                // The fingers landing carries no movement; momentum does, and
                // follows the lift at once.
                let momentum = (x != 0. || y != 0.)
                    && self
                        .lifted_ms
                        .is_some_and(|lifted| now_ms - lifted < MOMENTUM_GAP_MS);
                let interrupted = self.let_go(false);
                if momentum {
                    self.gesture = Gesture::Ignored;
                    return interrupted;
                }
                self.lifted_ms = None;
                self.gesture = Gesture::Deciding { x, y };
                interrupted
            }
            Phase::Moved => self.moved(x, y, elapsed),
            Phase::Ended => {
                // The end of momentum must not look like another lift.
                // Nor may it look like one when the fingers have just landed
                // again: the swipe they are starting would pass for momentum.
                let landed =
                    matches!(self.gesture, Gesture::Deciding { x, y } if x == 0. && y == 0.);
                if landed {
                    return Action::None;
                }
                if self.gesture != Gesture::Ignored || self.lifted_ms.is_none() {
                    self.lifted_ms = Some(now_ms);
                }
                let finish = match self.gesture {
                    Gesture::Turning {
                        direction,
                        travel,
                        speed,
                        ..
                    } => {
                        let forward = travel * f64::from(direction) / FULL_TURN;
                        let speed = if elapsed > 80. {
                            0.
                        } else {
                            speed * f64::from(direction)
                        };
                        self.release_speed = speed.max(0.);
                        speed >= FLICK || (forward >= COMMIT && speed > -FLICK)
                    }
                    _ => false,
                };
                if finish {
                    self.count_turn(now_ms);
                }
                self.let_go(finish)
            }
            Phase::Cancelled => self.let_go(false),
        }
    }

    fn moved(&mut self, x: f64, y: f64, elapsed: f64) -> Action {
        match &mut self.gesture {
            Gesture::Idle | Gesture::Ignored => Action::None,
            Gesture::Deciding { x: dx, y: dy } => {
                *dx += x;
                *dy += y;
                let (dx, dy) = (*dx, *dy);
                if dx.hypot(dy) < DECIDE {
                    return Action::None;
                }
                if dx.abs() < dy.abs() * 1.5 {
                    self.gesture = Gesture::Ignored;
                    return Action::None;
                }
                let direction = if dx > 0. { 1 } else { -1 };
                self.gesture = Gesture::Turning {
                    direction,
                    travel: dx,
                    speed: x / elapsed,
                    held: true,
                };
                Action::Begin(direction)
            }
            Gesture::Turning {
                direction,
                travel,
                speed,
                held,
            } => {
                *travel += x;
                *speed = *speed * 0.6 + x / elapsed * 0.4;
                if !*held {
                    // The turn in the way may have ended since: try again, so
                    // the page joins the fingers halfway through a swipe.
                    *held = true;
                    return Action::Begin(*direction);
                }
                let progress = *travel * f64::from(*direction) / FULL_TURN;
                Action::Progress(progress.clamp(0., 1.) as f32)
            }
        }
    }

    /// The page for `Begin` could not be lifted: keep following the fingers,
    /// and ask for a whole turn when they let go.
    pub fn refuse(&mut self) {
        if let Gesture::Turning { held, .. } = &mut self.gesture {
            *held = false;
        }
    }

    fn count_turn(&mut self, now_ms: f64) {
        let since = |at: Option<f64>| at.map_or(f64::INFINITY, |at| now_ms - at);
        let [last, before] = self.turned_ms;
        self.racing =
            since(before) <= RACING_SPAN_MS || (self.racing && since(last) < RACING_REST_MS);
        self.turned_ms = [Some(now_ms), last];
    }

    /// Whether the swipes come so fast that pages should simply change, with
    /// no page seen turning.
    pub fn racing(&self) -> bool {
        self.racing && self.turned_ms[0].is_some_and(|at| self.last_ms - at < RACING_REST_MS)
    }

    /// The fingers' speed (pixels per ms) as the last turn was let go or asked
    /// for, so a slow swipe can finish slowly and a quick one quickly.
    pub fn release_speed(&self) -> f64 {
        self.release_speed
    }

    /// Ends any gesture, for example when the window loses focus.
    pub fn cancel(&mut self) -> Action {
        self.step_travel = 0.;
        self.stepped = false;
        self.step_began_ms = self.last_ms;
        self.let_go(false)
    }

    fn let_go(&mut self, finish: bool) -> Action {
        match std::mem::take(&mut self.gesture) {
            Gesture::Turning { held: true, .. } => Action::End(finish),
            Gesture::Turning { direction, .. } if finish => Action::Step(direction),
            _ => Action::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lands, moves `x` per 10 ms for `count` events, and returns the swipe
    /// with every action so far and the time.
    fn swipe(x: f64, count: usize) -> (Swipe, Vec<Action>, f64) {
        let mut swipe = Swipe::default();
        let mut now = 1000.;
        let mut actions = vec![swipe.pixels(0., 0., Phase::Started, now)];
        for _ in 0..count {
            now += 10.;
            actions.push(swipe.pixels(x, 0., Phase::Moved, now));
        }
        (swipe, actions, now)
    }

    #[test]
    fn the_page_follows_the_fingers_and_turns() {
        let (mut swipe, actions, now) = swipe(12., 20);
        assert_eq!(actions[1], Action::Begin(1));
        assert!(matches!(actions[20], Action::Progress(p) if (p - 240. / 520.).abs() < 0.001));
        // Held still first, so only the distance decides.
        assert_eq!(
            swipe.pixels(0., 0., Phase::Ended, now + 300.),
            Action::End(true)
        );
    }

    #[test]
    fn swiping_left_goes_back() {
        let (_, actions, _) = swipe(-12., 3);
        assert_eq!(actions[1], Action::Begin(-1));
        assert!(matches!(actions[3], Action::Progress(p) if p > 0.));
    }

    #[test]
    fn a_short_slow_swipe_falls_back_and_a_flick_turns() {
        let (mut slow, _, now) = swipe(2., 20);
        assert_eq!(
            slow.pixels(0., 0., Phase::Ended, now + 10.),
            Action::End(false)
        );
        let (mut flick, _, now) = swipe(15., 4);
        assert_eq!(
            flick.pixels(0., 0., Phase::Ended, now + 10.),
            Action::End(true)
        );
    }

    #[test]
    fn pulling_back_before_letting_go_cancels() {
        let (mut swipe, _, mut now) = swipe(15., 20);
        for _ in 0..6 {
            now += 10.;
            swipe.pixels(-15., 0., Phase::Moved, now);
        }
        assert_eq!(
            swipe.pixels(0., 0., Phase::Ended, now + 10.),
            Action::End(false)
        );
    }

    #[test]
    fn momentum_after_the_lift_does_nothing() {
        let (mut swipe, _, now) = swipe(15., 10);
        assert_eq!(
            swipe.pixels(0., 0., Phase::Ended, now + 8.),
            Action::End(true)
        );
        for (x, phase, at) in [
            (14., Phase::Started, 16.),
            (12., Phase::Moved, 24.),
            (6., Phase::Moved, 32.),
            (0., Phase::Ended, 400.),
        ] {
            assert_eq!(swipe.pixels(x, 0., phase, now + at), Action::None);
        }
        // Straight after the momentum, a new swipe works, also from a device
        // whose first report already carries movement.
        assert_eq!(
            swipe.pixels(3., 0., Phase::Started, now + 420.),
            Action::None
        );
        assert_eq!(
            swipe.pixels(12., 0., Phase::Moved, now + 430.),
            Action::Begin(1)
        );
    }

    #[test]
    fn fingers_landing_during_momentum_start_a_new_swipe() {
        let (mut swipe, _, now) = swipe(15., 10);
        swipe.pixels(0., 0., Phase::Ended, now + 8.);
        swipe.pixels(14., 0., Phase::Started, now + 16.);
        swipe.pixels(12., 0., Phase::Moved, now + 24.);
        // The fingers touch down before the momentum is reported over.
        swipe.pixels(0., 0., Phase::Started, now + 100.);
        swipe.pixels(0., 0., Phase::Ended, now + 101.);
        swipe.pixels(4., 0., Phase::Started, now + 110.);
        assert_eq!(
            swipe.pixels(20., 0., Phase::Moved, now + 118.),
            Action::Begin(1)
        );
    }

    #[test]
    fn vertical_scrolling_never_turns() {
        let mut swipe = Swipe::default();
        swipe.pixels(0., 0., Phase::Started, 0.);
        for i in 1..40 {
            let at = f64::from(i) * 10.;
            assert_eq!(swipe.pixels(4., 12., Phase::Moved, at), Action::None);
        }
        assert_eq!(swipe.pixels(0., 0., Phase::Ended, 420.), Action::None);
        assert_eq!(swipe.lines(0.2, 3., 1000.), Action::None);
    }

    #[test]
    fn a_swipe_during_another_turn_asks_for_one_more() {
        let mut swipe = Swipe::default();
        swipe.pixels(0., 0., Phase::Started, 0.);
        assert_eq!(swipe.pixels(15., 0., Phase::Moved, 10.), Action::Begin(1));
        swipe.refuse();
        // It keeps trying to lift the page, for a turn that ends meanwhile.
        assert_eq!(swipe.pixels(15., 0., Phase::Moved, 20.), Action::Begin(1));
        swipe.refuse();
        assert_eq!(swipe.pixels(0., 0., Phase::Ended, 30.), Action::Step(1));
    }

    /// Full swipes let go `gap` ms apart; whether each one found pages racing.
    fn races(gap: f64, count: usize) -> (Swipe, Vec<bool>) {
        let mut swipe = Swipe::default();
        let mut raced = Vec::new();
        for i in 0..count {
            let at = 1000. + i as f64 * gap;
            swipe.pixels(0., 0., Phase::Started, at);
            for step in 1..=6 {
                swipe.pixels(40., 0., Phase::Moved, at + f64::from(step) * 10.);
            }
            swipe.pixels(0., 0., Phase::Ended, at + 70.);
            raced.push(swipe.racing());
        }
        (swipe, raced)
    }

    #[test]
    fn only_swipes_in_quick_succession_race_and_a_rest_ends_it() {
        assert_eq!(races(600., 6).1, [false; 6]);
        assert_eq!(races(450., 6).1, [false; 6]);
        assert_eq!(races(330., 4).1, [false, false, true, true]);
        let (mut swipe, raced) = races(180., 5);
        assert_eq!(raced, [false, false, true, true, true]);
        swipe.pixels(0., 0., Phase::Started, 3000.);
        assert!(!swipe.racing());
    }

    #[test]
    fn losing_focus_drops_the_page() {
        let (mut swipe, _, _) = swipe(15., 10);
        assert_eq!(swipe.cancel(), Action::End(false));
        assert_eq!(swipe.cancel(), Action::None);
    }

    #[test]
    fn unreported_fingers_turn_one_page_per_swipe() {
        let mut swipe = Swipe::default();
        let mut turns = 0;
        // One swipe and its long tail.
        for i in 0..60 {
            let x = 0.6 / (1. + f64::from(i) * 0.1);
            if swipe.lines(x, 0., 1000. + f64::from(i) * 12.) != Action::None {
                turns += 1;
            }
        }
        assert_eq!(turns, 1);
        let later = 1000. + 60. * 12. + 300.;
        assert_eq!(swipe.lines(-2., 0., later), Action::Step(-1));
    }

    #[test]
    fn the_release_speed_tells_slow_swipes_from_quick_ones() {
        let (mut slow, _, now) = swipe(3., 60);
        assert_eq!(
            slow.pixels(0., 0., Phase::Ended, now + 5.),
            Action::End(true)
        );
        let (mut quick, _, now) = swipe(20., 8);
        assert_eq!(
            quick.pixels(0., 0., Phase::Ended, now + 5.),
            Action::End(true)
        );
        assert!(slow.release_speed() < 0.4, "{}", slow.release_speed());
        assert!(quick.release_speed() > 1.5, "{}", quick.release_speed());
    }

    #[test]
    fn a_cancelled_swipe_leaves_nothing_for_the_next() {
        let mut swipe = Swipe::default();
        assert_eq!(swipe.lines(1., 0., 1000.), Action::None);
        swipe.cancel();
        // Half a swipe before and half after do not add up to a turn.
        assert_eq!(swipe.lines(1., 0., 1010.), Action::None);
        assert_eq!(swipe.lines(1., 0., 1020.), Action::Step(1));
    }
}
