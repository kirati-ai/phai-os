//! A request as a page sees it (`req` in a `.phs`, `req: &Request` in a `.rs`), and the answers a
//! `.rs` gives (docs/phs.md 6).

use std::fmt::Display;
use std::path::PathBuf;

use crate::esc::ToJson;

/// What can go wrong in a page's code: any error, `?` works on all of them.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// `load` (or anything it calls) gives this when what the URL names is not there: the answer is 404.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotFound;

impl std::fmt::Display for NotFound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("not found")
    }
}
impl std::error::Error for NotFound {}

/// `return Err(not_found())` in `load`.
pub fn not_found() -> Error {
    Box::new(NotFound)
}

/// A field of a form that could not be read as its type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    pub field: String,
    pub th: String,
}

pub struct Request {
    pub(crate) http: phai_http::Request,
    path: String,
    pub(crate) params: Vec<(String, String)>,
    query: Vec<(String, String)>,
    pub(crate) form: Vec<(String, String)>,
    pub(crate) errors: Vec<FieldError>,
    pub(crate) dev: bool,
    /// This visitor's CSRF token (from the cookie, or new; a new one when the session is renewed).
    csrf: std::cell::RefCell<String>,
    /// The session's id and values, read when first asked for.
    session: std::cell::RefCell<Option<(String, Vec<(String, String)>)>>,
    pub(crate) sessions: Option<std::sync::Arc<crate::secure::Sessions>>,
    /// Header fields the answer must carry (`Set-Cookie`), shared with [`crate::Answer`].
    pub(crate) set: std::rc::Rc<std::cell::RefCell<Vec<(String, String)>>>,
    /// Files sent with a `multipart/form-data` form, on disk until the request ends.
    uploads: std::cell::RefCell<Vec<crate::upload::Upload>>,
    /// This answer's CSP nonce: every `<script>` of the page carries it, nothing injected does.
    pub(crate) nonce: String,
    /// The visitor's address (the TCP peer, or REMOTE_ADDR from the web server in front).
    pub(crate) ip: Option<std::net::IpAddr>,
    pub(crate) backoff: Option<std::sync::Arc<crate::guard::Backoff>>,
}

/// What [`Request::login`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    /// Too many wrong passwords lately: try again after this; the password was not checked.
    Wait(std::time::Duration),
    /// The password was wrong (counted).
    Wrong,
    /// Signed in: a new session holds `user`.
    Signed,
}

impl Request {
    /// A request from what phai-http read; `path` is already decoded and checked.
    pub fn new(http: phai_http::Request, path: String, dev: bool) -> Request {
        Request::new_gated(http, path, dev, None)
    }

    /// [`Request::new`] for a request that changes something: with `gate` (the visitor's CSRF
    /// token) a multipart form keeps no file unless its token is right (`upload::Gate`).
    pub(crate) fn new_gated(http: phai_http::Request, path: String, dev: bool, gate: Option<&str>) -> Request {
        let mut form = http.form();
        let mut uploads = Vec::new();
        if let Some(b) = http.header("content-type").and_then(crate::upload::boundary) {
            let gate = gate.map_or(crate::upload::Gate::Open, |t| crate::upload::Gate::new(Some(t), http.header("x-csrf-token")));
            if let Ok((fields, files)) = crate::upload::parse_stream(&mut &http.body[..], &b, &crate::upload::folder(), gate, &crate::upload::Caps::NONE) {
                form = fields;
                uploads = files;
            }
        }
        Request::new_with_parts(http, path, dev, form, uploads)
    }

    /// A request whose form was read already: a multipart body read off the connection as it
    /// came (`upload::parse_stream`), so `http.body` is empty.
    pub(crate) fn new_with_parts(http: phai_http::Request, path: String, dev: bool, form: Vec<(String, String)>, uploads: Vec<crate::upload::Upload>) -> Request {
        let query = http.query_pairs();
        let set = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let https = crate::secure::is_https(&http);
        let csrf = match http.cookie(&crate::secure::cookie_name(crate::secure::CSRF_COOKIE, https)).filter(|c| crate::secure::is_token(c)) {
            Some(c) => c,
            None => {
                let t = crate::secure::token();
                let c = crate::secure::cookie(&crate::secure::cookie_name(crate::secure::CSRF_COOKIE, https), &t, https, None);
                set.borrow_mut().push(("Set-Cookie".to_string(), c));
                t
            }
        };
        Request { http, path, params: Vec::new(), query, form, errors: Vec::new(), dev, csrf: std::cell::RefCell::new(csrf), session: Default::default(), sessions: None, set, uploads: std::cell::RefCell::new(uploads), nonce: crate::secure::token()[..32].to_string(), ip: None, backoff: None }
    }

