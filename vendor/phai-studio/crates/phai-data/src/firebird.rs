//! Firebird's wire protocol (Firebird 3 and later: protocol versions 13 to 15), from its
//! documentation: the connect with Srp / Srp256 login (SRP-6a), the wire encrypted with Arc4 as
//! the server asks by default, attach with a UTF8 connection, transactions, statements prepared,
//! executed and fetched, blobs read by segment. Values travel in messages this driver describes
//! itself in BLR: every column asked for as VARCHAR in UTF8, so the server turns numbers, dates,
//! DECFLOAT and INT128 into text as Firebird writes them; blobs come as ids and are read after.
//! The big-number arithmetic is the rsa crate's; SHA-1 and SHA-256 come from crates; RC4 is
//! written here from its description.

use std::io::{Read, Write};
use crate::net::Socket;
use std::time::Duration;

use rsa::BigUint;
use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::wire::Result1;
use crate::Column;
pub use crate::pg::Login;

// Operations.
const OP_CONNECT: i32 = 1;
const OP_ACCEPT: i32 = 3;
const OP_REJECT: i32 = 4;
const OP_RESPONSE: i32 = 9;
const OP_ATTACH: i32 = 19;
const OP_DETACH: i32 = 21;
const OP_TRANSACTION: i32 = 29;
const OP_COMMIT: i32 = 30;
const OP_ROLLBACK: i32 = 31;
const OP_OPEN_BLOB: i32 = 35;
const OP_GET_SEGMENT: i32 = 36;
const OP_CLOSE_BLOB: i32 = 39;
const OP_INFO_DATABASE: i32 = 40;
const OP_DUMMY: i32 = 57;
const OP_ALLOCATE_STATEMENT: i32 = 62;
const OP_EXECUTE: i32 = 63;
const OP_FETCH: i32 = 65;
const OP_FETCH_RESPONSE: i32 = 66;
const OP_FREE_STATEMENT: i32 = 67;
const OP_PREPARE_STATEMENT: i32 = 68;
const OP_INFO_SQL: i32 = 70;
const OP_EXECUTE2: i32 = 76;
const OP_SQL_RESPONSE: i32 = 78;
const OP_CONT_AUTH: i32 = 92;
const OP_ACCEPT_DATA: i32 = 94;
const OP_CRYPT: i32 = 96;
const OP_COND_ACCEPT: i32 = 98;

const DSQL_CLOSE: i32 = 1;
const DSQL_DROP: i32 = 2;

// Statement information items.
const INFO_END: u8 = 1;
const INFO_TRUNCATED: u8 = 2;
const SQL_SELECT: u8 = 4;
const SQL_BIND: u8 = 5;
const SQL_DESCRIBE_VARS: u8 = 7;
const SQL_DESCRIBE_END: u8 = 8;
const SQL_SQLDA_SEQ: u8 = 9;
const SQL_TYPE: u8 = 11;
const SQL_SUB_TYPE: u8 = 12;
const SQL_SCALE: u8 = 13;
const SQL_LENGTH: u8 = 14;
const SQL_FIELD: u8 = 16;
const SQL_RELATION: u8 = 17;
const SQL_ALIAS: u8 = 19;
const SQL_STMT_TYPE: u8 = 21;
const SQL_GET_PLAN: u8 = 22;
const SQL_RECORDS: u8 = 23;
const SQL_EXPLAIN_PLAN: u8 = 26;

// Statement types.
const STMT_SELECT: i64 = 1;
const STMT_SELECT_FOR_UPD: i64 = 12;

// SQL types (the low bit says nullable).
const SQL_BLOB: i32 = 520;
const SQL_ARRAY: i32 = 540;
const SQL_TEXT: i32 = 452;
const SQL_INT128: i32 = 32752;
const SQL_VARYING: i32 = 448;

/// UTF8's character set number.
const UTF8: u16 = 4;

/// Firebird's SRP group: its 1024-bit prime, generator 2, and the multiplier k its clients use.
const SRP_N: &str = "E67D2E994B2F900C3F41F08F5BB2627ED0D49EE1FE767A52EFCD565CD6E768812C3E1E9CE8F0A8BEA6CB13CD29DDEBF7A96D4A93B55D488DF099A15C89DCB0640738EB2CBDD9A8F7BAB561AB1B0DC1C6CDABF303264A08D1BCA932D1F1EE428B619D970F342ABA9A65793B8B2F041AE5364350C16F735F56ECBCA87BD57B29E7";
const SRP_K: &str = "1277432915985975349439481660349303019122249719989";

/// RC4, as Firebird's Arc4 wire encryption uses it: one state for each direction, both keyed
/// with the session key.
#[derive(Clone)]
pub struct Rc4 {
    s: [u8; 256],
    i: u8,
    j: u8,
}

impl Rc4 {
    pub fn new(key: &[u8]) -> Rc4 {
        let mut s = [0u8; 256];
        for (i, x) in s.iter_mut().enumerate() {
            *x = i as u8;
        }
        let mut j: u8 = 0;
        for i in 0..256 {
            j = j.wrapping_add(s[i]).wrapping_add(key[i % key.len()]);
            s.swap(i, j as usize);
        }
        Rc4 { s, i: 0, j: 0 }
    }

    pub fn apply(&mut self, data: &mut [u8]) {
        for b in data {
            self.i = self.i.wrapping_add(1);
            self.j = self.j.wrapping_add(self.s[self.i as usize]);
            self.s.swap(self.i as usize, self.j as usize);
            let k = self.s[(self.s[self.i as usize].wrapping_add(self.s[self.j as usize])) as usize];
            *b ^= k;
        }
    }
}

/// SRP-6a as Firebird's Srp and Srp256 plugins do it. Numbers become bytes big-endian with no
/// leading zeros, as Firebird's own clients write them.
pub mod srp {
    use super::*;

    pub fn n() -> BigUint {
        BigUint::parse_bytes(SRP_N.as_bytes(), 16).expect("N")
    }

    fn k() -> BigUint {
        BigUint::parse_bytes(SRP_K.as_bytes(), 10).expect("k")
    }

    pub fn g() -> BigUint {
        BigUint::from(2u32)
    }

    pub fn bytes(n: &BigUint) -> Vec<u8> {
        n.to_bytes_be()
    }

    fn sha1(parts: &[&[u8]]) -> Vec<u8> {
        let mut h = Sha1::new();
        for p in parts {
            h.update(p);
        }
        h.finalize().to_vec()
    }

    /// x = H(salt | H(user ":" password)).
    pub fn user_hash(salt: &[u8], user: &str, password: &str) -> BigUint {
        let inner = sha1(&[user.as_bytes(), b":", password.as_bytes()]);
        BigUint::from_bytes_be(&sha1(&[salt, &inner]))
    }

    /// The client's private and public keys: a, A = g^a mod N.
    pub fn client_keys() -> (BigUint, BigUint) {
        let a = BigUint::from_bytes_be(&(0..128).map(|_| rand::random::<u8>()).collect::<Vec<_>>()) % n();
        let big_a = g().modpow(&a, &n());
        (a, big_a)
    }

    /// The session key K both sides reach: H(S), S = (B - k g^x) ^ (a + u x) mod N.
    pub fn session_key(user: &str, password: &str, salt: &[u8], a: &BigUint, big_a: &BigUint, big_b: &BigUint) -> Vec<u8> {
        let n = n();
        let u = BigUint::from_bytes_be(&sha1(&[&bytes(big_a), &bytes(big_b)]));
        let x = user_hash(salt, user, password);
        let kgx = (k() * g().modpow(&x, &n)) % &n;
        let diff = ((big_b % &n) + &n - kgx) % &n;
        let exp = (a + (u * x) % &n) % &n;
        sha1(&[&bytes(&diff.modpow(&exp, &n))])
    }

