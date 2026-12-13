//! IMAP's grammar (RFC 9051 9, RFC 3501 9), both ways: a command's arguments read from its
//! bytes (literals already in them), and strings, lists and dates written. Also modified UTF-7
//! for folder names (RFC 3501 5.1.3), sequence sets, FETCH items and SEARCH keys.

use std::fmt::Write as _;

/// A command's arguments, read left to right.
pub struct Args<'a> {
    b: &'a [u8],
    pub at: usize,
}

pub type R<T> = Result<T, String>;

fn atom_char(c: u8) -> bool {
    c > 0x20 && c < 0x7f && !matches!(c, b'(' | b')' | b'{' | b'%' | b'*' | b'"' | b'\\' | b']')
}

impl<'a> Args<'a> {
    pub fn new(b: &'a [u8]) -> Args<'a> {
        Args { b, at: 0 }
    }

    pub fn done(&self) -> bool {
        self.at >= self.b.len()
    }

    pub fn peek(&self) -> Option<u8> {
        self.b.get(self.at).copied()
    }

    pub fn rest(&self) -> &'a [u8] {
        &self.b[self.at.min(self.b.len())..]
    }

    pub fn sp(&mut self) -> R<()> {
        if self.peek() == Some(b' ') {
            self.at += 1;
            Ok(())
        } else {
            Err("a space was expected".into())
        }
    }

    /// A space then more, or the end.
    pub fn more(&mut self) -> bool {
        if self.peek() == Some(b' ') {
            self.at += 1;
            true
        } else {
            false
        }
    }

    pub fn end(&self) -> R<()> {
        if self.done() {
            Ok(())
        } else {
            Err(format!("unexpected: {}", String::from_utf8_lossy(&self.rest()[..self.rest().len().min(40)])))
        }
    }

    pub fn eat(&mut self, c: u8) -> R<()> {
        if self.peek() == Some(c) {
            self.at += 1;
            Ok(())
        } else {
            Err(format!("'{}' was expected", c as char))
        }
    }

