//! `phai-ipc`: how Phai's programs talk to `phaid`, as docs/ipc.md specifies (version 1).
//!
//! Frames are a big-endian u32 length and a UTF-8 JSON object; requests and replies are checked
//! field by field, and only the commands in [`COMMANDS`] are accepted. Everything here is bytes
//! and text, tested on any machine; [`call`] (the Unix socket) is the only part that needs Linux.

#![forbid(unsafe_code)]

pub mod status;

use phai_json::Value;
use std::io::{self, Read, Write};

/// Where `phaid` listens (docs/ipc.md section 1).
pub const SOCKET: &str = "/run/phaid.sock";
/// The protocol version (docs/ipc.md section 3).
pub const VERSION: u64 = 1;
/// The largest body a frame may carry (docs/ipc.md section 2).
pub const MAX_FRAME: usize = 1 << 20;
/// The commands of version 1 (docs/ipc.md section 5); anything else is `unknown-command`.
pub const COMMANDS: [&str; 45] = ["ping", "version", "status", "history", "backup", "restore", "update", "office-pin", "office-machines", "office-remove", "office-join", "office-leave", "office-find", "office-sign-in", "office-sign-out", "office-password", "dir-show", "dir-change", "dir-access", "services", "service-on", "service-off", "net-set", "set-hostname", "program-remove", "cert-revoke", "cert-issue", "ca-step", "disk-state", "disk-recovery-key", "disk-recovery-kept", "disk-recovery-save", "disk-encrypt", "disk-decrypt", "disk-recovery-new", "disk-cancel", "backup-keys", "backup-recovery-set", "ssh-state", "ssh-on", "ssh-off", "ssh-key-make", "ssh-key-add", "ssh-key-remove", "ssh-door"];

/// The type of an argument (docs/ipc.md section 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arg {
    Text,
    Bool,
}

/// The arguments `cmd` takes, each optional unless [`required_args`] names it.
pub fn command_args(cmd: &str) -> &'static [(&'static str, Arg)] {
    match cmd {
        "backup" => &[("to", Arg::Text), ("nightly", Arg::Bool)],
        "restore" => &[("file", Arg::Text), ("to", Arg::Text), ("root", Arg::Text), ("check", Arg::Bool), ("recovery", Arg::Text)],
        "backup-recovery-set" => &[("recovery", Arg::Text)],
        "update" => &[("file", Arg::Text), ("check", Arg::Bool)],
        "office-pin" => &[("new", Arg::Bool), ("cancel", Arg::Bool), ("look", Arg::Bool)],
        "office-remove" => &[("name", Arg::Text)],
        "office-join" => &[("address", Arg::Text), ("pin", Arg::Text), ("name", Arg::Text)],
        "office-sign-in" => &[("login", Arg::Text), ("password", Arg::Text)],
        "office-sign-out" => &[("login", Arg::Text)],
        "office-password" => &[("login", Arg::Text), ("old", Arg::Text), ("new", Arg::Text)],
        "dir-change" => &[("change", Arg::Text), ("by", Arg::Text)],
        "dir-access" => &[("login", Arg::Text), ("share", Arg::Text), ("path", Arg::Text)],
        "service-on" => &[("name", Arg::Text), ("office", Arg::Bool), ("ssh", Arg::Bool)],
        "service-off" => &[("name", Arg::Text)],
        "net-set" => &[("card", Arg::Text), ("way", Arg::Text), ("address", Arg::Text), ("gateway", Arg::Text), ("dns", Arg::Text)],
        "set-hostname" => &[("name", Arg::Text)],
        "program-remove" => &[("program", Arg::Text)],
        "cert-issue" => &[("csr", Arg::Text), ("days", Arg::Text)],
        "ca-step" => &[("step", Arg::Text)],
        "cert-revoke" => &[("serial", Arg::Text), ("machine", Arg::Text), ("why", Arg::Text)],
        "disk-recovery-save" => &[("to", Arg::Text)],
        "disk-encrypt" | "disk-decrypt" | "disk-recovery-new" => &[("password", Arg::Text)],
        // SSH access (docs/ssh-access.md): the person's own login and password with every change
        // (`confirmed`: the screen's session had it typed within 15 minutes; phaid's socket is root's alone)
        "ssh-on" | "ssh-off" => &[("login", Arg::Text), ("password", Arg::Text), ("confirmed", Arg::Bool)],
        "ssh-key-make" => &[("login", Arg::Text), ("password", Arg::Text), ("confirmed", Arg::Bool), ("passphrase", Arg::Text), ("to", Arg::Text)],
        "ssh-key-add" => &[("login", Arg::Text), ("password", Arg::Text), ("confirmed", Arg::Bool), ("file", Arg::Text), ("text", Arg::Text)],
        "ssh-key-remove" => &[("login", Arg::Text), ("fingerprint", Arg::Text)],
        "ssh-door" => &[("do", Arg::Text), ("id", Arg::Text), ("login", Arg::Text), ("password", Arg::Text), ("confirmed", Arg::Bool)],
        _ => &[],
    }
}

