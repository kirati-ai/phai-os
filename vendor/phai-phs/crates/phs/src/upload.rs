//! Files sent with a form: `multipart/form-data` (RFC 7578, its parts as RFC 2046 5.1 frames them).
//!
//! The text fields join the form (`req.form`, `FromForm`, the CSRF field), the files are written to
//! disk, each under a random name in the site's uploads folder, and given to the page as
//! [`Upload`]s. A file the page does not keep ([`Upload::save_to`]) is deleted when the request ends,
//! so nothing piles up. The server reads the body as it comes ([`parse_stream`]): a piece at a time
//! from the connection, each file's bytes straight into its file, so a thread holds about 64 KiB
//! whatever the file's size (`--max-upload` for the whole body, `--max-body` for the text fields).
//!
//! What a sender may try, and what it gets: a name with a path (`../../etc/passwd`, `C:\x`) keeps
//! only its last part; control characters, `/` `\` `:` and leading dots go; a name past 255 bytes is
//! cut at a character; more than [`MAX_PARTS`] parts, a part head past 8 KiB, a missing or wrong
//! boundary, a body cut short: the form is refused (an empty form; the page sees no fields), and
//! every file it wrote is deleted. Past a limit: 413. A forged form keeps no file ([`Gate`]).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub const MAX_PARTS: usize = 1000;
const MAX_PART_HEAD: usize = 8 * 1024;

/// A file sent with a form, already on disk.
#[derive(Debug)]
pub struct Upload {
    /// The form field it came in (`<input type="file" name="...">`).
    pub field: String,
    /// The name it had on the sender's machine, made safe to show and to save under.
    pub filename: String,
    /// What the sender said it is (not to be trusted: check the bytes if it matters).
    pub content_type: String,
    pub size: u64,
    path: PathBuf,
    kept: bool,
}

impl Upload {
    /// Where it is now (deleted at the end of the request unless kept).
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Moves it to `to` (a folder is made if needed) and keeps it.
    pub fn save_to(&mut self, to: impl AsRef<Path>) -> std::io::Result<()> {
        let to = to.as_ref();
        if let Some(dir) = to.parent() {
            fs::create_dir_all(dir)?;
        }
        if fs::rename(&self.path, to).is_err() {
            // another disk: copy, then delete
            fs::copy(&self.path, to)?;
            let _ = fs::remove_file(&self.path);
        }
        self.path = to.to_path_buf();
        self.kept = true;
        Ok(())
    }

