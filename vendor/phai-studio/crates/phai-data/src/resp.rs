//! Redis's protocol (RESP2, and RESP3 when the server takes HELLO 3), from its specification
//! (redis.io/docs/reference/protocol-spec). Valkey, Garnet and the other servers that speak it are
//! reached the same way. A key is shown as a table: its rows are what its type holds - a string's
//! value, a hash's fields, a list's items, a set's members, a sorted set's members and scores, a
//! stream's entries - and the Query window takes commands a line each, as redis-cli does.

use std::io::{BufRead, BufReader, Read, Write};
use crate::net::Socket;
use std::time::Duration;

use crate::wire::Result1;
use crate::Column;
pub use crate::pg::Login;

/// At most this many keys are listed for a database (SCAN, never KEYS *).
pub const MAX_KEYS: usize = 1000;

enum Stream {
    Plain(Socket),
    Tls(Box<crate::tls::TlsStream<Socket>>),
}

impl Read for Stream {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(b),
            Stream::Tls(s) => s.read(b),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(b),
            Stream::Tls(s) => s.write(b),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            Stream::Tls(s) => s.flush(),
        }
    }
}

/// A reply, as RESP2 and RESP3 have them.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Simple(String),
    Error(String),
    Int(i64),
    /// A bulk string; RESP2's null bulk string is `Null`.
    Bulk(Vec<u8>),
    Array(Vec<Value>),
    Map(Vec<(Value, Value)>),
    Set(Vec<Value>),
    /// A double, a big number or a verbatim string, kept as the server wrote it.
    Text(String),
    Bool(bool),
    Null,
    /// Out-of-band data (RESP3 push): skipped where a reply is wanted.
    Push(Vec<Value>),
}

fn bad(what: &str) -> String {
    format!("Redis: {what}")
}

fn line(r: &mut impl BufRead) -> Result<String, String> {
    let mut b = Vec::new();
    r.read_until(b'\n', &mut b).map_err(|e| bad(&e.to_string()))?;
    if b.is_empty() {
        return Err(bad("the server closed the connection"));
    }
    if !b.ends_with(b"\r\n") {
        return Err(bad("a reply's line did not end with CRLF"));
    }
    b.truncate(b.len() - 2);
    Ok(String::from_utf8_lossy(&b).into_owned())
}

fn number(s: &str) -> Result<i64, String> {
    s.parse().map_err(|_| bad(&format!("{s:?} is not a number")))
}

fn exact(r: &mut impl BufRead, n: usize) -> Result<Vec<u8>, String> {
    let mut b = vec![0; n + 2];
    r.read_exact(&mut b).map_err(|e| bad(&e.to_string()))?;
    b.truncate(n);
    Ok(b)
}

/// One reply read from the stream.
pub fn read_value(r: &mut impl BufRead) -> Result<Value, String> {
    let l = line(r)?;
    if l.is_empty() {
        return Err(bad("an empty reply line"));
    }
    let (kind, rest) = l.split_at(1);
    Ok(match kind {
        "+" => Value::Simple(rest.into()),
        "-" => Value::Error(rest.into()),
        "!" => Value::Error(String::from_utf8_lossy(&exact(r, number(rest)? as usize)?).into_owned()),
        ":" => Value::Int(number(rest)?),
        "$" => match number(rest)? {
            n if n < 0 => Value::Null,
            n => Value::Bulk(exact(r, n as usize)?),
        },
        "*" | "~" | ">" => {
            let n = number(rest)?;
            if n < 0 {
                return Ok(Value::Null);
            }
            let list = (0..n).map(|_| read_value(r)).collect::<Result<Vec<_>, _>>()?;
            match kind {
                "*" => Value::Array(list),
                "~" => Value::Set(list),
                _ => Value::Push(list),
            }
        }
        "%" | "|" => {
            let n = number(rest)?;
            let mut pairs = Vec::new();
            for _ in 0..n {
                let k = read_value(r)?;
                pairs.push((k, read_value(r)?));
            }
            if kind == "|" {
                // Attributes come before the reply they describe: the reply is what is wanted.
                return read_value(r);
            }
            Value::Map(pairs)
        }
        "_" => Value::Null,
        "#" => Value::Bool(rest == "t"),
        "," | "(" => Value::Text(rest.into()),
        "=" => {
            let b = exact(r, number(rest)? as usize)?;
            // A verbatim string starts with its format: "txt:" or "mkd:".
            Value::Text(String::from_utf8_lossy(b.get(4..).unwrap_or(&b)).into_owned())
        }
        _ => return Err(bad(&format!("an unknown reply {l:?}"))),
    })
}

