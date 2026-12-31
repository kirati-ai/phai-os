//! The machine's time zone: /etc/localtime as TZif (RFC 8536), its transitions and, past the last
//! one, the POSIX TZ rule in its footer (POSIX.1-2017 8.3, the `M` form tzdata writes). From the
//! spec, no libc: phai-display's clock shows the zone chosen when installing, not always +7.

/// The zone file of the machine.
pub const LOCALTIME: &str = "/etc/localtime";

/// A zone at a moment: seconds east of UTC, whether it is daylight time, and its name then (`+07`, `BST`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Zone {
    pub offset: i32,
    pub daylight: bool,
    pub name: String,
}

/// Seconds east of UTC at `unix` by this TZif file; None if it is not TZif.
pub fn offset_at(tzif: &[u8], unix: i64) -> Option<i32> {
    zone_at(tzif, unix).map(|z| z.offset)
}

/// The zone at `unix` by this TZif file; None if it is not TZif.
pub fn zone_at(tzif: &[u8], unix: i64) -> Option<Zone> {
    if tzif.get(..4)? != b"TZif" {
        return None;
    }
    let version = *tzif.get(4)?;
    let (head, v1) = counts(tzif, 0)?;
    let _ = head;
    // version 2 and later: skip the 32-bit block, read the 64-bit one and the footer
    let (block, wide) = if version >= b'2' {
        let start = 44 + v1.len(4);
        (start, true)
    } else {
        (0, false)
    };
    let (_, c) = counts(tzif, block)?;
    let tw = if wide { 8 } else { 4 };
    let mut at = block + 44;
    let times = tzif.get(at..at + c.timecnt * tw)?;
    at += c.timecnt * tw;
    let idx = tzif.get(at..at + c.timecnt)?;
    at += c.timecnt;
    let types = tzif.get(at..at + c.typecnt * 6)?;
    let names = tzif.get(at + c.typecnt * 6..at + c.typecnt * 6 + c.charcnt)?;
    let utoff = |i: usize| -> Option<Zone> {
        let t = types.get(i * 6..i * 6 + 6)?;
        let name = names.get(t[5] as usize..)?.split(|b| *b == 0).next()?;
        Some(Zone { offset: i32::from_be_bytes([t[0], t[1], t[2], t[3]]), daylight: t[4] != 0, name: String::from_utf8_lossy(name).into_owned() })
    };
    let time = |i: usize| -> i64 {
        if wide {
            i64::from_be_bytes(times[i * 8..i * 8 + 8].try_into().unwrap())
        } else {
            i32::from_be_bytes(times[i * 4..i * 4 + 4].try_into().unwrap()) as i64
        }
    };
    if c.typecnt == 0 {
        return None;
    }
    // the last transition at or before `unix` (they are in order)
    let (mut lo, mut hi) = (0, c.timecnt);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if time(mid) <= unix {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    let n = lo;
    if n == 0 {
        // before the first: the first type that is not daylight time, else type 0 (RFC 8536 3.2)
        let std = (0..c.typecnt).find(|&i| types.get(i * 6 + 4) == Some(&0)).unwrap_or(0);
        return utoff(std);
    }
    if n == c.timecnt && wide {
        // past the last transition: the footer's rule, when there is one
        let footer = tzif.get(at + c.len_rest()..)?;
        if let Some(rule) = footer.strip_prefix(b"\n").and_then(|f| f.split(|b| *b == b'\n').next()) {
            if let Some(o) = std::str::from_utf8(rule).ok().and_then(|r| posix_zone(r, unix)) {
                return Some(o);
            }
        }
    }
    utoff(*idx.get(n - 1)? as usize)
}

struct Counts {
    isutcnt: usize,
    isstdcnt: usize,
    leapcnt: usize,
    timecnt: usize,
    typecnt: usize,
    charcnt: usize,
}

impl Counts {
    /// The data block's length, its times `tw` bytes wide.
    fn len(&self, tw: usize) -> usize {
        self.timecnt * tw + self.timecnt + self.typecnt * 6 + self.charcnt + self.leapcnt * (tw + 4) + self.isstdcnt + self.isutcnt
    }

    /// After the 64-bit block's local time types: designations, leap seconds, indicators.
    fn len_rest(&self) -> usize {
        self.typecnt * 6 + self.charcnt + self.leapcnt * 12 + self.isstdcnt + self.isutcnt
    }
}

/// The header at `at` (RFC 8536 3.1): six counts.
fn counts(b: &[u8], at: usize) -> Option<((), Counts)> {
    if b.get(at..at + 4)? != b"TZif" {
        return None;
    }
    let n = |k: usize| -> Option<usize> { Some(u32::from_be_bytes(b.get(at + 20 + k * 4..at + 24 + k * 4)?.try_into().ok()?) as usize) };
    let c = Counts { isutcnt: n(0)?, isstdcnt: n(1)?, leapcnt: n(2)?, timecnt: n(3)?, typecnt: n(4)?, charcnt: n(5)? };
    // a file is small: counts past these are not TZif (and must not make huge reads)
    if c.timecnt > 100_000 || c.typecnt > 256 || c.charcnt > 4096 || c.leapcnt > 10_000 || c.isstdcnt > 256 || c.isutcnt > 256 {
        return None;
    }
    Some(((), c))
}

/// Seconds east of UTC at `unix` by a POSIX TZ rule such as `GMT0BST,M3.5.0/1,M10.5.0`,
/// `JST-9` or `<+07>-7`; None if it cannot be read.
pub fn posix_offset(rule: &str, unix: i64) -> Option<i32> {
    posix_zone(rule, unix).map(|z| z.offset)
}

/// The zone at `unix` by a POSIX TZ rule, its name with it.
pub fn posix_zone(rule: &str, unix: i64) -> Option<Zone> {
    let mut p = Parser { s: rule.as_bytes(), at: 0 };
    let std_name = p.name()?;
    let std = -p.offset()?;
    let zone = |offset: i32, daylight: bool, name: &str| Some(Zone { offset, daylight, name: name.to_string() });
    if p.done() {
        return zone(std, false, &std_name);
    }
    let dst_name = p.name()?;
    let dst = if p.peek() == Some(b',') || p.done() { std + 3600 } else { -p.offset()? };
    if p.done() {
        // a daylight name and no days for it: POSIX leaves them free, and everybody takes the United States' of today
        return posix_zone(&format!("{rule},M3.2.0,M11.1.0"), unix);
    }
    p.eat(b',')?;
    let (start, start_at) = p.date()?;
    p.eat(b',')?;
    let (end, end_at) = p.date()?;
    // the year of `unix` in standard time; the start in standard time, the end in daylight time
    let year = year_of(unix + std as i64);
    let on = |y: i64| -> Option<(i64, i64)> { Some((start.at(y)? + start_at - std as i64, end.at(y)? + end_at - dst as i64)) };
    let (a, b) = on(year)?;
    let in_dst = if a < b { unix >= a && unix < b } else { !(unix >= b && unix < a) };
    if in_dst {
        zone(dst, true, &dst_name)
    } else {
        zone(std, false, &std_name)
    }
}

/// A rule's day: Mm.w.d (month, week 1-5 where 5 is the last, weekday 0 Sunday), Jn (1-365, no
/// 29 February) or n (0-365).
enum Day {
    M(i64, i64, i64),
    J(i64),
    N(i64),
}

impl Day {
    /// The day's midnight, UTC-counted, in `year`.
    fn at(&self, year: i64) -> Option<i64> {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let day = match *self {
            Day::M(m, w, d) => {
                let first = days_from_civil(year, m, 1);
                let wd = (first + 4).rem_euclid(7);
                let mut day = first + (d - wd).rem_euclid(7) + (w - 1) * 7;
                let next = if m == 12 { days_from_civil(year + 1, 1, 1) } else { days_from_civil(year, m + 1, 1) };
                while day >= next {
                    day -= 7;
                }
                day
            }
            Day::J(n) => days_from_civil(year, 1, 1) + n - 1 + if leap && n >= 60 { 1 } else { 0 },
            Day::N(n) => days_from_civil(year, 1, 1) + n,
        };
        Some(day * 86400)
    }
}

struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.at).copied()
    }

    fn done(&self) -> bool {
        self.at >= self.s.len()
    }

    fn eat(&mut self, c: u8) -> Option<()> {
        (self.peek()? == c).then(|| self.at += 1)
    }

    /// A zone's abbreviation: letters, or anything in <...>.
    fn name(&mut self) -> Option<String> {
        let from = self.at;
        if self.peek()? == b'<' {
            let end = self.s[self.at..].iter().position(|c| *c == b'>')?;
            self.at += end + 1;
            return Some(String::from_utf8_lossy(&self.s[from + 1..from + end]).into_owned());
        } else {
            let n = self.s[self.at..].iter().take_while(|c| c.is_ascii_alphabetic()).count();
            if n < 3 {
                return None;
            }
            self.at += n;
        }
        Some(String::from_utf8_lossy(&self.s[from..self.at]).into_owned())
    }

    fn number(&mut self) -> Option<i64> {
        let n = self.s[self.at..].iter().take_while(|c| c.is_ascii_digit()).count();
        if n == 0 || n > 6 {
            return None;
        }
        let v = std::str::from_utf8(&self.s[self.at..self.at + n]).ok()?.parse().ok()?;
        self.at += n;
        Some(v)
    }

    /// [+-]hh[:mm[:ss]], in seconds (west of UTC positive, as POSIX writes it).
    fn offset(&mut self) -> Option<i32> {
        let sign = match self.peek()? {
            b'-' => {
                self.at += 1;
                -1
            }
            b'+' => {
                self.at += 1;
                1
            }
            _ => 1,
        };
        let mut secs = self.number()? * 3600;
        for unit in [60, 1] {
            if self.peek() == Some(b':') {
                self.at += 1;
                secs += self.number()? * unit;
            }
        }
        if secs > 167 * 3600 {
            return None;
        }
        Some(sign * secs as i32)
    }

    /// A rule's date and its time of day (default 02:00; may be negative or past 24h).
    fn date(&mut self) -> Option<(Day, i64)> {
        let day = match self.peek()? {
            b'M' => {
                self.at += 1;
                let m = self.number()?;
                self.eat(b'.')?;
                let w = self.number()?;
                self.eat(b'.')?;
                let d = self.number()?;
                if !(1..=12).contains(&m) || !(1..=5).contains(&w) || d > 6 {
                    return None;
                }
                Day::M(m, w, d)
            }
            b'J' => {
                self.at += 1;
                Day::J(self.number()?.clamp(1, 365))
            }
            _ => Day::N(self.number()?.min(365)),
        };
        let time = if self.peek() == Some(b'/') {
            self.at += 1;
            self.offset()? as i64
        } else {
            7200
        };
        Some((day, time))
    }
}

