//! PHP's dates as objects: DateTimeInterface, DateTimeImmutable, DateTime, DateTimeZone,
//! DateInterval (PHP 8's manual), and the reader of date strings `strtotime` and `new
//! DateTimeImmutable("...")` share (PHP's "Supported Date and Time Formats": absolute dates and
//! times, `@ts`, `now` `today` `midnight` `noon` `tomorrow` `yesterday`, `+1 month`, `-2 days`,
//! `next year`, `first day of next month`, `last day of`, `ago`, zones `Z` `UTC` `+07:00`).
//!
//! An object keeps what PHP shows of it: `date` ("2026-12-13 10:00:00.000000"), `timezone_type`
//! and `timezone`. Zones are those without summer time (text::zone_by_name): Thailand's and
//! the rest of Asia's, UTC, and any offset.

use super::f::{civil_from_days, days_from_civil};
use super::rt::{self, ClassInfo, Ctx, MethodInfo, R, STATIC};
use super::{text, Array, Value, NULL};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

/// A moment: seconds since 1970 (UTC), microseconds, and the zone it is read in.
#[derive(Clone, Debug)]
pub struct Dt {
    pub ts: i64,
    pub us: u32,
    pub off: i64,
    pub zone: String,
    /// 1: an offset ("+07:00"), 3: a zone's name.
    pub ztype: i64,
}

fn offset_text(off: i64) -> String {
    let sign = if off < 0 { '-' } else { '+' };
    format!("{sign}{:02}:{:02}", off.abs() / 3600, off.abs() % 3600 / 60)
}

impl Dt {
    /// Now, in the site's zone.
    pub fn now() -> Dt {
        let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let zone = text::date_default_timezone_get(&[]).string();
        let off = text::zone_by_name(&zone).unwrap_or_else(super::f::zone);
        Dt { ts: d.as_secs() as i64, us: d.subsec_micros(), off, zone, ztype: 3 }
    }

    fn in_zone(&self, off: i64, zone: String, ztype: i64) -> Dt {
        Dt { off, zone, ztype, ..self.clone() }
    }

    /// The local date and time: (y, m, d, h, i, s).
    fn local(&self) -> (i64, i64, i64, i64, i64, i64) {
        let l = self.ts + self.off;
        let (y, m, d) = civil_from_days(l.div_euclid(86400));
        let s = l.rem_euclid(86400);
        (y, m, d, s / 3600, s % 3600 / 60, s % 60)
    }

    /// The moment of a local date and time (fields past their range roll over, as PHP's).
    fn set_local(&mut self, y: i64, m: i64, d: i64, h: i64, i: i64, s: i64) {
        let m0 = m - 1;
        let (y, m) = (y + m0.div_euclid(12), m0.rem_euclid(12) + 1);
        let days = days_from_civil(y, m, 1) + d - 1;
        self.ts = days * 86400 + h * 3600 + i * 60 + s - self.off;
    }

    /// As `date()`'s format, with `u` `v` `e` `T` too.
    pub fn format(&self, fmt: &str) -> String {
        let mut out = String::new();
        let mut chars = fmt.chars();
        while let Some(c) = chars.next() {
            match c {
                'u' => out.push_str(&format!("{:06}", self.us)),
                'v' => out.push_str(&format!("{:03}", self.us / 1000)),
                'e' => out.push_str(&self.zone),
                'T' => out.push_str(&if self.ztype == 3 && self.off == 0 && matches!(self.zone.as_str(), "UTC" | "GMT" | "Z") {
                    self.zone.clone()
                } else if self.ztype == 3 {
                    let t = offset_text(self.off);
                    if t.ends_with(":00") { t[..3].to_string() } else { t.replace(':', "") }
                } else {
                    offset_text(self.off)
                }),
                '\\' => {
                    if let Some(n) = chars.next() {
                        out.push(n);
                    }
                }
                c => out.push_str(&super::f::date_text(&c.to_string(), self.ts, self.off)),
            }
        }
        out
    }
}

// ---- reading a date string ----------------------------------------------------------------

#[derive(Default, Debug)]
struct Parsed {
    date: Option<(i64, i64, i64)>,
    time: Option<(i64, i64, i64, Option<u32>)>,
    zone: Option<(i64, String, i64)>,
    at: Option<i64>,
    /// Relative: years, months, days, hours, minutes, seconds.
    rel: [i64; 6],
    reset_time: bool,
    /// first (1) or last (2) day of the month.
    day_of: u8,
    noon: bool,
    /// A day of the week (0 Monday .. 6 Sunday) and how it moves the date (PHP's relative formats).
    weekday: Option<(i64, Wd)>,
}

/// How a day of the week moves the date, as PHP reads it (php.net, "Relative Formats").
#[derive(Debug, Clone, Copy, PartialEq)]
enum Wd {
    /// `monday`, `this monday`: that day, today or after; the time 00:00
    OnOrAfter,
    /// `next monday`: after today
    Next,
    /// `last monday`, `previous monday`: before today
    Last,
    /// `monday this week` (next week, last week): that day of the week that runs Monday to Sunday
    Week,
    /// `+2 monday`, `-1 monday`: counted from today, the time kept
    Count(i64),
    /// `first monday of`, `second ...`, `last monday of` (0): in the month
    Of(i64),
}

