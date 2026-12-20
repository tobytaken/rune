use super::*;
use crate::platform::macos::test_pasteboard;
use objc2::runtime::ClassBuilder;
use std::cell::RefCell;

fn field(text: &str, selection: Range<usize>) -> Field {
    Field { text: text.encode_utf16().collect(), selection }
}

#[test]
fn services_get_a_selection_and_give_plain_text_to_a_field() {
    let selected = field("hello world", 0..5);
    let caret = field("hello world", 5..5);
    assert!(requests(Kind::Text, Kind::None, Some(&selected)), "the selection goes to a service");
    assert!(!requests(Kind::Text, Kind::None, Some(&caret)), "nothing selected, nothing to send");
    assert!(requests(Kind::None, Kind::Text, Some(&caret)), "a field takes a service's text");
    assert!(requests(Kind::Text, Kind::Text, Some(&selected)), "Writing Tools reads and replaces");
    assert!(!requests(Kind::Text, Kind::Text, Some(&caret)));
    assert!(!requests(Kind::None, Kind::Text, None), "no field focused, or a secure one");
    assert!(!requests(Kind::Other, Kind::None, Some(&selected)), "plain text only");
    assert!(!requests(Kind::None, Kind::Other, Some(&selected)));
    assert!(!requests(Kind::None, Kind::None, Some(&selected)));
}

#[test]
fn transformations_change_the_selection_or_the_word_at_the_caret() {
    let selected = field("make this loud", 5..9);
    assert_eq!(transformed(&selected, Case::Upper), Some((5..9, "THIS".to_owned())));
    assert_eq!(transformed(&field("ÉCOLE ou", 0..5), Case::Lower), Some((0..5, "école".to_owned())));
    assert_eq!(transformed(&field("the quick FOX", 0..13), Case::Capitalized), Some((0..13, "The Quick Fox".to_owned())));
    // No selection: the word the caret is in, or ends.
    assert_eq!(transformed(&field("one two three", 5..5), Case::Upper), Some((4..7, "TWO".to_owned())));
    assert_eq!(transformed(&field("one two", 7..7), Case::Capitalized), Some((4..7, "Two".to_owned())));
    assert_eq!(transformed(&field("one two", 3..3), Case::Upper), Some((0..3, "ONE".to_owned())), "the word it ends, not the space after");
    // Nothing to change.
    assert_eq!(transformed(&field("ONE", 0..3), Case::Upper), None);
    assert_eq!(transformed(&field("  ", 1..1), Case::Upper), None);
    assert_eq!(transformed(&field("", 0..0), Case::Lower), None);
    // UTF-16 units, past a character outside the BMP.
    assert_eq!(transformed(&field("😀 ab", 3..5), Case::Upper), Some((3..5, "AB".to_owned())));
}

#[test]
fn speech_reads_the_selection_or_else_the_whole_field() {
    assert_eq!(spoken(&field("read this aloud", 5..9)).as_deref(), Some("this"));
    assert_eq!(spoken(&field("read this aloud", 2..2)).as_deref(), Some("read this aloud"));
    assert_eq!(spoken(&field("   ", 0..0)), None);
}

#[test]
fn items_are_enabled_where_they_would_do_something() {
    let caret = field("word", 2..2);
    let blank = field("", 0..0);
    assert!(enabled(Some(sel!(uppercaseWord:)), Some(&caret), false));
    assert!(!enabled(Some(sel!(uppercaseWord:)), Some(&blank), false));
    assert!(!enabled(Some(sel!(capitalizeWord:)), None, false));
    assert!(enabled(Some(sel!(startSpeaking:)), Some(&caret), false));
    assert!(!enabled(Some(sel!(startSpeaking:)), None, false));
    assert!(enabled(Some(sel!(stopSpeaking:)), None, true));
    assert!(!enabled(Some(sel!(stopSpeaking:)), Some(&caret), false));
    assert!(enabled(Some(sel!(copy:)), None, false), "another item is as it was");
    assert!(enabled(None, None, false));
}

thread_local! {
    /// The stub view's field, and the insertions it was given: (text, replacement range).
    static STUB: RefCell<(Option<Field>, Vec<(String, Range<usize>)>)> = const { RefCell::new((None, Vec::new())) };
}

extern "C" fn stub_selected(_: *mut AnyObject, _: Sel) -> NSRange {
    STUB.with(|s| match &s.borrow().0 {
        Some(f) => NSRange::new(f.selection.start, f.selection.len()),
        None => NSRange::new(objc2_foundation::NSNotFound as usize, 0),
    })
}