/// The arguments `cmd` must have.
pub fn required_args(cmd: &str) -> &'static [&'static str] {
    match cmd {
        "restore" | "update" => &["file"],
        "office-remove" => &["name"],
        "office-join" => &["address", "pin"],
        "office-sign-in" => &["login", "password"],
        "office-sign-out" => &["login"],
        "office-password" => &["login", "old", "new"],
        "dir-change" => &["change"],
        "dir-access" => &["login", "share"],
        "service-on" | "service-off" => &["name"],
        "net-set" => &["card", "way"],
        "set-hostname" => &["name"],
        "program-remove" => &["program"],
        "cert-issue" => &["csr"],
        "ca-step" => &["step"],
        "disk-encrypt" | "disk-decrypt" | "disk-recovery-new" => &["password"],
        "ssh-on" | "ssh-off" | "ssh-key-add" => &["login"],
        "ssh-key-make" => &["login", "passphrase", "to"],
        "ssh-key-remove" => &["login", "fingerprint"],
        _ => &[],
    }
}

/// A machine's name as `set-hostname` takes it (docs/ipc.md section 5): one DNS label of RFC 1123
/// 2.1 in lower case, `a-z`, `0-9` and `-`, 1 to 63 of them, not starting or ending with `-`.
/// Lower case only, so the name is the same in /etc/hostname, mDNS, the certificate and SMB; the
/// window lowers what is typed. All digits is refused too: `1234` reads as an address.
pub fn machine_name_ok(name: &str) -> bool {
    let b = name.as_bytes();
    (1..=63).contains(&b.len())
        && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || *c == b'-')
        && b[0] != b'-'
        && b[b.len() - 1] != b'-'
        && !b.iter().all(u8::is_ascii_digit)
}

/// An error code (docs/ipc.md section 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    BadFrame,
    BadJson,
    BadRequest,
    UnknownCommand,
    BadArgs,
    Failed,
}

impl Code {
    pub fn as_str(self) -> &'static str {
        match self {
            Code::BadFrame => "bad-frame",
            Code::BadJson => "bad-json",
            Code::BadRequest => "bad-request",
            Code::UnknownCommand => "unknown-command",
            Code::BadArgs => "bad-args",
            Code::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Option<Code> {
        [Code::BadFrame, Code::BadJson, Code::BadRequest, Code::UnknownCommand, Code::BadArgs, Code::Failed].into_iter().find(|c| c.as_str() == s)
    }
}

/// What went wrong: its code and an English message for logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fault {
    pub code: Code,
    pub message: String,
}

impl Fault {
    pub fn new(code: Code, message: impl Into<String>) -> Fault {
        Fault { code, message: message.into() }
    }
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

/// One frame's bytes for `body`.
pub fn encode(body: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 + body.len());
    out.extend_from_slice(&(body.len() as u32).to_be_bytes());
    out.extend_from_slice(body.as_bytes());
    out
}

