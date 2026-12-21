//! Thai date and time, in Thailand (UTC+7) with the Buddhist year: a menu bar's clock
//! (`ส. 6 ธ.ค.  14:05`), a day's words (`6 ธ.ค. 2569`, `วันเสาร์ที่ 6 ธันวาคม 2569`). Drawn by hand in
//! phai-display's shell first (phai-os's request 6); here every Phai program has it. No clock is
//! read here: the program gives the seconds since 1970, so a test gives any day.

/// The days of the week, from Sunday.
pub const DAYS: [&str; 7] = ["อาทิตย์", "จันทร์", "อังคาร", "พุธ", "พฤหัสบดี", "ศุกร์", "เสาร์"];
pub const DAYS_SHORT: [&str; 7] = ["อา.", "จ.", "อ.", "พ.", "พฤ.", "ศ.", "ส."];
pub const MONTHS: [&str; 12] = ["มกราคม", "กุมภาพันธ์", "มีนาคม", "เมษายน", "พฤษภาคม", "มิถุนายน", "กรกฎาคม", "สิงหาคม", "กันยายน", "ตุลาคม", "พฤศจิกายน", "ธันวาคม"];
pub const MONTHS_SHORT: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];
/// The same in English, for a form shown in English.
pub const DAYS_EN: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
pub const MONTHS_EN: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// A moment in Thailand's time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct When {
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    /// 0 is Sunday.
    pub weekday: usize,
    /// 1 to 31.
    pub day: u32,
    /// 0 is January.
    pub month: usize,
    /// The Christian year (2026).
    pub year: i64,
}

impl When {
    /// From seconds since 1970 (UTC), in Thailand (UTC+7, no summer time). Any second, before 1970
    /// too.
    pub fn from_unix(secs: i64) -> When {
        When::from_unix_in(secs, 7 * 3600)
    }

    /// From seconds since 1970 (UTC), `offset` seconds from UTC: the machine's own time zone, as
    /// the program reads it (phai-display reads /etc/localtime; -12 h to +14 h, half and quarter
    /// hours too). The words stay Thai and the year Buddhist wherever the machine is.
    pub fn from_unix_in(secs: i64, offset: i32) -> When {
        let t = secs.saturating_add(offset as i64);
        let days = t.div_euclid(86400);
        let sod = t.rem_euclid(86400);
        // the civil day from the days since 1970 (H. Hinnant's algorithm)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        When { hour: (sod / 3600) as u32, minute: (sod / 60 % 60) as u32, second: (sod % 60) as u32, weekday: (days + 4).rem_euclid(7) as usize, day: d as u32, month: (m - 1) as usize, year: y }
    }

    /// The Buddhist year (2569 for 2026).
    pub fn year_be(&self) -> i64 {
        self.year + 543
    }

    /// A menu bar's clock: `ส. 6 ธ.ค.  14:05` (two spaces before the time, as phai-display has it).
    pub fn clock(&self) -> String {
        format!("{} {} {}  {:02}:{:02}", DAYS_SHORT[self.weekday], self.day, MONTHS_SHORT[self.month], self.hour, self.minute)
    }

    /// The clock in English: `Sat 6 Dec  14:05`.
    pub fn clock_en(&self) -> String {
        format!("{} {} {}  {:02}:{:02}", DAYS_EN[self.weekday], self.day, MONTHS_EN[self.month], self.hour, self.minute)
    }

    /// A day, short: `6 ธ.ค. 2569`.
    pub fn day_words(&self) -> String {
        format!("{} {} {}", self.day, MONTHS_SHORT[self.month], self.year_be())
    }

    /// A day in full: `วันเสาร์ที่ 6 ธันวาคม 2569`.
    pub fn long_words(&self) -> String {
        format!("วัน{}ที่ {} {} {}", DAYS[self.weekday], self.day, MONTHS[self.month], self.year_be())
    }

    /// Seconds until the clock's minute turns (1 to 60): when a program should draw its clock again.
    pub fn till_next_minute(&self) -> u32 {
        60 - self.second
    }
}

/// A menu bar's clock for `secs` since 1970: `ส. 6 ธ.ค.  14:05`.
pub fn clock(secs: i64) -> String {
    When::from_unix(secs).clock()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thai_time_on_known_days() {
        // 2026-12-06 07:05:09 UTC is a Sunday, 14:05 in Thailand
        let w = When::from_unix(1_796_540_709);
        assert_eq!((w.year, w.month, w.day, w.weekday, w.hour, w.minute, w.second), (2026, 11, 6, 0, 14, 5, 9));
        assert_eq!(w.clock(), "อา. 6 ธ.ค.  14:05");
        assert_eq!(w.clock_en(), "Sun 6 Dec  14:05");
        assert_eq!(w.day_words(), "6 ธ.ค. 2569");
        assert_eq!(w.long_words(), "วันอาทิตย์ที่ 6 ธันวาคม 2569");
        assert_eq!(w.till_next_minute(), 51);
        // 1970-01-01 00:00 UTC: Thursday, 07:00 in Thailand
        let w = When::from_unix(0);
        assert_eq!((w.year_be(), w.month, w.day, w.weekday, w.hour), (2513, 0, 1, 4, 7));
        // 17:00 UTC on 31 December is already the new year in Thailand
        let w = When::from_unix(1_798_736_400);
        assert_eq!((w.year, w.month, w.day, w.hour), (2027, 0, 1, 0));
        // a leap day, and a day before 1970
        let w = When::from_unix(951_782_400);
        assert_eq!((w.year, w.month, w.day), (2000, 1, 29));
        let w = When::from_unix(-86_400);
        assert_eq!((w.year, w.month, w.day, w.weekday), (1969, 11, 31, 3));
        // the ends of time do not overflow
        let _ = When::from_unix(i64::MAX);
        let _ = When::from_unix(i64::MIN);
        let _ = When::from_unix_in(i64::MIN, i32::MIN);
        let _ = When::from_unix_in(i64::MAX, i32::MAX);
    }

    /// Another time zone: London (0), New York in winter (-5 h, the day before), Kathmandu (+5:45).
    #[test]
    fn time_in_the_machine_s_own_zone() {
        // 2026-12-06 03:05:09 UTC
        let s = 1_796_526_309;
        assert_eq!(When::from_unix_in(s, 7 * 3600), When::from_unix(s));
        let w = When::from_unix_in(s, 0);
        assert_eq!((w.day, w.hour, w.minute, w.weekday), (6, 3, 5, 0));
        let w = When::from_unix_in(s, -5 * 3600);
        assert_eq!((w.day, w.hour, w.weekday), (5, 22, 6), "Saturday evening");
        let w = When::from_unix_in(s, 5 * 3600 + 45 * 60);
        assert_eq!((w.hour, w.minute), (8, 50));
        assert_eq!(w.clock(), "อา. 6 ธ.ค.  08:50");
    }
}
