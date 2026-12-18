//! macOS: `NSApplicationDidBecomeActiveNotification` and `NSApplicationDidResignActiveNotification`
//! from the default notification center, once per change.

#![allow(unsafe_code)]

use std::sync::{Arc, Mutex};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{MainThreadMarker, msg_send};
use objc2_foundation::NSString;

pub(super) struct MacAppActiveWatch {
    center: Retained<AnyObject>,
    tokens: Vec<Retained<AnyObject>>,
}

impl MacAppActiveWatch {
    /// Observes the app's activation, calling `emit` on the main thread with each change from what
    /// `NSApp.isActive` says now. `None` off the main thread or without a notification center.
    pub(super) fn new(emit: impl Fn(bool) + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let now = crate::platform::macos::appearance::existing_shared_app(mtm).map(|app| app.isActive());
        let last = Arc::new(Mutex::new(now));
        let emit = Arc::new(emit);
        // SAFETY: `NSNotificationCenter` is a Foundation class; `defaultCenter` returns the
        // process's shared center, retained here.
        let center: Retained<AnyObject> =
            unsafe { msg_send![AnyClass::get(c"NSNotificationCenter")?, defaultCenter] };
        let mut tokens = Vec::new();
        for (name, active) in
            [("NSApplicationDidBecomeActiveNotification", true), ("NSApplicationDidResignActiveNotification", false)]
        {
            let (last, emit) = (last.clone(), emit.clone());
            let token = add_observer(&center, name, move || {
                let change = super::step(&mut last.lock().unwrap_or_else(|e| e.into_inner()), active);
                if let Some(active) = change {
                    emit(active);
                }
            });
            tokens.extend(token);
        }
        (!tokens.is_empty()).then_some(Self { center, tokens })
    }
}

fn add_observer(center: &AnyObject, name: &str, handler: impl Fn() + 'static) -> Option<Retained<AnyObject>> {
    let block = block2::RcBlock::new(move |_: *mut AnyObject| {
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(&handler)).is_err() {
            eprintln!("rune: app activation notification callback panicked");
        }
    });
    let name = NSString::from_str(name);
    // SAFETY: `center` is the live default `NSNotificationCenter`, `name` a live `NSString`; a null
    // object and queue observe every sender on the posting (main) thread, and
    // `addObserverForName:object:queue:usingBlock:` copies `block` and returns a retained token.
    unsafe {
        msg_send![
            center,
            addObserverForName: &*name,
            object: std::ptr::null::<AnyObject>(),
            queue: std::ptr::null::<AnyObject>(),
            usingBlock: &*block
        ]
    }
}

impl Drop for MacAppActiveWatch {
    fn drop(&mut self) {
        for token in self.tokens.drain(..) {
            // SAFETY: `token` was returned by `self.center`'s
            // `addObserverForName:object:queue:usingBlock:`.
            unsafe {
                let _: () = msg_send![&*self.center, removeObserver: &*token];
            }
        }
    }
}