    /// The files sent with the form (`<form method="post" enctype="multipart/form-data">`); each
    /// one not kept with [`crate::upload::Upload::save_to`] is deleted when the request ends.
    pub fn uploads(&self) -> std::cell::RefMut<'_, Vec<crate::upload::Upload>> {
        self.uploads.borrow_mut()
    }

    /// The visitor's address, when known.
    pub fn ip(&self) -> Option<std::net::IpAddr> {
        self.ip
    }

    /// The keys a login is counted under: this name from this address and this address alone
    /// (each up to 15 minutes), and the name from everywhere (never more than 2 seconds: enough
    /// to slow many addresses guessing one name, too little to lock its owner out). No address
    /// (no trusted way to know it): the name alone. The audit of 2026-12-12: the name alone used
    /// to wait up to 15 minutes, so anyone could keep its owner out with one wrong try in 15 minutes.
    fn backoff_keys(&self, name: &str) -> Vec<(String, std::time::Duration)> {
        const LONG: std::time::Duration = std::time::Duration::from_secs(15 * 60);
        const SHORT: std::time::Duration = std::time::Duration::from_secs(2);
        let name = name.trim().to_lowercase();
        let mut keys = vec![(format!("name:{name}"), SHORT)];
        // an IPv6 address by its /64, as the door counts it: a new address from the same network is
        // no fresh start (the audit of 2026-12-12, v3 MED-01)
        if let Some(ip) = self.ip.map(crate::guard::bucket) {
            keys.push((format!("pair:{ip}\n{name}"), LONG));
            keys.push((format!("ip:{ip}"), LONG));
        }
        keys
    }

    /// How long a login for `name` from this visitor must still wait (after 3 wrong passwords
    /// for this name from this address, or from this address for any names: 1 s, 2 s, 4 s ...
    /// at most 15 minutes; for this name from all addresses together at most 2 seconds). A login
    /// page checks this before it checks the password, and says how long.
    pub fn login_wait(&self, name: &str) -> Option<std::time::Duration> {
        let b = self.backoff.as_ref()?;
        self.backoff_keys(name).iter().filter_map(|(k, longest)| b.wait(k).map(|w| w.min(*longest))).max()
    }

    /// A wrong password for `name`: counted under each key.
    pub fn login_failed(&self, name: &str) {
        if let Some(b) = &self.backoff {
            for (k, longest) in self.backoff_keys(name) {
                b.failed_up_to(&k, longest);
            }
            eprintln!("phs: refused login {} from {}", if name.len() <= 64 { name } else { "(long)" }.chars().filter(|c| !c.is_control()).collect::<String>(), self.ip.map(|i| i.to_string()).unwrap_or_default());
        }
    }

    /// The right password: this name starts again, from this address and everywhere. The
    /// address's own count is kept: signing in to one's own account must not wash away the wrong
    /// guesses made at others' (the audit of 2026-12-12).
    pub fn login_ok(&self, name: &str) {
        if let Some(b) = &self.backoff {
            for (k, _) in self.backoff_keys(name) {
                if !k.starts_with("ip:") {
                    b.ok(&k);
                }
            }
        }
    }

    /// A login done whole, so no step is forgotten (Fable's review F-22): first the wait for this
    /// name and address ([`Request::login_wait`]; the password is not checked meanwhile), then
    /// `right()` checks the password; a wrong one is counted ([`Request::login_failed`]), a right
    /// one starts the name afresh ([`Request::login_ok`]) and gives a new session and CSRF token
    /// ([`Request::renew_session`]), into which `user` is written as the session's `user`.
    ///
    /// ```ignore
    /// match req.login(&name, || secure::verify_password(&pass, &hash_of(&name))) {
    ///     Login::Signed => Reply::redirect("/"),
    ///     Login::Wait(d) => ..., // "try again in d"
    ///     Login::Wrong => ...,
    /// }
    /// ```
    pub fn login(&self, user: &str, right: impl FnOnce() -> bool) -> Login {
        if let Some(d) = self.login_wait(user) {
            return Login::Wait(d);
        }
        if !right() {
            self.login_failed(user);
            return Login::Wrong;
        }
        self.login_ok(user);
        self.renew_session();
        self.set_session("user", user);
        Login::Signed
    }

    /// This answer's CSP nonce (`'nonce-...'`), for a script the page adds by other means.
    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    /// ` nonce="..."`, what the compiler puts in every `<script>` start tag of a page.
    pub fn nonce_attr(&self) -> String {
        format!(" nonce=\"{}\"", self.nonce)
    }

    /// Sets a field of the answer, one of PHS's own safe ones too (`Content-Security-Policy`,
    /// `Permissions-Policy`): the page's value takes its place. A page that loosens one says so
    /// in its own code, where `phs audit` sees it.
    pub fn set_header(&self, name: &str, value: &str) {
        let clean = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>();
        self.set.borrow_mut().push((clean(name), clean(value)));
    }

    /// This visitor's CSRF token, for a `fetch` from the page (`X-CSRF-Token`); forms get it
    /// without asking.
    pub fn csrf(&self) -> String {
        self.csrf.borrow().clone()
    }

    /// The hidden field every `<form method="post">` carries (phs-compile puts it in).
    pub fn csrf_field(&self) -> String {
        format!("<input type=\"hidden\" name=\"{}\" value=\"{}\">", crate::secure::CSRF_FIELD, self.csrf.borrow())
    }

    fn session_name(&self) -> String {
        crate::secure::cookie_name(crate::secure::SESSION_COOKIE, crate::secure::is_https(&self.http))
    }

    fn session_cookie(&self, id: &str, max_age: Option<u64>) {
        let name = self.session_name();
        let c = crate::secure::cookie(&name, id, crate::secure::is_https(&self.http), max_age);
        let mut set = self.set.borrow_mut();
        set.retain(|(n, v)| !(n == "Set-Cookie" && v.starts_with(&format!("{name}="))));
        set.push(("Set-Cookie".to_string(), c));
    }

    /// The session, read once: its id and values, or `None` with no session.
    fn load_session(&self) {
        let mut s = self.session.borrow_mut();
        if s.is_some() {
            return;
        }
        let Some(store) = &self.sessions else { return };
        if let Some(id) = self.http.cookie(&self.session_name()).filter(|c| crate::secure::is_token(c)) {
            if let Some(values) = store.get(&id) {
                *s = Some((id, values));
            }
        }
    }

    /// A value kept in this visitor's session (`req.session("user")`).
    pub fn session(&self, key: &str) -> Option<String> {
        self.load_session();
        self.session.borrow().as_ref().and_then(|(_, v)| v.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()))
    }

    /// Keeps a value in the session, starting one (and its cookie) if there is none.
    pub fn set_session(&self, key: &str, value: impl Into<String>) {
        self.load_session();
        let Some(store) = &self.sessions else { return };
        let mut s = self.session.borrow_mut();
        if s.is_none() {
            let id = crate::secure::token();
            self.session_cookie(&id, None);
            *s = Some((id, Vec::new()));
        }
        let (id, values) = s.as_mut().unwrap();
        let value = value.into();
        match values.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => values.push((key.to_string(), value)),
        }
        store.put(id, values.clone());
    }

    pub fn remove_session(&self, key: &str) {
        self.load_session();
        let Some(store) = &self.sessions else { return };
        if let Some((id, values)) = self.session.borrow_mut().as_mut() {
            values.retain(|(k, _)| k != key);
            store.put(id, values.clone());
        }
    }

    /// A new id for the same session: call it when someone logs in, so an id known before
    /// (planted by someone else) is worth nothing after. The CSRF token is new too: one planted
    /// before the login (a cookie set from a neighbour site over HTTP) is worth nothing after
    /// either (the audit of 2026-12-12, v3 MED-02); forms of this answer already carry the new one.
    pub fn renew_session(&self) {
        self.renew_csrf();
        self.load_session();
        let Some(store) = &self.sessions else { return };
        let mut s = self.session.borrow_mut();
        let values = match s.take() {
            Some((old, values)) => {
                store.remove(&old);
                values
            }
            None => Vec::new(),
        };
        let id = crate::secure::token();
        store.put(&id, values.clone());
        self.session_cookie(&id, None);
        *s = Some((id, values));
    }

    fn renew_csrf(&self) {
        let https = crate::secure::is_https(&self.http);
        let name = crate::secure::cookie_name(crate::secure::CSRF_COOKIE, https);
        let t = crate::secure::token();
        let mut set = self.set.borrow_mut();
        set.retain(|(n, v)| !(n == "Set-Cookie" && v.starts_with(&format!("{name}="))));
        set.push(("Set-Cookie".to_string(), crate::secure::cookie(&name, &t, https, None)));
        *self.csrf.borrow_mut() = t;
    }

    /// Ends the session (log out): its values are gone and the browser forgets the cookie.
    pub fn end_session(&self) {
        self.load_session();
        if let (Some(store), Some((id, _))) = (&self.sessions, self.session.borrow_mut().take()) {
            store.remove(&id);
        }
        if self.http.cookie(&self.session_name()).is_some() {
            self.session_cookie("", Some(0));
        }
    }

    /// A request for tests: `GET` of a path with its query.
    pub fn get(target: &str) -> Request {
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let http = phai_http::Request {
            method: "GET".into(),
            target: target.into(),
            path: path.into(),
            query: query.into(),
            minor: 1,
            headers: vec![("host".into(), "localhost".into())],
            body: Vec::new(),
        };
        let decoded = crate::route::decode_path(path).unwrap_or_else(|| path.to_string());
        Request::new(http, decoded, false)
    }

    pub fn method(&self) -> &str {
        &self.http.method
    }

    /// The path, decoded (`/สินค้า`, never `/%E0%B8...`).
    pub fn path(&self) -> &str {
        &self.path
    }

    /// A part of the path named by a file `[id].phs`: `req.param("id")`. Empty if there is none.
    pub fn param(&self, name: &str) -> &str {
        self.params.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str()).unwrap_or("")
    }

    /// Every name and value of the query, decoded, in order (`?id=5&tab=2`): a page that sends a
    /// form back to itself keeps them (phs-form).
    pub fn queries(&self) -> &[(String, String)] {
        &self.query
    }

    /// A value of the query (`?q=ไผ่`).
    pub fn query(&self, name: &str) -> Option<&str> {
        self.query.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// A field of the form that was sent (POST, `application/x-www-form-urlencoded`).
    pub fn form(&self, name: &str) -> Option<&str> {
        self.form.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    /// Every value of a field (checkboxes of one name, `<select multiple>`).
    pub fn form_all(&self, name: &str) -> Vec<&str> {
        self.form.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.http.header(name)
    }

    /// Every header field as it came, names in lower case, in the order sent (phs-form copies the
    /// ones a form's `load` may read: `Ui::header`).
    pub fn headers(&self) -> &[(String, String)] {
        &self.http.headers
    }

    pub fn cookie(&self, name: &str) -> Option<String> {
        self.http.cookie(name)
    }

    /// Why a field of the form sent was refused, to show beside it (docs/phs.md 6).
    pub fn form_error(&self, field: &str) -> Option<&str> {
        self.errors.iter().find(|e| e.field == field).map(|e| e.th.as_str())
    }

    pub fn form_errors(&self) -> &[FieldError] {
        &self.errors
    }

    /// For tests outside phs (phs-form's): this request with a store of sessions, as the server
    /// gives each request its site's.
    #[doc(hidden)]
    pub fn with_sessions(mut self, store: std::sync::Arc<crate::secure::Sessions>) -> Request {
        self.sessions = Some(store);
        self
    }

    /// For tests outside phs: the header fields this request's answer will carry so far (its
    /// `Set-Cookie`s: a test sends the session's cookie back on the next request).
    #[doc(hidden)]
    pub fn fields_set(&self) -> Vec<(String, String)> {
        self.set.borrow().clone()
    }

    /// Set by the site's routes when a form came back wrong; the page is shown again with them.
    #[doc(hidden)]
    pub fn set_form_errors(&mut self, errors: Vec<FieldError>) {
        self.errors = errors;
    }

    /// Run from `phs dev`.
    pub fn is_dev(&self) -> bool {
        self.dev
    }

    /// The action of a form sent to `?name` (`<form method="post" action="?buy">`).
    pub fn action(&self) -> Option<&str> {
        self.query.iter().find(|(n, v)| v.is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).map(|(n, _)| n.as_str())
    }

    /// The request as PHP's server side sees it (php::sapi), for a page of a site converted from
    /// PHP: `script` its entry as the web server named it (`/index.php`), `root` the folder its
    /// `public/` was. The form as phs read it (a multipart one's files: not in `$_FILES` yet).
    pub fn incoming(&self, script: &str, root: &str) -> crate::php::sapi::Incoming {
        crate::php::sapi::Incoming {
            method: self.http.method.clone(),
            target: self.http.target.clone(),
            query: self.http.query.clone(),
            form: self.form.clone(),
            headers: self.http.headers.iter().map(|(n, v)| (n.to_ascii_lowercase(), v.clone())).collect(),
            body: self.http.body.clone(),
            remote: self.ip.map_or_else(|| "127.0.0.1".to_string(), |ip| ip.to_string()),
            https: crate::secure::is_https(&self.http),
            script: script.to_string(),
            root: root.to_string(),
        }
    }

    pub fn body(&self) -> &[u8] {
        &self.http.body
    }
}

/// The body of an answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    Bytes(Vec<u8>),
    /// A file of the site's folder, sent a piece at a time: a path relative to it, opened
    /// beneath it (no `..`, no link out, no part beginning with `.`).
    File(PathBuf),
    /// The same, beneath the site's data folder (`$PHS_DATA`, else `data/`).
    DataFile(PathBuf),
    /// Any path at all: [`Reply::file_anywhere`], which `phs audit` names.
    AnyFile(PathBuf),
}

