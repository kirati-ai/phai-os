//! A message's structure as IMAP shows it (RFC 9051 7.5.2, RFC 3501 7.4.2): header fields
//! (RFC 5322 2.2), MIME parts (RFC 2045, RFC 2046 5.1), ENVELOPE's addresses, BODYSTRUCTURE,
//! sections (`1.2.HEADER`, `TEXT`, `MIME`), and what SEARCH needs: encoded words (RFC 2047),
//! base64 and quoted-printable (RFC 2045 6.7, 6.8), charsets UTF-8, TIS-620 / windows-874
//! (Thai's older one) and ISO-8859-1.
//!
//! Offsets into the message's bytes are kept, never copies of parts. What a strange or hostile
//! message can do is bounded: at most [`MAX_DEPTH`] levels of parts and [`MAX_PARTS`] in all
//! (the rest is taken as one opaque part); a boundary that never comes ends at the end.

pub const MAX_DEPTH: usize = 20;
pub const MAX_PARTS: usize = 1000;

#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Where its header starts, where its body starts, where it ends.
    pub start: usize,
    pub body: usize,
    pub end: usize,
    /// Content-Type in small letters (text/plain when absent, or message/rfc822 inside a digest).
    pub kind: String,
    pub sub: String,
    /// Content-Type's parameters as given (names in small letters).
    pub params: Vec<(String, String)>,
    pub kids: Vec<Part>,
    /// message/rfc822: the message inside.
    pub inner: Option<Box<Part>>,
}

/// Header fields of a header block: (name as given, value unfolded, CRLFs taken out).
pub fn fields(head: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(head);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line.is_empty() {
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.1.push(' ');
                last.1.push_str(line.trim_start());
            }
            continue;
        }
        if let Some((n, v)) = line.split_once(':') {
            if out.len() < 10_000 {
                out.push((n.trim_end().to_string(), v.trim().to_string()));
            }
        }
    }
    out
}

pub fn field<'a>(f: &'a [(String, String)], name: &str) -> Option<&'a str> {
    f.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
}

/// Where the header ends and the body begins (after the empty line), from `from`.
pub fn header_end(m: &[u8], from: usize) -> usize {
    let mut i = from;
    // an empty header: the body starts at once after a first empty line
    if m[from..].starts_with(b"\r\n") {
        return from + 2;
    }
    if m[from..].starts_with(b"\n") {
        return from + 1;
    }
    while i < m.len() {
        match m[i..].iter().position(|&b| b == b'\n') {
            Some(p) => {
                let next = i + p + 1;
                if m[next..].starts_with(b"\r\n") {
                    return next + 2;
                }
                if m[next..].starts_with(b"\n") {
                    return next + 1;
                }
                i = next;
            }
            None => return m.len(),
        }
    }
    m.len()
}

/// A Content-Type value: (type, subtype, parameters).
pub fn content_type(v: &str) -> (String, String, Vec<(String, String)>) {
    let mut parts = split_params(v);
    let first = if parts.is_empty() { String::new() } else { parts.remove(0) };
    let (t, s) = first.split_once('/').map(|(a, b)| (a.trim().to_ascii_lowercase(), b.trim().to_ascii_lowercase())).unwrap_or_default();
    let params = parts.iter().filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim().to_ascii_lowercase(), unquote(v.trim()))).collect();
    (t, s, params)
}

/// `a; b="x;y"; c` split at the semicolons outside quotes; comments taken out.
fn split_params(v: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut depth = 0u32;
    let mut esc = false;
    for c in v.chars() {
        if esc {
            cur.push(c);
            esc = false;
            continue;
        }
        match c {
            '\\' if quoted => {
                cur.push(c);
                esc = true;
            }
            '"' if depth == 0 => {
                quoted = !quoted;
                cur.push(c);
            }
            '(' if !quoted => depth += 1,
            ')' if !quoted && depth > 0 => depth -= 1,
            _ if depth > 0 => {}
            ';' if !quoted => out.push(std::mem::take(&mut cur).trim().to_string()),
            _ => cur.push(c),
        }
    }
    out.push(cur.trim().to_string());
    out.retain(|p| !p.is_empty());
    out
}

fn unquote(v: &str) -> String {
    match v.strip_prefix('"').and_then(|x| x.strip_suffix('"')) {
        Some(inner) => {
            let mut s = String::new();
            let mut esc = false;
            for c in inner.chars() {
                if esc {
                    s.push(c);
                    esc = false;
                } else if c == '\\' {
                    esc = true;
                } else {
                    s.push(c);
                }
            }
            s
        }
        None => v.to_string(),
    }
}

