//! phs as PHP's server side for a site converted from PHP (phs_blueprint พ4 ก4.3): one request in,
//! PHP's superglobals from it, `header()` `http_response_code()` `setcookie()`, sessions kept as
//! PHP keeps them, the handler `set_exception_handler` gave, and one answer out (status, fields,
//! every byte echoed).
//!
//! The converted site's page calls [`begin`], runs the site's own entry (`public/index.php`), then
//! [`finish`] (an exception nothing caught goes to the site's handler, else a 500).
//!
//! Sessions: a file `sess_<id>` in the site's data folder (`$PHS_DATA/sessions`, else
//! `data/sessions`), `$_SESSION` written in PHP's own "php" handler format (serial.rs), so a PHP
//! site's sessions and these read each other. What if:
//! - two requests of one visitor at once (a page and its AJAX): PHP locks the file for the
//!   request; here a session is held by one request at a time too ([`Held`]), the second waits
//!   (30 s at most, then it goes on with what is there, as a stuck lock must not stop a site);
//! - an id nobody gave (strict mode, PHP's `session.use_strict_mode`): never used, a new one made;
//! - an id with odd characters, or very long: refused the same way (`[A-Za-z0-9,-]`, 22-256);
//! - old sessions: removed when older than `session.gc_maxlifetime` (1,440 s unless the site says),
//!   looked for at most once a minute, not on every request;
//! - a write that fails halfway (full disk): written to a new file then renamed, the old one stays;
//! - a request that throws or exits: the session is still written, as PHP writes it at the end.

use super::prelude::*;
use super::{rt, serial, text};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

/// One request as the server read it.
#[derive(Debug, Clone, Default)]
pub struct Incoming {
    pub method: String,
    /// The target as sent, still percent-encoded: `/phai/x?a=1`.
    pub target: String,
    /// What follows `?`, as sent.
    pub query: String,
    /// The form's fields, decoded (urlencoded or multipart).
    pub form: Vec<(String, String)>,
    /// Field names in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub remote: String,
    pub https: bool,
    /// The site's entry as its web server named it: `/index.php`.
    pub script: String,
    /// The folder the PHP site's `public/` was: `$_SERVER['DOCUMENT_ROOT']`.
    pub root: String,
}

/// The answer: status, fields, body.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outgoing {
    pub status: u16,
    pub fields: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Default)]
struct State {
    status: u16,
    fields: Vec<(String, String)>,
    exception_handler: Option<Value>,
    session: Session,
}

struct Session {
    name: String,
    id: String,
    active: bool,
    /// The cookie to send: when the id is new.
    send_cookie: bool,
    lifetime: i64,
    path: String,
    domain: String,
    secure: bool,
    httponly: bool,
    samesite: String,
    /// The id this request holds ([`Held`]).
    held: Option<String>,
    /// What was read: written back only when `$_SESSION` changed (or its id did).
    read: Vec<u8>,
}

impl Default for Session {
    fn default() -> Session {
        Session { name: "PHPSESSID".into(), id: String::new(), active: false, send_cookie: false, lifetime: 0, path: "/".into(), domain: String::new(), secure: false, httponly: false, samesite: String::new(), held: None, read: Vec::new() }
    }
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The ids a request holds now, across the server's threads.
struct Held {
    ids: Mutex<HashSet<String>>,
    freed: Condvar,
}

fn held() -> &'static Held {
    static H: OnceLock<Held> = OnceLock::new();
    H.get_or_init(|| Held { ids: Mutex::new(HashSet::new()), freed: Condvar::new() })
}

fn hold(id: &str) {
    let h = held();
    let mut ids = h.ids.lock().unwrap_or_else(|e| e.into_inner());
    let until = Instant::now() + Duration::from_secs(30);
    while ids.contains(id) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return; // held too long by another: go on without holding it, never stuck
        }
        ids = h.freed.wait_timeout(ids, left).unwrap_or_else(|e| e.into_inner()).0;
    }
    ids.insert(id.to_string());
}