extern "C" fn stub_substring(_: *mut AnyObject, _: Sel, range: NSRange, _: *mut NSRange) -> *mut AnyObject {
    let Some(text) = STUB.with(|s| s.borrow().0.as_ref().map(|f| f.text.clone())) else { return std::ptr::null_mut() };
    let end = range.location.saturating_add(range.length).min(text.len());
    let part = String::from_utf16_lossy(&text[range.location.min(end)..end]);
    let part = NSString::from_str(&part);
    // SAFETY: a new attributed string, autoreleased as the method returns it.
    unsafe {
        let string: *mut AnyObject = msg_send![objc2::class!(NSAttributedString), alloc];
        let string: *mut AnyObject = msg_send![string, initWithString: &*part];
        Retained::autorelease_return(Retained::from_raw(string).expect("a string"))
    }
}

extern "C" fn stub_insert(_: *mut AnyObject, _: Sel, text: *mut AnyObject, range: NSRange) {
    // SAFETY: an NSString, as `put` sends.
    let text = unsafe { (*(text as *const NSString)).to_string() };
    STUB.with(|s| s.borrow_mut().1.push((text, range.location..range.location + range.length)));
}

/// A view class answering the text input client methods the services read, recording insertions,
/// with the services added.
fn stub_class() -> &'static AnyClass {
    if let Some(class) = AnyClass::get(c"RuneTextServicesStubView") {
        return class;
    }
    let mut builder = ClassBuilder::new(c"RuneTextServicesStubView", objc2::class!(NSView)).expect("a new class");
    // SAFETY: each function has the signature of the method it's added as.
    unsafe {
        builder.add_method(sel!(selectedRange), stub_selected as extern "C" fn(_, _) -> _);
        builder.add_method(sel!(attributedSubstringForProposedRange:actualRange:), stub_substring as extern "C" fn(_, _, _, _) -> _);
        builder.add_method(sel!(insertText:replacementRange:), stub_insert as extern "C" fn(_, _, _, _));
    }
    let class = builder.register();
    add_to(class);
    add_to(class);
    class
}

#[test]
fn the_view_hands_services_its_selection_and_puts_their_text_in_its_place() {
    let Some(pasteboard) = test_pasteboard::unique() else { return };
    // SAFETY: AppKit objects made and asked here, alive throughout, on the test's thread.
    unsafe {
        let view: Retained<AnyObject> = msg_send![stub_class(), new];
        STUB.with(|s| *s.borrow_mut() = (Some(field("fix this sentense", 4..17)), Vec::new()));
        let text = NSPasteboardTypeString as *const AnyObject as *mut AnyObject;
        let none = std::ptr::null_mut::<AnyObject>();
        let requestor: *mut AnyObject = msg_send![&*view, validRequestorForSendType: text, returnType: text];
        assert!(std::ptr::eq(requestor, &*view), "Writing Tools reads and replaces the selection");

        let written: Bool = msg_send![&*view, writeSelectionToPasteboard: &**pasteboard, types: none];
        assert!(written.as_bool());
        assert_eq!(pasteboard.stringForType(&*(NSPasteboardTypeString as *const AnyObject as *const NSString)).map(|s| s.to_string()).as_deref(), Some("this sentense"));

        let _: isize = msg_send![&**pasteboard, clearContents];
        let fixed = NSString::from_str("this sentence");
        let _: Bool = msg_send![&**pasteboard, setString: &*fixed, forType: NSPasteboardTypeString];
        let read: Bool = msg_send![&*view, readSelectionFromPasteboard: &**pasteboard];
        assert!(read.as_bool());
        assert_eq!(STUB.with(|s| s.borrow().1.clone()), [("this sentence".to_owned(), 4..17)], "in the selection's place");

        // Transformations, by the same way in.
        STUB.with(|s| *s.borrow_mut() = (Some(field("shout it", 1..1)), Vec::new()));
        let _: () = msg_send![&*view, uppercaseWord: none];
        assert_eq!(STUB.with(|s| s.borrow().1.clone()), [("SHOUT".to_owned(), 0..5)]);

        // No field focused (or a secure one): nothing to hand, and the next responder is asked.
        STUB.with(|s| *s.borrow_mut() = (None, Vec::new()));
        let requestor: *mut AnyObject = msg_send![&*view, validRequestorForSendType: none, returnType: text];
        assert!(requestor.is_null());
        let written: Bool = msg_send![&*view, writeSelectionToPasteboard: &**pasteboard, types: none];
        assert!(!written.as_bool());
        let _: () = msg_send![&*view, capitalizeWord: none];
        assert!(STUB.with(|s| s.borrow().1.is_empty()));
    }
}
