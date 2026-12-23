// Rune (vendor/accesskit_macos.patch): another process's accessibility element grafted under a
// node of AccessKit's tree, by the node's author ID. An app that shows another process's content
// in part of its window (a browser whose pages draw in an engine process) grafts that content's
// element, an `NSAccessibilityRemoteUIElement` made from the other process's token, under the
// node of the part it shows. The node then answers for it:
//
// - its `accessibilityChildren` end with the graft;
// - a hit test in the node is the graft where the app says the other process goes on with it,
//   and the node's own otherwise. AppKit answers assistive technology with a remote element and
//   has it ask that element's own process for what lies at the point there, so this one waits
//   for nothing. The other process's AppKit refuses (kAXErrorIllegalArgument), and the whole hit
//   test with it, unless `+[NSAccessibilityRemoteUIElement setRemoteUIApp:]` is on there;
// - while the node has the focus, the focused element is the graft's.
//
// The other process sets the node's element as its own element's parent, so that assistive
// technology walks back out: the listener hears which element that is each time AppKit reaches
// the graft through a node whose element it hasn't said yet.
//
// The grafts are the thread's that set them, the main thread's, where AppKit asks AccessKit (see
// subclass.rs): a question on another thread finds none.

use objc2::{
    msg_send,
    rc::{Id, WeakId},
    runtime::AnyObject,
};
use objc2_app_kit::{NSAccessibilityLayoutChangedNotification, NSAccessibilityPostNotification};
use std::{cell::RefCell, collections::HashMap, ffi::c_void, ptr::null_mut};

struct Graft {
    element: Id<AnyObject>,
    /// Whether its process goes on with a hit test in the node.
    hit_tests: bool,
    /// The node's element AppKit last reached the graft through, as the listener heard it.
    parent: Option<WeakId<AnyObject>>,
}

/// Hears the node's element a graft is under, by the node's author ID: as AppKit first reaches
/// the graft through it, and again should the node's element change. The element is an
/// Objective-C object, borrowed for the call. It runs inside AppKit's accessibility calls, so it
/// must not call back into them: it takes the element's token, or queues the work.
pub type ParentListener = dyn FnMut(&str, *mut c_void);

thread_local! {
    static GRAFTS: RefCell<HashMap<String, Graft>> = RefCell::new(HashMap::new());
    static LISTENER: RefCell<Option<Box<ParentListener>>> = const { RefCell::new(None) };
}

/// Grafts `element` under the node whose author ID is `author_id`, in every window, in place of
/// what was there, retaining it; a null `element` takes the graft away. The node's element answers
/// with it the next time AppKit asks, and, if AppKit reached the graft before, says its layout
/// changed. The listener hears the parent again once AppKit reaches the new graft.
///
/// `hit_tests` says that the element's process goes on with a hit test in the node (above), so
/// the node answers one with the graft.
///
/// # Safety
///
/// `element` is an Objective-C object, or null.
pub unsafe fn set(author_id: &str, element: *mut c_void, hit_tests: bool) {
    let element = unsafe { Id::retain(element.cast::<AnyObject>()) };
    let was = GRAFTS.with(|g| {
        let mut g = g.borrow_mut();
        match element {
            Some(element) => {
                g.insert(author_id.to_owned(), Graft { element, hit_tests, parent: None })
            }
            None => g.remove(author_id),
        }
    });
    // The node the graft was reached through has other children now: assistive technology that
    // read them reads them again. Outside the grafts' borrow, as AppKit may ask at once.
    if let Some(parent) = was.and_then(|was| was.parent?.load()) {
        unsafe { NSAccessibilityPostNotification(&parent, NSAccessibilityLayoutChangedNotification) };
    }
}

/// The element grafted under the node `author_id`, autoreleased, or null.
pub fn grafted(author_id: &str) -> *mut c_void {
    graft_of(author_id).map_or(null_mut(), |g| Id::autorelease_return(g).cast())
}

/// The element of the node the graft `author_id` was last reached through, autoreleased, or
/// null.
pub fn parent(author_id: &str) -> *mut c_void {
    GRAFTS
        .try_with(|g| g.try_borrow().ok()?.get(author_id)?.parent.as_ref()?.load())
        .ok()
        .flatten()
        .map_or(null_mut(), |p| Id::autorelease_return(p).cast())
}

/// Sets the listener that hears each graft's parent, or, with `None`, none.
pub fn set_parent_listener(listener: Option<Box<ParentListener>>) {
    LISTENER.with(|l| *l.borrow_mut() = listener);
}

