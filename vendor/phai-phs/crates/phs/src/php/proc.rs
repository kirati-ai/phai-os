//! Programs run from a page (`proc_open`), the streams to and from them, and `ZipArchive`.
//!
//! A resource is an object of a class of its own (`Phs\Process`, `Phs\Stream`) that PHP code never
//! names: `is_resource` says true for it while it is open, `is_object` says false. What it holds
//! (the child, its pipes) is kept here by its object's id, and let go of when the next request
//! begins (a child still running then is stopped), as PHP frees a request's resources.
//!
//! `ZipArchive` writes ZIP files from PKWARE's APPNOTE.TXT (6.3.10): local headers, the central
//! directory and its end, names in UTF-8 (bit 11), entries deflated (RFC 1951, phai-gzip) unless
//! storing is smaller. It reads what it writes and what other programs write (stored or
//! deflated entries; not ZIP64, not encrypted), so an archive can be opened again and added to.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, Write};
use std::process::{Child, Command, Stdio};

use super::rt::{self, ClassInfo, Ctx, MethodInfo, R};
use super::{Array, Key, Value};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

fn warn(msg: &str) {
    eprintln!("PHP Warning: {msg}");
}

enum Res {
    Proc { child: Child, pipes: Vec<u64> },
    Read { r: BufReader<Box<dyn Read>>, eof: bool },
    Write(Box<dyn Write>),
    /// A network socket (net.rs): read through its buffer, written straight, TLS begun later.
    Sock { r: BufReader<Box<dyn Read>>, eof: bool, conn: super::net::Shared, host: String },
    /// A file `fopen` opened: read through its buffer, written where the reading stands (the
    /// buffer let go of first); closed (and its lock let go of) when the request ends.
    File { r: BufReader<std::fs::File>, eof: bool, read: bool, write: bool, uri: String, mode: String },
}

thread_local! {
    static RES: RefCell<HashMap<u64, Res>> = RefCell::new(HashMap::new());
    static ZIPS: RefCell<HashMap<u64, Zip>> = RefCell::new(HashMap::new());
}