/// Bytes as they arrive, cut into frames: a frame may come in pieces, or several in one read.
#[derive(Default)]
pub struct Frames {
    buf: Vec<u8>,
}

impl Frames {
    pub fn new() -> Frames {
        Frames::default()
    }

    /// Bytes read from the connection.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Whether bytes of an unfinished frame are waiting.
    pub fn pending(&self) -> bool {
        !self.buf.is_empty()
    }

    /// The next whole frame's body, if one has arrived. A length over [`MAX_FRAME`] or a body
    /// that is not UTF-8 is `bad-frame`; the connection should then be closed.
    pub fn next_frame(&mut self) -> Option<Result<String, Fault>> {
        if self.buf.len() < 4 {
            return None;
        }
        let len = u32::from_be_bytes([self.buf[0], self.buf[1], self.buf[2], self.buf[3]]) as usize;
        if len > MAX_FRAME {
            return Some(Err(Fault::new(Code::BadFrame, format!("a frame of {len} bytes; at most {MAX_FRAME}"))));
        }
        if self.buf.len() < 4 + len {
            return None;
        }
        let body: Vec<u8> = self.buf.drain(..4 + len).skip(4).collect();
        Some(String::from_utf8(body).map_err(|_| Fault::new(Code::BadFrame, "the body is not UTF-8")))
    }
}

/// Reads one frame from `r`: `Ok(None)` when the other side closed cleanly before a frame began.
pub fn read_frame(r: &mut impl Read) -> io::Result<Option<Result<String, Fault>>> {
    let mut frames = Frames::new();
    let mut chunk = [0u8; 4096];
    loop {
        if let Some(f) = frames.next_frame() {
            return Ok(Some(f));
        }
        // Read no further than this frame needs, so a following frame stays in the socket.
        let want = if frames.buf.len() < 4 { 4 - frames.buf.len() } else { (4 + u32::from_be_bytes([frames.buf[0], frames.buf[1], frames.buf[2], frames.buf[3]]) as usize) - frames.buf.len() };
        let want = want.min(chunk.len());
        let n = r.read(&mut chunk[..want])?;
        if n == 0 {
            return if frames.pending() { Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the connection closed inside a frame")) } else { Ok(None) };
        }
        frames.push(&chunk[..n]);
    }
}

pub fn write_frame(w: &mut impl Write, body: &str) -> io::Result<()> {
    w.write_all(&encode(body))?;
    w.flush()
}

/// A request that passed every check of docs/ipc.md section 3.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub id: u64,
    pub cmd: String,
    pub args: Vec<(String, Value)>,
}

/// The text of a request.
pub fn request(id: u64, cmd: &str) -> String {
    request_with(id, cmd, vec![])
}

/// The text of a request with arguments.
pub fn request_with(id: u64, cmd: &str, args: Vec<(String, Value)>) -> String {
    Value::object([("v", Value::from(VERSION)), ("id", Value::from(id)), ("cmd", Value::from(cmd)), ("args", Value::Object(args))]).to_json()
}

