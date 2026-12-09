//! Wall-clock minutes: minutes since 1970-01-01 00:00 as the clock on the wall says them (the
//! local offset already added), and their date, time and day of the week. The calendar itself is
//! phai-sys's (`tz::days_from_civil`, `tz::civil_from_days`).

use phai_sys::tz::{civil_from_days, days_from_civil};

/// One wall-clock minute, read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wall {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    /// 0-6, Sunday 0
    pub weekday: u32,
}

/// The wall-clock minute `m` read.
pub fn wall(m: i64) -> Wall {
    let days = m.div_euclid(1440);
    let t = m.rem_euclid(1440) as u32;
    let (year, month, day) = civil_from_days(days);
    Wall { year, month, day, hour: t / 60, minute: t % 60, weekday: weekday(days) }
}

/// The day of the week of a day from 1970-01-01, Sunday 0 (1970-01-01 was a Thursday).
pub fn weekday(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

/// The wall-clock minute of a date and time.
pub fn minute_of(year: i64, month: u32, day: u32, hour: u32, minute: u32) -> i64 {
    days_from_civil(year, i64::from(month), i64::from(day)) * 1440 + i64::from(hour) * 60 + i64::from(minute)
}

/// `2026-12-09 02:00`
pub fn text(m: i64) -> String {
    let w = wall(m);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", w.year, w.month, w.day, w.hour, w.minute)
}