    pub fn bytes(&self) -> std::io::Result<Vec<u8>> {
        fs::read(&self.path)
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if !self.kept {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The folder uploads wait in: `$PHS_DATA/.uploads`, or, without it, one of this process's own in
/// the system's temporary folder under a random name: a shared `/tmp/phs-uploads` could be made
/// first by another user of the machine (theirs, or a link to elsewhere), and uploads would stop or
/// go there (the audit of 2026-12-12). `private_dir` refuses a link and leaves it 0700.
pub fn folder() -> PathBuf {
    static OWN: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    match std::env::var_os("PHS_DATA") {
        Some(d) => PathBuf::from(d).join(".uploads"),
        None => OWN.get_or_init(|| std::env::temp_dir().join(format!("phs-uploads-{}-{}", std::process::id(), &crate::secure::token()[..16]))).clone(),
    }
}

/// Deletes the files in [`folder`] older than `age`: each upload's file is deleted when its
/// request ends, but not when the process is killed in the middle (Fable's review F-12). Only plain
/// files, by their own age, so a newer version of the site, sharing the folder while the old one
/// finishes, keeps the ones it is writing.
pub fn sweep_left(age: std::time::Duration) {
    let Ok(rd) = fs::read_dir(folder()) else { return };
    let now = std::time::SystemTime::now();
    for e in rd.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let old = m.modified().ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|d| d > age);
        if m.is_file() && old {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// The boundary of a `multipart/form-data` body, from its Content-Type.
pub fn boundary(content_type: &str) -> Option<String> {
    let mut parts = content_type.split(';');
    if !parts.next()?.trim().eq_ignore_ascii_case("multipart/form-data") {
        return None;
    }
    for p in parts {
        let (k, v) = p.split_once('=')?;
        if k.trim().eq_ignore_ascii_case("boundary") {
            let b = v.trim().trim_matches('"');
            // RFC 2046 5.1.1: 1 to 70 characters
            if !b.is_empty() && b.len() <= 70 {
                return Some(b.to_string());
            }
        }
    }
    None
}

/// A sender's file name made safe: its last part, no control characters, no `/ \ :`, no leading
/// dots, at most 255 bytes; `file` when nothing is left.
pub fn safe_filename(raw: &str) -> String {
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let mut s: String = last.chars().filter(|c| !c.is_control() && !matches!(c, ':' | '/' | '\\' | '<' | '>' | '"' | '|' | '?' | '*')).collect();
    s = s.trim().trim_start_matches('.').to_string();
    while s.len() > 255 {
        s.pop();
    }
    if s.is_empty() {
        "file".into()
    } else {
        s
    }
}

/// Where `needle` first begins in `hay` from `from`: its first byte looked for, then the rest.
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    let last = hay.len() - needle.len();
    let mut i = from;
    while i <= last {
        i += hay[i..=last].iter().position(|&b| b == needle[0])?;
        if &hay[i..i + needle.len()] == needle {
            return Some(i);
        }
        i += 1;
    }
    None
}


/// A parameter of Content-Disposition: `name="x"`, with `\"` inside quotes.
fn param(head: &str, key: &str) -> Option<String> {
    let lower = head.to_ascii_lowercase();
    let mut at = 0;
    while let Some(i) = lower[at..].find(key) {
        let i = at + i;
        let before = lower[..i].chars().last();
        let rest = &head[i + key.len()..];
        if matches!(before, Some(';') | Some(' ') | Some('\t')) && rest.trim_start().starts_with('=') {
            let v = rest.trim_start()[1..].trim_start();
            if let Some(q) = v.strip_prefix('"') {
                let mut out = String::new();
                let mut chars = q.chars();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => out.extend(chars.next()),
                        '"' => return Some(out),
                        c => out.push(c),
                    }
                }
                return None;
            }
            return Some(v.split(';').next().unwrap_or("").trim().to_string());
        }
        at = i + key.len();
    }
    None
}


/// A form's text fields and its files.
pub type Form = (Vec<(String, String)>, Vec<Upload>);

/// What a `multipart/form-data` body may hold. Its text fields are kept in memory, so they have
/// their own limits; its files go to disk as they come, held only by `total`.
#[derive(Debug, Clone, Copy)]
pub struct Caps {
    /// The whole body, files and all (`--max-upload`).
    pub total: u64,
    /// One text field (its name too).
    pub field: usize,
    /// All text fields together (their names too).
    pub fields: usize,
}

impl Caps {
    /// No limit: for a body already in memory, which had its own.
    pub const NONE: Caps = Caps { total: u64::MAX, field: usize::MAX, fields: usize::MAX };
}

/// Why a body read as it came was refused.
#[derive(Debug)]
pub enum StreamError {
    /// Past a limit of [`Caps`]: 413.
    TooLarge,
    /// Not a form by the rules above, or it ended (where its framing said) before its close.
    Malformed,
    /// Reading failed: the sender went away, a time limit.
    Io(std::io::Error),
    /// Writing a file failed (the uploads folder unusable, a full disk): 500.
    Disk(std::io::Error),
}

/// Whether a form's files may stay, by the visitor's CSRF token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Gate {
    /// No token needed (a route open to others), or the `X-CSRF-Token` field was right.
    Open,
    /// The files wait, each in its own temporary file, for a `_csrf` field holding this token; the
    /// first `_csrf` decides (as [`crate::secure::check_csrf`] reads it). None by the close: they go.
    Token(String),
    /// No token can be right (none in the cookie, a wrong `X-CSRF-Token`, a wrong first `_csrf`):
    /// file bytes are read off and never written.
    Shut,
}

