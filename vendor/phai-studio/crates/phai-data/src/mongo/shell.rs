//! mongosh's words, as people type them: relaxed JSON values (unquoted keys, single or double
//! quotes, trailing commas, comments, `ObjectId("...")`, `ISODate("...")`, `new Date(...)`,
//! `NumberLong(..)`, `NumberInt(..)`, `NumberDecimal("...")`, `UUID("...")`, `/regex/flags`...),
//! and statements: `db.<collection>.<method>(...)` with chained cursor methods, `db.<method>(...)`,
//! `show dbs`, `show collections`, `use <db>`, or a bare command document `{...}`.
//!
//! Numbers follow Extended JSON's relaxed rule rather than JavaScript's: a whole number is an
//! int32 when it fits, an int64 when it does not, a double when written with `.` or `e`. A bare
//! `0x...` is binary data (as a grid shows it), not a number.

use super::bson::{self, Doc, Value};

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    /// One of `{ } [ ] ( ) : , . ; - +`.
    P(char),
    Str(String),
    Num(String),
    Id(String),
    Re(String, String),
}

#[derive(Clone, Debug)]
struct T {
    tok: Tok,
    /// A line ends before it: statements may end there.
    line_before: bool,
}

fn ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '$' || (!c.is_ascii() && !c.is_whitespace())
}

fn ident_char(c: char) -> bool {
    ident_start(c) || c.is_ascii_digit()
}

