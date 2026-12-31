//! Times: the calendar both ways, the machine's zone or `TZ`'s, strftime(3)'s form written out, and the dates people type.

use phai_sys::tz::{civil_from_days, days_from_civil, posix_zone, zone_at, Zone};

pub const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
pub const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Seconds since 1970 and the nanoseconds after them, now.
pub fn now() -> (i64, u32) {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(e) => (-(e.duration().as_secs() as i64), 0),
    }
}

/// Where the clock on the wall is taken from.
pub enum Clock {
    Utc,
    Rule(String),
    File(Vec<u8>),
}

impl Clock {
    /// `TZ` as POSIX has it (a rule, or a zone's name), without it /etc/localtime, without that UTC.
    pub fn here() -> Clock {
        let file = |p: &str| match std::fs::read(p) {
            Ok(b) if zone_at(&b, 0).is_some() => Clock::File(b),
            _ => Clock::Utc,
        };
        let Some(tz) = std::env::var_os("TZ") else { return file(phai_sys::tz::LOCALTIME) };
        let tz = tz.to_string_lossy().into_owned();
        let name = tz.strip_prefix(':').unwrap_or(&tz);
        if name.is_empty() {
            return Clock::Utc;
        }
        if !tz.starts_with(':') && posix_zone(&tz, 0).is_some() {
            return Clock::Rule(tz);
        }
        if name.starts_with('/') {
            return file(name);
        }
        if name.split('/').any(|p| p == "..") {
            return Clock::Utc;
        }
        file(&format!("/usr/share/zoneinfo/{name}"))
    }

    pub fn zone(&self, unix: i64) -> Zone {
        match self {
            Clock::Utc => None,
            Clock::Rule(r) => posix_zone(r, unix),
            Clock::File(f) => zone_at(f, unix),
        }
        .unwrap_or(Zone { offset: 0, daylight: false, name: "UTC".into() })
    }

    /// The moment a clock here says `c`; past what the clock can say (an hour left out in spring), the moment after it.
    pub fn moment(&self, c: &Civil) -> i64 {
        let wall = c.wall();
        let first = wall - i64::from(self.zone(wall).offset);
        let again = wall - i64::from(self.zone(first).offset);
        if again + i64::from(self.zone(again).offset) == wall {
            return again;
        }
        first
    }

    pub fn civil(&self, unix: i64) -> Civil {
        Civil::of(unix + i64::from(self.zone(unix).offset))
    }
}

/// A day and a time of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
}

impl Civil {
    /// Of seconds since 1970 already moved to the zone.
    pub fn of(wall: i64) -> Civil {
        let (year, month, day) = civil_from_days(wall.div_euclid(86_400));
        let s = wall.rem_euclid(86_400) as u32;
        Civil { year, month, day, hour: s / 3600, min: s / 60 % 60, sec: s % 60 }
    }

    pub fn wall(&self) -> i64 {
        self.days() * 86_400 + i64::from(self.hour) * 3600 + i64::from(self.min) * 60 + i64::from(self.sec)
    }

    fn days(&self) -> i64 {
        days_from_civil(self.year, i64::from(self.month), i64::from(self.day))
    }

    /// 0 Sunday.
    pub fn weekday(&self) -> u32 {
        (self.days() + 4).rem_euclid(7) as u32
    }

    /// From 0.
    pub fn yearday(&self) -> u32 {
        (self.days() - days_from_civil(self.year, 1, 1)) as u32
    }

    /// A day there is, a time there is (a second 60 for leap seconds).
    pub fn real(&self) -> bool {
        (1..=12).contains(&self.month)
            && self.day >= 1
            && civil_from_days(days_from_civil(self.year, i64::from(self.month), i64::from(self.day))) == (self.year, self.month, self.day)
            && self.hour < 24
            && self.min < 60
            && self.sec <= 60
            && self.year.abs() < 1_000_000
    }

    /// ISO 8601's week and the year it belongs to.
    pub fn iso_week(&self) -> (i64, u32) {
        let wd = (self.weekday() + 6) % 7;
        // the Thursday of its week says the year
        let thursday = self.days() - i64::from(wd) + 3;
        let (y, _, _) = civil_from_days(thursday);
        (y, ((thursday - days_from_civil(y, 1, 1)) / 7 + 1) as u32)
    }
}

