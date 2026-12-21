//! The network for converted PHP: `curl_*` (HTTP/1.1, RFC 9110/9112) and `stream_socket_client`,
//! `stream_socket_enable_crypto`, `stream_set_timeout` (SMTP's STARTTLS), `https://` and
//! `ssl://` through phai-tls (TLS 1.3, Phai's own; docs/convert-blueprint.md 5).
//!
//! A curl handle is a `CurlHandle` object as PHP 8's; what it holds is kept here by its id and let
//! go of when the next request begins. A socket is a `Phs\Stream` (proc.rs) whose reads and writes
//! come here, so fgets, fwrite, feof and fclose work on it as on any stream.
//!
//! What if: a host that does not resolve, a port that refuses, a server that never answers (every
//! step under the time given, CURLOPT_TIMEOUT or the socket's), a certificate that is wrong (refused
//! unless the program turned CURLOPT_SSL_VERIFYPEER off by name), a server that speaks only TLS 1.2
//! (said so), a body that is chunked, gzip, or bigger than memory should hold (cut at 256 MB),
//! redirects that loop (CURLOPT_MAXREDIRS, 20 at most).

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::rc::Rc;
use std::time::{Duration, Instant};

use super::rt::{self, ClassInfo, R};
use super::{Array, Key, Value};

fn arg(a: &[Value], i: usize) -> Value {
    a.get(i).cloned().unwrap_or_default()
}

const MAX_BODY: usize = 256 << 20;

// ---- a connection, plain or TLS ------------------------------------------------------------------

pub enum Conn {
    Tcp(TcpStream),
    Tls(Box<phai_tls::Stream<TcpStream>>),
    Gone,
}

impl Conn {
    pub(super) fn tcp(&self) -> Option<&TcpStream> {
        match self {
            Conn::Tcp(t) => Some(t),
            Conn::Tls(s) => Some(s.get_ref()),
            Conn::Gone => None,
        }
    }
}

impl Read for Conn {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        match self {
            Conn::Tcp(t) => t.read(b),
            Conn::Tls(s) => s.read(b),
            Conn::Gone => Ok(0),
        }
    }
}

impl Write for Conn {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        match self {
            Conn::Tcp(t) => t.write(b),
            Conn::Tls(s) => s.write(b),
            Conn::Gone => Err(io::Error::new(io::ErrorKind::NotConnected, "closed")),
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        match self {
            Conn::Tcp(t) => t.flush(),
            Conn::Tls(s) => s.flush(),
            Conn::Gone => Ok(()),
        }
    }
}

/// A connection shared by a stream's reading and writing sides.
#[derive(Clone)]
pub struct Shared(pub Rc<RefCell<Conn>>);

impl Read for Shared {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.0.borrow_mut().read(b)
    }
}

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.borrow_mut().flush()
    }
}

/// TCP to host:port within `limit`: every address tried, the error curl would give.
fn dial(host: &str, port: u16, limit: Duration) -> Result<TcpStream, (i64, String)> {
    let addrs: Vec<_> = match (host, port).to_socket_addrs() {
        Ok(a) => a.collect(),
        Err(_) => return Err((6, format!("Could not resolve host: {host}"))),
    };
    if addrs.is_empty() {
        return Err((6, format!("Could not resolve host: {host}")));
    }
    let mut last = String::new();
    for a in addrs {
        match TcpStream::connect_timeout(&a, limit.max(Duration::from_millis(1))) {
            Ok(t) => {
                let _ = t.set_nodelay(true);
                return Ok(t);
            }
            Err(e) if e.kind() == io::ErrorKind::TimedOut => return Err((28, format!("Connection timed out after {} milliseconds", limit.as_millis()))),
            Err(e) => last = e.to_string(),
        }
    }
    Err((7, format!("Failed to connect to {host} port {port}: {last}")))
}

/// TLS over `t` for `host`: curl's error numbers (60 a certificate refused, 35 the rest).
fn tls(t: TcpStream, host: &str, verify: bool) -> Result<phai_tls::Stream<TcpStream>, (i64, String)> {
    let cfg = phai_tls::Config { alpn: vec![b"http/1.1".to_vec()], verify, ..Default::default() };
    phai_tls::connect(t, host, &cfg).map_err(|e| {
        let m = e.to_string();
        let n = if m.contains("ใบรับรอง") || m.contains("certificate") || m.contains("issuer") { 60 } else { 35 };
        (n, format!("TLS {host}: {m}"))
    })
}

// ---- curl ----------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Curl {
    url: String,
    method: Option<String>,
    post: bool,
    nobody: bool,
    body: Option<Value>,
    headers: Vec<String>,
    agent: Option<String>,
    referer: Option<String>,
    userpwd: Option<String>,
    encoding: Option<String>,
    return_transfer: bool,
    header_out: bool,
    follow: bool,
    max_redirs: i64,
    timeout: Option<Duration>,
    connect_timeout: Option<Duration>,
    verify: bool,
    // after curl_exec
    code: i64,
    content_type: Option<String>,
    effective: String,
    total: f64,
    header_size: i64,
    redirects: i64,
    errno: i64,
    error: String,
}

thread_local! {
    static CURLS: RefCell<HashMap<u64, Curl>> = RefCell::new(HashMap::new());
}

/// A new request: handles of the last one let go of.
pub fn reset() {
    CURLS.with(|c| c.borrow_mut().clear());
    CONTEXTS.with(|c| c.borrow_mut().clear());
    LAST_HEADERS.with(|h| *h.borrow_mut() = None);
}

fn curl_id(v: &Value) -> Option<u64> {
    match v {
        Value::Obj(o) if o.class.name == "CurlHandle" => Some(o.id),
        _ => None,
    }
}

fn with<T>(v: &Value, f: impl FnOnce(&mut Curl) -> T) -> Option<T> {
    let id = curl_id(v)?;
    CURLS.with(|c| c.borrow_mut().get_mut(&id).map(f))
}

fn fresh(url: String) -> Curl {
    Curl { url, verify: true, max_redirs: 20, ..Curl::default() }
}

/// `curl_init($url = null)`: a handle.
pub fn curl_init(a: &mut [Value]) -> R {
    let o = rt::new("CurlHandle", &mut [])?;
    if let Some(id) = curl_id(&o) {
        let url = arg(a, 0);
        CURLS.with(|c| c.borrow_mut().insert(id, fresh(if url.is_null() { String::new() } else { url.string().to_string() })));
    }
    Ok(o)
}

fn secs(v: &Value, ms: bool) -> Option<Duration> {
    let n = v.int();
    (n > 0).then(|| if ms { Duration::from_millis(n as u64) } else { Duration::from_secs(n as u64) })
}

