//! `require`, `include` and their `_once`s for a site converted from PHP (phs_blueprint พ4 ก4.3):
//! the site's PHP files are Rust now, each in a table by its path (`register_files`, written by
//! phs convert), so a path the PHP builds (`PHAI_ROOT . '/src/helpers.php'`) runs that file's
//! Rust; `is_file`, `is_dir` and the directory iterators see those files as if the PHP were still
//! there (php/file.rs, `RecursiveDirectoryIterator` here).
//!
//! A PHP file that is not in the table but on the disk (a site's `config.php`, never converted:
//! it holds passwords, and the site may write it itself) is read when it is included, if it is
//! only values: `<?php return [...];` with strings, numbers, true/false/null, arrays, constants
//! and `.`; anything else is refused with why.
//!
//! What if: `..` and `.` in a path, `\` for `/`, the site's folder written whole or not, a file
//! included twice with `_once` (once a request), one that is not there (`require`: an Error, as
//! PHP's fatal one; `include`: false), a file of values with code in it (refused, never run), a
//! value nested too deep, a directory listed that has both real and converted files (both, each
//! once, in name order).

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

use super::prelude::*;
use super::rt::{self, ClassInfo, Ctx, Method, MethodInfo};

static FILES: OnceLock<HashMap<&'static str, Method>> = OnceLock::new();

/// The site's converted PHP files: (path in the site, what runs when it is included). Once.
pub fn register_files(files: &'static [(&'static str, Method)]) {
    let _ = FILES.set(files.iter().map(|(p, m)| (*p, *m)).collect());
}

fn files() -> Option<&'static HashMap<&'static str, Method>> {
    FILES.get()
}

