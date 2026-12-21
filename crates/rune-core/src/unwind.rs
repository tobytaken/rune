//! Catching what unwinds out of app code and platform callbacks: a panic and, on macOS, an
//! Objective-C exception.
//!
//! AppKit, WebKit and Foundation throw an `NSException` where they're misused, and Rust can't
//! catch one: the process aborts ("Rust cannot catch foreign exceptions") as it reaches
//! `std::panic::catch_unwind` or the end of an `extern "C"` function. So where macOS calls Rune,
//! Rune catches with [`catch_unwind`] of this module instead of the standard library's, or, in a
//! block with no other catch, with `contained`. Each says the exception's name, its reason and
//! the calls that threw it on stderr.

use std::panic::UnwindSafe;

/// `std::panic::catch_unwind`, which on macOS catches an Objective-C exception too: it is
/// logged, and the error is an [`ObjcException`].
#[cfg(target_os = "macos")]
pub fn catch_unwind<F: FnOnce() -> R + UnwindSafe, R>(f: F) -> std::thread::Result<R> {
    match std::panic::catch_unwind(|| catch_exception(f)) {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(exception)) => Err(Box::new(exception)),
        Err(payload) => Err(payload),
    }
}

/// `std::panic::catch_unwind`, which on macOS catches an Objective-C exception too.
#[cfg(not(target_os = "macos"))]
pub fn catch_unwind<F: FnOnce() -> R + UnwindSafe, R>(f: F) -> std::thread::Result<R> {
    std::panic::catch_unwind(f)
}

#[cfg(target_os = "macos")]
pub use objc::{ObjcException, catch_exception, contained, contained_monitor};

#[cfg(target_os = "macos")]
mod objc {
    use std::panic::{AssertUnwindSafe, UnwindSafe};
    use std::ptr::NonNull;

    use objc2::exception::Exception;
    use objc2::rc::Retained;
    use objc2_foundation::NSException;

    /// How many of the calls that led to an exception are logged.
    const CALLS: usize = 16;

    /// A caught Objective-C exception's name and reason.
    #[derive(Debug)]
    pub struct ObjcException(String);

    impl std::fmt::Display for ObjcException {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }

    impl std::error::Error for ObjcException {}

    /// What `f` returns, or the Objective-C exception that ended it, which is logged. A panic
    /// goes on through.
    pub fn catch_exception<F: FnOnce() -> R + UnwindSafe, R>(f: F) -> Result<R, ObjcException> {
        objc2::exception::catch(f).map_err(logged)
    }

    /// `f` as a block's body, which an Objective-C exception ends alone.
    pub fn contained<A>(f: impl Fn(A)) -> impl Fn(A) {
        move |a| { catch_exception(AssertUnwindSafe(|| f(a))).ok(); }
    }

    /// `f` as a local event monitor's body, which an Objective-C exception ends alone: the event
    /// then goes on as if unwatched.
    pub fn contained_monitor<E>(f: impl Fn(NonNull<E>) -> *mut E) -> impl Fn(NonNull<E>) -> *mut E {
        move |event| catch_exception(AssertUnwindSafe(|| f(event))).unwrap_or(event.as_ptr())
    }

    /// Logs `exception`: its name and reason, then the calls that threw it, each on a line.
    #[cold]
    #[inline(never)]
    fn logged(exception: Option<Retained<Exception>>) -> ObjcException {
        let (said, calls) = match exception.map(NSException::from_exception) {
            Some(Ok(exception)) => {
                let reason = exception.reason().map_or_else(|| "no reason given".into(), |r| r.to_string());
                let calls = exception.callStackSymbols();
                let calls: String = calls.iter().take(CALLS).map(|call| format!("\nrune:     {call}")).collect();
                (format!("{}: {reason}", exception.name()), calls)
            }
            Some(Err(other)) => (format!("{other:?}"), String::new()),
            None => ("nil".into(), String::new()),
        };
        eprintln!("rune: caught an Objective-C exception: {said}{calls}");
        ObjcException(said)
    }
}

#[cfg(test)]
#[path = "unwind_tests.rs"]
mod tests;