/// strftime(3): `fmt` with the moment put in. A letter not known is left as it is written.
pub fn format(fmt: &[u8], unix: i64, nsec: u32, clock: &Clock) -> Vec<u8> {
    let z = clock.zone(unix);
    let c = Civil::of(unix + i64::from(z.offset));
    let mut out = Vec::new();
    put(fmt, unix, nsec, &z, &c, &mut out, 0);
    out
}

fn put(fmt: &[u8], unix: i64, nsec: u32, z: &Zone, c: &Civil, out: &mut Vec<u8>, deep: u32) {
    let mut i = 0;
    while i < fmt.len() {
        if fmt[i] != b'%' || i + 1 == fmt.len() {
            out.push(fmt[i]);
            i += 1;
            continue;
        }
        let from = i;
        i += 1;
        let mut pad = None;
        if matches!(fmt[i], b'-' | b'_' | b'0') && i + 1 < fmt.len() {
            pad = Some(fmt[i]);
            i += 1;
        }
        let mut width = 0;
        while i + 1 < fmt.len() && fmt[i].is_ascii_digit() {
            width = (width * 10 + usize::from(fmt[i] - b'0')).min(200);
            i += 1;
        }
        // E and O ask for another way of writing where the language has one: English has none
        if matches!(fmt[i], b'E' | b'O') && i + 1 < fmt.len() {
            i += 1;
        }
        let letter = fmt[i];
        i += 1;
        let mut num = |n: i64, w: usize, by: u8| {
            let by = match pad {
                Some(b'-') => None,
                Some(b'_') => Some(b' '),
                Some(_) => Some(b'0'),
                None => Some(by),
            };
            let s = n.unsigned_abs().to_string();
            let w = w.max(width);
            let sign = usize::from(n < 0);
            if by == Some(b' ') {
                out.resize(out.len() + w.saturating_sub(s.len() + sign), b' ');
            }
            if n < 0 {
                out.push(b'-');
            }
            if by == Some(b'0') {
                out.resize(out.len() + w.saturating_sub(s.len() + sign), b'0');
            }
            out.extend_from_slice(s.as_bytes());
        };
        let h12 = i64::from((c.hour + 11) % 12 + 1);
        let whole: &[u8] = match letter {
            b'Y' => {
                num(c.year, 0, b'0');
                continue;
            }
            b'C' => {
                num(c.year.div_euclid(100), 2, b'0');
                continue;
            }
            b'y' => {
                num(c.year.rem_euclid(100), 2, b'0');
                continue;
            }
            b'm' => {
                num(i64::from(c.month), 2, b'0');
                continue;
            }
            b'd' => {
                num(i64::from(c.day), 2, b'0');
                continue;
            }
            b'e' => {
                num(i64::from(c.day), 2, b' ');
                continue;
            }
            b'H' => {
                num(i64::from(c.hour), 2, b'0');
                continue;
            }
            b'k' => {
                num(i64::from(c.hour), 2, b' ');
                continue;
            }
            b'I' => {
                num(h12, 2, b'0');
                continue;
            }
            b'l' => {
                num(h12, 2, b' ');
                continue;
            }
            b'M' => {
                num(i64::from(c.min), 2, b'0');
                continue;
            }
            b'S' => {
                num(i64::from(c.sec), 2, b'0');
                continue;
            }
            b'j' => {
                num(i64::from(c.yearday()) + 1, 3, b'0');
                continue;
            }
            b'u' => {
                num(i64::from((c.weekday() + 6) % 7 + 1), 1, b'0');
                continue;
            }
            b'w' => {
                num(i64::from(c.weekday()), 1, b'0');
                continue;
            }
            b'U' => {
                num(i64::from((c.yearday() + 7 - c.weekday()) / 7), 2, b'0');
                continue;
            }
            b'W' => {
                num(i64::from((c.yearday() + 7 - (c.weekday() + 6) % 7) / 7), 2, b'0');
                continue;
            }
            b'V' => {
                num(i64::from(c.iso_week().1), 2, b'0');
                continue;
            }
            b'G' => {
                num(c.iso_week().0, 4, b'0');
                continue;
            }
            b'g' => {
                num(c.iso_week().0.rem_euclid(100), 2, b'0');
                continue;
            }
            b's' => {
                num(unix, 0, b'0');
                continue;
            }
            b'N' => {
                // %3N: the first three of the nine
                let n = format!("{nsec:09}");
                out.extend_from_slice(&n.as_bytes()[..if width == 0 { 9 } else { width.min(9) }]);
                continue;
            }
            b'a' => &DAYS[c.weekday() as usize].as_bytes()[..3],
            b'A' => DAYS[c.weekday() as usize].as_bytes(),
            b'b' | b'h' => &MONTHS[(c.month as usize - 1).min(11)].as_bytes()[..3],
            b'B' => MONTHS[(c.month as usize - 1).min(11)].as_bytes(),
            b'p' if c.hour < 12 => b"AM",
            b'p' => b"PM",
            b'P' if c.hour < 12 => b"am",
            b'P' => b"pm",
            b'n' => b"\n",
            b't' => b"\t",
            b'%' => b"%",
            b'Z' => z.name.as_bytes(),
            b'z' => {
                let m = z.offset.unsigned_abs() / 60;
                out.extend_from_slice(format!("{}{:02}{:02}", if z.offset < 0 { '-' } else { '+' }, m / 60, m % 60).as_bytes());
                continue;
            }
            _ => {
                let more: &[u8] = match letter {
                    b'c' => b"%a %b %e %H:%M:%S %Y",
                    b'D' | b'x' => b"%m/%d/%y",
                    b'F' => b"%Y-%m-%d",
                    b'r' => b"%I:%M:%S %p",
                    b'R' => b"%H:%M",
                    b'T' | b'X' => b"%H:%M:%S",
                    _ => {
                        out.extend_from_slice(&fmt[from..i]);
                        continue;
                    }
                };
                if deep == 0 {
                    put(more, unix, nsec, z, c, out, 1);
                }
                continue;
            }
        };
        out.extend_from_slice(whole);
    }
}