pub(crate) fn graft_of(author_id: &str) -> Option<Id<AnyObject>> {
    GRAFTS
        .try_with(|g| {
            g.try_borrow()
                .ok()?
                .get(author_id)
                .map(|g| g.element.clone())
        })
        .ok()
        .flatten()
}

/// The element grafted under the node `author_id` whose element is `parent`, if any, noting
/// `parent` as the graft's and telling the listener should it be new.
pub(crate) fn under(author_id: Option<&str>, parent: &AnyObject) -> Option<Id<AnyObject>> {
    let author_id = author_id?;
    let (element, new) = GRAFTS
        .try_with(|g| {
            let mut g = g.try_borrow_mut().ok()?;
            let graft = g.get_mut(author_id)?;
            let known = graft
                .parent
                .as_ref()
                .and_then(WeakId::load)
                .is_some_and(|known| std::ptr::eq(Id::as_ptr(&known), parent));
            if !known {
                graft.parent = Some(WeakId::from_id(&retained(parent)));
            }
            Some((graft.element.clone(), !known))
        })
        .ok()
        .flatten()?;
    if new {
        // Outside the graft's borrow: the listener may ask for `parent` or `grafted`.
        LISTENER
            .try_with(|l| {
                if let Ok(mut l) = l.try_borrow_mut() {
                    if let Some(listener) = l.as_mut() {
                        listener(author_id, parent as *const AnyObject as *mut c_void);
                    }
                }
            })
            .ok();
    }
    Some(element)
}

/// The graft that answers a hit test in the node `author_id`, whose element is `parent`: the one
/// under it, if its process goes on with hit tests.
pub(crate) fn hit(author_id: Option<&str>, parent: &AnyObject) -> Option<Id<AnyObject>> {
    let hit_tests = GRAFTS
        .try_with(|g| Some(g.try_borrow().ok()?.get(author_id?)?.hit_tests))
        .ok()
        .flatten()?;
    if hit_tests { under(author_id, parent) } else { None }
}

fn retained(object: &AnyObject) -> Id<AnyObject> {
    // SAFETY: `object` is a live Objective-C object; retaining it again is always sound.
    unsafe { Id::retain(object as *const AnyObject as *mut AnyObject) }.expect("non-null")
}


/// The graft's focused element, or null.
pub(crate) fn focused(graft: &AnyObject) -> *mut AnyObject {
    let responds: bool =
        unsafe { msg_send![graft, respondsToSelector: objc2::sel!(accessibilityFocusedUIElement)] };
    if !responds {
        return null_mut();
    }
    // SAFETY: NSAccessibility's focused element, on the main thread.
    unsafe { msg_send![graft, accessibilityFocusedUIElement] }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2::{ClassType, msg_send_id};
    use objc2_foundation::NSObject;
    use std::rc::Rc;

    fn object() -> Id<AnyObject> {
        let o: Id<NSObject> = unsafe { msg_send_id![NSObject::class(), new] };
        Id::into_super(o)
    }

    fn ptr(o: &Id<AnyObject>) -> *mut c_void {
        Id::as_ptr(o) as *mut c_void
    }

    #[test]
    fn a_graft_is_kept_by_its_author_id_and_taken_away_with_null() {
        let element = object();
        unsafe { set("page-1", ptr(&element), false) };
        assert_eq!(grafted("page-1"), ptr(&element));
        assert!(grafted("page-2").is_null());
        unsafe { set("page-1", null_mut(), false) };
        assert!(grafted("page-1").is_null());
    }

    #[test]
    fn the_listener_hears_a_grafts_parent_once_until_it_changes() {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let h = Rc::clone(&heard);
        set_parent_listener(Some(Box::new(move |key, parent| {
            h.borrow_mut().push((key.to_owned(), parent));
        })));
        let (element, slot, other) = (object(), object(), object());
        unsafe { set("page-1", ptr(&element), false) };
        assert!(under(Some("page-1"), &slot).is_some());
        assert!(under(Some("page-1"), &slot).is_some());
        assert!(under(Some("page-9"), &slot).is_none(), "no graft there");
        assert!(under(None, &slot).is_none(), "a node without an author ID");
        assert_eq!(
            *heard.borrow(),
            vec![("page-1".to_owned(), ptr(&slot))],
            "once for the same parent"
        );
        assert_eq!(parent("page-1"), ptr(&slot));
        under(Some("page-1"), &other);
        assert_eq!(
            *heard.borrow().last().unwrap(),
            ("page-1".to_owned(), ptr(&other))
        );
        unsafe { set("page-1", null_mut(), false) };
        set_parent_listener(None);
    }
}