/// An answer a `.rs` gives (a POST handler, an API route).
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub fields: Vec<(String, String)>,
    pub body: Body,
}

impl From<crate::php::sapi::Outgoing> for Reply {
    /// What a page converted from PHP answered (php::sapi::finish), every byte of it.
    fn from(o: crate::php::sapi::Outgoing) -> Reply {
        let mut fields = o.fields;
        // PHP sends only what the site said: server.rs adds no page fields to it (AS_PHP)
        fields.push((AS_PHP.to_string(), String::new()));
        Reply { status: o.status, fields, body: Body::Bytes(o.body) }
    }
}

/// The mark a reply from a page converted from PHP carries to the server, never sent: such a
/// page answers with what the site itself sent, as PHP does, and gets none of the fields phs adds
/// to its own pages. Its inline scripts carry no nonce and a phs Content-Security-Policy would stop
/// them (Phai ERP's `window.PHAI_LANG`, 2026-12-14); a Permissions-Policy would stop its camera.
/// A NUL in the name: no header a site writes can be it.
pub const AS_PHP: &str = "\0phs-as-php";

impl Reply {
    pub fn status(status: u16) -> Reply {
        Reply { status, fields: Vec::new(), body: Body::Bytes(Vec::new()) }
    }

    pub fn with(mut self, name: &str, value: &str) -> Reply {
        self.fields.push((name.to_string(), value.to_string()));
        self
    }

