//! Loops with a rate of their own (`LoopSpec::fps`) against the window's screen: they follow one
//! that's no faster, and keep their beat on a timer on one that is, in full and loop-only frames.

use super::*;
use crate::Color;
use crate::el::icon;
use crate::text::Icon;

static ARC: Icon = Icon {
    name: "loop-pace-arc",
    view: 16.0,
    body: r#"<path d="M8 2A6 6 0 0 1 13.258 10.89" stroke="currentColor" stroke-width="2" stroke-linecap="round" fill="none"/>"#,
};

const DT: f64 = 1.0 / 60.0;

fn spinner(_: &(), _: &mut Cx<()>) -> El {
    icon(&ARC, 16.0).key("spinner").color(Color::WHITE).looping(rune_motion::LoopSpec::rotation(0.9).fps(60.0))
}

fn on_a_screen(hz: Option<f64>) -> Runtime<()> {
    let mut rt = Runtime::new((), spinner, (40.0, 40.0), Env::new(true, 1.0));
    rt.core_mut().set_screen_hz(hz);
    rt.wall_start = Some(crate::time::now());
    rt.frame.set_test_clock(crate::ManualClock::new(60.0));
    rt
}

/// Moves the clock, which only this does: a busy machine's wakes would come later than the test's.
fn at(rt: &mut Runtime<()>, secs: f64) {
    rt.frame.test_clock_mut().expect("the test's clock").seek(secs);
}

#[test]
fn a_60_hz_loop_takes_each_frame_of_a_60_hz_screen_and_a_timer_on_a_faster_one() {
    for (hz, follows) in [(None, false), (Some(59.95), true), (Some(60.0), true), (Some(120.0), false), (Some(144.0), false)] {
        let mut rt = on_a_screen(hz);
        assert_eq!(rt.frame(0.0), follows, "a loop that follows the screen wants its next frame, at {hz:?}");
        assert_eq!(rt.wake_deadline().is_some(), !follows, "and one on a timer a wake, at {hz:?}");
    }
}

#[test]
fn late_wakes_dont_slow_a_loop_down() {
    for loop_only in [false, true] {
        let mut rt = on_a_screen(Some(144.0));
        rt.frame(0.0);
        let mut drawn = 0.0;
        let first = rt.wake_deadline().expect("the first step's wake");
        for step in 1..=120 {
            let due = rt.wake_deadline().expect("a step's wake");
            let on_the_beat = first + f64::from(step - 1) * DT;
            assert!((due - on_the_beat).abs() < 1e-3, "step {step} is due {due}, not {on_the_beat}; loop only: {loop_only}");
            let dt = due + 0.002 - drawn;
            drawn = due + 0.002;
            at(&mut rt, drawn);
            if loop_only {
                rt.core_mut().loop_step(dt).unwrap_or_else(|why| panic!("step {step} refused: {why}"));
            } else {
                rt.frame(dt);
            }
        }
    }
}

#[test]
fn a_window_moved_to_a_faster_screen_puts_its_loop_on_a_timer() {
    let mut rt = on_a_screen(Some(60.0));
    assert!(rt.frame(0.0));
    rt.core_mut().set_screen_hz(Some(144.0));
    at(&mut rt, 0.1);
    assert!(!rt.frame(0.1), "the loop no longer takes each of the screen's frames");
    assert!(rt.wake_deadline().is_some());
}