    /// The client's proof M = H(H(N)^H(g) mod N | H(user) | salt | A | B | K), by SHA-256 for
    /// Srp256 and SHA-1 for Srp; with the session key.
    pub fn client_proof(user: &str, password: &str, salt: &[u8], a: &BigUint, big_a: &BigUint, big_b: &BigUint, sha256: bool) -> (Vec<u8>, Vec<u8>) {
        let n = n();
        let key = session_key(user, password, salt, a, big_a, big_b);
        let hn = BigUint::from_bytes_be(&sha1(&[&bytes(&n)]));
        let hg = BigUint::from_bytes_be(&sha1(&[&bytes(&g())]));
        let n1 = bytes(&hn.modpow(&hg, &n));
        let n2 = bytes(&BigUint::from_bytes_be(&sha1(&[user.as_bytes()])));
        let parts: [&[u8]; 6] = [&n1, &n2, salt, &bytes(big_a), &bytes(big_b), &key];
        let m = if sha256 {
            let mut h = Sha256::new();
            for p in parts {
                h.update(p);
            }
            h.finalize().to_vec()
        } else {
            sha1(&parts)
        };
        (m, key)
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// XDR, as the protocol writes everything: 4-byte big-endian integers, byte strings with their
/// length and padded to 4.
#[derive(Default)]
pub struct Xdr(pub Vec<u8>);

impl Xdr {
    pub fn int(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.int(b.len() as i32);
        self.0.extend_from_slice(b);
        self.0.extend(std::iter::repeat_n(0, (4 - b.len() % 4) % 4));
        self
    }
    pub fn str(&mut self, s: &str) -> &mut Self {
        self.bytes(s.as_bytes())
    }
}

/// A column or a parameter as the server describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Var {
    pub name: String,
    pub sqltype: i32,
    pub subtype: i32,
    pub scale: i32,
    pub length: i32,
}

impl Var {
    fn base(&self) -> i32 {
        self.sqltype & !1
    }
    /// Read as a blob id (blobs and arrays) rather than as text.
    fn is_quad(&self) -> bool {
        matches!(self.base(), SQL_BLOB | SQL_ARRAY)
    }
    /// How many bytes its text may take in UTF8.
    fn text_len(&self) -> u16 {
        match self.base() {
            SQL_TEXT | SQL_VARYING => (self.length.max(1) as u32 * 4).min(32765) as u16,
            _ => 128,
        }
    }
}

/// What preparing a statement told: its type, its columns, its parameters.
#[derive(Debug, Default, PartialEq)]
pub struct Described {
    pub stmt_type: i64,
    pub outs: Vec<Var>,
    pub ins: Vec<Var>,
}

fn le(b: &[u8]) -> i64 {
    b.iter().rev().fold(0i64, |v, x| (v << 8) | *x as i64)
}

/// The prepare's answer read: a statement type and the select and bind lists.
pub fn parse_describe(buf: &[u8]) -> Result<Described, String> {
    let mut d = Described::default();
    let mut i = 0;
    let mut list: Option<bool> = None; // Some(true): outputs; Some(false): inputs
    let mut current = Var::default();
    while i < buf.len() {
        let item = buf[i];
        i += 1;
        match item {
            INFO_END => break,
            INFO_TRUNCATED => return Err("Firebird: a statement's description did not fit".into()),
            SQL_SELECT => list = Some(true),
            SQL_BIND => list = Some(false),
            SQL_DESCRIBE_END => {
                let v = std::mem::take(&mut current);
                match list {
                    Some(true) => d.outs.push(v),
                    Some(false) => d.ins.push(v),
                    None => {}
                }
            }
            _ => {
                let n = *buf.get(i).ok_or("Firebird: a description ended early")? as usize | (*buf.get(i + 1).ok_or("Firebird: a description ended early")? as usize) << 8;
                let v = buf.get(i + 2..i + 2 + n).ok_or("Firebird: a description ended early")?;
                i += 2 + n;
                let text = || String::from_utf8_lossy(v).into_owned();
                match item {
                    SQL_STMT_TYPE => d.stmt_type = le(v),
                    SQL_TYPE => current.sqltype = le(v) as i32,
                    SQL_SUB_TYPE => current.subtype = le(v) as i32,
                    SQL_SCALE => current.scale = le(v) as i32,
                    SQL_LENGTH => current.length = le(v) as i32,
                    SQL_FIELD if current.name.is_empty() => current.name = text(),
                    SQL_ALIAS if !v.is_empty() => current.name = text(),
                    _ => {}
                }
            }
        }
    }
    Ok(d)
}

/// The BLR of a message of these columns as this driver reads and sends them: each a VARCHAR in
/// UTF8 (or a blob id), with its null flag.
pub fn message_blr(vars: &[Var]) -> Vec<u8> {
    let mut b = vec![5u8, 2, 4, 0]; // blr_version5, blr_begin, blr_message, message 0
    let n = (vars.len() * 2) as u16;
    b.extend_from_slice(&n.to_le_bytes());
    for v in vars {
        if v.is_quad() {
            b.extend_from_slice(&[9, 0]); // blr_quad, scale 0
        } else if v.base() == SQL_INT128 {
            // Its own 16 bytes: Firebird writes no INT128 longer than 32 characters as text.
            b.extend_from_slice(&[26, v.scale as i8 as u8]); // blr_int128, scale
        } else {
            b.push(38); // blr_varying2
            b.extend_from_slice(&UTF8.to_le_bytes());
            b.extend_from_slice(&v.text_len().to_le_bytes());
        }
        b.extend_from_slice(&[7, 0]); // blr_short: the null flag
    }
    b.extend_from_slice(&[255, 76]); // blr_end, blr_eoc
    b
}

/// A message's data (protocol 13 and later): the null bitmap, then each value not null.
pub fn message_data(values: &[Option<&str>]) -> Vec<u8> {
    let mut bitmap = vec![0u8; values.len().div_ceil(8)];
    for (i, v) in values.iter().enumerate() {
        if v.is_none() {
            bitmap[i / 8] |= 1 << (i % 8);
        }
    }
    let mut x = Xdr::default();
    x.0.extend_from_slice(&bitmap);
    x.0.extend(std::iter::repeat_n(0, (4 - bitmap.len() % 4) % 4));
    for v in values.iter().flatten() {
        x.str(v);
    }
    x.0
}

/// Statements split on `;` - not inside quotes, comments, or a BEGIN ... END block (a
/// procedure's or trigger's body, EXECUTE BLOCK), CASE ... END counted the same.
pub fn split_statements(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    let mut word = String::new();
    let mut chars = text.chars().peekable();
    let end_word = |word: &mut String, depth: &mut i32| {
        match word.to_ascii_uppercase().as_str() {
            "BEGIN" | "CASE" => *depth += 1,
            "END" => *depth = (*depth - 1).max(0),
            _ => {}
        }
        word.clear();
    };
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' => {
                end_word(&mut word, &mut depth);
                cur.push(c);
                for d in chars.by_ref() {
                    cur.push(d);
                    if d == c {
                        break;
                    }
                }
            }
            '-' if chars.peek() == Some(&'-') => {
                end_word(&mut word, &mut depth);
                for d in chars.by_ref() {
                    if d == '\n' {
                        cur.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                end_word(&mut word, &mut depth);
                chars.next();
                let mut last = ' ';
                for d in chars.by_ref() {
                    if last == '*' && d == '/' {
                        break;
                    }
                    last = d;
                }
                cur.push(' ');
            }
            ';' => {
                end_word(&mut word, &mut depth);
                if depth == 0 {
                    if !cur.trim().is_empty() {
                        out.push(cur.trim().to_string());
                    }
                    cur.clear();
                } else {
                    cur.push(c);
                }
            }
            c if c.is_alphanumeric() || c == '_' || c == '$' => {
                word.push(c);
                cur.push(c);
            }
            c => {
                end_word(&mut word, &mut depth);
                cur.push(c);
            }
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

/// The words of Firebird's commonest errors, for the codes its status vector carries (the
/// server sends codes and their arguments; the words live in each client).
fn error_words(code: i32) -> Option<&'static str> {
    Some(match code {
        335544472 => "Your user name and password are not defined. Ask your database administrator to set up a Firebird login.",
        335544344 => "I/O error during \"{0}\" operation for file \"{1}\"",
        335544375 => "unavailable database",
        335544569 => "Dynamic SQL Error",
        335544436 => "SQL error code = {0}",
        335544634 => "Token unknown - line {0}, column {1}",
        335544382 => "{0}",
        335544578 => "Column unknown",
        335544580 => "Table unknown",
        335544351 => "unsuccessful metadata update",
        335544665 => "violation of PRIMARY or UNIQUE KEY constraint \"{0}\" on table \"{1}\"",
        335544466 => "violation of FOREIGN KEY constraint \"{0}\" on table \"{1}\"",
        335544347 => "validation error for column {0}, value \"{1}\"",
        335544321 => "arithmetic exception, numeric overflow, or string truncation",
        335544914 => "string right truncation",
        335544334 => "conversion error from string \"{0}\"",
        335544336 => "deadlock",
        335544345 => "lock conflict on no wait transaction",
        335544850 => "Wrong number of parameters",
        335544352 => "no permission for {0} access to {1} {2}",
        335544558 => "Operation violates CHECK constraint {0} on view or table {1}",
        _ => return None,
    })
}

/// What the server answered to a request: the object's handle, a blob id, its data.
struct Response {
    handle: i32,
    data: Vec<u8>,
}

/// One connection to the server, open until dropped.
pub struct Conn {
    tcp: Socket,
    read_key: Option<Box<Rc4>>,
    write_key: Option<Box<Rc4>>,
    buf: Vec<u8>,
    pos: usize,
    db: i32,
    /// The transaction begin() opened.
    tx: Option<i32>,
    /// The server's version, as it says it.
    pub server_version: String,
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Some(t) = self.tx.take() {
            let _ = self.end(OP_ROLLBACK, t);
        }
        let _ = self.send(Xdr::default().int(OP_DETACH).int(self.db)).and_then(|_| self.response());
    }
}

impl Conn {
    fn send(&mut self, x: &Xdr) -> Result<(), String> {
        let mut b = x.0.clone();
        if let Some(k) = &mut self.write_key {
            k.apply(&mut b);
        }
        self.tcp.write_all(&b).map_err(|e| format!("Firebird: {e}"))
    }

