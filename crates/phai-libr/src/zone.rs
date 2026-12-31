//! The machine's time zone: TZif (RFC 8536) with its transitions and, past the last one, the POSIX TZ rule of its footer (POSIX.1-2024 8.3).
//! phai-sys's `tz.rs` without memory asked for and without a panic, for `localtime_r`; tried by tests/zone.rs with phai-sys's own files.

/// A zone at a moment: seconds east of UTC, whether it is daylight time, its name, and whether a 0 stands right behind the name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Zone<'a> {
    pub offset: i32,
    pub daylight: bool,
    pub name: &'a [u8],
    pub ended: bool,
}

fn four(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_be_bytes([*b.get(at)?, *b.get(at + 1)?, *b.get(at + 2)?, *b.get(at + 3)?]))
}
struct Counts {
    marks: usize,
    leap: usize,
    times: usize,
    types: usize,
    chars: usize,
}
impl Counts {
    /// The header at `at` (3.1). A file is small: counts past these are no TZif.
    fn of(b: &[u8], at: usize) -> Option<Counts> {
        if b.get(at..at + 4)? != b"TZif" {
            return None;
        }
        let n = |k: usize, most: i32| four(b, at + 20 + k * 4).filter(|v| (0..=most).contains(v)).map(|v| v as usize);
        Some(Counts { marks: n(0, 256)? + n(1, 256)?, leap: n(2, 10_000)?, times: n(3, 100_000)?, types: n(4, 256)?, chars: n(5, 4096)? })
    }
    /// The length of what follows the header, its times `w` bytes wide.
    fn len(&self, w: usize) -> usize {
        self.times * (w + 1) + self.types * 6 + self.chars + self.leap * (w + 4) + self.marks
    }
}

/// The zone at `unix` by this file; None if it is not TZif.
pub fn at(file: &[u8], unix: i64) -> Option<Zone<'_>> {
    let first = Counts::of(file, 0)?;
    // version 2 and later: past the block of 32 bits is the one of 64, and the footer
    let (block, w) = if *file.get(4)? >= b'2' { (44 + first.len(4), 8) } else { (0, 4) };
    let c = Counts::of(file, block)?;
    let body = file.get(block + 44..)?;
    let time = |i: usize| -> Option<i64> {
        let high = four(body, i * w)?;
        Some(if w == 8 { (high as i64) << 32 | four(body, i * 8 + 4)? as u32 as i64 } else { high as i64 })
    };
    let types = c.times * (w + 1);
    let names = body.get(types + c.types * 6..)?.get(..c.chars)?;
    let kind = |i: usize| -> Option<Zone> {
        let t = body.get(types + i * 6..types + i * 6 + 6)?;
        let name = names.get(*t.get(5)? as usize..)?;
        let end = name.iter().position(|&b| b == 0)?;
        Some(Zone { offset: four(t, 0)?, daylight: *t.get(4)? != 0, name: name.get(..end)?, ended: true }).filter(|_| i < c.types)
    };
    // the last transition at or before `unix` (they are in order)
    let (mut lo, mut hi) = (0, c.times);
    while lo < hi {
        let mid = (lo + hi) / 2;
        if time(mid)? <= unix {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    if lo == c.times && w == 8 {
        // past the last: the footer's rule, when there is one
        if let Some([b'\n', footer @ ..]) = body.get(c.len(8)..) {
            if let Some(z) = footer.split(|b| *b == b'\n').next().and_then(|r| rule(r, unix)) {
                return Some(z);
            }
        }
    }
    match lo.checked_sub(1) {
        Some(i) => kind(*body.get(c.times * w + i)? as usize),
        // before the first: the first type that is not daylight time, else type 0 (3.2)
        None => (0..c.types).filter_map(kind).find(|z| !z.daylight).or_else(|| kind(0)),
    }
}

/// The zone at `unix` by a POSIX TZ rule such as `GMT0BST,M3.5.0/1,M10.5.0`, `JST-9` or `<+07>-7`; None if it cannot be read.
pub fn rule(rule: &[u8], unix: i64) -> Option<Zone<'_>> {
    let mut p = Reader(rule);
    let name = p.name()?;
    let std = p.offset()?.checked_neg()?;
    let normal = Zone { offset: std, daylight: false, name, ended: false };
    if p.0.is_empty() {
        return Some(normal);
    }
    let name = p.name()?;
    let dst = if matches!(p.0.first(), None | Some(b',')) { std + 3600 } else { -p.offset()? };
    let summer = Zone { offset: dst, daylight: true, name, ended: false };
    if p.0.is_empty() {
        // a daylight name and no days for it: POSIX leaves them free, and everybody takes the United States' of today
        p.0 = b",M3.2.0,M11.1.0";
    }
    p.eat(b',')?;
    let start = p.date()?;
    p.eat(b',')?;
    let end = p.date()?;
    if !p.0.is_empty() {
        return None;
    }
    // the year of `unix` in standard time; the start is in standard time, the end in daylight time
    let (year, ..) = civil(unix.checked_add(std as i64)?.div_euclid(86400))?;
    let a = start.0.midnight(year) + start.1 - std as i64;
    let b = end.0.midnight(year) + end.1 - dst as i64;
    let on = if a < b { unix >= a && unix < b } else { !(unix >= b && unix < a) };
    Some(if on { summer } else { normal })
}

