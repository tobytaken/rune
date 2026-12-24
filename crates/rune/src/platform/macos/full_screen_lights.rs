//! The traffic lights kept at the app's spot in full screen (`Titlebar::controls_in_full_screen`),
//! as sidebar apps keep theirs in the sidebar's corner.
//!
//! In full screen AppKit moves the window's own buttons onto the titlebar it brings down with the
//! menu bar, in a window of its own. Rune leaves them there and hides that titlebar's container,
//! so the menu bar comes down alone, and shows stand-ins at the spot instead: AppKit's standard
//! buttons (`+[NSWindow standardWindowButton:forStyleMask:]`) in a group view over the content.
//! Close closes the window, Zoom leaves full screen, and Minimize is off, as AppKit's own is in
//! full screen. The group answers AppKit's private `_mouseInGroup:`, as the titlebar's own group
//! does, so the buttons show their glyphs while the pointer is over any of them.
//!
//! Leaving full screen takes the stand-ins away and shows the container again, whose buttons then
//! go back to the window's titlebar.

#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};

use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSResponder, NSView, NSWindow, NSWindowButton, NSWindowOrderingMode};
use objc2_foundation::{NSObject, NSPoint, NSRect, NSSize};
use rustc_hash::FxHashMap;
use winit::window::Window;

use crate::platform::macos::ns_window;

/// AppKit's pitch between the traffic lights, in points, when the window's own can't be measured.
const PITCH: f64 = 20.0;

/// The stand-ins' layer's `zPosition`: over the app's layers in the content view.
const GROUP_Z: f64 = 1000.0;

/// What Rune changed of one window in full screen.
#[derive(Default)]
struct Kept {
    /// The stand-ins' group, over the content view.
    group: Option<Retained<LightsGroup>>,
    /// The full-screen titlebar's container Rune hid.
    hidden: Option<Retained<NSView>>,
}

thread_local! {
    /// By each window's `NSWindow` pointer.
    static KEPT: RefCell<FxHashMap<usize, Kept>> = RefCell::default();
}

pub(crate) struct GroupIvars {
    hover: Cell<bool>,
}

define_class!(
    /// The stand-in traffic lights' group: AppKit asks it whether the pointer is in the group
    /// (`_mouseInGroup:`), to give each button its glyph, as it asks the titlebar's own.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[name = "RuneFullScreenLights"]
    #[ivars = GroupIvars]
    pub(crate) struct LightsGroup;

    impl LightsGroup {
        #[unsafe(method(_mouseInGroup:))]
        fn mouse_in_group(&self, _button: *mut AnyObject) -> Bool {
            Bool::new(self.ivars().hover.get())
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, _event: *mut AnyObject) {
            self.hover(true);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _event: *mut AnyObject) {
            self.hover(false);
        }
    }
);

impl LightsGroup {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(GroupIvars { hover: Cell::new(false) });
        // SAFETY: `NSView`'s designated initializer on a fresh instance whose ivars are set.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
        // NSTrackingMouseEnteredAndExited | NSTrackingActiveAlways | NSTrackingInVisibleRect.
        let options: usize = 0x01 | 0x80 | 0x200;
        if let Some(class) = AnyClass::get(c"NSTrackingArea") {
            // SAFETY: `-[NSTrackingArea initWithRect:options:owner:userInfo:]` with a live owner on
            // the main thread; the view keeps the area it's given.
            unsafe {
                let area: Allocated<AnyObject> = msg_send![class, alloc];
                let area: Option<Retained<AnyObject>> = msg_send![area, initWithRect: NSRect::ZERO, options: options, owner: &*this, userInfo: std::ptr::null_mut::<AnyObject>()];
                if let Some(area) = area {
                    let _: () = msg_send![&*this, addTrackingArea: &*area];
                }
            }
        }
        this
    }

    fn hover(&self, inside: bool) {
        self.ivars().hover.set(inside);
        for view in self.subviews().iter() {
            view.setNeedsDisplay(true);
            // On macOS 27 a button asks the group, and takes its glyph, as it's laid out, not as it
            // draws. The green one asks as the pointer enters it too, often before the group hears.
            view.setNeedsLayout(true);
        }
    }
}

