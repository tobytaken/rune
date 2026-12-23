//! Another process's accessibility element in a window's accessibility tree, on macOS. An app
//! that shows another process's content in part of its window (a browser whose pages an engine
//! process draws) grafts that content's element, an `NSAccessibilityRemoteUIElement` made from the
//! other process's token, under the element of the part it shows, by its key ([`set`]). That
//! element then answers for it, so VoiceOver walks into it, follows its focus and hit-tests it:
//!
//! - its children end with the graft;
//! - while it has the focus, the focused element is the graft's;
//! - a hit test in it is the graft ([`Hit::Graft`]), as VoiceOver following the pointer asks.
//!   VoiceOver then asks the other process itself what lies there, so the app waits for nothing;
//!   or it's the element's own ([`Hit::Element`]).
//!
//! The other process makes the element under the key its own element's parent, so assistive
//! technology walks back out: the listener ([`set_parent_listener`]) hears which element that is,
//! as AppKit first reaches the graft through it and should it change.
//!
//! AccessKit's macOS adapter (`vendor/accesskit_macos`, `graft.rs`) does it; this hands it the
//! app's objects. On the main thread, where AppKit asks.

#![allow(unsafe_code)]

use std::ffi::c_void;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;

/// Hears the element a graft is under, by its key, borrowed for the call. It runs inside
/// AppKit's accessibility calls, so it must not call back into them: it takes the element's token
/// (`+[NSAccessibilityRemoteUIElement remoteTokenForLocalUIElement:]`), or queues the work.
pub type ParentListener = dyn FnMut(&str, &AnyObject);

/// What answers a hit test in an element with a graft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// The element itself, which reads as the content's place.
    Element,
    /// The graft, whose process goes on with the hit test. AppKit refuses there
    /// (`kAXErrorIllegalArgument`), and fails the whole hit test, unless that process has said
    /// that another app shows its elements (`+[NSAccessibilityRemoteUIElement setRemoteUIApp:]`).
    Graft,
}

/// Grafts `element` under the element keyed `key`, in every window, in place of what was there,
/// with `hit` answering a hit test in it; `None` takes the graft away.
pub fn set(key: &str, element: Option<&AnyObject>, hit: Hit) {
    let element = element.map_or(std::ptr::null_mut(), |e| std::ptr::from_ref(e).cast_mut().cast::<c_void>());
    // SAFETY: `element` is an Objective-C object or null; the adapter retains it.
    unsafe { accesskit_macos::graft::set(key, element, hit == Hit::Graft) };
}

/// The element grafted under the element keyed `key`, if any.
pub fn grafted(key: &str) -> Option<Retained<AnyObject>> {
    // SAFETY: an autoreleased Objective-C object, or null.
    unsafe { Retained::retain(accesskit_macos::graft::grafted(key).cast::<AnyObject>()) }
}

/// The element the graft under `key` was last reached through, if AppKit has reached it.
pub fn parent(key: &str) -> Option<Retained<AnyObject>> {
    // SAFETY: an autoreleased Objective-C object, or null.
    unsafe { Retained::retain(accesskit_macos::graft::parent(key).cast::<AnyObject>()) }
}

/// Sets the listener that hears each graft's parent, or, with `None`, none.
pub fn set_parent_listener(listener: Option<Box<ParentListener>>) {
    accesskit_macos::graft::set_parent_listener(listener.map(|mut listener| {
        Box::new(move |key: &str, parent: *mut c_void| {
            // SAFETY: the adapter passes the element, an Objective-C object, borrowed for the call.
            if let Some(parent) = unsafe { parent.cast::<AnyObject>().as_ref() } {
                listener(key, parent);
            }
        }) as Box<accesskit_macos::graft::ParentListener>
    }));
}