/// The parts of the message `m` (the whole of it).
pub fn parse(m: &[u8]) -> Part {
    let mut count = 0;
    part(m, 0, m.len(), 0, false, &mut count)
}

fn part(m: &[u8], start: usize, end: usize, depth: usize, digest: bool, count: &mut usize) -> Part {
    *count += 1;
    let body = header_end(&m[..end], start).min(end);
    let f = fields(&m[start..body]);
    let (mut kind, mut sub, params) = match field(&f, "Content-Type") {
        Some(v) => content_type(v),
        None => (String::new(), String::new(), Vec::new()),
    };
    if kind.is_empty() || sub.is_empty() {
        // RFC 2045 5.2 and RFC 2046 5.1.5 (a digest's parts are messages)
        (kind, sub) = if digest { ("message".into(), "rfc822".into()) } else { ("text".into(), "plain".into()) };
    }
    let mut p = Part { start, body, end, kind, sub, params, kids: Vec::new(), inner: None };
    if depth >= MAX_DEPTH || *count >= MAX_PARTS {
        return p;
    }
    if p.kind == "multipart" {
        if let Some(b) = p.params.iter().find(|(k, _)| k == "boundary").map(|(_, v)| v.clone()).filter(|b| !b.is_empty() && b.len() <= 70) {
            let is_digest = p.sub == "digest";
            for (s, e) in split_multipart(m, body, end, b.as_bytes()) {
                if *count >= MAX_PARTS {
                    break;
                }
                p.kids.push(part(m, s, e, depth + 1, is_digest, count));
            }
        }
        if p.kids.is_empty() {
            // RFC 9051 7.5.2: a multipart has at least one part; a broken one is shown as text
            p.kind = "text".into();
            p.sub = "plain".into();
        }
    } else if p.kind == "message" && (p.sub == "rfc822" || p.sub == "global") {
        p.inner = Some(Box::new(part(m, body, end, depth + 1, false, count)));
    }
    p
}

/// The (start, end) of each part between `--boundary` lines (RFC 2046 5.1.1): the CRLF before a
/// delimiter belongs to the delimiter; the preamble and epilogue are left out.
fn split_multipart(m: &[u8], from: usize, end: usize, b: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut cur: Option<usize> = None;
    let mut i = from;
    while i < end {
        let line_end = m[i..end].iter().position(|&c| c == b'\n').map(|p| i + p + 1).unwrap_or(end);
        let line = &m[i..line_end];
        if line.starts_with(b"--") && line[2..].starts_with(b) {
            let rest = &line[2 + b.len()..];
            let closing = rest.starts_with(b"--");
            let rest = if closing { &rest[2..] } else { rest };
            if rest.iter().all(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n')) {
                if let Some(s) = cur.take() {
                    // the line break before the delimiter is the delimiter's
                    let mut e = i;
                    if e > s && m[e - 1] == b'\n' {
                        e -= 1;
                        if e > s && m[e - 1] == b'\r' {
                            e -= 1;
                        }
                    }
                    out.push((s, e.max(s)));
                }
                if closing {
                    return out;
                }
                cur = Some(line_end);
                if out.len() >= MAX_PARTS {
                    return out;
                }
            }
        }
        i = line_end;
    }
    if let Some(s) = cur {
        out.push((s, end));
    }
    out
}

impl Part {
    /// The part `path` names (`[1, 2]` is 1.2); a part that is not a multipart is its own `1`
    /// (RFC 9051 6.4.5), and a message/rfc822's numbers are those of the message inside.
    pub fn find(&self, path: &[u32]) -> Option<&Part> {
        let Some((&n, rest)) = path.split_first() else { return Some(self) };
        let n = n as usize;
        let here = match &self.inner {
            Some(inner) => return inner.find_child(n, rest),
            None => self,
        };
        here.find_child(n, rest)
    }

    fn find_child(&self, n: usize, rest: &[u32]) -> Option<&Part> {
        if n == 0 {
            return None;
        }
        if self.kids.is_empty() {
            // a single-part body is part 1
            return if n == 1 { self.descend(rest) } else { None };
        }
        self.kids.get(n - 1)?.descend(rest)
    }

    fn descend(&self, rest: &[u32]) -> Option<&Part> {
        if rest.is_empty() {
            return Some(self);
        }
        match &self.inner {
            Some(inner) => inner.find(rest),
            None if !self.kids.is_empty() => self.find(rest),
            None => None,
        }
    }

    pub fn param(&self, name: &str) -> Option<&str> {
        self.params.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }

    pub fn fields(&self, m: &[u8]) -> Vec<(String, String)> {
        fields(&m[self.start..self.body])
    }

