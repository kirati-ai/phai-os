//! PHP's files and paths: `file_get_contents`, `file_put_contents`, `is_file`, `mkdir`, `glob`,
//! `basename`, `pathinfo`... as PHP 8's manual says, on the machine's own files. A relative path is
//! taken from the site's folder (where PHP's working folder is, its index.php's), not from where
//! phs was started. What PHP answers with false (and a warning) answers false here; the warning
//! is not written (a site that wants it checks the answer, as PHP's do with `@`).
//!
//! A URL (`http://`, `https://`, `ftp://`) is not fetched: false, and the converter reports the
//! call as a place to look at. `php://input` is the request's body (ก4.3).

use std::path::{Path, PathBuf};

use super::rt;
use super::{Array, Value};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

/// A path PHP code gives, as a path on this machine.
pub fn path(v: &Value) -> PathBuf {
    let s = v.string();
    let p = Path::new(&s);
    if p.is_absolute() || s.starts_with('/') || s.starts_with('\\') {
        p.to_path_buf()
    } else {
        Path::new(&rt::site_path("").string()).join(p)
    }
}

fn is_url(s: &str) -> bool {
    let l = s.get(..8).unwrap_or(s).to_ascii_lowercase();
    l.starts_with("http://") || l.starts_with("https://") || l.starts_with("ftp://")
}

thread_local! {
    /// `php://input`: the body of the request being answered (set by phs for each request).
    static INPUT: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// What `php://input` reads for this request.
pub fn set_input(body: Vec<u8>) {
    INPUT.with(|i| *i.borrow_mut() = body);
}

// A site converted from PHP: its PHP files are Rust now, and are here still (php/include.rs).

pub fn file_exists(a: &[Value]) -> Value {
    let s = arg(a, 0).string();
    Value::Bool(path(&arg(a, 0)).exists() || super::include::is_converted_file(&s) || super::include::is_converted_dir(&s))
}

pub fn is_file(a: &[Value]) -> Value {
    Value::Bool(path(&arg(a, 0)).is_file() || super::include::is_converted_file(&arg(a, 0).string()))
}

pub fn is_dir(a: &[Value]) -> Value {
    Value::Bool(path(&arg(a, 0)).is_dir() || super::include::is_converted_dir(&arg(a, 0).string()))
}

pub fn is_readable(a: &[Value]) -> Value {
    let p = path(&arg(a, 0));
    let s = arg(a, 0).string();
    Value::Bool(if p.is_dir() { std::fs::read_dir(&p).is_ok() } else { std::fs::File::open(&p).is_ok() } || super::include::is_converted_file(&s) || super::include::is_converted_dir(&s))
}

/// `is_writable`: a file that can be opened to write, or a folder a file can be made in.
pub fn is_writable(a: &[Value]) -> Value {
    let p = path(&arg(a, 0));
    match std::fs::metadata(&p) {
        Ok(m) if m.is_dir() => Value::Bool(!m.permissions().readonly()),
        Ok(_) => Value::Bool(std::fs::OpenOptions::new().append(true).open(&p).is_ok()),
        Err(_) => Value::Bool(false),
    }
}

/// `file_get_contents($filename, $use_include_path = false, $context = null, $offset = 0, $length = null)`.
pub fn file_get_contents(a: &[Value]) -> Value {
    let name = arg(a, 0).string();
    let data = if name == "php://input" {
        INPUT.with(|i| i.borrow().clone())
    } else if name.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("http://")) || name.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("https://")) {
        let got = super::net::read_url(&name, &arg(a, 2));
        let Value::Bool(false) = got else {
            let data = got.bytes().into_owned();
            return slice(&data, a);
        };
        return got;
    } else if is_url(&name) {
        eprintln!("PHP Warning: file_get_contents({name}): phs does not fetch URLs here (ภาษาไผ่: จุดนี้ต้องดู)");
        return Value::Bool(false);
    } else {
        match std::fs::read(path(&arg(a, 0))) {
            Ok(d) => d,
            Err(_) => return Value::Bool(false),
        }
    };
    slice(&data, a)
}

/// file_get_contents' `$offset` and `$length` over what was read.
fn slice(data: &[u8], a: &[Value]) -> Value {
    let off = arg(a, 3).int();
    let off = if off < 0 { data.len().saturating_sub(off.unsigned_abs() as usize) } else { (off as usize).min(data.len()) };
    let end = match a.get(4).filter(|v| !v.is_null()) {
        Some(l) if l.int() >= 0 => (off + l.int() as usize).min(data.len()),
        Some(l) => data.len().saturating_sub(l.int().unsigned_abs() as usize).max(off),
        None => data.len(),
    };
    Value::from_bytes(data[off..end].to_vec())
}