/// Where the stand-ins go, for a spot `(x, y)` from the window's top-left, AppKit's `pitch`, a
/// button `button` (width, height) big, in a content view `view` (width, height) big: the group's
/// frame in the view's coordinates, flipped or not, and each button's origin in the group, Close
/// first. A right-to-left app's sit `x` in from the right edge, Close outermost, as
/// `traffic_lights::place` puts the window's own.
pub(crate) fn stand_in_frames(
    (x, y): (f64, f64),
    pitch: f64,
    (bw, bh): (f64, f64),
    (vw, vh): (f64, f64),
    flipped: bool,
    rtl: bool,
) -> ([f64; 4], [(f64, f64); 3]) {
    let gw = 2.0 * pitch + bw;
    let gx = if rtl { vw - x - gw } else { x };
    let gy = if flipped { y } else { vh - y - bh };
    let at = |i: usize| {
        let along = i as f64 * pitch;
        (if rtl { gw - along - bw } else { along }, 0.0)
    };
    ([gx, gy, gw, bh], [at(0), at(1), at(2)])
}

/// Keeps `window`'s buttons at `spot` in full screen, or takes the stand-ins away (`None`), and
/// hides the titlebar AppKit brings down with the menu bar while `hide_titlebar`, or shows it
/// again. Outside full screen, call it with `None` and `false`.
pub(crate) fn sync(window: &Window, spot: Option<(f32, f32)>, hide_titlebar: bool) {
    let Some(win) = ns_window(window) else { return };
    let Some(mtm) = MainThreadMarker::new() else { return };
    let key = Retained::as_ptr(&win) as usize;
    KEPT.with(|kept| {
        let mut kept = kept.borrow_mut();
        let entry = kept.entry(key).or_default();
        hide_container(&win, entry, hide_titlebar);
        match spot {
            Some(spot) => keep_at(&win, mtm, entry, spot),
            None => {
                if let Some(group) = entry.group.take() {
                    group.removeFromSuperview();
                }
            }
        }
        if entry.group.is_none() && entry.hidden.is_none() {
            kept.remove(&key);
        }
    });
}

/// Shows the window's own buttons on the titlebar AppKit brings down with the menu bar in full
/// screen, where `traffic_lights::set_hidden` leaves them as they were.
pub(crate) fn show_on_full_screen_titlebar(window: &Window) {
    let Some(win) = ns_window(window) else { return };
    for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
        if let Some(view) = win.standardWindowButton(button) {
            view.setHidden(false);
        }
    }
}

/// Forgets a window that went (`traffic_lights::Spot`'s drop).
pub(crate) fn forget(key: usize) {
    KEPT.try_with(|kept| kept.borrow_mut().remove(&key)).ok();
}

/// The container of the window's own buttons: on the titlebar AppKit brings down with the menu
/// bar while the window is full screen.
fn container(win: &NSWindow) -> Option<Retained<NSView>> {
    let close = win.standardWindowButton(NSWindowButton::CloseButton)?;
    // SAFETY: AppKit's own view hierarchy, on the main thread.
    let parent = unsafe { close.superview() }?;
    // SAFETY: as above.
    unsafe { parent.superview() }.or(Some(parent))
}