/// A command as RESP sends it: an array of bulk strings.
pub fn encode(args: &[Vec<u8>]) -> Vec<u8> {
    let mut out = format!("*{}\r\n", args.len()).into_bytes();
    for a in args {
        out.extend_from_slice(format!("${}\r\n", a.len()).as_bytes());
        out.extend_from_slice(a);
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// A line split into a command's words as redis-cli splits it: spaces between words, "double
/// quotes" with \n \r \t \b \a \\ \" and \xHH, 'single quotes' with only \' kept.
pub fn tokenize(text: &str) -> Result<Vec<Vec<u8>>, String> {
    let b = text.as_bytes();
    let mut words = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let mut w = Vec::new();
        match b[i] {
            b'"' => {
                i += 1;
                loop {
                    match b.get(i) {
                        None => return Err(bad("a quote is not closed")),
                        Some(b'"') => break,
                        Some(b'\\') => {
                            let c = *b.get(i + 1).ok_or_else(|| bad("a quote is not closed"))?;
                            i += 1;
                            match c {
                                b'n' => w.push(b'\n'),
                                b'r' => w.push(b'\r'),
                                b't' => w.push(b'\t'),
                                b'b' => w.push(8),
                                b'a' => w.push(7),
                                b'x' if b.len() > i + 2 && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() => {
                                    w.push(u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("0"), 16).unwrap_or(0));
                                    i += 2;
                                }
                                c => w.push(c),
                            }
                        }
                        Some(&c) => w.push(c),
                    }
                    i += 1;
                }
                i += 1;
            }
            b'\'' => {
                i += 1;
                loop {
                    match b.get(i) {
                        None => return Err(bad("a quote is not closed")),
                        Some(b'\'') => break,
                        Some(b'\\') if b.get(i + 1) == Some(&b'\'') => {
                            w.push(b'\'');
                            i += 1;
                        }
                        Some(&c) => w.push(c),
                    }
                    i += 1;
                }
                i += 1;
            }
            _ => {
                while i < b.len() && !b[i].is_ascii_whitespace() {
                    w.push(b[i]);
                    i += 1;
                }
            }
        }
        if i < b.len() && !b[i].is_ascii_whitespace() {
            return Err(bad("a closing quote must be followed by a space"));
        }
        words.push(w);
    }
    Ok(words)
}

/// Bytes as text: UTF-8 as it is (Thai and all), anything else as 0x hex.
pub fn bytes_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => format!("0x{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
    }
}

/// A reply as one cell's text; None for a null. Nested replies are written out in brackets.
pub fn text(v: &Value) -> Option<String> {
    Some(match v {
        Value::Simple(s) | Value::Error(s) | Value::Text(s) => s.clone(),
        Value::Int(n) => n.to_string(),
        Value::Bulk(b) => bytes_text(b),
        Value::Bool(b) => b.to_string(),
        Value::Null => return None,
        Value::Array(l) | Value::Set(l) | Value::Push(l) => format!("[{}]", l.iter().map(|x| text(x).unwrap_or_else(|| "(nil)".into())).collect::<Vec<_>>().join(", ")),
        Value::Map(m) => format!("{{{}}}", m.iter().map(|(k, x)| format!("{}: {}", text(k).unwrap_or_default(), text(x).unwrap_or_else(|| "(nil)".into()))).collect::<Vec<_>>().join(", ")),
    })
}

/// Commands whose array reply is field / value pairs, shown so in RESP2 as RESP3 shows a map.
const PAIRS: [&str; 4] = ["HGETALL", "CONFIG", "XINFO", "HELLO"];

type Pair = (Option<String>, Option<String>);

/// A reply as a grid: a scalar one `value`; a list `#` and `value`; a map (or a RESP2 reply that
/// is pairs) `field` and `value`; a sorted set WITHSCORES `member` and `score`.
pub fn to_result(command: &str, v: Value, max: usize) -> Result<(Result1, bool), String> {
    let cmd = command.trim_start().to_ascii_uppercase();
    let cut_rows = |mut rows: Vec<Vec<Option<String>>>| {
        let cut = rows.len() > max;
        rows.truncate(max);
        (rows, cut)
    };
    let pairs = |p: Vec<Pair>, a: &str, b: &str| {
        let (rows, cut) = cut_rows(p.into_iter().map(|(k, v)| vec![k, v]).collect());
        (Result1 { columns: vec![a.into(), b.into()], rows, affected: 0, kinds: Vec::new(), tables: Vec::new() }, cut)
    };
    Ok(match v {
        Value::Error(e) => return Err(e),
        Value::Map(m) => pairs(m.into_iter().map(|(k, v)| (text(&k), text(&v))).collect(), "field", "value"),
        Value::Array(l) | Value::Set(l) | Value::Push(l) => {
            let scores = cmd.starts_with('Z') && cmd.contains("WITHSCORES");
            if scores && !l.is_empty() && l.iter().all(|x| matches!(x, Value::Array(p) if p.len() == 2)) {
                // RESP3: [member, score] pairs.
                pairs(l.iter().map(|x| if let Value::Array(p) = x { (text(&p[0]), text(&p[1])) } else { (None, None) }).collect(), "member", "score")
            } else if (scores || PAIRS.iter().any(|p| cmd.starts_with(p))) && l.len() % 2 == 0 {
                let (a, b) = if scores { ("member", "score") } else { ("field", "value") };
                pairs(l.chunks(2).map(|p| (text(&p[0]), text(&p[1]))).collect(), a, b)
            } else {
                let (rows, cut) = cut_rows(l.iter().enumerate().map(|(i, x)| vec![Some(i.to_string()), text(x)]).collect());
                (Result1 { columns: vec!["#".into(), "value".into()], rows, affected: 0, kinds: Vec::new(), tables: Vec::new() }, cut)
            }
        }
        other => (Result1 { columns: vec!["value".into()], rows: vec![vec![text(&other)]], affected: 0, kinds: Vec::new(), tables: Vec::new() }, false),
    })
}

