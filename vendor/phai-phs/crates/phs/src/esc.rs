//! Escaping by place (docs/phs.md 5). The compiler decides the place of every `<?= ?>`; these
//! write the value for it. Nothing here trusts the value.

use std::fmt::{self, Write as _};

/// Writes text as HTML text or a quoted attribute value: `& < > " '` become entities.
pub(crate) struct Text<'a>(pub &'a mut Vec<u8>);

impl fmt::Write for Text<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        text_into(s, self.0);
        Ok(())
    }
}

/// The bytes HTML text must not carry as they are (`&` `<` `>` `"` `'`, and NUL), by byte.
const NEEDS: [bool; 256] = {
    let mut t = [false; 256];
    t[b'&' as usize] = true;
    t[b'<' as usize] = true;
    t[b'>' as usize] = true;
    t[b'"' as usize] = true;
    t[b'\'' as usize] = true;
    t[0] = true;
    t
};

const ONES: u64 = 0x0101_0101_0101_0101;
const HIGHS: u64 = 0x8080_8080_8080_8080;

/// Whether any of the 8 bytes of `w` may be one of [`NEEDS`]: never a false "no". Two looks, each a
/// few instructions for 8 bytes at once: a byte of 0x40 or more is never one (Thai text is all
/// 0x80 and up), then a byte equal to each of the six. A "yes" may be wrong (a borrow between
/// bytes); the bytes are then looked at one by one.
#[inline]
fn may_need(w: u64) -> bool {
    // a byte below 0x40 (n <= 128: exact enough, never a missed one)
    if w.wrapping_sub(ONES * 0x40) & !w & HIGHS == 0 {
        return false;
    }
    let zero = |v: u64| v.wrapping_sub(ONES) & !v & HIGHS != 0;
    zero(w ^ (ONES * b'&' as u64)) || zero(w ^ (ONES * b'<' as u64)) || zero(w ^ (ONES * b'>' as u64)) || zero(w ^ (ONES * b'"' as u64)) || zero(w ^ (ONES * b'\'' as u64)) || zero(w)
}

#[inline]
fn replacement(b: u8) -> &'static [u8] {
    match b {
        b'&' => b"&amp;",
        b'<' => b"&lt;",
        b'>' => b"&gt;",
        b'"' => b"&quot;",
        b'\'' => b"&#39;",
        _ => b"\xef\xbf\xbd", // NUL: U+FFFD, as the tokenizer would make it
    }
}

/// `s` as HTML text onto the end of `out`: 8 bytes at a time while none needs escaping, and the
/// clean runs copied whole (escape was 10 % of a page of 100 rows, perf 2026-12-13).
pub fn text_into(s: &str, out: &mut Vec<u8>) {
    let b = s.as_bytes();
    let mut from = 0;
    let mut i = 0;
    let one = |i: usize, from: &mut usize, out: &mut Vec<u8>| {
        let c = b[i];
        if NEEDS[c as usize] {
            out.extend_from_slice(&b[*from..i]);
            out.extend_from_slice(replacement(c));
            *from = i + 1;
        }
    };
    while let Some(chunk) = b.get(i..i + 8) {
        let w = u64::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7]]);
        if may_need(w) {
            for j in i..i + 8 {
                one(j, &mut from, out);
            }
        }
        i += 8;
    }
    for j in i..b.len() {
        one(j, &mut from, out);
    }
    out.extend_from_slice(&b[from..]);
}

/// A value as HTML text, in a `String` (for code outside pages).
pub fn text(v: &(impl fmt::Display + ?Sized)) -> String {
    let mut out = Vec::new();
    let _ = write!(Text(&mut out), "{v}");
    String::from_utf8(out).unwrap_or_default()
}

/// One part of a URL (a path segment, a query value, a fragment), percent-encoded as RFC 3986 2.1
/// says: everything but the unreserved `A-Z a-z 0-9 - . _ ~` becomes `%XX` of its UTF-8 bytes. The
/// result is plain ASCII with no `&`, `<`, `"` or `'`, so it is safe in an HTML attribute as it is.
pub fn url_part(s: &str, out: &mut Vec<u8>) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b);
        } else {
            out.extend_from_slice(&[b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]]);
        }
    }
}