/// `monday`, `mon` ... `sunday`, `sun`: 0 Monday .. 6 Sunday.
fn weekday_of(w: &str) -> Option<i64> {
    const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    // the full name or its first three letters (PHP 8.2 reads `tues`, `thurs` as nothing)
    DAYS.iter().position(|d| w == *d || w == &d[..3]).map(|p| p as i64)
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

fn month_of(w: &str) -> Option<i64> {
    if w.len() < 3 {
        return None;
    }
    let full = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];
    MONTHS.iter().position(|m| w == *m || full.iter().any(|f| f == &w && f.starts_with(m)) || (w == "sept" && *m == "sep")).map(|p| p as i64 + 1)
}

fn unit(w: &str) -> Option<usize> {
    Some(match w.trim_end_matches('s') {
        "year" | "yr" => 0,
        "month" | "mon" => 1,
        "day" => 2,
        "week" | "wk" => 7,
        "fortnight" => 14,
        "hour" | "hr" => 3,
        "minute" | "min" => 4,
        "second" | "sec" => 5,
        _ => return None,
    })
}

struct Lex<'s> {
    s: &'s [u8],
    i: usize,
}

impl Lex<'_> {
    fn space(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }

    fn num(&mut self) -> Option<(i64, usize)> {
        let st = self.i;
        while self.i < self.s.len() && self.s[self.i].is_ascii_digit() {
            self.i += 1;
        }
        if self.i == st || self.i - st > 18 {
            self.i = st;
            return None;
        }
        Some((std::str::from_utf8(&self.s[st..self.i]).ok()?.parse().ok()?, self.i - st))
    }

    fn word(&mut self) -> String {
        let st = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_ascii_alphabetic() || self.s[self.i] == b'_' || self.s[self.i] == b'/') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.s[st..self.i]).into_owned()
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn peek(&self) -> Option<u8> {
        self.s.get(self.i).copied()
    }
}

/// `HH:MM[:SS[.frac]]` after the hour was read.
fn time_rest(l: &mut Lex, h: i64) -> Option<(i64, i64, i64, Option<u32>)> {
    let (i, _) = l.num()?;
    let mut s = 0;
    let mut us = None;
    if l.eat(b':') {
        s = l.num()?.0;
        if l.peek() == Some(b'.') || l.peek() == Some(b',') {
            l.i += 1;
            let (f, n) = l.num()?;
            let us_v = if n >= 6 { f / 10i64.pow(n as u32 - 6) } else { f * 10i64.pow(6 - n as u32) };
            us = Some(us_v as u32);
        }
    }
    if h > 24 || i > 59 || s > 60 {
        return None;
    }
    Some((h, i, s, us))
}