    fn take(&mut self, n: usize) -> Result<Vec<u8>, String> {
        while self.buf.len() - self.pos < n {
            let mut chunk = [0u8; 16384];
            let got = self.tcp.read(&mut chunk).map_err(|e| format!("Firebird: {e}"))?;
            if got == 0 {
                return Err("Firebird: the server closed the connection".into());
            }
            let mut c = chunk[..got].to_vec();
            if let Some(k) = &mut self.read_key {
                k.apply(&mut c);
            }
            self.buf.drain(..self.pos);
            self.pos = 0;
            self.buf.extend_from_slice(&c);
        }
        let out = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(out)
    }

    fn int(&mut self) -> Result<i32, String> {
        let b = self.take(4)?;
        Ok(i32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn bytes(&mut self) -> Result<Vec<u8>, String> {
        let n = self.int()? as usize;
        let b = self.take(n)?;
        self.take((4 - n % 4) % 4)?;
        Ok(b)
    }

    /// The status vector after a response: Ok, or the error it says in words.
    fn status(&mut self) -> Result<(), String> {
        let mut parts: Vec<(i32, Vec<String>)> = Vec::new();
        let mut state = String::new();
        loop {
            match self.int()? {
                0 => break,
                1 => {
                    let code = self.int()?;
                    if code != 0 {
                        parts.push((code, Vec::new()));
                    }
                }
                2 | 3 | 5 => {
                    let s = String::from_utf8_lossy(&self.bytes()?).into_owned();
                    if let Some(p) = parts.last_mut() {
                        p.1.push(s);
                    }
                }
                4 => {
                    let n = self.int()?;
                    if let Some(p) = parts.last_mut() {
                        p.1.push(n.to_string());
                    }
                }
                19 => state = String::from_utf8_lossy(&self.bytes()?).into_owned(),
                18 => {
                    self.int()?;
                }
                other => return Err(format!("Firebird: an unknown status item {other}")),
            }
        }
        if parts.is_empty() {
            return Ok(());
        }
        let words: Vec<String> = parts
            .iter()
            .map(|(code, args)| match error_words(*code) {
                Some(w) => args.iter().enumerate().fold(w.to_string(), |s, (i, a)| s.replace(&format!("{{{i}}}"), a)),
                None if args.is_empty() => format!("Firebird error {code}"),
                None => format!("Firebird error {code}: {}", args.join(", ")),
            })
            .filter(|w| !w.contains("{0}"))
            .collect();
        let state = if state.is_empty() { String::new() } else { format!(" (SQLSTATE {state})") };
        Err(format!("{}{state}", words.join("; ")))
    }

    fn response(&mut self) -> Result<Response, String> {
        loop {
            match self.int()? {
                OP_DUMMY => continue,
                OP_RESPONSE => {
                    let handle = self.int()?;
                    self.take(8)?;
                    let data = self.bytes()?;
                    self.status()?;
                    return Ok(Response { handle, data });
                }
                op => return Err(format!("Firebird: the server answered with operation {op}")),
            }
        }
    }

    /// Connects and logs in. `l.database`: the database's file path or alias on the server.
    pub fn connect(l: &Login) -> Result<Conn, String> {
        if l.ssl {
            return Err("Firebird's protocol has no TLS: it encrypts the wire itself (Arc4), which this connection uses".into());
        }
        if l.database.trim().is_empty() {
            return Err("A Firebird connection needs its database: the file's path on the server, or its alias".into());
        }
        let tcp = crate::net::dial(l.host, l.port, Duration::from_secs(10), l.ssh.as_ref()).map_err(|e| format!("{}:{}: {e}", l.host, l.port))?;
        tcp.set_read_timeout(Some(Duration::from_secs(60))).ok();
        tcp.set_nodelay(true).ok();
        let mut c = Conn { tcp, read_key: None, write_key: None, buf: Vec::new(), pos: 0, db: 0, tx: None, server_version: String::new() };
        // Unquoted, Firebird's user names are upper case: the SRP verifier was made with it so.
        let user = l.user.trim().to_uppercase();
        let (a, big_a) = srp::client_keys();

        let mut uid = Vec::new();
        let mut item = |tag: u8, v: &[u8]| {
            uid.push(tag);
            uid.push(v.len() as u8);
            uid.extend_from_slice(v);
        };
        item(9, user.as_bytes()); // CNCT_login
        item(8, b"Srp256"); // CNCT_plugin_name
        item(10, b"Srp256, Srp"); // CNCT_plugin_list
        for (i, chunk) in hex(&srp::bytes(&big_a)).as_bytes().chunks(254).enumerate() {
            let mut v = vec![i as u8];
            v.extend_from_slice(chunk);
            item(7, &v); // CNCT_specific_data, numbered pieces
        }
        item(11, &1i32.to_le_bytes()); // CNCT_client_crypt: enabled
        item(1, std::env::var("USERNAME").unwrap_or_default().as_bytes()); // CNCT_user
        item(4, std::env::var("COMPUTERNAME").unwrap_or_default().as_bytes()); // CNCT_host
        item(6, b""); // CNCT_user_verification

        let mut x = Xdr::default();
        x.int(OP_CONNECT).int(OP_ATTACH).int(3).int(1).str(l.database).int(3).bytes(&uid);
        for (i, v) in [13, 14, 15].iter().enumerate() {
            // version, arch_generic, ptype_rpc .. ptype_batch_send, weight
            x.int(0x8000 | v).int(1).int(0).int(3).int((i as i32 + 1) * 2);
        }
        c.send(&x)?;
        let op = c.int()?;
        let mut auth_in_dpb: Option<Vec<u8>> = None;
        match op {
            OP_ACCEPT => return Err("Firebird: the server took an old protocol; Firebird 3 or newer is needed".into()),
            OP_REJECT => return Err("Firebird: the server refused the connection's protocol".into()),
            OP_RESPONSE => {
                c.int()?;
                c.take(8)?;
                c.bytes()?;
                c.status()?;
                return Err("Firebird: the server refused the connection".into());
            }
            OP_ACCEPT_DATA | OP_COND_ACCEPT => {
                c.int()?; // version
                c.int()?; // architecture
                c.int()?; // type
                let mut data = c.bytes()?;
                let mut plugin = String::from_utf8_lossy(&c.bytes()?).into_owned();
                let authenticated = c.int()?;
                c.bytes()?; // keys
                if authenticated == 0 {
                    if plugin != "Srp" && plugin != "Srp256" {
                        return Err(format!("Firebird: the server asks for {plugin:?} login, which this driver does not do (Srp, Srp256)"));
                    }
                    if data.is_empty() {
                        // Another plugin than asked: its first step again, then its answer.
                        let mut x = Xdr::default();
                        x.int(OP_CONT_AUTH).bytes(hex(&srp::bytes(&big_a)).as_bytes()).str(&plugin).str("Srp256, Srp").bytes(b"");
                        c.send(&x)?;
                        match c.int()? {
                            OP_CONT_AUTH => {
                                data = c.bytes()?;
                                plugin = String::from_utf8_lossy(&c.bytes()?).into_owned();
                                c.bytes()?;
                                c.bytes()?;
                            }
                            OP_RESPONSE => {
                                c.int()?;
                                c.take(8)?;
                                c.bytes()?;
                                c.status()?;
                                return Err("Firebird: the login was refused".into());
                            }
                            other => return Err(format!("Firebird: the login was answered with operation {other}")),
                        }
                    }
                    // The server's salt and public key: 2-byte lengths (little-endian), the key in hex.
                    let salt_len = *data.first().unwrap_or(&0) as usize | (*data.get(1).unwrap_or(&0) as usize) << 8;
                    let salt = data.get(2..2 + salt_len).ok_or("Firebird: the server's login data is short")?.to_vec();
                    let key_hex = data.get(4 + salt_len..).ok_or("Firebird: the server's login data is short")?;
                    let big_b = BigUint::parse_bytes(key_hex, 16).ok_or("Firebird: the server's public key is not hex")?;
                    let (m, key) = srp::client_proof(&user, l.password, &salt, &a, &big_a, &big_b, plugin == "Srp256");
                    if op == OP_COND_ACCEPT {
                        let mut x = Xdr::default();
                        x.int(OP_CONT_AUTH).bytes(hex(&m).as_bytes()).str(&plugin).str("Srp256, Srp").bytes(b"");
                        c.send(&x)?;
                        c.response()?;
                    } else {
                        auth_in_dpb = Some(hex(&m).into_bytes());
                    }
                    // The wire encrypted from here on, both ways, with the session key.
                    let mut x = Xdr::default();
                    x.int(OP_CRYPT).str("Arc4").str("Symmetric");
                    c.send(&x)?;
                    c.read_key = Some(Box::new(Rc4::new(&key)));
                    c.write_key = Some(Box::new(Rc4::new(&key)));
                    c.response()?;
                    auth_in_dpb = auth_in_dpb.filter(|_| c.read_key.is_none());
                }
            }
            other => return Err(format!("Firebird: the server answered the connect with operation {other}")),
        }

        let mut dpb = vec![1u8]; // isc_dpb_version1
        let mut put = |tag: u8, v: &[u8]| {
            dpb.push(tag);
            dpb.push(v.len() as u8);
            dpb.extend_from_slice(v);
        };
        put(63, &3i32.to_le_bytes()); // isc_dpb_sql_dialect
        put(48, b"UTF8"); // isc_dpb_lc_ctype
        put(28, user.as_bytes()); // isc_dpb_user_name
        put(77, b""); // isc_dpb_utf8_filename
        if let Some(auth) = &auth_in_dpb {
            put(84, auth); // isc_dpb_specific_auth_data
        }
        let mut x = Xdr::default();
        x.int(OP_ATTACH).int(0).str(l.database).bytes(&dpb);
        c.send(&x)?;
        c.db = c.response()?.handle;

        // isc_info_firebird_version: "WI-V5.0.4.1812 Firebird 5.0".
        let mut x = Xdr::default();
        x.int(OP_INFO_DATABASE).int(c.db).int(0).bytes(&[103, INFO_END]).int(1024);
        c.send(&x)?;
        let info = c.response()?.data;
        if info.first() == Some(&103) && info.len() > 5 {
            let n = info[4] as usize;
            let v = String::from_utf8_lossy(info.get(5..5 + n).unwrap_or(&[])).into_owned();
            c.server_version = v.split_whitespace().next().unwrap_or(&v).trim_start_matches(|ch: char| ch.is_ascii_alphabetic() || ch == '-').to_string();
        }
        Ok(c)
    }

    fn start(&mut self) -> Result<i32, String> {
        // isc_tpb_version3, write, read_committed, rec_version, wait
        let mut x = Xdr::default();
        x.int(OP_TRANSACTION).int(self.db).bytes(&[3, 9, 15, 17, 6]);
        self.send(&x)?;
        Ok(self.response()?.handle)
    }

    fn end(&mut self, op: i32, tr: i32) -> Result<(), String> {
        self.send(Xdr::default().int(op).int(tr))?;
        self.response().map(|_| ())
    }

    fn free(&mut self, st: i32, how: i32) -> Result<(), String> {
        self.send(Xdr::default().int(OP_FREE_STATEMENT).int(st).int(how))?;
        self.response().map(|_| ())
    }

    fn prepare(&mut self, tr: i32, st: i32, sql: &str) -> Result<Described, String> {
        let items = [
            SQL_STMT_TYPE, SQL_SELECT, SQL_DESCRIBE_VARS, SQL_SQLDA_SEQ, SQL_TYPE, SQL_SUB_TYPE, SQL_SCALE, SQL_LENGTH, SQL_FIELD, SQL_RELATION, SQL_ALIAS, SQL_DESCRIBE_END, SQL_BIND, SQL_DESCRIBE_VARS, SQL_SQLDA_SEQ, SQL_TYPE, SQL_SUB_TYPE, SQL_SCALE, SQL_LENGTH,
            SQL_DESCRIBE_END,
        ];
        let mut x = Xdr::default();
        x.int(OP_PREPARE_STATEMENT).int(tr).int(st).int(3).str(sql).bytes(&items).int(65535);
        self.send(&x)?;
        parse_describe(&self.response()?.data)
    }

    fn info(&mut self, st: i32, item: u8) -> Result<Vec<u8>, String> {
        let mut x = Xdr::default();
        x.int(OP_INFO_SQL).int(st).int(0).bytes(&[item, INFO_END]).int(65535);
        self.send(&x)?;
        Ok(self.response()?.data)
    }

    /// How many rows the statement inserted, updated and deleted.
    fn records(&mut self, st: i32) -> Result<u64, String> {
        let d = self.info(st, SQL_RECORDS)?;
        let mut n = 0u64;
        if d.first() == Some(&SQL_RECORDS) {
            let mut i = 3;
            while i + 3 <= d.len() && d[i] != INFO_END {
                let item = d[i];
                let len = d[i + 1] as usize | (d[i + 2] as usize) << 8;
                let v = le(d.get(i + 3..i + 3 + len).unwrap_or(&[]));
                if matches!(item, 14..=16) {
                    n += v.max(0) as u64;
                }
                i += 3 + len;
            }
        }
        Ok(n)
    }

    fn read_blob(&mut self, tr: i32, id: &[u8]) -> Result<Vec<u8>, String> {
        let mut x = Xdr::default();
        x.int(OP_OPEN_BLOB).int(tr);
        x.0.extend_from_slice(id);
        self.send(&x)?;
        let blob = self.response()?.handle;
        let mut out = Vec::new();
        loop {
            self.send(Xdr::default().int(OP_GET_SEGMENT).int(blob).int(32767).bytes(b""))?;
            let r = self.response()?;
            let mut i = 0;
            while i + 2 <= r.data.len() {
                let n = r.data[i] as usize | (r.data[i + 1] as usize) << 8;
                out.extend_from_slice(r.data.get(i + 2..i + 2 + n).unwrap_or(&[]));
                i += 2 + n;
            }
            if r.handle == 2 {
                break;
            }
        }
        self.send(Xdr::default().int(OP_CLOSE_BLOB).int(blob))?;
        self.response()?;
        Ok(out)
    }

    /// A row of a message in the columns' order: text, or a blob's id to read after.
    fn read_row(&mut self, outs: &[Var]) -> Result<Vec<Cell>, String> {
        let bitmap = self.take(outs.len().div_ceil(8))?;
        self.take((4 - outs.len().div_ceil(8) % 4) % 4)?;
        let mut row = Vec::with_capacity(outs.len());
        for (i, v) in outs.iter().enumerate() {
            if bitmap[i / 8] & (1 << (i % 8)) != 0 {
                row.push(Cell::Null);
            } else if v.is_quad() {
                let id = self.take(8)?;
                row.push(if v.base() == SQL_ARRAY { Cell::Text("[array]".into()) } else { Cell::Blob(id) });
            } else if v.base() == SQL_INT128 {
                let b = self.take(16)?;
                row.push(Cell::Text(scaled(i128::from_be_bytes(b.try_into().unwrap_or([0; 16])), v.scale)));
            } else {
                row.push(Cell::Text(bytes_text(&self.bytes()?)));
            }
        }
        Ok(row)
    }

    /// One statement on transaction `tr`: its rows (at most `max`, and whether there were more),
    /// or how many rows it changed.
    fn run(&mut self, tr: i32, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        self.send(Xdr::default().int(OP_ALLOCATE_STATEMENT).int(self.db))?;
        let st = self.response()?.handle;
        let r = self.run_on(tr, st, sql, params, max);
        let _ = self.free(st, DSQL_DROP);
        r
    }

    fn run_on(&mut self, tr: i32, st: i32, sql: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        let d = self.prepare(tr, st, sql)?;
        if d.ins.len() != params.len() {
            return Err(format!("The statement has {} value mark(s) (?) but {} value(s) were given", d.ins.len(), params.len()));
        }
        let mut x = Xdr::default();
        let op = if !d.outs.is_empty() && d.stmt_type != STMT_SELECT && d.stmt_type != STMT_SELECT_FOR_UPD { OP_EXECUTE2 } else { OP_EXECUTE };
        x.int(op).int(st).int(tr);
        if params.is_empty() {
            x.bytes(b"").int(0).int(0);
        } else {
            // Each value as VARCHAR in UTF8 as long as it is: the server turns it into its type.
            x.bytes(&params_blr(params)).int(0).int(1);
            x.0.extend_from_slice(&message_data(params));
        }
        let columns: Vec<String> = d.outs.iter().map(|v| v.name.clone()).collect();
        if op == OP_EXECUTE2 {
            // A procedure's outputs, or INSERT ... RETURNING: one row back at once.
            x.bytes(&message_blr(&d.outs)).int(0);
            self.send(&x)?;
            let mut rows = Vec::new();
            loop {
                match self.int()? {
                    OP_SQL_RESPONSE => {
                        if self.int()? > 0 {
                            rows.push(self.read_row(&d.outs)?);
                        }
                    }
                    OP_RESPONSE => {
                        self.int()?;
                        self.take(8)?;
                        self.bytes()?;
                        self.status()?;
                        break;
                    }
                    OP_DUMMY => {}
                    other => return Err(format!("Firebird: the server answered with operation {other}")),
                }
            }
            let rows = self.cells(tr, rows)?;
            return Ok((Result1 { columns, rows, affected: 0, kinds: Vec::new(), tables: Vec::new() }, false));
        }
        self.send(&x)?;
        self.response()?;
        if d.outs.is_empty() {
            let affected = self.records(st).unwrap_or(0);
            return Ok((Result1 { columns: Vec::new(), rows: Vec::new(), affected, kinds: Vec::new(), tables: Vec::new() }, false));
        }
        let blr = message_blr(&d.outs);
        let mut rows = Vec::new();
        let mut cut = false;
        'batches: loop {
            self.send(Xdr::default().int(OP_FETCH).int(st).bytes(&blr).int(0).int(200))?;
            loop {
                match self.int()? {
                    OP_FETCH_RESPONSE => {
                        let status = self.int()?;
                        let count = self.int()?;
                        if count > 0 && status == 0 {
                            let row = self.read_row(&d.outs)?;
                            if rows.len() < max {
                                rows.push(row);
                            } else {
                                cut = true;
                            }
                            continue;
                        }
                        if status == 100 || cut {
                            break 'batches;
                        }
                        continue 'batches;
                    }
                    OP_RESPONSE => {
                        self.int()?;
                        self.take(8)?;
                        self.bytes()?;
                        self.status()?;
                        break 'batches;
                    }
                    OP_DUMMY => {}
                    other => return Err(format!("Firebird: the server answered a fetch with operation {other}")),
                }
            }
        }
        self.free(st, DSQL_CLOSE)?;
        let rows = self.cells(tr, rows)?;
        Ok((Result1 { columns, rows, affected: 0, kinds: Vec::new(), tables: Vec::new() }, cut))
    }

    /// Rows' cells as text, blobs read now: text when they are UTF-8, else 0x hex.
    fn cells(&mut self, tr: i32, rows: Vec<Vec<Cell>>) -> Result<Vec<Vec<Option<String>>>, String> {
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            let mut r = Vec::with_capacity(row.len());
            for c in row {
                r.push(match c {
                    Cell::Null => None,
                    Cell::Text(t) => Some(t),
                    Cell::Blob(id) => Some(bytes_text(&self.read_blob(tr, &id)?)),
                });
            }
            out.push(r);
        }
        Ok(out)
    }