thread_local! {
    /// The files included with `_once` in this request.
    static ONCE: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// A new request: no file included yet.
pub fn reset() {
    ONCE.with(|o| o.borrow_mut().clear());
}

/// A path as a path in the site (`src/helpers.php`): `\` as `/`, `.` and `..` worked out, the
/// site's folder taken off; None when it is outside the site.
pub fn rel_of(path: &str) -> Option<String> {
    let p = path.replace('\\', "/");
    let root = rt::site_path("").string().replace('\\', "/");
    let root = root.trim_end_matches('/');
    let abs_root = std::fs::canonicalize(if root.is_empty() { "." } else { root }).ok().map(|r| {
        let r = r.to_string_lossy().replace('\\', "/");
        r.trim_start_matches("//?/").trim_end_matches('/').to_string()
    });
    let mut rest: Option<&str> = None;
    for r in [Some(root), abs_root.as_deref()].into_iter().flatten() {
        if !r.is_empty() && r != "." {
            if let Some(x) = p.strip_prefix(r).filter(|x| x.is_empty() || x.starts_with('/')) {
                rest = Some(x);
                break;
            }
        }
    }
    let rest = match rest {
        Some(x) => x.to_string(),
        // relative: from the site's folder
        None if !p.starts_with('/') && !p.get(1..3).is_some_and(|x| x == ":/") => p.clone(),
        None => return None,
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    Some(parts.join("/"))
}

/// Whether a path is one of the site's converted files.
pub fn is_converted_file(path: &str) -> bool {
    files().is_some_and(|f| rel_of(path).is_some_and(|r| f.contains_key(r.as_str())))
}

/// Whether a path is a folder of the site's converted files.
pub fn is_converted_dir(path: &str) -> bool {
    let Some(f) = files() else { return false };
    let Some(r) = rel_of(path) else { return false };
    let head = if r.is_empty() { String::new() } else { format!("{r}/") };
    f.keys().any(|k| k.starts_with(&head))
}

/// `require $path` and the others; `scope`: the includer's variables, as the file leaves them.
pub fn include(kind: &str, path: &Value, scope: &mut Array) -> R {
    let p = path.string();
    let rel = rel_of(&p);
    let once = kind.ends_with("_once");
    let must = kind.starts_with("require");
    let key = rel.clone().unwrap_or_else(|| p.clone());
    if once && ONCE.with(|o| o.borrow().contains(&key)) {
        return Ok(Value::Bool(true));
    }
    if let Some(f) = rel.as_deref().and_then(|r| files().and_then(|f| f.get(r))) {
        if once {
            ONCE.with(|o| o.borrow_mut().insert(key));
        }
        let mut a = [Value::from(scope.clone())];
        let r = f(&Ctx::NONE, &mut a);
        if let Some(s) = a[0].as_array() {
            *scope = s.clone();
        }
        return r;
    }
    let disk = super::file::path(&Value::from(p.as_str()));
    if disk.is_file() {
        if once {
            ONCE.with(|o| o.borrow_mut().insert(key));
        }
        let text = std::fs::read(&disk).map_err(|e| rt::error("Error", &format!("Failed opening '{p}': {e}")))?;
        let dir = disk.parent().map(|d| d.to_string_lossy().replace('\\', "/")).unwrap_or_default();
        return read_values(&text, &dir).map_err(|why| {
            rt::error("Error", &format!("phs: {p} เป็น PHP ที่ไม่ได้แปลง อ่านได้เฉพาะไฟล์ที่มีแต่ค่า ({why}) / is PHP that was not converted; only a file of values is read when it runs ({why})"))
        });
    }
    if must {
        Err(rt::error("Error", &format!("Failed opening required '{p}'")))
    } else {
        Ok(Value::Bool(false))
    }
}

/// What `extract()` gave that is not a variable of the function: kept in `extra` (for a file it
/// includes); the number put there. `flags`: 0 EXTR_OVERWRITE, 1 EXTR_SKIP.
pub fn extract_rest(extra: &mut Array, a: &Array, flags: i64, own: &[&str]) -> Result<i64, Throw> {
    if flags != 0 && flags != 1 {
        return Err(rt::error("Error", "phs: extract() ทำได้แค่ EXTR_OVERWRITE กับ EXTR_SKIP / only EXTR_OVERWRITE and EXTR_SKIP"));
    }
    let mut n = 0;
    for (k, x) in a.iter() {
        let Key::Str(name) = k else { continue };
        let ok = name.chars().next().is_some_and(|c| c == '_' || c.is_alphabetic()) && name.chars().all(|c| c == '_' || c.is_alphanumeric()) && &**name != "this";
        if !ok || own.contains(&&**name) {
            continue;
        }
        if flags == 1 && extra.get(k).is_some_and(|v| !v.is_null()) {
            continue;
        }
        extra.set(k.clone(), x.clone());
        n += 1;
    }
    Ok(n)
}

// ---- a file of values: `<?php return [...];` --------------------------------------------

/// A PHP file that is only values, as its value (what `require` gives). `dir`: its folder
/// (`__DIR__`).
pub fn read_values(text: &[u8], dir: &str) -> Result<Value, String> {
    let mut r = Lit { b: text, i: 0, dir };
    r.space();
    if !r.eat("<?php") {
        return Err("ไม่ได้ขึ้นต้นด้วย <?php / does not start with <?php".into());
    }
    r.space();
    // declare(strict_types=1);
    if r.word_is("declare") {
        while r.i < r.b.len() && r.b[r.i] != b';' {
            r.i += 1;
        }
        r.i += 1;
        r.space();
    }
    if !r.word_is("return") {
        return Err(format!("ที่ {} ไม่ใช่ return / not a return at byte {}", r.i, r.i));
    }
    r.i += 6;
    let v = r.expr(0)?;
    r.space();
    if !r.eat(";") {
        return Err(format!("ไม่มี ; ที่ byte {} / no ; at byte {}", r.i, r.i));
    }
    r.space();
    let _ = r.eat("?>");
    r.space();
    if r.i < r.b.len() {
        return Err(format!("มีโค้ดต่อหลัง return ที่ byte {} / more after the return at byte {}", r.i, r.i));
    }
    Ok(v)
}

struct Lit<'a> {
    b: &'a [u8],
    i: usize,
    dir: &'a str,
}

impl Lit<'_> {
    fn space(&mut self) {
        loop {
            while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            if self.b[self.i..].starts_with(b"//") || self.b[self.i..].starts_with(b"#") && !self.b[self.i..].starts_with(b"#[") {
                while self.i < self.b.len() && self.b[self.i] != b'\n' {
                    self.i += 1;
                }
            } else if self.b[self.i..].starts_with(b"/*") {
                match self.b[self.i + 2..].windows(2).position(|w| w == b"*/") {
                    Some(n) => self.i += n + 4,
                    None => self.i = self.b.len(),
                }
            } else {
                return;
            }
        }
    }

    fn eat(&mut self, t: &str) -> bool {
        if self.b[self.i..].starts_with(t.as_bytes()) {
            self.i += t.len();
            true
        } else {
            false
        }
    }

    fn word_is(&self, w: &str) -> bool {
        let rest = &self.b[self.i..];
        rest.len() >= w.len() && rest[..w.len()].eq_ignore_ascii_case(w.as_bytes()) && !rest.get(w.len()).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
    }

    fn word(&mut self) -> String {
        let s = self.i;
        while self.i < self.b.len() && (self.b[self.i].is_ascii_alphanumeric() || self.b[self.i] == b'_' || self.b[self.i] == b'\\') {
            self.i += 1;
        }
        String::from_utf8_lossy(&self.b[s..self.i]).into_owned()
    }

    /// A value, then `. value` as long as there is one.
    fn expr(&mut self, depth: usize) -> Result<Value, String> {
        let mut v = self.value(depth)?;
        loop {
            self.space();
            if self.b.get(self.i) == Some(&b'.') && !self.b.get(self.i + 1).is_some_and(|c| c.is_ascii_digit()) {
                self.i += 1;
                let w = self.value(depth)?;
                v = v.concat(&w);
            } else {
                return Ok(v);
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<Value, String> {
        if depth > 256 {
            return Err("ซ้อนลึกเกินไป / nested too deep".into());
        }
        self.space();
        let at = self.i;
        let Some(&c) = self.b.get(self.i) else { return Err("ไฟล์จบก่อน / the file ends too soon".into()) };
        match c {
            b'[' => {
                self.i += 1;
                self.items(b']', depth)
            }
            b'\'' => self.single(),
            b'"' => self.double(),
            b'-' | b'+' => {
                self.i += 1;
                let v = self.value(depth + 1)?;
                if !matches!(v, Value::Int(_) | Value::Float(_)) {
                    return Err(format!("{} หน้าสิ่งที่ไม่ใช่ตัวเลขที่ byte {at} / before a value that is not a number", c as char));
                }
                Ok(if c == b'-' { v.neg() } else { v })
            }
            b'0'..=b'9' | b'.' => self.number(),
            _ if self.word_is("array") && {
                let mut j = self.i + 5;
                while self.b.get(j).is_some_and(|c| c.is_ascii_whitespace()) {
                    j += 1;
                }
                self.b.get(j) == Some(&b'(')
            } =>
            {
                while self.b[self.i] != b'(' {
                    self.i += 1;
                }
                self.i += 1;
                self.items(b')', depth)
            }
            c if c.is_ascii_alphabetic() || c == b'_' || c == b'\\' => {
                let w = self.word();
                let bare = w.trim_start_matches('\\');
                match bare.to_ascii_lowercase().as_str() {
                    "true" => Ok(Value::Bool(true)),
                    "false" => Ok(Value::Bool(false)),
                    "null" => Ok(NULL),
                    "__dir__" => Ok(Value::from(self.dir)),
                    _ => {
                        self.space();
                        if matches!(self.b.get(self.i), Some(b'(') | Some(b':')) {
                            return Err(format!("{w}... ที่ byte {at} เป็นโค้ด / is code"));
                        }
                        rt::gconst(bare).map_err(|_| format!("ค่าคงที่ {bare} ไม่มี / no constant {bare}"))
                    }
                }
            }
            _ => Err(format!("'{}' ที่ byte {at} ไม่ใช่ค่า / not a value", c as char)),
        }
    }

    fn items(&mut self, close: u8, depth: usize) -> Result<Value, String> {
        let mut a = Array::new();
        loop {
            self.space();
            if self.b.get(self.i) == Some(&close) {
                self.i += 1;
                return Ok(Value::from(a));
            }
            let first = self.expr(depth + 1)?;
            self.space();
            if self.eat("=>") {
                let v = self.expr(depth + 1)?;
                a.set(Key::of(&first), v);
            } else {
                a.push(first);
            }
            self.space();
            if !self.eat(",") {
                self.space();
                if self.b.get(self.i) != Some(&close) {
                    return Err(format!("ไม่มี , หรือ {} ที่ byte {} / no , or {}", close as char, self.i, close as char));
                }
            }
        }
    }

    fn single(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut out = Vec::new();
        while let Some(&c) = self.b.get(self.i) {
            self.i += 1;
            match c {
                b'\'' => return Ok(Value::from_bytes(out)),
                b'\\' if matches!(self.b.get(self.i), Some(b'\'') | Some(b'\\')) => {
                    out.push(self.b[self.i]);
                    self.i += 1;
                }
                c => out.push(c),
            }
        }
        Err("ข้อความไม่ปิด ' / a string not closed".into())
    }

    fn double(&mut self) -> Result<Value, String> {
        self.i += 1;
        let mut out = Vec::new();
        while let Some(&c) = self.b.get(self.i) {
            self.i += 1;
            match c {
                b'"' => return Ok(Value::from_bytes(out)),
                b'$' if self.b.get(self.i).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_' || *c == b'{') => {
                    return Err("ข้อความ \"...\" ที่มีตัวแปร / a string with a variable in it".into())
                }
                b'{' if self.b.get(self.i) == Some(&b'$') => return Err("ข้อความ \"...\" ที่มีตัวแปร / a string with a variable in it".into()),
                b'\\' => {
                    let Some(&e) = self.b.get(self.i) else { break };
                    self.i += 1;
                    match e {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'v' => out.push(0x0b),
                        b'e' => out.push(0x1b),
                        b'f' => out.push(0x0c),
                        b'0'..=b'7' => {
                            let mut n = (e - b'0') as u32;
                            for _ in 0..2 {
                                match self.b.get(self.i) {
                                    Some(d @ b'0'..=b'7') => {
                                        n = n * 8 + (d - b'0') as u32;
                                        self.i += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(n as u8);
                        }
                        b'x' if self.b.get(self.i).is_some_and(|c| c.is_ascii_hexdigit()) => {
                            let mut n = 0u32;
                            for _ in 0..2 {
                                match self.b.get(self.i) {
                                    Some(d) if d.is_ascii_hexdigit() => {
                                        n = n * 16 + (*d as char).to_digit(16).unwrap_or(0);
                                        self.i += 1;
                                    }
                                    _ => break,
                                }
                            }
                            out.push(n as u8);
                        }
                        b'u' if self.b.get(self.i) == Some(&b'{') => {
                            let end = self.b[self.i..].iter().position(|c| *c == b'}').ok_or("\\u{ ไม่ปิด / not closed")?;
                            let hex = String::from_utf8_lossy(&self.b[self.i + 1..self.i + end]).into_owned();
                            let ch = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or("\\u{} ผิด / wrong")?;
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                            self.i += end + 1;
                        }
                        b'\\' | b'"' | b'$' => out.push(e),
                        other => {
                            out.push(b'\\');
                            out.push(other);
                        }
                    }
                }
                c => out.push(c),
            }
        }
        Err("ข้อความไม่ปิด \" / a string not closed".into())
    }

    fn number(&mut self) -> Result<Value, String> {
        let s = self.i;
        while self.i < self.b.len() && (self.b[self.i].is_ascii_alphanumeric() || matches!(self.b[self.i], b'.' | b'_') || (matches!(self.b[self.i], b'+' | b'-') && matches!(self.b[self.i - 1], b'e' | b'E'))) {
            self.i += 1;
        }
        let t: String = String::from_utf8_lossy(&self.b[s..self.i]).replace('_', "");
        let l = t.to_ascii_lowercase();
        let int = if let Some(h) = l.strip_prefix("0x") {
            i64::from_str_radix(h, 16).ok()
        } else if let Some(b) = l.strip_prefix("0b") {
            i64::from_str_radix(b, 2).ok()
        } else if let Some(o) = l.strip_prefix("0o") {
            i64::from_str_radix(o, 8).ok()
        } else if l.len() > 1 && l.starts_with('0') && l.bytes().all(|c| c.is_ascii_digit()) {
            i64::from_str_radix(&l[1..], 8).ok()
        } else if l.bytes().all(|c| c.is_ascii_digit()) {
            // too big for an int is a float, as PHP
            return Ok(l.parse::<i64>().map(Value::Int).unwrap_or_else(|_| Value::Float(l.parse().unwrap_or(0.0))));
        } else {
            None
        };
        if let Some(n) = int {
            return Ok(Value::Int(n));
        }
        l.parse::<f64>().map(Value::Float).map_err(|_| format!("ตัวเลข {t} ผิด / not a number"))
    }
}

// ---- the folders: SplFileInfo, RecursiveDirectoryIterator, RecursiveIteratorIterator -------

/// What is in a folder: its real files and the site's converted ones, each once, by name:
/// (name, whether it is a folder).
pub fn list_dir(dir: &str) -> Vec<(String, bool)> {
    let mut out: BTreeMap<String, bool> = BTreeMap::new();
    if let Ok(rd) = std::fs::read_dir(super::file::path(&Value::from(dir))) {
        for e in rd.flatten() {
            out.insert(e.file_name().to_string_lossy().into_owned(), e.file_type().is_ok_and(|t| t.is_dir()));
        }
    }
    if let (Some(f), Some(r)) = (files(), rel_of(dir)) {
        let head = if r.is_empty() { String::new() } else { format!("{r}/") };
        for k in f.keys() {
            if let Some(rest) = k.strip_prefix(head.as_str()) {
                match rest.split_once('/') {
                    Some((d, _)) => {
                        out.insert(d.to_string(), true);
                    }
                    None => {
                        out.entry(rest.to_string()).or_insert(false);
                    }
                }
            }
        }
    }
    out.into_iter().collect()
}

const SKIP_DOTS: i64 = 4096;
const CURRENT_AS_PATHNAME: i64 = 32;
const CURRENT_AS_SELF: i64 = 16;
const KEY_AS_FILENAME: i64 = 256;
const LEAVES_ONLY: i64 = 0;
const SELF_FIRST: i64 = 1;
const CHILD_FIRST: i64 = 2;

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(NULL)
}

fn info(path: &str) -> R {
    let o = rt::new_bare("SplFileInfo")?;
    rt::set_prop(&o, "\0path", Value::from(path))?;
    Ok(o)
}

fn path_of(this: &Value) -> String {
    rt::prop(this, "\0path").string()
}

fn fi_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    rt::set_prop(&ctx.this, "\0path", Value::from(arg(a, 0).string().as_str()))
}

fn fi_pathname(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(Value::from(path_of(&ctx.this).as_str()))
}

fn fi_filename(ctx: &Ctx, _: &mut [Value]) -> R {
    let p = path_of(&ctx.this);
    Ok(Value::from(p.rsplit(['/', '\\']).next().unwrap_or("")))
}

fn fi_path(ctx: &Ctx, _: &mut [Value]) -> R {
    let p = path_of(&ctx.this);
    Ok(Value::from(p.rsplit_once(['/', '\\']).map(|(d, _)| d).unwrap_or("")))
}

fn fi_extension(ctx: &Ctx, _: &mut [Value]) -> R {
    let p = path_of(&ctx.this);
    let name = p.rsplit(['/', '\\']).next().unwrap_or("");
    Ok(Value::from(name.rsplit_once('.').map(|(_, x)| x).unwrap_or("")))
}

fn fi_basename(ctx: &Ctx, a: &mut [Value]) -> R {
    let p = path_of(&ctx.this);
    let name = p.rsplit(['/', '\\']).next().unwrap_or("");
    let suffix = arg(a, 0).string();
    Ok(Value::from(if !suffix.is_empty() && name != suffix { name.strip_suffix(suffix.as_str()).unwrap_or(name) } else { name }))
}

fn fi_is_file(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(super::file::is_file(&[Value::from(path_of(&ctx.this).as_str())]))
}

fn fi_is_dir(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(super::file::is_dir(&[Value::from(path_of(&ctx.this).as_str())]))
}

fn fi_real(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(super::file::realpath(&[Value::from(path_of(&ctx.this).as_str())]))
}

fn fi_size(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(super::file::filesize(&[Value::from(path_of(&ctx.this).as_str())]))
}

fn fi_mtime(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(super::file::filemtime(&[Value::from(path_of(&ctx.this).as_str())]))
}

fn rdi_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let dir = arg(a, 0).string();
    if !super::file::is_dir(&[Value::from(dir.as_str())]).truthy() {
        return Err(rt::error("UnexpectedValueException", &format!("RecursiveDirectoryIterator::__construct({dir}): Failed to open directory: No such file or directory")));
    }
    rt::set_prop(&ctx.this, "\0path", Value::from(dir.trim_end_matches(['/', '\\'])))?;
    // FilesystemIterator's own default is SKIP_DOTS; RecursiveDirectoryIterator's is not
    let flags = if a.len() > 1 { arg(a, 1).int() } else { 0 };
    rt::set_prop(&ctx.this, "\0flags", Value::Int(flags))
}

fn fsi_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let mut b = [arg(a, 0), Value::Int(if a.len() > 1 { arg(a, 1).int() } else { SKIP_DOTS })];
    rdi_construct(ctx, &mut b)
}

/// One folder's entries as the iterator gives them: (key, current, path, is a folder).
fn entries(this: &Value) -> Result<Vec<(Value, Value, String, bool)>, Throw> {
    let dir = path_of(this);
    let flags = rt::prop(this, "\0flags").int();
    let mut list = Vec::new();
    if flags & SKIP_DOTS == 0 {
        list.push((".".to_string(), true));
        list.push(("..".to_string(), true));
    }
    list.extend(list_dir(&dir));
    let mut out = Vec::with_capacity(list.len());
    for (name, is_dir) in list {
        let p = format!("{dir}/{name}");
        let key = if flags & KEY_AS_FILENAME != 0 { Value::from(name.as_str()) } else { Value::from(p.as_str()) };
        let cur = if flags & CURRENT_AS_PATHNAME != 0 {
            Value::from(p.as_str())
        } else if flags & CURRENT_AS_SELF != 0 {
            let o = rt::new_bare(rt::class_name_of(this).as_str())?;
            rt::set_prop(&o, "\0path", Value::from(p.as_str()))?;
            rt::set_prop(&o, "\0flags", Value::Int(flags))?;
            o
        } else {
            info(&p)?
        };
        out.push((key, cur, p, is_dir && name != "." && name != ".."));
    }
    Ok(out)
}

fn rdi_iterator(ctx: &Ctx, _: &mut [Value]) -> R {
    let mut a = Array::new();
    for (k, v, _, _) in entries(&ctx.this)? {
        a.set(Key::of(&k), v);
    }
    Ok(Value::from(a))
}

fn rii_construct(ctx: &Ctx, a: &mut [Value]) -> R {
    let inner = arg(a, 0);
    if !rt::instance_of(&inner, "RecursiveDirectoryIterator") {
        return Err(rt::error("Error", "phs: RecursiveIteratorIterator ทำได้กับ RecursiveDirectoryIterator / only over a RecursiveDirectoryIterator"));
    }
    rt::set_prop(&ctx.this, "\0inner", inner)?;
    rt::set_prop(&ctx.this, "\0mode", Value::Int(arg(a, 1).int()))
}

fn walk(it: &Value, mode: i64, out: &mut Array, depth: usize) -> Result<(), Throw> {
    if depth > 128 {
        return Ok(());
    }
    let flags = rt::prop(it, "\0flags");
    for (k, v, p, is_dir) in entries(it)? {
        if !is_dir {
            out.set(Key::of(&k), v);
            continue;
        }
        if mode == SELF_FIRST {
            out.set(Key::of(&k), v.clone());
        }
        let child = rt::new_bare("RecursiveDirectoryIterator")?;
        rt::set_prop(&child, "\0path", Value::from(p.as_str()))?;
        rt::set_prop(&child, "\0flags", flags.clone())?;
        walk(&child, mode, out, depth + 1)?;
        if mode == CHILD_FIRST {
            out.set(Key::of(&k), v);
        }
    }
    Ok(())
}

fn rii_iterator(ctx: &Ctx, _: &mut [Value]) -> R {
    let mut out = Array::new();
    let mode = rt::prop(&ctx.this, "\0mode").int();
    walk(&rt::prop(&ctx.this, "\0inner"), if matches!(mode, SELF_FIRST | CHILD_FIRST) { mode } else { LEAVES_ONLY }, &mut out, 0)?;
    Ok(Value::from(out))
}

fn rii_inner(ctx: &Ctx, _: &mut [Value]) -> R {
    Ok(rt::prop(&ctx.this, "\0inner"))
}

fn fs_consts(n: &str) -> Option<R> {
    Some(Ok(Value::Int(match n {
        "CURRENT_AS_PATHNAME" => CURRENT_AS_PATHNAME,
        "CURRENT_AS_FILEINFO" => 0,
        "CURRENT_AS_SELF" => CURRENT_AS_SELF,
        "CURRENT_MODE_MASK" => 240,
        "KEY_AS_PATHNAME" => 0,
        "KEY_AS_FILENAME" => KEY_AS_FILENAME,
        "FOLLOW_SYMLINKS" => 512,
        "KEY_MODE_MASK" => 3840,
        "NEW_CURRENT_AND_KEY" => 256,
        "SKIP_DOTS" => SKIP_DOTS,
        "UNIX_PATHS" => 8192,
        _ => return None,
    })))
}

fn rii_consts(n: &str) -> Option<R> {
    Some(Ok(Value::Int(match n {
        "LEAVES_ONLY" => LEAVES_ONLY,
        "SELF_FIRST" => SELF_FIRST,
        "CHILD_FIRST" => CHILD_FIRST,
        "CATCH_GET_CHILD" => 16,
        _ => return None,
    })))
}

fn no_consts(_: &str) -> Option<R> {
    None
}

fn no_props(_: &Value) -> R {
    Ok(NULL)
}

macro_rules! m {
    ($lower:expr, $name:expr, $code:expr) => {
        MethodInfo { lower: $lower, name: $name, code: $code, flags: 0, by_ref: &[], params: &[], attrs: &[] }
    };
}

const fn class(name: &'static str, parent: Option<&'static str>, interfaces: &'static [&'static str], methods: &'static [MethodInfo], consts: fn(&str) -> Option<R>) -> ClassInfo {
    ClassInfo { name, parent, interfaces, interface: false, methods, consts, props: no_props, statics: |_| None, attrs: &[], hidden: &["\0path", "\0flags", "\0inner", "\0mode"] }
}

const FILE_INFO: &[MethodInfo] = &[
    m!("__construct", "__construct", fi_construct),
    m!("getpathname", "getPathname", fi_pathname),
    m!("getfilename", "getFilename", fi_filename),
    m!("getpath", "getPath", fi_path),
    m!("getextension", "getExtension", fi_extension),
    m!("getbasename", "getBasename", fi_basename),
    m!("isfile", "isFile", fi_is_file),
    m!("isdir", "isDir", fi_is_dir),
    m!("getrealpath", "getRealPath", fi_real),
    m!("getsize", "getSize", fi_size),
    m!("getmtime", "getMTime", fi_mtime),
    m!("__tostring", "__toString", fi_pathname),
];

/// SPL's file classes, chained into rt's table.
pub static CLASSES: &[ClassInfo] = &[
    class("SplFileInfo", None, &["Stringable"], FILE_INFO, no_consts),
    class("DirectoryIterator", Some("SplFileInfo"), &["IteratorAggregate"], &[m!("__construct", "__construct", rdi_construct), m!("getiterator", "getIterator", rdi_iterator)], no_consts),
    class("FilesystemIterator", Some("DirectoryIterator"), &[], &[m!("__construct", "__construct", fsi_construct)], fs_consts),
    class("RecursiveDirectoryIterator", Some("FilesystemIterator"), &[], &[m!("__construct", "__construct", rdi_construct)], fs_consts),
    class(
        "RecursiveIteratorIterator",
        None,
        &["IteratorAggregate"],
        &[m!("__construct", "__construct", rii_construct), m!("getiterator", "getIterator", rii_iterator), m!("getinneriterator", "getInnerIterator", rii_inner)],
        rii_consts,
    ),
];