fn parse(text: &str) -> Option<Parsed> {
    let low = text.trim().to_ascii_lowercase();
    let mut l = Lex { s: low.as_bytes(), i: 0 };
    let mut p = Parsed::default();
    // what a relative number applies to, for `ago`
    let mut last_rel: Vec<(usize, i64)> = Vec::new();
    loop {
        l.space();
        let Some(c) = l.peek() else { break };
        let st = l.i;
        if c == b'@' {
            l.i += 1;
            let neg = l.eat(b'-');
            let (n, _) = l.num()?;
            p.at = Some(if neg { -n } else { n });
            p.zone = Some((0, "+00:00".into(), 1));
            continue;
        }
        if c == b'+' || c == b'-' {
            l.i += 1;
            let neg = c == b'-';
            // a zone (+07:00, +0700) right after a time; else a relative number
            if p.time.is_some() && p.zone.is_none() && l.peek().is_some_and(|d| d.is_ascii_digit()) {
                let save = l.i;
                if let Some((n, len)) = l.num() {
                    let (h, m) = if l.eat(b':') { (n, l.num()?.0) } else if len == 4 { (n / 100, n % 100) } else if len <= 2 { (n, 0) } else { return None };
                    let off = (h * 3600 + m * 60) * if neg { -1 } else { 1 };
                    p.zone = Some((off, offset_text(off), 1));
                    continue;
                }
                l.i = save;
            }
            l.space();
            let (n, _) = l.num()?;
            l.space();
            let w = l.word();
            let n = if neg { -n } else { n };
            if let Some(wd) = weekday_of(&w) {
                p.weekday = Some((wd, Wd::Count(n)));
                continue;
            }
            let u = unit(&w)?;
            let (k, n) = if u >= 7 { (2, n * u as i64) } else { (u, n) };
            p.rel[k] += n;
            last_rel.push((k, n));
            continue;
        }
        if c.is_ascii_digit() {
            let (n, len) = l.num()?;
            match l.peek() {
                Some(b'-') | Some(b'/') | Some(b'.') if len == 4 => {
                    // Y-m-d, Y/m/d, Y-m
                    let sep = l.s[l.i];
                    l.i += 1;
                    let (m, _) = l.num()?;
                    let d = if l.eat(sep) { l.num()?.0 } else { 1 };
                    if !(1..=12).contains(&m) || !(0..=31).contains(&d) {
                        return None;
                    }
                    p.date = Some((n, m, d));
                    // `T` before a time
                    if l.peek() == Some(b't') && l.s.get(l.i + 1).is_some_and(|d| d.is_ascii_digit()) {
                        l.i += 1;
                    }
                }
                Some(b'-') | Some(b'.') if len <= 2 => {
                    // d-m-Y, d.m.Y
                    let sep = l.s[l.i];
                    l.i += 1;
                    let (m, _) = l.num()?;
                    if !l.eat(sep) {
                        return None;
                    }
                    let (y, yl) = l.num()?;
                    let y = if yl == 2 { if y < 70 { 2000 + y } else { 1900 + y } } else { y };
                    if !(1..=12).contains(&m) || !(1..=31).contains(&n) {
                        return None;
                    }
                    p.date = Some((y, m, n));
                }
                Some(b'/') if len <= 2 => {
                    // m/d/Y
                    l.i += 1;
                    let (d, _) = l.num()?;
                    let y = if l.eat(b'/') {
                        let (y, yl) = l.num()?;
                        if yl == 2 { if y < 70 { 2000 + y } else { 1900 + y } } else { y }
                    } else {
                        Dt::now().local().0
                    };
                    if !(1..=12).contains(&n) || !(1..=31).contains(&d) {
                        return None;
                    }
                    p.date = Some((y, n, d));
                }
                Some(b':') if len <= 2 => {
                    l.i += 1;
                    let mut t = time_rest(&mut l, n)?;
                    l.space();
                    let save = l.i;
                    match l.word().as_str() {
                        "am" | "a.m." => t.0 %= 12,
                        "pm" | "p.m." => t.0 = t.0 % 12 + 12,
                        _ => l.i = save,
                    }
                    p.time = Some(t);
                }
                _ => {
                    l.space();
                    let w = l.word();
                    if let Some(wd) = weekday_of(&w) {
                        p.weekday = Some((wd, Wd::Count(n)));
                    } else if let Some(u) = unit(&w) {
                        let (k, n) = if u >= 7 { (2, n * u as i64) } else { (u, n) };
                        p.rel[k] += n;
                        last_rel.push((k, n));
                    } else if let Some(m) = month_of(&w) {
                        // 13 december 2026
                        l.space();
                        let y = l.num().map(|x| x.0).unwrap_or_else(|| Dt::now().local().0);
                        p.date = Some((y, m, n));
                    } else if (w == "am" || w == "pm") && n <= 12 {
                        p.time = Some((if w == "pm" { n % 12 + 12 } else { n % 12 }, 0, 0, None));
                    } else {
                        return None;
                    }
                }
            }
            continue;
        }
        let w = l.word();
        if w.is_empty() {
            return None;
        }
        // "first day of", "last day of" (then what month: "next month", or none for this one)
        if w == "first" || w == "last" {
            let save = l.i;
            l.space();
            if l.word() == "day" {
                l.space();
                if l.word() == "of" {
                    p.day_of = if w == "first" { 1 } else { 2 };
                    continue;
                }
            }
            l.i = save;
        }
        // `first monday of`, `second friday of`, `last sunday of` (then which month, or this one)
        if let Some(ord) = ["last", "first", "second", "third", "fourth", "fifth"].iter().position(|o| *o == w) {
            let save = l.i;
            l.space();
            if let Some(wd) = weekday_of(&l.word()) {
                l.space();
                if l.word() == "of" {
                    p.day_of = if ord == 0 { 2 } else { 1 };
                    p.weekday = Some((wd, Wd::Of(ord as i64)));
                    continue;
                }
            }
            l.i = save;
        }
        if let Some(wd) = weekday_of(&w) {
            p.weekday = Some((wd, Wd::OnOrAfter));
            continue;
        }
        match w.as_str() {
            "now" => {}
            "today" | "midnight" => p.reset_time = true,
            "noon" => {
                p.reset_time = true;
                p.noon = true;
            }
            "tomorrow" => {
                p.reset_time = true;
                p.rel[2] += 1;
            }
            "yesterday" => {
                p.reset_time = true;
                p.rel[2] -= 1;
            }
            "t" if p.date.is_some() => {}
            "z" | "utc" | "gmt" => p.zone = Some((0, if w == "z" { "Z".into() } else { w.to_ascii_uppercase() }, if w == "z" { 2 } else { 3 })),
            "ago" => {
                for (k, n) in last_rel.drain(..) {
                    p.rel[k] -= 2 * n;
                }
            }
            "next" | "last" | "previous" | "this" => {
                l.space();
                let u = l.word();
                let n = match w.as_str() {
                    "next" => 1,
                    "this" => 0,
                    _ => -1,
                };
                if let Some(wd) = weekday_of(&u) {
                    p.weekday = Some((wd, [Wd::Last, Wd::OnOrAfter, Wd::Next][(n + 1) as usize]));
                    continue;
                }
                if unit(&u) == Some(7) {
                    // `monday this week`: the day in that Monday-to-Sunday week
                    if let Some((_, m)) = p.weekday.as_mut() {
                        if *m == Wd::OnOrAfter {
                            *m = Wd::Week;
                        }
                    }
                }
                match unit(&u) {
                    Some(u) => {
                        let (k, n) = if u >= 7 { (2, n * u as i64) } else { (u, n) };
                        p.rel[k] += n;
                    }
                    None => {
                        return None;
                    }
                }
            }
            _ => {
                if let Some(m) = month_of(&w) {
                    // december 13, 2026 / dec 2026
                    l.space();
                    let (a, al) = l.num()?;
                    l.space();
                    if al == 4 {
                        p.date = Some((a, m, 1));
                    } else {
                        let y = l.num().map(|x| x.0).unwrap_or_else(|| Dt::now().local().0);
                        p.date = Some((y, m, a));
                    }
                } else {
                    p.zone = Some(zone_word(&text[st..st + w.len()])?);
                }
            }
        }
    }
    Some(p)
}

