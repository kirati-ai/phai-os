//! What every page sees for Thai: money, dates in the Buddhist era, Thai digits (docs/phs.md 4).

use std::borrow::Borrow;
use std::fmt::Display;

/// A number of any kind, as money: `baht(1234.5)` is `1,234.50 บาท`.
pub trait Money {
    /// The amount in satang, rounded half away from zero.
    fn satang(&self) -> i128;
}

macro_rules! money_int {
    ($($t:ty)*) => {$(
        impl Money for $t {
            fn satang(&self) -> i128 {
                // past what satang can hold (an i128 near its end): the largest, never a panic
                (*self as i128).saturating_mul(100)
            }
        }
    )*};
}
money_int!(i8 i16 i32 i64 i128 isize u8 u16 u32 u64 usize);

impl Money for f64 {
    fn satang(&self) -> i128 {
        if self.is_finite() {
            let r = (self * 100.0).round();
            // through i64 when it fits (one instruction; as i128 is a call): the same number
            if r.abs() < 9.0e18 { r as i64 as i128 } else { r as i128 }
        } else {
            0
        }
    }
}
impl Money for f32 {
    fn satang(&self) -> i128 {
        (*self as f64).satang()
    }
}
impl<T: Money + ?Sized> Money for &T {
    fn satang(&self) -> i128 {
        (**self).satang()
    }
}

/// `1,234.50 บาท`; `-5.00 บาท`. A [`MoneyText`]: shown as a string is, made on the stack.
#[inline]
pub fn baht(n: impl Money) -> MoneyText {
    MoneyText::of(n.satang(), " บาท".as_bytes())
}

/// `1,234.50`, without the word.
#[inline]
pub fn money(n: impl Money) -> MoneyText {
    MoneyText::of(n.satang(), b"")
}

/// What [`baht`] and [`money`] give: the text, made on the stack (no allocation: they run for
/// every row of every price list). Used where a string is: `<?= baht(x) ?>`, `format!("{}", ..)`,
/// `.to_string()`, `==` with a `&str` or `String`, every `&str` method through `Deref`;
/// `String::from(m)` or `.into()` where a `String` is wanted.
#[derive(Clone, Copy)]
pub struct MoneyText {
    // the most there can be: "-", 39 digits, 12 commas, ".00" (55) and " บาท" (10)
    buf: [u8; 72],
    len: u8,
}

impl MoneyText {
    // inline, so the text is made where it is used, not copied out (72 bytes, every row)
    #[inline]
    fn of(satang: i128, word: &[u8]) -> MoneyText {
        let mut m = MoneyText { buf: [0; 72], len: 0 };
        if satang < 0 {
            m.push(b"-");
        }
        let s = satang.unsigned_abs();
        // the most an i128 has: 39 digits and 12 commas
        let mut buf = [0u8; 56];
        let mut at = buf.len();
        let (mut whole, cents) = match u64::try_from(s) {
            // u64 division is a single instruction; u128 a call
            Ok(v) => ((v / 100) as u128, (v % 100) as u8),
            Err(_) => (s / 100, (s % 100) as u8),
        };
        at -= 3;
        buf[at] = b'.';
        buf[at + 1] = b'0' + cents / 10;
        buf[at + 2] = b'0' + cents % 10;
        let mut n = 0;
        loop {
            if n > 0 && n % 3 == 0 {
                at -= 1;
                buf[at] = b',';
            }
            at -= 1;
            buf[at] = b'0' + (whole % 10) as u8;
            whole /= 10;
            n += 1;
            if whole == 0 {
                break;
            }
        }
        m.push(&buf[at..]);
        m.push(word);
        m
    }

    #[inline]
    fn push(&mut self, b: &[u8]) {
        let at = self.len as usize;
        // never past the end: the sizes above are the most there can be
        let n = b.len().min(self.buf.len() - at);
        self.buf[at..at + n].copy_from_slice(&b[..n]);
        self.len = (at + n) as u8;
    }