/// `file_put_contents($filename, $data, $flags = 0)`: FILE_APPEND (8); LOCK_EX (2) as written
/// whole (a new file written then renamed over the old, so a reader sees one or the other).
pub fn file_put_contents(a: &[Value]) -> Value {
    let p = path(&arg(a, 0));
    let data: Vec<u8> = match arg(a, 1) {
        Value::Array(items) => items.values().flat_map(|v| v.bytes().into_owned()).collect(),
        v => v.bytes().into_owned(),
    };
    let flags = arg(a, 2).int();
    let r = if flags & 8 != 0 {
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(&p).and_then(|mut f| f.write_all(&data))
    } else if flags & 2 != 0 {
        let tmp = p.with_file_name(format!(".{}.phs-tmp-{}", p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), std::process::id()));
        std::fs::write(&tmp, &data).and_then(|_| std::fs::rename(&tmp, &p)).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    } else {
        std::fs::write(&p, &data)
    };
    match r {
        Ok(()) => Value::Int(data.len() as i64),
        Err(_) => Value::Bool(false),
    }
}

/// `file($filename, $flags = 0)`: the lines, each with its "\n" unless FILE_IGNORE_NEW_LINES (2);
/// FILE_SKIP_EMPTY_LINES (4).
pub fn file(a: &[Value]) -> Value {
    let Ok(data) = std::fs::read(path(&arg(a, 0))) else { return Value::Bool(false) };
    let flags = arg(a, 1).int();
    let mut out = Array::new();
    for line in data.split_inclusive(|&b| b == b'\n') {
        let l = if flags & 2 != 0 { line.strip_suffix(b"\n").unwrap_or(line) } else { line };
        if flags & 4 != 0 && flags & 2 != 0 && l.is_empty() {
            continue;
        }
        out.push(Value::from_bytes(l.to_vec()));
    }
    Value::from(out)
}

/// `mkdir($directory, $permissions = 0777, $recursive = false)`.
pub fn mkdir(a: &[Value]) -> Value {
    let p = path(&arg(a, 0));
    if p.exists() {
        return Value::Bool(false);
    }
    let r = if arg(a, 2).truthy() { std::fs::create_dir_all(&p) } else { std::fs::create_dir(&p) };
    #[cfg(unix)]
    if r.is_ok() {
        use std::os::unix::fs::PermissionsExt;
        let mode = if a.len() > 1 { arg(a, 1).int() as u32 } else { 0o777 };
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode & 0o7777));
    }
    Value::Bool(r.is_ok())
}

pub fn rmdir(a: &[Value]) -> Value {
    Value::Bool(std::fs::remove_dir(path(&arg(a, 0))).is_ok())
}

pub fn unlink(a: &[Value]) -> Value {
    let p = path(&arg(a, 0));
    Value::Bool(!p.is_dir() && std::fs::remove_file(&p).is_ok())
}

pub fn rename(a: &[Value]) -> Value {
    Value::Bool(std::fs::rename(path(&arg(a, 0)), path(&arg(a, 1))).is_ok())
}

pub fn copy(a: &[Value]) -> Value {
    Value::Bool(std::fs::copy(path(&arg(a, 0)), path(&arg(a, 1))).is_ok())
}

/// `touch($filename)`: made when it is not there, its time now when it is.
pub fn touch(a: &[Value]) -> Value {
    let p = path(&arg(a, 0));
    let f = std::fs::OpenOptions::new().create(true).append(true).open(&p);
    Value::Bool(f.and_then(|f| f.set_modified(std::time::SystemTime::now())).is_ok())
}

pub fn filemtime(a: &[Value]) -> Value {
    match std::fs::metadata(path(&arg(a, 0))).and_then(|m| m.modified()) {
        Ok(t) => Value::Int(t.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)),
        Err(_) => Value::Bool(false),
    }
}

pub fn filesize(a: &[Value]) -> Value {
    match std::fs::metadata(path(&arg(a, 0))) {
        Ok(m) => Value::Int(m.len() as i64),
        Err(_) => Value::Bool(false),
    }
}

/// `realpath($path)`: the whole path with `.` and `..` and links resolved, false when it is not there.
pub fn realpath(a: &[Value]) -> Value {
    match std::fs::canonicalize(path(&arg(a, 0))) {
        Ok(p) => {
            let s = p.to_string_lossy().into_owned();
            Value::from(s.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(s))
        }
        Err(_) => Value::Bool(false),
    }
}