fn release(id: &str) {
    let h = held();
    h.ids.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    h.freed.notify_all();
}

/// A new request: everything of the last one gone, PHP's superglobals from this one.
pub fn begin(req: &Incoming) {
    rt::begin_request();
    text::ini_reset();
    super::mbregex::reset();
    super::file::set_input(req.body.clone());
    STATE.with(|s| *s.borrow_mut() = State { status: 200, ..Default::default() });

    let get = Value::from(text::parse_query(req.query.as_bytes()));
    let ctype = header_of(req, "content-type").unwrap_or_default().to_ascii_lowercase();
    // `$_POST` from a form only (urlencoded or multipart), as PHP: a JSON body stays in php://input
    let post = if ctype.starts_with("application/x-www-form-urlencoded") {
        Value::from(text::parse_query(&req.body))
    } else if ctype.starts_with("multipart/form-data") {
        let q: Vec<String> = req.form.iter().map(|(k, v)| format!("{}={}", enc(k), enc(v))).collect();
        Value::from(text::parse_query(q.join("&").as_bytes()))
    } else {
        Value::from(Array::new())
    };
    let mut cookies = Array::new();
    for h in req.headers.iter().filter(|(n, _)| n == "cookie") {
        for part in h.1.split(';') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let k = k.trim();
            if k.is_empty() {
                continue;
            }
            let key = Key::of(&Value::from(k));
            // the first of a name wins, as PHP's
            if cookies.get(&key).is_none() {
                cookies.set(key, Value::from_bytes(text::url_decode(v.trim().as_bytes(), true)));
            }
        }
    }
    let mut request = match &get {
        Value::Array(a) => (**a).clone(),
        _ => Array::new(),
    };
    if let Value::Array(p) = &post {
        for (k, v) in p.iter() {
            request.set(k.clone(), v.clone());
        }
    }

    let mut server = Array::new();
    let mut put = |k: &str, v: Value| server.set(Key::of(&Value::from(k)), v);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let host = header_of(req, "host").unwrap_or_default();
    // `host:8080`, `[::1]:8080`, `[::1]`, `host`
    let (name, port) = match host.rfind(':').filter(|&i| {
        let p = &host[i + 1..];
        !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) && (!host.starts_with('[') || host[..i].ends_with(']'))
    }) {
        Some(i) => (host[..i].to_string(), host[i + 1..].to_string()),
        None => (host.clone(), if req.https { "443".into() } else { "80".into() }),
    };
    put("REQUEST_METHOD", Value::from(req.method.as_str()));
    put("REQUEST_URI", Value::from(req.target.as_str()));
    put("QUERY_STRING", Value::from(req.query.as_str()));
    put("SCRIPT_NAME", Value::from(req.script.as_str()));
    put("PHP_SELF", Value::from(req.script.as_str()));
    put("SCRIPT_FILENAME", Value::from(format!("{}{}", req.root, req.script)));
    put("DOCUMENT_ROOT", Value::from(req.root.as_str()));
    put("REMOTE_ADDR", Value::from(req.remote.as_str()));
    put("SERVER_NAME", Value::from(name));
    put("SERVER_PORT", Value::from(port));
    put("SERVER_PROTOCOL", Value::from("HTTP/1.1"));
    put("SERVER_SOFTWARE", Value::from("phs"));
    put("GATEWAY_INTERFACE", Value::from("CGI/1.1"));
    put("REQUEST_TIME", Value::Int(now.as_secs() as i64));
    put("REQUEST_TIME_FLOAT", Value::Float(now.as_secs_f64()));
    if req.https {
        put("HTTPS", Value::from("on"));
    }
    for (n, v) in &req.headers {
        let up = n.to_ascii_uppercase().replace('-', "_");
        match up.as_str() {
            "CONTENT_TYPE" | "CONTENT_LENGTH" => put(&up, Value::from(v.as_str())),
            _ => put(&format!("HTTP_{up}"), Value::from(v.as_str())),
        }
    }

    rt::cell_set("_GET", get);
    rt::cell_set("_POST", post);
    rt::cell_set("_COOKIE", Value::from(cookies));
    rt::cell_set("_REQUEST", Value::from(request));
    rt::cell_set("_SERVER", Value::from(server));
    rt::cell_set("_FILES", Value::from(Array::new()));
    rt::cell_set("_ENV", Value::from(Array::new()));
}