fn hide_container(win: &NSWindow, entry: &mut Kept, hide: bool) {
    match (hide, entry.hidden.take()) {
        (true, Some(hidden)) => {
            // AppKit may have built the titlebar anew since.
            let now = container(win);
            if now.as_ref().is_some_and(|now| !std::ptr::eq(Retained::as_ptr(now), Retained::as_ptr(&hidden))) {
                hidden.setHidden(false);
            }
            let now = now.unwrap_or(hidden);
            now.setHidden(true);
            entry.hidden = Some(now);
        }
        (true, None) => {
            if let Some(now) = container(win) {
                now.setHidden(true);
                entry.hidden = Some(now);
            }
        }
        (false, Some(hidden)) => hidden.setHidden(false),
        (false, None) => {}
    }
}

fn keep_at(win: &NSWindow, mtm: MainThreadMarker, entry: &mut Kept, (x, y): (f32, f32)) {
    let Some(content) = win.contentView() else { return };
    let measured = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton].map(|b| win.standardWindowButton(b));
    let pitch = match &measured {
        [Some(close), Some(mini)] => (mini.frame().origin.x - close.frame().origin.x).abs(),
        _ => 0.0,
    };
    let pitch = if pitch > 0.0 { pitch } else { PITCH };
    let group = match &entry.group {
        Some(group) => group.clone(),
        None => {
            let group = LightsGroup::new(mtm, NSRect::ZERO);
            // Over the content view's Metal layer, as Rune's native views' host is.
            group.setWantsLayer(true);
            let mask = win.styleMask();
            for (kind, action) in [
                (NSWindowButton::CloseButton, sel!(performClose:)),
                (NSWindowButton::MiniaturizeButton, sel!(performMiniaturize:)),
                (NSWindowButton::ZoomButton, sel!(toggleFullScreen:)),
            ] {
                let Some(button) = NSWindow::standardWindowButton_forStyleMask(kind, mask, mtm) else { continue };
                // SAFETY: the window outlives its content view's subviews; the button sends to it.
                unsafe {
                    button.setTarget(Some(win));
                    button.setAction(Some(action));
                }
                // Minimize is off in full screen, as AppKit's own is.
                button.setEnabled(kind != NSWindowButton::MiniaturizeButton);
                group.addSubview(&button);
            }
            // Over whatever the content view holds.
            content.addSubview_positioned_relativeTo(&group, NSWindowOrderingMode::Above, None);
            entry.group = Some(group.clone());
            group
        }
    };
    let buttons = group.subviews();
    let size = buttons.iter().next().map_or(NSSize::new(14.0, 16.0), |b| b.frame().size);
    let bounds = content.bounds().size;
    let (frame, origins) = stand_in_frames(
        (f64::from(x), f64::from(y)),
        pitch,
        (size.width, size.height),
        (bounds.width, bounds.height),
        content.isFlipped(),
        crate::labels::rtl(),
    );
    group.setFrame(NSRect::new(NSPoint::new(frame[0], frame[1]), NSSize::new(frame[2], frame[3])));
    // Over the content view's own layers too, such as a Metal layer an app raised over views it hosts
    // under it (`zPosition`).
    // SAFETY: the group is layer-backed (`setWantsLayer`); `-[CALayer setZPosition:]` on the main
    // thread.
    unsafe {
        let layer: *mut AnyObject = msg_send![&*group, layer];
        if !layer.is_null() {
            let _: () = msg_send![layer, setZPosition: GROUP_Z];
        }
    }
    // Stay at the top corner as the window resizes: a margin below that grows (above, in a flipped
    // view), and one on the far side.
    let vertical = if content.isFlipped() { NSAutoresizingMaskOptions::ViewMaxYMargin } else { NSAutoresizingMaskOptions::ViewMinYMargin };
    let horizontal = if crate::labels::rtl() { NSAutoresizingMaskOptions::ViewMinXMargin } else { NSAutoresizingMaskOptions::ViewMaxXMargin };
    group.setAutoresizingMask(vertical | horizontal);
    for (button, (bx, by)) in buttons.iter().zip(origins) {
        button.setFrameOrigin(NSPoint::new(bx, by));
    }
}

#[cfg(test)]
#[path = "full_screen_lights_tests.rs"]
mod tests;
