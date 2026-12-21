//! A Rune window's answers to the app's responder items (`MenuItem::responder`) that name a key:
//! winit's view gets their AppKit actions, each handing Rune the item's key, as `standard_macos`
//! hands it a standard item's. AppKit then enables the item over a Rune window, and a focused
//! field, `on_key` and shortcuts see the key once, as if it were pressed. Main thread only.

#![allow(unsafe_code)]

use super::{key_equivalent::{CONTROL, COMMAND, KeyEquivalent, OPTION, SHIFT}, standard::KeyDown, standard_macos};
use crate::Shortcut;
use std::{cell::RefCell, ffi::{CString, c_char, c_void}};
use objc2::{MainThreadMarker, runtime::{AnyClass, AnyObject, Bool, Sel}};
use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSView};
use objc2_foundation::{NSPoint, NSProcessInfo, NSString};

thread_local! {
    /// Each responder item's action and the key the view gets for it, from the menu set last.
    static KEYS: RefCell<Vec<(String, Shortcut)>> = const { RefCell::new(Vec::new()) };
    /// The actions winit's view answers, added once each.
    static ADDED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}
unsafe extern "C" {
    fn class_addMethod(class: *const AnyClass, selector: Sel, implementation: *const c_void, types: *const c_char) -> Bool;
}

/// The responder items' keys of the menu set now, replacing the last. The view answers each action
/// from then on; one no item names any more does nothing.
pub(super) fn set(keys: Vec<(String, Shortcut)>) {
    KEYS.with(|slot| *slot.borrow_mut() = keys);
    adopt();
}

/// Adds the actions not yet added to winit's view class, once it is registered (with the first
/// window): `set` before then waits for a window's start.
pub(crate) fn adopt() {
    let Some(class) = AnyClass::get(c"WinitView") else { return };
    KEYS.with(|keys| ADDED.with(|added| {
        let mut added = added.borrow_mut();
        for (action, _) in keys.borrow().iter() {
            if added.contains(action) { continue; }
            added.push(action.clone());
            let Ok(name) = CString::new(action.as_str()) else { continue };
            // SAFETY: runtime mutation on the main thread. The implementation has the exact
            // `-(void)action:(id)sender` ABI. Adding never replaces a method the class defines.
            let added = unsafe { class_addMethod(class, Sel::register(&name), perform as *const c_void, c"v@:@".as_ptr()) };
            if !added.as_bool() { eprintln!("rune: menu: the window view already answers {action}"); }
        }
    }));
}

extern "C" fn perform(this: *mut AnyObject, selector: Sel, _sender: *mut AnyObject) {
    let Some(action) = selector.name().to_str().ok() else { return };
    let Some(key) = KEYS.with(|keys| keys.borrow().iter().find(|(a, _)| a == action).map(|(_, key)| key.clone())) else { return };
    // SAFETY: AppKit sends menu actions on the main thread to a live WinitView.
    let view = unsafe { &*(this as *const NSView) };
    // SAFETY: `view` is a live `WinitView` on the main thread.
    if rune_core::unwind::catch_unwind(std::panic::AssertUnwindSafe(|| unsafe { hand_over(view, &key) })).is_err() {
        eprintln!("rune: menu: a responder item's action panicked");
    }
}

/// The view gets `key`: the very event that fired the item, when it is that key, else a press and
/// release of it made up here (a click on the item, or its own key equivalent standing for
/// another key).
unsafe fn hand_over(view: &NSView, key: &Shortcut) {
    // SAFETY: main thread (a menu action); the view, its window and the events are retained.
    unsafe {
        let mtm = MainThreadMarker::from(view);
        let current = NSApplication::sharedApplication(mtm).currentEvent().filter(|e| e.r#type() == NSEventType::KeyDown);
        let equivalent = KeyEquivalent::new(key);
        standard_macos::commit_composition(view);
        match current.filter(|e| is_key(&standard_macos::key_down(e), &equivalent)) {
            Some(event) => view.keyDown(&event),
            None => press(view, key, &equivalent),
        }
    }
}

/// Whether a key down is `equivalent`: its character, and the same modifiers.
fn is_key(down: &KeyDown, equivalent: &KeyEquivalent) -> bool {
    let mask = [(down.ctrl, CONTROL), (down.alt, OPTION), (down.shift, SHIFT), (down.cmd, COMMAND)]
        .into_iter().filter(|(on, _)| *on).fold(0, |mask, (_, bit)| mask | bit);
    mask == equivalent.mask && down.chars.to_lowercase() == equivalent.key
}

/// Presses and releases `key` in the view, releasing with the modifiers actually held so Rune
/// doesn't see one stuck down.
fn press(view: &NSView, key: &Shortcut, equivalent: &KeyEquivalent) {
    let number = view.window().map_or(0, |w| w.windowNumber());
    let shifted = equivalent.mask & SHIFT != 0;
    let chars = if shifted { equivalent.key.to_uppercase() } else { equivalent.key.clone() };
    let chars = NSString::from_str(&chars);
    let time = NSProcessInfo::processInfo().systemUptime();
    let code = key.mac_key_code().unwrap_or(0);
    let event = |kind, flags| NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
        kind, NSPoint::new(0.0, 0.0), flags, time, number, None, &chars, &chars, false, code);
    if let Some(down) = event(NSEventType::KeyDown, NSEventModifierFlags(equivalent.mask)) { view.keyDown(&down); }
    if let Some(up) = event(NSEventType::KeyUp, NSEvent::modifierFlags_class()) { view.keyUp(&up); }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(chars: &str, cmd: bool, shift: bool, alt: bool) -> KeyDown {
        KeyDown { chars: chars.into(), cmd, shift, alt, ctrl: false }
    }

    #[test]
    fn a_key_down_is_the_responder_items_key_by_its_character_and_modifiers() {
        let equivalent = |s: &str| KeyEquivalent::new(&s.parse::<Shortcut>().unwrap());
        let paste = equivalent("cmd+v");
        assert!(is_key(&down("v", true, false, false), &paste));
        assert!(!is_key(&down("V", true, true, true), &paste), "⌥⇧⌘V stands for ⌘V: a press is made up");
        assert!(is_key(&down("V", true, true, true), &equivalent("alt+shift+cmd+v")));
        assert!(is_key(&down("\u{f728}", false, false, false), &equivalent("delete")));
        assert!(!is_key(&down("\u{f728}", true, false, false), &equivalent("delete")));
    }
}
