//! An app's own drop targets over parts of a window's content, on macOS. Rune's content view is
//! the window's drag destination (`RuneDrops_`), so AppKit tells it, never a view the app lays
//! under Rune's drawing, of each step of a drag. An app that shows another process's content in
//! part of its window (a browser's pages) hands those steps on with [`set`]: at each step Rune asks
//! the handoff first, and a step the handoff answers is the app's, which Rune's own drop
//! handling then never sees; a step it leaves (`None`) is Rune's, as without one.
//!
//! The handoff tracks a drag that moves between its parts and Rune's drawing itself: Rune asks it
//! at every step, and tells it of every exit.

use std::cell::RefCell;

use objc2::runtime::AnyObject;

/// A step of a drag over a window's content view, as AppKit's `NSDraggingDestination` says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// `-draggingEntered:`: the drag came onto the window's content.
    Entered,
    /// `-draggingUpdated:`: it moved there, or its source's operations changed.
    Updated,
    /// `-draggingExited:`: it left the window's content, or was cancelled there. The handoff
    /// hears every exit, whether or not it answered the steps before.
    Exited,
    /// `-prepareForDragOperation:`: it was dropped; a nonzero answer lets the drop go on.
    Prepare,
    /// `-performDragOperation:`: the drop; a nonzero answer says it was taken.
    Perform,
}

/// Asked at each step with the window's content view and AppKit's `NSDraggingInfo` (none for an
/// exit AppKit gave none): the `NSDragOperation` the app's target takes the drag with, its answer
/// to AppKit, or `None` to leave the step to Rune. It must not call [`set`].
pub type Handoff = dyn FnMut(Step, &AnyObject, Option<&AnyObject>) -> Option<usize>;

thread_local! {
    static HANDOFF: RefCell<Option<Box<Handoff>>> = RefCell::new(None);
}

/// Hands the drag steps the handoff answers over every window's content to the app, or, with
/// `None`, leaves every step to Rune again. On the main thread, where AppKit sends the steps.
pub fn set(handoff: Option<Box<Handoff>>) {
    HANDOFF.with(|h| *h.borrow_mut() = handoff);
}

/// The handoff's answer for `step`, if there's a handoff and it takes the step.
pub(super) fn ask(step: Step, view: &AnyObject, info: Option<&AnyObject>) -> Option<usize> {
    HANDOFF.with(|h| {
        let mut h = h.try_borrow_mut().ok()?;
        h.as_mut()?(step, view, info)
    })
}