fn digits(s: &[u8], from: usize, n: usize) -> Option<u32> {
    let d = s.get(from..from + n)?;
    d.iter().all(u8::is_ascii_digit).then(|| d.iter().fold(0, |a, b| a * 10 + u32::from(b - b'0')))
}

/// `[[CC]YY]MMDDhhmm[.SS]`, as touch's -t has it: 69 to 99 are the 1900s, 00 to 68 the 2000s.
pub fn stamp(s: &[u8], now: &Civil) -> Option<Civil> {
    let (s, sec) = match s.iter().position(|&b| b == b'.') {
        Some(i) if s.len() == i + 3 => (&s[..i], digits(s, i + 1, 2)?),
        Some(_) => return None,
        None => (s, 0),
    };
    let year = match s.len() {
        8 => now.year,
        10 => {
            let y = i64::from(digits(s, 0, 2)?);
            y + if y >= 69 { 1900 } else { 2000 }
        }
        12 => i64::from(digits(s, 0, 4)?),
        _ => return None,
    };
    let r = s.len() - 8;
    let c = Civil { year, month: digits(s, r, 2)?, day: digits(s, r + 2, 2)?, hour: digits(s, r + 4, 2)?, min: digits(s, r + 6, 2)?, sec };
    c.real().then_some(c)
}

/// A time of day: `hh:mm[:ss[.fraction]]`.
fn time_of_day(s: &str) -> Option<(u32, u32, u32, u32)> {
    let mut p = s.split(':');
    let two = |v: &str| (matches!(v.len(), 1 | 2) && v.bytes().all(|b| b.is_ascii_digit())).then(|| v.parse::<u32>().ok()).flatten();
    let h = two(p.next()?)?;
    let m = two(p.next()?)?;
    let (mut sec, mut nsec) = (0, 0);
    if let Some(v) = p.next() {
        let (a, f) = v.split_once(['.', ',']).unwrap_or((v, ""));
        sec = two(a)?;
        if !f.bytes().all(|b| b.is_ascii_digit()) || (v.len() > a.len() && f.is_empty()) {
            return None;
        }
        nsec = format!("{f:0<9}")[..9].parse().ok()?;
    }
    if p.next().is_some() || h > 23 || m > 59 || sec > 60 {
        return None;
    }
    Some((h, m, sec, nsec))
}