/// `scandir($directory, $sorting_order = 0)`: the names, `.` and `..` with them, sorted.
pub fn scandir(a: &[Value]) -> Value {
    let Ok(rd) = std::fs::read_dir(path(&arg(a, 0))) else { return Value::Bool(false) };
    let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.push(".".into());
    names.push("..".into());
    names.sort();
    if arg(a, 1).int() == 1 {
        names.reverse();
    }
    Value::from(Array::from_values(names.into_iter().map(Value::from)))
}

/// `clearstatcache()`: nothing is kept here to clear.
pub fn clearstatcache(_: &[Value]) -> Value {
    Value::Null
}

/// `sys_get_temp_dir()`, without a slash at the end.
pub fn sys_get_temp_dir(_: &[Value]) -> Value {
    let t = std::env::temp_dir().to_string_lossy().into_owned();
    Value::from(t.trim_end_matches(['/', '\\']).to_string())
}

/// `tempnam($directory, $prefix)`: a new empty file with a name no other has; in the system's
/// folder when the one given is not there.
pub fn tempnam(a: &[Value]) -> Value {
    let mut dir = path(&arg(a, 0));
    if !dir.is_dir() {
        dir = std::env::temp_dir();
    }
    let prefix: String = arg(a, 1).string().chars().take(63).collect();
    for _ in 0..100 {
        let mut r = [0u8; 6];
        crate::secure::random(&mut r);
        let name: String = r.iter().map(|b| (b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"[(*b % 62) as usize]) as char).collect();
        let p = dir.join(format!("{prefix}{name}"));
        if std::fs::OpenOptions::new().write(true).create_new(true).open(&p).is_ok() {
            return Value::from(p.to_string_lossy().into_owned());
        }
    }
    Value::Bool(false)
}

/// Whether a name fits a glob pattern's part (`*`, `?`, `[a-z]`, `[!x]`; `\` takes the next as itself).
fn fits(pat: &[char], name: &[char]) -> bool {
    // iterative, with one place to go back to for the last `*` (no exponential time)
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        let step = if p < pat.len() {
            match pat[p] {
                '*' => {
                    star = Some((p, n));
                    p += 1;
                    continue;
                }
                '?' => Some(p + 1),
                '[' => class(pat, p, name[n]),
                '\\' if p + 1 < pat.len() => (pat[p + 1] == name[n]).then_some(p + 2),
                c => (c == name[n]).then_some(p + 1),
            }
        } else {
            None
        };
        match step {
            Some(np) => {
                p = np;
                n += 1;
            }
            None => match star {
                Some((sp, sn)) => {
                    p = sp + 1;
                    n = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    pat[p..].iter().all(|&c| c == '*')
}

/// `[...]` at `p` against `c`: where the pattern goes on, when it fits.
fn class(pat: &[char], p: usize, c: char) -> Option<usize> {
    let mut i = p + 1;
    let neg = matches!(pat.get(i), Some('!') | Some('^'));
    if neg {
        i += 1;
    }
    let mut hit = false;
    let mut first = true;
    while i < pat.len() && (pat[i] != ']' || first) {
        first = false;
        if i + 2 < pat.len() && pat[i + 1] == '-' && pat[i + 2] != ']' {
            hit |= pat[i] <= c && c <= pat[i + 2];
            i += 3;
        } else {
            hit |= pat[i] == c;
            i += 1;
        }
    }
    if i >= pat.len() {
        // no `]`: the `[` is itself
        return (c == '[').then_some(p + 1);
    }
    (hit != neg).then_some(i + 1)
}

/// `glob($pattern, $flags = 0)`: the paths that fit, sorted; GLOB_ONLYDIR (8192 on Linux,
/// 0x40000000 on Windows' PHP) and GLOB_MARK (2 / 8) as their numbers say.
pub fn glob(a: &[Value]) -> Value {
    let pattern = arg(a, 0).string();
    let flags = arg(a, 1).int();
    let only_dir = flags & (8192 | 0x4000_0000) != 0;
    let abs = pattern.starts_with('/') || Path::new(&pattern).is_absolute();
    let base = if abs { String::new() } else { rt::site_path("").string() };
    // walk part by part; a part without wildcards is joined as it is
    let norm = pattern.replace('\\', "/");
    let parts: Vec<&str> = norm.split('/').collect();
    let mut found: Vec<String> = vec![String::new()];
    for (k, part) in parts.iter().enumerate() {
        let last = k + 1 == parts.len();
        let mut next = Vec::new();
        for f in &found {
            let join = |name: &str| if f.is_empty() && k == 0 { name.to_string() } else { format!("{f}/{name}") };
            if !part.contains(['*', '?', '[']) {
                next.push(join(part));
                continue;
            }
            let dir = if f.is_empty() { if abs { "/".to_string() } else { base.clone() } } else if abs { f.clone() } else { format!("{base}/{f}") };
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            let pat: Vec<char> = part.chars().collect();
            let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| (!n.starts_with('.') || part.starts_with('.')) && fits(&pat, &n.chars().collect::<Vec<_>>())).collect();
            names.sort();
            next.extend(names.iter().map(|n| join(n)));
        }
        if !last {
            // `/tmp/a/*`'s first part is empty: the root, kept (it was dropped as no folder, and
            // every absolute pattern on Linux found nothing; Windows' first part is `C:`)
            next.retain(|f| Path::new(&if !abs { format!("{base}/{f}") } else if f.is_empty() { "/".to_string() } else { f.clone() }).is_dir());
        }
        found = next;
    }
    let real = |f: &String| if abs { PathBuf::from(f) } else { Path::new(&base).join(f) };
    let mut out: Vec<String> = found.into_iter().filter(|f| real(f).exists() && (!only_dir || real(f).is_dir())).collect();
    out.sort();
    out.dedup();
    let mark = flags & 2 != 0 && cfg!(unix) || flags & 8 != 0 && cfg!(windows);
    Value::from(Array::from_values(out.into_iter().map(|f| {
        let d = mark && real(&f).is_dir();
        Value::from(if d { format!("{f}/") } else { f })
    })))
}

// ---- paths as text ------------------------------------------------------------------------

fn is_sep(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// `basename($path, $suffix = "")`.
pub fn basename(a: &[Value]) -> Value {
    Value::from(base_of(&arg(a, 0).string(), &arg(a, 1).string()))
}

fn base_of(p: &str, suffix: &str) -> String {
    let t = p.trim_end_matches(is_sep);
    let b = match t.rfind(is_sep) {
        Some(i) => &t[i + 1..],
        None => t,
    };
    match b.strip_suffix(suffix) {
        Some(s) if !suffix.is_empty() && !s.is_empty() => s.to_string(),
        _ => b.to_string(),
    }
}

/// `dirname($path, $levels = 1)`.
pub fn dirname(a: &[Value]) -> Value {
    let mut p = arg(a, 0).string();
    let levels = if a.len() > 1 { arg(a, 1).int().max(1) } else { 1 };
    for _ in 0..levels {
        p = dir_of(&p);
    }
    Value::from(p)
}

fn dir_of(p: &str) -> String {
    if p.is_empty() {
        return String::new();
    }
    let t = p.trim_end_matches(is_sep);
    if t.is_empty() {
        return p[..1].to_string();
    }
    match t.rfind(is_sep) {
        None => ".".into(),
        Some(i) => {
            let d = t[..i].trim_end_matches(is_sep);
            if d.is_empty() {
                t[..1].to_string()
            } else if cfg!(windows) && d.len() == 2 && d.ends_with(':') {
                format!("{d}{}", &t[i..i + 1])
            } else {
                d.to_string()
            }
        }
    }
}

/// `pathinfo($path, $flags = PATHINFO_ALL)`: dirname (1), basename (2), extension (4), filename (8).
pub fn pathinfo(a: &[Value]) -> Value {
    let p = arg(a, 0).string();
    let flags = if a.len() > 1 { arg(a, 1).int() } else { 15 };
    let base = base_of(&p, "");
    let ext = base.rfind('.').map(|i| base[i + 1..].to_string());
    let fname = match base.rfind('.') {
        Some(i) => base[..i].to_string(),
        None => base.clone(),
    };
    let has_dir = p.contains(is_sep);
    if flags != 15 {
        return match flags {
            1 => Value::from(dir_of(&p)),
            2 => Value::from(base),
            4 => ext.map_or(Value::from(""), Value::from),
            8 => Value::from(fname),
            _ => Value::from(""),
        };
    }
    let mut out = Array::new();
    if has_dir || !p.is_empty() {
        out.set("dirname".into(), Value::from(dir_of(&p)));
    }
    out.set("basename".into(), Value::from(base));
    if let Some(e) = ext {
        out.set("extension".into(), Value::from(e));
    }
    out.set("filename".into(), Value::from(fname));
    Value::from(out)
}
