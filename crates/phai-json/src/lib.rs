//! `phai-json`: JSON read and written by Phai, from RFC 8259.
//!
//! Strict as the RFC is: one value with whitespace around it, no trailing commas, no leading
//! zeros, no control characters inside strings, escapes as in section 7 (lone surrogates are
//! refused). Objects keep their members in the order they came. No `unsafe` (docs/blueprint.md
//! 2.8, rule 6).

#![forbid(unsafe_code)]

use std::fmt;

/// How deep arrays and objects may nest, so a hostile message cannot exhaust the stack.
pub const MAX_DEPTH: usize = 128;

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    /// Members in the order they were read or added.
    Object(Vec<(String, Value)>),
}

/// Why a text is not JSON, and where (a byte offset into it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub offset: usize,
    pub message: &'static str,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "JSON: {} at byte {}", self.message, self.offset)
    }
}

impl std::error::Error for Error {}

impl Value {
    /// An object from `(name, value)` pairs.
    pub fn object<I: IntoIterator<Item = (S, Value)>, S: Into<String>>(members: I) -> Value {
        Value::Object(members.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// The member `name` of an object (the first, if a name repeats).
    pub fn get(&self, name: &str) -> Option<&Value> {
        match self {
            Value::Object(m) => m.iter().find(|(k, _)| k == name).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// A whole number from 0 to 2^53 - 1, the range an f64 holds exactly.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::Number(n) if *n >= 0.0 && n.fract() == 0.0 && *n <= 9_007_199_254_740_991.0 => Some(*n as u64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(m) => Some(m),
            _ => None,
        }
    }

    /// The text of this value: compact, members in order, strings escaped as RFC 8259 section 7
    /// asks (and `/` left as it is).
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        write_value(self, &mut out);
        out
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Value {
        Value::String(s.to_string())
    }
}

impl From<String> for Value {
    fn from(s: String) -> Value {
        Value::String(s)
    }
}

impl From<bool> for Value {
    fn from(b: bool) -> Value {
        Value::Bool(b)
    }
}

impl From<u64> for Value {
    fn from(n: u64) -> Value {
        Value::Number(n as f64)
    }
}

impl From<f64> for Value {
    fn from(n: f64) -> Value {
        Value::Number(n)
    }
}

fn write_value(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(n) => write_number(*n, out),
        Value::String(s) => write_string(s, out),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(x, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(k, out);
                out.push(':');
                write_value(x, out);
            }
            out.push('}');
        }
    }
}