    fn take_while(&mut self, f: impl Fn(u8) -> bool) -> &'a [u8] {
        let s = self.at;
        while self.at < self.b.len() && f(self.b[self.at]) {
            self.at += 1;
        }
        &self.b[s..self.at]
    }

    /// An atom (letters as given).
    pub fn atom(&mut self) -> R<String> {
        let a = self.take_while(atom_char);
        if a.is_empty() {
            return Err("a word was expected".into());
        }
        Ok(String::from_utf8_lossy(a).into_owned())
    }

    pub fn number(&mut self) -> R<u64> {
        let d = self.take_while(|c| c.is_ascii_digit());
        if d.is_empty() || d.len() > 19 {
            return Err("a number was expected".into());
        }
        std::str::from_utf8(d).ok().and_then(|s| s.parse().ok()).ok_or_else(|| "a number was expected".into())
    }

    /// A quoted string or a literal, as bytes.
    pub fn string(&mut self) -> R<Vec<u8>> {
        match self.peek() {
            Some(b'"') => {
                self.at += 1;
                let mut out = Vec::new();
                loop {
                    match self.peek() {
                        None => return Err("a quoted string without its end".into()),
                        Some(b'"') => {
                            self.at += 1;
                            return Ok(out);
                        }
                        Some(b'\\') => {
                            self.at += 1;
                            match self.peek() {
                                Some(c @ (b'"' | b'\\')) => {
                                    out.push(c);
                                    self.at += 1;
                                }
                                _ => return Err("only \\\" and \\\\ in a quoted string".into()),
                            }
                        }
                        Some(b'\r' | b'\n' | 0) => return Err("a line break in a quoted string".into()),
                        Some(c) => {
                            out.push(c);
                            self.at += 1;
                        }
                    }
                }
            }
            Some(b'{') | Some(b'~') => {
                if self.peek() == Some(b'~') {
                    self.at += 1; // literal8 (RFC 3516)
                }
                self.eat(b'{')?;
                let n = self.number()? as usize;
                if self.peek() == Some(b'+') || self.peek() == Some(b'-') {
                    self.at += 1;
                }
                self.eat(b'}')?;
                self.eat(b'\r').ok();
                self.eat(b'\n')?;
                if self.at + n > self.b.len() {
                    return Err("a literal shorter than it said".into());
                }
                let v = self.b[self.at..self.at + n].to_vec();
                self.at += n;
                Ok(v)
            }
            _ => Err("a string was expected".into()),
        }
    }

    /// An astring: an atom (']' allowed) or a string.
    pub fn astring(&mut self) -> R<Vec<u8>> {
        match self.peek() {
            Some(b'"') | Some(b'{') => self.string(),
            _ => {
                let a = self.take_while(|c| atom_char(c) || c == b']' || c >= 0x80);
                if a.is_empty() {
                    return Err("a word was expected".into());
                }
                Ok(a.to_vec())
            }
        }
    }

    pub fn astring_text(&mut self) -> R<String> {
        String::from_utf8(self.astring()?).map_err(|_| "not UTF-8".into())
    }

    /// A list-mailbox (LIST's pattern): an atom with % and *, or a string.
    pub fn pattern(&mut self) -> R<Vec<u8>> {
        match self.peek() {
            Some(b'"') | Some(b'{') => self.string(),
            _ => {
                let a = self.take_while(|c| atom_char(c) || c == b'%' || c == b'*' || c == b']' || c >= 0x80);
                if a.is_empty() {
                    return Err("a pattern was expected".into());
                }
                Ok(a.to_vec())
            }
        }
    }

    /// A flag: `\Seen` or a keyword atom.
    pub fn flag(&mut self) -> R<String> {
        if self.peek() == Some(b'\\') {
            self.at += 1;
            if self.peek() == Some(b'*') {
                self.at += 1;
                return Ok("\\*".into());
            }
            return Ok(format!("\\{}", self.atom()?));
        }
        self.atom()
    }

    /// `(a b c)` of flags, or one flag alone.
    pub fn flags(&mut self) -> R<Vec<String>> {
        if self.peek() != Some(b'(') {
            return Ok(vec![self.flag()?]);
        }
        self.at += 1;
        let mut out = Vec::new();
        while self.peek() != Some(b')') {
            if !out.is_empty() {
                self.sp()?;
            }
            out.push(self.flag()?);
            if out.len() > 100 {
                return Err("too many flags".into());
            }
        }
        self.at += 1;
        Ok(out)
    }

    pub fn seq_set(&mut self) -> R<SeqSet> {
        let a = self.take_while(|c| c.is_ascii_digit() || matches!(c, b':' | b',' | b'*' | b'$'));
        SeqSet::parse(std::str::from_utf8(a).unwrap_or(""))
    }

    /// `DD-Mon-YYYY` (a date) as days since 1970.
    pub fn date(&mut self) -> R<i64> {
        let quoted = self.peek() == Some(b'"');
        let t = if quoted { String::from_utf8_lossy(&self.string()?).into_owned() } else { self.atom()? };
        parse_date(&t).ok_or_else(|| format!("not a date: {t}"))
    }
}

pub fn parse_date(t: &str) -> Option<i64> {
    let mut p = t.trim().split('-');
    let d: i64 = p.next()?.trim().parse().ok()?;
    let m = month(p.next()?)?;
    let y: i64 = p.next()?.parse().ok()?;
    if !(1..=31).contains(&d) || !(1900..=9999).contains(&y) {
        return None;
    }
    Some(phai_sys::tz::days_from_civil(y, m, d))
}

fn month(m: &str) -> Option<i64> {
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|x| x.eq_ignore_ascii_case(m)).map(|i| i as i64 + 1)
}

/// APPEND's date-time: `"17-Jul-1996 02:44:25 -0700"` as seconds since 1970 (UTC).
pub fn parse_date_time(t: &str) -> Option<i64> {
    let mut w = t.split_whitespace();
    let days = parse_date(w.next()?)?;
    let hms: Vec<i64> = w.next()?.split(':').map(|x| x.parse().ok()).collect::<Option<_>>()?;
    let z = w.next()?;
    if hms.len() != 3 || z.len() != 5 {
        return None;
    }
    let sign = match &z[..1] {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let zh: i64 = z[1..3].parse().ok()?;
    let zm: i64 = z[3..5].parse().ok()?;
    Some(days * 86400 + hms[0] * 3600 + hms[1] * 60 + hms[2] - sign * (zh * 3600 + zm * 60))
}

/// INTERNALDATE as IMAP writes it.
pub fn date_time(unix: i64, offset: i32) -> String {
    let t = unix + offset as i64;
    let (y, m, d) = phai_sys::tz::civil_from_days(t.div_euclid(86400));
    let s = t.rem_euclid(86400);
    let mon = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][(m - 1) as usize];
    let o = offset.unsigned_abs() / 60;
    format!("\"{d:02}-{mon}-{y} {:02}:{:02}:{:02} {}{:02}{:02}\"", s / 3600, s % 3600 / 60, s % 60, if offset < 0 { '-' } else { '+' }, o / 60, o % 60)
}