fn set(c: &mut Curl, opt: i64, v: &Value) -> bool {
    match opt {
        10002 => c.url = v.string().to_string(),
        19913 => c.return_transfer = v.truthy(),
        47 => {
            c.post = v.truthy();
            if c.post {
                c.nobody = false;
            }
        }
        80 => {
            if v.truthy() {
                c.post = false;
                c.nobody = false;
                c.method = None;
            }
        }
        44 => c.nobody = v.truthy(),
        10015 => {
            c.body = Some(v.clone());
            c.post = true;
        }
        10023 => c.headers = v.values().map(|h| h.string().to_string()).collect(),
        13 => c.timeout = secs(v, false),
        155 => c.timeout = secs(v, true),
        78 => c.connect_timeout = secs(v, false),
        156 => c.connect_timeout = secs(v, true),
        52 => c.follow = v.truthy(),
        68 => c.max_redirs = v.int().clamp(0, 20),
        64 => c.verify = v.truthy(),
        81 => {
            // VERIFYHOST 0 only turns the name check off with the rest in PHP; phai-tls checks
            // both together, so 0 here is taken with VERIFYPEER off
            if v.int() == 0 {
                c.verify = false;
            }
        }
        10036 => c.method = (!v.is_null()).then(|| v.string().to_ascii_uppercase()),
        10018 => c.agent = Some(v.string().to_string()),
        10016 => c.referer = Some(v.string().to_string()),
        10005 => c.userpwd = Some(v.string().to_string()),
        10102 => c.encoding = Some(v.string().to_string()),
        42 => c.header_out = v.truthy(),
        // accepted, nothing to do: HTTP_VERSION, CAINFO, NOSIGNAL, SSLVERSION, IPRESOLVE, FORBID_REUSE, FRESH_CONNECT
        84 | 10065 | 99 | 32 | 113 | 75 | 74 => {}
        _ => return false,
    }
    true
}

/// `curl_setopt($handle, $option, $value)`.
pub fn curl_setopt(a: &mut [Value]) -> R {
    let (opt, v) = (arg(a, 1).int(), arg(a, 2));
    Ok(Value::Bool(with(&arg(a, 0), |c| set(c, opt, &v)).unwrap_or(false)))
}

/// `curl_setopt_array($handle, $options)`: true when every one was taken.
pub fn curl_setopt_array(a: &mut [Value]) -> R {
    let opts = arg(a, 1);
    Ok(Value::Bool(
        with(&arg(a, 0), |c| {
            for (k, v) in opts.iter() {
                if !set(c, k.int(), &v) {
                    return false;
                }
            }
            true
        })
        .unwrap_or(false),
    ))
}

/// The pieces of an http(s) URL.
struct Url {
    tls: bool,
    host: String,
    port: u16,
    target: String,
}

fn parse_url(u: &str) -> Option<Url> {
    let (scheme, rest) = u.split_once("://")?;
    let tls = match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => false,
        _ => return None,
    };
    let (auth, target) = match rest.find(['/', '?', '#']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let auth = auth.rsplit('@').next()?;
    let (host, port) = if let Some(h) = auth.strip_prefix('[') {
        let (h, r) = h.split_once(']')?;
        (h.to_string(), r.strip_prefix(':').map(|p| p.parse().ok()).unwrap_or(Some(if tls { 443 } else { 80 }))?)
    } else {
        match auth.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().ok()?),
            None => (auth.to_string(), if tls { 443 } else { 80 }),
        }
    };
    if host.is_empty() {
        return None;
    }
    let target = target.split('#').next().unwrap_or("/");
    let target = if target.starts_with('?') { format!("/{target}") } else if target.is_empty() { "/".into() } else { target.to_string() };
    Some(Url { tls, host, port, target })
}

/// A Location resolved against the URL it came from.
fn resolve(base: &str, loc: &str) -> String {
    if loc.contains("://") {
        return loc.to_string();
    }
    let Some((scheme, rest)) = base.split_once("://") else { return loc.to_string() };
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let origin = format!("{scheme}://{}", &rest[..host_end]);
    if let Some(l) = loc.strip_prefix("//") {
        return format!("{scheme}://{l}");
    }
    if loc.starts_with('/') {
        return format!("{origin}{loc}");
    }
    let path = rest[host_end..].split(['?', '#']).next().unwrap_or("/");
    let dir = &path[..path.rfind('/').map_or(0, |i| i + 1)];
    format!("{origin}{}{loc}", if dir.is_empty() { "/" } else { dir })
}

/// The request body and its Content-Type: a string as it is; an array as multipart/form-data,
/// as PHP's curl sends it.
fn body_of(v: &Value) -> (Vec<u8>, Option<String>) {
    match v {
        Value::Array(arr) => {
            let mut rnd = [0u8; 12];
            phai_tls::client::fill_random(&mut rnd);
            let boundary = format!("------------------------{}", rnd.iter().map(|b| format!("{b:02x}")).collect::<String>());
            let mut out = Vec::new();
            for (k, v) in arr.iter() {
                let name = Value::from(k.clone()).string().to_string();
                out.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n", name.replace('"', "%22")).as_bytes());
                out.extend_from_slice(&v.bytes());
                out.extend_from_slice(b"\r\n");
            }
            out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
            (out, Some(format!("multipart/form-data; boundary={boundary}")))
        }
        v => (v.bytes().into_owned(), None),
    }
}