/// One connection to the server, open until dropped.
pub struct Conn {
    s: BufReader<Stream>,
    /// The server's version, as it says it.
    pub server_version: String,
    /// Inside a transaction (begin): the writes kept to be sent between MULTI and EXEC at commit,
    /// so that what they need to read first (a key's type, a field's value) is still read now.
    queued: Option<Vec<Vec<Vec<u8>>>>,
}

impl Conn {
    /// Connects and logs in. `l.database`: the database's number (`0` when empty). A user is
    /// logged in by ACL (AUTH user password), a password alone by AUTH password.
    pub fn connect(l: &Login) -> Result<Conn, String> {
        let tcp = crate::net::dial(l.host, l.port, Duration::from_secs(10), l.ssh.as_ref()).map_err(|e| format!("{}:{}: {e}", l.host, l.port))?;
        tcp.set_read_timeout(Some(Duration::from_secs(60))).ok();
        tcp.set_nodelay(true).ok();
        let stream = if l.ssl {
            Stream::Tls(Box::new(crate::tls::connect(l.host, tcp, l.trust_cert, false).map_err(|e| format!("TLS: {e}"))?))
        } else {
            Stream::Plain(tcp)
        };
        let mut c = Conn { s: BufReader::new(stream), server_version: String::new(), queued: None };
        if !l.password.is_empty() {
            let mut args = vec![b"AUTH".to_vec()];
            if !l.user.is_empty() {
                args.push(l.user.as_bytes().to_vec());
            }
            args.push(l.password.as_bytes().to_vec());
            if let Value::Error(e) = c.call(&args)? {
                return Err(e);
            }
        }
        // RESP3 when the server has it: maps come as maps. A server without HELLO stays on RESP2.
        if let Ok(Value::Map(m)) = c.call(&[b"HELLO".to_vec(), b"3".to_vec()]) {
            c.server_version = m.iter().find(|(k, _)| text(k).as_deref() == Some("version")).and_then(|(_, v)| text(v)).unwrap_or_default();
        }
        if c.server_version.is_empty() {
            if let Ok(info) = c.call(&[b"INFO".to_vec(), b"server".to_vec()]) {
                let info = text(&info).unwrap_or_default();
                c.server_version = info.lines().find_map(|x| x.strip_prefix("redis_version:").or_else(|| x.strip_prefix("garnet_version:")).or_else(|| x.strip_prefix("valkey_version:"))).unwrap_or("").trim().to_string();
            }
        }
        let db = l.database.trim();
        if !db.is_empty() && db != "0" {
            if let Value::Error(e) = c.call(&[b"SELECT".to_vec(), db.as_bytes().to_vec()])? {
                return Err(e);
            }
        }
        Ok(c)
    }

    /// One command, its reply (pushes skipped); an error reply is a Value, not an Err.
    fn call(&mut self, args: &[Vec<u8>]) -> Result<Value, String> {
        let w = self.s.get_mut();
        w.write_all(&encode(args)).map_err(|e| bad(&e.to_string()))?;
        w.flush().map_err(|e| bad(&e.to_string()))?;
        loop {
            match read_value(&mut self.s)? {
                Value::Push(_) => continue,
                v => return Ok(v),
            }
        }
    }

    /// A command whose error reply is an Err.
    fn ok(&mut self, args: &[&[u8]]) -> Result<Value, String> {
        match self.call(&args.iter().map(|a| a.to_vec()).collect::<Vec<_>>())? {
            Value::Error(e) => Err(e),
            v => Ok(v),
        }
    }

    /// A write: how many it changed - its integer reply, 1 for OK, or 1 when kept for a
    /// transaction's EXEC.
    fn count(&mut self, args: &[&[u8]]) -> Result<u64, String> {
        if let Some(q) = &mut self.queued {
            q.push(args.iter().map(|a| a.to_vec()).collect());
            return Ok(1);
        }
        Ok(match self.ok(args)? {
            Value::Int(n) => n.max(0) as u64,
            _ => 1,
        })
    }