/// A zone's name as written (`Asia/Bangkok`): its offset.
fn zone_word(w: &str) -> Option<(i64, String, i64)> {
    // the names are matched as PHP does, without regard to case
    let names = ["Asia/Bangkok", "Asia/Ho_Chi_Minh", "Asia/Jakarta", "Asia/Yangon", "Asia/Singapore", "Asia/Kuala_Lumpur", "Asia/Manila", "Asia/Hong_Kong", "Asia/Shanghai", "Asia/Taipei", "Asia/Tokyo", "Asia/Seoul", "Asia/Kolkata", "Asia/Dubai", "Asia/Vientiane", "Asia/Phnom_Penh", "Etc/UTC"];
    let n = names.iter().find(|n| n.eq_ignore_ascii_case(w))?;
    Some((text::zone_by_name(n)?, n.to_string(), 3))
}

/// A date string read from a moment (`base`): the moment it names, or None when PHP cannot read it.
pub fn apply(text: &str, base: &Dt) -> Option<Dt> {
    let p = parse(text)?;
    let mut d = base.clone();
    if let Some((off, name, ty)) = &p.zone {
        d = d.in_zone(*off, name.clone(), *ty);
    }
    if let Some(at) = p.at {
        d.ts = at;
        d.us = 0;
    }
    let (mut y, mut m, mut dd, mut h, mut i, mut s) = d.local();
    if let Some((yy, mm, ddd)) = p.date {
        (y, m, dd) = (yy, mm, ddd);
        (h, i, s) = (0, 0, 0);
        d.us = 0;
    }
    if let Some((hh, ii, ss, us)) = p.time {
        (h, i, s) = (hh, ii, ss);
        d.us = us.unwrap_or(0);
    }
    if p.reset_time {
        (h, i, s) = (if p.noon { 12 } else { 0 }, 0, 0);
        d.us = 0;
    }
    y += p.rel[0];
    m += p.rel[1];
    if p.day_of != 0 {
        let m0 = m - 1;
        let (ny, nm) = (y + m0.div_euclid(12), m0.rem_euclid(12) + 1);
        (y, m) = (ny, nm);
        dd = if p.day_of == 1 { 1 } else { days_in(y, m) };
    }
    d.set_local(y, m, dd + p.rel[2], h + p.rel[3], i + p.rel[4], s + p.rel[5]);
    if let Some((wd, how)) = p.weekday {
        let (y, m, dd, mut h, mut i, mut s) = d.local();
        // Monday 0 .. Sunday 6 (1970-01-01 was a Thursday)
        let cur = (days_from_civil(y, m, dd) + 3).rem_euclid(7);
        let ahead = (wd - cur).rem_euclid(7);
        let back = (cur - wd).rem_euclid(7);
        let delta = match how {
            Wd::OnOrAfter => ahead,
            Wd::Next => if ahead == 0 { 7 } else { ahead },
            Wd::Last => -(if back == 0 { 7 } else { back }),
            Wd::Week => wd - cur,
            Wd::Count(n) if n >= 0 => ahead + 7 * (n - 1).max(0),
            Wd::Count(n) => -(if back == 0 { 7 } else { back }) - 7 * (-n - 1),
            Wd::Of(0) => -back,
            Wd::Of(k) => ahead + 7 * (k - 1),
        };
        // a day of the week starts at 00:00, unless a time was written; a counted one keeps the time
        if !matches!(how, Wd::Count(_)) && p.time.is_none() && !p.noon {
            (h, i, s) = (0, 0, 0);
            d.us = 0;
        }
        d.set_local(y, m, dd + delta, h, i, s);
    }
    Some(d)
}

fn days_in(y: i64, m: i64) -> i64 {
    days_from_civil(y + m / 12, m % 12 + 1, 1) - days_from_civil(y, m, 1)
}

/// `strtotime($datetime, $baseTimestamp = null)`.
pub fn strtotime(a: &[Value]) -> Value {
    let mut base = Dt::now();
    if a.get(1).is_some_and(|v| !v.is_null()) {
        base.ts = arg(a, 1).int();
        base.us = 0;
    }
    match apply(&arg(a, 0).string(), &base) {
        Some(d) => Value::Int(d.ts),
        None => Value::Bool(false),
    }
}

// ---- the objects --------------------------------------------------------------------------

fn read(o: &Value) -> Dt {
    let date = rt::prop(o, "date").string();
    let zone = rt::prop(o, "timezone").string();
    let ztype = rt::prop(o, "timezone_type").int();
    let off = text::zone_by_name(&zone).or_else(|| (zone == "Z").then_some(0)).unwrap_or(0);
    let b = date.as_bytes();
    let neg = b.first() == Some(&b'-');
    let body = if neg { &date[1..] } else { &date[..] };
    let mut it = body.split(['-', ' ', ':', '.']);
    let mut n = || it.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let (y, m, d, h, i, s, us) = (n(), n(), n(), n(), n(), n(), n());
    let mut dt = Dt { ts: 0, us: us as u32, off, zone, ztype };
    dt.set_local(if neg { -y } else { y }, m, d, h, i, s);
    dt
}

fn write(o: &Value, d: &Dt) -> Result<(), rt::Throw> {
    rt::set_prop(o, "date", Value::from(d.format("Y-m-d H:i:s.u")))?;
    rt::set_prop(o, "timezone_type", Value::Int(d.ztype))?;
    rt::set_prop(o, "timezone", Value::from(d.zone.clone())).map(|_| ())
}

/// A new object of `class` at `d`.
fn make(class: &str, d: &Dt) -> R {
    let o = rt::new(class, &mut [Value::from("@0")])?;
    write(&o, d)?;
    Ok(o)
}