fn lex(text: &str) -> Result<Vec<T>, String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out: Vec<T> = Vec::new();
    let mut i = 0;
    let mut line = true;
    while i < chars.len() {
        let c = chars[i];
        if c == '\n' {
            line = true;
            i += 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i < chars.len() && !(chars[i] == '*' && chars.get(i + 1) == Some(&'/')) {
                if chars[i] == '\n' {
                    line = true;
                }
                i += 1;
            }
            if i >= chars.len() {
                return Err("a /* comment */ is not closed".into());
            }
            i += 2;
            continue;
        }
        let tok = if c == '"' || c == '\'' {
            let mut s = String::new();
            i += 1;
            loop {
                let Some(&d) = chars.get(i) else { return Err(format!("a string is not closed: {c}{s}")) };
                i += 1;
                if d == c {
                    break;
                }
                if d == '\n' {
                    return Err(format!("a string is not closed on its line: {c}{s}"));
                }
                if d == '\\' {
                    let Some(&e) = chars.get(i) else { return Err("a string ends in \\".into()) };
                    i += 1;
                    match e {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'r' => s.push('\r'),
                        'b' => s.push('\u{8}'),
                        'f' => s.push('\u{c}'),
                        'v' => s.push('\u{b}'),
                        '0' => s.push('\0'),
                        'u' => {
                            let code = |i: &mut usize| -> Result<u32, String> {
                                if chars.get(*i) == Some(&'{') {
                                    let end = chars[*i..].iter().position(|c| *c == '}').ok_or("a \\u{...} is not closed")? + *i;
                                    let h: String = chars[*i + 1..end].iter().collect();
                                    *i = end + 1;
                                    return u32::from_str_radix(&h, 16).map_err(|_| format!("\\u{{{h}}} is not a character"));
                                }
                                let h: String = chars.get(*i..*i + 4).ok_or("a \\u needs four hex digits")?.iter().collect();
                                *i += 4;
                                u32::from_str_radix(&h, 16).map_err(|_| format!("\\u{h} is not a character"))
                            };
                            let mut n = code(&mut i)?;
                            if (0xD800..0xDC00).contains(&n) && chars.get(i) == Some(&'\\') && chars.get(i + 1) == Some(&'u') {
                                let mut j = i + 2;
                                let lo = code(&mut j)?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    n = 0x10000 + ((n - 0xD800) << 10) + (lo - 0xDC00);
                                    i = j;
                                }
                            }
                            s.push(char::from_u32(n).unwrap_or('\u{FFFD}'));
                        }
                        'x' => {
                            let h: String = chars.get(i..i + 2).ok_or("a \\x needs two hex digits")?.iter().collect();
                            i += 2;
                            s.push(char::from_u32(u32::from_str_radix(&h, 16).map_err(|_| format!("\\x{h} is not a character"))?).unwrap_or('\u{FFFD}'));
                        }
                        '\n' => {}
                        other => s.push(other),
                    }
                } else {
                    s.push(d);
                }
            }
            Tok::Str(s)
        } else if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let start = i;
            if c == '0' && matches!(chars.get(i + 1), Some('x') | Some('X')) {
                i += 2;
                while chars.get(i).is_some_and(char::is_ascii_hexdigit) {
                    i += 1;
                }
            } else {
                while chars.get(i).is_some_and(char::is_ascii_digit) {
                    i += 1;
                }
                if chars.get(i) == Some(&'.') {
                    i += 1;
                    while chars.get(i).is_some_and(char::is_ascii_digit) {
                        i += 1;
                    }
                }
                if matches!(chars.get(i), Some('e') | Some('E')) {
                    let mut j = i + 1;
                    if matches!(chars.get(j), Some('+') | Some('-')) {
                        j += 1;
                    }
                    if chars.get(j).is_some_and(char::is_ascii_digit) {
                        i = j;
                        while chars.get(i).is_some_and(char::is_ascii_digit) {
                            i += 1;
                        }
                    }
                }
            }
            Tok::Num(chars[start..i].iter().collect())
        } else if ident_start(c) {
            let start = i;
            while chars.get(i).is_some_and(|c| ident_char(*c)) {
                i += 1;
            }
            Tok::Id(chars[start..i].iter().collect())
        } else if c == '/' && matches!(out.last().map(|t| &t.tok), None | Some(Tok::P('(' | ',' | ':' | '[' | '{' | ';' | '-' | '+'))) {
            // A regular expression where a value starts: its pattern as written, its flags.
            i += 1;
            let mut p = String::new();
            let mut class = false;
            loop {
                let Some(&d) = chars.get(i) else { return Err(format!("a /regex/ is not closed: /{p}")) };
                i += 1;
                match d {
                    '\n' => return Err(format!("a /regex/ is not closed on its line: /{p}")),
                    '\\' => {
                        p.push(d);
                        if let Some(&e) = chars.get(i) {
                            p.push(e);
                            i += 1;
                        }
                    }
                    '[' => {
                        class = true;
                        p.push(d);
                    }
                    ']' => {
                        class = false;
                        p.push(d);
                    }
                    '/' if !class => break,
                    _ => p.push(d),
                }
            }
            let start = i;
            while chars.get(i).is_some_and(char::is_ascii_alphabetic) {
                i += 1;
            }
            Tok::Re(p, chars[start..i].iter().collect())
        } else if "{}[]():,.;-+".contains(c) {
            i += 1;
            Tok::P(c)
        } else {
            return Err(format!("{c} is not understood here"));
        };
        out.push(T { tok, line_before: line });
        line = false;
    }
    Ok(out)
}

fn show(t: Option<&T>) -> String {
    match t.map(|t| &t.tok) {
        None => "the end".into(),
        Some(Tok::P(c)) => format!("'{c}'"),
        Some(Tok::Str(s)) => format!("\"{s}\""),
        Some(Tok::Num(n)) => n.clone(),
        Some(Tok::Id(s)) => s.clone(),
        Some(Tok::Re(p, f)) => format!("/{p}/{f}"),
    }
}

