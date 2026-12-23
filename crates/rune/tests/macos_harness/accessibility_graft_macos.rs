//! Another process's accessibility element grafted under a keyed element
//! (`rune::macos_accessibility_graft`), through AppKit itself, as VoiceOver asks: the keyed
//! element's `accessibilityChildren` end with the graft, a hit test in it is its own or
//! the graft, as the app says, and one where another element lies over it is that element's, the
//! window's focused element is the graft's while the keyed element has the focus, and the
//! listener hears the keyed element as the graft's parent. A plain `NSAccessibilityElement`
//! stands in for the other process's `NSAccessibilityRemoteUIElement`. Opens a native window, so
//! it only runs with RUNE_GUI_TESTS=1 in a logged-in macOS GUI session.

#![allow(unsafe_code)]

pub fn main() { mac::main() }

#[cfg(target_os = "macos")]
mod mac {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::msg_send;
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
    use rune::macos_accessibility_graft::Hit;
    use rune::*;
    use std::sync::{Mutex, OnceLock, mpsc};
    use std::time::Duration;

    const SLOT: &str = "graft-slot";
    /// Lies over the slot's right half, as a card over the page does.
    const OVER: &str = "over-slot";

    struct State;

    static WINDOW: OnceLock<WindowHandle> = OnceLock::new();

    fn view(_: &State, _: &mut Cx<State>) -> El {
        col().w_full().h_full().gap(8.0).padding(12.0)
            .child(row().key("before").role("button").focusable(true).child(text("Before")))
            .child(el().key(SLOT).role("document").label("Example page").focusable(true).tab_index(-1).w(200.0).h(120.0))
            .child(el().key(OVER).role("button").label("Over").pin(Some(160.0), Some(0.0), None, Some(0.0)).w(100.0))
    }

    fn view_ptr(window: &WindowHandle) -> *mut AnyObject {
        use winit::raw_window_handle::RawWindowHandle;
        window.with_raw_handle(|raw| {
            let RawWindowHandle::AppKit(handle) = raw.as_raw() else { panic!("not AppKit") };
            handle.ns_view.as_ptr().cast::<AnyObject>()
        }).expect("window handle")
    }

    fn identifier(el: *mut AnyObject) -> Option<String> {
        // SAFETY: NSAccessibility getters, on the main thread.
        unsafe {
            let responds: bool = msg_send![el, respondsToSelector: objc2::sel!(accessibilityIdentifier)];
            if !responds { return None; }
            let id: *mut NSString = msg_send![el, accessibilityIdentifier];
            id.as_ref().map(|s| s.to_string())
        }
    }

    fn children(el: *mut AnyObject) -> Vec<*mut AnyObject> {
        // SAFETY: NSAccessibility getters, on the main thread.
        unsafe {
            let kids: *mut AnyObject = msg_send![el, accessibilityChildren];
            if kids.is_null() { return Vec::new(); }
            let n: usize = msg_send![kids, count];
            (0..n).map(|i| msg_send![kids, objectAtIndex: i]).collect()
        }
    }

    /// The element keyed `key` under `el`, as AppKit walks it.
    fn find(el: *mut AnyObject, key: &str, depth: usize) -> Option<*mut AnyObject> {
        if identifier(el).as_deref() == Some(key) { return Some(el); }
        if depth > 12 { return None; }
        children(el).into_iter().find_map(|kid| find(kid, key, depth + 1))
    }

    /// A stand-in for another process's element: an `NSAccessibilityElement` of its own.
    fn stand_in() -> Retained<AnyObject> {
        let class = AnyClass::get(c"NSAccessibilityElement").expect("AppKit");
        let label = NSString::from_str("Graft");
        let role = NSString::from_str("AXGroup");
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
        // SAFETY: AppKit's class constructor, on the main thread.
        unsafe {
            let el: *mut AnyObject = msg_send![class, accessibilityElementWithRole: &*role, frame: frame, label: &*label, parent: std::ptr::null_mut::<AnyObject>()];
            Retained::retain(el).expect("element")
        }
    }

