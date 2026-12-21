//! A focused field's macOS text services, which AppKit asks of the first responder, winit's view:
//! Services and Writing Tools read the field's selection and write their text back
//! (`NSServicesMenuRequestor`), Edit › Transformations changes the case of the selection or of the
//! word at the caret (`uppercaseWord:`, `lowercaseWord:`, `capitalizeWord:`), and Edit › Speech
//! reads the selection, or the whole field, aloud (`startSpeaking:`, `stopSpeaking:`).
//!
//! Each works from what the field publishes for the input method (`platform::ime`), through the
//! view's own `selectedRange` and `attributedSubstringForProposedRange:actualRange:`, and puts text
//! back with its `insertText:replacementRange:`, as Emoji & Symbols' and dictation's text arrives:
//! the field edits it as typed text, so its undo takes it back. A secure field, or text that
//! can't be edited, publishes nothing, so none of them reads a password. Main thread only.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_void};
use std::ops::Range;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Sel};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
use objc2_foundation::{NSRange, NSString};
use unicode_segmentation::UnicodeSegmentation;

unsafe extern "C" {
    fn class_addMethod(class: *const AnyClass, selector: Sel, implementation: *const c_void, types: *const c_char) -> Bool;
}

/// The type encodings of `-(BOOL)m:(id)a` and `-(BOOL)m:(id)a b:(id)b`: `BOOL` is `bool` on Apple
/// silicon, `signed char` on Intel.
const BOOL_OF_ONE: &CStr = if cfg!(target_arch = "aarch64") { c"B@:@" } else { c"c@:@" };
const BOOL_OF_TWO: &CStr = if cfg!(target_arch = "aarch64") { c"B@:@@" } else { c"c@:@@" };

thread_local! {
    /// The view classes the services were added to.
    static ADDED: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    /// The synthesizer Edit › Speech speaks with, made at its first Start Speaking.
    static VOICE: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// The focused field as its input method sees it: its published text, UTF-16, and the selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    /// The field's text, as it publishes it, in UTF-16 units.
    pub(crate) text: Vec<u16>,
    /// The selection in `text`, in UTF-16 units: empty at the caret.
    pub(crate) selection: Range<usize>,
}

impl Field {
    /// The text selected, if any.
    fn selected(&self) -> Option<String> {
        let range = self.selection.start.min(self.text.len())..self.selection.end.min(self.text.len());
        (!range.is_empty()).then(|| String::from_utf16_lossy(&self.text[range]))
    }
}

/// A pasteboard type a service names: none, plain text, or another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// No type: the service sends or takes nothing.
    None,
    /// `NSPasteboardTypeString`, plain text.
    Text,
    /// Any other type, which a field neither sends nor takes.
    Other,
}

/// Whether the view is Services' requestor for `send` and `returns`, with `field` focused: it sends
/// only a selection and takes only plain text, into a field.
pub(crate) fn requests(send: Kind, returns: Kind, field: Option<&Field>) -> bool {
    let sends = match send {
        Kind::None => true,
        Kind::Text => field.is_some_and(|f| f.selected().is_some()),
        Kind::Other => false,
    };
    let takes = match returns {
        Kind::None => true,
        Kind::Text => field.is_some(),
        Kind::Other => false,
    };
    sends && takes && (send, returns) != (Kind::None, Kind::None)
}

/// Edit › Transformations' cases.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Case {
    /// Make Upper Case, `uppercaseWord:`.
    Upper,
    /// Make Lower Case, `lowercaseWord:`.
    Lower,
    /// Capitalize, `capitalizeWord:`.
    Capitalized,
}

impl Case {
    /// The case AppKit's `action` asks for.
    fn of(action: Sel) -> Option<Case> {
        [(sel!(uppercaseWord:), Case::Upper), (sel!(lowercaseWord:), Case::Lower), (sel!(capitalizeWord:), Case::Capitalized)]
            .into_iter()
            .find_map(|(s, case)| (s == action).then_some(case))
    }