struct Parser {
    t: Vec<T>,
    i: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i).map(|t| &t.tok)
    }

    fn next(&mut self) -> Option<Tok> {
        let t = self.t.get(self.i).map(|t| t.tok.clone());
        self.i += 1;
        t
    }

    fn is(&self, c: char) -> bool {
        self.peek() == Some(&Tok::P(c))
    }

    fn eat(&mut self, c: char) -> bool {
        if self.is(c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(format!("'{c}' expected, not {}", show(self.t.get(self.i))))
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.next() {
            Some(Tok::P('{')) => self.doc_rest().map(ejson),
            Some(Tok::P('[')) => {
                let mut a = Vec::new();
                while !self.eat(']') {
                    a.push(self.value()?);
                    if !self.eat(',') {
                        self.expect(']')?;
                        break;
                    }
                }
                Ok(Value::Array(a))
            }
            Some(Tok::Str(s)) => Ok(Value::String(s)),
            Some(Tok::Num(n)) => number(&n, false),
            Some(Tok::P(sign @ ('-' | '+'))) => match self.next() {
                Some(Tok::Num(n)) => number(&n, sign == '-'),
                Some(Tok::Id(id)) if id == "Infinity" => Ok(Value::Double(if sign == '-' { f64::NEG_INFINITY } else { f64::INFINITY })),
                other => Err(format!("a number expected after {sign}, not {}", show(other.map(|tok| T { tok, line_before: false }).as_ref()))),
            },
            Some(Tok::Re(p, f)) => Ok(Value::Regex(p, f)),
            Some(Tok::Id(id)) => self.word(&id),
            other => Err(format!("a value expected, not {}", show(other.map(|tok| T { tok, line_before: false }).as_ref()))),
        }
    }

    /// A document's fields after its `{`.
    fn doc_rest(&mut self) -> Result<Doc, String> {
        let mut d = Doc::new();
        while !self.eat('}') {
            let key = match self.next() {
                Some(Tok::Str(s)) => s,
                Some(Tok::Num(n)) => n,
                Some(Tok::Id(mut s)) => {
                    // a.b written without quotes: one dotted name.
                    while self.is('.') && matches!(self.t.get(self.i + 1).map(|t| &t.tok), Some(Tok::Id(_))) {
                        self.i += 1;
                        if let Some(Tok::Id(part)) = self.next() {
                            s.push('.');
                            s.push_str(&part);
                        }
                    }
                    s
                }
                other => return Err(format!("a field name expected, not {}", show(other.map(|tok| T { tok, line_before: false }).as_ref()))),
            };
            if key.contains('\0') {
                return Err("a field name cannot hold the character NUL".into());
            }
            self.expect(':')?;
            let v = self.value()?;
            d.0.push((key, v));
            if !self.eat(',') {
                self.expect('}')?;
                break;
            }
        }
        Ok(d)
    }

    /// The arguments of a call after its `(`.
    fn args(&mut self) -> Result<Vec<Value>, String> {
        let mut a = Vec::new();
        while !self.eat(')') {
            a.push(self.value()?);
            if !self.eat(',') {
                self.expect(')')?;
                break;
            }
        }
        Ok(a)
    }

    fn word(&mut self, id: &str) -> Result<Value, String> {
        match id {
            "true" => return Ok(Value::Bool(true)),
            "false" => return Ok(Value::Bool(false)),
            "null" => return Ok(Value::Null),
            "undefined" => return Ok(Value::Undefined),
            "Infinity" => return Ok(Value::Double(f64::INFINITY)),
            "NaN" => return Ok(Value::Double(f64::NAN)),
            "new" => {
                return match self.next() {
                    Some(Tok::Id(w)) => self.word(&w),
                    other => Err(format!("a name expected after new, not {}", show(other.map(|tok| T { tok, line_before: false }).as_ref()))),
                }
            }
            "MinKey" | "MaxKey" if !self.is('(') => return Ok(if id == "MinKey" { Value::MinKey } else { Value::MaxKey }),
            _ => {}
        }
        if !self.eat('(') {
            return Err(format!("{id} is not a value Phai knows (strings need quotes)"));
        }
        let a = self.args()?;
        let text = |i: usize| -> Option<String> {
            match a.get(i) {
                Some(Value::String(s)) => Some(s.clone()),
                Some(v @ (Value::Int32(_) | Value::Int64(_) | Value::Double(_))) => bson::cell(v),
                _ => None,
            }
        };
        let bad = || format!("{id}({}) is not understood", a.iter().map(|v| { let mut s = String::new(); bson::shell(v, &mut s); s }).collect::<Vec<_>>().join(", "));
        Ok(match id {
            "ObjectId" | "ObjectID" => match a.first() {
                None => Value::ObjectId(bson::new_oid()),
                Some(Value::String(s)) => Value::ObjectId(bson::oid_parse(s).ok_or_else(|| format!("ObjectId(\"{s}\"): an ObjectId is 24 hex digits"))?),
                _ => return Err(bad()),
            },
            "ISODate" | "Date" => match a.first() {
                None => Value::Date(bson::now_ms()),
                Some(Value::String(s)) => Value::Date(bson::parse_iso(s).ok_or_else(|| format!("{id}(\"{s}\"): not a date Phai reads (2024-01-31, 2024-01-31T13:45:00Z)"))?),
                Some(v) => Value::Date(v.as_i64().ok_or_else(bad)?),
            },
            "NumberLong" | "Long" => Value::Int64(text(0).and_then(|s| s.trim().parse::<i64>().ok()).ok_or_else(bad)?),
            "NumberInt" | "Int32" => Value::Int32(text(0).and_then(|s| s.trim().parse::<i32>().ok()).ok_or_else(bad)?),
            "Double" => Value::Double(text(0).and_then(|s| s.trim().parse::<f64>().ok()).ok_or_else(bad)?),
            "NumberDecimal" | "Decimal128" => Value::Decimal128(text(0).as_deref().and_then(bson::decimal_parse).ok_or_else(bad)?),
            "UUID" => match a.first() {
                None => {
                    let mut b: [u8; 16] = rand::random();
                    b[6] = (b[6] & 0x0F) | 0x40;
                    b[8] = (b[8] & 0x3F) | 0x80;
                    Value::Binary(4, b.to_vec())
                }
                Some(Value::String(s)) => Value::Binary(4, bson::uuid_bytes(s).ok_or_else(|| format!("UUID(\"{s}\"): a UUID is 32 hex digits"))?),
                _ => return Err(bad()),
            },
            "BinData" => match (a.first().and_then(Value::as_i64), a.get(1)) {
                (Some(sub), Some(Value::String(s))) => {
                    use base64::Engine as _;
                    Value::Binary(sub as u8, base64::engine::general_purpose::STANDARD.decode(s.trim()).map_err(|_| bad())?)
                }
                (Some(sub), Some(Value::Binary(0, b))) => Value::Binary(sub as u8, b.clone()),
                _ => return Err(bad()),
            },
            "HexData" => match (a.first().and_then(Value::as_i64), a.get(1)) {
                (Some(sub), Some(Value::String(s))) => Value::Binary(sub as u8, bson::unhex(s).ok_or_else(bad)?),
                _ => return Err(bad()),
            },
            "Timestamp" => match (a.first(), a.get(1)) {
                (Some(Value::Doc(d)), None) => Value::Timestamp(d.int("t").ok_or_else(bad)? as u32, d.int("i").unwrap_or(0) as u32),
                (Some(t), Some(i)) => Value::Timestamp(t.as_i64().ok_or_else(bad)? as u32, i.as_i64().ok_or_else(bad)? as u32),
                _ => return Err(bad()),
            },
            "RegExp" => match (a.first(), a.get(1)) {
                (Some(Value::String(p)), f) => Value::Regex(p.clone(), match f {
                    Some(Value::String(f)) => f.clone(),
                    _ => String::new(),
                }),
                (Some(Value::Regex(p, f)), _) => Value::Regex(p.clone(), f.clone()),
                _ => return Err(bad()),
            },
            "MinKey" => Value::MinKey,
            "MaxKey" => Value::MaxKey,
            "Code" => match a.first() {
                Some(Value::String(s)) => Value::JavaScript(s.clone()),
                _ => return Err(bad()),
            },
            _ => return Err(format!("{id}(...) is not a value Phai knows")),
        })
    }
}