fn tz_of(v: &Value) -> Option<(i64, String, i64)> {
    if matches!(v, Value::Obj(_)) {
        let name = rt::prop(v, "timezone").string();
        let ty = rt::prop(v, "timezone_type").int();
        return Some((text::zone_by_name(&name).unwrap_or(0), name, if ty == 0 { 3 } else { ty }));
    }
    None
}

fn dt_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let t = if a.first().is_some_and(|v| !v.is_null()) { arg(a, 0).string() } else { "now".into() };
    let mut base = Dt::now();
    if let Some((off, name, ty)) = tz_of(&arg(a, 1)) {
        base = base.in_zone(off, name, ty);
    }
    match apply(&t, &base) {
        Some(d) => write(&ctx.this, &d).map(|_| NULL),
        None => Err(rt::error("Exception", &format!("{}::__construct(): Failed to parse time string ({t}) at position 0 ({}): The timezone could not be found in the database", ctx.class, t.chars().next().unwrap_or(' ')))),
    }
}

fn mutable(ctx: &Ctx) -> bool {
    !rt::instance_of(&ctx.this, "DateTimeImmutable")
}

/// The object a change gives: this one changed (DateTime), or a new one (DateTimeImmutable).
fn changed(ctx: &Ctx, d: &Dt) -> R {
    if mutable(ctx) {
        write(&ctx.this, d)?;
        Ok(ctx.this.clone())
    } else {
        make(rt::class_name_of(&ctx.this).as_str(), d)
    }
}

fn dt_format(ctx: &Ctx, a: &mut [Value]) -> R {
    Ok(Value::from(read(&ctx.this).format(&arg(a, 0).string())))
}

fn dt_modify(ctx: &Ctx, a: &mut [Value]) -> R {
    let t = arg(a, 0).string();
    match apply(&t, &read(&ctx.this)) {
        Some(d) => changed(ctx, &d),
        None => {
            eprintln!("PHP Warning: {}::modify(): Failed to parse time string ({t}) at position 0", rt::class_name_of(&ctx.this));
            Ok(Value::Bool(false))
        }
    }
}

fn dt_get_timestamp(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Int(read(&ctx.this).ts))
}

fn dt_set_timestamp(ctx: &Ctx, a: &mut [Value]) -> R {
    let mut d = read(&ctx.this);
    d.ts = arg(a, 0).int();
    d.us = 0;
    changed(ctx, &d)
}

fn dt_set_time(ctx: &Ctx, a: &mut [Value]) -> R {
    let mut d = read(&ctx.this);
    let (y, m, dd, ..) = d.local();
    d.set_local(y, m, dd, arg(a, 0).int(), arg(a, 1).int(), arg(a, 2).int());
    d.us = arg(a, 3).int().clamp(0, 999_999) as u32;
    changed(ctx, &d)
}

fn dt_set_date(ctx: &Ctx, a: &mut [Value]) -> R {
    let mut d = read(&ctx.this);
    let (.., h, i, s) = d.local();
    d.set_local(arg(a, 0).int(), arg(a, 1).int(), arg(a, 2).int(), h, i, s);
    changed(ctx, &d)
}

fn dt_get_timezone(ctx: &Ctx, _: &mut [Value]) -> R {
    let d = read(&ctx.this);
    let z = rt::new("DateTimeZone", &mut [Value::from(d.zone.clone())])?;
    Ok(z)
}

fn dt_set_timezone(ctx: &Ctx, a: &mut [Value]) -> R {
    let d = read(&ctx.this);
    let Some((off, name, ty)) = tz_of(&arg(a, 0)) else { return Err(rt::error("TypeError", "setTimezone(): Argument #1 ($timezone) must be of type DateTimeZone")) };
    changed(ctx, &d.in_zone(off, name, ty))
}

fn dt_get_offset(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Int(read(&ctx.this).off))
}

/// The interval's parts, with their sign (`invert`, and `sub`).
fn interval_parts(iv: &Value, sub: bool) -> [i64; 6] {
    let sg = if (rt::prop(iv, "invert").int() != 0) != sub { -1 } else { 1 };
    ["y", "m", "d", "h", "i", "s"].map(|k| rt::prop(iv, k).int() * sg)
}

fn add_parts(d: &Dt, p: [i64; 6]) -> Dt {
    let mut n = d.clone();
    let (y, m, dd, h, i, s) = d.local();
    n.set_local(y + p[0], m + p[1], dd + p[2], h + p[3], i + p[4], s + p[5]);
    n
}

fn dt_add(ctx: &Ctx, a: &mut [Value]) -> R {
    changed(ctx, &add_parts(&read(&ctx.this), interval_parts(&arg(a, 0), false)))
}

fn dt_sub(ctx: &Ctx, a: &mut [Value]) -> R {
    changed(ctx, &add_parts(&read(&ctx.this), interval_parts(&arg(a, 0), true)))
}