impl Gate {
    /// The gate of a request that changes something: `token` the visitor's (its cookie), `header`
    /// its `X-CSRF-Token`, which [`crate::secure::check_csrf`] believes before any field.
    pub fn new(token: Option<&str>, header: Option<&str>) -> Gate {
        match (token, header) {
            (None, _) => Gate::Shut,
            (Some(t), Some(h)) if crate::secure::same(h.trim(), t) => Gate::Open,
            (Some(_), Some(_)) => Gate::Shut,
            (Some(t), None) => Gate::Token(t.to_string()),
        }
    }
}

/// What a body is read in.
const PIECE: usize = 64 * 1024;

#[cfg(test)]
thread_local! {
    /// The most bytes a [`Feed`] held at once on this thread (the tests read it).
    static PEAK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A body as it comes, a piece at a time: what is in hand is at most a piece and what may still
/// be the start of a delimiter (or a part's head, at most [`MAX_PART_HEAD`]).
struct Feed<'a, R: std::io::Read> {
    r: &'a mut R,
    buf: Vec<u8>,
    piece: Box<[u8]>,
    read: u64,
    max: u64,
    eof: bool,
}

impl<R: std::io::Read> Feed<'_, R> {
    /// One more piece; `false` at the end of the body.
    fn more(&mut self) -> Result<bool, StreamError> {
        if self.eof {
            return Ok(false);
        }
        let n = loop {
            match self.r.read(&mut self.piece) {
                Ok(n) => break n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(StreamError::Io(e)),
            }
        };
        if n == 0 {
            self.eof = true;
            return Ok(false);
        }
        self.read += n as u64;
        if self.read > self.max {
            return Err(StreamError::TooLarge);
        }
        self.buf.extend_from_slice(&self.piece[..n]);
        #[cfg(test)]
        PEAK.with(|p| p.set(p.get().max(self.buf.len())));
        Ok(true)
    }

    /// At least `n` bytes in hand; the body ending first breaks the form.
    fn want(&mut self, n: usize) -> Result<(), StreamError> {
        while self.buf.len() < n {
            if !self.more()? {
                return Err(StreamError::Malformed);
            }
        }
        Ok(())
    }

    /// Gives `sink` the bytes before `delim` (`CRLF--boundary`), a piece at a time, and drops the
    /// CRLF: the boundary is then at the start. Between pieces only the bytes that may still begin
    /// `delim` are kept back, so each byte is looked at twice at most, never once a piece.
    fn until(&mut self, delim: &[u8], mut sink: impl FnMut(&[u8]) -> Result<(), StreamError>) -> Result<(), StreamError> {
        loop {
            if let Some(e) = find(&self.buf, delim, 0) {
                sink(&self.buf[..e])?;
                self.buf.drain(..e + 2);
                return Ok(());
            }
            let safe = self.buf.len().saturating_sub(delim.len() - 1);
            if safe > 0 {
                sink(&self.buf[..safe])?;
                self.buf.drain(..safe);
            }
            if !self.more()? {
                return Err(StreamError::Malformed);
            }
        }
    }
}

/// A new file in `dir` for a part, deleted when its [`Upload`] goes unless kept. The file comes
/// first so it is closed before the upload deletes it.
fn new_upload(dir: &Path, field: &str, filename: &str, content_type: &str) -> Result<(fs::File, Upload), StreamError> {
    crate::secure::private_dir(dir).map_err(StreamError::Disk)?;
    let path = dir.join(crate::secure::token());
    let f = crate::secure::private_file(&path).map_err(StreamError::Disk)?;
    Ok((f, Upload { field: field.to_string(), filename: filename.to_string(), content_type: content_type.to_string(), size: 0, path, kept: false }))
}

/// Reads a whole `multipart/form-data` body in memory: its text fields, and its files written
/// into `dir`. `None` when the body is not one, or breaks a rule above.
pub fn parse(body: &[u8], boundary: &str, dir: &Path) -> Option<Form> {
    parse_stream(&mut &body[..], boundary, dir, Gate::Open, &Caps::NONE).ok()
}