    /// The text's bytes: ASCII digits, `-`, `,`, `.` and the word บาท, so never anything that
    /// HTML needs escaped (the page writes them as they are: `phs_put!`).
    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.len as usize]
    }

    pub fn as_str(&self) -> &str {
        // only whole UTF-8 characters were pushed
        std::str::from_utf8(self.as_bytes()).unwrap_or_default()
    }
}

impl std::ops::Deref for MoneyText {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for MoneyText {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl Display for MoneyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.pad(self.as_str())
    }
}

impl std::fmt::Debug for MoneyText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_str(), f)
    }
}

impl From<MoneyText> for String {
    fn from(m: MoneyText) -> String {
        m.as_str().to_string()
    }
}

impl PartialEq for MoneyText {
    fn eq(&self, o: &MoneyText) -> bool {
        self.as_bytes() == o.as_bytes()
    }
}
impl Eq for MoneyText {}
impl PartialEq<str> for MoneyText {
    fn eq(&self, o: &str) -> bool {
        self.as_str() == o
    }
}
impl PartialEq<&str> for MoneyText {
    fn eq(&self, o: &&str) -> bool {
        self.as_str() == *o
    }
}
impl PartialEq<String> for MoneyText {
    fn eq(&self, o: &String) -> bool {
        self.as_str() == o
    }
}
impl PartialEq<MoneyText> for &str {
    fn eq(&self, o: &MoneyText) -> bool {
        *self == o.as_str()
    }
}
impl PartialEq<MoneyText> for String {
    fn eq(&self, o: &MoneyText) -> bool {
        self == o.as_str()
    }
}

/// Arabic digits written as Thai: `๑๒๓`.
pub fn thai_digits(v: impl Display) -> String {
    v.to_string().chars().map(|c| if c.is_ascii_digit() { char::from_u32('๐' as u32 + (c as u32 - '0' as u32)).unwrap() } else { c }).collect()
}

/// Thai digits read back as Arabic (forms people fill in with Thai digits).
pub fn arabic_digits(s: &str) -> String {
    s.chars().map(|c| if ('๐'..='๙').contains(&c) { char::from_u32('0' as u32 + (c as u32 - '๐' as u32)).unwrap() } else { c }).collect()
}

const MONTHS: [&str; 12] = ["มกราคม", "กุมภาพันธ์", "มีนาคม", "เมษายน", "พฤษภาคม", "มิถุนายน", "กรกฎาคม", "สิงหาคม", "กันยายน", "ตุลาคม", "พฤศจิกายน", "ธันวาคม"];
const MONTHS_SHORT: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];

/// A day as Thai write it: `thai_date(2026, 12, 12)` is `12 ธันวาคม 2569`. A month out of 1-12
/// is written as it is, never a panic.
pub fn thai_date(year: impl Borrow<i64>, month: impl Borrow<u32>, day: impl Borrow<u32>) -> String {
    let (year, month, day) = (*year.borrow(), *month.borrow(), *day.borrow());
    match MONTHS.get((month as usize).wrapping_sub(1)) {
        Some(m) => format!("{day} {m} {}", year + 543),
        None => format!("{day}/{month}/{}", year + 543),
    }
}

/// `12 ธ.ค. 69`.
pub fn thai_date_short(year: impl Borrow<i64>, month: impl Borrow<u32>, day: impl Borrow<u32>) -> String {
    let (year, month, day) = (*year.borrow(), *month.borrow(), *day.borrow());
    match MONTHS_SHORT.get((month as usize).wrapping_sub(1)) {
        Some(m) => format!("{day} {m} {:02}", (year + 543).rem_euclid(100)),
        None => format!("{day}/{month}/{}", year + 543),
    }
}

