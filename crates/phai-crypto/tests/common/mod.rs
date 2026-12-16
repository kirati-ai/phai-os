//! What the certificate's tests share: a small JSON reader for Wycheproof's files (RFC 8259, only
//! what those files hold) and hex. No outside crate: phai-crypto's tests build offline.

#![allow(dead_code)]

/// A JSON value.
#[derive(Debug, Clone)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Result<Json, String> {
        let b = text.as_bytes();
        let mut p = 0;
        let v = value(b, &mut p, 0)?;
        ws(b, &mut p);
        if p != b.len() {
            return Err(format!("text after the value at {p}"));
        }
        Ok(v)
    }

    /// A member of an object, Null when missing.
    pub fn get(&self, key: &str) -> &Json {
        static NULL: Json = Json::Null;
        match self {
            Json::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v).unwrap_or(&NULL),
            _ => &NULL,
        }
    }

    pub fn str(&self) -> &str {
        match self {
            Json::Str(s) => s,
            _ => "",
        }
    }

    pub fn num(&self) -> usize {
        match self {
            Json::Num(n) => *n as usize,
            _ => 0,
        }
    }

    pub fn arr(&self) -> &[Json] {
        match self {
            Json::Arr(a) => a,
            _ => &[],
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Json::Null)
    }

    /// A hex string member as bytes.
    pub fn hex(&self, key: &str) -> Vec<u8> {
        hex(self.get(key).str())
    }
}

/// Depth limit: Wycheproof's files are 4 deep; anything past 64 is not one of them.
const DEPTH: usize = 64;

fn ws(b: &[u8], p: &mut usize) {
    while *p < b.len() && matches!(b[*p], b' ' | b'\t' | b'\n' | b'\r') {
        *p += 1;
    }
}

fn value(b: &[u8], p: &mut usize, depth: usize) -> Result<Json, String> {
    if depth > DEPTH {
        return Err("too deep".into());
    }
    ws(b, p);
    match b.get(*p) {
        Some(b'{') => {
            *p += 1;
            let mut m = Vec::new();
            ws(b, p);
            if b.get(*p) == Some(&b'}') {
                *p += 1;
                return Ok(Json::Obj(m));
            }
            loop {
                ws(b, p);
                let k = string(b, p)?;
                ws(b, p);
                if b.get(*p) != Some(&b':') {
                    return Err(format!("':' expected at {p}"));
                }
                *p += 1;
                m.push((k, value(b, p, depth + 1)?));
                ws(b, p);
                match b.get(*p) {
                    Some(b',') => *p += 1,
                    Some(b'}') => {
                        *p += 1;
                        return Ok(Json::Obj(m));
                    }
                    _ => return Err(format!("',' or '}}' expected at {p}")),
                }
            }
        }
        Some(b'[') => {
            *p += 1;
            let mut a = Vec::new();
            ws(b, p);
            if b.get(*p) == Some(&b']') {
                *p += 1;
                return Ok(Json::Arr(a));
            }
            loop {
                a.push(value(b, p, depth + 1)?);
                ws(b, p);
                match b.get(*p) {
                    Some(b',') => *p += 1,
                    Some(b']') => {
                        *p += 1;
                        return Ok(Json::Arr(a));
                    }
                    _ => return Err(format!("',' or ']' expected at {p}")),
                }
            }
        }
        Some(b'"') => Ok(Json::Str(string(b, p)?)),
        Some(b't') if b[*p..].starts_with(b"true") => {
            *p += 4;
            Ok(Json::Bool(true))
        }
        Some(b'f') if b[*p..].starts_with(b"false") => {
            *p += 5;
            Ok(Json::Bool(false))
        }
        Some(b'n') if b[*p..].starts_with(b"null") => {
            *p += 4;
            Ok(Json::Null)
        }
        Some(c) if *c == b'-' || c.is_ascii_digit() => {
            let s = *p;
            while *p < b.len() && matches!(b[*p], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
                *p += 1;
            }
            let t = std::str::from_utf8(&b[s..*p]).map_err(|e| e.to_string())?;
            t.parse().map(Json::Num).map_err(|_| format!("bad number {t}"))
        }
        _ => Err(format!("a value expected at {p}")),
    }
}

