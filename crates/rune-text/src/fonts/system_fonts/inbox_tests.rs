use std::sync::{Arc, mpsc};
use std::time::Duration;

use super::Inbox;
use crate::fonts::system_fonts::async_load::FallbackResult;

/// Longer than any of these tests takes: a wait that ends by it fails its test.
const NEVER: Duration = Duration::from_secs(60);

fn answer() -> FallbackResult {
    FallbackResult::InstalledFamily { name: "Some Sans".into(), entries: Vec::new() }
}

#[test]
fn nothing_is_waited_for_when_no_job_is_owed() {
    let inbox = Inbox::default();
    assert!(!inbox.wait(NEVER), "no job was asked for");
    assert!(!inbox.asking(|| false));
    assert!(!inbox.wait(NEVER), "the worker took no job");
}

#[test]
fn a_wait_ends_with_the_first_answer_and_the_next_waits_for_what_is_still_owed() {
    let inbox = Arc::new(Inbox::default());
    assert!(inbox.asking(|| true) && inbox.asking(|| true));
    let (go, wait) = mpsc::channel();
    let worker = std::thread::spawn({
        let inbox = inbox.clone();
        move || {
            for () in wait { inbox.push(answer()); }
        }
    });

    for left in [1, 0] {
        assert!(!inbox.wait(Duration::ZERO), "the worker hasn't answered, and {left} are left after this one");
        go.send(()).unwrap();
        assert!(inbox.wait(NEVER), "the worker answered");
        assert!(inbox.is_ready());
        assert_eq!(inbox.drain().len(), 1);
    }

    assert!(!inbox.wait(NEVER), "every job answered");
    drop(go);
    worker.join().unwrap();
}

#[test]
fn an_answer_that_came_before_is_there_at_once() {
    let inbox = Inbox::default();
    assert!(inbox.asking(|| { inbox.push(answer()); true }), "the worker may answer before the job counts as taken");
    assert!(inbox.wait(Duration::ZERO));
}
