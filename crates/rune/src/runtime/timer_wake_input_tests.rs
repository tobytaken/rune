//! Input timers that only a frame fires, on a shown window at rest: a press held still, a touch
//! held for its menu, a tap waiting for a second one, a key chord, a tooltip. Their wake draws the
//! frame that fires them. `poll` alone, which any other timer's wake of a resting window runs
//! first, would leave them due and turn the loop without ever firing them.
use std::time::Duration;

use super::*;
use crate::runtime::touch_input::TouchPhase;
use crate::{Cx, DoubleTapRecognizer, El, Env, Key, KeyEvent, Keymap, Mods, RecognizerOutput, TapRecognizer, TextEdit, TextStyle, col, el, text_input};

/// The app's own timer, due long after every input timer here.
const PERIOD: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Heard {
    polls: u32,
    /// What fired, in order.
    fired: Vec<&'static str>,
    field: TextEdit,
}

fn poll(s: &mut Heard, _: f64, tx: &mut Tx) -> bool {
    s.polls += 1;
    tx.wake_after(PERIOD);
    false
}

/// A window at rest showing `view`, on a clock moved by hand, whose `poll` changes nothing.
fn resting(view: fn(&Heard, &mut Cx<Heard>) -> El, keymap: Keymap) -> Runtime<Heard> {
    let mut rt = Runtime::new(Heard::default(), view, (200.0, 200.0), Env::default()).with_keymap(keymap);
    rt.poll = Some(poll);
    rt.wall_start = Some(crate::time::now());
    rt.frame.set_test_clock(crate::ManualClock::new(60.0));
    settle(&mut rt);
    rt
}

/// Draws until nothing but a timer asks for a frame.
fn settle(rt: &mut Runtime<Heard>) {
    for _ in 0..120 {
        rt.frame(crate::frame::clock::RESUME_STEP);
        if !rt.animating && !rt.stale() { return; }
    }
    panic!("the window never settled: {:?}", rt.core().waiting_work());
}

/// Moves the clock `secs` on.
fn advance(rt: &mut Runtime<Heard>, secs: f64) {
    let clock = rt.frame.test_clock_mut().expect("test clock installed");
    clock.seek(clock.now() + secs);
}

/// Sleeps until the next timer, as the loop does, and wakes as the window host's `new_events`: a
/// resting window polls first, and draws only when something wants the frame. Returns whether it drew.
fn sleep_and_wake(rt: &mut Runtime<Heard>) -> bool {
    let due = rt.wake_deadline().expect("a timer is armed");
    let clock = rt.frame.test_clock_mut().expect("test clock installed");
    clock.seek(clock.now().max(due + 1e-4));
    if let Some(stale) = rt.resting_wake() {
        let frame = stale || rt.stale();
        rt.resting_wake_frame(frame);
        if !frame { return false; }
    }
    rt.frame(crate::frame::clock::RESUME_STEP);
    true
}

/// An `AppHandle::wake`: whether its poll left a frame to draw, or none if one is drawn anyway.
fn app_wake(rt: &mut Runtime<Heard>) -> Option<bool> {
    rt.with_scoped_driver(|core, app| core.app_wake(app))
}

/// The next timer is an input's, and its one wake fires `what`.
fn fires(rt: &mut Runtime<Heard>, what: &'static str) {
    assert_eq!(rt.state.fired, Vec::<&str>::new(), "nothing before it's due");
    let due = rt.wake_deadline().expect("a timer is armed") - rt.clock;
    assert!(due < 2.0, "the next wake is the input's, not the app's: in {due} s");
    assert!(sleep_and_wake(rt), "the wake for {what} draws a frame");
    assert_eq!(rt.state.fired, [what], "which fires it");
    assert!(rt.wake_deadline().is_none_or(|next| next > rt.clock), "and leaves nothing due");
}

fn pad(_: &Heard, _: &mut Cx<Heard>) -> El {
    col().size(200.0, 200.0).child(
        el().key("pad")
            .size(100.0, 100.0)
            .on_press(|s: &mut Heard| s.fired.push("press"))
            .on_secondary_press(|s: &mut Heard, _, _| s.fired.push("menu"))
            .on_long_press(|s: &mut Heard, _, _| s.fired.push("long press"))
            .long_press_delay(Duration::from_millis(400)),
    )
}

#[test]
fn a_press_held_still_on_a_resting_window_gets_its_long_press_when_it_s_due() {
    let mut rt = resting(pad, Keymap::new());
    rt.pointer_move(50.0, 50.0);
    rt.pointer_down(50.0, 50.0);
    settle(&mut rt);
    assert!(rt.rests(), "the press drew, and only its timer waits: {:?}", rt.core().waiting_work());
    fires(&mut rt, "long press");
}

#[test]
fn an_app_s_wake_leaves_a_held_press_waiting_until_it_s_due_and_then_draws_its_frame() {
    let mut rt = resting(pad, Keymap::new());
    rt.pointer_down(50.0, 50.0);
    settle(&mut rt);
    let (due, polls) = (rt.wake_deadline().expect("the hold is armed"), rt.state.polls);
    advance(&mut rt, 0.2);
    assert_eq!(app_wake(&mut rt), Some(false), "before it's due, a wake that changes nothing draws nothing");
    assert_eq!((rt.state.polls, rt.wake_deadline()), (polls + 1, Some(due)), "and the hold stays armed");
    // An app that wakes more often than a frame puts the timer's own wake off each time.
    advance(&mut rt, 0.3);
    assert_eq!(app_wake(&mut rt), None, "once it's due, the wake draws the frame that fires it");
    rt.frame(crate::frame::clock::RESUME_STEP);
    assert_eq!(rt.state.fired, ["long press"]);
}