/// `$a->diff($b, $absolute = false)`: a DateInterval from `$a` to `$b`.
fn dt_diff(ctx: &Ctx, a: &mut [Value]) -> R {
    let x = read(&ctx.this);
    let mut y = read(&arg(a, 0));
    y = y.in_zone(x.off, x.zone.clone(), x.ztype);
    let (mut from, mut to, mut invert) = (x.clone(), y.clone(), 0);
    if (y.ts, y.us) < (x.ts, x.us) {
        std::mem::swap(&mut from, &mut to);
        invert = 1;
    }
    // whole months while they do not go past the later moment (a month added as PHP adds one,
    // the day rolling over), then days, hours, minutes and seconds of what is left
    let (fy, fm, ..) = from.local();
    let (ty, tm, ..) = to.local();
    let plus = |n: i64| add_parts(&from, [0, n, 0, 0, 0, 0]);
    let mut months = (ty - fy) * 12 + (tm - fm);
    while months > 0 && (plus(months).ts, plus(months).us) > (to.ts, to.us) {
        months -= 1;
    }
    let start = plus(months);
    let mut left = (to.ts - start.ts) * 1_000_000 + to.us as i64 - start.us as i64;
    let us = left % 1_000_000;
    left /= 1_000_000;
    let (yy, m) = (months / 12, months % 12);
    let (d, h, i, s) = (left / 86400, left % 86400 / 3600, left % 3600 / 60, left % 60);
    let days = ((to.ts - from.ts) * 1_000_000 + to.us as i64 - from.us as i64) / 86_400_000_000;
    let iv = rt::new("DateInterval", &mut [Value::from("PT0S")])?;
    for (k, v) in [("y", yy), ("m", m), ("d", d), ("h", h), ("i", i), ("s", s)] {
        rt::set_prop(&iv, k, Value::Int(v))?;
    }
    rt::set_prop(&iv, "f", Value::Float(us as f64 / 1e6))?;
    rt::set_prop(&iv, "invert", Value::Int(if arg(a, 1).truthy() { 0 } else { invert }))?;
    rt::set_prop(&iv, "days", Value::Int(days))?;
    Ok(iv)
}

/// Reads `$text` as `$format` says (createFromFormat): None when it does not fit.
fn from_format(format: &str, text: &str, base: &Dt) -> Option<Dt> {
    let (by, bm, bd, bh, bi, bs) = base.local();
    let mut f: [Option<i64>; 6] = [None; 6];
    let mut us: Option<u32> = None;
    let mut reset = false;
    let mut pm: Option<bool> = None;
    let mut zone: Option<(i64, String, i64)> = None;
    let mut ts: Option<i64> = None;
    let t = text.as_bytes();
    let mut i = 0;
    let fc: Vec<char> = format.chars().collect();
    let mut k = 0;
    let digits = |i: &mut usize, max: usize| -> Option<i64> {
        let st = *i;
        while *i < t.len() && *i - st < max && t[*i].is_ascii_digit() {
            *i += 1;
        }
        if *i == st {
            return None;
        }
        std::str::from_utf8(&t[st..*i]).ok()?.parse().ok()
    };
    while k < fc.len() {
        let c = fc[k];
        k += 1;
        match c {
            'Y' => {
                let neg = t.get(i) == Some(&b'-');
                if neg {
                    i += 1;
                }
                f[0] = Some(digits(&mut i, 4)? * if neg { -1 } else { 1 });
            }
            'y' => {
                let y = digits(&mut i, 2)?;
                f[0] = Some(if y < 70 { 2000 + y } else { 1900 + y });
            }
            'm' | 'n' => f[1] = Some(digits(&mut i, 2)?),
            'd' | 'j' => f[2] = Some(digits(&mut i, 2)?),
            'H' | 'G' | 'h' | 'g' => f[3] = Some(digits(&mut i, 2)?),
            'i' => f[4] = Some(digits(&mut i, 2)?),
            's' => f[5] = Some(digits(&mut i, 2)?),
            'u' => {
                let st = i;
                let n = digits(&mut i, 6)?;
                us = Some((n * 10i64.pow(6 - (i - st) as u32)) as u32);
            }
            'v' => {
                let n = digits(&mut i, 3)?;
                us = Some((n * 1000) as u32);
            }
            'A' | 'a' => {
                let w = std::str::from_utf8(t.get(i..i + 2)?).ok()?.to_ascii_lowercase();
                pm = Some(match w.as_str() {
                    "am" => false,
                    "pm" => true,
                    _ => return None,
                });
                i += 2;
            }
            'M' | 'F' | 'D' | 'l' => {
                let st = i;
                while i < t.len() && t[i].is_ascii_alphabetic() {
                    i += 1;
                }
                let w = std::str::from_utf8(&t[st..i]).ok()?.to_ascii_lowercase();
                if c == 'M' || c == 'F' {
                    f[1] = Some(month_of(&w)?);
                }
            }
            'U' => {
                let neg = t.get(i) == Some(&b'-');
                if neg {
                    i += 1;
                }
                ts = Some(digits(&mut i, 18)? * if neg { -1 } else { 1 });
            }
            'e' | 'T' | 'P' | 'O' | 'p' => {
                let st = i;
                while i < t.len() && !t[i].is_ascii_whitespace() {
                    i += 1;
                }
                let w = std::str::from_utf8(&t[st..i]).ok()?;
                zone = Some(match w {
                    "Z" | "z" => (0, "Z".into(), 2),
                    "UTC" | "GMT" => (0, w.into(), 3),
                    _ => match zone_word(w) {
                        Some(z) => z,
                        None => {
                            let off = text::zone_by_name(w)?;
                            (off, offset_text(off), 1)
                        }
                    },
                });
            }
            '!' => {
                f = [Some(1970), Some(1), Some(1), Some(0), Some(0), Some(0)];
                us = Some(0);
                reset = true;
            }
            '|' => {
                let r = [1970, 1, 1, 0, 0, 0];
                for (x, v) in f.iter_mut().zip(r) {
                    x.get_or_insert(v);
                }
                us.get_or_insert(0);
                reset = true;
            }
            '?' => i += 1,
            '*' => {
                while i < t.len() && !matches!(t[i], b' ' | b',' | b';' | b':' | b'/' | b'.' | b'-' | b'(' | b')') {
                    i += 1;
                }
            }
            '+' => i = t.len(),
            '#' => {
                if !matches!(t.get(i), Some(b';' | b':' | b'/' | b'.' | b',' | b'-' | b'(' | b')')) {
                    return None;
                }
                i += 1;
            }
            '\\' => {
                let lit = *fc.get(k)?;
                k += 1;
                let mut buf = [0u8; 4];
                let lb = lit.encode_utf8(&mut buf).as_bytes();
                if !t[i..].starts_with(lb) {
                    return None;
                }
                i += lb.len();
            }
            lit => {
                let mut buf = [0u8; 4];
                let lb = lit.encode_utf8(&mut buf).as_bytes();
                if !t[i..].starts_with(lb) {
                    return None;
                }
                i += lb.len();
            }
        }
    }
    if i < t.len() {
        return None; // trailing data
    }
    let mut d = base.clone();
    if let Some((off, name, ty)) = zone {
        d = d.in_zone(off, name, ty);
    }
    if let Some(ts) = ts {
        d.ts = ts;
        d.us = us.unwrap_or(0);
        return Some(d);
    }
    // a field not given: now's, unless `!` or `|`; a time with any of its fields given starts from 0
    let time_given = f[3].is_some() || f[4].is_some() || f[5].is_some();
    let mut h = f[3].unwrap_or(if time_given || reset { 0 } else { bh });
    if let Some(p) = pm {
        h = h % 12 + if p { 12 } else { 0 };
    }
    d.set_local(
        f[0].unwrap_or(by),
        f[1].unwrap_or(bm),
        f[2].unwrap_or(bd),
        h,
        f[4].unwrap_or(if time_given || reset { 0 } else { bi }),
        f[5].unwrap_or(if time_given || reset { 0 } else { bs }),
    );
    d.us = us.unwrap_or(if time_given || reset { 0 } else { base.us });
    Some(d)
}