fn header_of(req: &Incoming, name: &str) -> Option<String> {
    req.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone())
}

fn enc(s: &str) -> String {
    super::f::url_bytes(s.as_bytes(), false)
}

/// One request through a PHP site's front controller, as PHP's web server runs it: [`begin`], the
/// file `entry` of the site (`public/index.php`, converted: include.rs's table) required at the
/// top, [`finish`]. What a page converted from PHP answers with (`pages/[...path].rs`).
pub fn serve(req: &Incoming, entry: &str) -> Outgoing {
    begin(req);
    let mut scope = Array::new();
    let t = super::include::include("require", &rt::site_path(entry), &mut scope).err();
    let out = finish(t);
    drop(scope);
    rt::end_request();
    out
}

// ---- the command line ---------------------------------------------------------------------

static CLI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `PHP_SAPI`, `php_sapi_name()`: `cli` for a command-line script, else `fpm-fcgi` (phs answers the
/// web as PHP-FPM does: a site that refuses `cli` on the web is right to).
pub fn sapi_name() -> &'static str {
    if CLI.load(std::sync::atomic::Ordering::Relaxed) { "cli" } else { "fpm-fcgi" }
}

/// `php_sapi_name()`.
pub fn php_sapi_name(_: &[Value]) -> Value {
    Value::from(sapi_name())
}

/// The program's arguments when they ask for a command-line script (`<site> cli bin/phai demo`):
/// `ready` makes the site's code known, the script runs, and its status comes back. None when the
/// program was not asked for one (it is the web server then).
pub fn cli_from_args(ready: impl FnOnce()) -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) != Some("cli") {
        return None;
    }
    let Some(entry) = args.get(1) else {
        eprintln!("phs: cli SCRIPT [ARGUMENTS...]: which of the site's command-line scripts (bin/phai, ...)");
        return Some(2);
    };
    // the site's folder: where it is run from, or PHS_ROOT
    let root = std::env::var("PHS_ROOT").ok().filter(|r| !r.is_empty()).unwrap_or_else(|| ".".into());
    let root = std::fs::canonicalize(&root).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or(root);
    rt::set_root(root.trim_start_matches("//?/"));
    ready();
    Some(cli(entry.trim_start_matches("./"), &args[2..]))
}