/// Checks a request's body. On a fault, the request's `id` is given back too, when it had a usable one.
pub fn parse_request(body: &str) -> Result<Request, (Option<u64>, Fault)> {
    let v = phai_json::parse(body).map_err(|e| (None, Fault::new(Code::BadJson, e.to_string())))?;
    let Some(members) = v.as_object() else { return Err((None, Fault::new(Code::BadJson, "the body is not a JSON object"))) };
    let id = v.get("id").and_then(Value::as_u64);
    let bad = |m: String| Err((id, Fault::new(Code::BadRequest, m)));
    if let Some((name, _)) = members.iter().find(|(k, _)| !["v", "id", "cmd", "args"].contains(&k.as_str())) {
        return bad(format!("no field {name:?} in a request"));
    }
    match v.get("v").and_then(Value::as_u64) {
        Some(VERSION) => {}
        _ => return bad(format!("v must be {VERSION}")),
    }
    let Some(id) = id else { return bad("id must be a whole number".into()) };
    let Some(cmd) = v.get("cmd").and_then(Value::as_str) else { return bad("cmd must be a string".into()) };
    if !COMMANDS.contains(&cmd) {
        return Err((Some(id), Fault::new(Code::UnknownCommand, format!("no command {cmd:?}"))));
    }
    let args = match v.get("args") {
        None => vec![],
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err((Some(id), Fault::new(Code::BadArgs, "args must be an object"))),
    };
    let takes = command_args(cmd);
    for (name, value) in &args {
        let ok = match takes.iter().find(|(n, _)| n == name) {
            None => return Err((Some(id), Fault::new(Code::BadArgs, format!("{cmd} takes no argument {name:?}")))),
            Some((_, Arg::Text)) => value.as_str().is_some(),
            Some((_, Arg::Bool)) => value.as_bool().is_some(),
        };
        if !ok {
            return Err((Some(id), Fault::new(Code::BadArgs, format!("{cmd}: argument {name:?} has the wrong type"))));
        }
    }
    if let Some(missing) = required_args(cmd).iter().find(|r| !args.iter().any(|(n, _)| n == *r)) {
        return Err((Some(id), Fault::new(Code::BadArgs, format!("{cmd} needs the argument {missing:?}"))));
    }
    Ok(Request { id, cmd: cmd.to_string(), args })
}

fn id_value(id: Option<u64>) -> Value {
    id.map(Value::from).unwrap_or(Value::Null)
}

/// The text of a reply when the command worked.
pub fn reply_ok(id: Option<u64>, data: Value) -> String {
    Value::object([("v", Value::from(VERSION)), ("id", id_value(id)), ("ok", Value::Bool(true)), ("data", data)]).to_json()
}

/// The text of a reply when it did not.
pub fn reply_err(id: Option<u64>, fault: &Fault) -> String {
    let error = Value::object([("code", Value::from(fault.code.as_str())), ("message", Value::from(fault.message.as_str()))]);
    Value::object([("v", Value::from(VERSION)), ("id", id_value(id)), ("ok", Value::Bool(false)), ("error", error)]).to_json()
}

/// A reply read back: its `id`, and the data or the fault.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub id: Option<u64>,
    pub result: Result<Value, Fault>,
}

/// Reads a reply's body (the asking side).
pub fn parse_reply(body: &str) -> Result<Reply, Fault> {
    let v = phai_json::parse(body).map_err(|e| Fault::new(Code::BadJson, e.to_string()))?;
    if v.as_object().is_none() {
        return Err(Fault::new(Code::BadJson, "the reply is not a JSON object"));
    }
    if v.get("v").and_then(Value::as_u64) != Some(VERSION) {
        return Err(Fault::new(Code::BadRequest, format!("the reply's v is not {VERSION}")));
    }
    let id = v.get("id").and_then(Value::as_u64);
    let result = match v.get("ok").and_then(Value::as_bool) {
        Some(true) => Ok(v.get("data").cloned().unwrap_or(Value::Object(vec![]))),
        Some(false) => {
            let e = v.get("error");
            let code = e.and_then(|e| e.get("code")).and_then(Value::as_str).and_then(Code::parse).unwrap_or(Code::Failed);
            let message = e.and_then(|e| e.get("message")).and_then(Value::as_str).unwrap_or("").to_string();
            Err(Fault { code, message })
        }
        None => return Err(Fault::new(Code::BadRequest, "the reply has no ok")),
    };
    Ok(Reply { id, result })
}

/// Why [`call`] did not get an answer.
#[derive(Debug)]
pub enum CallError {
    /// The socket could not be reached (no `phaid`, or not root).
    Connect(io::Error),
    /// The connection broke, or `phaid` closed it without a reply.
    Io(io::Error),
    /// `phaid` answered with an error, or with something that is not a reply.
    Fault(Fault),
}