    /// Statements in turn on the transaction begin() opened, or on one of their own committed
    /// at the end (undone if one fails). COMMIT and ROLLBACK end the transaction and start the
    /// next.
    fn each(&mut self, statements: Vec<(String, Vec<Option<&str>>)>, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        let own = self.tx.is_none();
        let mut tr = match self.tx {
            Some(t) => t,
            None => self.start()?,
        };
        let mut out = Vec::new();
        for (sql, params) in statements {
            let first: String = sql.split_whitespace().next().unwrap_or("").to_ascii_uppercase();
            let r = match first.as_str() {
                "COMMIT" | "ROLLBACK" if params.is_empty() => {
                    let done = self.end(if first == "COMMIT" { OP_COMMIT } else { OP_ROLLBACK }, tr);
                    done.and_then(|_| self.start()).map(|t| {
                        tr = t;
                        if !own {
                            self.tx = Some(t);
                        }
                        (Result1::default(), false)
                    })
                }
                _ => self.run(tr, &sql, &params, max),
            };
            match r {
                Ok(r) => out.push(r),
                Err(e) => {
                    if own {
                        let _ = self.end(OP_ROLLBACK, tr);
                    }
                    return Err(e);
                }
            }
        }
        if own {
            self.end(OP_COMMIT, tr)?;
        }
        Ok(out)
    }