/// A date as people and scripts type it, in the zone here unless it says its own: `@seconds`, `YYYY-MM-DD`, `YYYY-MM-DD
/// hh:mm[:ss[.n]]` (with `T` between too, and `Z` or `+hh:mm` after), `hh:mm[:ss]` (today), `[YYYY.]MM.DD-hh:mm[:ss]`,
/// `[[[[CC]YY]MM]DD]hhmm[.ss]`, `now`. What is left out is 0.
pub fn read(s: &[u8], clock: &Clock, now: (i64, u32)) -> Option<(i64, u32)> {
    let s = std::str::from_utf8(s).ok()?.trim();
    if s == "now" {
        return Some(now);
    }
    if let Some(e) = s.strip_prefix('@') {
        let (a, f) = e.split_once('.').unwrap_or((e, ""));
        if !f.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let sec: i64 = a.parse().ok()?;
        let nsec: u32 = format!("{f:0<9}")[..9].parse().ok()?;
        return Some(if a.starts_with('-') && nsec > 0 { (sec - 1, 1_000_000_000 - nsec) } else { (sec, nsec) });
    }
    let today = clock.civil(now.0);
    let at = |year: i64, month: u32, day: u32, t: (u32, u32, u32, u32), zone: Option<i32>| -> Option<(i64, u32)> {
        let c = Civil { year, month, day, hour: t.0, min: t.1, sec: t.2 };
        c.real().then(|| (zone.map_or_else(|| clock.moment(&c), |z| c.wall() - i64::from(z)), t.3))
    };
    if let Some(t) = time_of_day(s) {
        return at(today.year, today.month, today.day, t, None);
    }
    let b = s.as_bytes();
    if b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        let (y, m, d) = (digits(b, 0, 4)?, digits(b, 5, 2)?, digits(b, 8, 2)?);
        let rest = s.get(10..)?;
        if rest.is_empty() {
            return at(i64::from(y), m, d, (0, 0, 0, 0), None);
        }
        let rest = rest.strip_prefix(['T', 't', ' '])?.trim_start();
        // a zone of its own: Z, UTC, +hh, +hhmm, +hh:mm
        let (time, zone) = if let Some(t) = rest.strip_suffix(['Z', 'z']).or_else(|| rest.strip_suffix("UTC")) {
            (t.trim_end(), Some(0))
        } else if let Some(i) = rest.rfind(['+', '-']) {
            let z: String = rest[i + 1..].chars().filter(|c| *c != ':').collect();
            let z = if z.len() == 2 { format!("{z}00") } else { z };
            let n = digits(z.as_bytes(), 0, 4).filter(|_| z.len() == 4)?;
            if n / 100 > 23 || n % 100 > 59 {
                return None;
            }
            let secs = (n / 100 * 3600 + n % 100 * 60) as i32;
            (rest[..i].trim_end(), Some(if rest.as_bytes()[i] == b'-' { -secs } else { secs }))
        } else {
            (rest, None)
        };
        return at(i64::from(y), m, d, time_of_day(time)?, zone);
    }
    if let Some((date, time)) = s.split_once('-') {
        let p: Vec<&str> = date.split('.').collect();
        let n = |v: &str| (!v.is_empty() && v.len() <= 4 && v.bytes().all(|b| b.is_ascii_digit())).then(|| v.parse::<u32>().ok()).flatten();
        let (y, m, d) = match p[..] {
            [m, d] => (today.year, n(m)?, n(d)?),
            [y, m, d] => (i64::from(n(y)?), n(m)?, n(d)?),
            _ => return None,
        };
        return at(y, m, d, time_of_day(time)?, None);
    }
    // only digits: the least of it is hhmm, today
    let (d, sec) = match s.split_once('.') {
        Some((d, x)) if x.len() == 2 => (d, digits(x.as_bytes(), 0, 2)?),
        Some(_) => return None,
        None => (s, 0),
    };
    let whole = match d.len() {
        4 => format!("{:04}{:02}{:02}{d}", today.year, today.month, today.day),
        6 => format!("{:04}{:02}{d}", today.year, today.month),
        8 => format!("{:04}{d}", today.year),
        10 | 12 => d.to_string(),
        _ => return None,
    };
    let c = stamp(whole.as_bytes(), &today)?;
    at(c.year, c.month, c.day, (c.hour, c.min, sec, 0), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bkk() -> Clock {
        Clock::Rule("<+07>-7".into())
    }

    #[test]
    fn strftime() {
        let f = |s: &str, t: i64, c: &Clock| String::from_utf8(format(s.as_bytes(), t, 5_000_000, c)).unwrap();
        assert_eq!(f("%a %A %b %B %c", 1_700_000_000, &Clock::Utc), "Tue Tuesday Nov November Tue Nov 14 22:13:20 2023");
        assert_eq!(f("%F %T %z %Z|%D|%e|%j|%u%w|%U %W %V %G", 1_700_000_000, &bkk()), "2023-11-15 05:13:20 +0700 +07|11/15/23|15|319|33|46 46 46 2023");
        assert_eq!(f("%I %l %p %P %y %C %s %N %3N %%", 0, &Clock::Utc), "12 12 AM am 70 19 0 005000000 005 %");
        assert_eq!(f("%-d %_d %-m %02H %5d %q %", 86_400, &Clock::Utc), "2  2 1 00 00002 %q %");
        // the ISO year is not the calendar's at its two ends
        assert_eq!(f("%G-%V", 1_104_537_600, &Clock::Utc), "2004-53", "2005-01-01");
        assert_eq!(f("%G-%V", 1_230_768_000 - 86_400 * 3, &Clock::Utc), "2009-01", "2008-12-29");
        assert_eq!(f("%F", -86_400 * 365 * 3, &Clock::Utc), "1967-01-02");
    }

    #[test]
    fn dates_people_type() {
        let now = (1_700_000_000, 0);
        let r = |s: &str| read(s.as_bytes(), &Clock::Utc, now);
        for (s, t) in [
            ("@1234567890", 1_234_567_890),
            ("@-5", -5),
            ("2020-02-29", 1_582_934_400),
            ("2020-02-29 12:34:56", 1_582_979_696),
            ("2020-02-29T12:34:56Z", 1_582_979_696),
            ("2020-02-29T12:34:56+07:00", 1_582_979_696 - 25_200),
            ("2020-02-29 12:34:56 -0330", 1_582_979_696 + 12_600),
            ("2020.02.29-12:34:56", 1_582_979_696),
            ("202002291234.56", 1_582_979_696),
            ("2002291234.56", 1_582_979_696),
            ("22:13", 1_699_999_980),
            ("2213.20", 1_700_000_000),
        ] {
            assert_eq!(r(s).map(|v| v.0), Some(t), "{s}");
        }
        assert_eq!(r("@1.5"), Some((1, 500_000_000)));
        assert_eq!(r("@-1.5"), Some((-2, 500_000_000)));
        for bad in ["", "x", "2020-02-30", "2021-02-29", "2020-13-01", "25:00", "@", "@1x", "2020-02-29 12", "2020-02-29T12:34+9999", "123", "ที่นี่ 12:00", "2020-02-29ก"] {
            assert_eq!(r(bad), None, "{bad}");
        }
        assert_eq!(read(b"2020-02-29 12:34:56", &bkk(), now), Some((1_582_979_696 - 25_200, 0)));
    }

    #[test]
    fn stamps() {
        let now = Civil::of(1_700_000_000);
        assert_eq!(stamp(b"02030405", &now).map(|c| (c.year, c.month, c.min)), Some((2023, 2, 5)));
        assert_eq!(stamp(b"6902030405", &now).map(|c| c.year), Some(1969));
        assert_eq!(stamp(b"6802030405.59", &now).map(|c| (c.year, c.sec)), Some((2068, 59)));
        for bad in [&b"0203"[..], b"13030405", b"02030405.5", b"0203040x", b"02302359"] {
            assert_eq!(stamp(bad, &now), None);
        }
    }

    #[test]
    fn an_hour_left_out_and_one_twice() {
        let uk = Clock::Rule("GMT0BST,M3.5.0/1,M10.5.0".into());
        let c = |h, m| Civil { year: 2024, month: 3, day: 31, hour: h, min: m, sec: 0 };
        assert_eq!(uk.moment(&c(0, 59)), 1_711_846_740);
        assert_eq!(uk.moment(&c(2, 0)), 1_711_846_800);
        let t = uk.moment(&c(1, 30));
        assert!((1_711_846_800 - 1800..=1_711_846_800 + 3600).contains(&t));
        for t in (1_700_000_000..1_740_000_000).step_by(86_399 * 7) {
            assert_eq!(uk.moment(&uk.civil(t)), t);
        }
    }
}