/// A new request: what the last one left open is let go of (a child still running is stopped).
pub fn reset() {
    let all = RES.with(|r| std::mem::take(&mut *r.borrow_mut()));
    for (_, res) in all {
        if let Res::Proc { mut child, .. } = res {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    ZIPS.with(|z| z.borrow_mut().clear());
    STD.with(|s| *s.borrow_mut() = [None, None, None]);
}

fn id_of(v: &Value) -> Option<u64> {
    match v {
        Value::Obj(o) if o.class.name == "Phs\\Process" || o.class.name == "Phs\\Stream" => Some(o.id),
        _ => None,
    }
}

/// Whether `v` is a resource of ours (open or closed): `is_object` says false for it.
pub fn is_res_obj(v: &Value) -> bool {
    id_of(v).is_some()
}

thread_local! {
    /// STDIN, STDOUT, STDERR of this run, made when first named.
    static STD: RefCell<[Option<Value>; 3]> = const { RefCell::new([None, None, None]) };
}

/// The process's own stdout or stderr: what was echoed before goes out first, so the two come in
/// the order the script wrote them.
struct StdOut(u8);

impl Write for StdOut {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let pending = rt::take_output_bytes();
        let mut out = std::io::stdout().lock();
        out.write_all(&pending)?;
        if self.0 == 1 {
            out.write_all(b)?;
            out.flush()?;
        } else {
            out.flush()?;
            std::io::stderr().write_all(b)?;
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// `STDIN` (0), `STDOUT` (1), `STDERR` (2): streams of the process, as PHP's command line has.
pub fn std_stream(n: usize) -> Value {
    if let Some(v) = STD.with(|s| s.borrow()[n].clone()) {
        return v;
    }
    let v = match n {
        0 => make("Phs\\Stream", Res::Read { r: BufReader::new(Box::new(std::io::stdin())), eof: false }),
        _ => make("Phs\\Stream", Res::Write(Box::new(StdOut(n as u8)))),
    };
    STD.with(|s| s.borrow_mut()[n] = Some(v.clone()));
    v
}

/// A socket as a stream (net.rs's stream_socket_client).
pub fn socket(conn: super::net::Shared, host: String) -> Value {
    make("Phs\\Stream", Res::Sock { r: BufReader::new(Box::new(conn.clone())), eof: false, conn, host })
}

/// A socket stream's connection, its host, and whether bytes wait unread in its buffer.
pub fn socket_of(v: &Value) -> Option<(super::net::Shared, String, bool)> {
    let id = id_of(v)?;
    RES.with(|r| match r.borrow().get(&id) {
        Some(Res::Sock { r, conn, host, .. }) => Some((conn.clone(), host.clone(), !r.buffer().is_empty())),
        _ => None,
    })
}

fn make(class: &str, res: Res) -> Value {
    let o = rt::new(class, &mut []).unwrap_or_default();
    if let Value::Obj(x) = &o {
        let id = x.id;
        RES.with(|r| r.borrow_mut().insert(id, res));
    }
    o
}

/// `is_resource($v)`: an open stream or process.
pub fn is_resource(a: &[Value]) -> Value {
    Value::Bool(id_of(&arg(a, 0)).is_some_and(|id| RES.with(|r| r.borrow().contains_key(&id))))
}

/// `proc_open($command, $descriptors, &$pipes, $cwd = null, $env = null)`: the program started, or
/// false. An array command runs the program itself with those arguments (no shell); a string runs
/// through the system's shell (`/bin/sh -c`, `cmd.exe /s /c`). A descriptor not given is not
/// inherited from the server: the program reads nothing and what it writes there is dropped.
pub fn proc_open(a: &mut [Value]) -> R {
    let cmd = arg(a, 0);
    let mut c = match &cmd {
        Value::Array(parts) => {
            let words: Vec<String> = parts.values().map(|v| v.string().to_string()).collect();
            let Some(first) = words.first().filter(|w| !w.is_empty()) else {
                return Err(rt::error("ValueError", "proc_open(): Argument #1 ($command) must have at least one element"));
            };
            let mut c = Command::new(first);
            c.args(&words[1..]);
            c
        }
        v => {
            let s = v.string().to_string();
            #[cfg(windows)]
            let c = {
                use std::os::windows::process::CommandExt;
                let mut c = Command::new("cmd.exe");
                c.raw_arg(format!("/s /c \"{s}\""));
                c
            };
            #[cfg(not(windows))]
            let c = {
                let mut c = Command::new("/bin/sh");
                c.arg("-c").arg(s);
                c
            };
            c
        }
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // no console window flashes up beside the server
        c.creation_flags(0x0800_0000);
    }
    let cwd = arg(a, 3);
    if !cwd.is_null() {
        c.current_dir(super::file::path(&cwd));
    }
    if let Value::Array(env) = arg(a, 4) {
        c.env_clear();
        for (k, v) in env.iter() {
            c.env(Value::from(k.clone()).string().to_string(), v.string().to_string());
        }
    }
    // what each descriptor is: ('pipe', 'r'|'w') or ('file', path, mode)
    let spec = arg(a, 1);
    let mut kinds: HashMap<i64, (bool, Option<std::fs::File>)> = HashMap::new();
    if let Value::Array(d) = &spec {
        for (k, v) in d.iter() {
            let n = match k {
                Key::Int(n) => *n,
                Key::Str(s) => s.parse().unwrap_or(-1),
            };
            let Value::Array(x) = v else { continue };
            let what = x.get(&Key::Int(0)).map(|v| v.string().to_ascii_lowercase()).unwrap_or_default();
            let mode = x.get(&Key::Int(if what == "file" { 2 } else { 1 })).map(|v| v.string().to_string()).unwrap_or_default();
            match what.as_str() {
                "pipe" => {
                    kinds.insert(n, (true, None));
                }
                "file" => {
                    let p = super::file::path(&x.get(&Key::Int(1)).cloned().unwrap_or_default());
                    let f = if mode.starts_with('r') {
                        std::fs::File::open(&p)
                    } else {
                        std::fs::OpenOptions::new().create(true).write(true).append(mode.starts_with('a')).truncate(mode.starts_with('w')).open(&p)
                    };
                    match f {
                        Ok(f) => {
                            kinds.insert(n, (false, Some(f)));
                        }
                        Err(e) => {
                            warn(&format!("proc_open({}): Failed to open stream: {e}", p.display()));
                            return Ok(Value::Bool(false));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let io = |n: i64, kinds: &mut HashMap<i64, (bool, Option<std::fs::File>)>| match kinds.remove(&n) {
        Some((true, _)) => Stdio::piped(),
        Some((false, Some(f))) => Stdio::from(f),
        _ => Stdio::null(),
    };
    c.stdin(io(0, &mut kinds));
    c.stdout(io(1, &mut kinds));
    c.stderr(io(2, &mut kinds));
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            warn(&format!("proc_open(): Exec failed: {e}"));
            return Ok(Value::Bool(false));
        }
    };
    let mut pipes = Array::new();
    let mut ids = Vec::new();
    let mut put = |n: i64, s: Value, ids: &mut Vec<u64>| {
        if let Some(id) = id_of(&s) {
            ids.push(id);
        }
        pipes.set(Key::Int(n), s);
    };
    if let Some(w) = child.stdin.take() {
        put(0, make("Phs\\Stream", Res::Write(Box::new(w))), &mut ids);
    }
    if let Some(r) = child.stdout.take() {
        put(1, make("Phs\\Stream", Res::Read { r: BufReader::new(Box::new(r)), eof: false }), &mut ids);
    }
    if let Some(r) = child.stderr.take() {
        put(2, make("Phs\\Stream", Res::Read { r: BufReader::new(Box::new(r)), eof: false }), &mut ids);
    }
    if let Some(p) = a.get_mut(2) {
        *p = Value::from(pipes);
    }
    Ok(make("Phs\\Process", Res::Proc { child, pipes: ids }))
}

/// `getmypid()`: the process the page runs in.
pub fn getmypid(_: &[Value]) -> Value {
    Value::Int(i64::from(std::process::id()))
}

/// `proc_close($process)`: its pipes still open closed, the program waited for; its exit code
/// (-1 when it cannot be known).
pub fn proc_close(a: &[Value]) -> Value {
    let Some(id) = id_of(&arg(a, 0)) else { return Value::Int(-1) };
    let Some(Res::Proc { mut child, pipes }) = RES.with(|r| r.borrow_mut().remove(&id)) else { return Value::Int(-1) };
    RES.with(|r| {
        let mut r = r.borrow_mut();
        for p in pipes {
            r.remove(&p);
        }
    });
    match child.wait() {
        Ok(s) => Value::Int(s.code().map(i64::from).unwrap_or(-1)),
        Err(_) => Value::Int(-1),
    }
}

/// `fclose($stream)`.
pub fn fclose(a: &[Value]) -> Value {
    let Some(id) = id_of(&arg(a, 0)) else { return Value::Bool(false) };
    Value::Bool(RES.with(|r| {
        let mut r = r.borrow_mut();
        match r.get(&id) {
            Some(Res::Read { .. } | Res::Write(_) | Res::File { .. }) => r.remove(&id).is_some(),
            Some(Res::Sock { .. }) => {
                if let Some(Res::Sock { conn, .. }) = r.remove(&id) {
                    let mut c = conn.0.borrow_mut();
                    if let super::net::Conn::Tls(s) = &mut *c {
                        let _ = s.close();
                    }
                    *c = super::net::Conn::Gone;
                }
                true
            }
            _ => false,
        }
    }))
}

fn with_reader<T>(v: &Value, f: impl FnOnce(&mut dyn BufRead, &mut bool) -> T) -> Option<T> {
    let id = id_of(v)?;
    RES.with(|r| match r.borrow_mut().get_mut(&id) {
        Some(Res::Read { r, eof } | Res::Sock { r, eof, .. }) => Some(f(r, eof)),
        Some(Res::File { r, eof, read: true, .. }) => Some(f(r, eof)),
        _ => None,
    })
}

/// `stream_get_contents($stream, $length = null)`: what is left, or that many bytes.
pub fn stream_get_contents(a: &[Value]) -> Value {
    let len = arg(a, 1);
    let max = if len.is_null() || len.int() < 0 { None } else { Some(len.int() as u64) };
    with_reader(&arg(a, 0), |r, eof| {
        let mut out = Vec::new();
        let got = match max {
            Some(n) => r.take(n).read_to_end(&mut out),
            None => r.read_to_end(&mut out),
        };
        if got.is_ok() && max.is_none_or(|n| (out.len() as u64) < n) {
            *eof = true;
        }
        Value::from_bytes(out)
    })
    .unwrap_or(Value::Bool(false))
}

/// `fread($stream, $length)`: up to that many bytes (fewer when that is all a pipe has now).
pub fn fread(a: &[Value]) -> Value {
    let n = arg(a, 1).int().max(0) as usize;
    with_reader(&arg(a, 0), |r, eof| {
        let mut buf = vec![0u8; n];
        match r.read(&mut buf) {
            Ok(got) => {
                if got == 0 && n > 0 {
                    *eof = true;
                }
                buf.truncate(got);
                Value::from_bytes(buf)
            }
            Err(_) => Value::Bool(false),
        }
    })
    .unwrap_or(Value::Bool(false))
}

/// `fgets($stream)`: the next line with its end, or false at the end.
pub fn fgets(a: &[Value]) -> Value {
    with_reader(&arg(a, 0), |r, eof| {
        let mut line = Vec::new();
        match r.read_until(b'\n', &mut line) {
            Ok(0) => {
                *eof = true;
                Value::Bool(false)
            }
            Ok(_) => Value::from_bytes(line),
            Err(_) => Value::Bool(false),
        }
    })
    .unwrap_or(Value::Bool(false))
}

/// `feof($stream)`: whether a read has reached the end.
pub fn feof(a: &[Value]) -> Value {
    with_reader(&arg(a, 0), |r, eof| {
        if !*eof {
            // a read that has not yet tried: look (without taking) whether more is coming
            *eof = r.fill_buf().map(|b| b.is_empty()).unwrap_or(true);
        }
        Value::Bool(*eof)
    })
    .unwrap_or(Value::Bool(true))
}

/// `fwrite($stream, $data, $length = null)`: the bytes written, or false.
pub fn fwrite(a: &[Value]) -> Value {
    let Some(id) = id_of(&arg(a, 0)) else { return Value::Bool(false) };
    let data = arg(a, 1).bytes().into_owned();
    let n = match arg(a, 2) {
        Value::Null => data.len(),
        v => (v.int().max(0) as usize).min(data.len()),
    };
    RES.with(|r| match r.borrow_mut().get_mut(&id) {
        Some(Res::Write(w)) => match w.write_all(&data[..n]).and_then(|_| w.flush()) {
            Ok(()) => Value::Int(n as i64),
            Err(_) => Value::Bool(false),
        },
        Some(Res::Sock { conn, .. }) => match conn.clone().write_all(&data[..n]).and_then(|_| conn.clone().flush()) {
            Ok(()) => Value::Int(n as i64),
            Err(_) => Value::Bool(false),
        },
        // where the reading stands: what the buffer read ahead is given back first (a seek lets go of it)
        Some(Res::File { r, write: true, .. }) => match r.seek(std::io::SeekFrom::Current(0)).and_then(|_| r.get_mut().write_all(&data[..n])) {
            Ok(()) => Value::Int(n as i64),
            Err(_) => Value::Bool(false),
        },
        _ => Value::Bool(false),
    })
}

// ---- files: fopen and what works on what it opens (PHP 8.2's manual, "Filesystem") ----------------

/// The files the request opened and did not close: closed when it ends, as PHP frees a request's
/// resources, so a lock (`flock`) never outlives the request that took it (a page that throws
/// between `flock` and `fclose` would otherwise hold every other request's `flock` waiting).
fn close_files() {
    RES.with(|r| r.borrow_mut().retain(|_, res| !matches!(res, Res::File { .. })));
}

/// `fopen($filename, $mode)`: a file of the machine (a path, or `file://`), opened as `$mode` says
/// (`r`, `r+`, `w`, `w+`, `a`, `a+`, `x`, `x+`, `c`, `c+`; `b` and `t` change nothing, as on
/// Linux); a relative path is the site's (`file::path`). Other wrappers (`php://`, `http://`...):
/// false with a warning, as a mode PHP does not know. Not found or not allowed: false, a warning.
pub fn fopen(a: &[Value]) -> Value {
    let name = arg(a, 0).string();
    let mode: String = arg(a, 1).string().chars().filter(|c| !matches!(c, 'b' | 't' | 'e')).collect();
    if name.is_empty() {
        warn("fopen(): Filename cannot be empty");
        return Value::Bool(false);
    }
    let lower = name.to_ascii_lowercase();
    let file = match lower.find("://") {
        None => name.clone(),
        Some(_) if lower.starts_with("file://") => name["file://".len()..].to_string(),
        Some(_) => {
            warn(&format!("fopen({name}): Failed to open stream: phs opens files only (no wrapper {})", &name[..lower.find("://").unwrap_or(0)]));
            return Value::Bool(false);
        }
    };
    let mut o = std::fs::OpenOptions::new();
    let (read, write) = match mode.as_str() {
        "r" => (true, false),
        "r+" => (true, true),
        "w" => {
            o.create(true).truncate(true);
            (false, true)
        }
        "w+" => {
            o.create(true).truncate(true);
            (true, true)
        }
        "a" | "a+" => {
            o.create(true).append(true);
            (mode == "a+", true)
        }
        "x" | "x+" => {
            o.create_new(true);
            (mode == "x+", true)
        }
        "c" | "c+" => {
            o.create(true);
            (mode == "c+", true)
        }
        _ => {
            warn(&format!("fopen({name}): Failed to open stream: `{}' is not a valid mode for fopen", arg(a, 1).string()));
            return Value::Bool(false);
        }
    };
    if !mode.starts_with('a') {
        o.write(write);
    }
    o.read(read);
    match o.open(super::file::path(&Value::from(file))) {
        Ok(f) if f.metadata().is_ok_and(|m| m.is_dir()) && write => {
            warn(&format!("fopen({name}): Failed to open stream: Is a directory"));
            Value::Bool(false)
        }
        Ok(f) => {
            rt::on_request_end(close_files);
            make("Phs\\Stream", Res::File { r: BufReader::new(f), eof: false, read, write, uri: name.clone(), mode: arg(a, 1).string() })
        }
        Err(e) => {
            let why = match e.kind() {
                std::io::ErrorKind::NotFound => "No such file or directory".to_string(),
                std::io::ErrorKind::PermissionDenied => "Permission denied".to_string(),
                std::io::ErrorKind::AlreadyExists => "File exists".to_string(),
                _ => e.to_string(),
            };
            warn(&format!("fopen({name}): Failed to open stream: {why}"));
            Value::Bool(false)
        }
    }
}

fn with_file<T>(v: &Value, f: impl FnOnce(&mut BufReader<std::fs::File>, &mut bool) -> T) -> Option<T> {
    let id = id_of(v)?;
    RES.with(|r| match r.borrow_mut().get_mut(&id) {
        Some(Res::File { r, eof, .. }) => Some(f(r, eof)),
        _ => None,
    })
}

/// `flock($stream, $operation)`: LOCK_SH (1), LOCK_EX (2), LOCK_UN (3), with LOCK_NB (4) not to
/// wait (false when another holds it). A lock is advisory, as PHP's on Linux is, and is let go of
/// when the file is closed (fclose, or the request's end).
pub fn flock(a: &[Value]) -> R {
    let op = arg(a, 1).int();
    let nb = op & 4 != 0;
    let r = with_file(&arg(a, 0), |r, _| {
        let f = r.get_ref();
        match op & 3 {
            1 if nb => f.try_lock_shared().is_ok(),
            1 => f.lock_shared().is_ok(),
            2 if nb => f.try_lock().is_ok(),
            2 => f.lock().is_ok(),
            _ => f.unlock().is_ok(),
        }
    });
    if !(1..=3).contains(&(op & 3)) {
        return Err(rt::error("ValueError", "flock(): Argument #2 ($operation) must be one of LOCK_SH, LOCK_EX, or LOCK_UN"));
    }
    Ok(Value::Bool(r.unwrap_or(false)))
}

/// `ftruncate($stream, $size)`: the file made that long (zeros added when longer); where the
/// stream stands does not move (PHP's too). A file not opened for writing: false.
pub fn ftruncate(a: &[Value]) -> R {
    let size = arg(a, 1).int();
    if size < 0 {
        return Err(rt::error("ValueError", "ftruncate(): Argument #2 ($size) must be greater than or equal to 0"));
    }
    let id = id_of(&arg(a, 0));
    Ok(Value::Bool(id.is_some_and(|id| {
        RES.with(|r| match r.borrow_mut().get_mut(&id) {
            Some(Res::File { r, write: true, .. }) => r.seek(std::io::SeekFrom::Current(0)).is_ok() && r.get_ref().set_len(size as u64).is_ok(),
            _ => false,
        })
    })))
}

/// `fseek($stream, $offset, $whence = SEEK_SET)`: 0, or -1 when it cannot. SEEK_SET (0), SEEK_CUR
/// (1), SEEK_END (2); before the start cannot.
pub fn fseek(a: &[Value]) -> Value {
    let off = arg(a, 1).int();
    let to = match arg(a, 2).int() {
        0 if off >= 0 => std::io::SeekFrom::Start(off as u64),
        0 => return Value::Int(-1),
        1 => std::io::SeekFrom::Current(off),
        2 => std::io::SeekFrom::End(off),
        _ => return Value::Int(-1),
    };
    with_file(&arg(a, 0), |r, eof| match r.seek(to) {
        Ok(_) => {
            *eof = false;
            Value::Int(0)
        }
        Err(_) => Value::Int(-1),
    })
    .unwrap_or(Value::Int(-1))
}

/// `rewind($stream)`: back to the start.
pub fn rewind(a: &[Value]) -> Value {
    Value::Bool(fseek(&[arg(a, 0), Value::Int(0)]).int() == 0)
}

/// `ftell($stream)`: where it stands, or false.
pub fn ftell(a: &[Value]) -> Value {
    with_file(&arg(a, 0), |r, _| r.stream_position().map(|p| Value::Int(p as i64)).unwrap_or(Value::Bool(false))).unwrap_or(Value::Bool(false))
}

/// `fflush($stream)`: what was written goes to the file (written straight already: true).
pub fn fflush(a: &[Value]) -> Value {
    let Some(id) = id_of(&arg(a, 0)) else { return Value::Bool(false) };
    Value::Bool(RES.with(|r| match r.borrow_mut().get_mut(&id) {
        Some(Res::File { r, .. }) => r.get_mut().flush().is_ok(),
        Some(Res::Write(w)) => w.flush().is_ok(),
        Some(Res::Sock { conn, .. }) => conn.clone().flush().is_ok(),
        Some(_) => true,
        None => false,
    }))
}

/// `getenv($name = null)`: the program's environment variable, or false; no name: all of them.
pub fn getenv(a: &[Value]) -> Value {
    match a.first().filter(|v| !v.is_null()) {
        Some(n) => std::env::var_os(n.string()).map(|v| Value::from(v.to_string_lossy().into_owned())).unwrap_or(Value::Bool(false)),
        None => {
            let mut all = Array::new();
            for (k, v) in std::env::vars_os() {
                all.set(Key::of_str(&k.to_string_lossy()), Value::from(v.to_string_lossy().into_owned()));
            }
            Value::from(all)
        }
    }
}

// ---- zlib: gzdeflate, gzcompress, gzencode and back (RFC 1950, 1951, 1952; phai-gzip) -------------

/// The most an inflate gives when no length is asked for: a page's memory, not a "zip bomb".
const INFLATE_LIMIT: usize = 256 << 20;

fn level(a: &[Value], i: usize) -> Result<u32, rt::Throw> {
    match a.get(i).map(Value::int).unwrap_or(-1) {
        -1 => Ok(6),
        n @ 0..=9 => Ok(n as u32),
        n => Err(rt::error("ValueError", &format!("Argument #{} ($level) must be between -1 and 9, {n} given", i + 1))),
    }
}

fn limit(a: &[Value], i: usize) -> usize {
    match a.get(i).map(Value::int).unwrap_or(0) {
        n if n > 0 => n as usize,
        _ => INFLATE_LIMIT,
    }
}

fn adler32(b: &[u8]) -> u32 {
    let (mut x, mut y) = (1u32, 0u32);
    for chunk in b.chunks(5552) {
        for &c in chunk {
            x += u32::from(c);
            y += x;
        }
        x %= 65521;
        y %= 65521;
    }
    (y << 16) | x
}

/// `gzdeflate($data, $level = -1)`: raw DEFLATE.
pub fn gzdeflate(a: &[Value]) -> R {
    Ok(Value::from_bytes(phai_gzip::deflate_level(&arg(a, 0).bytes(), level(a, 1)?)))
}

/// `gzinflate($data, $max_length = 0)`.
pub fn gzinflate(a: &[Value]) -> Value {
    match phai_gzip::inflate(&arg(a, 0).bytes(), limit(a, 1)) {
        Ok((out, _)) => Value::from_bytes(out),
        Err(_) => {
            warn("gzinflate(): data error");
            Value::Bool(false)
        }
    }
}

/// `gzcompress($data, $level = -1)`: zlib's format (RFC 1950): a head, DEFLATE, Adler-32.
pub fn gzcompress(a: &[Value]) -> R {
    let data = arg(a, 0).bytes().into_owned();
    let lv = level(a, 1)?;
    // FLEVEL as zlib writes it, then FCHECK so the head is a multiple of 31
    let flevel: u16 = match lv {
        0 | 1 => 0,
        2..=5 => 1,
        6 => 2,
        _ => 3,
    };
    let mut head = (0x78u16 << 8) | (flevel << 6);
    head += 31 - head % 31;
    let mut out = head.to_be_bytes().to_vec();
    out.extend(phai_gzip::deflate_level(&data, lv));
    out.extend_from_slice(&adler32(&data).to_be_bytes());
    Ok(Value::from_bytes(out))
}

/// `gzuncompress($data, $max_length = 0)`.
pub fn gzuncompress(a: &[Value]) -> Value {
    let b = arg(a, 0).bytes().into_owned();
    let ok = b.len() >= 6 && b[0] & 0x0f == 8 && (u16::from(b[0]) << 8 | u16::from(b[1])) % 31 == 0 && b[1] & 0x20 == 0;
    let got = ok.then(|| phai_gzip::inflate(&b[2..], limit(a, 1)).ok()).flatten();
    match got {
        Some((out, used)) if b.get(2 + used..2 + used + 4).is_some_and(|t| t == adler32(&out).to_be_bytes()) => Value::from_bytes(out),
        _ => {
            warn("gzuncompress(): data error");
            Value::Bool(false)
        }
    }
}

/// The bytes after a gzip member's head (RFC 1952 2.3.1: its flags' extra field, name, comment
/// and header CRC skipped), or None while the head is not all there.
fn after_gzip_head(b: &[u8]) -> Option<Result<usize, ()>> {
    if b.len() < 10 {
        return None;
    }
    if b[0] != 0x1f || b[1] != 0x8b || b[2] != 8 {
        return Some(Err(()));
    }
    let flags = b[3];
    let mut i = 10;
    if flags & 4 != 0 {
        let n = u16::from_le_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize;
        i += 2 + n;
    }
    for bit in [8u8, 16] {
        if flags & bit != 0 {
            i += b.get(i..)?.iter().position(|&c| c == 0)? + 1;
        }
    }
    if flags & 2 != 0 {
        i += 2;
    }
    (i <= b.len()).then_some(Ok(i))
}

/// `inflate_init($encoding)`: an InflateContext (ZLIB_ENCODING_RAW -15, _DEFLATE 15, _GZIP 31).
pub fn inflate_init(a: &[Value]) -> R {
    let enc = arg(a, 0).int();
    if !matches!(enc, -15 | 15 | 31) {
        warn("inflate_init(): Encoding mode must be ZLIB_ENCODING_RAW, ZLIB_ENCODING_GZIP or ZLIB_ENCODING_DEFLATE");
        return Ok(Value::Bool(false));
    }
    let o = rt::new("InflateContext", &mut [])?;
    let _ = rt::set_prop(&o, "\0enc", Value::Int(enc));
    let _ = rt::set_prop(&o, "\0in", Value::from(""));
    let _ = rt::set_prop(&o, "\0given", Value::Int(0));
    Ok(o)
}

/// `inflate_add($context, $data, $flush)`: what the input so far inflates to, past what was given
/// before; a stream cut short gives what is there (the rest when more comes), one that ended
/// leaves what follows it; data that is not DEFLATE: false and PHP's warning.
pub fn inflate_add(a: &[Value]) -> R {
    let ctx = arg(a, 0);
    if !matches!(&ctx, Value::Obj(o) if o.class.name == "InflateContext") {
        return Err(rt::error("TypeError", "inflate_add(): Argument #1 ($context) must be of type InflateContext"));
    }
    let mut all = rt::prop(&ctx, "\0in").bytes().into_owned();
    all.extend_from_slice(&arg(a, 1).bytes());
    let _ = rt::set_prop(&ctx, "\0in", Value::from_bytes(all.clone()));
    let start = match rt::prop(&ctx, "\0enc").int() {
        -15 => 0,
        15 => {
            if all.len() < 2 {
                return Ok(Value::from(""));
            }
            if all[0] & 0x0f != 8 || (u16::from(all[0]) << 8 | u16::from(all[1])) % 31 != 0 || all[1] & 0x20 != 0 {
                warn("inflate_add(): data error");
                return Ok(Value::Bool(false));
            }
            2
        }
        _ => match after_gzip_head(&all) {
            None => return Ok(Value::from("")),
            Some(Err(())) => {
                warn("inflate_add(): data error");
                return Ok(Value::Bool(false));
            }
            Some(Ok(i)) => i,
        },
    };
    let mut r = phai_gzip::InflateReader::new(&all[start..]);
    let mut out = Vec::new();
    let mut buf = [0u8; 16384];
    loop {
        match r.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => out.extend_from_slice(&buf[..n]),
            Err(e) if e.get_ref().and_then(|x| x.downcast_ref::<phai_gzip::Error>()) == Some(&phai_gzip::Error::Short) => break,
            Err(_) => {
                warn("inflate_add(): data error");
                return Ok(Value::Bool(false));
            }
        }
    }
    let given = rt::prop(&ctx, "\0given").int().max(0) as usize;
    let _ = rt::set_prop(&ctx, "\0given", Value::Int(out.len() as i64));
    Ok(Value::from_bytes(out.get(given..).unwrap_or_default().to_vec()))
}

/// `gzencode($data, $level = -1)`: a gzip file (RFC 1952).
pub fn gzencode(a: &[Value]) -> R {
    let lv = level(a, 1)?;
    let data = arg(a, 0).bytes().into_owned();
    if lv == 6 {
        return Ok(Value::from_bytes(phai_gzip::gzip(&data)));
    }
    // the head phai-gzip writes, around this level's DEFLATE
    let whole = phai_gzip::gzip(b"");
    let mut out = whole[..10].to_vec();
    out.extend(phai_gzip::deflate_level(&data, lv));
    out.extend_from_slice(&phai_gzip::crc32(&data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    Ok(Value::from_bytes(out))
}

/// `gzdecode($data, $max_length = 0)`.
pub fn gzdecode(a: &[Value]) -> Value {
    match phai_gzip::gunzip(&arg(a, 0).bytes(), limit(a, 1)) {
        Ok(out) => Value::from_bytes(out),
        Err(_) => {
            warn("gzdecode(): data error");
            Value::Bool(false)
        }
    }
}

// ---- ZipArchive --------------------------------------------------------------------------------

struct Entry {
    name: String,
    data: Vec<u8>,
    /// MS-DOS time and date (APPNOTE 4.4.6)
    time: u16,
    date: u16,
}

struct Zip {
    path: std::path::PathBuf,
    entries: Vec<Entry>,
}

const ER_OK: i64 = 0;
const ER_READ: i64 = 5;
const ER_NOENT: i64 = 9;
const ER_EXISTS: i64 = 10;
const ER_OPEN: i64 = 11;
const ER_MEMORY: i64 = 14;
const ER_INVAL: i64 = 18;
const ER_NOZIP: i64 = 19;
const ER_INCONS: i64 = 21;

fn zip_consts(n: &str) -> Option<R> {
    Some(Ok(Value::Int(match n {
        "CREATE" => 1,
        "EXCL" => 2,
        "CHECKCONS" => 4,
        "OVERWRITE" => 8,
        "RDONLY" => 16,
        "FL_NOCASE" => 1,
        "FL_NODIR" => 2,
        "FL_OVERWRITE" => 8192,
        "CM_STORE" => 0,
        "CM_DEFLATE" => 8,
        "ER_OK" => ER_OK,
        "ER_READ" => ER_READ,
        "ER_NOENT" => ER_NOENT,
        "ER_EXISTS" => ER_EXISTS,
        "ER_OPEN" => ER_OPEN,
        "ER_MEMORY" => ER_MEMORY,
        "ER_INVAL" => ER_INVAL,
        "ER_NOZIP" => ER_NOZIP,
        "ER_INCONS" => ER_INCONS,
        _ => return None,
    })))
}

fn le16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn le32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// The entries of a ZIP file (APPNOTE 4.3): its end record found from the back, then each entry
/// the central directory names, its data from its local header. Err: a libzip error number.
fn read_zip(b: &[u8]) -> Result<Vec<Entry>, i64> {
    // the end of central directory record: 22 bytes and a comment of up to 65,535
    let lowest = b.len().saturating_sub(22 + 65_535);
    let end = (lowest..=b.len().saturating_sub(22)).rev().find(|&i| le32(b, i) == Some(0x0605_4b50)).ok_or(ER_NOZIP)?;
    let count = le16(b, end + 10).ok_or(ER_NOZIP)? as usize;
    let mut at = le32(b, end + 16).ok_or(ER_NOZIP)? as usize;
    let mut out = Vec::with_capacity(count.min(65_535));
    for _ in 0..count {
        if le32(b, at) != Some(0x0201_4b50) {
            return Err(ER_INCONS);
        }
        let flags = le16(b, at + 8).ok_or(ER_INCONS)?;
        let method = le16(b, at + 10).ok_or(ER_INCONS)?;
        let time = le16(b, at + 12).ok_or(ER_INCONS)?;
        let date = le16(b, at + 14).ok_or(ER_INCONS)?;
        let crc = le32(b, at + 16).ok_or(ER_INCONS)?;
        let csize = le32(b, at + 20).ok_or(ER_INCONS)? as usize;
        let usize_ = le32(b, at + 24).ok_or(ER_INCONS)? as usize;
        let nlen = le16(b, at + 28).ok_or(ER_INCONS)? as usize;
        let xlen = le16(b, at + 30).ok_or(ER_INCONS)? as usize;
        let clen = le16(b, at + 32).ok_or(ER_INCONS)? as usize;
        let local = le32(b, at + 42).ok_or(ER_INCONS)? as usize;
        let name = b.get(at + 46..at + 46 + nlen).ok_or(ER_INCONS)?;
        let name = String::from_utf8_lossy(name).into_owned();
        at += 46 + nlen + xlen + clen;
        if flags & 1 != 0 || csize == 0xFFFF_FFFF || usize_ == 0xFFFF_FFFF {
            // encrypted, or ZIP64: not read
            return Err(ER_INCONS);
        }
        if le32(b, local) != Some(0x0403_4b50) {
            return Err(ER_INCONS);
        }
        let start = local + 30 + le16(b, local + 26).ok_or(ER_INCONS)? as usize + le16(b, local + 28).ok_or(ER_INCONS)? as usize;
        let raw = b.get(start..start + csize).ok_or(ER_INCONS)?;
        let data = match method {
            0 => raw.to_vec(),
            8 => phai_gzip::inflate(raw, usize_.max(1)).map_err(|_| ER_INCONS)?.0,
            _ => return Err(ER_INCONS),
        };
        if data.len() != usize_ || phai_gzip::crc32(&data) != crc {
            return Err(ER_INCONS);
        }
        out.push(Entry { name, data, time, date });
    }
    Ok(out)
}

/// The ZIP file of these entries (APPNOTE 4.3.6), or None past what a ZIP without ZIP64 holds.
fn write_zip(entries: &[Entry]) -> Option<Vec<u8>> {
    if entries.len() > 0xFFFF {
        return None;
    }
    let mut out = Vec::new();
    let mut central = Vec::new();
    for e in entries {
        let crc = phai_gzip::crc32(&e.data);
        let packed = phai_gzip::deflate(&e.data);
        let (method, body): (u16, &[u8]) = if packed.len() < e.data.len() { (8, &packed) } else { (0, &e.data) };
        let offset = u32::try_from(out.len()).ok()?;
        let csize = u32::try_from(body.len()).ok()?;
        let usize_ = u32::try_from(e.data.len()).ok()?;
        let name = e.name.as_bytes();
        let nlen = u16::try_from(name.len()).ok()?;
        // bit 11: the name is UTF-8
        let flags: u16 = if e.name.is_ascii() { 0 } else { 0x0800 };
        let head = |sig: u32, central: bool, to: &mut Vec<u8>| {
            to.extend_from_slice(&sig.to_le_bytes());
            if central {
                to.extend_from_slice(&20u16.to_le_bytes()); // made by: 2.0
            }
            to.extend_from_slice(&20u16.to_le_bytes()); // needed: 2.0 (deflate)
            to.extend_from_slice(&flags.to_le_bytes());
            to.extend_from_slice(&method.to_le_bytes());
            to.extend_from_slice(&e.time.to_le_bytes());
            to.extend_from_slice(&e.date.to_le_bytes());
            to.extend_from_slice(&crc.to_le_bytes());
            to.extend_from_slice(&csize.to_le_bytes());
            to.extend_from_slice(&usize_.to_le_bytes());
            to.extend_from_slice(&nlen.to_le_bytes());
            to.extend_from_slice(&0u16.to_le_bytes()); // extra
        };
        head(0x0403_4b50, false, &mut out);
        out.extend_from_slice(name);
        out.extend_from_slice(body);
        head(0x0201_4b50, true, &mut central);
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attributes
        central.extend_from_slice(&0u32.to_le_bytes()); // external attributes
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let cd_at = u32::try_from(out.len()).ok()?;
    let cd_len = u32::try_from(central.len()).ok()?;
    out.extend_from_slice(&central);
    let n = entries.len() as u16;
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]); // this disk, the directory's disk
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&n.to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment
    Some(out)
}

/// Now as MS-DOS time and date, in the site's time zone (as PHP's libzip writes local time).
fn dos_now() -> (u16, u16) {
    let parts = super::f::date(&[Value::from("Y n j G i s")]).string().to_string();
    let n: Vec<u16> = parts.split(' ').map(|p| p.parse().unwrap_or(0)).collect();
    let [y, mo, d, h, mi, s] = [0, 1, 2, 3, 4, 5].map(|i| n.get(i).copied().unwrap_or(0));
    ((h << 11) | (mi << 5) | (s / 2), (y.saturating_sub(1980) << 9) | (mo << 5) | d)
}

fn zip_id(ctx: &Ctx) -> u64 {
    match &ctx.this {
        Value::Obj(o) => o.id,
        _ => 0,
    }
}

fn set_count(ctx: &Ctx, n: usize) {
    let _ = rt::set_prop(&ctx.this, "numFiles", Value::Int(n as i64));
}

/// `open($filename, $flags = 0)`: true, or a libzip error number (ZipArchive::ER_*).
fn zip_open(ctx: &Ctx, a: &mut [Value]) -> R {
    let p = super::file::path(&arg(a, 0));
    if arg(a, 0).string().is_empty() {
        return Err(rt::error("ValueError", "ZipArchive::open(): Argument #1 ($filename) cannot be empty"));
    }
    let flags = arg(a, 1).int();
    let (create, excl, overwrite) = (flags & 1 != 0, flags & 2 != 0, flags & 8 != 0);
    let entries = match std::fs::read(&p) {
        Ok(_) if excl && create => return Ok(Value::Int(ER_EXISTS)),
        Ok(_) if overwrite => Vec::new(),
        // an empty file is a new archive (PHP 8: "Using empty file as ZipArchive is deprecated")
        Ok(b) if b.is_empty() => Vec::new(),
        Ok(b) => match read_zip(&b) {
            Ok(e) => e,
            Err(code) => return Ok(Value::Int(code)),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if create || overwrite {
                Vec::new()
            } else {
                return Ok(Value::Int(ER_NOENT));
            }
        }
        Err(_) => return Ok(Value::Int(ER_OPEN)),
    };
    set_count(ctx, entries.len());
    let _ = rt::set_prop(&ctx.this, "filename", Value::from(p.to_string_lossy().as_ref()));
    let id = zip_id(ctx);
    ZIPS.with(|z| z.borrow_mut().insert(id, Zip { path: p, entries }));
    Ok(Value::Bool(true))
}

fn with_zip<T>(ctx: &Ctx, f: impl FnOnce(&mut Zip) -> T) -> Option<T> {
    let id = zip_id(ctx);
    ZIPS.with(|z| z.borrow_mut().get_mut(&id).map(f))
}

fn add(ctx: &Ctx, name: String, data: Vec<u8>) -> R {
    if name.is_empty() {
        return Err(rt::error("ValueError", "ZipArchive::addFromString(): Argument #1 ($name) cannot be empty"));
    }
    let (time, date) = dos_now();
    let n = with_zip(ctx, |z| {
        // the same name again replaces it, where it was (ZipArchive::FL_OVERWRITE, the default)
        match z.entries.iter_mut().find(|e| e.name == name) {
            Some(e) => *e = Entry { name, data, time, date },
            None => z.entries.push(Entry { name, data, time, date }),
        }
        z.entries.len()
    });
    match n {
        Some(n) => {
            set_count(ctx, n);
            Ok(Value::Bool(true))
        }
        None => Ok(Value::Bool(false)),
    }
}

/// `addFromString($name, $content)`.
fn zip_add_from_string(ctx: &Ctx, a: &mut [Value]) -> R {
    add(ctx, arg(a, 0).string().to_string(), arg(a, 1).bytes().into_owned())
}

/// `addFile($filepath, $entryname = "")`: the file read now (PHP reads it at close; the same for a
/// file that does not change in between).
fn zip_add_file(ctx: &Ctx, a: &mut [Value]) -> R {
    let p = super::file::path(&arg(a, 0));
    let Ok(data) = std::fs::read(&p) else { return Ok(Value::Bool(false)) };
    let name = match arg(a, 1).string().to_string() {
        n if !n.is_empty() => n,
        _ => arg(a, 0).string().trim_start_matches(['/', '\\']).replace('\\', "/"),
    };
    add(ctx, name, data)
}

/// `getFromName($name)`: the entry's bytes, or false.
fn zip_get_from_name(ctx: &Ctx, a: &mut [Value]) -> R {
    let name = arg(a, 0).string().to_string();
    Ok(with_zip(ctx, |z| z.entries.iter().find(|e| e.name == name).map(|e| Value::from_bytes(e.data.clone()))).flatten().unwrap_or(Value::Bool(false)))
}

/// `getNameIndex($index)`: the entry's name, or false.
fn zip_get_name_index(ctx: &Ctx, a: &mut [Value]) -> R {
    let i = arg(a, 0).int();
    Ok(with_zip(ctx, |z| usize::try_from(i).ok().and_then(|i| z.entries.get(i)).map(|e| Value::from(e.name.as_str()))).flatten().unwrap_or(Value::Bool(false)))
}

/// `locateName($name)`: the entry's index, or false.
fn zip_locate_name(ctx: &Ctx, a: &mut [Value]) -> R {
    let name = arg(a, 0).string().to_string();
    Ok(with_zip(ctx, |z| z.entries.iter().position(|e| e.name == name).map(|i| Value::Int(i as i64))).flatten().unwrap_or(Value::Bool(false)))
}

/// `deleteName($name)`.
fn zip_delete_name(ctx: &Ctx, a: &mut [Value]) -> R {
    let name = arg(a, 0).string().to_string();
    let n = with_zip(ctx, |z| {
        let before = z.entries.len();
        z.entries.retain(|e| e.name != name);
        (before != z.entries.len()).then_some(z.entries.len())
    })
    .flatten();
    if let Some(n) = n {
        set_count(ctx, n);
    }
    Ok(Value::Bool(n.is_some()))
}

/// `count()`: the number of entries.
fn zip_count(ctx: &Ctx, _a: &mut [Value]) -> R {
    Ok(Value::Int(with_zip(ctx, |z| z.entries.len()).unwrap_or(0) as i64))
}

/// `close()`: the archive written (none, and an old file removed, when it has no entries).
fn zip_close(ctx: &Ctx, _a: &mut [Value]) -> R {
    let id = zip_id(ctx);
    let Some(z) = ZIPS.with(|m| m.borrow_mut().remove(&id)) else {
        return Err(rt::error("ValueError", "Invalid or uninitialized Zip object"));
    };
    if z.entries.is_empty() {
        let _ = std::fs::remove_file(&z.path);
        return Ok(Value::Bool(true));
    }
    let Some(bytes) = write_zip(&z.entries) else { return Ok(Value::Bool(false)) };
    Ok(Value::Bool(std::fs::write(&z.path, bytes).is_ok()))
}

macro_rules! m {
    ($lower:literal, $name:literal, $code:expr) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: 0, by_ref: &[], params: &[], attrs: &[] }
    };
}

const ZIP_METHODS: &[MethodInfo] = &[
    m!("open", "open", zip_open),
    m!("addfromstring", "addFromString", zip_add_from_string),
    m!("addfile", "addFile", zip_add_file),
    m!("getfromname", "getFromName", zip_get_from_name),
    m!("getnameindex", "getNameIndex", zip_get_name_index),
    m!("locatename", "locateName", zip_locate_name),
    m!("deletename", "deleteName", zip_delete_name),
    m!("count", "count", zip_count),
    m!("close", "close", zip_close),
];

fn no_consts(_: &str) -> Option<R> {
    None
}

fn zip_props(o: &Value) -> R {
    for (n, v) in [("numFiles", Value::Int(0)), ("status", Value::Int(0)), ("statusSys", Value::Int(0)), ("filename", Value::from("")), ("comment", Value::from(""))] {
        rt::set_prop(o, n, v)?;
    }
    Ok(Value::Null)
}

/// `ZipArchive`, and the classes of the resources (never named by PHP code).
pub static CLASSES: &[ClassInfo] = &[
    ClassInfo { name: "ZipArchive", parent: None, interfaces: &["Countable"], interface: false, methods: ZIP_METHODS, consts: zip_consts, props: zip_props, statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "InflateContext", parent: None, interfaces: &[], interface: false, methods: &[], consts: no_consts, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "Phs\\Process", parent: None, interfaces: &[], interface: false, methods: &[], consts: no_consts, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "Phs\\Stream", parent: None, interfaces: &[], interface: false, methods: &[], consts: no_consts, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] },
];

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(h: &str) -> Vec<u8> {
        (0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect()
    }

    /// A ZIP PHP 8.2's ZipArchive (libzip) wrote is read: a Thai name, a deflated entry, a stored one.
    #[test]
    fn reads_what_php_wrote() {
        let php = unhex("504b03041400020808009a5d8e5d39b9ed63370000007017000019000000e0b983e0b89ae0b881e0b8b3e0b881e0b8b1e0b89a2e786d6cedc8211100201000304f190afcd18566582ceae37c14a8809f9958cc51b92a4fe57e469fa38573ce39e79c73ce39e79c73ce39e7beee02504b03041400000000009a5d8e5d8316dc8c010000000100000005000000732e74787478504b01023f031400020808009a5d8e5d39b9ed633700000070170000190000000000000000000000b68100000000e0b983e0b89ae0b881e0b8b3e0b881e0b8b1e0b89a2e786d6c504b01023f031400000000009a5d8e5d8316dc8c0100000001000000050000000000000000000000b6816e000000732e747874504b050600000000020002007a000000920000000000");
        let e = read_zip(&php).expect("read");
        assert_eq!(e.len(), 2);
        assert_eq!(e[0].name, "ใบกำกับ.xml");
        assert_eq!(e[0].data, "<a>ภาษา</a>\n".repeat(300).into_bytes());
        assert_eq!((e[1].name.as_str(), e[1].data.as_slice()), ("s.txt", &b"x"[..]));
    }

    /// What it writes it reads back; a file that is not a ZIP, or is cut short, is refused, never
    /// a panic; set PHS_ZIP_SAMPLE to a path to keep one for another program to read.
    #[test]
    fn writes_what_it_reads() {
        let entries = vec![
            Entry { name: "ใบกำกับ.xml".into(), data: "<a>ภาษา</a>\n".repeat(300).into_bytes(), time: 0x6000, date: 0x5b8e },
            Entry { name: "s.txt".into(), data: b"x".to_vec(), time: 0x6000, date: 0x5b8e },
            Entry { name: "empty".into(), data: Vec::new(), time: 0, date: 0x21 },
        ];
        let z = write_zip(&entries).expect("write");
        let back = read_zip(&z).expect("read");
        assert_eq!(back.iter().map(|e| (e.name.clone(), e.data.clone())).collect::<Vec<_>>(), entries.iter().map(|e| (e.name.clone(), e.data.clone())).collect::<Vec<_>>());
        assert!(z.len() < 1000, "the repeated entry deflated: {}", z.len());
        for cut in [0, 1, 21, 22, z.len() / 2, z.len() - 1] {
            let _ = read_zip(&z[..cut]);
        }
        assert_eq!(read_zip(b"not a zip file").err(), Some(ER_NOZIP));
        if let Ok(p) = std::env::var("PHS_ZIP_SAMPLE") {
            std::fs::write(p, &z).unwrap();
        }
    }

    /// zlib's three formats: what phs makes reads back at every level; a cut or wrong stream is false.
    #[test]
    fn zlib_round_trips() {
        let data = Value::from("แถว 1234567890 row\n".repeat(400));
        for lv in [-1i64, 0, 1, 6, 9] {
            let c = gzcompress(&[data.clone(), Value::Int(lv)]).unwrap();
            assert_eq!(gzuncompress(&[c.clone()]).bytes(), data.bytes());
            let d = gzdeflate(&[data.clone(), Value::Int(lv)]).unwrap();
            assert_eq!(gzinflate(&[d]).bytes(), data.bytes());
            let g = gzencode(&[data.clone(), Value::Int(lv)]).unwrap();
            assert_eq!(gzdecode(&[g]).bytes(), data.bytes());
            let cut = c.bytes()[..c.bytes().len() - 1].to_vec();
            assert!(matches!(gzuncompress(&[Value::from_bytes(cut)]), Value::Bool(false)));
        }
        assert!(gzcompress(&[data, Value::Int(10)]).is_err(), "a level past 9 is a ValueError");
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
    }
}

/// `stream_set_blocking($stream, $enable)`: a socket waits or not as asked; a file, a pipe and a
/// process's streams are PHP's plain files there, which say true and wait as they always do.
pub fn stream_set_blocking(a: &[Value]) -> Value {
    let Some(id) = id_of(&arg(a, 0)) else {
        warn("stream_set_blocking(): Argument #1 ($stream) must be of type resource");
        return Value::Bool(false);
    };
    let blocking = arg(a, 1).truthy();
    Value::Bool(RES.with(|r| match r.borrow().get(&id) {
        Some(Res::Sock { conn, .. }) => conn.0.borrow().tcp().is_some_and(|t| t.set_nonblocking(!blocking).is_ok()),
        Some(_) => true,
        None => false,
    }))
}

/// `stream_set_write_buffer($stream, $size)`: 0 as PHP gives when it is done. phs writes each
/// `fwrite` through at once (a file, a socket), which is what a buffer of 0 asks and never
/// less than a bigger one keeps.
pub fn stream_set_write_buffer(a: &[Value]) -> Value {
    match id_of(&arg(a, 0)).map(|id| RES.with(|r| r.borrow().contains_key(&id))) {
        Some(true) => Value::Int(0),
        _ => Value::Int(-1),
    }
}

/// `stream_get_meta_data($stream)`: the keys PHP 8 gives, in its order.
pub fn stream_get_meta_data(a: &[Value]) -> Value {
    let Some(id) = id_of(&arg(a, 0)) else {
        warn("stream_get_meta_data(): Argument #1 ($stream) must be of type resource");
        return Value::Bool(false);
    };
    RES.with(|r| {
        let r = r.borrow();
        let Some(res) = r.get(&id) else { return Value::Bool(false) };
        let (wrapper, kind, mode, seekable, uri, eof, unread, blocked) = match res {
            Res::File { r, eof, uri, mode, .. } => (Some("plainfile"), "STDIO", mode.clone(), true, Some(uri.clone()), *eof, r.buffer().len(), true),
            Res::Read { r, eof } => (None, "STDIO", "r".to_string(), false, None, *eof, r.buffer().len(), true),
            Res::Write(_) => (None, "STDIO", "w".to_string(), false, None, false, 0, true),
            Res::Proc { .. } => (None, "STDIO", "r+".to_string(), false, None, false, 0, true),
            Res::Sock { r, eof, conn, .. } => {
                let tls = matches!(&*conn.0.borrow(), super::net::Conn::Tls(_));
                (None, if tls { "tcp_socket/ssl" } else { "tcp_socket" }, "r+".to_string(), false, None, *eof, r.buffer().len(), true)
            }
        };
        let mut out = Array::new();
        out.set(Key::of_str("timed_out"), Value::Bool(false));
        out.set(Key::of_str("blocked"), Value::Bool(blocked));
        out.set(Key::of_str("eof"), Value::Bool(eof));
        if let Some(w) = wrapper {
            out.set(Key::of_str("wrapper_type"), Value::from(w));
        }
        out.set(Key::of_str("stream_type"), Value::from(kind));
        out.set(Key::of_str("mode"), Value::from(mode));
        out.set(Key::of_str("unread_bytes"), Value::Int(unread as i64));
        out.set(Key::of_str("seekable"), Value::Bool(seekable));
        if let Some(u) = uri {
            out.set(Key::of_str("uri"), Value::from(u));
        }
        Value::from(out)
    })
}