#[test]
fn a_touch_held_still_on_a_resting_window_opens_its_menu_when_it_s_due() {
    fn view(_: &Heard, _: &mut Cx<Heard>) -> El {
        col().size(200.0, 200.0).child(
            el().key("pad").size(100.0, 100.0).on_secondary_press(|s: &mut Heard, _, _| s.fired.push("menu")),
        )
    }
    let mut rt = resting(view, Keymap::new());
    let now = rt.clock;
    rt.touch(1, TouchPhase::Started, 50.0, 50.0, now);
    settle(&mut rt);
    fires(&mut rt, "menu");
}

#[test]
fn a_tap_that_waits_for_a_second_one_lands_on_a_resting_window_when_none_comes() {
    fn view(_: &Heard, _: &mut Cx<Heard>) -> El {
        el().w_full().h_full().child(el().key("pad").size(100.0, 100.0).on_gesture_arena(
            |arena| {
                arena.add(TapRecognizer::exclusive());
                arena.add(DoubleTapRecognizer::new());
            },
            |s: &mut Heard, out, _| {
                if matches!(out.output, RecognizerOutput::Tap { .. }) { s.fired.push("tap"); }
            },
        ))
    }
    let mut rt = resting(view, Keymap::new());
    rt.pointer_down(50.0, 50.0);
    rt.pointer_up(50.0, 50.0);
    settle(&mut rt);
    fires(&mut rt, "tap");
}

#[test]
fn a_key_chord_left_half_typed_ends_on_a_resting_window_when_its_time_is_up() {
    fn view(_: &Heard, _: &mut Cx<Heard>) -> El {
        col()
            .size(200.0, 200.0)
            .on_action_id("save_all", |s: &mut Heard, _| {
                s.fired.push("save all");
                true
            })
            .child(el().key("leaf").size(100.0, 40.0).focusable(true).autofocus())
    }
    let mut rt = resting(view, Keymap::new().bind("ctrl+k ctrl+s", "save_all").chord_timeout(Duration::from_millis(500)));
    let ctrl = |c: char| KeyEvent { key: Key::Command(c), mods: Mods { ctrl: true, ..Mods::default() } };
    rt.key(ctrl('k'));
    settle(&mut rt);
    assert!(rt.pending_key_sequence().is_some(), "it waits for the second key");
    assert!(sleep_and_wake(&mut rt), "the chord's timeout draws a frame");
    assert!(rt.pending_key_sequence().is_none(), "which ends it");
    rt.key(ctrl('s'));
    settle(&mut rt);
    assert!(rt.state.fired.is_empty(), "so the second key, late, finishes no chord");
}

#[test]
fn a_key_typed_after_a_paste_no_one_answers_lands_on_a_resting_window_when_its_wait_is_up() {
    fn view(s: &Heard, _: &mut Cx<Heard>) -> El {
        let field = text_input(&s.field, TextStyle::new(14.0, 400.0)).single_line().key("field").size(100.0, 32.0);
        col().size(200.0, 200.0).child(field.on_edit(|s: &mut Heard| &mut s.field))
    }
    let mut rt = resting(view, Keymap::new());
    rt.pointer_down(20.0, 16.0);
    rt.pointer_up(20.0, 16.0);
    settle(&mut rt);
    let mac = cfg!(target_os = "macos");
    rt.key(KeyEvent { key: Key::Command('v'), mods: Mods { cmd: true, ctrl: !mac, logo: mac, ..Mods::default() } });
    rt.key(KeyEvent { key: Key::Text("x".into()), mods: Mods::default() });
    settle(&mut rt);
    let due = rt.edit.paste_queue.pending_deadline().expect("the key waits for the paste");
    assert_eq!(rt.state.field.text, "");
    // The caret's blink may wake the window sooner.
    while rt.wake_deadline().is_some_and(|next| next <= due) {
        sleep_and_wake(&mut rt);
        assert!(rt.clock < due + 0.1, "the key lands once the paste's wait is up, not {} s later", rt.clock - due);
    }
    settle(&mut rt);
    assert_eq!(rt.state.field.text, "x");
}

/// Already so before the timers above were: a waiting tooltip keeps the window from resting.
#[test]
fn a_tooltip_shows_on_an_otherwise_resting_window_when_it_s_due() {
    fn view(_: &Heard, _: &mut Cx<Heard>) -> El {
        col().size(200.0, 200.0).child(el().key("pad").size(100.0, 100.0).help("A tooltip"))
    }
    let mut rt = resting(view, Keymap::new());
    rt.pointer_move(50.0, 50.0);
    settle(&mut rt);
    assert!(rt.help_tooltip().is_none());
    assert!(sleep_and_wake(&mut rt), "the tooltip's wake draws a frame");
    assert_eq!(rt.help_tooltip().map(|(text, _)| text), Some("A tooltip"));
}