/// A number as JSON allows: whole numbers without a fraction, NaN and infinities (which JSON
/// cannot hold) as `null`.
fn write_number(n: f64, out: &mut String) {
    if !n.is_finite() {
        out.push_str("null");
    } else if n.fract() == 0.0 && n.abs() < 1e15 {
        out.push_str(&format!("{}", n as i64));
    } else {
        out.push_str(&format!("{n}"));
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Reads one JSON text (RFC 8259 section 2: a value with whitespace around it).
pub fn parse(text: &str) -> Result<Value, Error> {
    let mut p = Parser { b: text.as_bytes(), i: 0 };
    p.ws();
    let v = p.value(0)?;
    p.ws();
    if p.i != p.b.len() {
        return Err(p.err("something after the value"));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn err(&self, message: &'static str) -> Error {
        Error { offset: self.i, message }
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    /// Whitespace: space, tab, line feed, carriage return (section 2), nothing else.
    fn ws(&mut self) {
        while let Some(b' ' | b'\t' | b'\n' | b'\r') = self.peek() {
            self.i += 1;
        }
    }

    fn word(&mut self, w: &[u8], v: Value) -> Result<Value, Error> {
        if self.b[self.i..].starts_with(w) {
            self.i += w.len();
            Ok(v)
        } else {
            Err(self.err("not a JSON value"))
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, Error> {
        match self.peek() {
            None => Err(self.err("the text ends where a value should be")),
            Some(b'n') => self.word(b"null", Value::Null),
            Some(b't') => self.word(b"true", Value::Bool(true)),
            Some(b'f') => self.word(b"false", Value::Bool(false)),
            Some(b'"') => self.string().map(Value::String),
            Some(b'[') => self.array(depth),
            Some(b'{') => self.object(depth),
            Some(b'-' | b'0'..=b'9') => self.number(),
            Some(_) => Err(self.err("not a JSON value")),
        }
    }

    fn array(&mut self, depth: usize) -> Result<Value, Error> {
        if depth >= MAX_DEPTH {
            return Err(self.err("nested too deeply"));
        }
        self.i += 1;
        let mut items = Vec::new();
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.ws();
            items.push(self.value(depth + 1)?);
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(self.err("expected , or ] in an array")),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, Error> {
        if depth >= MAX_DEPTH {
            return Err(self.err("nested too deeply"));
        }
        self.i += 1;
        let mut members = Vec::new();
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            return Ok(Value::Object(members));
        }
        loop {
            self.ws();
            if self.peek() != Some(b'"') {
                return Err(self.err("expected a member's name in quotes"));
            }
            let name = self.string()?;
            self.ws();
            if self.peek() != Some(b':') {
                return Err(self.err("expected : after a member's name"));
            }
            self.i += 1;
            self.ws();
            let v = self.value(depth + 1)?;
            members.push((name, v));
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(Value::Object(members));
                }
                _ => return Err(self.err("expected , or } in an object")),
            }
        }
    }

    /// A number, section 6: `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?`.
    fn number(&mut self) -> Result<Value, Error> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.i += 1;
                if let Some(b'0'..=b'9') = self.peek() {
                    return Err(self.err("a number cannot start with 0"));
                }
            }
            Some(b'1'..=b'9') => self.digits(),
            _ => return Err(self.err("a digit must follow -")),
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("a digit must follow ."));
            }
            self.digits();
        }
        if let Some(b'e' | b'E') = self.peek() {
            self.i += 1;
            if let Some(b'+' | b'-') = self.peek() {
                self.i += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(self.err("a digit must follow the exponent"));
            }
            self.digits();
        }
        // The bytes checked above are ASCII, so this is valid UTF-8 and a valid Rust float.
        let text = std::str::from_utf8(&self.b[start..self.i]).map_err(|_| self.err("not a number"))?;
        text.parse::<f64>().map(Value::Number).map_err(|_| self.err("not a number"))
    }

    fn digits(&mut self) {
        while let Some(b'0'..=b'9') = self.peek() {
            self.i += 1;
        }
    }

    /// A string, section 7. The text came in as `&str`, so it is UTF-8 already.
    fn string(&mut self) -> Result<String, Error> {
        self.i += 1;
        let mut s = String::new();
        loop {
            let start = self.i;
            while let Some(c) = self.peek() {
                if c == b'"' || c == b'\\' || c < 0x20 {
                    break;
                }
                self.i += 1;
            }
            // Whole UTF-8 sequences only: the loop stops at ASCII bytes.
            s.push_str(std::str::from_utf8(&self.b[start..self.i]).map_err(|_| self.err("not UTF-8"))?);
            match self.peek() {
                None => return Err(self.err("a string is not closed")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(s);
                }
                Some(b'\\') => {
                    self.i += 1;
                    let c = self.peek().ok_or_else(|| self.err("a string is not closed"))?;
                    self.i += 1;
                    match c {
                        b'"' => s.push('"'),
                        b'\\' => s.push('\\'),
                        b'/' => s.push('/'),
                        b'b' => s.push('\u{8}'),
                        b'f' => s.push('\u{c}'),
                        b'n' => s.push('\n'),
                        b'r' => s.push('\r'),
                        b't' => s.push('\t'),
                        b'u' => s.push(self.unicode_escape()?),
                        _ => {
                            self.i -= 1;
                            return Err(self.err("unknown escape"));
                        }
                    }
                }
                Some(_) => return Err(self.err("a control character must be escaped in a string")),
            }
        }
    }

    fn hex4(&mut self) -> Result<u32, Error> {
        let digits = self.b.get(self.i..self.i + 4).ok_or_else(|| self.err("\\u needs four hex digits"))?;
        let mut n = 0u32;
        for d in digits {
            let v = (*d as char).to_digit(16).ok_or_else(|| self.err("\\u needs four hex digits"))?;
            n = n * 16 + v;
        }
        self.i += 4;
        Ok(n)
    }

    /// `\uXXXX`, and a surrogate pair as two of them (section 7); a lone surrogate is refused.
    fn unicode_escape(&mut self) -> Result<char, Error> {
        let hi = self.hex4()?;
        if (0xDC00..=0xDFFF).contains(&hi) {
            return Err(self.err("a low surrogate without a high one"));
        }
        if (0xD800..=0xDBFF).contains(&hi) {
            if !self.b[self.i..].starts_with(b"\\u") {
                return Err(self.err("a high surrogate without a low one"));
            }
            self.i += 2;
            let lo = self.hex4()?;
            if !(0xDC00..=0xDFFF).contains(&lo) {
                return Err(self.err("a high surrogate without a low one"));
            }
            let c = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
            return char::from_u32(c).ok_or_else(|| self.err("not a character"));
        }
        char::from_u32(hi).ok_or_else(|| self.err("not a character"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bad(text: &str) -> &'static str {
        parse(text).expect_err(text).message
    }

    /// RFC 8259 section 13, the first example (an object with a nested object and an array).
    #[test]
    fn the_rfcs_first_example() {
        let text = r#"{
          "Image": {
              "Width":  800,
              "Height": 600,
              "Title":  "View from 15th Floor",
              "Thumbnail": {
                  "Url":    "http://www.example.com/image/481989943",
                  "Height": 125,
                  "Width":  100
              },
              "Animated" : false,
              "IDs": [116, 943, 234, 38793]
            }
        }"#;
        let v = parse(text).unwrap();
        let img = v.get("Image").unwrap();
        assert_eq!(img.get("Width").and_then(Value::as_u64), Some(800));
        assert_eq!(img.get("Title").and_then(Value::as_str), Some("View from 15th Floor"));
        assert_eq!(img.get("Thumbnail").and_then(|t| t.get("Url")).and_then(Value::as_str), Some("http://www.example.com/image/481989943"));
        assert_eq!(img.get("Animated").and_then(Value::as_bool), Some(false));
        let ids: Vec<u64> = img.get("IDs").and_then(Value::as_array).unwrap().iter().filter_map(Value::as_u64).collect();
        assert_eq!(ids, [116, 943, 234, 38793]);
        assert_eq!(img.as_object().unwrap().iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["Width", "Height", "Title", "Thumbnail", "Animated", "IDs"], "members keep their order");
    }

    /// RFC 8259 section 13, the second example (an array of objects with fractions and negatives).
    #[test]
    fn the_rfcs_second_example() {
        let text = r#"[
          {"precision": "zip", "Latitude":  37.7668, "Longitude": -122.3959, "Address": "",
           "City": "SAN FRANCISCO", "State": "CA", "Zip": "94107", "Country": "US"},
          {"precision": "zip", "Latitude":  37.371991, "Longitude": -122.026020, "Address": "",
           "City": "SUNNYVALE", "State": "CA", "Zip": "94085", "Country": "US"}
        ]"#;
        let v = parse(text).unwrap();
        let a = v.as_array().unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(a[0].get("Latitude").and_then(Value::as_f64), Some(37.7668));
        assert_eq!(a[1].get("Longitude").and_then(Value::as_f64), Some(-122.02602));
        assert_eq!(a[1].get("Zip").and_then(Value::as_str), Some("94085"), "a number in quotes stays a string");
    }

    /// Section 2: a JSON text is any value, with only the four whitespace characters around it.
    #[test]
    fn a_text_is_one_value_with_whitespace() {
        assert_eq!(parse(" \t\r\n 3 \n").unwrap(), Value::Number(3.0));
        assert_eq!(parse("\"Hello world!\"").unwrap(), Value::from("Hello world!"));
        assert_eq!(parse("true").unwrap(), Value::Bool(true));
        assert_eq!(parse("null").unwrap(), Value::Null);
        assert_eq!(bad(""), "the text ends where a value should be");
        assert_eq!(bad("1 2"), "something after the value");
        assert_eq!(bad("\u{a0}1"), "not a JSON value", "no-break space is not JSON whitespace");
        assert_eq!(bad("tru"), "not a JSON value");
        assert_eq!(bad("nul"), "not a JSON value");
        assert_eq!(bad("NaN"), "not a JSON value");
    }

    /// Section 6: numbers, at their edges.
    #[test]
    fn numbers() {
        for (text, n) in [("0", 0.0), ("-0", -0.0), ("12", 12.0), ("-12.5", -12.5), ("1e3", 1000.0), ("1E+3", 1000.0), ("25e-2", 0.25), ("0.5", 0.5), ("9007199254740991", 9_007_199_254_740_991.0)] {
            assert_eq!(parse(text).unwrap(), Value::Number(n), "{text}");
        }
        assert_eq!(parse("1e400").unwrap().as_f64(), Some(f64::INFINITY), "too large for f64: infinity, as Rust reads it");
        assert_eq!(bad("01"), "a number cannot start with 0");
        assert_eq!(bad("-"), "a digit must follow -");
        assert_eq!(bad("+1"), "not a JSON value");
        assert_eq!(bad("1."), "a digit must follow .");
        assert_eq!(bad(".5"), "not a JSON value");
        assert_eq!(bad("1e"), "a digit must follow the exponent");
        assert_eq!(bad("1e+"), "a digit must follow the exponent");
        assert_eq!(Value::Number(5.0).as_u64(), Some(5));
        assert_eq!(Value::Number(5.5).as_u64(), None);
        assert_eq!(Value::Number(-1.0).as_u64(), None);
        assert_eq!(Value::Number(9_007_199_254_740_992.0).as_u64(), None, "past 2^53 - 1 an f64 is not exact");
    }

    /// Section 7: every escape, Thai as it is, a surrogate pair, and what is forbidden.
    #[test]
    fn strings() {
        assert_eq!(parse(r#""\" \\ \/ \b \f \n \r \t""#).unwrap(), Value::from("\" \\ / \u{8} \u{c} \n \r \t"));
        assert_eq!(parse(r#""Aไผ""#).unwrap(), Value::from("Aไผ"), "\\u in either case");
        assert_eq!(parse("\"ไผ่ ภาษาไทย\"").unwrap(), Value::from("ไผ่ ภาษาไทย"), "UTF-8 as it is");
        assert_eq!(parse(r#""𝄞""#).unwrap(), Value::from("\u{1D11E}"), "the RFC's G clef, as a surrogate pair");
        assert_eq!(bad(r#""\uD834""#), "a high surrogate without a low one");
        assert_eq!(bad(r#""\uD834A""#), "a high surrogate without a low one");
        assert_eq!(bad(r#""\uDD1E""#), "a low surrogate without a high one");
        assert_eq!(bad(r#""\u12""#), "\\u needs four hex digits");
        assert_eq!(bad(r#""\x""#), "unknown escape");
        assert_eq!(bad("\"a\nb\""), "a control character must be escaped in a string");
        assert_eq!(bad("\"a\u{1}\""), "a control character must be escaped in a string");
        assert_eq!(bad("\"open"), "a string is not closed");
    }

    /// Section 4 and 5: objects and arrays, empty and nested; what the RFC does not allow.
    #[test]
    fn arrays_and_objects() {
        assert_eq!(parse("[]").unwrap(), Value::Array(vec![]));
        assert_eq!(parse("{}").unwrap(), Value::Object(vec![]));
        assert_eq!(parse("[ 1 , [ ] , { } ]").unwrap(), Value::Array(vec![Value::Number(1.0), Value::Array(vec![]), Value::Object(vec![])]));
        assert_eq!(parse(r#"{"a":1,"a":2}"#).unwrap().get("a"), Some(&Value::Number(1.0)), "a repeated name: the first one is found");
        assert_eq!(bad("[1,]"), "not a JSON value", "no trailing comma");
        assert_eq!(bad(r#"{"a":1,}"#), "expected a member's name in quotes");
        assert_eq!(bad("[1 2]"), "expected , or ] in an array");
        assert_eq!(bad(r#"{"a" 1}"#), "expected : after a member's name");
        assert_eq!(bad("{a:1}"), "expected a member's name in quotes");
        assert_eq!(bad("[1"), "expected , or ] in an array");
        assert_eq!(bad(r#"{"a":1"#), "expected , or } in an object");
    }

    #[test]
    fn deep_nesting_is_refused() {
        let ok = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(parse(&ok).is_ok(), "{MAX_DEPTH} levels are fine");
        let deep = format!("{}{}", "[".repeat(MAX_DEPTH + 1), "]".repeat(MAX_DEPTH + 1));
        assert_eq!(bad(&deep), "nested too deeply");
        assert_eq!(bad(&"{\"a\":".repeat(200)), "nested too deeply");
    }

    #[test]
    fn errors_say_where() {
        let e = parse(r#"{"a": tru}"#).unwrap_err();
        assert_eq!(e.offset, 6);
        assert_eq!(e.to_string(), "JSON: not a JSON value at byte 6");
    }

    #[test]
    fn written_text_reads_back_the_same() {
        let v = Value::object([
            ("name", Value::from("Phai Server 0.1.0")),
            ("thai", Value::from("ไผ่ \"ทดสอบ\" \\ /")),
            ("controls", Value::from("\n\r\t\u{8}\u{c}\u{1}\u{1f}")),
            ("n", Value::from(2_030_000u64)),
            ("f", Value::from(0.25)),
            ("neg", Value::Number(-3.0)),
            ("list", Value::Array(vec![Value::Null, Value::Bool(true), Value::Bool(false)])),
            ("empty", Value::Object(vec![])),
        ]);
        let text = v.to_json();
        assert_eq!(parse(&text).unwrap(), v);
        assert!(text.starts_with(r#"{"name":"Phai Server 0.1.0","thai":"ไผ่ \"ทดสอบ\" \\ /","controls":"\n\r\t\b\f\u0001\u001f","n":2030000,"f":0.25,"neg":-3,"#), "{text}");
        assert_eq!(Value::Number(f64::NAN).to_json(), "null", "JSON has no NaN");
        assert_eq!(Value::Number(1e20).to_json(), "100000000000000000000");
    }
}