// ------------------------------------------------------------------ sequence sets

/// Ranges as written; `*` is u32::MAX until [`SeqSet::resolve`].
#[derive(Debug, Clone, PartialEq)]
pub struct SeqSet(pub Vec<(u32, u32)>);

pub const MAX_RANGES: usize = 10_000;

impl SeqSet {
    pub fn parse(s: &str) -> R<SeqSet> {
        if s.is_empty() {
            return Err("a sequence set was expected".into());
        }
        if s == "$" {
            return Err("$ (SEARCHRES) is not offered".into());
        }
        let mut out = Vec::new();
        for r in s.split(',') {
            let n = |x: &str| -> R<u32> {
                if x == "*" {
                    Ok(u32::MAX)
                } else {
                    match x.parse::<u32>() {
                        Ok(v) if v > 0 => Ok(v),
                        _ => Err(format!("not a number of a message: {x}")),
                    }
                }
            };
            let (a, b) = match r.split_once(':') {
                Some((a, b)) => (n(a)?, n(b)?),
                None => (n(r)?, n(r)?),
            };
            out.push((a.min(b), a.max(b)));
            if out.len() > MAX_RANGES {
                return Err("too many ranges".into());
            }
        }
        Ok(SeqSet(out))
    }

    /// `*` as `max` (the largest number there is), ranges sorted and joined.
    pub fn resolve(&self, max: u32) -> Vec<(u32, u32)> {
        let mut v: Vec<(u32, u32)> = self
            .0
            .iter()
            .map(|&(a, b)| {
                let a = if a == u32::MAX { max } else { a };
                let b = if b == u32::MAX { max } else { b };
                (a.min(b), a.max(b))
            })
            .collect();
        v.sort();
        let mut out: Vec<(u32, u32)> = Vec::with_capacity(v.len());
        for (a, b) in v {
            match out.last_mut() {
                Some(l) if a <= l.1.saturating_add(1) => l.1 = l.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }
}

/// Numbers as a sequence set again (`1:3,7`), for COPYUID and ESEARCH.
pub fn set_text(nums: &[u32]) -> String {
    let mut s = String::new();
    let mut i = 0;
    while i < nums.len() {
        let a = nums[i];
        let mut b = a;
        while i + 1 < nums.len() && nums[i + 1] == b + 1 {
            i += 1;
            b = nums[i];
        }
        if !s.is_empty() {
            s.push(',');
        }
        if a == b {
            let _ = write!(s, "{a}");
        } else {
            let _ = write!(s, "{a}:{b}");
        }
        i += 1;
    }
    s
}

// ------------------------------------------------------------------ writing

/// A string as IMAP writes it: quoted when it can be, a literal when it has line breaks, NUL,
/// quotes in great number, or bytes beyond ASCII where UTF-8 is not on.
pub fn string(out: &mut Vec<u8>, s: &[u8], utf8: bool) {
    let quotable = s.len() < 1024 && !s.iter().any(|&c| c == b'\r' || c == b'\n' || c == 0 || (c >= 0x80 && !utf8)) && (!utf8 || std::str::from_utf8(s).is_ok());
    if quotable {
        out.push(b'"');
        for &c in s {
            if c == b'"' || c == b'\\' {
                out.push(b'\\');
            }
            out.push(c);
        }
        out.push(b'"');
    } else {
        out.extend_from_slice(format!("{{{}}}\r\n", s.len()).as_bytes());
        out.extend_from_slice(s);
    }
}

pub fn nstring(out: &mut Vec<u8>, s: Option<&[u8]>, utf8: bool) {
    match s {
        Some(s) => string(out, s, utf8),
        None => out.extend_from_slice(b"NIL"),
    }
}

// ------------------------------------------------------------------ modified UTF-7 (RFC 3501 5.1.3)

pub fn utf7_encode(s: &str) -> String {
    let mut out = String::new();
    let mut pending: Vec<u16> = Vec::new();
    let flush = |pending: &mut Vec<u16>, out: &mut String| {
        if pending.is_empty() {
            return;
        }
        let bytes: Vec<u8> = pending.iter().flat_map(|u| u.to_be_bytes()).collect();
        const B: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";
        out.push('&');
        for c in bytes.chunks(3) {
            let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
            let k = c.len() + 1;
            for i in 0..k {
                out.push(B[(n >> (18 - 6 * i) & 63) as usize] as char);
            }
        }
        out.push('-');
        pending.clear();
    };
    for c in s.chars() {
        if (' '..='~').contains(&c) {
            flush(&mut pending, &mut out);
            if c == '&' {
                out.push_str("&-");
            } else {
                out.push(c);
            }
        } else {
            let mut buf = [0u16; 2];
            pending.extend_from_slice(c.encode_utf16(&mut buf));
        }
    }
    flush(&mut pending, &mut out);
    out
}

pub fn utf7_decode(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = s.split('&');
    out.push_str(it.next()?);
    for part in it {
        let (enc, rest) = part.split_once('-')?;
        if enc.is_empty() {
            out.push('&');
        } else {
            let bytes = crate::mime::base64(enc.replace(',', "/").as_bytes());
            let units: Vec<u16> = bytes.chunks(2).filter(|c| c.len() == 2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            out.push_str(&String::from_utf16(&units).ok()?);
        }
        out.push_str(rest);
    }
    Some(out)
}

// ------------------------------------------------------------------ FETCH items

#[derive(Debug, Clone, PartialEq)]
pub enum Section {
    All,
    Header,
    HeaderFields(Vec<String>, bool),
    Text,
    Mime,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Uid,
    Flags,
    InternalDate,
    Size,
    Envelope,
    /// BODY (false) or BODYSTRUCTURE (true)
    Structure(bool),
    /// BODY[...] / BODY.PEEK[...] / BINARY[...]: path, section, partial, peek, binary
    Body { path: Vec<u32>, section: Section, partial: Option<(u64, u64)>, peek: bool, binary: bool, name: String },
    BinarySize(Vec<u32>),
    ModSeq,
}

pub fn fetch_items(a: &mut Args) -> R<Vec<Item>> {
    let parens = a.peek() == Some(b'(');
    if parens {
        a.at += 1;
    }
    let mut out = Vec::new();
    loop {
        let word = a.take_while(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'8');
        let w = String::from_utf8_lossy(word).to_ascii_uppercase();
        match w.as_str() {
            "ALL" if !parens => out.extend([Item::Flags, Item::InternalDate, Item::Size, Item::Envelope]),
            "FAST" if !parens => out.extend([Item::Flags, Item::InternalDate, Item::Size]),
            "FULL" if !parens => out.extend([Item::Flags, Item::InternalDate, Item::Size, Item::Envelope, Item::Structure(false)]),
            "UID" => out.push(Item::Uid),
            "FLAGS" => out.push(Item::Flags),
            "INTERNALDATE" => out.push(Item::InternalDate),
            "RFC822.SIZE" => out.push(Item::Size),
            "ENVELOPE" => out.push(Item::Envelope),
            "BODYSTRUCTURE" => out.push(Item::Structure(true)),
            "MODSEQ" => out.push(Item::ModSeq),
            "RFC822" => out.push(Item::Body { path: vec![], section: Section::All, partial: None, peek: false, binary: false, name: "RFC822".into() }),
            "RFC822.HEADER" => out.push(Item::Body { path: vec![], section: Section::Header, partial: None, peek: true, binary: false, name: "RFC822.HEADER".into() }),
            "RFC822.TEXT" => out.push(Item::Body { path: vec![], section: Section::Text, partial: None, peek: false, binary: false, name: "RFC822.TEXT".into() }),
            "BODY" | "BODY.PEEK" | "BINARY" | "BINARY.PEEK" | "BINARY.SIZE" => {
                if a.peek() != Some(b'[') {
                    if w == "BODY" {
                        out.push(Item::Structure(false));
                    } else {
                        return Err(format!("{w} needs [section]"));
                    }
                } else {
                    a.at += 1;
                    let (path, section) = section(a, w.starts_with("BINARY"))?;
                    a.eat(b']')?;
                    if w == "BINARY.SIZE" {
                        out.push(Item::BinarySize(path));
                    } else {
                        let mut partial = None;
                        if a.peek() == Some(b'<') {
                            a.at += 1;
                            let s = a.number()?;
                            a.eat(b'.')?;
                            let n = a.number()?;
                            a.eat(b'>')?;
                            if n == 0 {
                                return Err("a partial of 0 bytes".into());
                            }
                            partial = Some((s, n));
                        }
                        out.push(Item::Body { path, section, partial, peek: w.ends_with("PEEK"), binary: w.starts_with("BINARY"), name: String::new() });
                    }
                }
            }
            "" => return Err("a FETCH item was expected".into()),
            _ => return Err(format!("not a FETCH item: {w}")),
        }
        if out.len() > 100 {
            return Err("too many FETCH items".into());
        }
        if !parens {
            return Ok(out);
        }
        match a.peek() {
            Some(b' ') => a.at += 1,
            Some(b')') => {
                a.at += 1;
                return Ok(out);
            }
            _ => return Err("')' was expected".into()),
        }
    }
}

fn section(a: &mut Args, binary: bool) -> R<(Vec<u32>, Section)> {
    let mut path = Vec::new();
    loop {
        let d = a.take_while(|c| c.is_ascii_digit());
        if d.is_empty() {
            break;
        }
        let n: u32 = std::str::from_utf8(d).ok().and_then(|x| x.parse().ok()).filter(|&n| n > 0).ok_or("a part's number is 1 or more")?;
        path.push(n);
        if path.len() > crate::mime::MAX_DEPTH * 2 {
            return Err("a section too deep".into());
        }
        if a.peek() == Some(b'.') {
            a.at += 1;
        } else {
            return Ok((path, Section::All));
        }
    }
    let w = String::from_utf8_lossy(a.take_while(|c| c.is_ascii_alphanumeric() || c == b'.')).to_ascii_uppercase();
    if binary && !w.is_empty() {
        return Err("BINARY takes part numbers only".into());
    }
    let s = match w.as_str() {
        "" if path.is_empty() => Section::All,
        "HEADER" => Section::Header,
        "TEXT" => Section::Text,
        "MIME" if !path.is_empty() => Section::Mime,
        "HEADER.FIELDS" | "HEADER.FIELDS.NOT" => {
            a.sp()?;
            a.eat(b'(')?;
            let mut names = Vec::new();
            while a.peek() != Some(b')') {
                if !names.is_empty() {
                    a.sp()?;
                }
                names.push(String::from_utf8_lossy(&a.astring()?).into_owned());
                if names.len() > 200 {
                    return Err("too many header names".into());
                }
            }
            a.at += 1;
            Section::HeaderFields(names, w.ends_with(".NOT"))
        }
        _ => return Err(format!("not a section: {w}")),
    };
    Ok((path, s))
}

/// How a body item is named in the reply: `BODY[1.HEADER.FIELDS (FROM TO)]<0>`.
pub fn item_name(path: &[u32], s: &Section, partial: Option<(u64, u64)>, binary: bool) -> String {
    let mut n = String::from(if binary { "BINARY[" } else { "BODY[" });
    n += &path.iter().map(u32::to_string).collect::<Vec<_>>().join(".");
    let word = match s {
        Section::All => String::new(),
        Section::Header => "HEADER".into(),
        Section::Text => "TEXT".into(),
        Section::Mime => "MIME".into(),
        Section::HeaderFields(f, not) => format!("HEADER.FIELDS{} ({})", if *not { ".NOT" } else { "" }, f.iter().map(|x| x.to_ascii_uppercase()).collect::<Vec<_>>().join(" ")),
    };
    if !word.is_empty() {
        if !path.is_empty() {
            n.push('.');
        }
        n += &word;
    }
    n.push(']');
    if let Some((s, _)) = partial {
        let _ = write!(n, "<{s}>");
    }
    n
}

// ------------------------------------------------------------------ SEARCH keys

#[derive(Debug, Clone, PartialEq)]
pub enum Key {
    All,
    Flag(String, bool),
    New,
    Old,
    Recent,
    Keyword(String, bool),
    Header(String, String),
    Body(String),
    Text(String),
    /// internal date: before, on, since (days)
    Date(u8, i64),
    /// Date: header
    Sent(u8, i64),
    Larger(u64),
    Smaller(u64),
    Uid(SeqSet),
    Seq(SeqSet),
    Not(Box<Key>),
    Or(Box<Key>, Box<Key>),
    And(Vec<Key>),
}

/// SEARCH's return options (ESEARCH, RFC 4731): MIN MAX ALL COUNT.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ret {
    pub on: bool,
    pub min: bool,
    pub max: bool,
    pub all: bool,
    pub count: bool,
}

pub fn search(a: &mut Args) -> R<(Ret, Key)> {
    let mut ret = Ret::default();
    let save = a.at;
    if a.atom().map(|w| w.eq_ignore_ascii_case("RETURN")).unwrap_or(false) {
        a.sp()?;
        a.eat(b'(')?;
        ret.on = true;
        while a.peek() != Some(b')') {
            if a.peek() == Some(b' ') {
                a.at += 1;
            }
            match a.atom()?.to_ascii_uppercase().as_str() {
                "MIN" => ret.min = true,
                "MAX" => ret.max = true,
                "ALL" => ret.all = true,
                "COUNT" => ret.count = true,
                "SAVE" => return Err("SAVE is not offered".into()),
                w => return Err(format!("not a RETURN option: {w}")),
            }
        }
        a.at += 1;
        if !(ret.min || ret.max || ret.count) {
            ret.all = true;
        }
        a.sp()?;
    } else {
        a.at = save;
    }
    let save = a.at;
    if a.atom().map(|w| w.eq_ignore_ascii_case("CHARSET")).unwrap_or(false) {
        a.sp()?;
        let cs = a.astring_text()?;
        if !cs.eq_ignore_ascii_case("UTF-8") && !cs.eq_ignore_ascii_case("US-ASCII") {
            return Err(format!("[BADCHARSET (UTF-8 US-ASCII)] {cs} is not offered"));
        }
        a.sp()?;
    } else {
        a.at = save;
    }
    let mut keys = vec![key(a, 0)?];
    while a.more() {
        keys.push(key(a, 0)?);
        if keys.len() > 1000 {
            return Err("too many search keys".into());
        }
    }
    a.end()?;
    Ok((ret, if keys.len() == 1 { keys.remove(0) } else { Key::And(keys) }))
}

fn text_arg(a: &mut Args) -> R<String> {
    a.sp()?;
    Ok(String::from_utf8_lossy(&a.astring()?).into_owned())
}

fn key(a: &mut Args, depth: usize) -> R<Key> {
    if depth > 50 {
        return Err("search keys nested too deep".into());
    }
    if a.peek() == Some(b'(') {
        a.at += 1;
        let mut keys = vec![key(a, depth + 1)?];
        while a.peek() == Some(b' ') {
            a.at += 1;
            keys.push(key(a, depth + 1)?);
        }
        a.eat(b')')?;
        return Ok(Key::And(keys));
    }
    if a.peek().is_some_and(|c| c.is_ascii_digit() || c == b'*') {
        return Ok(Key::Seq(a.seq_set()?));
    }
    let w = a.atom()?.to_ascii_uppercase();
    Ok(match w.as_str() {
        "ALL" => Key::All,
        "ANSWERED" | "DELETED" | "DRAFT" | "FLAGGED" | "SEEN" => Key::Flag(format!("\\{}", w), true),
        "UNANSWERED" | "UNDELETED" | "UNDRAFT" | "UNFLAGGED" | "UNSEEN" => Key::Flag(format!("\\{}", &w[2..]), false),
        "NEW" => Key::New,
        "OLD" => Key::Old,
        "RECENT" => Key::Recent,
        "KEYWORD" => {
            a.sp()?;
            Key::Keyword(a.atom()?, true)
        }
        "UNKEYWORD" => {
            a.sp()?;
            Key::Keyword(a.atom()?, false)
        }
        "FROM" | "TO" | "CC" | "BCC" | "SUBJECT" => Key::Header(w.clone(), text_arg(a)?),
        "HEADER" => {
            let name = text_arg(a)?;
            Key::Header(name, text_arg(a)?)
        }
        "BODY" => Key::Body(text_arg(a)?),
        "TEXT" => Key::Text(text_arg(a)?),
        "BEFORE" | "ON" | "SINCE" => {
            a.sp()?;
            Key::Date(["BEFORE", "ON", "SINCE"].iter().position(|x| *x == w).unwrap_or(0) as u8, a.date()?)
        }
        "SENTBEFORE" | "SENTON" | "SENTSINCE" => {
            a.sp()?;
            Key::Sent(["SENTBEFORE", "SENTON", "SENTSINCE"].iter().position(|x| *x == w).unwrap_or(0) as u8, a.date()?)
        }
        "LARGER" => {
            a.sp()?;
            Key::Larger(a.number()?)
        }
        "SMALLER" => {
            a.sp()?;
            Key::Smaller(a.number()?)
        }
        "UID" => {
            a.sp()?;
            Key::Uid(a.seq_set()?)
        }
        "NOT" => {
            a.sp()?;
            Key::Not(Box::new(key(a, depth + 1)?))
        }
        "OR" => {
            a.sp()?;
            let x = key(a, depth + 1)?;
            a.sp()?;
            Key::Or(Box::new(x), Box::new(key(a, depth + 1)?))
        }
        _ => return Err(format!("not a search key: {w}")),
    })
}