fn dt_create_from_format(ctx: &Ctx, a: &mut [Value]) -> R {
    let mut base = Dt::now();
    if let Some((off, name, ty)) = tz_of(&arg(a, 2)) {
        base = base.in_zone(off, name, ty);
    }
    match from_format(&arg(a, 0).string(), &arg(a, 1).string(), &base) {
        Some(d) => make(ctx.class, &d),
        None => Ok(Value::Bool(false)),
    }
}

/// `createFromImmutable`, `createFromMutable`, `createFromInterface`: the same moment as this class.
fn dt_create_from(ctx: &Ctx, a: &mut [Value]) -> R {
    make(ctx.class, &read(&arg(a, 0)))
}

fn dt_get_last_errors(_: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Bool(false))
}

fn no_props(_: &Value) -> R {
    Ok(NULL)
}

fn no_consts(_: &str) -> Option<R> {
    None
}

fn dt_consts(n: &str) -> Option<R> {
    Some(Ok(Value::from(match n {
        "ATOM" | "RFC3339" | "W3C" => "Y-m-d\\TH:i:sP",
        "COOKIE" => "l, d-M-Y H:i:s T",
        "ISO8601" => "Y-m-d\\TH:i:sO",
        "RFC822" | "RFC1036" => "D, d M y H:i:s O",
        "RFC850" => "l, d-M-y H:i:s T",
        "RFC1123" | "RFC2822" | "RSS" => "D, d M Y H:i:s O",
        "RFC7231" => "D, d M Y H:i:s \\G\\M\\T",
        "RFC3339_EXTENDED" => "Y-m-d\\TH:i:s.vP",
        _ => return None,
    })))
}

macro_rules! m {
    ($lower:literal, $name:literal, $code:expr) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: 0, by_ref: &[], params: &[], attrs: &[] }
    };
    ($lower:literal, $name:literal, $code:expr, static) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: STATIC, by_ref: &[], params: &[], attrs: &[] }
    };
}

const DT_METHODS: &[MethodInfo] = &[
    m!("__construct", "__construct", dt_construct),
    m!("format", "format", dt_format),
    m!("modify", "modify", dt_modify),
    m!("gettimestamp", "getTimestamp", dt_get_timestamp),
    m!("settimestamp", "setTimestamp", dt_set_timestamp),
    m!("settime", "setTime", dt_set_time),
    m!("setdate", "setDate", dt_set_date),
    m!("gettimezone", "getTimezone", dt_get_timezone),
    m!("settimezone", "setTimezone", dt_set_timezone),
    m!("getoffset", "getOffset", dt_get_offset),
    m!("add", "add", dt_add),
    m!("sub", "sub", dt_sub),
    m!("diff", "diff", dt_diff),
    m!("createfromformat", "createFromFormat", dt_create_from_format, static),
    m!("createfromimmutable", "createFromImmutable", dt_create_from, static),
    m!("createfrommutable", "createFromMutable", dt_create_from, static),
    m!("createfrominterface", "createFromInterface", dt_create_from, static),
    m!("getlasterrors", "getLastErrors", dt_get_last_errors, static),
];