    /// `text` in this case.
    fn apply(self, text: &str) -> String {
        match self {
            Case::Upper => text.to_uppercase(),
            Case::Lower => text.to_lowercase(),
            // Each word's first letter upper case and the rest lower, as NSString's
            // `capitalizedString` has it.
            Case::Capitalized => text
                .split_word_bounds()
                .map(|word| {
                    let mut chars = word.chars();
                    chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars.flat_map(char::to_lowercase)).collect())
                })
                .collect(),
        }
    }
}

/// What `case` replaces in `field`, in UTF-16 units, and with what: the selection, or with none
/// the word the caret is in or ends; nothing where that has no word or wouldn't change.
pub(crate) fn transformed(field: &Field, case: Case) -> Option<(Range<usize>, String)> {
    let range = if field.selection.is_empty() { word_at(&field.text, field.selection.start)? } else { field.selection.clone() };
    let range = range.start.min(field.text.len())..range.end.min(field.text.len());
    let was = String::from_utf16_lossy(&field.text[range.clone()]);
    let now = case.apply(&was);
    (!range.is_empty() && now != was).then_some((range, now))
}

/// The word (UAX #29) the caret at UTF-16 unit `at` is in or ends, in UTF-16 units.
fn word_at(text: &[u16], at: usize) -> Option<Range<usize>> {
    let text = String::from_utf16_lossy(text);
    let mut unit = 0;
    let mut found = None;
    for word in text.split_word_bounds() {
        let len = word.encode_utf16().count();
        let range = unit..unit + len;
        unit += len;
        if word.chars().any(char::is_alphanumeric) && range.start <= at && at <= range.end {
            found = Some(range);
            if at < unit {
                break;
            }
        }
    }
    found
}

/// What Start Speaking reads: the selection, or with none the whole field.
pub(crate) fn spoken(field: &Field) -> Option<String> {
    let text = field.selected().unwrap_or_else(|| String::from_utf16_lossy(&field.text));
    (!text.trim().is_empty()).then_some(text)
}

/// After each window is made: winit's view class answers the services, once. Methods the class
/// has already are left as they are.
pub(crate) fn adopt() {
    if let Some(class) = AnyClass::get(c"WinitView") {
        add_to(class);
    }
}

/// Adds the services to `class`, a view class answering `NSTextInputClient`, once.
pub(crate) fn add_to(class: &AnyClass) {
    let key = std::ptr::from_ref(class).addr();
    let done = ADDED.with(|added| {
        let mut added = added.borrow_mut();
        let done = added.contains(&key);
        if !done {
            added.push(key);
        }
        done
    });
    if done {
        return;
    }
    // A class that validates its own items keeps doing so.
    let validates = class.instance_method(sel!(validateMenuItem:)).is_some();
    let methods: [(Sel, *const c_void, &CStr); 9] = [
        (sel!(validRequestorForSendType:returnType:), requestor as *const c_void, c"@@:@@"),
        (sel!(writeSelectionToPasteboard:types:), write_selection as *const c_void, BOOL_OF_TWO),
        (sel!(readSelectionFromPasteboard:), read_selection as *const c_void, BOOL_OF_ONE),
        (sel!(uppercaseWord:), transform as *const c_void, c"v@:@"),
        (sel!(lowercaseWord:), transform as *const c_void, c"v@:@"),
        (sel!(capitalizeWord:), transform as *const c_void, c"v@:@"),
        (sel!(startSpeaking:), start_speaking as *const c_void, c"v@:@"),
        (sel!(stopSpeaking:), stop_speaking as *const c_void, c"v@:@"),
        (sel!(validateMenuItem:), validate as *const c_void, BOOL_OF_ONE),
    ];
    for (selector, imp, types) in methods {
        if selector == sel!(validateMenuItem:) && validates {
            continue;
        }
        // SAFETY: runtime mutation on the main thread. Each implementation has the exact ABI its
        // type encoding names. Adding never replaces a method the class defines.
        let added = unsafe { class_addMethod(class, selector, imp, types.as_ptr()) };
        if !added.as_bool() {
            eprintln!("rune: text services: the view already answers {}", selector.name().to_string_lossy());
        }
    }
}