/// A number's token as BSON: int32 when it fits, int64, else double; `0x..` binary data.
fn number(n: &str, neg: bool) -> Result<Value, String> {
    if let Some(h) = n.strip_prefix("0x").or_else(|| n.strip_prefix("0X")) {
        if neg {
            return Err(format!("-{n}: binary data has no sign"));
        }
        let h = if h.len() % 2 == 1 { format!("0{h}") } else { h.to_string() };
        return Ok(Value::Binary(0, bson::unhex(&h).ok_or_else(|| format!("{n} is not hex"))?));
    }
    let text = if neg { format!("-{n}") } else { n.to_string() };
    if !n.contains(['.', 'e', 'E']) {
        if let Ok(v) = text.parse::<i64>() {
            return Ok(match i32::try_from(v) {
                Ok(v) => Value::Int32(v),
                Err(_) => Value::Int64(v),
            });
        }
    }
    text.parse::<f64>().map(Value::Double).map_err(|_| format!("{text} is not a number"))
}

/// Extended JSON's one-field forms (`{"$oid": ...}`, `{"$date": ...}`...) as the values they stand for.
fn ejson(d: Doc) -> Value {
    if d.0.len() == 1 {
        let (k, v) = &d.0[0];
        let found = match (k.as_str(), v) {
            ("$oid", Value::String(s)) => bson::oid_parse(s).map(Value::ObjectId),
            ("$date", Value::String(s)) => bson::parse_iso(s).map(Value::Date),
            ("$date", Value::Doc(n)) => n.str("$numberLong").and_then(|s| s.parse().ok()).map(Value::Date),
            ("$date", n @ (Value::Int32(_) | Value::Int64(_))) => n.as_i64().map(Value::Date),
            ("$numberLong", Value::String(s)) => s.parse().ok().map(Value::Int64),
            ("$numberInt", Value::String(s)) => s.parse().ok().map(Value::Int32),
            ("$numberDouble", Value::String(s)) => match s.as_str() {
                "Infinity" => Some(Value::Double(f64::INFINITY)),
                "-Infinity" => Some(Value::Double(f64::NEG_INFINITY)),
                "NaN" => Some(Value::Double(f64::NAN)),
                s => s.parse().ok().map(Value::Double),
            },
            ("$numberDecimal", Value::String(s)) => bson::decimal_parse(s).map(Value::Decimal128),
            ("$uuid", Value::String(s)) => bson::uuid_bytes(s).map(|b| Value::Binary(4, b)),
            ("$minKey", _) => Some(Value::MinKey),
            ("$maxKey", _) => Some(Value::MaxKey),
            _ => None,
        };
        if let Some(v) = found {
            return v;
        }
    }
    Value::Doc(d)
}

