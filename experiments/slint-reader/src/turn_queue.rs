//! Page turns requested while another is running, and how long each one takes.
//! The curve follows the earlier WebView reader. Its 285 ms felt fast here, where
//! the turn starts at once, so a single turn is a little slower by default.
use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

pub const DEFAULT_TURN_MS: i64 = 380;
const MIN_TURN_MS: i64 = 150;
const MAX_TURN_MS: i64 = 900;
const MIN_RELEASE_MS: i64 = 130;
/// A whole turn after the quickest swipe, and the least a released one takes:
/// a page flung by the fingers still has to be seen turning.
const QUICK_SWIPE_MS: f64 = 460.;
const MIN_SWIPE_MS: i64 = 220;
/// A turn for swipes made while another turn was running.
pub const WAITING_SWIPE_MS: i64 = 320;
/// A whole turn after the slowest swipe.
const SLOW_TURN_MS: f64 = 700.;
pub const MAX_QUEUED: usize = 10;

static TURN_MS: AtomicI64 = AtomicI64::new(DEFAULT_TURN_MS);

/// Set the length of one unhurried turn, for example from `--turn-ms`.
pub fn set_turn_ms(ms: i64) {
    TURN_MS.store(ms.clamp(MIN_TURN_MS, MAX_TURN_MS), Ordering::Relaxed);
}

fn base_ms() -> i64 {
    TURN_MS.load(Ordering::Relaxed)
}

/// Turns waiting behind this one run at the WebView reader's 175:285 ratio.
pub fn turn_ms(more_queued: bool) -> i64 {
    if more_queued {
        base_ms() * 175 / 285
    } else {
        base_ms()
    }
}

/// A released drag only travels what remains of the turn.
pub fn release_ms(progress: f32) -> i64 {
    MIN_RELEASE_MS.max((base_ms() as f32 * (1. - progress.clamp(0., 1.))) as i64)
}

/// A turn finished after a swipe carries on at about the fingers' own speed
/// (pixels per ms): never hurried for a slow swipe, never dragged out for a
/// quick one.
pub fn swipe_ms(progress: f32, speed: f64) -> i64 {
    let left = f64::from(1. - progress.clamp(0., 1.));
    let quick = MIN_SWIPE_MS.max((QUICK_SWIPE_MS * left) as i64);
    let slow = quick.max((SLOW_TURN_MS * left) as i64);
    ((crate::swipe::FULL_TURN * left / speed.max(0.01)) as i64).clamp(quick, slow)
}

/// The length of the next turn only, after a swipe that asked for a whole one.
static NEXT_MS: AtomicI64 = AtomicI64::new(0);

pub fn set_next_ms(ms: i64) {
    NEXT_MS.store(ms, Ordering::Relaxed);
}

/// Until when pages change without being seen to turn, while swipes race
/// through the book.
static RACING_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);

pub fn set_racing(racing: bool) {
    *RACING_UNTIL.lock().unwrap() =
        racing.then(|| Instant::now() + Duration::from_millis(crate::swipe::RACING_REST_MS as u64));
}

pub fn racing() -> bool {
    RACING_UNTIL
        .lock()
        .unwrap()
        .is_some_and(|until| Instant::now() < until)
}

/// The length of the turn starting now.
pub fn next_turn_ms(more_queued: bool) -> i64 {
    match NEXT_MS.swap(0, Ordering::Relaxed) {
        ms if ms > 0 && more_queued => ms.min(WAITING_SWIPE_MS),
        ms if ms > 0 => ms,
        _ => turn_ms(more_queued),
    }
}

/// What asked for a waiting turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    Press,
    /// A held key repeating.
    Repeat,
    /// Two fingers on a trackpad.
    Swipe,
}

/// The next turn to make: how many turns of the page it stands for, with the
/// direction as its sign, and whether swipes asked for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextTurn {
    pub steps: i32,
    pub swiped: bool,
}

