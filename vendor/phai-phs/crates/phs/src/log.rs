//! A line for every refusal (docs/blueprint.md 6.1, p6), so a site knows when it is attacked:
//!
//!   phs: refused 403 cross-site from 203.0.113.9 /login
//!
//! What it never writes: a query, a form's values, a cookie, a token or a password; only the
//! status, the reason, the address and the path (control characters out, at most 200 bytes).
//! What if a flood refuses thousands a second: at most 20 lines a second are written, and the
//! rest are counted and said in one line the next second ("and 4,812 more"), so the log cannot
//! fill the disk; `phs serve` turns the log over at its size limit as before.

use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const PER_SECOND: u64 = 20;
static SECOND: AtomicU64 = AtomicU64::new(0);
static IN_SECOND: AtomicU64 = AtomicU64::new(0);
static HELD: AtomicU64 = AtomicU64::new(0);

/// The line for a refusal, or `None` when this second's lines are spent.
pub fn line(status: u16, why: &str, ip: Option<IpAddr>, path: &str) -> Option<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut before = String::new();
    if SECOND.swap(now, Ordering::SeqCst) != now {
        IN_SECOND.store(0, Ordering::SeqCst);
        let held = HELD.swap(0, Ordering::SeqCst);
        if held > 0 {
            before = format!("phs: refused and {held} more not written (over {PER_SECOND} a second)\n");
        }
    }
    if IN_SECOND.fetch_add(1, Ordering::SeqCst) >= PER_SECOND {
        HELD.fetch_add(1, Ordering::SeqCst);
        return (!before.is_empty()).then(|| before.trim_end().to_string());
    }
    let mut p: String = path.split('?').next().unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    while p.len() > 200 {
        p.pop();
    }
    let ip = ip.map(|i| i.to_canonical().to_string()).unwrap_or_else(|| "-".into());
    let why: String = why.chars().filter(|c| !c.is_control()).collect();
    Some(format!("{before}phs: refused {status} {why} from {ip} {p}").trim_end().to_string())
}

/// Writes the refusal's line to the site's log (its stderr, which `phs serve` keeps).
pub fn refused(status: u16, why: &str, ip: Option<IpAddr>, path: &str) {
    if let Some(l) = line(status, why, ip, path) {
        eprintln!("{l}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_says_no_secrets_and_a_flood_is_counted() {
        let l = line(403, "cross-site", Some("203.0.113.9".parse().unwrap()), "/login?_csrf=SECRET&pw=x\r\nfake").unwrap();
        assert!(l.ends_with("phs: refused 403 cross-site from 203.0.113.9 /login"), "{l}");
        assert!(!l.contains("SECRET") && !l.contains('\r'));
        let written = (0..10_000).filter_map(|_| line(429, "fast", None, "/")).count();
        assert!(written <= 2 * PER_SECOND as usize, "{written} lines for a flood");
    }
}
