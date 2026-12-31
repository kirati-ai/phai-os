//! A clock that is wrong makes every right code wrong, and new machines often have one: seven hours off where Windows was,
//! or years back when the battery is dead. Two codes one after the other say what time the phone has, so the machine
//! can say how far off it is (docs/phai-security-draft.md, ห0). Nobody is let in by this: it only finds the time.

use phai_crypto::otp::{hotp, step, DIGITS, STEP};

/// Steps between the first code typed and the second: the next one, or up to two minutes on.
const LATER: u64 = 4;
/// A day and two hours each way: every time zone, and a day wrong.
const NEAR: u64 = 26 * 3600 / STEP;
/// How far a clock that is years off is looked for: from `since` this long.
const YEARS: u64 = 6 * 366 * 86400 / STEP;

fn number(typed: &str) -> Option<u32> {
    let d: String = typed.chars().filter(|c| !matches!(c, ' ' | '-' | '\u{a0}')).collect();
    (d.len() == DIGITS as usize && d.bytes().all(|b| b.is_ascii_digit())).then(|| d.parse().ok())?
}

/// The step the phone was at when `second` was typed, looking at each of `steps`; None when none fits, or more than one.
fn only(secret: &[u8], first: u32, second: u32, steps: std::ops::Range<u64>) -> Option<u64> {
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(16) as u64;
    let each = (steps.end.saturating_sub(steps.start)).div_ceil(threads).max(1);
    let look = |from: u64, to: u64| -> Vec<u64> {
        (from..to).filter(|s| hotp(secret, *s, DIGITS) == first).filter_map(|s| (s + 1..=s + LATER).find(|t| hotp(secret, *t, DIGITS) == second)).collect()
    };
    let found: Vec<u64> = std::thread::scope(|sc| {
        let look = &look;
        let parts: Vec<_> = (0..threads)
            .map(|t| (steps.start + t * each, (steps.start + (t + 1) * each).min(steps.end)))
            .filter(|(a, b)| a < b)
            .map(|(a, b)| sc.spawn(move || look(a, b)))
            .collect();
        parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
    });
    match found[..] {
        [one] => Some(one),
        _ => None,
    }
}

/// How many seconds the machine's clock (`now`) must be moved for the phone's codes to be right: `first` was refused, then
/// `second`, a later one, too. Within a day of now, then, for a clock that has lost its years, from `since` (a time
/// surely past: when this program was made). None: these codes are of no time looked at, so the codes are wrong,
/// not the clock.
pub fn off(secret: &[u8], first: &str, second: &str, now: u64, since: u64) -> Option<i64> {
    let (a, b) = (number(first)?, number(second)?);
    if a == b || secret.is_empty() {
        return None;
    }
    let here = step(now);
    let at = only(secret, a, b, here.saturating_sub(NEAR)..here + NEAR).or_else(|| {
        let from = step(since);
        // a clock that already reads a likely time is not looked for years away
        let lost = here < from || here > from + YEARS;
        lost.then(|| only(secret, a, b, from..from + YEARS)).flatten()
    })?;
    // the middle of the phone's step
    Some((at * STEP + STEP / 2) as i64 - now as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_crypto::otp::totp;

    #[test]
    fn the_clock_found_by_two_codes() {
        let k = b"12345678901234567890";
        let real = 1_798_700_000u64;
        let codes = |t: u64| (totp(k, t), totp(k, t + 30));
        // Thailand's seven hours, either way, and a day
        for wrong in [7 * 3600, -7 * 3600, 86_400, 600] {
            let (a, b) = codes(real);
            let now = (real as i64 + wrong) as u64;
            let d = off(k, &a, &b, now, real - 86_400).unwrap();
            assert!((d + wrong - 30).abs() <= 30, "{wrong}: {d}");
        }
        // two codes of no time near: the codes are wrong
        assert_eq!(off(k, "000000", "111111", real, real - 86_400), None);
        // the same code twice, letters, too short
        let a = totp(k, real);
        for (x, y) in [(a.as_str(), a.as_str()), ("abcdef", "123456"), ("12345", "123456")] {
            assert_eq!(off(k, x, y, real, 0), None);
        }
    }

    /// A dead battery: the clock says 2020. Two weeks past the program's making here, so the test is short; the years
    /// after it are the same loop (its time measured in docs/results/phai-second-2026-12-31.md).
    #[test]
    #[ignore = "looks through six years: seconds in a debug build"]
    fn a_clock_that_lost_its_years() {
        let k = b"12345678901234567890";
        let since = 1_798_000_000u64;
        let real = since + 14 * 86_400;
        let d = off(k, &totp(k, real), &totp(k, real + 30), 1_577_836_800, since).unwrap();
        assert!((1_577_836_800 + d - real as i64 - 30).abs() <= 30);
    }
}