fn string(b: &[u8], p: &mut usize) -> Result<String, String> {
    if b.get(*p) != Some(&b'"') {
        return Err(format!("'\"' expected at {p}"));
    }
    *p += 1;
    let mut out: Vec<u8> = Vec::new();
    loop {
        match b.get(*p) {
            None => return Err("the string does not end".into()),
            Some(b'"') => {
                *p += 1;
                return String::from_utf8(out).map_err(|e| e.to_string());
            }
            Some(b'\\') => {
                let c = *b.get(*p + 1).ok_or("escape at the end")?;
                *p += 2;
                match c {
                    b'"' | b'\\' | b'/' => out.push(c),
                    b'b' => out.push(8),
                    b'f' => out.push(12),
                    b'n' => out.push(b'\n'),
                    b'r' => out.push(b'\r'),
                    b't' => out.push(b'\t'),
                    b'u' => {
                        let mut cp = hex4(b, p)?;
                        if (0xd800..0xdc00).contains(&cp) && b[*p..].starts_with(b"\\u") {
                            *p += 2;
                            let lo = hex4(b, p)?;
                            cp = 0x10000 + ((cp - 0xd800) << 10) + (lo.wrapping_sub(0xdc00) & 0x3ff);
                        }
                        let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                        out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                    _ => return Err(format!("bad escape at {p}")),
                }
            }
            Some(&c) => {
                out.push(c);
                *p += 1;
            }
        }
    }
}

fn hex4(b: &[u8], p: &mut usize) -> Result<u32, String> {
    let s = b.get(*p..*p + 4).ok_or("short \\u")?;
    *p += 4;
    u32::from_str_radix(std::str::from_utf8(s).map_err(|e| e.to_string())?, 16).map_err(|e| e.to_string())
}

pub fn hex(s: &str) -> Vec<u8> {
    assert!(s.len() % 2 == 0, "odd hex: {s}");
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex")).collect()
}

/// A Wycheproof file from testdata/wycheproof.
pub fn wycheproof(name: &str) -> Json {
    let path = format!("{}/testdata/wycheproof/{name}_test.json", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    Json::parse(&text).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// Tallies one file's cases: what Wycheproof says (valid, invalid, acceptable) against what
/// phai-crypto did.
#[derive(Default)]
pub struct Tally {
    pub file: String,
    pub passed: usize,
    /// Acceptable cases (either answer is right): how many phai-crypto took.
    pub acceptable_taken: usize,
    pub acceptable_refused: usize,
    /// Cases phai-crypto cannot be asked (a nonce size its API does not take...), with why.
    pub skipped: Vec<(usize, String)>,
    pub failed: Vec<String>,
}

impl Tally {
    pub fn new(file: &str) -> Tally {
        Tally { file: file.into(), ..Tally::default() }
    }

    /// One case: `taken` is whether phai-crypto accepted it (and gave the expected answer).
    pub fn case(&mut self, t: &Json, taken: bool) {
        let id = t.get("tcId").num();
        match t.get("result").str() {
            "valid" if taken => self.passed += 1,
            "invalid" if !taken => self.passed += 1,
            "acceptable" => {
                if taken {
                    self.acceptable_taken += 1
                } else {
                    self.acceptable_refused += 1
                }
            }
            r => self.failed.push(format!("{} tcId {id} ({r}, {}): phai-crypto {}", self.file, t.get("comment").str(), if taken { "took it" } else { "refused it" })),
        }
    }

    pub fn skip(&mut self, t: &Json, why: &str) {
        self.skipped.push((t.get("tcId").num(), why.into()));
    }

    /// Prints the line the certificate quotes, and fails on any wrong answer.
    pub fn check(self) {
        let total = self.passed + self.acceptable_taken + self.acceptable_refused + self.failed.len();
        let mut why: Vec<&str> = self.skipped.iter().map(|(_, w)| w.as_str()).collect();
        why.sort();
        why.dedup();
        eprintln!(
            "{}: {} cases, {} right, acceptable {} taken / {} refused, {} skipped{}{}",
            self.file,
            total,
            self.passed,
            self.acceptable_taken,
            self.acceptable_refused,
            self.skipped.len(),
            if why.is_empty() { String::new() } else { format!(" ({})", why.join("; ")) },
            if self.failed.is_empty() { String::new() } else { format!(", {} WRONG", self.failed.len()) }
        );
        assert!(total > 0, "{}: no case ran", self.file);
        assert!(self.failed.is_empty(), "{} wrong:\n{}", self.failed.len(), self.failed.join("\n"));
    }
}

/// Every group's every test of a file.
pub fn cases(j: &Json) -> impl Iterator<Item = (&Json, &Json)> {
    j.get("testGroups").arr().iter().flat_map(|g| g.get("tests").arr().iter().map(move |t| (g, t)))
}