    /// Content-Transfer-Encoding in small letters (7bit when absent).
    pub fn encoding(&self, m: &[u8]) -> String {
        field(&self.fields(m), "Content-Transfer-Encoding").map(|v| v.trim().to_ascii_lowercase()).unwrap_or_else(|| "7bit".into())
    }

    /// The body decoded from its transfer encoding (BINARY, SEARCH).
    pub fn decoded(&self, m: &[u8]) -> Option<Vec<u8>> {
        let raw = &m[self.body..self.end];
        match self.encoding(m).as_str() {
            "base64" => Some(base64(raw)),
            "quoted-printable" => Some(quoted_printable(raw)),
            "7bit" | "8bit" | "binary" => Some(raw.to_vec()),
            // RFC 3516 4.3: an encoding not known is a NO [UNKNOWN-CTE]
            _ => None,
        }
    }
}

// ------------------------------------------------------------------ decoding

pub fn base64(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in raw {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

pub fn quoted_printable(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    while i < raw.len() {
        let c = raw[i];
        if c == b'=' {
            // a soft line break: '=' then (spaces) CRLF or LF
            let mut j = i + 1;
            while j < raw.len() && (raw[j] == b' ' || raw[j] == b'\t') {
                j += 1;
            }
            if raw[j..].starts_with(b"\r\n") {
                i = j + 2;
                continue;
            }
            if raw[j..].starts_with(b"\n") {
                i = j + 1;
                continue;
            }
            if let (Some(a), Some(b)) = (raw.get(i + 1).and_then(|&x| hex(x)), raw.get(i + 2).and_then(|&x| hex(x))) {
                out.push(a << 4 | b);
                i += 3;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Bytes in a named charset as text; a charset not known here is read as UTF-8 where it can be.
pub fn charset(bytes: &[u8], name: &str) -> String {
    match name.trim().to_ascii_lowercase().as_str() {
        "tis-620" | "tis620" | "windows-874" | "cp874" | "iso-8859-11" | "x-windows-874" => bytes
            .iter()
            .map(|&b| match b {
                0x00..=0x7f => b as char,
                // TIS-620: 0xA1-0xFB are U+0E01-U+0E5B
                0xa1..=0xfb => char::from_u32(0x0e00 + (b as u32 - 0xa0)).unwrap_or('\u{fffd}'),
                0xa0 => '\u{a0}',
                // windows-874's few in 0x80-0x9f
                0x80 => '€',
                0x85 => '…',
                0x91 => '\u{2018}',
                0x92 => '\u{2019}',
                0x93 => '\u{201c}',
                0x94 => '\u{201d}',
                0x95 => '•',
                0x96 => '–',
                0x97 => '—',
                _ => '\u{fffd}',
            })
            .collect(),
        "iso-8859-1" | "latin1" | "us-ascii" | "ascii" => bytes.iter().map(|&b| b as char).collect(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// A header value with its encoded words (`=?UTF-8?B?...?=`) decoded (RFC 2047); spaces between
/// two encoded words are dropped (6.2).
pub fn decode_words(v: &str) -> String {
    let mut out = String::new();
    let mut rest = v;
    let mut last_was_word = false;
    while let Some(at) = rest.find("=?") {
        let (before, from) = rest.split_at(at);
        let word = decode_word(from);
        match word {
            Some((text, used)) => {
                if !(last_was_word && before.chars().all(char::is_whitespace)) {
                    out.push_str(before);
                }
                out.push_str(&text);
                rest = &from[used..];
                last_was_word = true;
            }
            None => {
                out.push_str(before);
                out.push_str("=?");
                rest = &from[2..];
                last_was_word = false;
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_word(s: &str) -> Option<(String, usize)> {
    let body = s.strip_prefix("=?")?;
    let (cs, r) = body.split_once('?')?;
    let (enc, r) = r.split_once('?')?;
    let end = r.find("?=")?;
    let text = &r[..end];
    if text.contains(' ') || cs.len() > 40 {
        return None;
    }
    let cs = cs.split('*').next().unwrap_or(cs);
    let bytes = match enc {
        "B" | "b" => base64(text.as_bytes()),
        "Q" | "q" => quoted_printable(text.replace('_', " ").as_bytes()),
        _ => return None,
    };
    let used = 2 + body.len() - r.len() + end + 2;
    Some((charset(&bytes, cs), used))
}

/// The text of every text/* part, decoded (for SEARCH BODY and TEXT), with at most `limit` bytes.
pub fn texts(m: &[u8], p: &Part, out: &mut String, limit: usize) {
    if out.len() >= limit {
        return;
    }
    if let Some(inner) = &p.inner {
        texts(m, inner, out, limit);
        return;
    }
    if !p.kids.is_empty() {
        for k in &p.kids {
            texts(m, k, out, limit);
        }
        return;
    }
    if p.kind == "text" {
        let bytes = p.decoded(m).unwrap_or_else(|| m[p.body..p.end].to_vec());
        let cs = p.param("charset").unwrap_or("us-ascii");
        let cs = if cs.eq_ignore_ascii_case("us-ascii") && !bytes.is_ascii() { "utf-8" } else { cs };
        let t = charset(&bytes, cs);
        let room = limit - out.len();
        let cut = t.char_indices().map(|(i, _)| i).take_while(|&i| i <= room).last().unwrap_or(0);
        out.push_str(if t.len() <= room { &t } else { &t[..cut] });
        out.push('\n');
    }
}

// ------------------------------------------------------------------ addresses (ENVELOPE)

/// One address of ENVELOPE (RFC 9051 7.5.2): name, mailbox, host; a group's start has only the
/// mailbox (the group's name), its end nothing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Addr {
    pub name: Option<String>,
    pub mailbox: Option<String>,
    pub host: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Word(String),
    Quoted(String),
    Angle(String),
    Special(char),
}

fn tokens(v: &str) -> Vec<Tok> {
    let mut out = Vec::new();
    let mut it = v.chars().peekable();
    while let Some(&c) = it.peek() {
        match c {
            ' ' | '\t' => {
                it.next();
            }
            '(' => {
                let mut depth = 0;
                for c in it.by_ref() {
                    match c {
                        '(' => depth += 1,
                        ')' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                }
            }
            '"' => {
                it.next();
                let mut s = String::new();
                while let Some(c) = it.next() {
                    match c {
                        '\\' => {
                            if let Some(e) = it.next() {
                                s.push(e);
                            }
                        }
                        '"' => break,
                        c => s.push(c),
                    }
                }
                out.push(Tok::Quoted(s));
            }
            '<' => {
                it.next();
                let s: String = it.by_ref().take_while(|&c| c != '>').collect();
                out.push(Tok::Angle(s.trim().to_string()));
            }
            ',' | ';' | ':' => {
                it.next();
                out.push(Tok::Special(c));
            }
            _ => {
                let mut s = String::new();
                while let Some(&c) = it.peek() {
                    if matches!(c, ' ' | '\t' | '(' | '"' | '<' | ',' | ';' | ':') {
                        break;
                    }
                    s.push(c);
                    it.next();
                }
                out.push(Tok::Word(s));
            }
        }
        if out.len() > 2000 {
            break;
        }
    }
    out
}

fn split_at_sign(a: &str) -> (Option<String>, Option<String>) {
    let a = a.rsplit(':').next().unwrap_or(a); // a source route @a,@b:x@y
    match a.rsplit_once('@') {
        Some((l, d)) => (Some(l.trim_matches('"').to_string()), Some(d.to_string())),
        None if a.is_empty() => (None, None),
        None => (Some(a.to_string()), None),
    }
}

/// An address list (RFC 5322 3.4), groups included; at most 1000 addresses.
pub fn addresses(v: &str) -> Vec<Addr> {
    let toks = tokens(v);
    let mut out = Vec::new();
    let mut phrase: Vec<String> = Vec::new();
    let mut words_since: Vec<String> = Vec::new();
    let mut in_group = false;
    let flush = |phrase: &mut Vec<String>, words: &mut Vec<String>, out: &mut Vec<Addr>| {
        // a bare address: its words joined (a.b@c written as words a.b@c)
        if !words.is_empty() {
            let a = words.concat();
            let (mailbox, host) = split_at_sign(&a);
            out.push(Addr { name: None, mailbox, host });
        }
        words.clear();
        phrase.clear();
    };
    for t in toks {
        if out.len() >= 1000 {
            break;
        }
        match t {
            Tok::Word(w) => words_since.push(w),
            Tok::Quoted(q) => words_since.push(q),
            Tok::Angle(a) => {
                phrase.append(&mut words_since);
                let name = (!phrase.is_empty()).then(|| phrase.join(" "));
                let (mailbox, host) = split_at_sign(&a);
                out.push(Addr { name, mailbox, host });
                phrase.clear();
            }
            Tok::Special(':') if !in_group => {
                in_group = true;
                let name = words_since.join(" ");
                words_since.clear();
                out.push(Addr { name: None, mailbox: Some(name), host: None });
            }
            Tok::Special(';') if in_group => {
                flush(&mut phrase, &mut words_since, &mut out);
                in_group = false;
                out.push(Addr::default());
            }
            Tok::Special(',') => flush(&mut phrase, &mut words_since, &mut out),
            Tok::Special(_) => {}
        }
    }
    flush(&mut phrase, &mut words_since, &mut out);
    if in_group {
        out.push(Addr::default());
    }
    out
}