    /// Runs `text` (SQL, one statement or several split on `;`); every result in order, each
    /// with whether rows past `max` were cut.
    pub fn query(&mut self, text: &str, max: usize) -> Result<Vec<(Result1, bool)>, String> {
        self.each(split_statements(text).into_iter().map(|s| (s, Vec::new())).collect(), max)
    }

    /// One statement with value marks (`?`), `params` kept apart from it (`None` is NULL).
    pub fn execute(&mut self, text: &str, params: &[Option<&str>], max: usize) -> Result<(Result1, bool), String> {
        let sql = text.trim().trim_end_matches(';').to_string();
        self.each(vec![(sql, params.to_vec())], max)?.pop().ok_or_else(|| "no statement".into())
    }

    /// Firebird has no list of a server's databases: the one connected to.
    pub fn databases(&mut self) -> Result<Vec<String>, String> {
        Ok(Vec::new())
    }

    fn strings(&mut self, sql: &str, params: &[Option<&str>]) -> Result<Vec<Vec<String>>, String> {
        let (r, _) = self.execute(sql, params, usize::MAX)?;
        Ok(r.rows.into_iter().map(|row| row.into_iter().map(|v| v.unwrap_or_default()).collect()).collect())
    }

    /// The tables and views (RDB$RELATIONS, the system's left out): name, and whether it is a view.
    pub fn tables(&mut self, _database: &str) -> Result<Vec<(String, bool)>, String> {
        let rows = self.strings("SELECT TRIM(RDB$RELATION_NAME), CASE WHEN RDB$VIEW_BLR IS NULL THEN 0 ELSE 1 END FROM RDB$RELATIONS WHERE COALESCE(RDB$SYSTEM_FLAG, 0) = 0 ORDER BY 1", &[])?;
        Ok(rows.into_iter().map(|r| (r[0].clone(), r[1] == "1")).collect())
    }