    pub fn html(html: impl Into<String>) -> Reply {
        Reply { status: 200, fields: vec![("Content-Type".into(), "text/html; charset=utf-8".into())], body: Body::Bytes(html.into().into_bytes()) }
    }

    pub fn text(text: impl Into<String>) -> Reply {
        Reply { status: 200, fields: vec![("Content-Type".into(), "text/plain; charset=utf-8".into())], body: Body::Bytes(text.into().into_bytes()) }
    }

    pub fn json(v: &(impl ToJson + ?Sized)) -> Reply {
        Reply {
            status: 200,
            fields: vec![("Content-Type".into(), "application/json".into())],
            body: Body::Bytes(crate::esc::json(v).into_bytes()),
        }
    }

    /// A file of the site, sent a piece at a time, its type from its name. `path` is relative to
    /// the site's folder and stays beneath it: `..`, an absolute path, a link that leads out, or
    /// a part beginning with `.` (`.env`, `.sessions`) answers 404 (the audit of 2026-12-12: a
    /// name from a visitor could have reached /etc/passwd).
    pub fn file(path: impl Into<PathBuf>) -> Reply {
        let path = path.into();
        let kind = crate::files::content_type(&path);
        Reply { status: 200, fields: vec![("Content-Type".into(), kind.into())], body: Body::File(path) }
    }

