//! The administrator's password asked again for the big things (docs/security.md 4 ข้อ 10): turning SSH
//! on or adding a key, adding an administrator, erasing or encrypting a disk, restoring over what is
//! there. Asked once, then remembered 15 minutes for the screen's session, and forgotten when the
//! screen locks, the person signs out, or the time is up (the owner, 2026-12-21: "ที่เสนอมา 3 ข้อ").
//! Everyday work (services, settings, programs, ordinary people) asks nothing again.
//!
//! Only phai-display's own session holds it: it lives in this process (root), and no other program can
//! say it was confirmed; phaid hears it only from its root-only socket.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long a password typed again counts.
pub const KEEP: Duration = Duration::from_secs(15 * 60);

static KEPT: Mutex<Option<(String, Instant)>> = Mutex::new(None);

fn kept() -> std::sync::MutexGuard<'static, Option<(String, Instant)>> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// `login` typed their password again less than 15 minutes ago, in this session.
pub fn fresh(login: &str) -> bool {
    fresh_at(login, Instant::now())
}

fn fresh_at(login: &str, now: Instant) -> bool {
    kept().as_ref().is_some_and(|(l, at)| !login.is_empty() && l == login && now.saturating_duration_since(*at) < KEEP)
}

/// `login`'s password was just checked and was right.
pub fn remember(login: &str) {
    *kept() = Some((login.to_string(), Instant::now()));
}

/// The screen locked or the person signed out: asked again next time.
pub fn forget() {
    *kept() = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembered_fifteen_minutes_for_that_person_until_forgotten() {
        forget();
        assert!(!fresh("rung"));
        remember("rung");
        assert!(fresh("rung") && !fresh("somchai") && !fresh(""));
        let at = kept().as_ref().unwrap().1;
        assert!(fresh_at("rung", at + Duration::from_secs(14 * 60 + 59)));
        assert!(!fresh_at("rung", at + KEEP), "15 minutes and it is asked again");
        forget();
        assert!(!fresh("rung"), "locked or signed out: asked again");
    }
}