fn tz_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let name = arg(a, 0).string();
    let (off, shown, ty) = match zone_word(&name).or_else(|| matches!(name.as_str(), "UTC" | "GMT").then(|| (0, name.clone(), 3))) {
        Some(z) => z,
        None => match text::zone_by_name(&name) {
            Some(off) if name.starts_with(['+', '-']) => (off, offset_text(off), 1),
            Some(off) => (off, name.clone(), 3),
            None => return Err(rt::error("Exception", &format!("DateTimeZone::__construct(): Unknown or bad timezone ({name})"))),
        },
    };
    let _ = off;
    rt::set_prop(&ctx.this, "timezone_type", Value::Int(ty))?;
    rt::set_prop(&ctx.this, "timezone", Value::from(shown))?;
    Ok(NULL)
}

fn tz_get_name(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(rt::prop(&ctx.this, "timezone"))
}

fn tz_get_offset(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::Int(text::zone_by_name(&rt::prop(&ctx.this, "timezone").string()).unwrap_or(0)))
}

const TZ_METHODS: &[MethodInfo] = &[m!("__construct", "__construct", tz_construct), m!("getname", "getName", tz_get_name), m!("getoffset", "getOffset", tz_get_offset)];

/// `new DateInterval("P1Y2M3DT4H5M6S")`, `"P2W"`.
fn iv_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let spec = arg(a, 0).string();
    let bad = || rt::error("Exception", &format!("DateInterval::__construct(): Unknown or bad format ({spec})"));
    let body = spec.strip_prefix('P').ok_or_else(bad)?;
    let mut vals = [0i64; 6];
    let mut in_time = false;
    let mut num = String::new();
    let mut any = false;
    for c in body.chars() {
        match c {
            'T' => in_time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().map_err(|_| bad())?;
                num.clear();
                any = true;
                match (c, in_time) {
                    ('Y', false) => vals[0] = n,
                    ('M', false) => vals[1] = n,
                    ('W', false) => vals[2] += n * 7,
                    ('D', false) => vals[2] += n,
                    ('H', true) => vals[3] = n,
                    ('M', true) => vals[4] = n,
                    ('S', true) => vals[5] = n,
                    _ => return Err(bad()),
                }
            }
        }
    }
    if !any || !num.is_empty() {
        return Err(bad());
    }
    for (k, v) in ["y", "m", "d", "h", "i", "s"].iter().zip(vals) {
        rt::set_prop(&ctx.this, k, Value::Int(v))?;
    }
    rt::set_prop(&ctx.this, "f", Value::Float(0.0))?;
    rt::set_prop(&ctx.this, "invert", Value::Int(0))?;
    rt::set_prop(&ctx.this, "days", Value::Bool(false))?;
    Ok(NULL)
}

/// `$interval->format("%a days, %h:%I")`.
fn iv_format(ctx: &Ctx, a: &mut [Value]) -> R {
    let o = &ctx.this;
    let g = |k: &str| rt::prop(o, k).int();
    let mut out = String::new();
    let mut chars = arg(a, 0).string().chars().collect::<Vec<_>>().into_iter();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('y') => out.push_str(&g("y").to_string()),
            Some('Y') => out.push_str(&format!("{:04}", g("y"))),
            Some('m') => out.push_str(&g("m").to_string()),
            Some('M') => out.push_str(&format!("{:02}", g("m"))),
            Some('d') => out.push_str(&g("d").to_string()),
            Some('D') => out.push_str(&format!("{:02}", g("d"))),
            Some('h') => out.push_str(&g("h").to_string()),
            Some('H') => out.push_str(&format!("{:02}", g("h"))),
            Some('i') => out.push_str(&g("i").to_string()),
            Some('I') => out.push_str(&format!("{:02}", g("i"))),
            Some('s') => out.push_str(&g("s").to_string()),
            Some('S') => out.push_str(&format!("{:02}", g("s"))),
            Some('a') => {
                let d = rt::prop(o, "days");
                out.push_str(&if matches!(d, Value::Bool(false)) { "(unknown)".to_string() } else { d.int().to_string() });
            }
            Some('R') => out.push(if g("invert") != 0 { '-' } else { '+' }),
            Some('r') => {
                if g("invert") != 0 {
                    out.push('-');
                }
            }
            Some('%') => out.push('%'),
            Some(x) => {
                out.push('%');
                out.push(x);
            }
            None => out.push('%'),
        }
    }
    Ok(Value::from(out))
}

const IV_METHODS: &[MethodInfo] = &[m!("__construct", "__construct", iv_construct), m!("format", "format", iv_format)];

/// PHP's date classes, put beside rt's own.
pub static CLASSES: &[ClassInfo] = &[
    ClassInfo { name: "DateTimeInterface", parent: None, interfaces: &[], interface: true, methods: &[], consts: dt_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "DateTimeImmutable", parent: None, interfaces: &["DateTimeInterface"], interface: false, methods: DT_METHODS, consts: dt_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "DateTime", parent: None, interfaces: &["DateTimeInterface"], interface: false, methods: DT_METHODS, consts: dt_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "DateTimeZone", parent: None, interfaces: &[], interface: false, methods: TZ_METHODS, consts: no_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "DateInterval", parent: None, interfaces: &[], interface: false, methods: IV_METHODS, consts: no_consts, props: no_props, statics: |_| None, attrs: &[], hidden: &[] },
];

/// `date_create($datetime = "now")`: a DateTime, or false.
pub fn date_create(a: &[Value]) -> Value {
    rt::new("DateTime", &mut a.to_vec()).unwrap_or(Value::Bool(false))
}

/// The dates of the objects' `date` property kept as PHP shows them (for tests).
pub fn shown(o: &Value) -> Array {
    let mut a = Array::new();
    for k in ["date", "timezone_type", "timezone"] {
        a.set(k.into(), rt::prop(o, k));
    }
    a
}