/// One exchange: the status, the header block, the body.
fn exchange(c: &Curl, url: &str, method: &str, deadline: Instant) -> Result<(i64, String, Vec<(String, String)>, Vec<u8>), (i64, String)> {
    let u = parse_url(url).ok_or_else(|| (1, format!("Protocol not supported or URL malformed: {url}")))?;
    let left = |d: Instant| d.saturating_duration_since(Instant::now());
    let connect_limit = c.connect_timeout.unwrap_or(Duration::from_secs(300)).min(left(deadline));
    let t = dial(&u.host, u.port, connect_limit)?;
    let _ = t.set_read_timeout(Some(left(deadline).max(Duration::from_millis(1))));
    let _ = t.set_write_timeout(Some(left(deadline).max(Duration::from_millis(1))));
    let mut conn = if u.tls { Conn::Tls(Box::new(tls(t, &u.host, c.verify)?)) } else { Conn::Tcp(t) };
    let host_line = if (u.tls && u.port == 443) || (!u.tls && u.port == 80) { u.host.clone() } else { format!("{}:{}", u.host, u.port) };
    let has = |n: &str| c.headers.iter().any(|h| h.split(':').next().is_some_and(|k| k.trim().eq_ignore_ascii_case(n)));
    let mut req = format!("{method} {} HTTP/1.1\r\n", u.target);
    if !has("host") {
        req.push_str(&format!("Host: {host_line}\r\n"));
    }
    if let Some(a) = &c.agent {
        req.push_str(&format!("User-Agent: {a}\r\n"));
    }
    if !has("accept") {
        req.push_str("Accept: */*\r\n");
    }
    if let Some(r) = &c.referer {
        req.push_str(&format!("Referer: {r}\r\n"));
    }
    if let Some(up) = &c.userpwd {
        let enc = super::text::base64(up.as_bytes());
        req.push_str(&format!("Authorization: Basic {enc}\r\n"));
    }
    if c.encoding.is_some() && !has("accept-encoding") {
        req.push_str("Accept-Encoding: gzip\r\n");
    }
    let (body, ctype) = match (&c.body, method) {
        (Some(b), m) if m != "GET" && m != "HEAD" => body_of(b),
        _ => (Vec::new(), None),
    };
    if let (Some(ct), false) = (&ctype, has("content-type")) {
        req.push_str(&format!("Content-Type: {ct}\r\n"));
    } else if c.body.is_some() && method == "POST" && !has("content-type") {
        req.push_str("Content-Type: application/x-www-form-urlencoded\r\n");
    }
    for h in &c.headers {
        // a header given as "Name:" alone takes it away in curl; here it is simply not sent
        if h.trim_end().ends_with(':') {
            continue;
        }
        // one Connection: close, ours: every answer is read to its end
        if h.split(':').next().is_some_and(|k| k.trim().eq_ignore_ascii_case("connection")) {
            continue;
        }
        req.push_str(h.trim_end_matches(['\r', '\n']));
        req.push_str("\r\n");
    }
    if c.body.is_some() && method != "GET" && method != "HEAD" && !has("content-length") {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("Connection: close\r\n\r\n");
    let timed = |e: io::Error| -> (i64, String) {
        if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) {
            (28, format!("Operation timed out after {} milliseconds", c.timeout.unwrap_or_default().as_millis()))
        } else {
            (56, format!("Recv failure: {e}"))
        }
    };
    conn.write_all(req.as_bytes()).and_then(|_| conn.write_all(&body)).and_then(|_| conn.flush()).map_err(|e| (55, format!("Send failure: {e}")))?;
    let mut r = BufReader::new(conn);
    // the status line and the fields; 1xx answers skipped (RFC 9110 15.2)
    let (status, head, fields) = loop {
        let mut head = String::new();
        let mut line = String::new();
        r.read_line(&mut line).map_err(timed)?;
        if line.is_empty() {
            return Err((52, "Empty reply from server".into()));
        }
        head.push_str(&line);
        let status: i64 = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).ok_or_else(|| (8, format!("Weird server reply: {}", line.trim())))?;
        let mut fields = Vec::new();
        loop {
            let mut l = String::new();
            if r.read_line(&mut l).map_err(timed)? == 0 {
                break;
            }
            head.push_str(&l);
            let t = l.trim_end();
            if t.is_empty() {
                break;
            }
            if let Some((k, v)) = t.split_once(':') {
                fields.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            }
        }
        if (100..200).contains(&status) && status != 101 {
            continue;
        }
        break (status, head, fields);
    };
    let field = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str());
    let mut out = Vec::new();
    let no_body = method == "HEAD" || status == 204 || status == 304;
    if !no_body {
        if field("transfer-encoding").is_some_and(|t| t.to_ascii_lowercase().contains("chunked")) {
            loop {
                let mut size = String::new();
                r.read_line(&mut size).map_err(timed)?;
                let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or("").trim(), 16).map_err(|_| (56, "Bad chunk size".to_string()))?;
                if n == 0 {
                    // trailer fields, to the blank line
                    loop {
                        let mut l = String::new();
                        if r.read_line(&mut l).map_err(timed)? == 0 || l.trim().is_empty() {
                            break;
                        }
                    }
                    break;
                }
                if out.len() + n > MAX_BODY {
                    return Err((63, "Exceeded the maximum allowed file size".into()));
                }
                let at = out.len();
                out.resize(at + n, 0);
                r.read_exact(&mut out[at..]).map_err(timed)?;
                let mut crlf = String::new();
                r.read_line(&mut crlf).map_err(timed)?;
            }
        } else if let Some(n) = field("content-length").and_then(|v| v.parse::<usize>().ok()) {
            if n > MAX_BODY {
                return Err((63, "Exceeded the maximum allowed file size".into()));
            }
            out.resize(n, 0);
            r.read_exact(&mut out).map_err(timed)?;
        } else {
            (&mut r).take(MAX_BODY as u64 + 1).read_to_end(&mut out).map_err(timed)?;
            if out.len() > MAX_BODY {
                return Err((63, "Exceeded the maximum allowed file size".into()));
            }
        }
    }
    if c.encoding.is_some() && field("content-encoding").is_some_and(|e| e.eq_ignore_ascii_case("gzip")) {
        out = phai_gzip::gunzip(&out, MAX_BODY).map_err(|_| (61, "Error while processing content unencoding".to_string()))?;
    }
    if let Conn::Tls(s) = r.get_mut() {
        let _ = s.close();
    }
    Ok((status, head, fields, out))
}

/// What one transfer gave: the last answer (or why none), every answer's header block in turn,
/// the URL it ended at, the redirects followed.
struct Done {
    result: Result<(i64, Vec<(String, String)>, Vec<u8>), (i64, String)>,
    heads: String,
    url: String,
    redirects: i64,
}

/// A transfer as `c` says, redirects followed when it asks (shared by curl and PHP's http:// streams).
fn transfer(c: &Curl) -> Done {
    let mut c = c.clone();
    let start = Instant::now();
    let deadline = start + c.timeout.unwrap_or(Duration::from_secs(3600));
    let mut url = c.url.clone();
    let mut method = c.method.clone().unwrap_or_else(|| if c.nobody { "HEAD".into() } else if c.post { "POST".into() } else { "GET".into() });
    let mut heads = String::new();
    let mut redirects = 0;
    let result = loop {
        match exchange(&c, &url, &method, deadline) {
            Ok((status, head, fields, body)) => {
                heads.push_str(&head);
                let loc = fields.iter().find(|(k, _)| k == "location").map(|(_, v)| v.clone());
                if c.follow && (300..400).contains(&status) && status != 304 {
                    if let Some(l) = loc {
                        if redirects >= c.max_redirs {
                            break Err((47, format!("Maximum ({}) redirects followed", c.max_redirs)));
                        }
                        redirects += 1;
                        url = resolve(&url, &l);
                        // 301, 302, 303 after a POST become a GET (as curl does for 303, and for
                        // 301/302 as browsers do); 307 and 308 keep the method and body
                        if matches!(status, 301..=303) && method != "HEAD" {
                            method = "GET".into();
                            c.body = None;
                        }
                        continue;
                    }
                }
                break Ok((status, fields, body));
            }
            Err(e) => break Err(e),
        }
    };
    Done { result, heads, url, redirects }
}