/// One command-line script of the site run as `php SCRIPT ARGS...` runs it: `$argv`, `$argc`,
/// `$_SERVER` with the environment, what it echoes on stdout, an exception nothing caught on
/// stderr with status 255 (as PHP), else the status `exit()` gave.
pub fn cli(entry: &str, args: &[String]) -> i32 {
    CLI.store(true, std::sync::atomic::Ordering::Relaxed);
    rt::begin_request();
    text::ini_reset();
    super::mbregex::reset();
    STATE.with(|s| *s.borrow_mut() = State { status: 200, ..Default::default() });
    let argv: Vec<Value> = std::iter::once(entry.to_string()).chain(args.iter().cloned()).map(Value::from).collect();
    let argc = Value::Int(argv.len() as i64);
    let argv = Value::from(Array::from_values(argv));
    let mut server = Array::new();
    for (k, v) in std::env::vars() {
        server.set(Key::of(&Value::from(k.as_str())), Value::from(v));
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let file = rt::site_path(entry).string();
    for (k, v) in [("PHP_SELF", Value::from(entry)), ("SCRIPT_NAME", Value::from(entry)), ("SCRIPT_FILENAME", Value::from(file.as_str())), ("PATH_TRANSLATED", Value::from(file.as_str())), ("DOCUMENT_ROOT", Value::from("")), ("REQUEST_TIME", Value::Int(now.as_secs() as i64)), ("REQUEST_TIME_FLOAT", Value::Float(now.as_secs_f64())), ("argv", argv.clone()), ("argc", argc.clone())] {
        server.set(Key::of(&Value::from(k)), v);
    }
    for g in ["_GET", "_POST", "_COOKIE", "_REQUEST", "_FILES", "_ENV"] {
        rt::cell_set(g, Value::from(Array::new()));
    }
    rt::cell_set("_SERVER", Value::from(server));
    rt::cell_set("argv", argv.clone());
    rt::cell_set("argc", argc.clone());
    let mut scope = Array::new();
    scope.set(Key::of(&Value::from("argv")), argv);
    scope.set(Key::of(&Value::from("argc")), argc);
    let t = super::include::include("require", &rt::site_path(entry), &mut scope).err();
    let mut status = rt::take_exit_status();
    if let Some(t) = t.filter(|t| !rt::is_exit(t)) {
        let handler = STATE.with(|s| s.borrow_mut().exception_handler.take());
        let handled = handler.is_some_and(|h| match rt::invoke(&h, &mut [t.0.clone()]) {
            Ok(_) => true,
            Err(t2) => rt::is_exit(&t2),
        });
        if !handled {
            use std::io::Write;
            let pending = rt::take_output_bytes();
            let _ = std::io::stdout().write_all(&pending);
            let _ = std::io::stdout().flush();
            eprintln!("PHP Fatal error:  Uncaught {}: {} in {file}", t.class(), t.message());
            status = 255;
        }
    }
    drop(scope);
    {
        use std::io::Write;
        let rest = rt::take_output_bytes();
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(&rest);
        let _ = out.flush();
    }
    rt::end_request();
    status
}

/// The end of the request: `t` an exception nothing caught (the site's handler gets it, else a
/// 500 with its message, as PHP with display_errors off sends an empty 500), the session written,
/// the answer taken.
pub fn finish(t: Option<Throw>) -> Outgoing {
    if let Some(t) = t.filter(|t| !rt::is_exit(t)) {
        let handler = STATE.with(|s| s.borrow_mut().exception_handler.take());
        let handled = match handler {
            Some(h) => match rt::invoke(&h, &mut [t.0.clone()]) {
                Ok(_) => true,
                Err(t2) => {
                    if !rt::is_exit(&t2) {
                        eprintln!("phs: the exception handler threw: {}", t2.message());
                        fail(&t2);
                    }
                    true
                }
            },
            None => false,
        };
        if !handled {
            eprintln!("phs: uncaught {}: {}", t.class(), t.message());
            fail(&t);
        }
    }
    session_write_close(&[]);
    let body = rt::take_output_bytes();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let mut fields = std::mem::take(&mut s.fields);
        if !fields.iter().any(|(n, _)| n.eq_ignore_ascii_case("content-type")) {
            fields.push(("Content-Type".into(), "text/html; charset=UTF-8".into()));
        }
        Outgoing { status: s.status, fields, body }
    })
}

/// What an uncaught exception leaves: a 500, the output so far thrown away.
fn fail(_t: &Throw) {
    let _ = rt::take_output_bytes();
    STATE.with(|s| s.borrow_mut().status = 500);
}

// ---- header(), http_response_code(), setcookie() --------------------------------------------

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or(NULL)
}