/// One value, the whole of `text`: `{a: 1}`, `ObjectId("...")`, `42`, `'ไผ่'`.
pub fn parse_value(text: &str) -> Result<Value, String> {
    let mut p = Parser { t: lex(text)?, i: 0 };
    let v = p.value()?;
    if p.i < p.t.len() {
        return Err(format!("{} is more than one value", show(p.t.get(p.i))));
    }
    Ok(v)
}

/// One statement of mongosh's.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    ShowDbs,
    ShowCollections,
    Use(String),
    /// A command document, run in the database in use (`{...}`, `db.runCommand({...})`).
    Command(Doc),
    /// A command run in `admin` (`db.adminCommand({...})`).
    Admin(Doc),
    /// `db.<method>(args)`.
    Db { method: String, args: Vec<Value> },
    /// `db.<coll>.<method>(args).<chained>(args)...`.
    Coll { coll: String, method: String, args: Vec<Value>, chain: Vec<(String, Vec<Value>)> },
}

impl Parser {
    fn statement(&mut self) -> Result<Stmt, String> {
        match self.peek().cloned() {
            Some(Tok::P('{')) => {
                self.i += 1;
                Ok(Stmt::Command(self.doc_rest()?))
            }
            Some(Tok::Id(w)) if w == "show" => {
                self.i += 1;
                match self.next() {
                    Some(Tok::Id(what)) => match what.as_str() {
                        "dbs" | "databases" => Ok(Stmt::ShowDbs),
                        "collections" | "tables" => Ok(Stmt::ShowCollections),
                        _ => Err(format!("show {what}: Phai knows show dbs and show collections")),
                    },
                    _ => Err("show what? show dbs, or show collections".into()),
                }
            }
            Some(Tok::Id(w)) if w == "use" => {
                self.i += 1;
                match self.next() {
                    Some(Tok::Id(db)) | Some(Tok::Str(db)) => {
                        // A database's name may have a - in it.
                        let mut db = db;
                        while self.is('-') && self.t.get(self.i).is_some_and(|t| !t.line_before) {
                            self.i += 1;
                            match self.next() {
                                Some(Tok::Id(p)) | Some(Tok::Num(p)) => {
                                    db.push('-');
                                    db.push_str(&p);
                                }
                                _ => return Err("use <database>".into()),
                            }
                        }
                        Ok(Stmt::Use(db))
                    }
                    _ => Err("use <database>".into()),
                }
            }
            Some(Tok::Id(w)) if w == "db" => {
                self.i += 1;
                let mut names: Vec<String> = Vec::new();
                let mut coll: Option<String> = None;
                loop {
                    if self.eat('[') {
                        match self.next() {
                            Some(Tok::Str(s)) => coll = Some(s),
                            _ => return Err("db[\"<collection>\"] expected".into()),
                        }
                        self.expect(']')?;
                        continue;
                    }
                    if !self.eat('.') {
                        break;
                    }
                    match self.next() {
                        Some(Tok::Id(n)) => names.push(n),
                        other => return Err(format!("a name expected after db., not {}", show(other.map(|tok| T { tok, line_before: false }).as_ref()))),
                    }
                    if self.is('(') {
                        break;
                    }
                }
                let Some(method) = names.pop() else { return Err("db.<collection>.<method>(...) expected".into()) };
                self.expect('(')?;
                let args = self.args()?;
                if method == "getCollection" && coll.is_none() && names.is_empty() {
                    let Some(Value::String(c)) = args.first() else { return Err("db.getCollection(\"<name>\") expected".into()) };
                    coll = Some(c.clone());
                    // The method after it.
                    self.expect('.')?;
                    let Some(Tok::Id(m)) = self.next() else { return Err("a method expected after getCollection(...)".into()) };
                    self.expect('(')?;
                    let args = self.args()?;
                    return self.chained(coll.unwrap_or_default(), m, args);
                }
                match (coll, names.is_empty()) {
                    (None, true) => match method.as_str() {
                        "runCommand" | "adminCommand" => {
                            let cmd = match args.into_iter().next() {
                                Some(Value::Doc(d)) => d,
                                Some(Value::String(s)) => Doc::new().with(&s, 1),
                                _ => return Err(format!("db.{method}({{...}}) expected")),
                            };
                            Ok(if method == "runCommand" { Stmt::Command(cmd) } else { Stmt::Admin(cmd) })
                        }
                        _ => Ok(Stmt::Db { method, args }),
                    },
                    (Some(c), true) => self.chained(c, method, args),
                    (Some(c), false) => self.chained(format!("{c}.{}", names.join(".")), method, args),
                    (None, false) => self.chained(names.join("."), method, args),
                }
            }
            other => Err(format!("{} does not start a statement Phai knows (db.<collection>.find(...), show dbs, {{command}})", show(other.map(|tok| T { tok, line_before: false }).as_ref()))),
        }
    }

