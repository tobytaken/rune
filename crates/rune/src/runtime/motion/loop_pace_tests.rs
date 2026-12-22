use super::*;

const DT: f64 = 1.0 / 60.0;

#[test]
fn late_wakes_dont_push_back_the_steps_after_them() {
    let mut pace = LoopPace::default();
    let mut clock = 0.0;
    pace.stepped(clock, Some(DT));
    // Every wake a little late, and now and then one a lot: an hour's worth would lose hundreds.
    for step in 1..=6000 {
        let due = pace.next(clock, DT);
        assert!((due - f64::from(step) * DT).abs() < 1e-9, "step {step} is due at {due}");
        clock = due + if step % 40 == 0 { 0.006 } else { 0.000_07 };
        pace.stepped(clock, Some(DT));
    }
}

#[test]
fn a_frame_before_its_time_starts_a_new_beat() {
    let mut pace = LoopPace::default();
    pace.stepped(1.0, Some(DT));
    let between = 1.0 + 0.3 * DT;
    pace.stepped(between, Some(DT));
    assert_eq!(pace.next(between, DT), between + DT);
}

#[test]
fn a_frame_painted_twice_steps_once() {
    let mut pace = LoopPace::default();
    pace.stepped(1.0, Some(DT));
    let late = 1.0 + DT + 0.002;
    for _ in 0..3 {
        pace.stepped(late, Some(DT));
        assert!((pace.next(late, DT) - (1.0 + 2.0 * DT)).abs() < 1e-12);
    }
}

#[test]
fn a_frame_after_a_pause_starts_a_new_beat() {
    let mut pace = LoopPace::default();
    pace.stepped(0.0, Some(DT));
    pace.stepped(5.003, Some(DT));
    assert_eq!(pace.next(5.003, DT), 5.003 + DT);
    // As does one after a frame without such a loop.
    pace.stepped(5.004, None);
    assert_eq!(pace.next(5.005, DT), 5.005 + DT);
}

#[test]
fn a_loop_follows_a_screen_no_faster_than_it() {
    let mut pace = LoopPace::default();
    assert_eq!(pace.timer(Some(DT)), Some(DT), "a timer while the screen's rate isn't known");
    for (hz, follows) in
        [(30.0, true), (59.94, true), (60.0, true), (60.32, true), (75.0, false), (120.0, false), (144.0, false)]
    {
        pace.set_screen_hz(Some(hz));
        assert_eq!(pace.timer(Some(DT)).is_none(), follows, "a 60 Hz loop at {hz} Hz");
        assert_eq!(pace.timer(None), None, "a loop without a rate at {hz} Hz");
    }
    pace.set_screen_hz(Some(60.0));
    assert_eq!(pace.timer(Some(1.0 / 30.0)), Some(1.0 / 30.0), "a 30 Hz loop at 60 Hz");
}

#[test]
fn only_a_real_change_of_the_screens_rate_counts() {
    let mut pace = LoopPace::default();
    assert!(!pace.set_screen_hz(None));
    assert!(pace.set_screen_hz(Some(60.0)));
    assert!(!pace.set_screen_hz(Some(60.0)));
    assert!(pace.set_screen_hz(Some(144.0)));
    for unknown in [Some(0.0), Some(f64::NAN), Some(f64::INFINITY), None] {
        pace.set_screen_hz(Some(144.0));
        assert!(pace.set_screen_hz(unknown), "{unknown:?} isn't a rate");
        assert_eq!(pace.timer(Some(DT)), Some(DT));
    }
}