/// The focused field `view` publishes, if any.
///
/// # Safety
///
/// `view` is a live view answering `NSTextInputClient`, on the main thread.
unsafe fn field_of(view: &AnyObject) -> Option<Field> {
    // SAFETY: as the caller promises.
    unsafe {
        let selection: NSRange = msg_send![view, selectedRange];
        if selection.location == objc2_foundation::NSNotFound as usize {
            return None;
        }
        let all = NSRange::new(0, usize::MAX / 2);
        let text: *mut AnyObject = msg_send![view, attributedSubstringForProposedRange: all, actualRange: std::ptr::null_mut::<NSRange>()];
        let text: Vec<u16> = match text.as_ref() {
            Some(text) => {
                let string: *mut NSString = msg_send![text, string];
                string.as_ref().map_or_else(Vec::new, |s| s.to_string().encode_utf16().collect())
            }
            None => Vec::new(),
        };
        let start = selection.location.min(text.len());
        let end = selection.location.saturating_add(selection.length).min(text.len());
        Some(Field { text, selection: start..end })
    }
}

/// `kind`, a pasteboard type or nil, as a service names it.
///
/// # Safety
///
/// `kind` is null or a live NSString.
unsafe fn kind_of(kind: *mut AnyObject) -> Kind {
    // SAFETY: as the caller promises.
    unsafe {
        match kind.as_ref() {
            None => Kind::None,
            Some(kind) => {
                let text: Bool = msg_send![kind, isEqualToString: NSPasteboardTypeString];
                if text.as_bool() { Kind::Text } else { Kind::Other }
            }
        }
    }
}

/// Puts `text` in place of `range` of the focused field, as the input method's text arrives.
///
/// # Safety
///
/// `view` is a live view answering `NSTextInputClient`, on the main thread.
unsafe fn put(view: &AnyObject, range: Range<usize>, text: &str) {
    let text = NSString::from_str(text);
    // SAFETY: as the caller promises.
    unsafe {
        let _: () = msg_send![view, insertText: &*text, replacementRange: NSRange::new(range.start, range.end - range.start)];
    }
}

/// Runs `f` with the view AppKit sent an action to, catching a panic before it unwinds into AppKit.
fn guarded<R>(this: *mut AnyObject, fallback: R, f: impl FnOnce(&AnyObject) -> R) -> R {
    // SAFETY: AppKit sends each action on the main thread to a live view.
    let Some(view) = (unsafe { this.as_ref() }) else { return fallback };
    rune_core::unwind::catch_unwind(std::panic::AssertUnwindSafe(|| f(view))).unwrap_or_else(|_| {
        eprintln!("rune: text services: an action panicked");
        fallback
    })
}

extern "C" fn requestor(this: *mut AnyObject, _: Sel, send: *mut AnyObject, returns: *mut AnyObject) -> *mut AnyObject {
    guarded(this, std::ptr::null_mut(), |view| {
        // SAFETY: AppKit passes pasteboard types or nil, to a live view of the class.
        let (send_kind, return_kind, field) = unsafe { (kind_of(send), kind_of(returns), field_of(view)) };
        if requests(send_kind, return_kind, field.as_ref()) {
            return std::ptr::from_ref(view).cast_mut();
        }
        // NSResponder's: the next responder may be one.
        let Some(view_class) = AnyClass::get(c"NSView") else { return std::ptr::null_mut() };
        // SAFETY: NSView's own answer, on a live view.
        unsafe { msg_send![super(view, view_class), validRequestorForSendType: send, returnType: returns] }
    })
}

extern "C" fn write_selection(this: *mut AnyObject, _: Sel, pasteboard: *mut AnyObject, _types: *mut AnyObject) -> Bool {
    guarded(this, Bool::NO, |view| {
        // SAFETY: a live view of the class; AppKit passes a live pasteboard, and the type is its
        // own constant.
        unsafe {
            let (Some(pasteboard), Some(text)) = (pasteboard.cast::<NSPasteboard>().as_ref(), field_of(view).and_then(|f| f.selected())) else { return Bool::NO };
            pasteboard.clearContents();
            Bool::new(pasteboard.setString_forType(&NSString::from_str(&text), NSPasteboardTypeString))
        }
    })
}