/// The calendar date of a day counted from 1970-01-01, in the proleptic Gregorian calendar
/// (the 400-year cycle: 146 097 days, March counted as the first month so the leap day comes
/// last; lifted from phai-http's date.rs, the inverse of `days_from_civil`).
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

/// Days since 1970-01-01 of a civil date (H. Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn year_of(unix: i64) -> i64 {
    let days = unix.div_euclid(86400);
    let mut y = 1970 + days.div_euclid(366);
    while days_from_civil(y + 1, 1, 1) <= days {
        y += 1;
    }
    y
}

/// This machine's offset at `unix`, from /etc/localtime; +7 (Thailand) when it cannot be read.
pub fn local_offset(unix: i64) -> i32 {
    std::fs::read(LOCALTIME).ok().and_then(|b| offset_at(&b, unix)).unwrap_or(7 * 3600)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against Alpine's own tzdata files and what its `date` said for each zone and time
    /// (tests/tz/expected.txt, from the installed Phai Desktop, 2026-12-08).
    #[test]
    fn zones_agree_with_date() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tz");
        let expected = std::fs::read_to_string(dir.join("expected.txt")).unwrap();
        let mut n = 0;
        for l in expected.lines() {
            let v: Vec<&str> = l.split(' ').collect();
            let file = std::fs::read(dir.join(v[0].replace('/', "_"))).unwrap();
            let t: i64 = v[1].parse().unwrap();
            let z = v[2];
            let want = (if &z[..1] == "-" { -1 } else { 1 }) * (z[1..3].parse::<i32>().unwrap() * 3600 + z[3..5].parse::<i32>().unwrap() * 60);
            assert_eq!(offset_at(&file, t), Some(want), "{l}");
            n += 1;
        }
        assert_eq!(n, 48);
    }

    #[test]
    fn posix_rules() {
        // London 2024: summer from 31 March 01:00 UTC to 27 October 01:00 UTC
        let uk = "GMT0BST,M3.5.0/1,M10.5.0";
        assert_eq!(posix_offset(uk, 1711846799), Some(0));
        assert_eq!(posix_offset(uk, 1711846800), Some(3600));
        assert_eq!(posix_offset(uk, 1729990799), Some(3600));
        assert_eq!(posix_offset(uk, 1729990800), Some(0));
        // the southern half: Sydney's summer spans the new year
        let syd = "AEST-10AEDT,M10.1.0,M4.1.0/3";
        assert_eq!(posix_offset(syd, 1735689600), Some(11 * 3600), "1 January 2025");
        assert_eq!(posix_offset(syd, 1751328000), Some(10 * 3600), "1 July 2025");
        // no days said: the United States' of today
        assert_eq!((posix_offset("EST5EDT", 1690000000), posix_offset("EST5EDT", 1700000000)), (Some(-4 * 3600), Some(-5 * 3600)));
        assert_eq!(posix_offset("JST-9", 0), Some(9 * 3600));
        assert_eq!(posix_offset("<+07>-7", 0), Some(7 * 3600));
        assert_eq!(posix_offset("<+0530>-5:30", 0), Some(5 * 3600 + 1800));
        for bad in ["", "X", "GMT", "GMT0BST,M13.1.0,M1.1.0", "ABC-999"] {
            assert_eq!(posix_offset(bad, 0), None, "{bad:?}");
        }
    }

    #[test]
    fn a_zone_has_its_name() {
        let z = |t: i64| posix_zone("GMT0BST,M3.5.0/1,M10.5.0", t).unwrap();
        assert_eq!((z(1711846799).name.as_str(), z(1711846799).daylight), ("GMT", false));
        assert_eq!((z(1711846800).name.as_str(), z(1711846800).daylight), ("BST", true));
        assert_eq!(posix_zone("<+07>-7", 0).unwrap(), Zone { offset: 25200, daylight: false, name: "+07".into() });
        let ny = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tz/America_New_York")).unwrap();
        assert_eq!(zone_at(&ny, 1_700_000_000).unwrap(), Zone { offset: -18000, daylight: false, name: "EST".into() });
        assert_eq!(zone_at(&ny, 1_720_000_000).unwrap(), Zone { offset: -14400, daylight: true, name: "EDT".into() });
    }

    #[test]
    fn what_is_not_tzif_is_refused() {
        assert_eq!(offset_at(b"", 0), None);
        assert_eq!(offset_at(b"TZif2", 0), None);
        let mut huge = b"TZif2".to_vec();
        huge.resize(44, 0);
        huge[32..36].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(offset_at(&huge, 0), None, "counts past any real file");
        // every file cut short at every length: never a panic
        let ny = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tz/America_New_York")).unwrap();
        for k in 0..ny.len() {
            let _ = offset_at(&ny[..k], 1_800_000_000);
        }
    }
}