    /// A file beneath the site's data folder (`$PHS_DATA`, else `data/`), such as an upload kept
    /// there; the same rules as [`Reply::file`].
    pub fn data_file(path: impl Into<PathBuf>) -> Reply {
        let path = path.into();
        let kind = crate::files::content_type(&path);
        Reply { status: 200, fields: vec![("Content-Type".into(), kind.into())], body: Body::DataFile(path) }
    }

    /// Any file the program can read, by its full path. Never with a name a visitor gave:
    /// `phs audit` names every use, to be accepted with a reason.
    pub fn file_anywhere(path: impl Into<PathBuf>) -> Reply {
        let path = path.into();
        let kind = crate::files::content_type(&path);
        Reply { status: 200, fields: vec![("Content-Type".into(), kind.into())], body: Body::AnyFile(path) }
    }

    /// CSV (RFC 4180) that opens in a spreadsheet with its Thai right: UTF-8 with a BOM, CRLF,
    /// fields quoted when they need it. Downloaded as `name`.
    pub fn csv<R, I, V>(name: &str, rows: R) -> Reply
    where
        R: IntoIterator<Item = I>,
        I: IntoIterator<Item = V>,
        V: Display,
    {
        let mut out = String::from("\u{feff}");
        for row in rows {
            for (i, v) in row.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let v = v.to_string();
                // a field beginning with = + - @ is a formula to a spreadsheet: a quote keeps it text;
                // so is one after spaces or line breaks, which a spreadsheet may drop (the audit
                // of 2026-12-12, v3 MED-02)
                let formula = v.starts_with(['\t', '\r', '\n']) || v.trim_start_matches([' ', '\t', '\r', '\n']).starts_with(['=', '+', '-', '@']);
                if formula || v.contains([',', '"', '\n', '\r']) {
                    out.push('"');
                    if formula {
                        out.push('\'');
                    }
                    out.push_str(&v.replace('"', "\"\""));
                    out.push('"');
                } else {
                    out.push_str(&v);
                }
            }
            out.push_str("\r\n");
        }
        let safe: String = name.chars().filter(|c| !matches!(c, '"' | '\\' | '\r' | '\n' | '/')).collect();
        let ascii: String = safe.chars().map(|c| if c.is_ascii() { c } else { '_' }).collect();
        Reply {
            status: 200,
            fields: vec![
                ("Content-Type".into(), "text/csv; charset=utf-8".into()),
                // RFC 6266: a plain name, and the UTF-8 one (RFC 8187) for Thai names
                ("Content-Disposition".into(), format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{}", phai_http::url::percent_encode(&safe))),
            ],
            body: Body::Bytes(out.into_bytes()),
        }
    }