/// Whether a URL may be put in `href`/`src`/`action`: not `javascript:`, `data:` or `vbscript:`,
/// read the way the WHATWG URL parser reads a scheme (leading C0 controls and spaces dropped,
/// tabs and line breaks anywhere dropped, case ignored).
pub fn url_allowed(url: &str) -> bool {
    scheme_of(url) != Scheme::Bad
}

/// The scheme a browser reads at the start of a URL: leading spaces and controls skipped, tabs and
/// line breaks anywhere ignored (as the URL standard does), a letter then letters, digits, `+ - .`
/// up to the first `:`. Read in place, nothing made: it runs for every link of every page.
#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Scheme {
    /// none: a path such as `a/b:c`, `?x=1:2`, or no `:` at all
    None,
    Other,
    /// `javascript:`, `data:`, `vbscript:`, any case
    Bad,
}

fn url_chars(url: &str) -> impl Iterator<Item = char> + '_ {
    url.trim_start_matches(|c: char| c <= ' ').chars().filter(|c| !matches!(c, '\t' | '\n' | '\r'))
}

fn scheme_of(url: &str) -> Scheme {
    let mut low = [0u8; 10];
    let mut n = 0usize;
    for c in url_chars(url) {
        if c == ':' {
            if n == 0 {
                return Scheme::None;
            }
            let word = &low[..n.min(10)];
            return if n <= 10 && matches!(word, b"javascript" | b"data" | b"vbscript") { Scheme::Bad } else { Scheme::Other };
        }
        let ok = if n == 0 { c.is_ascii_alphabetic() } else { c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.') };
        if !ok {
            return Scheme::None;
        }
        if n < 10 {
            low[n] = c.to_ascii_lowercase() as u8;
        }
        n += 1;
    }
    Scheme::None
}

/// Whether a URL leads away from this site (`https://...`, `//...`, `/\...`, any scheme), read as
/// [`url_allowed`] reads it: a form sent there must never carry this visitor's CSRF token.
pub fn url_goes_elsewhere(url: &str) -> bool {
    // a browser reads `\` as `/` in http(s) URLs: `/\evil` and `\\evil` are `//evil`
    let mut start = url_chars(url);
    if matches!((start.next(), start.next()), (Some('/' | '\\'), Some('/' | '\\'))) {
        return true;
    }
    scheme_of(url) != Scheme::None
}

/// A value as JSON, the form it takes inside `<script>` (docs/phs.md 5). `<`, `>`, `&`, U+2028
/// and U+2029 are written as `\uXXXX`, so `</script>` and `<!--` can never appear.
pub trait ToJson {
    fn to_json(&self, out: &mut String);
}

pub fn json_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // ` and $ end or open a template literal, / a regular expression or a comment: as
            // \u escapes the string is the same JSON and inert wherever a script reader put it
            '<' | '>' | '&' | '\'' | '`' | '$' | '/' | '\u{2028}' | '\u{2029}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl ToJson for str {
    fn to_json(&self, out: &mut String) {
        json_string(self, out)
    }
}
impl ToJson for String {
    fn to_json(&self, out: &mut String) {
        json_string(self, out)
    }
}
impl ToJson for bool {
    fn to_json(&self, out: &mut String) {
        out.push_str(if *self { "true" } else { "false" })
    }
}
impl ToJson for char {
    fn to_json(&self, out: &mut String) {
        json_string(self.encode_utf8(&mut [0; 4]), out)
    }
}
macro_rules! json_int {
    ($($t:ty)*) => {$(
        impl ToJson for $t {
            fn to_json(&self, out: &mut String) {
                let _ = write!(out, "{}", self);
            }
        }
    )*};
}
json_int!(i8 i16 i32 i64 i128 isize u8 u16 u32 u64 u128 usize);
macro_rules! json_float {
    ($($t:ty)*) => {$(
        impl ToJson for $t {
            fn to_json(&self, out: &mut String) {
                if self.is_finite() {
                    let _ = write!(out, "{}", self);
                } else {
                    out.push_str("null"); // JSON has no NaN or Infinity
                }
            }
        }
    )*};
}
json_float!(f32 f64);
impl<T: ToJson + ?Sized> ToJson for &T {
    fn to_json(&self, out: &mut String) {
        (**self).to_json(out)
    }
}
impl<T: ToJson> ToJson for Option<T> {
    fn to_json(&self, out: &mut String) {
        match self {
            Some(v) => v.to_json(out),
            None => out.push_str("null"),
        }
    }
}
impl<T: ToJson> ToJson for [T] {
    fn to_json(&self, out: &mut String) {
        out.push('[');
        for (i, v) in self.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            v.to_json(out);
        }
        out.push(']');
    }
}
impl<T: ToJson> ToJson for Vec<T> {
    fn to_json(&self, out: &mut String) {
        self.as_slice().to_json(out)
    }
}
impl<T: ToJson, const N: usize> ToJson for [T; N] {
    fn to_json(&self, out: &mut String) {
        self.as_slice().to_json(out)
    }
}
impl<K: AsRef<str>, V: ToJson> ToJson for std::collections::BTreeMap<K, V> {
    fn to_json(&self, out: &mut String) {
        object(self.iter().map(|(k, v)| (k.as_ref(), v as &dyn ToJson)), out)
    }
}
impl<K: AsRef<str>, V: ToJson> ToJson for std::collections::HashMap<K, V> {
    fn to_json(&self, out: &mut String) {
        // in key order, so a page is the same every time
        let mut pairs: Vec<_> = self.iter().map(|(k, v)| (k.as_ref(), v as &dyn ToJson)).collect();
        pairs.sort_by(|a, b| a.0.cmp(b.0));
        object(pairs.into_iter(), out)
    }
}
impl ToJson for () {
    fn to_json(&self, out: &mut String) {
        out.push_str("null")
    }
}
impl ToJson for crate::Html {
    fn to_json(&self, out: &mut String) {
        json_string(self.as_str(), out)
    }
}