/// `header($line, $replace = true, $code = 0)`.
pub fn header(a: &[Value]) -> Value {
    let line = arg(a, 0).to_string();
    let replace = a.get(1).is_none_or(Value::truthy);
    let code = arg(a, 2).int();
    // a field may not carry a line break (PHP refuses it: "Header may not contain more than a single header")
    if line.contains(['\r', '\n']) {
        return NULL;
    }
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if let Some(rest) = line.strip_prefix("HTTP/") {
            if let Some(c) = rest.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()) {
                s.status = c;
            }
            return;
        }
        let Some((name, value)) = line.split_once(':') else { return };
        let (name, value) = (name.trim().to_string(), value.trim().to_string());
        if name.is_empty() {
            return;
        }
        if replace {
            s.fields.retain(|(n, _)| !n.eq_ignore_ascii_case(&name));
        }
        if name.eq_ignore_ascii_case("location") && code == 0 && s.status != 201 && !(300..400).contains(&s.status) {
            s.status = 302;
        }
        s.fields.push((name, value));
        if (100..600).contains(&code) {
            s.status = code as u16;
        }
    });
    NULL
}

/// `header_remove($name = null)`.
pub fn header_remove(a: &[Value]) -> Value {
    let name = a.first().filter(|v| !matches!(v, Value::Null)).map(|v| v.to_string());
    STATE.with(|s| match name {
        Some(n) => s.borrow_mut().fields.retain(|(f, _)| !f.eq_ignore_ascii_case(&n)),
        None => s.borrow_mut().fields.clear(),
    });
    NULL
}

/// `headers_list()`.
pub fn headers_list(_: &[Value]) -> Value {
    STATE.with(|s| Value::from(Array::from_values(s.borrow().fields.iter().map(|(n, v)| Value::from(format!("{n}: {v}"))).collect::<Vec<_>>())))
}

/// `headers_sent()`: false, the whole answer is kept until the end and sent then.
pub fn headers_sent(_: &[Value]) -> Value {
    Value::Bool(false)
}

/// `http_response_code($code = 0)`: the one before; a new one when given.
pub fn http_response_code(a: &[Value]) -> Value {
    let code = arg(a, 0).int();
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let old = s.status;
        if (100..600).contains(&code) {
            s.status = code as u16;
        }
        Value::Int(old as i64)
    })
}

/// `Expires`'s form: `Thu, 01 Jan 1970 00:00:01 GMT`.
fn http_date(t: i64) -> String {
    text::gmdate(&[Value::from("D, d M Y H:i:s \\G\\M\\T"), Value::Int(t)]).to_string()
}

fn now() -> i64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `setcookie($name, $value = "", $expires_or_options = 0, $path, $domain, $secure, $httponly)`;
/// `setrawcookie` with `raw` (the value not encoded).
fn cookie(a: &[Value], raw: bool) -> Value {
    let name = arg(a, 0).to_string();
    if name.is_empty() || name.contains(['=', ',', ';', ' ', '\t', '\r', '\n', '\u{b}', '\u{c}']) {
        return Value::Bool(false);
    }
    let value = arg(a, 1).bytes().into_owned();
    let (mut expires, mut path, mut domain, mut secure, mut httponly, mut samesite) = (0i64, String::new(), String::new(), false, false, String::new());
    match arg(a, 2) {
        Value::Array(o) => {
            for (k, v) in o.iter() {
                match k.to_string().to_ascii_lowercase().as_str() {
                    "expires" => expires = v.int(),
                    "path" => path = v.to_string(),
                    "domain" => domain = v.to_string(),
                    "secure" => secure = v.truthy(),
                    "httponly" => httponly = v.truthy(),
                    "samesite" => samesite = v.to_string(),
                    _ => {}
                }
            }
        }
        e => {
            expires = e.int();
            path = arg(a, 3).to_string();
            domain = arg(a, 4).to_string();
            secure = arg(a, 5).truthy();
            httponly = arg(a, 6).truthy();
        }
    }
    let mut c = if value.is_empty() {
        // PHP deletes a cookie by sending it gone a year and a second ago
        format!("{name}=deleted; expires={}; Max-Age=0", http_date(1))
    } else {
        let v = if raw { String::from_utf8_lossy(&value).into_owned() } else { super::f::url_bytes(&value, false) };
        let mut c = format!("{name}={v}");
        if expires > 0 {
            c.push_str(&format!("; expires={}; Max-Age={}", http_date(expires), (expires - now()).max(0)));
        }
        c
    };
    for (k, v) in [("path", &path), ("domain", &domain)] {
        if !v.is_empty() {
            c.push_str(&format!("; {k}={v}"));
        }
    }
    if secure {
        c.push_str("; secure");
    }
    if httponly {
        c.push_str("; HttpOnly");
    }
    if !samesite.is_empty() {
        c.push_str(&format!("; SameSite={samesite}"));
    }
    STATE.with(|s| s.borrow_mut().fields.push(("Set-Cookie".into(), c)));
    Value::Bool(true)
}