/// A moment (seconds since 1970, UTC) as a Thai date in Thailand's time (UTC+7).
pub fn thai_date_of(unix: impl Borrow<i64>) -> String {
    let unix = *unix.borrow();
    let days = (unix + 7 * 3600).div_euclid(86_400);
    let (y, m, d) = phai_http::date::civil_from_days(days);
    thai_date(y, m, d)
}

/// Words the page shows, through the site's translations when there are any (today: as written).
pub fn t(s: &str) -> &str {
    s
}

/// `t!("...")`, the one macro a page may use.
#[macro_export]
macro_rules! t {
    ($s:expr) => {
        $crate::t($s)
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money_and_dates() {
        assert_eq!(baht(1234.5), "1,234.50 บาท");
        assert_eq!(baht(1_000_000u32), "1,000,000.00 บาท");
        assert_eq!(baht(-5), "-5.00 บาท");
        assert_eq!(baht(0.005), "0.01 บาท");
        assert_eq!(baht(f64::NAN), "0.00 บาท");
        assert_eq!(money(&999i64), "999.00");
        assert_eq!(money(0), "0.00");
        assert_eq!(money(100), "100.00");
        assert_eq!(money(1000), "1,000.00");
        assert_eq!(money(-1234567.891), "-1,234,567.89");
        assert_eq!(money(i64::MIN), "-9,223,372,036,854,775,808.00");
        assert_eq!(money(u64::MAX), "18,446,744,073,709,551,615.00");
        assert_eq!(money(i128::MAX / 100), "1,701,411,834,604,692,317,316,873,037,158,841,057.00");
        assert_eq!(money(i128::MIN / 100), "-1,701,411,834,604,692,317,316,873,037,158,841,057.00");
        // through i64 and past it, the same satang
        for x in [0.0, -0.0, 0.005, -0.005, 1e16, -1e16, 9.1e16, 9.3e16, 1e17, 1.5e30, -1.5e30, 92_233_720_368_547_758.0, 92_233_720_368_547_759.0] {
            let r = (x * 100.0f64).round();
            assert_eq!(x.satang(), r as i128, "{x}");
        }
        // past i128 / 100 the satang saturate: the longest there is, whole, with its word
        assert_eq!(baht(i128::MIN), "-1,701,411,834,604,692,317,316,873,037,158,841,057.28 บาท");
        assert_eq!(baht(f64::MAX), "1,701,411,834,604,692,317,316,873,037,158,841,057.27 บาท");
        // used as a string is
        let s: String = baht(1234.5).into();
        assert_eq!(s, "1,234.50 บาท");
        assert_eq!(baht(1234.5).to_string(), s);
        assert_eq!(format!("[{:>14}]", money(5)), "[          5.00]");
        assert_eq!(format!("{:?}", money(5)), "\"5.00\"");
        assert!(baht(2).ends_with("บาท") && baht(2).len() == "2.00 บาท".len());
        assert!("3.00" == money(3) && s == baht(1234.5));
        assert_eq!(thai_digits(2569), "๒๕๖๙");
        assert_eq!(arabic_digits("๑,๒๓๔"), "1,234");
        assert_eq!(thai_date(2026, 12, 12), "12 ธันวาคม 2569");
        assert_eq!(thai_date_short(2026, 1, 2), "2 ม.ค. 69");
        assert_eq!(thai_date(2026, 13, 1), "1/13/2569");
        assert_eq!(thai_date_of(1_765_558_800 - 3600 * 7 + 3600 * 7), thai_date_of(1_765_558_800));
        assert_eq!(thai_date_of(0), "1 มกราคม 2513");
        // a page's fields are references: these take them as they are
        let (y, m, d, u) = (2026i64, 12u32, 12u32, 0i64);
        assert_eq!(thai_date(&y, &m, &d), thai_date(y, m, d));
        assert_eq!(thai_date_of(&u), thai_date_of(u));
        assert_eq!(t!("ไผ่"), "ไผ่");
    }
}