    /// A table's columns (RDB$RELATION_FIELDS), `PRI` for the primary key's.
    pub fn columns(&mut self, _database: &str, table: &str) -> Result<Vec<Column>, String> {
        let sql = "SELECT TRIM(rf.RDB$FIELD_NAME), f.RDB$FIELD_TYPE, COALESCE(f.RDB$FIELD_SUB_TYPE, 0), COALESCE(f.RDB$CHARACTER_LENGTH, f.RDB$FIELD_LENGTH), COALESCE(f.RDB$FIELD_PRECISION, 0), COALESCE(f.RDB$FIELD_SCALE, 0), COALESCE(rf.RDB$NULL_FLAG, f.RDB$NULL_FLAG, 0), \
                   (SELECT COUNT(*) FROM RDB$RELATION_CONSTRAINTS rc JOIN RDB$INDEX_SEGMENTS s ON s.RDB$INDEX_NAME = rc.RDB$INDEX_NAME WHERE rc.RDB$RELATION_NAME = rf.RDB$RELATION_NAME AND rc.RDB$CONSTRAINT_TYPE = 'PRIMARY KEY' AND s.RDB$FIELD_NAME = rf.RDB$FIELD_NAME) \
                   FROM RDB$RELATION_FIELDS rf JOIN RDB$FIELDS f ON f.RDB$FIELD_NAME = rf.RDB$FIELD_SOURCE WHERE rf.RDB$RELATION_NAME = ? ORDER BY rf.RDB$FIELD_POSITION";
        let rows = self.strings(sql, &[Some(table)])?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let n = |i: usize| r[i].trim().parse::<i32>().unwrap_or(0);
                Column { name: r[0].clone(), ty: type_name(n(1), n(2), n(3), n(4), n(5)), nullable: n(6) == 0, key: if n(7) > 0 { "PRI".into() } else { String::new() } }
            })
            .collect())
    }

    /// The first `n` rows of a table, and whether there were more.
    pub fn rows(&mut self, _database: &str, table: &str, n: usize) -> Result<(Result1, bool), String> {
        self.execute(&format!("SELECT FIRST {} * FROM {}", n + 1, crate::quote_std(table)), &[], n)
    }

    /// The plan the server chose for `text` (not run): its explained plan, a step a line, with
    /// its depth from the indentation (or the short PLAN line from older servers).
    pub fn plan(&mut self, text: &str) -> Result<Vec<(usize, String)>, String> {
        let tr = match self.tx {
            Some(t) => t,
            None => self.start()?,
        };
        self.send(Xdr::default().int(OP_ALLOCATE_STATEMENT).int(self.db))?;
        let st = self.response()?.handle;
        let r = self.prepare(tr, st, text.trim().trim_end_matches(';')).and_then(|_| {
            let d = self.info(st, SQL_EXPLAIN_PLAN).or_else(|_| self.info(st, SQL_GET_PLAN))?;
            let n = d.get(1..3).map_or(0, |b| b[0] as usize | (b[1] as usize) << 8);
            Ok(String::from_utf8_lossy(d.get(3..3 + n).unwrap_or(&[])).into_owned())
        });
        let _ = self.free(st, DSQL_DROP);
        if self.tx.is_none() {
            let _ = self.end(OP_ROLLBACK, tr);
        }
        Ok(plan_lines(&r?))
    }

    /// Starts a transaction on this connection, kept across calls until commit or rollback.
    pub fn begin(&mut self) -> Result<(), String> {
        if self.tx.is_none() {
            self.tx = Some(self.start()?);
        }
        Ok(())
    }

    pub fn commit(&mut self) -> Result<(), String> {
        match self.tx.take() {
            Some(t) => self.end(OP_COMMIT, t),
            None => Ok(()),
        }
    }

    pub fn rollback(&mut self) -> Result<(), String> {
        match self.tx.take() {
            Some(t) => self.end(OP_ROLLBACK, t),
            None => Ok(()),
        }
    }
}

enum Cell {
    Null,
    Text(String),
    Blob(Vec<u8>),
}

/// Parameters' BLR: each a VARCHAR in UTF8 exactly as long as its value (Firebird turns it into
/// the parameter's type; a string longer than 32 for an INT128 it refuses, its own limit).
fn params_blr(params: &[Option<&str>]) -> Vec<u8> {
    let mut b = vec![5u8, 2, 4, 0];
    b.extend_from_slice(&((params.len() * 2) as u16).to_le_bytes());
    for p in params {
        b.push(38);
        b.extend_from_slice(&UTF8.to_le_bytes());
        b.extend_from_slice(&(p.map_or(1, |s| s.len()).clamp(1, 32765) as u16).to_le_bytes());
        b.extend_from_slice(&[7, 0]);
    }
    b.extend_from_slice(&[255, 76]);
    b
}