pub fn setcookie(a: &[Value]) -> Value {
    cookie(a, false)
}

pub fn setrawcookie(a: &[Value]) -> Value {
    cookie(a, true)
}

/// `set_exception_handler($callback)`: the one before.
pub fn set_exception_handler(a: &[Value]) -> Value {
    let h = arg(a, 0);
    let h = (!matches!(h, Value::Null)).then_some(h);
    STATE.with(|s| std::mem::replace(&mut s.borrow_mut().exception_handler, h)).unwrap_or(NULL)
}

/// `restore_exception_handler()`.
pub fn restore_exception_handler(_: &[Value]) -> Value {
    STATE.with(|s| s.borrow_mut().exception_handler = None);
    Value::Bool(true)
}

// ---- sessions --------------------------------------------------------------------------------

fn folder() -> PathBuf {
    let data = std::env::var_os("PHS_DATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(rt::site_path("data").to_string()));
    data.join("sessions")
}

fn valid_id(id: &str) -> bool {
    (22..=256).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == ',' || c == '-')
}

fn new_id() -> String {
    let mut b = [0u8; 20];
    super::hash::fill(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn file_of(id: &str) -> PathBuf {
    folder().join(format!("sess_{id}"))
}

fn lifetime() -> u64 {
    text::ini("session.gc_maxlifetime").and_then(|v| v.trim().parse().ok()).filter(|&n: &u64| n > 0).unwrap_or(1440)
}

/// Old sessions removed, at most once a minute for the whole server.
fn sweep() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
            return;
        }
        *last = Some(Instant::now());
    }
    let max = Duration::from_secs(lifetime());
    let Ok(dir) = std::fs::read_dir(folder()) else { return };
    for e in dir.flatten() {
        let name = e.file_name();
        if !name.to_string_lossy().starts_with("sess_") {
            continue;
        }
        let old = e.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age > max);
        if old {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// `session_start($options = [])`.
pub fn session_start(a: &[Value]) -> Value {
    if STATE.with(|s| s.borrow().session.active) {
        return Value::Bool(true);
    }
    if let Value::Array(o) = arg(a, 0) {
        for (k, v) in o.iter() {
            text::ini_set(&[Value::from(format!("session.{k}")), v.clone()]);
        }
    }
    sweep();
    let name = STATE.with(|s| s.borrow().session.name.clone());
    let given = STATE.with(|s| s.borrow().session.id.clone());
    let from_cookie = rt::cell("_COOKIE").at(name.as_str()).to_string();
    let mut id = if !given.is_empty() { given.clone() } else { from_cookie.clone() };
    let mut fresh = false;
    // strict: an id is used only when this server gave it (its file is there)
    if !valid_id(&id) || (given.is_empty() && !file_of(&id).is_file()) {
        id = new_id();
        fresh = true;
    }
    hold(&id);
    let read = std::fs::read(file_of(&id)).unwrap_or_default();
    let data = serial::session_decode(&read).unwrap_or_default();
    rt::cell_set("_SESSION", Value::from(data));
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let ss = &mut s.session;
        ss.id = id.clone();
        ss.active = true;
        ss.held = Some(id);
        ss.read = read;
        ss.send_cookie = fresh || from_cookie != ss.id;
    });
    if STATE.with(|s| s.borrow().session.send_cookie) {
        send_session_cookie();
    }
    Value::Bool(true)
}

