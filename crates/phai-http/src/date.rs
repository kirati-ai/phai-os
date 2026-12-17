//! HTTP dates (RFC 9110 5.6.7): IMF-fixdate, `Sun, 06 Nov 1994 08:49:37 GMT`, always UTC.

/// The calendar date of a day counted from 1970-01-01, in the proleptic Gregorian calendar
/// (the 400-year cycle: 146 097 days, years of 365 or 366 days, March counted as the first month
/// so the leap day comes last).
pub fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// IMF-fixdate of seconds since 1970-01-01 00:00:00 UTC.
pub fn imf_fixdate(unix: u64) -> String {
    let mut out = Vec::with_capacity(29);
    push_imf_fixdate(&mut out, unix);
    String::from_utf8(out).unwrap_or_default()
}

/// [`imf_fixdate`] onto the end of `out`, nothing allocated (every answer's Date).
pub fn push_imf_fixdate(out: &mut Vec<u8>, unix: u64) {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    let (y, m, d) = civil_from_days(days);
    let two = |out: &mut Vec<u8>, n: u64| out.extend_from_slice(&[b'0' + (n / 10 % 10) as u8, b'0' + (n % 10) as u8]);
    out.extend_from_slice(DAYS[(days % 7) as usize].as_bytes());
    out.extend_from_slice(b", ");
    two(out, d as u64);
    out.push(b' ');
    out.extend_from_slice(MONTHS[m as usize - 1].as_bytes());
    out.push(b' ');
    // at least four digits, more past the year 9999 (as {:04} did)
    let y = y.max(0) as u64;
    let mut digits = [0u8; 20];
    let (mut at, mut n) = (digits.len(), y);
    while at > digits.len() - 4 || n > 0 {
        at -= 1;
        digits[at] = b'0' + (n % 10) as u8;
        n /= 10;
    }
    out.extend_from_slice(&digits[at..]);
    out.push(b' ');
    two(out, secs / 3600);
    out.push(b':');
    two(out, secs / 60 % 60);
    out.push(b':');
    two(out, secs % 60);
    out.extend_from_slice(b" GMT");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rfc_example() {
        // RFC 9110 5.6.7's own example
        assert_eq!(imf_fixdate(784_111_777), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(imf_fixdate(0), "Thu, 01 Jan 1970 00:00:00 GMT");
    }

    #[test]
    fn leap_days_and_centuries() {
        assert_eq!(imf_fixdate(951_782_400), "Tue, 29 Feb 2000 00:00:00 GMT");
        assert_eq!(imf_fixdate(4_107_542_400), "Mon, 01 Mar 2100 00:00:00 GMT", "2100 is not a leap year");
        assert_eq!(imf_fixdate(1_798_761_599), "Thu, 31 Dec 2026 23:59:59 GMT");
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        // the year 10000 and the last second u64 can hold a date for: no panic, every digit
        assert_eq!(imf_fixdate(253_402_300_800), "Sat, 01 Jan 10000 00:00:00 GMT");
        let _ = imf_fixdate(u64::MAX);
    }
}
