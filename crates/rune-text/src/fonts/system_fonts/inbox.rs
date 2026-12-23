//! Where the background fallback worker leaves the fonts it loaded for one `TextSystem`.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};

use super::async_load::FallbackResult;

/// The answers to the jobs one `TextSystem` asked for, until its next frame takes them.
#[derive(Default)]
pub(super) struct Inbox {
    ready: AtomicBool,
    results: Mutex<Vec<FallbackResult>>,
    /// How many jobs haven't answered. Each answers once, in the end, with nothing if it must.
    owed: AtomicUsize,
    /// An answer came.
    came: Condvar,
}

impl Inbox {
    /// Asks for a job with `ask`, which says whether the worker took it. It's owed before the worker
    /// has it, so that no answer comes to an inbox that expects none.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(super) fn asking(&self, ask: impl FnOnce() -> bool) -> bool {
        self.owed.fetch_add(1, Ordering::AcqRel);
        let taken = ask();
        if !taken {
            self.owed.fetch_sub(1, Ordering::AcqRel);
        }
        taken
    }

    /// Takes the answer to one job.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(super) fn push(&self, result: FallbackResult) {
        let mut results = self.results.lock().unwrap_or_else(|e| e.into_inner());
        results.push(result);
        self.ready.store(true, Ordering::Release);
        self.owed.fetch_sub(1, Ordering::AcqRel);
        drop(results);
        self.came.notify_all();
    }

    /// Waits for an answer while one is owed, up to `most`: whether one is there to take.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn wait(&self, most: std::time::Duration) -> bool {
        let results = self.results.lock().unwrap_or_else(|e| e.into_inner());
        let waits = |results: &mut Vec<FallbackResult>| results.is_empty() && self.owed.load(Ordering::Acquire) > 0;
        let (results, _) = self.came.wait_timeout_while(results, most, waits).unwrap_or_else(|e| e.into_inner());
        !results.is_empty()
    }

    pub(super) fn drain(&self) -> Vec<FallbackResult> {
        if !self.ready.swap(false, Ordering::AcqRel) {
            return Vec::new();
        }
        let mut guard = self.results.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    }

    pub(super) fn is_ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "inbox_tests.rs"]
mod tests;