/// `curl_exec($handle)`: the body (CURLOPT_RETURNTRANSFER) or true, false on an error.
pub fn curl_exec(a: &mut [Value]) -> R {
    let h = arg(a, 0);
    let Some(c) = with(&h, |c| c.clone()) else { return Ok(Value::Bool(false)) };
    let start = Instant::now();
    let Done { result, heads, url, redirects } = transfer(&c);
    let total = start.elapsed().as_secs_f64();
    match result {
        Ok((status, fields, body)) => {
            let ctype = fields.iter().find(|(k, _)| k == "content-type").map(|(_, v)| v.clone());
            let hs = heads.len() as i64;
            with(&h, |x| {
                x.code = status;
                x.content_type = ctype;
                x.effective = url.clone();
                x.total = total;
                x.header_size = hs;
                x.redirects = redirects;
                x.errno = 0;
                x.error.clear();
            });
            let mut page = Vec::new();
            if c.header_out {
                page.extend_from_slice(heads.as_bytes());
            }
            page.extend_from_slice(&body);
            if c.return_transfer {
                Ok(Value::from_bytes(page))
            } else {
                rt::echo(&Value::from_bytes(page));
                Ok(Value::Bool(true))
            }
        }
        Err((n, m)) => {
            with(&h, |x| {
                x.code = 0;
                x.effective = url.clone();
                x.total = total;
                x.errno = n;
                x.error = m;
            });
            Ok(Value::Bool(false))
        }
    }
}

/// `curl_getinfo($handle, $option = null)`: one item, or all as an array.
pub fn curl_getinfo(a: &mut [Value]) -> R {
    let opt = arg(a, 1);
    Ok(with(&arg(a, 0), |c| {
        let ct = || c.content_type.clone().map_or(Value::Null, Value::from);
        if opt.is_null() {
            let mut out = Array::new();
            out.set(Key::from("url"), Value::from(if c.effective.is_empty() { c.url.clone() } else { c.effective.clone() }));
            out.set(Key::from("content_type"), ct());
            out.set(Key::from("http_code"), Value::Int(c.code));
            out.set(Key::from("header_size"), Value::Int(c.header_size));
            out.set(Key::from("redirect_count"), Value::Int(c.redirects));
            out.set(Key::from("total_time"), Value::Float(c.total));
            return Value::from(out);
        }
        match opt.int() {
            2097154 => Value::Int(c.code),
            1048594 => ct(),
            3145731 => Value::Float(c.total),
            1048577 => Value::from(if c.effective.is_empty() { c.url.clone() } else { c.effective.clone() }),
            2097163 => Value::Int(c.header_size),
            2097172 => Value::Int(c.redirects),
            _ => Value::Bool(false),
        }
    })
    .unwrap_or(Value::Bool(false)))
}

/// `curl_error($handle)`: the last error's words, or "".
pub fn curl_error(a: &mut [Value]) -> R {
    Ok(with(&arg(a, 0), |c| Value::from(c.error.clone())).unwrap_or_else(|| Value::from("")))
}

/// `curl_errno($handle)`: the last error's number (CURLE_*), or 0.
pub fn curl_errno(a: &mut [Value]) -> R {
    Ok(with(&arg(a, 0), |c| Value::Int(c.errno)).unwrap_or(Value::Int(0)))
}

/// `curl_close($handle)`: nothing in PHP 8 (the handle goes with its last use); kept until then.
pub fn curl_close(_: &mut [Value]) -> R {
    Ok(Value::Null)
}

/// `curl_reset($handle)`: its options back to the start.
pub fn curl_reset(a: &mut [Value]) -> R {
    with(&arg(a, 0), |c| *c = fresh(String::new()));
    Ok(Value::Null)
}

/// `curl_version()`: what is asked most (version and protocols).
pub fn curl_version(_: &mut [Value]) -> R {
    let mut out = Array::new();
    out.set(Key::from("version"), Value::from("8.0.0-phai"));
    out.set(Key::from("ssl_version"), Value::from("phai-tls (TLS 1.3)"));
    out.set(Key::from("protocols"), Value::from(Array::from_values([Value::from("http"), Value::from("https")])));
    Ok(Value::from(out))
}

// ---- PHP's http:// and https:// streams (stream_context_create, file_get_contents) ------------------