/// [`parse`] with `gate` (the visitor's CSRF token): the files stay only when a `_csrf` field
/// holding it comes (before them or after; see [`Gate::Token`]).
pub fn parse_gated(body: &[u8], boundary: &str, dir: &Path, gate: Option<&str>) -> Option<Form> {
    let gate = gate.map_or(Gate::Open, |t| Gate::Token(t.to_string()));
    parse_stream(&mut &body[..], boundary, dir, gate, &Caps::NONE).ok()
}

/// Reads a `multipart/form-data` body from `r` as it comes, to its end: the text fields into
/// memory (within `caps`), each file into its own file in `dir` a piece at a time, so a file of
/// any size (within `caps.total`) costs no more memory than a small one. `r` must end where the
/// body ends (its framing: `Content-Length`, chunks, FCGI_STDIN). On any error every file written
/// is deleted (each is an [`Upload`], which a panic drops too).
pub fn parse_stream<R: std::io::Read>(r: &mut R, boundary: &str, dir: &Path, mut gate: Gate, caps: &Caps) -> Result<Form, StreamError> {
    let delim = format!("--{boundary}").into_bytes();
    let next = [b"\r\n".as_slice(), &delim].concat();
    let mut f = Feed { r, buf: Vec::new(), piece: vec![0u8; PIECE].into_boxed_slice(), read: 0, max: caps.total, eof: false };
    let mut fields = Vec::new();
    let mut fields_len = 0usize;
    let mut files: Vec<Upload> = Vec::new();
    let mut token_seen = false;
    // the first delimiter: at the start, or after a preamble's line break (the preamble is dropped)
    f.want(delim.len())?;
    if !f.buf.starts_with(&delim) {
        f.until(&next, |_| Ok(()))?;
    }
    for _ in 0..=MAX_PARTS {
        f.want(delim.len() + 2)?;
        f.buf.drain(..delim.len());
        if f.buf.starts_with(b"--") {
            // the close delimiter; the epilogue is read off, so the body is read to its end
            f.buf.clear();
            while f.more()? {
                f.buf.clear();
            }
            if matches!(gate, Gate::Token(_)) {
                files.clear(); // no token came: its files go
            }
            return Ok((fields, files));
        }
        // transport padding, then CRLF
        let mut pad = 0;
        loop {
            f.want(pad + 1)?;
            if !matches!(f.buf[pad], b' ' | b'\t') {
                break;
            }
            pad += 1;
            if pad > MAX_PART_HEAD {
                return Err(StreamError::Malformed);
            }
        }
        f.want(pad + 2)?;
        if &f.buf[pad..pad + 2] != b"\r\n" {
            return Err(StreamError::Malformed);
        }
        f.buf.drain(..pad + 2);
        // the part's head: looked for only in what came since the last look
        let mut from = 0;
        let head_end = loop {
            if let Some(e) = find(&f.buf, b"\r\n\r\n", from) {
                break e;
            }
            if f.buf.len() > MAX_PART_HEAD + 4 {
                return Err(StreamError::Malformed);
            }
            from = f.buf.len().saturating_sub(3);
            if !f.more()? {
                return Err(StreamError::Malformed);
            }
        };
        if head_end > MAX_PART_HEAD {
            return Err(StreamError::Malformed);
        }
        let head = String::from_utf8_lossy(&f.buf[..head_end]).into_owned();
        f.buf.drain(..head_end + 4);

        let mut disposition = None;
        let mut content_type = "application/octet-stream".to_string();
        for line in head.split("\r\n") {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case("content-disposition") {
                    disposition = Some(v.trim().to_string());
                } else if k.trim().eq_ignore_ascii_case("content-type") {
                    content_type = v.trim().chars().filter(|c| !c.is_control()).collect();
                }
            }
        }
        let d = disposition.ok_or(StreamError::Malformed)?;
        if !d.to_ascii_lowercase().starts_with("form-data") {
            return Err(StreamError::Malformed);
        }
        let name = param(&d, "name").ok_or(StreamError::Malformed)?;
        match param(&d, "filename") {
            None => {
                let room = caps.field.min(caps.fields.saturating_sub(fields_len)).saturating_sub(name.len());
                let mut v = Vec::new();
                f.until(&next, |b| {
                    if v.len() + b.len() > room {
                        return Err(StreamError::TooLarge);
                    }
                    v.extend_from_slice(b);
                    Ok(())
                })?;
                fields_len += name.len() + v.len();
                let value = String::from_utf8_lossy(&v).into_owned();
                if name == crate::secure::CSRF_FIELD && !token_seen {
                    token_seen = true;
                    if let Gate::Token(t) = &gate {
                        if crate::secure::same(value.trim(), t) {
                            gate = Gate::Open;
                        } else {
                            gate = Gate::Shut;
                            files.clear();
                        }
                    }
                }
                fields.push((name, value));
            }
            Some(raw) => {
                let write = gate != Gate::Shut;
                let filename = safe_filename(&raw);
                let mut up: Option<(fs::File, Upload)> = None;
                let mut size = 0u64;
                f.until(&next, |b| {
                    size += b.len() as u64;
                    if !write || b.is_empty() {
                        return Ok(());
                    }
                    if up.is_none() {
                        up = Some(new_upload(dir, &name, &filename, &content_type)?);
                    }
                    let (file, u) = up.as_mut().unwrap();
                    file.write_all(b).map_err(StreamError::Disk)?;
                    u.size += b.len() as u64;
                    Ok(())
                })?;
                // an empty file input sends a part with no name and no bytes: nothing was chosen
                if !write || (raw.is_empty() && size == 0) {
                    continue;
                }
                let (file, u) = match up {
                    Some(x) => x,
                    None => new_upload(dir, &name, &filename, &content_type)?,
                };
                drop(file);
                files.push(u);
            }
        }
    }
    Err(StreamError::Malformed) // more than MAX_PARTS parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gate_keeps_no_file_without_the_token() {
        let d = dir("gate");
        let t = crate::secure::token();
        let file = ("Content-Disposition: form-data; name=\"f\"; filename=\"x.txt\"", b"hi".as_slice());
        let tok = format!("Content-Disposition: form-data; name=\"_csrf\"");
        // the token first, or after the file (which waited in its temporary file): kept
        for good in [body(&[(&tok, t.as_bytes()), file]), body(&[file, (&tok, t.as_bytes())])] {
            let (_, files) = parse_gated(&good, "XyZ", &d, Some(&t)).unwrap();
            assert_eq!(files.len(), 1);
        }
        assert_eq!(fs::read_dir(&d).map(|r| r.count()).unwrap_or(0), 0, "gone with the request");
        // a wrong token (before the file or after), a second _csrf that is right, or none: no file
        let wrong = (tok.as_str(), b"0000".as_slice());
        for b in [body(&[wrong, file]), body(&[file, wrong]), body(&[wrong, (&tok, t.as_bytes()), file]), body(&[file])] {
            let (fields, files) = parse_gated(&b, "XyZ", &d, Some(&t)).unwrap();
            assert!(files.is_empty(), "{fields:?}");
            assert_eq!(fs::read_dir(&d).map(|r| r.count()).unwrap_or(0), 0, "no file left");
        }
        // X-CSRF-Token: right opens the gate, wrong shuts it whatever the fields say
        assert_eq!(Gate::new(Some(&t), Some(&t)), Gate::Open);
        assert_eq!(Gate::new(Some(&t), Some("0000")), Gate::Shut);
        assert_eq!(Gate::new(None, Some(&t)), Gate::Shut);
        let shut = parse_stream(&mut &body(&[(&tok, t.as_bytes()), file])[..], "XyZ", &d, Gate::Shut, &Caps::NONE).unwrap();
        assert!(shut.1.is_empty());
        // fields alone still parse (the token check comes after)
        assert!(parse_gated(&body(&[(&tok, b"x".as_slice())]), "XyZ", &d, Some(&t)).is_some());
        let _ = fs::remove_dir_all(&d);
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("phs-up-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    fn body(parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut b = Vec::new();
        for (head, data) in parts {
            b.extend_from_slice(b"--XyZ\r\n");
            b.extend_from_slice(head.as_bytes());
            b.extend_from_slice(b"\r\n\r\n");
            b.extend_from_slice(data);
            b.extend_from_slice(b"\r\n");
        }
        b.extend_from_slice(b"--XyZ--\r\n");
        b
    }

    #[test]
    fn the_temporary_folder_is_this_process_s_own() {
        if std::env::var_os("PHS_DATA").is_some() {
            return;
        }
        let f = folder();
        assert_eq!(f, folder(), "the same for the whole run");
        let name = f.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with(&format!("phs-uploads-{}-", std::process::id())) && name.len() > 30, "{name}");
    }

    #[test]
    fn fields_and_files() {
        assert_eq!(boundary("multipart/form-data; boundary=\"XyZ\"").as_deref(), Some("XyZ"));
        assert_eq!(boundary("application/x-www-form-urlencoded"), None);
        let d = dir("ok");
        let png = [0x89u8, b'P', b'N', b'G', 0, 1, 2, b'\r', b'\n', b'-', b'-'];
        let b = body(&[
            ("Content-Disposition: form-data; name=\"_csrf\"", b"abc"),
            ("Content-Disposition: form-data; name=\"note\"", "ไผ่\r\nสองบรรทัด".as_bytes()),
            ("Content-Disposition: form-data; name=\"pic\"; filename=\"../../รูป ไผ่.png\"\r\nContent-Type: image/png", &png),
            ("Content-Disposition: form-data; name=\"empty\"; filename=\"\"\r\nContent-Type: application/octet-stream", b""),
        ]);
        let (fields, mut files) = parse(&b, "XyZ", &d).unwrap();
        assert_eq!(fields, vec![("_csrf".into(), "abc".into()), ("note".into(), "ไผ่\r\nสองบรรทัด".into())]);
        assert_eq!(files.len(), 1);
        assert_eq!((files[0].field.as_str(), files[0].filename.as_str(), files[0].content_type.as_str(), files[0].size), ("pic", "รูป ไผ่.png", "image/png", png.len() as u64));
        assert_eq!(files[0].bytes().unwrap(), png);
        let temp = files[0].path().to_path_buf();
        assert!(temp.starts_with(&d));
        // kept: moved; the rest: gone with the request
        let keep = d.join("kept/a.png");
        files[0].save_to(&keep).unwrap();
        drop(files);
        assert!(keep.exists() && !temp.exists());
        let (_, files) = parse(&body(&[("Content-Disposition: form-data; name=\"f\"; filename=\"x.txt\"", b"hi")]), "XyZ", &d).unwrap();
        let p = files[0].path().to_path_buf();
        assert!(p.exists());
        drop(files);
        assert!(!p.exists(), "not kept: deleted at the end of the request");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn what_a_sender_may_try() {
        for (raw, safe) in [("../../etc/passwd", "passwd"), ("C:\\Users\\x\\a.doc", "a.doc"), (".htaccess", "htaccess"), ("a\u{0}b\nc.txt", "abc.txt"), ("..", "file"), ("", "file"), ("x:y*z?.txt", "xyz.txt")] {
            assert_eq!(safe_filename(raw), safe, "{raw:?}");
        }
        assert!(safe_filename(&"ไ".repeat(200)).len() <= 255);
        let d = dir("bad");
        let good = body(&[("Content-Disposition: form-data; name=\"a\"", b"1")]);
        assert!(parse(&good, "XyZ", &d).is_some());
        assert!(parse(&good[..good.len() - 12], "XyZ", &d).is_none(), "cut short");
        assert!(parse(&good, "Other", &d).is_none(), "wrong boundary");
        assert!(parse(&body(&[("Content-Type: text/plain", b"1")]), "XyZ", &d).is_none(), "no disposition");
        assert!(parse(&body(&[(&format!("Content-Disposition: form-data; name=\"a\"\r\nX: {}", "y".repeat(9000)), b"1")]), "XyZ", &d).is_none(), "head too long");
        let many: Vec<(&str, &[u8])> = (0..MAX_PARTS + 1).map(|_| ("Content-Disposition: form-data; name=\"a\"", b"1".as_slice())).collect();
        assert!(parse(&body(&many), "XyZ", &d).is_none(), "too many parts");
        // a file part that breaks after its file was written leaves no file behind
        let mut half = body(&[("Content-Disposition: form-data; name=\"f\"; filename=\"a\"", b"data")]);
        half.extend_from_slice(b"garbage");
        let before = fs::read_dir(&d).map(|r| r.count()).unwrap_or(0);
        let mut broken = body(&[("Content-Disposition: form-data; name=\"f\"; filename=\"a\"", b"data"), ("Content-Type: x", b"")]);
        broken.truncate(broken.len() - 9);
        assert!(parse(&broken, "XyZ", &d).is_none());
        assert_eq!(fs::read_dir(&d).map(|r| r.count()).unwrap_or(0), before, "files of a refused form are deleted");
        let _ = fs::remove_dir_all(&d);
    }

    /// A body given `n` bytes at a time (or as the sizes in `sizes` say, round and round).
    struct Dribble<'a> {
        b: &'a [u8],
        sizes: Vec<usize>,
        i: usize,
    }

    impl std::io::Read for Dribble<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.sizes[self.i % self.sizes.len()].min(buf.len()).min(self.b.len());
            self.i += 1;
            buf[..n].copy_from_slice(&self.b[..n]);
            self.b = &self.b[n..];
            Ok(n)
        }
    }

    fn count(d: &Path) -> usize {
        fs::read_dir(d).map(|r| r.count()).unwrap_or(0)
    }

    #[test]
    fn a_boundary_split_anywhere_and_its_look_alikes_in_the_data() {
        let d = dir("split");
        // what looks like the boundary but is not one: no CRLF before it, half a CRLF, one letter off
        let data = b"--XyZ at the start\r\n--XyY\r\n-XyZ\n--XyZ\r--XyZ\r\n--Xy\r\n\r\n--x".to_vec();
        let b = body(&[
            ("Content-Disposition: form-data; name=\"a\"", b"\r\n--XyQ"),
            ("Content-Disposition: form-data; name=\"f\"; filename=\"x.bin\"", &data),
            ("Content-Disposition: form-data; name=\"z\"", b""),
        ]);
        // every size of read, so the delimiter (and each head) falls across every piece's edge
        for n in 1..=b.len() {
            let mut r = Dribble { b: &b, sizes: vec![n], i: 0 };
            let (fields, files) = parse_stream(&mut r, "XyZ", &d, Gate::Open, &Caps::NONE).unwrap_or_else(|e| panic!("reads of {n}: {e:?}"));
            assert_eq!(fields, vec![("a".to_string(), "\r\n--XyQ".to_string()), ("z".to_string(), String::new())], "reads of {n}");
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].bytes().unwrap(), data, "reads of {n}");
        }
        // uneven reads too
        let mut r = Dribble { b: &b, sizes: vec![1, 7, 2, 13, 3], i: 0 };
        assert_eq!(parse_stream(&mut r, "XyZ", &d, Gate::Open, &Caps::NONE).unwrap().1[0].size, data.len() as u64);
        assert_eq!(count(&d), 0);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn a_large_file_costs_no_more_memory_than_a_small_one() {
        let d = dir("large");
        let data: Vec<u8> = (0..20u32 << 20).map(|i| (i % 251) as u8).collect();
        let b = body(&[("Content-Disposition: form-data; name=\"_csrf\"", b"t"), ("Content-Disposition: form-data; name=\"f\"; filename=\"big\"", &data)]);
        PEAK.with(|p| p.set(0));
        let mut r = Dribble { b: &b, sizes: vec![PIECE, 1500, 9000], i: 0 };
        let caps = Caps { total: 64 << 20, field: 1 << 20, fields: 1 << 20 };
        let (_, files) = parse_stream(&mut r, "XyZ", &d, Gate::Open, &caps).unwrap();
        assert_eq!(files[0].size, data.len() as u64);
        assert!(files[0].bytes().unwrap() == data);
        let peak = PEAK.with(|p| p.get());
        assert!(peak <= PIECE + 16, "at most a piece and a delimiter in hand: {peak}");
        drop(files);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn limits_and_a_sender_that_stops() {
        let d = dir("limits");
        let file = vec![b'x'; 300_000];
        let b = body(&[("Content-Disposition: form-data; name=\"note\"", b"hello"), ("Content-Disposition: form-data; name=\"f\"; filename=\"a\"", &file)]);
        let caps = |total: u64, field: usize, fields: usize| Caps { total, field, fields };
        // the whole body over: 413, the half-written file gone
        assert!(matches!(parse_stream(&mut &b[..], "XyZ", &d, Gate::Open, &caps(200_000, 1000, 1000)), Err(StreamError::TooLarge)));
        assert_eq!(count(&d), 0, "no file remains");
        // a text field over its own limit, or over all fields' together
        assert!(matches!(parse_stream(&mut &b[..], "XyZ", &d, Gate::Open, &caps(1 << 20, 6, 1000)), Err(StreamError::TooLarge)));
        assert!(matches!(parse_stream(&mut &b[..], "XyZ", &d, Gate::Open, &caps(1 << 20, 1000, 6)), Err(StreamError::TooLarge)));
        assert!(parse_stream(&mut &b[..], "XyZ", &d, Gate::Open, &caps(b.len() as u64, 9, 9)).is_ok(), "just within");
        // the sender stops in the middle of the file: the body ends (Malformed) or reading fails (Io)
        let half = &b[..b.len() / 2];
        assert!(matches!(parse_stream(&mut &half[..], "XyZ", &d, Gate::Open, &Caps::NONE), Err(StreamError::Malformed)));
        struct Gone<'a>(&'a [u8]);
        impl std::io::Read for Gone<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() {
                    return Err(std::io::ErrorKind::ConnectionReset.into());
                }
                let n = buf.len().min(self.0.len()).min(4096);
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        assert!(matches!(parse_stream(&mut Gone(half), "XyZ", &d, Gate::Open, &Caps::NONE), Err(StreamError::Io(_))));
        assert_eq!(count(&d), 0, "no file remains");
        // a panic while the file is written (here: in the reader) leaves none either
        struct Boom<'a>(&'a [u8]);
        impl std::io::Read for Boom<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                assert!(!self.0.is_empty(), "boom");
                let n = buf.len().min(self.0.len()).min(4096);
                buf[..n].copy_from_slice(&self.0[..n]);
                self.0 = &self.0[n..];
                Ok(n)
            }
        }
        let caught = std::panic::catch_unwind(|| parse_stream(&mut Boom(half), "XyZ", &d, Gate::Open, &Caps::NONE).is_ok());
        assert!(caught.is_err());
        assert_eq!(count(&d), 0, "no file remains after a panic");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn an_unusable_folder_is_a_disk_error_and_leaves_nothing() {
        let d = dir("disk");
        fs::create_dir_all(&d).unwrap();
        let file = d.join("not-a-folder");
        fs::write(&file, b"x").unwrap();
        let b = body(&[("Content-Disposition: form-data; name=\"f\"; filename=\"a\"", b"data")]);
        assert!(matches!(parse_stream(&mut &b[..], "XyZ", &file, Gate::Open, &Caps::NONE), Err(StreamError::Disk(_))));
        assert!(matches!(parse_stream(&mut &b[..], "XyZ", &file.join("below"), Gate::Open, &Caps::NONE), Err(StreamError::Disk(_))));
        assert_eq!(count(&d), 1, "nothing but the file that was there");
        let _ = fs::remove_dir_all(&d);
    }
}