fn send_session_cookie() {
    let (name, id, lifetime, path, domain, secure, httponly, samesite) = STATE.with(|s| {
        let s = s.borrow();
        let ss = &s.session;
        (ss.name.clone(), ss.id.clone(), ss.lifetime, ss.path.clone(), ss.domain.clone(), ss.secure, ss.httponly, ss.samesite.clone())
    });
    let mut o = Array::new();
    let mut put = |k: &str, v: Value| o.set(Key::of(&Value::from(k)), v);
    put("expires", Value::Int(if lifetime > 0 { now() + lifetime } else { 0 }));
    put("path", Value::from(path));
    put("domain", Value::from(domain));
    put("secure", Value::Bool(secure));
    put("httponly", Value::Bool(httponly));
    put("samesite", Value::from(samesite));
    STATE.with(|s| s.borrow_mut().fields.retain(|(n, v)| !(n == "Set-Cookie" && v.starts_with(&format!("{name}=")))));
    cookie(&[Value::from(name), Value::from(id), Value::from(o)], true);
}

/// `session_status()`: 1 none, 2 active (PHP_SESSION_NONE, PHP_SESSION_ACTIVE).
pub fn session_status(_: &[Value]) -> Value {
    Value::Int(if STATE.with(|s| s.borrow().session.active) { 2 } else { 1 })
}

/// `session_name($name = null)`: the one before.
pub fn session_name(a: &[Value]) -> Value {
    let new = a.first().filter(|v| !matches!(v, Value::Null)).map(|v| v.to_string());
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let old = s.session.name.clone();
        if let Some(n) = new.filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')) {
            if !s.session.active {
                s.session.name = n;
            }
        }
        Value::from(old)
    })
}

/// `session_id($id = null)`: the one now (empty when none).
pub fn session_id(a: &[Value]) -> Value {
    let new = a.first().filter(|v| !matches!(v, Value::Null)).map(|v| v.to_string());
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let old = s.session.id.clone();
        if let Some(n) = new.filter(|n| valid_id(n)) {
            if !s.session.active {
                s.session.id = n;
            }
        }
        Value::from(old)
    })
}

/// `session_set_cookie_params($options)` or `($lifetime, $path, $domain, $secure, $httponly)`.
pub fn session_set_cookie_params(a: &[Value]) -> Value {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let ss = &mut s.session;
        match arg(a, 0) {
            Value::Array(o) => {
                for (k, v) in o.iter() {
                    match k.to_string().to_ascii_lowercase().as_str() {
                        "lifetime" => ss.lifetime = v.int(),
                        "path" => ss.path = v.to_string(),
                        "domain" => ss.domain = v.to_string(),
                        "secure" => ss.secure = v.truthy(),
                        "httponly" => ss.httponly = v.truthy(),
                        "samesite" => ss.samesite = v.to_string(),
                        _ => {}
                    }
                }
            }
            l => {
                ss.lifetime = l.int();
                if a.len() > 1 {
                    ss.path = arg(a, 1).to_string();
                }
                if a.len() > 2 {
                    ss.domain = arg(a, 2).to_string();
                }
                if a.len() > 3 {
                    ss.secure = arg(a, 3).truthy();
                }
                if a.len() > 4 {
                    ss.httponly = arg(a, 4).truthy();
                }
            }
        }
    });
    Value::Bool(true)
}