    fn chained(&mut self, coll: String, method: String, args: Vec<Value>) -> Result<Stmt, String> {
        let mut chain = Vec::new();
        while self.eat('.') {
            let Some(Tok::Id(m)) = self.next() else { return Err("a method expected after '.'".into()) };
            self.expect('(')?;
            chain.push((m, self.args()?));
        }
        Ok(Stmt::Coll { coll, method, args, chain })
    }
}

/// Every statement of `text`, split at `;` or at the end of a line where a statement may end (a
/// line starting with `.` goes on with the one before).
pub fn statements(text: &str) -> Result<Vec<Stmt>, String> {
    let mut p = Parser { t: lex(text)?, i: 0 };
    let mut out = Vec::new();
    while p.i < p.t.len() {
        if p.eat(';') {
            continue;
        }
        out.push(p.statement()?);
        match p.t.get(p.i) {
            None => {}
            Some(t) if t.tok == Tok::P(';') || t.line_before => {}
            Some(_) => return Err(format!("{} after a statement: one statement a line, or ; between them", show(p.t.get(p.i)))),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(t: &str) -> Value {
        parse_value(t).unwrap_or_else(|e| panic!("{t}: {e}"))
    }

    #[test]
    fn relaxed_json() {
        let d = v("{name: 'ไผ่', \"age\": 3, nested: {a: [1, 2.5, -3, ], b: null}, ok: true, }");
        let Value::Doc(d) = d else { panic!() };
        assert_eq!(d.get("name"), Some(&Value::String("ไผ่".into())));
        assert_eq!(d.get("age"), Some(&Value::Int32(3)));
        let n = d.doc("nested").unwrap();
        assert_eq!(n.array("a").unwrap(), &vec![Value::Int32(1), Value::Double(2.5), Value::Int32(-3)]);
        assert_eq!(n.get("b"), Some(&Value::Null));
        assert_eq!(v("{ไผ่: 1}"), Value::Doc(Doc::new().with("ไผ่", 1)));
        assert_eq!(v("{$set: {'a.b': 1}, c.d: 2}"), Value::Doc(Doc::new().with("$set", Doc::new().with("a.b", 1)).with("c.d", 2)));
        assert_eq!(v("5000000000"), Value::Int64(5_000_000_000));
        assert_eq!(v("1e3"), Value::Double(1000.0));
        assert_eq!(v("'it\\'s \\u0e44\\u0e1c\\u0e48'"), Value::String("it's ไผ่".into()));
        assert_eq!(v("// a comment\n{a: /* here */ 1}"), Value::Doc(Doc::new().with("a", 1)));
        assert_eq!(v("0x0102ff"), Value::Binary(0, vec![1, 2, 255]));
        assert!(parse_value("{a: }").is_err());
        assert!(parse_value("{a: 1} {b: 2}").is_err());
        assert!(parse_value("hello").is_err());
        assert!(parse_value("'open").is_err());
    }

    #[test]
    fn mongosh_values() {
        assert_eq!(v("ObjectId(\"507f1f77bcf86cd799439011\")"), Value::ObjectId(bson::oid_parse("507f1f77bcf86cd799439011").unwrap()));
        assert!(matches!(v("ObjectId()"), Value::ObjectId(_)));
        assert!(parse_value("ObjectId('xyz')").is_err());
        assert_eq!(v("ISODate('2023-11-14T22:13:20.123Z')"), Value::Date(1_700_000_000_123));
        assert_eq!(v("new Date(\"2000-02-29\")"), Value::Date(951_782_400_000));
        assert_eq!(v("new Date(0)"), Value::Date(0));
        assert_eq!(v("NumberLong(5)"), Value::Int64(5));
        assert_eq!(v("NumberLong('9223372036854775807')"), Value::Int64(i64::MAX));
        assert_eq!(v("NumberInt('7')"), Value::Int32(7));
        assert_eq!(v("NumberDecimal('1.50')"), Value::Decimal128(bson::decimal_parse("1.50").unwrap()));
        assert_eq!(v("UUID('00112233-4455-6677-8899-aabbccddeeff')"), Value::Binary(4, bson::uuid_bytes("00112233445566778899aabbccddeeff").unwrap()));
        assert_eq!(v("BinData(0, 'AQL/')"), Value::Binary(0, vec![1, 2, 255]));
        assert_eq!(v("BinData(5,0x0102)"), Value::Binary(5, vec![1, 2]));
        assert_eq!(v("Timestamp(5, 1)"), Value::Timestamp(5, 1));
        assert_eq!(v("Timestamp({t: 5, i: 1})"), Value::Timestamp(5, 1));
        assert_eq!(v("/^ไผ่.*\\/x/i"), Value::Regex("^ไผ่.*\\/x".into(), "i".into()));
        assert_eq!(v("{a: /[/]/}"), Value::Doc(Doc::new().with("a", Value::Regex("[/]".into(), String::new()))));
        assert_eq!(v("MinKey()"), Value::MinKey);
        assert_eq!(v("{\"$oid\": \"507f1f77bcf86cd799439011\"}"), v("ObjectId('507f1f77bcf86cd799439011')"));
        assert_eq!(v("{$date: '2000-02-29T00:00:00Z'}"), Value::Date(951_782_400_000));
        assert_eq!(v("{$numberLong: '5'}"), Value::Int64(5));
        assert_eq!(v("-Infinity"), Value::Double(f64::NEG_INFINITY));
    }

    /// What a grid shows reads back as the same value.
    #[test]
    fn shown_values_read_back() {
        let d = Doc::new()
            .with("oid", Value::ObjectId(bson::new_oid()))
            .with("date", Value::Date(1_700_000_000_123))
            .with("uuid", Value::Binary(4, vec![7; 16]))
            .with("bin", Value::Binary(0, vec![1, 2]))
            .with("bin5", Value::Binary(5, vec![1, 2]))
            .with("dec", Value::Decimal128(bson::decimal_parse("-1.5E+10").unwrap()))
            .with("ts", Value::Timestamp(9, 2))
            .with("re", Value::Regex("a/b".into(), "im".into()))
            .with("thai", "ไผ่ \"สีสุก\"\n")
            .with("arr", vec![Value::Int32(1), Value::Double(2.5), Value::Null, Value::Bool(false), Value::MaxKey]);
        let text = bson::doc_text(&d);
        let mut back = d.clone();
        // A regex's / comes back escaped, as JavaScript writes it.
        back.set("re", Value::Regex("a\\/b".into(), "im".into()));
        assert_eq!(v(&text), Value::Doc(back), "{text}");
    }

    type Parts<'a> = (&'a str, &'a str, &'a [Value], &'a [(String, Vec<Value>)]);

    fn coll(s: &Stmt) -> Parts<'_> {
        match s {
            Stmt::Coll { coll, method, args, chain } => (coll, method, args, chain),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn statements_as_mongosh_takes_them() {
        let s = statements("db.people.find({age: {$gt: 30}}, {name: 1}).sort({name: -1}).limit(5).skip(2)").unwrap();
        assert_eq!(s.len(), 1);
        let (c, m, a, ch) = coll(&s[0]);
        assert_eq!((c, m), ("people", "find"));
        assert_eq!(a.len(), 2);
        assert_eq!(ch.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["sort", "limit", "skip"]);
        assert_eq!(ch[1].1, vec![Value::Int32(5)]);

        // Several statements: by ; or by lines; a line starting with . goes on.
        let s = statements("use shop\ndb.items.insertOne({name: 'ไผ่'}); db.items.countDocuments({})\ndb.items.find()\n  .limit(1)\n\nshow collections\nshow dbs\n{ping: 1}\ndb.runCommand({buildInfo: 1})\ndb.adminCommand('listDatabases')").unwrap();
        assert_eq!(s.len(), 9, "{s:?}");
        assert_eq!(s[0], Stmt::Use("shop".into()));
        assert_eq!(coll(&s[1]).1, "insertOne");
        assert_eq!(coll(&s[2]).1, "countDocuments");
        assert_eq!(coll(&s[3]).3.len(), 1);
        assert_eq!(s[4], Stmt::ShowCollections);
        assert_eq!(s[5], Stmt::ShowDbs);
        assert_eq!(s[6], Stmt::Command(Doc::new().with("ping", 1)));
        assert_eq!(s[7], Stmt::Command(Doc::new().with("buildInfo", 1)));
        assert_eq!(s[8], Stmt::Admin(Doc::new().with("listDatabases", 1)));

        // Statements across lines inside their brackets.
        let s = statements("db.c.updateMany(\n  {a: 1},\n  {$set: {b: 'สอง'}}\n)\ndb.c.aggregate([\n {$match: {a: 1}},\n {$group: {_id: '$b', n: {$sum: 1}}}\n])").unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(coll(&s[1]).2.len(), 1);

        // Collections with dots, getCollection, db["..."], db methods.
        assert_eq!(coll(&statements("db.system.users.find()").unwrap()[0]).0, "system.users");
        assert_eq!(coll(&statements("db.getCollection('my-coll').find().limit(2)").unwrap()[0]).0, "my-coll");
        assert_eq!(coll(&statements("db['ไผ่'].drop()").unwrap()[0]).0, "ไผ่");
        assert_eq!(statements("db.createCollection(\"x\")").unwrap()[0], Stmt::Db { method: "createCollection".into(), args: vec![Value::String("x".into())] });
        assert_eq!(statements("db.getCollectionNames()").unwrap()[0], Stmt::Db { method: "getCollectionNames".into(), args: vec![] });
        assert_eq!(statements("db.c.find({a: /x/i})").unwrap().len(), 1);
        assert_eq!(statements("use my-db").unwrap()[0], Stmt::Use("my-db".into()));

        // Mistakes say where.
        assert!(statements("db.c.find({a: 1}) db.c.find()").is_err());
        assert!(statements("select * from t").is_err());
        assert!(statements("db.c.find(").is_err());
        assert!(statements("show users").is_err());
    }
}
