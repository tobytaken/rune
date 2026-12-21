use super::catch_unwind;

#[test]
fn a_value_comes_through_and_a_panic_is_its_payload() {
    assert_eq!(catch_unwind(|| 7).unwrap(), 7);
    let payload = catch_unwind(|| panic!("boom")).unwrap_err();
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"boom"));
}

#[cfg(target_os = "macos")]
mod objc {
    use std::cell::Cell;
    use std::ptr::NonNull;
    use std::rc::Rc;

    use objc2_foundation::{NSArray, NSString};

    use super::super::{ObjcException, catch_exception, catch_unwind, contained, contained_monitor};

    /// Asks an empty array for its first item, which Foundation throws an `NSRangeException` at.
    fn throw() {
        NSArray::<NSString>::new().objectAtIndex(0);
    }

    #[test]
    fn an_exception_is_an_error_with_its_name_and_reason() {
        let caught = catch_exception(throw).unwrap_err().to_string();
        assert!(caught.starts_with("NSRangeException: ") && caught.contains("objectAtIndex:"), "{caught}");
        let payload = catch_unwind(throw).unwrap_err();
        assert!(payload.is::<ObjcException>());
    }

    #[test]
    fn an_exception_drops_what_the_frames_it_passes_hold() {
        let held = Rc::new(());
        let keep = std::panic::AssertUnwindSafe(held.clone());
        assert!(catch_unwind(move || { let _keep = keep; throw(); }).is_err());
        assert_eq!(Rc::strong_count(&held), 1);
    }

    #[test]
    fn a_panic_goes_through_catch_exception() {
        let payload = std::panic::catch_unwind(|| catch_exception(|| panic!("boom"))).unwrap_err();
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"boom"));
    }

    #[test]
    fn an_exception_ends_a_blocks_body_alone_and_a_monitors_event_goes_on() {
        let seen = Cell::new(0);
        let body = contained(|n: u32| { seen.set(n); if n == 1 { throw(); } });
        body(1);
        body(2);
        assert_eq!(seen.get(), 2);
        let mut event = 5u32;
        let event = NonNull::from(&mut event);
        let swallows = contained_monitor(|_: NonNull<u32>| std::ptr::null_mut());
        assert!(swallows(event).is_null());
        let throws = contained_monitor(|_: NonNull<u32>| { throw(); std::ptr::null_mut() });
        assert_eq!(throws(event), event.as_ptr());
    }
}
