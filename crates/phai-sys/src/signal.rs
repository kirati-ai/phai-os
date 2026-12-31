//! SIGTERM and SIGINT as a flag: the program finishes what it is doing and ends, as when told by
//! its stop file (Fable's review F-21: under OpenRC or a plain `kill` a site ended mid-answer, or
//! was left running after phs). The handler only stores to an atomic, which is safe in a signal.

use std::sync::atomic::{AtomicBool, Ordering};

static ASKED: AtomicBool = AtomicBool::new(false);

/// Whether SIGTERM or SIGINT has come since [`catch_term`].
pub fn term_asked() -> bool {
    ASKED.load(Ordering::SeqCst)
}

/// From now on SIGTERM and SIGINT set [`term_asked`] instead of ending the program. On systems
/// other than Linux it does nothing (the stop file still works there).
pub fn catch_term() {
    #[cfg(target_os = "linux")]
    linux::catch();
}

#[cfg(target_os = "linux")]
pub(crate) mod linux {
    use super::ASKED;
    use std::os::raw::c_int;
    use std::sync::atomic::Ordering;

    const SIGINT: c_int = 2;
    const SIGTERM: c_int = 15;

    extern "C" {
        pub fn signal(sig: c_int, handler: usize) -> usize;
    }

    extern "C" fn asked(_: c_int) {
        ASKED.store(true, Ordering::SeqCst);
    }

    pub fn catch() {
        // SAFETY: `signal` from the C library with a handler that only stores to an atomic
        // (async-signal-safe); glibc and musl both keep the handler after it runs (BSD semantics)
        unsafe {
            signal(SIGTERM, asked as *const () as usize);
            signal(SIGINT, asked as *const () as usize);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn a_term_sets_the_flag() {
        extern "C" {
            fn raise(sig: std::os::raw::c_int) -> std::os::raw::c_int;
        }
        super::catch_term();
        assert!(!super::term_asked());
        // SAFETY: raises SIGTERM in this process, which the handler above turns into the flag
        unsafe { raise(15) };
        assert!(super::term_asked());
    }
}