    /// 303 See Other: after a form, to a page of this site. A URL to another site, or one that is
    /// not a path (`//evil`, `javascript:`), becomes `/`, so a form cannot be made to send people away.
    pub fn redirect(to: &str) -> Reply {
        // a browser drops tabs and line breaks from a URL and reads `\` as `/`: `/\t/evil` and
        // `/\evil` are `//evil`, another site; so no control character and no `\` at all
        let safe = to.starts_with('/') && !to.starts_with("//") && !to.chars().any(|c| c.is_control() || c == '\\');
        Reply::status(303).with("Location", if safe { to } else { "/" })
    }

    /// 303 to another site, said on purpose.
    pub fn redirect_away(url: &str) -> Reply {
        Reply::status(303).with("Location", if crate::esc::url_allowed(url) { url } else { "/" })
    }

    pub fn not_found() -> Reply {
        Reply::status(404)
    }
}

/// Reading a form into a struct: `phs::form! { pub struct BuyForm { qty: u32, note: String } }`.
pub trait FromForm: Sized {
    fn from_form(req: &Request) -> std::result::Result<Self, Vec<FieldError>>;
}

/// One field: `None` when the form did not send it (an unticked checkbox).
pub trait FromField: Sized {
    fn from_field(v: Option<&str>) -> std::result::Result<Self, String>;
}

impl FromField for String {
    fn from_field(v: Option<&str>) -> std::result::Result<Self, String> {
        v.map(str::to_string).ok_or_else(|| "ต้องกรอก".to_string())
    }
}

impl FromField for bool {
    fn from_field(v: Option<&str>) -> std::result::Result<Self, String> {
        Ok(matches!(v, Some(s) if !s.is_empty() && s != "0" && s != "false" && s != "off"))
    }
}

impl<T: FromField> FromField for Option<T> {
    fn from_field(v: Option<&str>) -> std::result::Result<Self, String> {
        match v {
            None => Ok(None),
            Some(s) if s.trim().is_empty() => Ok(None),
            Some(s) => T::from_field(Some(s)).map(Some),
        }
    }
}

macro_rules! from_field_num {
    ($($t:ty: $what:expr),*) => {$(
        impl FromField for $t {
            fn from_field(v: Option<&str>) -> std::result::Result<Self, String> {
                let s = v.map(str::trim).unwrap_or("");
                if s.is_empty() {
                    return Err("ต้องกรอก".into());
                }
                crate::thai::arabic_digits(s).replace(',', "").parse().map_err(|_| format!("ต้องเป็น{}", $what))
            }
        }
    )*};
}
from_field_num!(i8: "จำนวนเต็ม", i16: "จำนวนเต็ม", i32: "จำนวนเต็ม", i64: "จำนวนเต็ม", isize: "จำนวนเต็ม",
    u8: "จำนวนเต็มไม่ติดลบ", u16: "จำนวนเต็มไม่ติดลบ", u32: "จำนวนเต็มไม่ติดลบ", u64: "จำนวนเต็มไม่ติดลบ", usize: "จำนวนเต็มไม่ติดลบ",
    f32: "ตัวเลข", f64: "ตัวเลข");