impl std::fmt::Display for CallError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CallError::Connect(e) => write!(f, "cannot reach phaid at {SOCKET}: {e}"),
            CallError::Io(e) => write!(f, "phaid: {e}"),
            CallError::Fault(x) => write!(f, "phaid: {x}"),
        }
    }
}

/// Sends `cmd` over `conn` and reads its reply (any stream: the socket, or bytes in a test).
pub fn exchange(conn: &mut (impl Read + Write), id: u64, cmd: &str) -> Result<Value, CallError> {
    exchange_with(conn, id, cmd, vec![])
}

/// [`exchange`] with arguments.
pub fn exchange_with(conn: &mut (impl Read + Write), id: u64, cmd: &str, args: Vec<(String, Value)>) -> Result<Value, CallError> {
    write_frame(conn, &request_with(id, cmd, args)).map_err(CallError::Io)?;
    let body = match read_frame(conn).map_err(CallError::Io)? {
        None => return Err(CallError::Io(io::Error::new(io::ErrorKind::UnexpectedEof, "closed without a reply"))),
        Some(Err(f)) => return Err(CallError::Fault(f)),
        Some(Ok(b)) => b,
    };
    let reply = parse_reply(&body).map_err(CallError::Fault)?;
    if reply.id != Some(id) {
        return Err(CallError::Fault(Fault::new(Code::BadRequest, "the reply's id is not the request's")));
    }
    reply.result.map_err(CallError::Fault)
}

/// Asks `phaid` one command through [`SOCKET`].
#[cfg(unix)]
pub fn call(cmd: &str) -> Result<Value, CallError> {
    call_with(cmd, vec![], Some(std::time::Duration::from_secs(5)))
}

