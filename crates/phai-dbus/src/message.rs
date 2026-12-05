//! D-Bus messages ("Message Format" in the D-Bus Specification): a fixed start (byte order, kind,
//! flags, version 1, the body's length, the serial), the header fields as `a(yv)`, padding to 8,
//! then the body, whose types the SIGNATURE field names.

use crate::value::{split, valid_path, Reader, Value, Writer};
use crate::Error;

pub const METHOD_CALL: u8 = 1;
pub const METHOD_RETURN: u8 = 2;
pub const ERROR: u8 = 3;
pub const SIGNAL: u8 = 4;

/// The flag: no reply is wanted.
pub const NO_REPLY_EXPECTED: u8 = 0x1;

/// The longest message the specification allows: 128 MiB.
pub const MAX_MESSAGE: usize = 128 << 20;

/// One message and its header fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Message {
    pub kind: u8,
    pub flags: u8,
    pub serial: u32,
    pub path: Option<String>,
    pub interface: Option<String>,
    pub member: Option<String>,
    pub error_name: Option<String>,
    pub reply_serial: Option<u32>,
    pub destination: Option<String>,
    pub sender: Option<String>,
    /// How many Unix file descriptors came with it.
    pub fds: u32,
    pub body: Vec<Value>,
}

impl Message {
    /// A method call.
    pub fn call(destination: &str, path: &str, interface: &str, member: &str, body: Vec<Value>) -> Message {
        Message {
            kind: METHOD_CALL,
            path: Some(path.into()),
            interface: (!interface.is_empty()).then(|| interface.into()),
            member: Some(member.into()),
            destination: (!destination.is_empty()).then(|| destination.into()),
            body,
            ..Message::default()
        }
    }

    /// The body's signature.
    pub fn signature(&self) -> String {
        self.body.iter().map(Value::signature).collect()
    }

    /// The message as bytes (little-endian).
    pub fn encode(&self) -> Vec<u8> {
        let mut body = Writer::default();
        for v in &self.body {
            body.put(v);
        }
        let field = |code: u8, v: Value| Value::Struct(vec![Value::U8(code), Value::Variant(Box::new(v))]);
        let mut fields = vec![];
        if let Some(p) = &self.path {
            fields.push(field(1, Value::Path(p.clone())));
        }
        if let Some(s) = &self.interface {
            fields.push(field(2, Value::Str(s.clone())));
        }
        if let Some(s) = &self.member {
            fields.push(field(3, Value::Str(s.clone())));
        }
        if let Some(s) = &self.error_name {
            fields.push(field(4, Value::Str(s.clone())));
        }
        if let Some(n) = self.reply_serial {
            fields.push(field(5, Value::U32(n)));
        }
        if let Some(s) = &self.destination {
            fields.push(field(6, Value::Str(s.clone())));
        }
        if let Some(s) = &self.sender {
            fields.push(field(7, Value::Str(s.clone())));
        }
        let sig = self.signature();
        if !sig.is_empty() {
            fields.push(field(8, Value::Sig(sig)));
        }
        if self.fds > 0 {
            fields.push(field(9, Value::U32(self.fds)));
        }
        let mut w = Writer::default();
        w.buf.extend([b'l', self.kind, self.flags, 1]);
        w.put(&Value::U32(body.buf.len() as u32));
        w.put(&Value::U32(self.serial));
        w.put(&Value::Array("(yv)".into(), fields));
        w.pad(8);
        w.buf.extend(body.buf);
        w.buf
    }

    /// How long the message at the start of `b` is, once its first 16 bytes have come.
    pub fn length(b: &[u8]) -> Result<Option<usize>, Error> {
        if b.len() < 16 {
            return Ok(None);
        }
        let le = match b[0] {
            b'l' => true,
            b'B' => false,
            _ => return Err(Error::wire("not a D-Bus message (byte order)")),
        };
        if b[3] != 1 {
            return Err(Error::wire("a D-Bus message of another version"));
        }
        let u = |at: usize| {
            let a = [b[at], b[at + 1], b[at + 2], b[at + 3]];
            (if le { u32::from_le_bytes(a) } else { u32::from_be_bytes(a) }) as usize
        };
        let (body, fields) = (u(4), u(12));
        let total = (16usize + fields).div_ceil(8) * 8 + body;
        if total > MAX_MESSAGE {
            return Err(Error::wire("a message longer than 128 MiB"));
        }
        Ok(Some(total))
    }

    /// The message that is all of `b`.
    pub fn decode(b: &[u8]) -> Result<Message, Error> {
        let total = Message::length(b)?.ok_or_else(|| Error::wire("shorter than a message's start"))?;
        if b.len() != total {
            return Err(Error::wire("not the length its header says"));
        }
        let mut r = Reader::new(b, b[0] == b'l');
        r.p = 4;
        let body_len = r.u32()? as usize;
        let serial = r.u32()?;
        if serial == 0 {
            return Err(Error::wire("serial 0"));
        }
        let fields = r.take("a(yv)")?;
        r.pad(8)?;
        let mut m = Message { kind: b[1], flags: b[2], serial, ..Message::default() };
        let mut sig = String::new();
        for f in fields.items() {
            let [Value::U8(code), v] = f.items() else { return Err(Error::wire("a header field is not (yv)")) };
            let v = v.inner();
            let bad = || Error::wire(format!("header field {code} has the wrong type"));
            match code {
                1 => m.path = Some(match v {
                    Value::Path(p) => p.clone(),
                    _ => return Err(bad()),
                }),
                2 | 3 | 4 | 6 | 7 => {
                    let Value::Str(s) = v else { return Err(bad()) };
                    let slot = match code {
                        2 => &mut m.interface,
                        3 => &mut m.member,
                        4 => &mut m.error_name,
                        6 => &mut m.destination,
                        _ => &mut m.sender,
                    };
                    *slot = Some(s.clone());
                }
                5 => m.reply_serial = Some(match v {
                    Value::U32(n) => *n,
                    _ => return Err(bad()),
                }),
                8 => sig = match v {
                    Value::Sig(s) => s.clone(),
                    _ => return Err(bad()),
                },
                9 => m.fds = match v {
                    Value::U32(n) => *n,
                    _ => return Err(bad()),
                },
                // fields not known are ignored, as the specification says
                _ => {}
            }
        }
        let needs = match m.kind {
            METHOD_CALL => m.path.is_some() && m.member.is_some(),
            METHOD_RETURN => m.reply_serial.is_some(),
            ERROR => m.error_name.is_some() && m.reply_serial.is_some(),
            SIGNAL => m.path.is_some() && m.interface.is_some() && m.member.is_some(),
            _ => true,
        };
        if !needs {
            return Err(Error::wire("a message without the header fields its kind needs"));
        }
        if m.path.as_deref().is_some_and(|p| !valid_path(p)) {
            return Err(Error::wire("not an object path"));
        }
        let start = r.p;
        if b.len() - start != body_len {
            return Err(Error::wire("the body is not the length its header says"));
        }
        // the body starts aligned to 8, so it reads aligned from its own start
        let mut br = Reader::new(&b[start..], b[0] == b'l');
        for t in split(&sig)? {
            m.body.push(br.take(t)?);
        }
        if br.p != body_len {
            return Err(Error::wire("bytes after the body's values"));
        }
        Ok(m)
    }
}