thread_local! {
    static CONTEXTS: RefCell<HashMap<u64, Value>> = RefCell::new(HashMap::new());
    /// What `http_get_last_response_headers` gives: the last http:// read's header lines, every
    /// answer's in turn when redirects were followed (PHP's `$http_response_header`).
    static LAST_HEADERS: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// `stream_context_create($options = null, $params = null)`: a context its options are kept by.
pub fn stream_context_create(a: &mut [Value]) -> R {
    let o = rt::new("Phs\\Context", &mut [])?;
    if let Value::Obj(x) = &o {
        let opts = arg(a, 0);
        CONTEXTS.with(|c| c.borrow_mut().insert(x.id, if opts.is_null() { Value::from(Array::new()) } else { opts }));
    }
    Ok(o)
}

/// `stream_context_get_options($context)`.
pub fn stream_context_get_options(a: &mut [Value]) -> R {
    Ok(context_options(&arg(a, 0)).unwrap_or_else(|| Value::from(Array::new())))
}

fn context_options(v: &Value) -> Option<Value> {
    match v {
        Value::Obj(o) if o.class.name == "Phs\\Context" => CONTEXTS.with(|c| c.borrow().get(&o.id).cloned()),
        _ => None,
    }
}

/// One option of a context: `http` / `ssl` and its name.
fn ctx_opt(opts: &Value, group: &str, name: &str) -> Option<Value> {
    let Value::Array(a) = opts else { return None };
    let Value::Array(g) = a.get(&Key::from(group))? else { return None };
    g.get(&Key::from(name)).cloned()
}

/// `file_get_contents('http://...' | 'https://...', false, $context)`: the body, as PHP's http
/// stream wrapper reads it (its context options: method, header, content, timeout, user_agent,
/// ignore_errors, follow_location, max_redirects; ssl verify_peer); false and a warning when it
/// cannot, or on a 4xx/5xx answer unless ignore_errors. The headers stay for
/// http_get_last_response_headers.
pub fn read_url(url: &str, context: &Value) -> Value {
    let opts = context_options(context).unwrap_or_default();
    let o = |n: &str| ctx_opt(&opts, "http", n);
    let mut c = fresh(url.to_string());
    if let Some(m) = o("method") {
        c.method = Some(m.string().to_ascii_uppercase());
    }
    c.headers = match o("header") {
        Some(Value::Array(h)) => h.values().map(|v| v.string().to_string()).collect(),
        Some(v) => v.string().split("\r\n").flat_map(|l| l.split('\n')).filter(|l| !l.trim().is_empty()).map(str::to_string).collect(),
        None => Vec::new(),
    };
    if let Some(b) = o("content") {
        if !b.bytes().is_empty() || c.method.as_deref().is_some_and(|m| m != "GET" && m != "HEAD") {
            c.body = Some(b);
        }
    }
    if let Some(a) = o("user_agent") {
        c.agent = Some(a.string().to_string());
    }
    // PHP's default_socket_timeout, 60 seconds, when the context says none
    c.timeout = Some(o("timeout").map(|t| t.float()).filter(|t| *t > 0.0).map_or(Duration::from_secs(60), Duration::from_secs_f64));
    c.follow = o("follow_location").is_none_or(|v| v.truthy());
    c.max_redirs = o("max_redirects").map_or(20, |v| v.int().clamp(0, 20));
    c.verify = ctx_opt(&opts, "ssl", "verify_peer").is_none_or(|v| v.truthy());
    let ignore = o("ignore_errors").is_some_and(|v| v.truthy());
    let Done { result, heads, .. } = transfer(&c);
    let lines: Vec<String> = heads.split("\r\n").map(|l| l.trim_end_matches('\n')).filter(|l| !l.is_empty()).map(str::to_string).collect();
    LAST_HEADERS.with(|h| *h.borrow_mut() = if lines.is_empty() { None } else { Some(lines) });
    match result {
        Ok((status, _, body)) => {
            if status >= 400 && !ignore {
                let line = heads.lines().rev().find(|l| l.starts_with("HTTP/")).unwrap_or("").trim().to_string();
                eprintln!("PHP Warning: file_get_contents({url}): Failed to open stream: HTTP request failed! {line}");
                return Value::Bool(false);
            }
            Value::from_bytes(body)
        }
        Err((_, m)) => {
            eprintln!("PHP Warning: file_get_contents({url}): Failed to open stream: {m}");
            Value::Bool(false)
        }
    }
}

/// `http_get_last_response_headers()` (PHP 8.4): the last http:// read's header lines, or null.
pub fn http_get_last_response_headers(_: &mut [Value]) -> R {
    Ok(LAST_HEADERS.with(|h| h.borrow().clone()).map_or(Value::Null, |l| Value::from(Array::from_values(l.into_iter().map(Value::from)))))
}

/// `http_clear_last_response_headers()` (PHP 8.4).
pub fn http_clear_last_response_headers(_: &mut [Value]) -> R {
    LAST_HEADERS.with(|h| *h.borrow_mut() = None);
    Ok(Value::Null)
}

/// `opcache_invalidate($filename, $force = false)`: false, as PHP answers when OPcache is not
/// running. A site in phs is compiled once; a PHP file it writes (config.php) is read again when
/// next included, so there is nothing cached to drop.
pub fn opcache_invalidate(_: &mut [Value]) -> R {
    Ok(Value::Bool(false))
}

// ---- sockets -------------------------------------------------------------------------------------

/// `stream_socket_client($address, &$error_code, &$error_message, $timeout)`: `tcp://host:port`,
/// or `ssl://` / `tls://` with TLS at once; false on an error, said through the two references.
pub fn stream_socket_client(a: &mut [Value]) -> R {
    let addr = arg(a, 0).string().to_string();
    let timeout = arg(a, 3);
    let limit = if timeout.is_null() { Duration::from_secs(60) } else { Duration::from_secs_f64(timeout.float().max(0.001)) };
    let (scheme, rest) = addr.split_once("://").unwrap_or(("tcp", addr.as_str()));
    let fail = |a: &mut [Value], n: i64, m: String| {
        if let Some(x) = a.get_mut(1) {
            *x = Value::Int(n);
        }
        if let Some(x) = a.get_mut(2) {
            *x = Value::from(m.clone());
        }
        eprintln!("PHP Warning: stream_socket_client(): Unable to connect to {addr} ({m})");
        Ok(Value::Bool(false))
    };
    let Some((host, port)) = rest.rsplit_once(':').and_then(|(h, p)| Some((h.trim_start_matches('[').trim_end_matches(']').to_string(), p.parse::<u16>().ok()?))) else {
        return fail(a, 0, "Failed to parse address".into());
    };
    let t = match dial(&host, port, limit) {
        Ok(t) => t,
        Err((_, m)) => return fail(a, 10060, m),
    };
    let _ = t.set_read_timeout(Some(Duration::from_secs(60)));
    let conn = match scheme.to_ascii_lowercase().as_str() {
        "ssl" | "tls" | "tlsv1.2" | "tlsv1.3" => match tls(t, &host, true) {
            Ok(s) => Conn::Tls(Box::new(s)),
            Err((_, m)) => return fail(a, 0, m),
        },
        "tcp" => Conn::Tcp(t),
        other => return fail(a, 0, format!("Unable to find the socket transport \"{other}\"")),
    };
    if let Some(x) = a.get_mut(1) {
        *x = Value::Int(0);
    }
    if let Some(x) = a.get_mut(2) {
        *x = Value::from("");
    }
    Ok(super::proc::socket(Shared(Rc::new(RefCell::new(conn))), host))
}

/// `stream_socket_enable_crypto($stream, $enable, $method)`: TLS begun on a plain socket
/// (STARTTLS), true when it holds.
pub fn stream_socket_enable_crypto(a: &mut [Value]) -> R {
    if !arg(a, 1).truthy() {
        return Ok(Value::Bool(false));
    }
    let Some((shared, host, pending)) = super::proc::socket_of(&arg(a, 0)) else { return Ok(Value::Bool(false)) };
    if pending {
        eprintln!("PHP Warning: stream_socket_enable_crypto(): data was waiting to be read before TLS began");
        return Ok(Value::Bool(false));
    }
    let mut c = shared.0.borrow_mut();
    let Conn::Tcp(t) = std::mem::replace(&mut *c, Conn::Gone) else { return Ok(Value::Bool(false)) };
    match tls(t, &host, true) {
        Ok(s) => {
            *c = Conn::Tls(Box::new(s));
            Ok(Value::Bool(true))
        }
        Err((_, m)) => {
            eprintln!("PHP Warning: stream_socket_enable_crypto(): {m}");
            Ok(Value::Bool(false))
        }
    }
}

/// `stream_set_timeout($stream, $seconds, $microseconds = 0)`: how long a read may wait.
pub fn stream_set_timeout(a: &mut [Value]) -> R {
    let Some((shared, _, _)) = super::proc::socket_of(&arg(a, 0)) else { return Ok(Value::Bool(false)) };
    let d = Duration::from_secs(arg(a, 1).int().max(0) as u64) + Duration::from_micros(arg(a, 2).int().max(0) as u64);
    let c = shared.0.borrow();
    Ok(Value::Bool(c.tcp().is_some_and(|t| t.set_read_timeout(Some(d.max(Duration::from_millis(1)))).is_ok())))
}

/// curl's and the streams' constants.
pub fn constant(n: &str) -> Option<Value> {
    Some(Value::Int(match n {
        "CURLOPT_URL" => 10002,
        "CURLOPT_RETURNTRANSFER" => 19913,
        "CURLOPT_POST" => 47,
        "CURLOPT_HTTPGET" => 80,
        "CURLOPT_NOBODY" => 44,
        "CURLOPT_POSTFIELDS" => 10015,
        "CURLOPT_HTTPHEADER" => 10023,
        "CURLOPT_TIMEOUT" => 13,
        "CURLOPT_TIMEOUT_MS" => 155,
        "CURLOPT_CONNECTTIMEOUT" => 78,
        "CURLOPT_CONNECTTIMEOUT_MS" => 156,
        "CURLOPT_FOLLOWLOCATION" => 52,
        "CURLOPT_MAXREDIRS" => 68,
        "CURLOPT_SSL_VERIFYPEER" => 64,
        "CURLOPT_SSL_VERIFYHOST" => 81,
        "CURLOPT_CUSTOMREQUEST" => 10036,
        "CURLOPT_USERAGENT" => 10018,
        "CURLOPT_REFERER" => 10016,
        "CURLOPT_USERPWD" => 10005,
        "CURLOPT_ENCODING" => 10102,
        "CURLOPT_HEADER" => 42,
        "CURLOPT_HTTP_VERSION" => 84,
        "CURLOPT_CAINFO" => 10065,
        "CURLOPT_NOSIGNAL" => 99,
        "CURLOPT_SSLVERSION" => 32,
        "CURLOPT_IPRESOLVE" => 113,
        "CURLOPT_FORBID_REUSE" => 75,
        "CURLOPT_FRESH_CONNECT" => 74,
        "CURL_HTTP_VERSION_1_1" => 2,
        "CURL_HTTP_VERSION_2_0" => 3,
        "CURLINFO_HTTP_CODE" | "CURLINFO_RESPONSE_CODE" => 2097154,
        "CURLINFO_CONTENT_TYPE" => 1048594,
        "CURLINFO_TOTAL_TIME" => 3145731,
        "CURLINFO_EFFECTIVE_URL" => 1048577,
        "CURLINFO_HEADER_SIZE" => 2097163,
        "CURLINFO_REDIRECT_COUNT" => 2097172,
        "CURLE_OK" => 0,
        "CURLE_UNSUPPORTED_PROTOCOL" => 1,
        "CURLE_COULDNT_RESOLVE_HOST" => 6,
        "CURLE_COULDNT_CONNECT" => 7,
        "CURLE_OPERATION_TIMEDOUT" | "CURLE_OPERATION_TIMEOUTED" => 28,
        "CURLE_SSL_CONNECT_ERROR" => 35,
        "CURLE_PEER_FAILED_VERIFICATION" | "CURLE_SSL_CACERT" => 60,
        "STREAM_CRYPTO_METHOD_TLS_CLIENT" => 121,
        "STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT" => 33,
        "STREAM_CRYPTO_METHOD_TLSv1_3_CLIENT" => 65,
        "STREAM_CRYPTO_METHOD_ANY_CLIENT" => 127,
        "STREAM_CLIENT_CONNECT" => 4,
        _ => return None,
    }))
}

pub static CLASSES: &[ClassInfo] = &[
    ClassInfo { name: "CurlHandle", parent: None, interfaces: &[], interface: false, methods: &[], consts: |_| None, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] },
    ClassInfo { name: "Phs\\Context", parent: None, interfaces: &[], interface: false, methods: &[], consts: |_| None, props: |_| Ok(Value::Null), statics: |_| None, attrs: &[], hidden: &[] },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_taken_apart_and_redirects_resolved() {
        let u = parse_url("https://api.example.com/v1/x?y=1#f").unwrap();
        assert!(u.tls && u.host == "api.example.com" && u.port == 443 && u.target == "/v1/x?y=1");
        let u = parse_url("http://user:pw@[::1]:8080?q").unwrap();
        assert!(!u.tls && u.host == "::1" && u.port == 8080 && u.target == "/?q");
        assert!(parse_url("ftp://x/").is_none() && parse_url("https:///").is_none() && parse_url("nothing").is_none());
        assert_eq!(resolve("https://a.com/x/y?z", "/n"), "https://a.com/n");
        assert_eq!(resolve("https://a.com/x/y?z", "n"), "https://a.com/x/n");
        assert_eq!(resolve("https://a.com/x/y", "//b.com/m"), "https://b.com/m");
        assert_eq!(resolve("https://a.com", "http://c.com/"), "http://c.com/");
        // the ERP's AI turns itself on only when curl is there (Chat::enabled)
        assert!(super::super::text::extension_loaded(&[Value::from("curl")]).truthy());
        assert!(super::super::text::extension_loaded(&[Value::from("openssl")]).truthy());
    }

    #[test]
    fn a_host_that_is_not_there_is_said_at_once() {
        let t = Instant::now();
        assert_eq!(dial("no-such-host.invalid", 443, Duration::from_secs(5)).err().map(|e| e.0), Some(6));
        // a port nothing listens on: refused, not waited for
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        assert_eq!(dial("127.0.0.1", port, Duration::from_secs(5)).err().map(|e| e.0), Some(7));
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    /// A server here that answers each connection with the next of `answers`, and gives back
    /// what each request was.
    fn serve(answers: Vec<Vec<u8>>) -> (u16, std::sync::mpsc::Receiver<String>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for a in answers {
                let (mut s, _) = l.accept().unwrap();
                let mut req = Vec::new();
                let mut buf = [0u8; 4096];
                // the head, then the body its Content-Length says
                loop {
                    let n = s.read(&mut buf).unwrap();
                    req.extend_from_slice(&buf[..n]);
                    let t = String::from_utf8_lossy(&req).to_string();
                    if let Some(end) = t.find("\r\n\r\n") {
                        let len = t.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                        if req.len() >= end + 4 + len {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                tx.send(String::from_utf8_lossy(&req).to_string()).unwrap();
                s.write_all(&a).unwrap();
            }
        });
        (port, rx)
    }

    fn opt(h: &Value, n: &str, v: Value) {
        assert!(curl_setopt(&mut [h.clone(), Value::Int(constant(n).unwrap().int()), v]).unwrap().truthy(), "{n}");
    }

    fn info(h: &Value, n: &str) -> Value {
        curl_getinfo(&mut [h.clone(), constant(n).unwrap()]).unwrap()
    }

    #[test]
    fn curl_posts_follows_and_reads_chunked_and_gzip() {
        let gz = phai_gzip::gzip(b"compressed body");
        let mut third = b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: ".to_vec();
        third.extend_from_slice(format!("{}\r\n\r\n", gz.len()).as_bytes());
        third.extend_from_slice(&gz);
        let (port, rx) = serve(vec![
            b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 201 Created\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\n\r\n5\r\n{\"a\":\r\n4\r\n\"\xe0\xb8\x81\r\n2\r\n\"}\r\n0\r\n\r\n".to_vec(),
            b"HTTP/1.1 302 Found\r\nLocation: /next?x=1\r\nContent-Length: 0\r\n\r\n".to_vec(),
            third,
        ]);
        let h = curl_init(&mut [Value::from(format!("http://127.0.0.1:{port}/api"))]).unwrap();
        opt(&h, "CURLOPT_RETURNTRANSFER", Value::Bool(true));
        opt(&h, "CURLOPT_HTTPHEADER", Value::from(Array::from_values([Value::from("Content-Type: application/json"), Value::from("X-Key: k")])));
        opt(&h, "CURLOPT_POSTFIELDS", Value::from("{\"q\":\"ไผ่\"}"));
        opt(&h, "CURLOPT_TIMEOUT", Value::Int(10));
        let body = curl_exec(&mut [h.clone()]).unwrap();
        assert_eq!(body.string().as_str(), "{\"a\":\"\u{0e01}\"}");
        assert_eq!(info(&h, "CURLINFO_RESPONSE_CODE").int(), 201);
        assert_eq!(info(&h, "CURLINFO_CONTENT_TYPE").string().as_str(), "application/json");
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /api HTTP/1.1\r\n"), "{req}");
        assert!(req.contains("X-Key: k\r\n") && req.contains(&format!("Content-Length: {}\r\n", "{\"q\":\"ไผ่\"}".len())) && req.ends_with("{\"q\":\"ไผ่\"}"), "{req}");
        assert_eq!(req.matches("Content-Type").count(), 1, "{req}");

        // a redirect followed: the POST becomes a GET, the body arrives unzipped
        let h = curl_init(&mut [Value::from(format!("http://127.0.0.1:{port}/old"))]).unwrap();
        opt(&h, "CURLOPT_RETURNTRANSFER", Value::Bool(true));
        opt(&h, "CURLOPT_FOLLOWLOCATION", Value::Bool(true));
        opt(&h, "CURLOPT_ENCODING", Value::from(""));
        opt(&h, "CURLOPT_POSTFIELDS", Value::from("a=1"));
        assert_eq!(curl_exec(&mut [h.clone()]).unwrap().string().as_str(), "compressed body");
        assert!(rx.recv().unwrap().starts_with("POST /old "));
        let second = rx.recv().unwrap();
        assert!(second.starts_with("GET /next?x=1 HTTP/1.1") && !second.contains("a=1"), "{second}");
        assert_eq!(info(&h, "CURLINFO_REDIRECT_COUNT").int(), 1);
        assert!(info(&h, "CURLINFO_EFFECTIVE_URL").string().ends_with("/next?x=1"));
    }

    #[test]
    fn curl_says_why_it_failed() {
        let h = curl_init(&mut [Value::from("https://no-such-host.invalid/")]).unwrap();
        opt(&h, "CURLOPT_RETURNTRANSFER", Value::Bool(true));
        assert!(matches!(curl_exec(&mut [h.clone()]).unwrap(), Value::Bool(false)));
        assert_eq!(curl_errno(&mut [h.clone()]).unwrap().int(), 6);
        assert!(curl_error(&mut [h.clone()]).unwrap().string().contains("no-such-host.invalid"));
        assert_eq!(info(&h, "CURLINFO_RESPONSE_CODE").int(), 0);
        // a server that takes the connection and never answers: the time limit holds
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = curl_init(&mut [Value::from(format!("http://127.0.0.1:{port}/"))]).unwrap();
        opt(&h, "CURLOPT_RETURNTRANSFER", Value::Bool(true));
        opt(&h, "CURLOPT_TIMEOUT_MS", Value::Int(300));
        let t = Instant::now();
        assert!(matches!(curl_exec(&mut [h.clone()]).unwrap(), Value::Bool(false)));
        assert_eq!(curl_errno(&mut [h.clone()]).unwrap().int(), 28);
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        drop(l);
        // what is not a handle
        assert!(matches!(curl_exec(&mut [Value::Int(1)]).unwrap(), Value::Bool(false)));
        assert!(!curl_setopt(&mut [Value::Null, Value::Int(13), Value::Int(1)]).unwrap().truthy());
    }

    #[test]
    fn a_socket_speaks_lines_both_ways() {
        let (port, rx) = serve(vec![b"220 ready\r\n250-hello\r\n250 OK\r\n".to_vec()]);
        let mut a = [Value::from(format!("tcp://127.0.0.1:{port}")), Value::Null, Value::Null, Value::Int(5)];
        let s = stream_socket_client(&mut a).unwrap();
        assert_eq!(a[1].int(), 0);
        assert!(super::super::proc::is_res_obj(&s));
        assert!(stream_set_timeout(&mut [s.clone(), Value::Int(5)]).unwrap().truthy());
        let w = super::super::proc::fwrite(&[s.clone(), Value::from("EHLO me\r\n\r\n")]);
        assert_eq!(w.int(), 11);
        assert_eq!(rx.recv().unwrap(), "EHLO me\r\n\r\n");
        let line = |s: &Value| super::super::proc::fgets(&[s.clone()]).string().to_string();
        assert_eq!(line(&s), "220 ready\r\n");
        assert_eq!(line(&s), "250-hello\r\n");
        assert_eq!(line(&s), "250 OK\r\n");
        // bytes still waiting are refused for STARTTLS: none here, but the server has closed
        assert!(super::super::proc::fclose(&[s.clone()]).truthy());
        assert!(!super::super::proc::is_resource(&[s.clone()]).truthy());
        // refused, and said through the references
        let mut a = [Value::from("tcp://no-such-host.invalid:25"), Value::Null, Value::Null, Value::Int(5)];
        assert!(matches!(stream_socket_client(&mut a).unwrap(), Value::Bool(false)));
        assert!(a[2].string().contains("no-such-host.invalid"));
    }

    fn ctx(opts: &[(&str, Value)]) -> Value {
        let mut http = Array::new();
        for (k, v) in opts {
            http.set(Key::from(*k), v.clone());
        }
        let mut all = Array::new();
        all.set(Key::from("http"), Value::from(http));
        stream_context_create(&mut [Value::from(all)]).unwrap()
    }

    fn get(url: &str, c: &Value) -> Value {
        super::super::file::file_get_contents(&[Value::from(url), Value::Bool(false), c.clone()])
    }

    fn last_headers() -> Vec<String> {
        http_get_last_response_headers(&mut []).unwrap().values().map(|v| v.string().to_string()).collect()
    }

    #[test]
    fn file_get_contents_reads_http_as_php_does() {
        let (port, rx) = serve(vec![
            b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 11\r\n\r\n{\"ok\":true}".to_vec(),
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 16\r\n\r\n{\"error\":\"none\"}".to_vec(),
            b"HTTP/1.1 404 Not Found\r\nContent-Length: 2\r\n\r\nno".to_vec(),
            b"HTTP/1.1 302 Found\r\nLocation: /b\r\nContent-Length: 5\r\n\r\nmoved".to_vec(),
            b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nhere".to_vec(),
            b"HTTP/1.1 302 Found\r\nLocation: /c\r\nContent-Length: 5\r\n\r\nmoved".to_vec(),
        ]);
        let base = format!("http://127.0.0.1:{port}");
        assert!(http_get_last_response_headers(&mut []).unwrap().is_null(), "nothing read yet");
        // the ERP's e-signature call: a signed POST, its body read whatever the status
        let c = ctx(&[
            ("method", Value::from("POST")),
            ("header", Value::from("Content-Type: application/json\r\nAccept: application/json\r\nConnection: close\r\nX-Phai-Sign: abc")),
            ("content", Value::from("{\"q\":\"ไผ่\"}")),
            ("timeout", Value::Int(10)),
            ("ignore_errors", Value::Bool(true)),
            ("follow_location", Value::Int(0)),
        ]);
        assert_eq!(get(&format!("{base}/api/v1/x"), &c).string().as_str(), "{\"ok\":true}");
        assert_eq!(last_headers(), ["HTTP/1.1 201 Created", "Content-Type: application/json", "Content-Length: 11"]);
        let req = rx.recv().unwrap();
        assert!(req.starts_with("POST /api/v1/x HTTP/1.1\r\n") && req.contains("X-Phai-Sign: abc\r\n") && req.ends_with("{\"q\":\"ไผ่\"}"), "{req}");
        assert_eq!(req.matches("Connection:").count(), 1, "{req}");
        // an error status: its body with ignore_errors, false without (the headers kept either way)
        assert_eq!(get(&format!("{base}/e"), &c).string().as_str(), "{\"error\":\"none\"}");
        rx.recv().unwrap();
        assert!(matches!(get(&format!("{base}/e"), &Value::Null), Value::Bool(false)));
        assert_eq!(last_headers()[0], "HTTP/1.1 404 Not Found");
        assert!(rx.recv().unwrap().starts_with("GET /e HTTP/1.1"));
        // redirects followed by default, every answer's headers in turn; not with follow_location 0
        assert_eq!(get(&format!("{base}/a"), &Value::Null).string().as_str(), "here");
        let h = last_headers();
        assert_eq!((h[0].as_str(), h[3].as_str()), ("HTTP/1.1 302 Found", "HTTP/1.1 200 OK"), "{h:?}");
        rx.recv().unwrap();
        rx.recv().unwrap();
        let no_follow = ctx(&[("follow_location", Value::Int(0))]);
        assert_eq!(get(&format!("{base}/a"), &no_follow).string().as_str(), "moved");
        // nobody there: false, and no headers
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let gone = l.local_addr().unwrap().port();
        drop(l);
        assert!(matches!(get(&format!("http://127.0.0.1:{gone}/"), &Value::Null), Value::Bool(false)));
        assert!(http_get_last_response_headers(&mut []).unwrap().is_null());
        // the options read back; opcache is not running
        assert_eq!(ctx_opt(&stream_context_get_options(&mut [c]).unwrap(), "http", "method").unwrap().string().as_str(), "POST");
        assert!(matches!(opcache_invalidate(&mut [Value::from("config.php"), Value::Bool(true)]).unwrap(), Value::Bool(false)));
    }

    /// Real servers over the network (PHAI_TLS_NET=1): https through phai-tls, and STARTTLS.
    #[test]
    fn real_https_servers_answer() {
        if std::env::var("PHAI_TLS_NET").is_err() {
            return;
        }
        for url in ["https://example.com/", "https://api.github.com/zen", "https://www.google.com/robots.txt", "https://phai-studio.monrak.net/", "https://www.rd.go.th/"] {
            let h = curl_init(&mut [Value::from(url)]).unwrap();
            opt(&h, "CURLOPT_RETURNTRANSFER", Value::Bool(true));
            opt(&h, "CURLOPT_USERAGENT", Value::from("phs-curl"));
            opt(&h, "CURLOPT_TIMEOUT", Value::Int(20));
            opt(&h, "CURLOPT_FOLLOWLOCATION", Value::Bool(true));
            let t = Instant::now();
            let body = curl_exec(&mut [h.clone()]).unwrap();
            let code = info(&h, "CURLINFO_RESPONSE_CODE").int();
            println!("{url}: {code} {} bytes in {:?} {}", body.bytes().len(), t.elapsed(), curl_error(&mut [h.clone()]).unwrap().string());
            assert_eq!(code, 200, "{url}");
        }
        // SMTP's STARTTLS as the ERP's Mail.php does it, no sign-in: EHLO, STARTTLS, EHLO, QUIT
        let mut a = [Value::from("tcp://smtp.gmail.com:587"), Value::Null, Value::Null, Value::Int(20)];
        let s = stream_socket_client(&mut a).unwrap();
        let line = |s: &Value| super::super::proc::fgets(&[s.clone()]).string().to_string();
        let reply = |s: &Value| {
            let mut r = String::new();
            loop {
                let l = line(s);
                r.push_str(&l);
                if l.len() < 4 || l.as_bytes()[3] == b' ' {
                    return r;
                }
            }
        };
        assert!(reply(&s).starts_with("220"));
        super::super::proc::fwrite(&[s.clone(), Value::from("EHLO phs.test\r\n")]);
        assert!(reply(&s).contains("STARTTLS"));
        super::super::proc::fwrite(&[s.clone(), Value::from("STARTTLS\r\n")]);
        assert!(reply(&s).starts_with("220"));
        assert!(stream_socket_enable_crypto(&mut [s.clone(), Value::Bool(true), Value::Int(97)]).unwrap().truthy());
        super::super::proc::fwrite(&[s.clone(), Value::from("EHLO phs.test\r\n")]);
        let after = reply(&s);
        println!("smtp.gmail.com after STARTTLS: {}", after.lines().find(|l| l.contains("AUTH")).unwrap_or(""));
        assert!(after.contains("AUTH"), "{after}");
        super::super::proc::fwrite(&[s.clone(), Value::from("QUIT\r\n")]);
        assert!(reply(&s).starts_with("221"));
        super::super::proc::fclose(&[s]);
        let h = curl_init(&mut [Value::from("https://expired.badssl.com/")]).unwrap();
        opt(&h, "CURLOPT_RETURNTRANSFER", Value::Bool(true));
        assert!(matches!(curl_exec(&mut [h.clone()]).unwrap(), Value::Bool(false)));
        println!("expired: {} {}", curl_errno(&mut [h.clone()]).unwrap().int(), curl_error(&mut [h.clone()]).unwrap().string());
        assert_eq!(curl_errno(&mut [h.clone()]).unwrap().int(), 60, "an expired certificate is CURLE_PEER_FAILED_VERIFICATION");
        let h = curl_init(&mut [Value::from("https://revoked.badssl.com/")]).unwrap();
        opt(&h, "CURLOPT_RETURNTRANSFER", Value::Bool(true));
        assert!(matches!(curl_exec(&mut [h.clone()]).unwrap(), Value::Bool(false)));
        println!("revoked: {} {}", curl_errno(&mut [h.clone()]).unwrap().int(), curl_error(&mut [h.clone()]).unwrap().string());
        assert_eq!(curl_errno(&mut [h.clone()]).unwrap().int(), 60, "a revoked certificate is refused");
    }
}