/// Declares a form's struct and reads it from a request, field by field, gathering every field
/// that is wrong (not only the first).
#[macro_export]
macro_rules! form {
    ($(#[$m:meta])* $vis:vis struct $name:ident { $($fvis:vis $f:ident : $t:ty),* $(,)? }) => {
        $(#[$m])* $vis struct $name { $($fvis $f: $t),* }
        impl $crate::FromForm for $name {
            fn from_form(req: &$crate::Request) -> ::std::result::Result<Self, ::std::vec::Vec<$crate::FieldError>> {
                let mut errors = ::std::vec::Vec::new();
                $(
                    let $f = match <$t as $crate::FromField>::from_field(req.form(stringify!($f))) {
                        Ok(v) => Some(v),
                        Err(th) => {
                            errors.push($crate::FieldError { field: stringify!($f).to_string(), th });
                            None
                        }
                    };
                )*
                if !errors.is_empty() {
                    return Err(errors);
                }
                Ok($name { $($f: $f.unwrap()),* })
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(body: &str) -> Request {
        let http = phai_http::Request {
            method: "POST".into(),
            target: "/shop?buy".into(),
            path: "/shop".into(),
            query: "buy".into(),
            minor: 1,
            headers: vec![("host".into(), "x".into()), ("content-type".into(), "application/x-www-form-urlencoded".into())],
            body: body.as_bytes().to_vec(),
        };
        Request::new(http, "/shop".into(), false)
    }

    crate::form! {
        #[derive(Debug)]
        struct Buy { qty: u32, note: String, gift: bool, phone: Option<String> }
    }

    #[test]
    fn forms_read_every_field() {
        let r = post("qty=%E0%B9%93&note=%E0%B9%84%E0%B8%9C%E0%B9%88&gift=on");
        assert_eq!(r.action(), Some("buy"));
        let b = Buy::from_form(&r).unwrap();
        assert_eq!((b.qty, b.note.as_str(), b.gift, b.phone), (3, "ไผ่", true, None));
        let e = Buy::from_form(&post("qty=-1")).unwrap_err();
        assert_eq!(e.iter().map(|e| e.field.as_str()).collect::<Vec<_>>(), vec!["qty", "note"]);
    }

    #[test]
    fn wrong_passwords_slow_the_name_and_the_address() {
        let b = std::sync::Arc::new(crate::guard::Backoff::default());
        let at = |ip: &str| {
            let mut r = post("x=1");
            r.ip = Some(ip.parse().unwrap());
            r.backoff = Some(b.clone());
            r
        };
        let a = at("10.0.0.1");
        for _ in 0..12 {
            a.login_failed("Rung");
        }
        let two = std::time::Duration::from_secs(2);
        assert!(a.login_wait("rung").is_some_and(|w| w > two), "this name from this address waits long");
        // the owner from another address: slowed at most 2 s, never locked out (the audit of 2026-12-12)
        let owner = at("10.0.0.2");
        assert!(owner.login_wait("rung").is_some_and(|w| w <= two), "{:?}", owner.login_wait("rung"));
        assert!(a.login_wait("someone").is_some(), "this address waits for any name");
        assert!(at("10.0.0.3").login_wait("someone").is_none(), "others are not slowed");
        // signing in to one's own account does not wash this address clean
        let mine = at("10.0.0.1");
        mine.login_ok("me");
        assert!(a.login_wait("someone").is_some(), "the address's wrong guesses stay counted");
        owner.login_ok("rung");
        assert!(owner.login_wait("rung").is_none(), "the right password for the name starts it again");
        // no address known: only the short wait of the name, and no shared "ip:" key for everyone
        let mut nobody = post("x=1");
        nobody.backoff = Some(b.clone());
        for _ in 0..12 {
            nobody.login_failed("other");
        }
        assert!(nobody.login_wait("other").is_some_and(|w| w <= two));
        assert!(at("10.0.0.4").login_wait("someone-else").is_none());
    }

    #[test]
    fn a_login_waits_counts_and_renews() {
        let b = std::sync::Arc::new(crate::guard::Backoff::default());
        let mut r = post("x=1");
        r.ip = Some("10.0.0.9".parse().unwrap());
        r.backoff = Some(b.clone());
        r.sessions = Some(std::sync::Arc::new(crate::secure::Sessions::new(std::time::Duration::from_secs(60), 10)));
        let before = r.csrf();
        for _ in 0..12 {
            assert_eq!(r.login("rung", || false), Login::Wrong);
            if r.login_wait("rung").is_some() {
                break;
            }
        }
        assert!(matches!(r.login("rung", || unreachable!("not checked while waiting")), Login::Wait(_)));
        let mut fresh = post("x=1");
        fresh.ip = Some("10.0.0.10".parse().unwrap());
        fresh.backoff = Some(std::sync::Arc::new(crate::guard::Backoff::default()));
        fresh.sessions = r.sessions.clone();
        let planted = fresh.csrf();
        assert_eq!(fresh.login("rung", || true), Login::Signed);
        assert_eq!(fresh.session("user").as_deref(), Some("rung"));
        assert!(fresh.csrf() != planted && before != planted, "a new token after the login");
    }

    #[test]
    fn a_renewed_session_has_a_new_csrf_token() {
        // the audit of 2026-12-12 (v3 MED-02): a token planted before the login stayed good after it
        let mut r = post("x=1");
        r.sessions = Some(std::sync::Arc::new(crate::secure::Sessions::new(std::time::Duration::from_secs(60), 10)));
        let before = r.csrf();
        r.set_session("user", "rung");
        r.renew_session();
        let after = r.csrf();
        assert!(crate::secure::is_token(&after) && after != before);
        assert!(r.csrf_field().contains(&after), "forms of this answer carry the new one");
        let set = r.set.borrow();
        let csrf: Vec<_> = set.iter().filter(|(n, v)| n == "Set-Cookie" && v.starts_with(&format!("{}=", crate::secure::CSRF_COOKIE))).collect();
        assert_eq!(csrf.len(), 1, "one cookie for it: {set:?}");
        assert!(csrf[0].1.contains(&after));
        drop(set);
        assert_eq!(r.session("user").as_deref(), Some("rung"));
    }

    #[test]
    fn an_ipv6_network_waits_as_one() {
        // the audit of 2026-12-12 (v3 MED-01): each address of a /64 used to be a new start
        let b = std::sync::Arc::new(crate::guard::Backoff::default());
        let at = |ip: &str| {
            let mut r = post("x=1");
            r.ip = Some(ip.parse().unwrap());
            r.backoff = Some(b.clone());
            r
        };
        for i in 0..12 {
            at(&format!("2001:db8:5:6::{i:x}")).login_failed(&format!("n{i}"));
        }
        assert!(at("2001:db8:5:6:ffff::9").login_wait("anyone").is_some(), "the same /64");
        assert!(at("2001:db8:5:7::1").login_wait("anyone").is_none(), "another /64");
    }

    #[test]
    fn redirects_stay_home() {
        for (to, want) in [("/cart", "/cart"), ("//evil.example", "/"), ("https://evil.example", "/"), ("/\\evil", "/"), ("javascript:x", "/"), ("/a\r\nSet-Cookie: x", "/"), ("/\t/evil.example", "/"), ("/\n/evil", "/"), ("/x\\..\\evil", "/"), ("/สินค้า?q=1#a", "/สินค้า?q=1#a")] {
            let r = Reply::redirect(to);
            assert_eq!(r.fields[0].1, want, "{to}");
        }
        assert_eq!(Reply::redirect_away("javascript:x").fields[0].1, "/");
    }

    #[test]
    fn csv_is_safe_in_a_spreadsheet() {
        let r = Reply::csv("สินค้า.csv", [vec!["ชื่อ", "ราคา"], vec!["ไผ่, ลำ", "=1+1"], vec!["\"q\"", "-5"]]);
        let Body::Bytes(b) = &r.body else { panic!() };
        let s = String::from_utf8(b.clone()).unwrap();
        assert_eq!(s, "\u{feff}ชื่อ,ราคา\r\n\"ไผ่, ลำ\",\"'=1+1\"\r\n\"\"\"q\"\"\",\"'-5\"\r\n");
        assert!(r.fields[1].1.contains("filename*=UTF-8''%E0%B8%AA"));
        // after spaces or a line break it is still a formula (the audit of 2026-12-12, v3 MED-02)
        let r = Reply::csv("a.csv", [vec![" =1+1", "\n=2", "  @SUM(A1)", "\u{3000}x", "a b"]]);
        let Body::Bytes(b) = &r.body else { panic!() };
        assert_eq!(String::from_utf8(b.clone()).unwrap(), "\u{feff}\"' =1+1\",\"'\n=2\",\"'  @SUM(A1)\",\u{3000}x,a b\r\n");
    }
}