/// Asks `phaid` one command with arguments, waiting at most `wait` for the reply (`None`: as long
/// as it takes, for `backup` and `restore`).
#[cfg(unix)]
pub fn call_with(cmd: &str, args: Vec<(String, Value)>, wait: Option<std::time::Duration>) -> Result<Value, CallError> {
    let mut s = std::os::unix::net::UnixStream::connect(SOCKET).map_err(CallError::Connect)?;
    let _ = s.set_read_timeout(wait);
    exchange_with(&mut s, 1, cmd, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `set-hostname`'s names: one lower-case label, as /etc/hostname, mDNS and the certificate
    /// all take it.
    #[test]
    fn machine_names() {
        for good in ["office", "office-2", "a", "srv1", "x-1-y", &"a".repeat(63)] {
            assert!(machine_name_ok(good), "{good}");
        }
        for bad in ["", "-office", "office-", "Office", "office.local", "office 2", "ออฟฟิศ", "office_2", "1234", &"a".repeat(64), "office\n"] {
            assert!(!machine_name_ok(bad), "{bad:?}");
        }
        assert!(COMMANDS.contains(&"set-hostname") && required_args("set-hostname") == ["name"]);
    }

    #[test]
    fn a_frame_is_its_length_then_its_body() {
        assert_eq!(encode("{}"), [0, 0, 0, 2, b'{', b'}']);
        let thai = "{\"a\":\"ไผ่\"}";
        let f = encode(thai);
        assert_eq!(u32::from_be_bytes([f[0], f[1], f[2], f[3]]) as usize, thai.len(), "the length counts bytes, not characters");
    }

    #[test]
    fn frames_in_pieces_and_together() {
        let mut fr = Frames::new();
        let mut bytes = encode("{\"x\":1}");
        bytes.extend(encode("{}"));
        for b in &bytes[..5] {
            fr.push(&[*b]);
            assert_eq!(fr.next_frame(), None, "not whole yet");
        }
        fr.push(&bytes[5..]);
        assert_eq!(fr.next_frame(), Some(Ok("{\"x\":1}".to_string())));
        assert_eq!(fr.next_frame(), Some(Ok("{}".to_string())), "the second frame of the same read");
        assert_eq!(fr.next_frame(), None);
        assert!(!fr.pending());
    }

    #[test]
    fn frame_faults() {
        let mut fr = Frames::new();
        fr.push(&((MAX_FRAME as u32) + 1).to_be_bytes());
        assert_eq!(fr.next_frame().unwrap().unwrap_err().code, Code::BadFrame, "too long, refused before its body arrives");
        let mut fr = Frames::new();
        fr.push(&[0, 0, 0, 2, 0xff, 0xfe]);
        assert_eq!(fr.next_frame().unwrap().unwrap_err(), Fault::new(Code::BadFrame, "the body is not UTF-8"));
        let mut fr = Frames::new();
        fr.push(&(MAX_FRAME as u32).to_be_bytes());
        assert_eq!(fr.next_frame(), None, "exactly 1 MiB is allowed: waits for the body");
    }

    #[test]
    fn read_frame_stops_at_its_frame() {
        let mut bytes = encode("{\"a\":1}");
        bytes.extend(encode("{\"b\":2}"));
        let mut r = io::Cursor::new(bytes);
        assert_eq!(read_frame(&mut r).unwrap(), Some(Ok("{\"a\":1}".to_string())));
        assert_eq!(read_frame(&mut r).unwrap(), Some(Ok("{\"b\":2}".to_string())), "the second frame was left for the next read");
        assert_eq!(read_frame(&mut r).unwrap(), None, "a clean close");
        let mut cut = io::Cursor::new(encode("{\"a\":1}")[..5].to_vec());
        assert_eq!(read_frame(&mut cut).unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
    }

    fn fault(body: &str) -> (Option<u64>, Code) {
        let (id, f) = parse_request(body).expect_err(body);
        (id, f.code)
    }

    #[test]
    fn requests_that_pass() {
        let r = parse_request(&request(7, "status")).unwrap();
        assert_eq!((r.id, r.cmd.as_str(), r.args.len()), (7, "status", 0));
        assert_eq!(parse_request(r#"{"v":1,"id":0,"cmd":"ping"}"#).unwrap().cmd, "ping", "args may be absent");
        assert_eq!(request(3, "version"), r#"{"v":1,"id":3,"cmd":"version","args":{}}"#);
        let r = parse_request(&request_with(4, "restore", vec![("file".into(), Value::from("/var/backups/phai/x.tar")), ("check".into(), Value::Bool(true))])).unwrap();
        assert_eq!((r.cmd.as_str(), r.args.len()), ("restore", 2));
        assert!(parse_request(r#"{"v":1,"id":1,"cmd":"backup"}"#).is_ok(), "backup's to is optional");
    }

    /// Every error code of docs/ipc.md section 4 that a request can earn.
    #[test]
    fn requests_that_fail() {
        assert_eq!(fault("not json"), (None, Code::BadJson));
        assert_eq!(fault("[1,2]"), (None, Code::BadJson));
        assert_eq!(fault(r#"{"v":2,"id":1,"cmd":"ping"}"#), (Some(1), Code::BadRequest));
        assert_eq!(fault(r#"{"id":1,"cmd":"ping"}"#), (Some(1), Code::BadRequest), "v missing");
        assert_eq!(fault(r#"{"v":1,"cmd":"ping"}"#), (None, Code::BadRequest), "id missing");
        assert_eq!(fault(r#"{"v":1,"id":-1,"cmd":"ping"}"#), (None, Code::BadRequest), "id not a whole number from 0");
        assert_eq!(fault(r#"{"v":1,"id":1.5,"cmd":"ping"}"#), (None, Code::BadRequest));
        assert_eq!(fault(r#"{"v":1,"id":1,"cmd":5}"#), (Some(1), Code::BadRequest));
        assert_eq!(fault(r#"{"v":1,"id":1,"cmd":"ping","colour":"red"}"#), (Some(1), Code::BadRequest), "a field not in the spec");
        assert_eq!(fault(r#"{"v":1,"id":4,"cmd":"reboot"}"#), (Some(4), Code::UnknownCommand));
        assert_eq!(fault(r#"{"v":1,"id":4,"cmd":"STATUS"}"#), (Some(4), Code::UnknownCommand), "names are exact");
        assert_eq!(fault(r#"{"v":1,"id":5,"cmd":"status","args":[]}"#), (Some(5), Code::BadArgs));
        assert_eq!(fault(r#"{"v":1,"id":5,"cmd":"status","args":{"all":true}}"#), (Some(5), Code::BadArgs));
        assert_eq!(fault(r#"{"v":1,"id":5,"cmd":"backup","args":{"to":1}}"#), (Some(5), Code::BadArgs));
        assert_eq!(fault(r#"{"v":1,"id":5,"cmd":"backup","args":{"file":"x"}}"#), (Some(5), Code::BadArgs));
        assert_eq!(fault(r#"{"v":1,"id":5,"cmd":"restore","args":{}}"#), (Some(5), Code::BadArgs));
        assert_eq!(fault(r#"{"v":1,"id":5,"cmd":"restore","args":{"file":"x","check":"yes"}}"#), (Some(5), Code::BadArgs));
    }

    #[test]
    fn replies_read_back() {
        let ok = reply_ok(Some(7), Value::object([("phaid", Value::from("0.1.0"))]));
        assert_eq!(ok, r#"{"v":1,"id":7,"ok":true,"data":{"phaid":"0.1.0"}}"#);
        let r = parse_reply(&ok).unwrap();
        assert_eq!(r.id, Some(7));
        assert_eq!(r.result.unwrap().get("phaid").and_then(Value::as_str), Some("0.1.0"));
        let f = Fault::new(Code::UnknownCommand, "no command \"reboot\"");
        let err = reply_err(None, &f);
        assert_eq!(err, r#"{"v":1,"id":null,"ok":false,"error":{"code":"unknown-command","message":"no command \"reboot\""}}"#);
        assert_eq!(parse_reply(&err).unwrap(), Reply { id: None, result: Err(f) });
        assert_eq!(parse_reply(r#"{"v":1,"id":1}"#).unwrap_err().code, Code::BadRequest);
        for c in [Code::BadFrame, Code::BadJson, Code::BadRequest, Code::UnknownCommand, Code::BadArgs, Code::Failed] {
            assert_eq!(Code::parse(c.as_str()), Some(c));
        }
    }

    /// A stream standing in for the socket: what is written is kept, what is read was set before.
    struct Pipe {
        to_read: io::Cursor<Vec<u8>>,
        written: Vec<u8>,
    }

    impl Read for Pipe {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.to_read.read(buf)
        }
    }

    impl Write for Pipe {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn an_exchange() {
        let mut p = Pipe { to_read: io::Cursor::new(encode(&reply_ok(Some(1), Value::object([("x", Value::from(1u64))])))), written: vec![] };
        let v = exchange(&mut p, 1, "ping").unwrap();
        assert_eq!(v.get("x").and_then(Value::as_u64), Some(1));
        assert_eq!(p.written, encode(&request(1, "ping")));
        let mut wrong_id = Pipe { to_read: io::Cursor::new(encode(&reply_ok(Some(2), Value::Null))), written: vec![] };
        assert!(matches!(exchange(&mut wrong_id, 1, "ping"), Err(CallError::Fault(f)) if f.code == Code::BadRequest));
        let mut refused = Pipe { to_read: io::Cursor::new(encode(&reply_err(Some(1), &Fault::new(Code::UnknownCommand, "no")))), written: vec![] };
        assert!(matches!(exchange(&mut refused, 1, "ping"), Err(CallError::Fault(f)) if f.code == Code::UnknownCommand));
        let mut closed = Pipe { to_read: io::Cursor::new(vec![]), written: vec![] };
        assert!(matches!(exchange(&mut closed, 1, "ping"), Err(CallError::Io(_))));
    }
}
