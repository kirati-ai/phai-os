//! Where the tests may stop the program: built with the feature `test-steps` alone, the Nth step kills it on the spot
//! (PHAI_TOOLS_STOP=N), as a power cut there would. In a program people get, nothing is here.

#[cfg(feature = "test-steps")]
pub fn step(what: &str) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static AT: AtomicU32 = AtomicU32::new(0);
    let n = AT.fetch_add(1, Ordering::SeqCst) + 1;
    let stop = std::env::var("PHAI_TOOLS_STOP").ok().and_then(|v| v.parse::<u32>().ok());
    if stop == Some(n) {
        crate::util::say("stopped at step", &format!("{n} {what}"));
        phai_sys::procs::die_now();
    }
    if std::env::var_os("PHAI_TOOLS_STEPS").is_some() {
        crate::util::say("step", &format!("{n} {what}"));
    }
}

#[cfg(not(feature = "test-steps"))]
#[inline(always)]
pub fn step(_: &str) {}