    /// Runs `text` (commands, a line each, as redis-cli takes them; a line starting with # or --
    /// is a comment); every result in order, each with whether rows past `max` were cut. An
    /// error reply stops it there.
    pub fn query(&mut self, text: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let mut out = Vec::new();
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("--")) {
            let args = tokenize(line)?;
            if args.is_empty() {
                continue;
            }
            let v = self.call(&args)?;
            out.push(to_result(line, v, max)?);
        }
        Ok(out)
    }

    /// One statement with value marks: Redis has none, so only a command without values is taken.
    pub fn execute(&mut self, text: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        if !params.is_empty() {
            return Err("Redis has no statements with values: write the command with its values in it".into());
        }
        self.query(text, max)?.pop().ok_or_else(|| "no command".into())
    }

    /// The databases: as many as `CONFIG GET databases` says (16 when it does not), by number.
    pub fn databases(&mut self) -> Result<Vec<String>, String> {
        let n = match self.call(&[b"CONFIG".to_vec(), b"GET".to_vec(), b"databases".to_vec()]) {
            Ok(Value::Map(m)) => m.first().and_then(|(_, v)| text(v)),
            Ok(Value::Array(l)) => l.get(1).and_then(text),
            _ => None,
        };
        let n: usize = n.and_then(|n| n.parse().ok()).filter(|n| *n > 0).unwrap_or(16);
        Ok((0..n).map(|i| i.to_string()).collect())
    }

    /// The keys of a database (SCAN, at most [`MAX_KEYS`]), sorted: name, and false (no views).
    pub fn tables(&mut self, _database: &str) -> Result<Vec<(String, bool)>, String> {
        let mut keys = Vec::new();
        let mut cursor = b"0".to_vec();
        loop {
            let (next, items) = self.scan_step(&[b"SCAN", &cursor, b"COUNT", b"1000"])?;
            keys.extend(items.iter().filter_map(text));
            cursor = next;
            if cursor == b"0" || keys.len() >= MAX_KEYS {
                break;
            }
        }
        keys.sort();
        keys.dedup();
        keys.truncate(MAX_KEYS);
        Ok(keys.into_iter().map(|k| (k, false)).collect())
    }

    /// One SCAN-family step: the next cursor and the items it gave (a map's as key, value...).
    fn scan_step(&mut self, args: &[&[u8]]) -> Result<(Vec<u8>, Vec<Value>), String> {
        let Value::Array(mut parts) = self.ok(args)? else { return Err(bad("a SCAN reply is not [cursor, items]")) };
        if parts.len() != 2 {
            return Err(bad("a SCAN reply is not [cursor, items]"));
        }
        let items = match parts.pop().unwrap_or(Value::Null) {
            Value::Array(l) | Value::Set(l) => l,
            Value::Map(m) => m.into_iter().flat_map(|(k, v)| [k, v]).collect(),
            _ => Vec::new(),
        };
        Ok((text(&parts[0]).unwrap_or_default().into_bytes(), items))
    }

    fn key_type(&mut self, key: &str) -> Result<String, String> {
        Ok(text(&self.ok(&[b"TYPE", key.as_bytes()])?).unwrap_or_default())
    }

    /// A key's columns by its type: string `value`; hash `field`, `value`; list `index`,
    /// `value`; set `member`; zset `member`, `score`; stream `id`, `fields`.
    pub fn columns(&mut self, _database: &str, table: &str) -> Result<Vec<Column>, String> {
        let ty = self.key_type(table)?;
        Ok(columns_of(&ty)?.iter().map(|(name, key)| Column { name: name.to_string(), ty: ty.clone(), nullable: false, key: if *key { "PRI".into() } else { String::new() } }).collect())
    }

    /// The first `n` items of a key, and whether there were more.
    pub fn rows(&mut self, _database: &str, table: &str, n: usize) -> Result<(Result1, bool), String> {
        let ty = self.key_type(table)?;
        let columns: Vec<String> = columns_of(&ty)?.iter().map(|(c, _)| c.to_string()).collect();
        let k = table.as_bytes();
        let last = n.to_string();
        let want = (n + 1).to_string();
        let mut rows: Vec<Vec<Option<String>>> = match ty.as_str() {
            "string" => vec![vec![text(&self.ok(&[b"GET", k])?)]],
            "hash" => self.scan_all(b"HSCAN", k, n + 1)?.chunks(2).map(|p| vec![text(&p[0]), p.get(1).and_then(text)]).collect(),
            "set" => self.scan_all(b"SSCAN", k, n + 1)?.iter().map(|m| vec![text(m)]).collect(),
            "list" => match self.ok(&[b"LRANGE", k, b"0", last.as_bytes()])? {
                Value::Array(l) => l.iter().enumerate().map(|(i, v)| vec![Some(i.to_string()), text(v)]).collect(),
                _ => Vec::new(),
            },
            "zset" => match self.ok(&[b"ZRANGE", k, b"0", last.as_bytes(), b"WITHSCORES"])? {
                Value::Array(l) if !l.is_empty() && l.iter().all(|x| matches!(x, Value::Array(_))) => l.iter().map(|x| if let Value::Array(p) = x { vec![p.first().and_then(text), p.get(1).and_then(text)] } else { vec![None, None] }).collect(),
                Value::Array(l) => l.chunks(2).map(|p| vec![text(&p[0]), p.get(1).and_then(text)]).collect(),
                _ => Vec::new(),
            },
            "stream" => match self.ok(&[b"XRANGE", k, b"-", b"+", b"COUNT", want.as_bytes()])? {
                Value::Array(l) => l
                    .iter()
                    .map(|e| match e {
                        Value::Array(p) if p.len() == 2 => vec![text(&p[0]), Some(fields_text(&p[1]))],
                        other => vec![text(other), None],
                    })
                    .collect(),
                _ => Vec::new(),
            },
            _ => vec![vec![self.ok(&[b"GET", k]).ok().and_then(|v| text(&v))]],
        };
        let cut = rows.len() > n;
        rows.truncate(n);
        Ok((Result1 { columns, rows, affected: 0, kinds: Vec::new(), tables: Vec::new() }, cut))
    }

    /// HSCAN / SSCAN through a key until at least `want` items (a hash's field and value count
    /// as one) or its end.
    fn scan_all(&mut self, command: &[u8], key: &[u8], want: usize) -> Result<Vec<Value>, String> {
        let per = if command == b"HSCAN" { 2 } else { 1 };
        let mut items = Vec::new();
        let mut cursor = b"0".to_vec();
        loop {
            let (next, got) = self.scan_step(&[command, key, &cursor, b"COUNT", b"1000"])?;
            items.extend(got);
            cursor = next;
            if cursor == b"0" || items.len() >= want * per {
                break;
            }
        }
        items.truncate(want * per);
        Ok(items)
    }

    /// Redis has no plans: a command does what it says.
    pub fn plan(&mut self, _text: &str) -> Result<Vec<(usize, String)>, String> {
        Err("Redis has no query plans: a command does just what it says".into())
    }

    /// Starts a transaction on this connection: the edits' writes are kept, and commit sends
    /// them as one MULTI ... EXEC - all done, or none if one is refused when queued.
    pub fn begin(&mut self) -> Result<(), String> {
        self.queued = Some(Vec::new());
        Ok(())
    }

    pub fn commit(&mut self) -> Result<(), String> {
        let Some(writes) = self.queued.take() else { return Ok(()) };
        if writes.is_empty() {
            return Ok(());
        }
        self.ok(&[b"MULTI"])?;
        for w in &writes {
            if let Value::Error(e) = self.call(w)? {
                let _ = self.ok(&[b"DISCARD"]);
                return Err(e);
            }
        }
        match self.ok(&[b"EXEC"])? {
            Value::Array(replies) => match replies.into_iter().find_map(|r| if let Value::Error(e) = r { Some(e) } else { None }) {
                Some(e) => Err(e),
                None => Ok(()),
            },
            Value::Null => Err("Redis: the transaction was not run (EXEC answered nil)".into()),
            _ => Ok(()),
        }
    }

    pub fn rollback(&mut self) -> Result<(), String> {
        self.queued = None;
        Ok(())
    }

    /// Changes one value: `column` of the item of a key found by `keys` (its key column and
    /// value). Inside a transaction the change is kept for EXEC and counted as one.
    pub fn update_cell(&mut self, _database: &str, table: &str, column: &str, value: Option<&str>, keys: &[(String, String)]) -> Result<u64, String> {
        let v = value.ok_or("Redis has no NULL: delete the item instead")?.as_bytes();
        let k = table.as_bytes();
        let at = |name: &str| keys.iter().find(|(c, _)| c == name).map(|(_, v)| v.clone()).ok_or_else(|| format!("the item's {name} is not known"));
        match (self.key_type(table)?.as_str(), column) {
            ("string", _) | ("none", _) => self.count(&[b"SET", k, v]).map(|_| 1),
            ("hash", "value") => self.count(&[b"HSET", k, at("field")?.as_bytes(), v]).map(|_| 1),
            ("hash", "field") => {
                let old = at("field")?;
                let val = text(&self.ok(&[b"HGET", k, old.as_bytes()])?).unwrap_or_default();
                self.count(&[b"HSET", k, v, val.as_bytes()])?;
                self.count(&[b"HDEL", k, old.as_bytes()])
            }
            ("list", "value") => self.count(&[b"LSET", k, at("index")?.as_bytes(), v]).map(|_| 1),
            ("set", _) => {
                let old = at("member")?;
                self.count(&[b"SREM", k, old.as_bytes()])?;
                self.count(&[b"SADD", k, v])
            }
            ("zset", "score") => self.count(&[b"ZADD", k, b"XX", b"CH", v, at("member")?.as_bytes()]),
            ("zset", "member") => {
                let old = at("member")?;
                let score = text(&self.ok(&[b"ZSCORE", k, old.as_bytes()])?).unwrap_or_else(|| "0".into());
                self.count(&[b"ZREM", k, old.as_bytes()])?;
                self.count(&[b"ZADD", k, score.as_bytes(), v])
            }
            ("stream", _) => Err("A stream's entries are not changed: add a new one".into()),
            (ty, c) => Err(format!("A {ty}'s {c} is not changed here")),
        }
    }

    /// Deletes the item of a key found by `keys` - a string's whole key.
    pub fn delete_row(&mut self, _database: &str, table: &str, keys: &[(String, String)]) -> Result<u64, String> {
        let k = table.as_bytes();
        let at = |name: &str| keys.iter().find(|(c, _)| c == name).map(|(_, v)| v.clone()).ok_or_else(|| format!("the item's {name} is not known"));
        match self.key_type(table)?.as_str() {
            "hash" => self.count(&[b"HDEL", k, at("field")?.as_bytes()]),
            "set" => self.count(&[b"SREM", k, at("member")?.as_bytes()]),
            "zset" => self.count(&[b"ZREM", k, at("member")?.as_bytes()]),
            "stream" => self.count(&[b"XDEL", k, at("id")?.as_bytes()]),
            // A list's item by its place: marked, then the mark removed.
            "list" => {
                let mark = format!("phai-deleted-{}", rand::random::<u64>());
                self.count(&[b"LSET", k, at("index")?.as_bytes(), mark.as_bytes()])?;
                self.count(&[b"LREM", k, b"1", mark.as_bytes()])
            }
            _ => self.count(&[b"DEL", k]),
        }
    }

    /// Adds an item to a key: these columns, these values. A key not there yet takes the type
    /// its columns say (field: a hash; score: a sorted set; member: a set; fields: a stream;
    /// index: a list; else a string).
    pub fn insert_row(&mut self, _database: &str, table: &str, values: &[(String, Option<String>)]) -> Result<u64, String> {
        let k = table.as_bytes();
        let get = |name: &str| values.iter().find(|(c, _)| c == name).and_then(|(_, v)| v.clone());
        let has = |name: &str| values.iter().any(|(c, _)| c == name);
        let ty = match self.key_type(table)?.as_str() {
            "none" if has("field") => "hash".to_string(),
            "none" if has("score") => "zset".into(),
            "none" if has("member") => "set".into(),
            "none" if has("fields") => "stream".into(),
            "none" if has("index") => "list".into(),
            "none" => "string".into(),
            t => t.to_string(),
        };
        let need = |name: &str| get(name).ok_or_else(|| format!("a new item needs its {name}"));
        match ty.as_str() {
            "string" => self.count(&[b"SET", k, need("value")?.as_bytes()]).map(|_| 1),
            "hash" => self.count(&[b"HSET", k, need("field")?.as_bytes(), get("value").unwrap_or_default().as_bytes()]),
            "list" => self.count(&[b"RPUSH", k, need("value")?.as_bytes()]).map(|_| 1),
            "set" => self.count(&[b"SADD", k, need("member")?.as_bytes()]),
            "zset" => self.count(&[b"ZADD", k, get("score").unwrap_or_else(|| "0".into()).as_bytes(), need("member")?.as_bytes()]),
            "stream" => {
                // "field: value, field: value", as rows() shows an entry.
                let fields = need("fields")?;
                let mut args: Vec<&[u8]> = vec![b"XADD", k, b"*"];
                for pair in fields.split(", ") {
                    let (f, v) = pair.split_once(": ").ok_or("an entry's fields are written field: value, field: value")?;
                    args.push(f.as_bytes());
                    args.push(v.as_bytes());
                }
                self.count(&args).map(|_| 1)
            }
            t => Err(format!("A {t} is not added to here")),
        }
    }
}