/// A rule's day: Mm.w.d (month, week 1 to 5 where 5 is the last, weekday, 0 Sunday), Jn (1 to 365, never 29 February), n (0 to 365).
enum Day {
    M(i64, i64, i64),
    J(i64),
    N(i64),
}
impl Day {
    fn midnight(&self, year: i64) -> i64 {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let new_year = days(year, 1, 1);
        86400
            * match *self {
                Day::M(m, w, d) => {
                    let first = days(year, m, 1);
                    let day = first + (d - (first + 4).rem_euclid(7)).rem_euclid(7) + (w - 1) * 7;
                    let next = if m == 12 { days(year + 1, 1, 1) } else { days(year, m + 1, 1) };
                    if day >= next { day - 7 } else { day }
                }
                Day::J(n) => new_year + n - 1 + i64::from(leap && n >= 60),
                Day::N(n) => new_year + n,
            }
    }
}

struct Reader<'a>(&'a [u8]);
impl<'a> Reader<'a> {
    fn eat(&mut self, c: u8) -> Option<()> {
        match self.0 {
            [f, rest @ ..] if *f == c => {
                self.0 = rest;
                Some(())
            }
            _ => None,
        }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    /// A name: three letters or more, or anything in `<` and `>`.
    fn name(&mut self) -> Option<&'a [u8]> {
        if self.eat(b'<').is_some() {
            let n = self.0.iter().position(|c| *c == b'>')?;
            let name = self.take(n)?;
            self.eat(b'>')?;
            return Some(name);
        }
        let n = self.0.iter().take_while(|c| c.is_ascii_alphabetic()).count();
        if n < 3 { None } else { self.take(n) }
    }
    fn number(&mut self) -> Option<i64> {
        let n = self.0.iter().take_while(|c| c.is_ascii_digit()).count();
        if n == 0 || n > 6 {
            return None;
        }
        Some(self.take(n)?.iter().fold(0, |v, c| v * 10 + (*c - b'0') as i64))
    }
    /// [+-]hh[:mm[:ss]] in seconds (west of UTC is positive, as POSIX writes it).
    fn offset(&mut self) -> Option<i32> {
        let sign = if self.eat(b'-').is_some() {
            -1
        } else {
            let _ = self.eat(b'+');
            1
        };
        let mut secs = self.number()? * 3600;
        for unit in [60, 1] {
            if self.eat(b':').is_some() {
                secs += self.number()? * unit;
            }
        }
        (secs <= 167 * 3600).then_some(sign * secs as i32)
    }
    /// A day and its time (02:00 when not said; it may be below 0 or past 24 hours).
    fn date(&mut self) -> Option<(Day, i64)> {
        let day = if self.eat(b'M').is_some() {
            let m = self.number()?;
            self.eat(b'.')?;
            let w = self.number()?;
            self.eat(b'.')?;
            let d = self.number()?;
            if !(1..=12).contains(&m) || !(1..=5).contains(&w) || d > 6 {
                return None;
            }
            Day::M(m, w, d)
        } else if self.eat(b'J').is_some() {
            Day::J(self.number()?.clamp(1, 365))
        } else {
            Day::N(self.number()?.min(365))
        };
        Some((day, if self.eat(b'/').is_some() { self.offset()? as i64 } else { 7200 }))
    }
}

/// Days since 1970-01-01 of a date of the Gregorian calendar (its cycle of 400 years is 146,097 days; March counted as the first month).
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
/// The date of a day: year, month from 1, day from 1. None past the years an `int` holds.
pub fn civil(days: i64) -> Option<(i64, i64, i64)> {
    if !(-790_000_000_000..790_000_000_000).contains(&days) {
        return None;
    }
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    Some((yoe + era * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1))
}