extern "C" fn read_selection(this: *mut AnyObject, _: Sel, pasteboard: *mut AnyObject) -> Bool {
    guarded(this, Bool::NO, |view| {
        // SAFETY: a live view of the class; AppKit passes a live pasteboard, and the type is its
        // own constant.
        unsafe {
            let Some(pasteboard) = pasteboard.cast::<NSPasteboard>().as_ref() else { return Bool::NO };
            let Some(field) = field_of(view) else { return Bool::NO };
            let Some(text) = pasteboard.stringForType(NSPasteboardTypeString) else { return Bool::NO };
            put(view, field.selection, &text.to_string());
            Bool::YES
        }
    })
}

extern "C" fn transform(this: *mut AnyObject, action: Sel, _sender: *mut AnyObject) {
    guarded(this, (), |view| {
        let Some(case) = Case::of(action) else { return };
        // SAFETY: a live view of the class.
        unsafe {
            if let Some((range, text)) = field_of(view).and_then(|field| transformed(&field, case)) {
                put(view, range, &text);
            }
        }
    });
}

extern "C" fn start_speaking(this: *mut AnyObject, _: Sel, _sender: *mut AnyObject) {
    guarded(this, (), |view| {
        // SAFETY: a live view of the class.
        let Some(text) = (unsafe { field_of(view) }).and_then(|field| spoken(&field)) else { return };
        let Some(voice) = voice() else { return };
        let text = NSString::from_str(&text);
        // SAFETY: a live synthesizer, on the main thread.
        unsafe {
            let _: () = msg_send![&*voice, stopSpeaking];
            let _: Bool = msg_send![&*voice, startSpeakingString: &*text];
        }
    });
}

extern "C" fn stop_speaking(this: *mut AnyObject, _: Sel, _sender: *mut AnyObject) {
    guarded(this, (), |_| {
        if let Some(voice) = VOICE.with(|v| v.borrow().clone()) {
            // SAFETY: a live synthesizer, on the main thread.
            unsafe {
                let _: () = msg_send![&*voice, stopSpeaking];
            }
        }
    });
}

/// Whether Edit › Speech is speaking.
fn speaking() -> bool {
    VOICE.with(|v| {
        v.borrow().as_ref().is_some_and(|voice| {
            // SAFETY: a live synthesizer, on the main thread.
            let speaking: Bool = unsafe { msg_send![&**voice, isSpeaking] };
            speaking.as_bool()
        })
    })
}

/// The synthesizer Edit › Speech speaks with, in the system's voice.
fn voice() -> Option<Retained<AnyObject>> {
    VOICE.with(|v| {
        if v.borrow().is_none() {
            let class = AnyClass::get(c"NSSpeechSynthesizer")?;
            // SAFETY: a new synthesizer, in the default voice; retained here.
            let voice: Option<Retained<AnyObject>> = unsafe {
                let voice: *mut AnyObject = msg_send![class, alloc];
                Retained::from_raw(msg_send![voice, initWithVoice: std::ptr::null_mut::<AnyObject>()])
            };
            *v.borrow_mut() = voice;
        }
        v.borrow().clone()
    })
}

/// Whether an item with `action` is enabled over the view, with `field` focused: the services'
/// items where they'd do something, and every other item, as with no `validateMenuItem:`.
pub(crate) fn enabled(action: Option<Sel>, field: Option<&Field>, speaking: bool) -> bool {
    let Some(action) = action else { return true };
    if Case::of(action).is_some() {
        return field.is_some_and(|f| !f.selection.is_empty() || word_at(&f.text, f.selection.start).is_some());
    }
    if action == sel!(startSpeaking:) {
        return field.is_some_and(|f| spoken(f).is_some());
    }
    if action == sel!(stopSpeaking:) {
        return speaking;
    }
    true
}

extern "C" fn validate(this: *mut AnyObject, _: Sel, item: *mut AnyObject) -> Bool {
    guarded(this, Bool::YES, |view| {
        // SAFETY: AppKit passes a live menu item; a live view of the class.
        unsafe {
            let action: Option<Sel> = item.as_ref().and_then(|item| msg_send![item, action]);
            let field = field_of(view);
            Bool::new(enabled(action, field.as_ref(), speaking()))
        }
    })
}

#[cfg(test)]
#[path = "text_services_tests.rs"]
mod tests;