/// `{"name":value,...}`.
pub fn object<'a>(pairs: impl Iterator<Item = (&'a str, &'a dyn ToJson)>, out: &mut String) {
    out.push('{');
    for (i, (k, v)) in pairs.enumerate() {
        if i > 0 {
            out.push(',');
        }
        json_string(k, out);
        out.push(':');
        v.to_json(out);
    }
    out.push('}');
}

/// A value as JSON, in a `String`.
pub fn json(v: &(impl ToJson + ?Sized)) -> String {
    let mut s = String::new();
    v.to_json(&mut s);
    s
}

/// `ToJson` for a struct, field by field: `phs::impl_json!(Product { name, price });`
#[macro_export]
macro_rules! impl_json {
    ($t:ident { $($f:ident),* $(,)? }) => {
        impl $crate::ToJson for $t {
            fn to_json(&self, out: &mut String) {
                let pairs: &[(&str, &dyn $crate::ToJson)] = &[$((stringify!($f), &self.$f)),*];
                $crate::esc::object(pairs.iter().map(|(k, v)| (*k, *v)), out)
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The 8-at-a-time escape writes exactly what one byte at a time writes: every length up to
    /// 40, each special byte at every place, Thai, and pseudo-random mixes.
    #[test]
    fn eight_at_a_time_is_the_same() {
        fn slow(s: &str) -> Vec<u8> {
            let mut o = Vec::new();
            for &c in s.as_bytes() {
                if NEEDS[c as usize] { o.extend_from_slice(replacement(c)) } else { o.push(c) }
            }
            o
        }
        let check = |s: &str| {
            let mut o = Vec::new();
            text_into(s, &mut o);
            assert_eq!(o, slow(s), "{s:?}");
        };
        for n in 0..40 {
            let base = "a".repeat(n);
            check(&base);
            for at in 0..=n {
                for sp in ["&", "<", ">", "\"", "'", "\0", " ", "?", "@", "\u{7f}", "ไ"] {
                    check(&format!("{}{sp}{}", &base[..at], &base[at..]));
                }
            }
        }
        check("ไผ่ <b>ไทย</b> & 'เดียว' \"คู่\" ๑๒๓ 1,234.50 บาท");
        let mut seed = 7u32;
        let pick = ["a", "ก", "<", "&", "\"", "'", ">", "\0", " ", "9", "?", "~", "\u{80}", "€", "😀"];
        for _ in 0..2000 {
            let mut s = String::new();
            for _ in 0..(seed % 50) {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                s.push_str(pick[seed as usize % pick.len()]);
            }
            check(&s);
        }
    }

    /// Known attack strings (OWASP's XSS filter evasion list, the parts that matter to
    /// escaping): none may leave the place it was put in.
    pub const XSS: [&str; 22] = [
        "<script>alert(1)</script>",
        "\"><script>alert(1)</script>",
        "'><img src=x onerror=alert(1)>",
        "\" onmouseover=\"alert(1)",
        "' onfocus='alert(1)' autofocus='",
        "javascript:alert(1)",
        "JaVaScRiPt:alert(1)",
        " \t\njavascript:alert(1)",
        "java\tscript:alert(1)",
        "java\nscript:alert(1)",
        "\u{1}javascript:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==",
        "DATA:text/html,<script>alert(1)</script>",
        "</script><script>alert(1)</script>",
        "</SCRIPT ><script>alert(1)</script>",
        "<!--<script>",
        "\u{2028}alert(1)",
        "&lt;script&gt;",
        "<svg/onload=alert(1)>",
        "\u{0}<script>",
        "`${alert(1)}`",
    ];

    #[test]
    fn text_has_no_markup_left() {
        for x in XSS {
            let t = text(x);
            assert!(!t.contains('<') && !t.contains('>') && !t.contains('"') && !t.contains('\''), "{x} -> {t}");
            assert!(!t.contains('\0'));
        }
        assert_eq!(text("ไผ่ & <b>"), "ไผ่ &amp; &lt;b&gt;");
    }

    #[test]
    fn urls() {
        for x in XSS.iter().filter(|x| x.trim_start_matches(|c: char| c <= ' ').to_ascii_lowercase().replace(['\t', '\n'], "").starts_with(|c: char| c == 'j' || c == 'v' || c == 'd')) {
            assert!(!url_allowed(x), "{x:?} must not pass");
        }
        for ok in ["/p/42", "https://phai.example/ไผ่", "mailto:a@b.c", "tel:+66", "?q=a:b", "a/b:c", "#top", "", "http://x/?u=javascript:1"] {
            assert!(url_allowed(ok), "{ok}");
        }
    }

    #[test]
    fn a_url_part_cannot_add_parameters() {
        let enc = |s: &str| {
            let mut o = Vec::new();
            url_part(s, &mut o);
            String::from_utf8(o).unwrap()
        };
        // Opus's review, 2026-12-12: HTML escaping alone let "a&admin=1" become a second parameter
        assert_eq!(enc("a&admin=1"), "a%26admin%3D1");
        assert_eq!(enc("../x/?y#z"), "..%2Fx%2F%3Fy%23z");
        assert_eq!(enc("ไผ่ 1"), "%E0%B9%84%E0%B8%9C%E0%B9%88%201");
        assert_eq!(enc("\"><script>"), "%22%3E%3Cscript%3E");
        assert_eq!(enc("Az09-._~"), "Az09-._~");
    }

    #[test]
    fn json_is_inert_in_templates_regexes_and_comments() {
        // the audit of 2026-12-12: inside a template literal "${...}" ran, inside a regular
        // expression or a comment a / could end it
        let j = json("${alert(document.domain)}`*/ /x/");
        assert!(!j.contains(['`', '$', '/']), "{j}");
        assert_eq!(j, r#""\u0024{alert(document.domain)}\u0060*\u002f \u002fx\u002f""#);
    }

    #[test]
    fn json_never_closes_the_script() {
        for x in XSS {
            let j = json(x);
            let lower = j.to_ascii_lowercase();
            assert!(!lower.contains("</script") && !lower.contains("<!--") && !j.contains('\u{2028}') && !j.contains('<'), "{x} -> {j}");
        }
        assert_eq!(json(&vec![Some(1.5), None]), "[1.5,null]");
        assert_eq!(json(&f64::NAN), "null");
        assert_eq!(json("ไผ่\"\\"), "\"ไผ่\\\"\\\\\"");
        struct P {
            name: String,
            price: u32,
        }
        impl_json!(P { name, price });
        assert_eq!(json(&P { name: "ก".into(), price: 5 }), "{\"name\":\"ก\",\"price\":5}");
    }
}