    pub fn main() {
        if std::env::var_os("RUNE_GUI_TESTS").is_none() {
            println!("accessibility_graft_macos: skipped (set RUNE_GUI_TESTS=1 in a GUI session)");
            return;
        }
        std::thread::spawn(|| { std::thread::sleep(Duration::from_secs(60)); eprintln!("timeout"); std::process::exit(2) });
        let spec = AppSpec::new("Grafted", (360.0, 240.0), || State, view);
        let (ready_tx, ready_rx) = mpsc::channel();
        let window = &WINDOW;
        let app = App::new(spec).args(Vec::new()).keep_running().on_ready(move |w| { window.set(w.clone()).ok(); ready_tx.send(()).ok(); });
        let handle = app.handle();
        let result = std::sync::Arc::new(Mutex::new(None));
        let out = result.clone();
        std::thread::spawn(move || {
            let run = std::panic::catch_unwind(|| {
                ready_rx.recv_timeout(Duration::from_secs(10)).expect("window ready");
                let on_main = |f: Box<dyn FnOnce() -> String + Send>| {
                    let (tx, rx) = mpsc::channel();
                    handle.update(move |_, _| { tx.send(f()).ok(); });
                    rx.recv_timeout(Duration::from_secs(5)).expect("main thread")
                };
                // The first question activates the tree; the answer after a turn holds it.
                on_main(Box::new(|| { children(view_ptr(WINDOW.get().unwrap())); String::new() }));
                std::thread::sleep(Duration::from_millis(300));
                let failures = on_main(Box::new(|| {
                    let mut failures = String::new();
                    let mut check = |ok: bool, what: &str| if !ok { failures.push_str(what); failures.push('\n'); };
                    let view = view_ptr(WINDOW.get().unwrap());
                    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::<(String, usize)>::new()));
                    let h = heard.clone();
                    macos_accessibility_graft::set_parent_listener(Some(Box::new(move |key, parent| {
                        h.borrow_mut().push((key.to_owned(), std::ptr::from_ref(parent).addr()));
                    })));
                    let graft = stand_in();
                    macos_accessibility_graft::set(SLOT, Some(&graft), Hit::Element);
                    let graft_ptr = Retained::as_ptr(&graft).cast_mut();
                    let Some(slot) = find(view, SLOT, 0) else { return "no slot element".into() };
                    check(children(slot).last() == Some(&graft_ptr), "the slot's children end with the graft");
                    check(heard.borrow().first() == Some(&(SLOT.to_owned(), slot.addr())), "the listener heard the slot as the graft's parent");
                    check(macos_accessibility_graft::parent(SLOT).is_some_and(|p| Retained::as_ptr(&p).cast_mut() == slot), "parent() is the slot");
                    // A hit test at the slot's middle, on Cocoa's screen, is the slot's own, and the
                    // graft once the app says its process goes on with it.
                    // SAFETY: NSAccessibility on the main thread.
                    unsafe {
                        let frame: NSRect = msg_send![slot, accessibilityFrame];
                        let middle = NSPoint::new(frame.origin.x + frame.size.width / 2.0, frame.origin.y + frame.size.height / 2.0);
                        let hit: *mut AnyObject = msg_send![view, accessibilityHitTest: middle];
                        check(hit == slot, "a hit test in the slot is the slot");
                        macos_accessibility_graft::set(SLOT, Some(&graft), Hit::Graft);
                        let hit: *mut AnyObject = msg_send![view, accessibilityHitTest: middle];
                        check(hit == graft_ptr, "a hit test in the slot is the graft");
                        let right = NSPoint::new(frame.origin.x + frame.size.width - 10.0, middle.y);
                        let hit: *mut AnyObject = msg_send![view, accessibilityHitTest: right];
                        check(find(view, OVER, 0) == Some(hit), "a hit test in what lies over the slot is that's");
                    }
                    // Taken away, the slot has its own children again.
                    macos_accessibility_graft::set(SLOT, None, Hit::Element);
                    check(!children(slot).contains(&graft_ptr), "taken away, the graft is no child");
                    macos_accessibility_graft::set(SLOT, Some(&graft), Hit::Element);
                    failures
                }));
                assert!(failures.is_empty(), "{failures}");
                // With the slot focused, the window's focused element is the graft's.
                handle.update(|_, tx| tx.focus(SLOT, false));
                std::thread::sleep(Duration::from_millis(300));
                let focused = on_main(Box::new(|| {
                    let view = view_ptr(WINDOW.get().unwrap());
                    let graft = macos_accessibility_graft::grafted(SLOT).expect("grafted");
                    // SAFETY: NSAccessibility on the main thread.
                    let focused: *mut AnyObject = unsafe { msg_send![view, accessibilityFocusedUIElement] };
                    let graft_ptr = Retained::as_ptr(&graft).cast_mut();
                    // The graft's own focus, where it has one: AppKit's plain elements don't.
                    // SAFETY: the same.
                    let graft_focus: *mut AnyObject = unsafe {
                        let answers: bool = msg_send![graft_ptr, respondsToSelector: objc2::sel!(accessibilityFocusedUIElement)];
                        if answers { msg_send![graft_ptr, accessibilityFocusedUIElement] } else { std::ptr::null_mut() }
                    };
                    macos_accessibility_graft::set(SLOT, None, Hit::Element);
                    macos_accessibility_graft::set_parent_listener(None);
                    if focused == graft_ptr || (!graft_focus.is_null() && focused == graft_focus) { String::new() } else { format!("focused {focused:?}, the graft {graft_ptr:?}") }
                }));
                assert!(focused.is_empty(), "the focused element is the graft's: {focused}");
            });
            *out.lock().unwrap() = Some(run.is_ok());
            // Said here: quitting may end the process before `app.run()` returns.
            if run.is_err() {
                eprintln!("accessibility_graft_macos failed");
                std::process::exit(1);
            }
            println!("accessibility_graft_macos: ok");
            handle.quit();
        });
        app.run();
        assert_eq!(*result.lock().unwrap(), Some(true), "accessibility_graft_macos failed");
    }
}
