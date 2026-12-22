//! When loops with a rate of their own (`LoopSpec::fps`, a `Cycle`'s or `DotCycle`'s `fps`) step.
//! On a screen that shows more frames than that, on a timer that keeps its beat: a wake always
//! comes a little late, and a step timed from the wake before it hands that on, so the loop ran
//! slower than its rate and slid past the screen's frames, holding one of them longer every
//! second or two. On a screen no faster than the loop, each of the screen's frames is a step, as
//! for a loop without a rate: a timer beside the screen's own would skip some of them.

/// A loop follows the screen once its step is this close to the screen's frame, or shorter: 60 Hz
/// screens report 59.9 to 60.3, and a timer that close to the screen's own beats against it.
const SAME_RATE: f64 = 0.95;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(in crate::runtime) struct LoopPace {
    /// The screen's frame in seconds, as the window's host last said (`RuntimeCore::set_screen_hz`).
    /// None headless, or while the screen's rate isn't known.
    screen_frame: Option<f64>,
    last: Option<Step>,
}

/// A step of the loops on a timer, on the app's clock.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Step {
    drawn: f64,
    due: f64,
}

impl LoopPace {
    /// Takes the rate of the screen the window is on. True when that changed, and with it perhaps
    /// which loops follow the screen.
    pub(in crate::runtime) fn set_screen_hz(&mut self, hz: Option<f64>) -> bool {
        let frame = hz.filter(|hz| hz.is_finite() && *hz >= 1.0).map(|hz| 1.0 / hz);
        let changed = frame != self.screen_frame;
        self.screen_frame = frame;
        changed
    }

    /// The timer interval of a loop that steps every `interval` seconds, or None when it follows
    /// the screen: it has no rate of its own, or the screen is no faster.
    #[inline]
    pub(in crate::runtime) fn timer(&self, interval: Option<f64>) -> Option<f64> {
        interval.filter(|dt| self.screen_frame.is_none_or(|frame| frame < dt * SAME_RATE))
    }

    /// When a loop that steps every `dt` seconds and drew at `clock` steps next: one interval after
    /// that step was due.
    #[inline]
    pub(in crate::runtime) fn next(&self, clock: f64, dt: f64) -> f64 {
        self.due(clock, dt) + dt
    }

    /// Keeps the step drawn at `clock`, for the one after it. `dt` is the shortest interval of the
    /// loops on screen, None without one.
    #[inline]
    pub(in crate::runtime) fn stepped(&mut self, clock: f64, dt: Option<f64>) {
        self.last = dt.map(|dt| Step { drawn: clock, due: self.due(clock, dt) });
    }

    /// When the step drawn at `clock` was due: at the last step's next beat, when that has just
    /// passed. A frame something else asked for before then, or long after, starts a new beat, and
    /// one painted twice keeps its own.
    #[inline]
    fn due(&self, clock: f64, dt: f64) -> f64 {
        match self.last {
            Some(last) if last.drawn == clock => last.due,
            Some(last) if (0.0..dt * 0.5).contains(&(clock - (last.due + dt))) => last.due + dt,
            _ => clock,
        }
    }
}

#[cfg(test)]
#[path = "loop_pace_tests.rs"]
mod tests;
