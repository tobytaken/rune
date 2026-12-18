//! macOS: `NSApplicationDidBecomeActiveNotification` and `NSApplicationDidResignActiveNotification`
//! from the default notification center, once per change.

#![allow(unsafe_code)]

use std::ptr::NonNull;
use std::sync::{Arc, Mutex};

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSApplicationDidBecomeActiveNotification, NSApplicationDidResignActiveNotification};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};

pub(super) struct MacAppActiveWatch {
    center: Retained<NSNotificationCenter>,
    tokens: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl MacAppActiveWatch {
    /// Observes the app's activation, calling `emit` on the main thread with each change from what
    /// `NSApp.isActive` says now. `None` off the main thread.
    pub(super) fn new(emit: impl Fn(bool) + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let now = crate::platform::macos::appearance::existing_shared_app(mtm).map(|app| app.isActive());
        let last = Arc::new(Mutex::new(now));
        let emit = Arc::new(emit);
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: AppKit exports immutable, process-lifetime notification names.
        let names = unsafe { [(NSApplicationDidBecomeActiveNotification, true), (NSApplicationDidResignActiveNotification, false)] };
        let tokens = names
            .into_iter()
            .map(|(name, active)| {
                let (last, emit) = (last.clone(), emit.clone());
                let block = block2::RcBlock::new(move |_: NonNull<NSNotification>| {
                    let change = super::step(&mut last.lock().unwrap_or_else(|e| e.into_inner()), active);
                    if let Some(active) = change {
                        emit(active);
                    }
                });
                // SAFETY: no object filter and no queue: the block runs on the posting (main)
                // thread; the returned token is removed in `Drop`.
                unsafe { center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block) }
            })
            .collect();
        Some(Self { center, tokens })
    }
}

impl Drop for MacAppActiveWatch {
    fn drop(&mut self) {
        for token in self.tokens.drain(..) {
            // SAFETY: each `token` was returned by `self.center`'s
            // `addObserverForName:object:queue:usingBlock:` and is removed exactly once here.
            unsafe { self.center.removeObserver((*token).as_ref()) };
        }
    }
}