/// An exact number with its scale written as Firebird writes it: 12345 at scale -2 is 123.45.
pub fn scaled(n: i128, scale: i32) -> String {
    if scale >= 0 {
        return format!("{n}{}", "0".repeat(scale as usize));
    }
    let places = (-scale) as usize;
    let digits = format!("{:0>width$}", n.unsigned_abs(), width = places + 1);
    let (whole, frac) = digits.split_at(digits.len() - places);
    format!("{}{whole}.{frac}", if n < 0 { "-" } else { "" })
}

/// Bytes as text: UTF-8 as it is, anything else as 0x hex.
fn bytes_text(b: &[u8]) -> String {
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => format!("0x{}", hex(b)),
    }
}

/// A column's type as Firebird writes it, from RDB$FIELDS: type, sub type, length (characters
/// for text), precision, scale.
pub fn type_name(ty: i32, sub: i32, len: i32, precision: i32, scale: i32) -> String {
    let exact = |plain: &str| match sub {
        1 => format!("NUMERIC({precision},{})", -scale),
        2 => format!("DECIMAL({precision},{})", -scale),
        _ if scale < 0 => format!("NUMERIC({precision},{})", -scale),
        _ => plain.to_string(),
    };
    match ty {
        7 => exact("SMALLINT"),
        8 => exact("INTEGER"),
        16 => exact("BIGINT"),
        26 => exact("INT128"),
        10 => "FLOAT".into(),
        27 => "DOUBLE PRECISION".into(),
        12 => "DATE".into(),
        13 => "TIME".into(),
        35 => "TIMESTAMP".into(),
        28 => "TIME WITH TIME ZONE".into(),
        29 => "TIMESTAMP WITH TIME ZONE".into(),
        14 => format!("CHAR({len})"),
        37 => format!("VARCHAR({len})"),
        23 => "BOOLEAN".into(),
        24 => "DECFLOAT(16)".into(),
        25 => "DECFLOAT(34)".into(),
        261 if sub == 1 => "BLOB SUB_TYPE TEXT".into(),
        261 => format!("BLOB SUB_TYPE {sub}"),
        other => format!("TYPE {other}"),
    }
}