/// A stream entry's fields as one cell: `field: value, field: value`.
fn fields_text(v: &Value) -> String {
    match v {
        Value::Array(l) => l.chunks(2).map(|p| format!("{}: {}", text(&p[0]).unwrap_or_default(), p.get(1).and_then(text).unwrap_or_default())).collect::<Vec<_>>().join(", "),
        Value::Map(m) => m.iter().map(|(k, x)| format!("{}: {}", text(k).unwrap_or_default(), text(x).unwrap_or_default())).collect::<Vec<_>>().join(", "),
        other => text(other).unwrap_or_default(),
    }
}

/// A type's columns, each with whether it is the item's key.
fn columns_of(ty: &str) -> Result<&'static [(&'static str, bool)], String> {
    Ok(match ty {
        "none" => return Err("no such key".into()),
        "hash" => &[("field", true), ("value", false)],
        "list" => &[("index", true), ("value", false)],
        "set" => &[("member", true)],
        "zset" => &[("member", true), ("score", false)],
        "stream" => &[("id", true), ("fields", false)],
        _ => &[("value", false)],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> Value {
        read_value(&mut std::io::Cursor::new(s.as_bytes().to_vec())).unwrap()
    }

    #[test]
    fn resp2_replies() {
        assert_eq!(parse("+OK\r\n"), Value::Simple("OK".into()));
        assert_eq!(parse("-ERR unknown command\r\n"), Value::Error("ERR unknown command".into()));
        assert_eq!(parse(":42\r\n"), Value::Int(42));
        assert_eq!(parse("$5\r\nhello\r\n"), Value::Bulk(b"hello".to_vec()));
        assert_eq!(parse("$0\r\n\r\n"), Value::Bulk(Vec::new()));
        assert_eq!(parse("$-1\r\n"), Value::Null);
        assert_eq!(parse("*-1\r\n"), Value::Null);
        assert_eq!(parse("*3\r\n:1\r\n$3\r\nfoo\r\n*1\r\n$-1\r\n"), Value::Array(vec![Value::Int(1), Value::Bulk(b"foo".to_vec()), Value::Array(vec![Value::Null])]));
        // A bulk string may hold CRLF itself.
        assert_eq!(parse("$4\r\na\r\nb\r\n"), Value::Bulk(b"a\r\nb".to_vec()));
    }

    #[test]
    fn resp3_replies() {
        assert_eq!(parse("_\r\n"), Value::Null);
        assert_eq!(parse("#t\r\n"), Value::Bool(true));
        assert_eq!(parse(",3.14\r\n"), Value::Text("3.14".into()));
        assert_eq!(parse("(3492890328409238509324850943850943825024385\r\n"), Value::Text("3492890328409238509324850943850943825024385".into()));
        assert_eq!(parse("=15\r\ntxt:Some string\r\n"), Value::Text("Some string".into()));
        assert_eq!(parse("!21\r\nSYNTAX invalid syntax\r\n"), Value::Error("SYNTAX invalid syntax".into()));
        assert_eq!(parse("%2\r\n+first\r\n:1\r\n+second\r\n:2\r\n"), Value::Map(vec![(Value::Simple("first".into()), Value::Int(1)), (Value::Simple("second".into()), Value::Int(2))]));
        assert_eq!(parse("~2\r\n+a\r\n+b\r\n"), Value::Set(vec![Value::Simple("a".into()), Value::Simple("b".into())]));
        assert_eq!(parse(">2\r\n+message\r\n+x\r\n"), Value::Push(vec![Value::Simple("message".into()), Value::Simple("x".into())]));
        // An attribute is read past: the reply after it is the one.
        assert_eq!(parse("|1\r\n+ttl\r\n:3600\r\n:7\r\n"), Value::Int(7));
    }

    #[test]
    fn commands_are_arrays_of_bulk_strings() {
        assert_eq!(encode(&[b"SET".to_vec(), b"k".to_vec(), "ไผ่".as_bytes().to_vec()]), b"*3\r\n$3\r\nSET\r\n$1\r\nk\r\n$9\r\n\xe0\xb9\x84\xe0\xb8\x9c\xe0\xb9\x88\r\n".to_vec());
    }

    #[test]
    fn lines_split_as_redis_cli_splits_them() {
        let w = |s: &str| tokenize(s).unwrap().into_iter().map(|b| String::from_utf8_lossy(&b).into_owned()).collect::<Vec<_>>();
        assert_eq!(w("SET  name   ข้าวผัด"), ["SET", "name", "ข้าวผัด"]);
        assert_eq!(w(r#"SET k "a b\n\"c\"""#), ["SET", "k", "a b\n\"c\""]);
        assert_eq!(w(r"SET k 'it\'s \n'"), ["SET", "k", r"it's \n"]);
        assert_eq!(tokenize(r#"SET k "\x41\x42""#).unwrap()[2], b"AB");
        assert_eq!(w(r#"SET k """#), ["SET", "k", ""]);
        assert!(tokenize("SET k \"open").is_err());
        assert!(tokenize("SET k \"a\"b").is_err());
    }

    #[test]
    fn replies_become_grids() {
        let (r, cut) = to_result("GET k", Value::Bulk("ไผ่".as_bytes().to_vec()), 10).unwrap();
        assert_eq!((r.columns, r.rows, cut), (vec!["value".to_string()], vec![vec![Some("ไผ่".to_string())]], false));
        let (r, _) = to_result("GET k", Value::Null, 10).unwrap();
        assert_eq!(r.rows, vec![vec![None]]);
        let (r, cut) = to_result("LRANGE l 0 -1", Value::Array(vec![Value::Bulk(b"a".to_vec()), Value::Bulk(b"b".to_vec()), Value::Bulk(b"c".to_vec())]), 2).unwrap();
        assert_eq!((r.columns, r.rows, cut), (vec!["#".to_string(), "value".into()], vec![vec![Some("0".into()), Some("a".into())], vec![Some("1".into()), Some("b".into())]], true));
        let (r, _) = to_result("hgetall h", Value::Array(vec![Value::Bulk(b"f".to_vec()), Value::Bulk(b"v".to_vec())]), 10).unwrap();
        assert_eq!((r.columns, r.rows), (vec!["field".to_string(), "value".into()], vec![vec![Some("f".into()), Some("v".into())]]));
        let (r, _) = to_result("ZRANGE z 0 -1 WITHSCORES", Value::Array(vec![Value::Array(vec![Value::Bulk(b"m".to_vec()), Value::Text("1.5".into())])]), 10).unwrap();
        assert_eq!((r.columns, r.rows), (vec!["member".to_string(), "score".into()], vec![vec![Some("m".into()), Some("1.5".into())]]));
        assert_eq!(to_result("GET", Value::Error("ERR wrong number".into()), 10).unwrap_err(), "ERR wrong number");
        assert_eq!(text(&Value::Bulk(vec![0xff, 0x00])), Some("0xff00".into()));
        assert_eq!(text(&Value::Array(vec![Value::Int(1), Value::Null])), Some("[1, (nil)]".into()));
    }

    /// `PHAI_TEST_REDIS` = `host:port:user:password:db` (user may be empty); skipped when unset.
    fn live() -> Option<Login<'static>> {
        let v = std::env::var("PHAI_TEST_REDIS").ok()?;
        let f: Vec<&'static str> = Box::leak(v.into_boxed_str()).splitn(5, ':').collect();
        Some(Login { host: f[0], port: f[1].parse().ok()?, user: f[2], password: f[3], database: f.get(4).copied().unwrap_or("0"), ssl: false, trust_cert: false, ssh: None })
    }

    #[test]
    fn live_login_and_a_wrong_password() {
        let Some(l) = live() else { return };
        let c = Conn::connect(&l).unwrap();
        assert!(!c.server_version.is_empty(), "the server says its version");
        let wrong = Login { password: "not-the-password", ..l };
        assert!(Conn::connect(&wrong).is_err());
    }

    #[test]
    fn live_every_kind_of_key() {
        let Some(l) = live() else { return };
        let mut c = Conn::connect(&l).unwrap();
        let p = "phai-test:";
        let one = |c: &mut Conn, q: &str| c.query(q, 10).unwrap().pop().unwrap().0.rows;
        c.query(&format!("DEL {p}s {p}h {p}l {p}set {p}z"), 10).unwrap();
        c.query(&format!("SET {p}s \"ข้าวผัด กะเพรา\"\nHSET {p}h name ไผ่ price 45\nRPUSH {p}l a b c\nSADD {p}set x y\nZADD {p}z 1 one 2 two"), 10).unwrap();
        let keys: Vec<String> = c.tables("0").unwrap().into_iter().map(|(k, _)| k).filter(|k| k.starts_with(p)).collect();
        assert_eq!(keys, [format!("{p}h"), format!("{p}l"), format!("{p}s"), format!("{p}set"), format!("{p}z")]);

        let (r, _) = c.rows("0", &format!("{p}s"), 10).unwrap();
        assert_eq!(r.rows, vec![vec![Some("ข้าวผัด กะเพรา".to_string())]]);
        let cols: Vec<String> = c.columns("0", &format!("{p}h")).unwrap().into_iter().map(|c| c.name).collect();
        assert_eq!(cols, ["field", "value"]);
        let (mut r, _) = c.rows("0", &format!("{p}h"), 10).unwrap();
        r.rows.sort();
        assert_eq!(r.rows, vec![vec![Some("name".to_string()), Some("ไผ่".into())], vec![Some("price".into()), Some("45".into())]]);
        let (r, cut) = c.rows("0", &format!("{p}l"), 2).unwrap();
        assert_eq!((r.rows.len(), cut), (2, true));
        let (r, _) = c.rows("0", &format!("{p}z"), 10).unwrap();
        assert_eq!(r.rows[0], vec![Some("one".to_string()), Some("1".into())]);

        // Edits by key.
        c.update_cell("0", &format!("{p}h"), "value", Some("50"), &[("field".into(), "price".into())]).unwrap();
        c.update_cell("0", &format!("{p}l"), "value", Some("บี"), &[("index".into(), "1".into())]).unwrap();
        c.update_cell("0", &format!("{p}z"), "score", Some("9"), &[("member".into(), "one".into())]).unwrap();
        c.update_cell("0", &format!("{p}set"), "member", Some("z"), &[("member".into(), "x".into())]).unwrap();
        assert_eq!(c.delete_row("0", &format!("{p}l"), &[("index".into(), "0".into())]).unwrap(), 1);
        assert_eq!(c.insert_row("0", &format!("{p}h"), &[("field".into(), Some("note".into())), ("value".into(), Some("อร่อย".into()))]).unwrap(), 1);
        assert_eq!(one(&mut c, &format!("HGET {p}h price")), vec![vec![Some("50".to_string())]]);
        assert_eq!(one(&mut c, &format!("HGET {p}h note")), vec![vec![Some("อร่อย".to_string())]]);
        assert_eq!(one(&mut c, &format!("LRANGE {p}l 0 -1")), vec![vec![Some("0".to_string()), Some("บี".into())], vec![Some("1".into()), Some("c".into())]]);
        assert_eq!(one(&mut c, &format!("ZSCORE {p}z one")), vec![vec![Some("9".to_string())]]);
        assert_eq!(one(&mut c, &format!("SISMEMBER {p}set z")), vec![vec![Some("1".to_string())]]);

        // MULTI then DISCARD leaves nothing; MULTI then EXEC keeps it.
        c.begin().unwrap();
        c.update_cell("0", &format!("{p}s"), "value", Some("changed"), &[]).unwrap();
        c.rollback().unwrap();
        assert_eq!(one(&mut c, &format!("GET {p}s")), vec![vec![Some("ข้าวผัด กะเพรา".to_string())]]);
        c.begin().unwrap();
        c.update_cell("0", &format!("{p}s"), "value", Some("kept"), &[]).unwrap();
        c.commit().unwrap();
        assert_eq!(one(&mut c, &format!("GET {p}s")), vec![vec![Some("kept".to_string())]]);

        assert!(c.query("NOSUCHCOMMAND", 10).is_err());
        assert!(c.plan("GET x").is_err());
        c.query(&format!("DEL {p}s {p}h {p}l {p}set {p}z"), 10).unwrap();
    }
}