#[derive(Default)]
pub struct TurnQueue {
    entries: VecDeque<(i32, Asked)>,
}
impl TurnQueue {
    /// Reversing direction abandons the turns still waiting in the old one.
    pub fn push(&mut self, delta: i32, asked: Asked) {
        if self.entries.back().is_some_and(|(last, _)| *last != delta) {
            self.entries.clear();
        }
        if self.entries.len() < MAX_QUEUED {
            self.entries.push_back((delta, asked));
        }
    }
    /// Swipes that piled up become one turn of several pages at once, so quick
    /// swiping gets there without a blur of pages too short to see.
    pub fn pop(&mut self) -> Option<NextTurn> {
        let (delta, asked) = self.entries.pop_front()?;
        let swiped = asked == Asked::Swipe;
        let mut steps = delta;
        while swiped && self.entries.front() == Some(&(delta, Asked::Swipe)) {
            self.entries.pop_front();
            steps += delta;
        }
        Some(NextTurn { steps, swiped })
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn clear(&mut self) {
        self.entries.clear();
    }
    /// Auto-repeat must not outlive key-up. Deliberate presses stay queued.
    pub fn release_repeats(&mut self) {
        self.entries.retain(|(_, asked)| *asked != Asked::Repeat);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ONE: Option<NextTurn> = Some(NextTurn {
        steps: 1,
        swiped: false,
    });
    #[test]
    fn key_release_stops_a_held_key_but_keeps_deliberate_presses() {
        let mut queue = TurnQueue::default();
        queue.push(1, Asked::Press);
        queue.push(1, Asked::Repeat);
        queue.push(1, Asked::Repeat);
        queue.push(1, Asked::Press);
        queue.release_repeats();
        assert_eq!(queue.pop(), ONE);
        assert_eq!(queue.pop(), ONE);
        assert_eq!(queue.pop(), None);
    }
    #[test]
    fn reversing_direction_abandons_the_old_direction() {
        let mut queue = TurnQueue::default();
        queue.push(1, Asked::Press);
        queue.push(1, Asked::Swipe);
        queue.push(-1, Asked::Press);
        assert_eq!(queue.pop().map(|turn| turn.steps), Some(-1));
        assert!(queue.is_empty());
    }
    #[test]
    fn swipes_that_piled_up_become_one_turn_and_presses_do_not() {
        let mut queue = TurnQueue::default();
        queue.push(1, Asked::Swipe);
        queue.push(1, Asked::Swipe);
        queue.push(1, Asked::Swipe);
        queue.push(1, Asked::Press);
        queue.push(1, Asked::Press);
        let swipes = NextTurn {
            steps: 3,
            swiped: true,
        };
        assert_eq!(queue.pop(), Some(swipes));
        assert_eq!(queue.pop(), ONE);
        assert_eq!(queue.pop(), ONE);
        assert_eq!(queue.pop(), None);
    }
    #[test]
    fn the_queue_is_bounded() {
        let mut queue = TurnQueue::default();
        for _ in 0..50 {
            queue.push(1, Asked::Press);
        }
        let mut turns = 0;
        while queue.pop().is_some() {
            turns += 1;
        }
        assert_eq!(turns, MAX_QUEUED);
    }
    #[test]
    fn released_drags_only_animate_the_remaining_travel() {
        assert_eq!(release_ms(0.), DEFAULT_TURN_MS);
        assert_eq!(release_ms(1.), MIN_RELEASE_MS);
        assert!(release_ms(0.25) > release_ms(0.5));
    }
    #[test]
    fn queued_turns_are_quicker_than_a_single_turn() {
        assert_eq!(turn_ms(false), DEFAULT_TURN_MS);
        assert!(turn_ms(true) < turn_ms(false));
        assert_eq!(turn_ms(true), DEFAULT_TURN_MS * 175 / 285);
    }

    #[test]
    fn a_slow_swipe_finishes_slowly_and_a_quick_one_does_not() {
        assert_eq!(swipe_ms(0., 3.), 460);
        assert_eq!(swipe_ms(0., 0.), 700);
        assert_eq!(swipe_ms(0.5, 0.), 350);
        let medium = swipe_ms(0.3, 0.8);
        assert!(medium > swipe_ms(0.3, 3.) && medium < 490, "{medium}");
        // However quick the fingers, the rest of the turn can be seen.
        assert_eq!(swipe_ms(0.9, 9.), MIN_SWIPE_MS);
        assert!(swipe_ms(0.4, 9.) > release_ms(0.4));
    }
}