/// An explained plan's lines with their depth: four spaces a level, "-> " left off.
fn plan_lines(text: &str) -> Vec<(usize, String)> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let indent = l.len() - l.trim_start().len();
            (indent / 4, l.trim().trim_start_matches("-> ").to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rc4_gives_its_published_test_vectors() {
        let enc = |key: &str, text: &str| {
            let mut b = text.as_bytes().to_vec();
            Rc4::new(key.as_bytes()).apply(&mut b);
            hex(&b)
        };
        assert_eq!(enc("Key", "Plaintext"), "bbf316e8d940af0ad3");
        assert_eq!(enc("Wiki", "pedia"), "1021bf0420");
        assert_eq!(enc("Secret", "Attack at dawn"), "45a01f645fc35b383552544b9bf5");
    }

    #[test]
    fn srp_client_and_server_reach_the_same_key() {
        // The server's side, as SRP-6a has it: v = g^x, B = k v + g^b, S = (A v^u)^b.
        let n = srp::n();
        let g = srp::g();
        let k = BigUint::parse_bytes(SRP_K.as_bytes(), 10).unwrap();
        let salt = b"0123456789abcdef";
        let x = srp::user_hash(salt, "SYSDBA", "masterkey");
        let v = g.modpow(&x, &n);
        let b = BigUint::from(123456789u64) * BigUint::from(987654321u64);
        let big_b = (&k * &v + g.modpow(&b, &n)) % &n;
        let (a, big_a) = srp::client_keys();
        let mut h = Sha1::new();
        h.update(srp::bytes(&big_a));
        h.update(srp::bytes(&big_b));
        let u = BigUint::from_bytes_be(&h.finalize());
        let s = (&big_a * v.modpow(&u, &n)).modpow(&b, &n);
        let server_key = Sha1::digest(srp::bytes(&s)).to_vec();
        assert_eq!(srp::session_key("SYSDBA", "masterkey", salt, &a, &big_a, &big_b), server_key);
        let (m256, _) = srp::client_proof("SYSDBA", "masterkey", salt, &a, &big_a, &big_b, true);
        let (m1, _) = srp::client_proof("SYSDBA", "masterkey", salt, &a, &big_a, &big_b, false);
        assert_eq!((m256.len(), m1.len()), (32, 20));
    }

    #[test]
    fn xdr_pads_to_four() {
        assert_eq!(Xdr::default().int(1).str("abcde").0, [0, 0, 0, 1, 0, 0, 0, 5, b'a', b'b', b'c', b'd', b'e', 0, 0, 0]);
        assert_eq!(Xdr::default().bytes(b"").0, [0, 0, 0, 0]);
    }

    #[test]
    fn messages_are_varchars_in_utf8_with_a_null_bitmap() {
        let vars = [Var { sqltype: SQL_VARYING + 1, length: 10, ..Default::default() }, Var { sqltype: 496, ..Default::default() }, Var { sqltype: SQL_BLOB, ..Default::default() }];
        assert_eq!(message_blr(&vars), [5, 2, 4, 0, 6, 0, 38, 4, 0, 40, 0, 7, 0, 38, 4, 0, 128, 0, 7, 0, 9, 0, 7, 0, 255, 76]);
        // Three values, the second NULL: bitmap 0b010 padded to 4, then the others' strings.
        assert_eq!(message_data(&[Some("ไผ่"), None, Some("1")]), [2, 0, 0, 0, 0, 0, 0, 9, 0xe0, 0xb9, 0x84, 0xe0, 0xb8, 0x9c, 0xe0, 0xb9, 0x88, 0, 0, 0, 0, 0, 0, 1, b'1', 0, 0, 0]);
    }

    #[test]
    fn a_description_is_read() {
        // stmt type 1; select: 1 column INTEGER "ID" (alias "N"); bind: 1 VARCHAR(4).
        let mut b = vec![SQL_STMT_TYPE, 4, 0, 1, 0, 0, 0, SQL_SELECT, SQL_DESCRIBE_VARS, 4, 0, 1, 0, 0, 0];
        b.extend_from_slice(&[SQL_SQLDA_SEQ, 4, 0, 1, 0, 0, 0, SQL_TYPE, 4, 0, 0xf1, 1, 0, 0, SQL_FIELD, 2, 0, b'I', b'D', SQL_ALIAS, 1, 0, b'N', SQL_DESCRIBE_END]);
        b.extend_from_slice(&[SQL_BIND, SQL_DESCRIBE_VARS, 4, 0, 1, 0, 0, 0, SQL_SQLDA_SEQ, 4, 0, 1, 0, 0, 0, SQL_TYPE, 4, 0, 0xc1, 1, 0, 0, SQL_LENGTH, 4, 0, 4, 0, 0, 0, SQL_DESCRIBE_END, INFO_END]);
        let d = parse_describe(&b).unwrap();
        assert_eq!(d.stmt_type, 1);
        assert_eq!(d.outs, vec![Var { name: "N".into(), sqltype: 497, ..Default::default() }]);
        assert_eq!(d.ins, vec![Var { sqltype: 449, length: 4, ..Default::default() }]);
    }

    #[test]
    fn statements_split_outside_blocks_quotes_and_comments() {
        let s = split_statements("CREATE TABLE t (a INT); -- one; two\nINSERT INTO t VALUES ('x;y');\nEXECUTE BLOCK AS BEGIN IF (1 = 1) THEN BEGIN INSERT INTO t VALUES (CASE WHEN 1 = 1 THEN 2 END); END END; /* ; */ SELECT * FROM t");
        assert_eq!(s, ["CREATE TABLE t (a INT)", "INSERT INTO t VALUES ('x;y')", "EXECUTE BLOCK AS BEGIN IF (1 = 1) THEN BEGIN INSERT INTO t VALUES (CASE WHEN 1 = 1 THEN 2 END); END END", "SELECT * FROM t"]);
    }

    #[test]
    fn type_names_as_firebird_writes_them() {
        assert_eq!(type_name(37, 0, 100, 0, 0), "VARCHAR(100)");
        assert_eq!(type_name(8, 1, 4, 9, -2), "NUMERIC(9,2)");
        assert_eq!(type_name(16, 2, 8, 18, -4), "DECIMAL(18,4)");
        assert_eq!(type_name(261, 1, 8, 0, 0), "BLOB SUB_TYPE TEXT");
        assert_eq!(type_name(23, 0, 1, 0, 0), "BOOLEAN");
    }

    #[test]
    fn int128_with_its_scale() {
        assert_eq!(scaled(170141183460469231731687303715884105727, 0), "170141183460469231731687303715884105727");
        assert_eq!(scaled(-12345, -2), "-123.45");
        assert_eq!(scaled(5, -3), "0.005");
        assert_eq!(scaled(7, 2), "700");
    }

    #[test]
    fn an_explained_plan_has_depths() {
        assert_eq!(plan_lines("\nSelect Expression\n    -> Filter\n        -> Table \"T\" Access By ID\n"), vec![(0, "Select Expression".to_string()), (1, "Filter".into()), (2, "Table \"T\" Access By ID".into())]);
    }

    /// `PHAI_TEST_FIREBIRD` = `host:port:user:password:database` (the database may hold a
    /// colon, as D:/x.fdb does); skipped when unset.
    fn live() -> Option<Login<'static>> {
        let v = std::env::var("PHAI_TEST_FIREBIRD").ok()?;
        let f: Vec<&'static str> = Box::leak(v.into_boxed_str()).splitn(5, ':').collect();
        Some(Login { host: f[0], port: f[1].parse().ok()?, user: f[2], password: f[3], database: f[4], ssl: false, trust_cert: false, ssh: None })
    }

    #[test]
    fn live_login_and_a_wrong_password() {
        let Some(l) = live() else { return };
        let c = Conn::connect(&l).unwrap();
        assert!(c.server_version.starts_with(|ch: char| ch.is_ascii_digit()), "a version: {}", c.server_version);
        let e = Conn::connect(&Login { password: "not-the-password", ..l }).err().unwrap();
        assert!(e.contains("user name and password"), "{e}");
    }

    #[test]
    fn live_types_thai_edits_and_a_transaction() {
        let Some(l) = live() else { return };
        let mut c = Conn::connect(&l).unwrap();
        let _ = c.query("DROP VIEW PHAI_V; DROP TABLE PHAI_T", 10);
        c.query(
            "CREATE TABLE PHAI_T (ID INTEGER NOT NULL PRIMARY KEY, NAME VARCHAR(100), PRICE NUMERIC(10,2), BIG BIGINT, D DATE, TS TIMESTAMP, OK BOOLEAN, F DOUBLE PRECISION, DF DECFLOAT(34), I128 INT128, NOTE BLOB SUB_TYPE TEXT, BIN BLOB SUB_TYPE 0);\
             CREATE VIEW PHAI_V AS SELECT ID, NAME FROM PHAI_T",
            10,
        )
        .unwrap();
        let thai = "ข้าวผัดกะเพรา ไข่ดาว";
        let (r, _) = c.execute("INSERT INTO PHAI_T (ID, NAME, PRICE, BIG, D, TS, OK, F, DF, I128, NOTE) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)", &[Some("1"), Some(thai), Some("45.50"), Some("9007199254740993"), Some("2026-12-02"), Some("2026-12-02 07:30:00"), Some("TRUE"), Some("0.5"), Some("1.25"), Some("-1234567890123456789012345678901"), Some(thai)], 10).unwrap();
        assert_eq!(r.affected, 1);
        c.execute("INSERT INTO PHAI_T (ID, NAME) VALUES (?, ?)", &[Some("2"), None], 10).unwrap();
        let (r, cut) = c.execute("SELECT ID, NAME, PRICE, BIG, D, TS, OK, F, DF, I128, NOTE, BIN FROM PHAI_T ORDER BY ID", &[], 10).unwrap();
        assert!(!cut);
        assert_eq!(r.columns[..3], ["ID", "NAME", "PRICE"]);
        let row = &r.rows[0];
        let t = |i: usize| row[i].clone().unwrap_or_default();
        assert_eq!((t(0), t(1), t(2), t(3), t(4)), ("1".into(), thai.into(), "45.50".into(), "9007199254740993".into(), "2026-12-02".into()));
        assert!(t(5).starts_with("2026-12-02 07:30:00"), "{}", t(5));
        assert_eq!((t(6), t(8), t(9), t(10)), ("TRUE".into(), "1.25".into(), "-1234567890123456789012345678901".into(), thai.into()));
        let (big, _) = c.execute("SELECT CAST('170141183460469231731687303715884105727' AS INT128) FROM RDB$DATABASE", &[], 10).unwrap();
        assert_eq!(big.rows[0][0].as_deref(), Some("170141183460469231731687303715884105727"));
        assert!(t(7).starts_with("0.5"), "{}", t(7));
        assert_eq!(row[11], None);
        assert_eq!(r.rows[1][1], None);

        // The catalog.
        let tables = c.tables("").unwrap();
        assert!(tables.contains(&("PHAI_T".into(), false)) && tables.contains(&("PHAI_V".into(), true)), "{tables:?}");
        let cols = c.columns("", "PHAI_T").unwrap();
        assert_eq!((cols[0].name.as_str(), cols[0].ty.as_str(), cols[0].key.as_str(), cols[0].nullable), ("ID", "INTEGER", "PRI", false));
        assert_eq!((cols[1].ty.as_str(), cols[2].ty.as_str(), cols[10].ty.as_str()), ("VARCHAR(100)", "NUMERIC(10,2)", "BLOB SUB_TYPE TEXT"));
        let (r, cut) = c.rows("", "PHAI_T", 1).unwrap();
        assert_eq!((r.rows.len(), cut), (1, true));
        let plan = c.plan("SELECT * FROM PHAI_T WHERE ID = 1").unwrap();
        assert!(plan.iter().any(|(_, l)| l.contains("PHAI_T")), "{plan:?}");

        // A transaction undone leaves nothing; one kept keeps its change.
        c.begin().unwrap();
        c.execute("DELETE FROM PHAI_T WHERE ID = ?", &[Some("1")], 10).unwrap();
        c.rollback().unwrap();
        c.begin().unwrap();
        c.execute("UPDATE PHAI_T SET NAME = ? WHERE ID = ?", &[Some("ชา"), Some("2")], 10).unwrap();
        c.commit().unwrap();
        let (r, _) = c.execute("SELECT ID, NAME FROM PHAI_T ORDER BY ID", &[], 10).unwrap();
        assert_eq!(r.rows, vec![vec![Some("1".to_string()), Some(thai.into())], vec![Some("2".into()), Some("ชา".into())]]);
        assert!(c.query("SELECT NOPE FROM PHAI_T", 10).unwrap_err().contains("Column unknown"));
        c.query("DROP VIEW PHAI_V; DROP TABLE PHAI_T", 10).unwrap();
    }
}