/// `session_get_cookie_params()`.
pub fn session_get_cookie_params(_: &[Value]) -> Value {
    STATE.with(|s| {
        let s = s.borrow();
        let ss = &s.session;
        let mut o = Array::new();
        let mut put = |k: &str, v: Value| o.set(Key::of(&Value::from(k)), v);
        put("lifetime", Value::Int(ss.lifetime));
        put("path", Value::from(ss.path.as_str()));
        put("domain", Value::from(ss.domain.as_str()));
        put("secure", Value::Bool(ss.secure));
        put("httponly", Value::Bool(ss.httponly));
        put("samesite", Value::from(ss.samesite.as_str()));
        Value::from(o)
    })
}

/// `session_regenerate_id($delete_old = false)`: the same `$_SESSION` under a new id.
pub fn session_regenerate_id(a: &[Value]) -> Value {
    if !STATE.with(|s| s.borrow().session.active) {
        return Value::Bool(false);
    }
    let delete = arg(a, 0).truthy();
    let id = new_id();
    hold(&id);
    let old = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let ss = &mut s.session;
        let old = std::mem::replace(&mut ss.id, id.clone());
        ss.held = Some(id);
        ss.read.clear(); // written under the new id however it is
        old
    });
    if delete {
        let _ = std::fs::remove_file(file_of(&old));
    } else if let Ok(b) = serial::session_encode(&rt::cell("_SESSION")) {
        // the old id keeps what it had, as PHP keeps it
        let _ = write_file(&old, &b);
    }
    release(&old);
    send_session_cookie();
    Value::Bool(true)
}

/// `session_destroy()`: the file gone; `$_SESSION` stays as it is in this request, as PHP.
pub fn session_destroy(_: &[Value]) -> Value {
    let (active, id) = STATE.with(|s| {
        let s = s.borrow();
        (s.session.active, s.session.id.clone())
    });
    if !active {
        return Value::Bool(false);
    }
    let _ = std::fs::remove_file(file_of(&id));
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.session.active = false;
        s.session.id.clear();
        if let Some(h) = s.session.held.take() {
            release(&h);
        }
    });
    Value::Bool(true)
}

/// `session_unset()`.
pub fn session_unset(_: &[Value]) -> Value {
    if !STATE.with(|s| s.borrow().session.active) {
        return Value::Bool(false);
    }
    rt::cell_set("_SESSION", Value::from(Array::new()));
    Value::Bool(true)
}

fn write_file(id: &str, b: &[u8]) -> std::io::Result<()> {
    let dir = folder();
    std::fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".sess_{id}.{}", std::process::id()));
    std::fs::write(&tmp, b)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, file_of(id)).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// `session_write_close()` (and `session_commit`): written, no longer active.
pub fn session_write_close(_: &[Value]) -> Value {
    let (active, id, read, held) = STATE.with(|s| {
        let mut s = s.borrow_mut();
        let ss = &mut s.session;
        let r = (ss.active, ss.id.clone(), std::mem::take(&mut ss.read), ss.held.take());
        ss.active = false;
        r
    });
    if active {
        match serial::session_encode(&rt::cell("_SESSION")) {
            Ok(b) if b != read || !file_of(&id).is_file() => {
                if let Err(e) = write_file(&id, &b) {
                    eprintln!("phs: session {}: {e}", folder().display());
                }
            }
            Ok(_) => {
                // unchanged: only its time renewed, so it does not run out while in use
                let _ = std::fs::File::options().append(true).open(file_of(&id)).and_then(|f| f.set_modified(SystemTime::now()));
            }
            Err(e) => eprintln!("phs: session not written: {}", e.message()),
        }
    }
    if let Some(h) = held {
        release(&h);
    }
    Value::Bool(active)
}

/// `session_abort()`: not written.
pub fn session_abort(_: &[Value]) -> Value {
    let held = STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.session.active = false;
        s.session.held.take()
    });
    if let Some(h) = held {
        release(&h);
    }
    Value::Bool(true)
}
