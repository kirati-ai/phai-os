//! ACME (RFC 8555) for the office's authority (blueprint 10.3 บร5): a program in the office (certbot,
//! acme.sh, a NAS's own) asks for its certificate itself, proving with http-01 (8.3) that it answers
//! for the name. Served by phaid over HTTPS at `/phai/acme/` (so the web role's front forwards it as it
//! does the admin pages), to the office's own addresses only.
//!
//! JWS (RFC 7515, flattened JSON) signed ES256 or RS256 (RFC 7518 3.3, 3.4); the account's key named
//! by `jwk` once (newAccount) and by `kid` after; every nonce used once (6.5); the `url` in the
//! protected header the very one asked (6.4). The key authorization's thumbprint is RFC 7638's.
//! Only `dns` identifiers, no wildcards (http-01 cannot prove them), each within the authority's
//! name limits (บร1). Certificates are 90 days, in the register as `acme`, revoked as any other.
//!
//! What it must bear: orders and authorizations are kept in memory and dropped an hour after they
//! were made (a day once a certificate is in them), at most `MAX_ORDERS`; nonces at most
//! `MAX_NONCES`, the oldest dropped; accounts (written to a file, so a client's account outlives a
//! restart) at most `MAX_ACCOUNTS`. A request is at most 64 KiB. The core has no I/O of its own:
//! what it needs from the machine is the [`Office`] it is given, so it is tested anywhere.

use phai_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;

pub const PREFIX: &str = "/phai/acme";
pub const MAX_BODY: usize = 64 * 1024;
const MAX_NONCES: usize = 4096;
const MAX_ORDERS: usize = 2000;
const MAX_ACCOUNTS: usize = 10_000;
const MAX_NAMES: usize = 100;
const PENDING_SECONDS: i64 = 3600;
const DONE_SECONDS: i64 = 86400;

/// What ACME needs from the machine.
pub trait Office {
    /// Within the authority's name limits.
    fn allowed(&self, name: &str) -> bool;
    /// http-01 (8.3): `http://NAME/.well-known/acme-challenge/TOKEN` answers `key_auth`.
    fn validate(&self, name: &str, token: &str, key_auth: &str) -> Result<(), String>;
    /// The certificate for the request (DER, already proven) and its names: PEM, the authority after.
    fn issue(&self, csr: &[u8], names: &[String]) -> Result<String, String>;
    fn now(&self) -> i64;
    fn random(&self) -> [u8; 16];
}

/// An answer: status, headers, body.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    fn json(status: u16, v: &Value) -> Reply {
        Reply { status, headers: vec![("Content-Type".into(), "application/json".into())], body: v.to_json().into_bytes() }
    }
    fn with(mut self, name: &str, value: &str) -> Reply {
        self.headers.push((name.into(), value.into()));
        self
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

/// An error document (RFC 7807, 6.7): `urn:ietf:params:acme:error:KIND`.
fn problem(status: u16, kind: &str, detail: &str) -> Reply {
    let v = Value::object([("type", Value::from(format!("urn:ietf:params:acme:error:{kind}"))), ("detail", Value::from(detail)), ("status", Value::from(status as u64))]);
    Reply { status, headers: vec![("Content-Type".into(), "application/problem+json".into())], body: v.to_json().into_bytes() }
}

/// base64url without padding (RFC 4648 5; RFC 7515 2), both ways.
pub fn b64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..=c.len() {
            s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    s
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0);
    for ch in s.bytes() {
        let v = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        } as u32;
        acc = acc << 6 | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    // left-over bits must be zero and fewer than a byte (canonical, no padding)
    (bits < 6 && acc == 0).then_some(out)
}

/// An account's key, as its JWK said.
#[derive(Debug, Clone)]
enum Key {
    P256(Vec<u8>),
    Rsa(phai_crypto::rsa::PublicKey),
}

/// The key of a JWK (RFC 7517/7518 6), and its thumbprint (RFC 7638: the required members in order).
fn jwk_key(j: &Value) -> Option<(Key, String)> {
    let s = |n: &str| j.get(n).and_then(Value::as_str);
    let (key, canonical) = match s("kty")? {
        "EC" => {
            if s("crv")? != "P-256" {
                return None;
            }
            let (x, y) = (unb64(s("x")?)?, unb64(s("y")?)?);
            if x.len() != 32 || y.len() != 32 {
                return None;
            }
            let mut q = vec![4];
            q.extend_from_slice(&x);
            q.extend_from_slice(&y);
            (Key::P256(q), format!(r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#, s("x")?, s("y")?))
        }
        "RSA" => {
            let (n, e) = (unb64(s("n")?)?, unb64(s("e")?)?);
            // at least 2048 bits, as a CA's account keys are judged (CA/B BR 6.1.5)
            if n.iter().skip_while(|b| **b == 0).count() < 256 || e.is_empty() || e.len() > 8 {
                return None;
            }
            (Key::Rsa(phai_crypto::rsa::PublicKey { n, e }), format!(r#"{{"e":"{}","kty":"RSA","n":"{}"}}"#, s("e")?, s("n")?))
        }
        _ => return None,
    };
    Some((key, b64(&phai_crypto::Sha256::digest(canonical.as_bytes()))))
}

fn verify(key: &Key, alg: &str, msg: &[u8], sig: &[u8]) -> bool {
    match (key, alg) {
        (Key::P256(q), "ES256") => sig.len() == 64 && phai_crypto::ecdsa::Curve::p256().verify(q, &phai_crypto::Sha256::digest(msg), &sig[..32], &sig[32..]),
        (Key::Rsa(k), "RS256") => phai_tls::cert::verify(&phai_tls::cert::Key::Rsa(k.clone()), phai_tls::cert::SigAlg::RsaPkcs1(phai_crypto::rsa::Hash::Sha256), msg, sig),
        _ => false,
    }
}

#[derive(Debug, Clone)]
struct Account {
    key: Key,
    thumb: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum St {
    Pending,
    Valid,
    Invalid,
}

impl St {
    fn word(self) -> &'static str {
        match self {
            St::Pending => "pending",
            St::Valid => "valid",
            St::Invalid => "invalid",
        }
    }
}

#[derive(Debug, Clone)]
struct Authz {
    account: String,
    name: String,
    token: String,
    status: St,
    error: Option<String>,
    made: i64,
}

#[derive(Debug, Clone)]
struct Order {
    account: String,
    names: Vec<String>,
    authzs: Vec<String>,
    cert: Option<String>,
    made: i64,
}

#[derive(Default)]
pub struct Acme {
    accounts: HashMap<String, Account>,
    by_thumb: HashMap<String, String>,
    nonces: HashSet<String>,
    nonce_order: VecDeque<String>,
    orders: HashMap<String, Order>,
    authzs: HashMap<String, Authz>,
    /// Accounts written here (`ID<TAB>JWK`), read again when phaid starts.
    file: Option<PathBuf>,
}

fn rid(o: &dyn Office) -> String {
    o.random().iter().map(|b| format!("{b:02x}")).collect()
}

fn iso(unix: i64) -> String {
    let days = unix.div_euclid(86400);
    let secs = unix.rem_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs / 60 % 60, secs % 60)
}

impl Acme {
    /// With the accounts kept in `file` (none: in memory only).
    pub fn new(file: Option<PathBuf>) -> Acme {
        let mut a = Acme { file, ..Acme::default() };
        if let Some(f) = &a.file {
            for l in std::fs::read_to_string(f).unwrap_or_default().lines().take(MAX_ACCOUNTS) {
                let Some((id, jwk)) = l.split_once('\t') else { continue };
                if let Some((key, thumb)) = phai_json::parse(jwk).ok().as_ref().and_then(jwk_key) {
                    a.by_thumb.insert(thumb.clone(), id.to_string());
                    a.accounts.insert(id.to_string(), Account { key, thumb });
                }
            }
        }
        a
    }

    fn nonce(&mut self, o: &dyn Office) -> String {
        let n = b64(&o.random());
        if self.nonce_order.len() >= MAX_NONCES {
            if let Some(old) = self.nonce_order.pop_front() {
                self.nonces.remove(&old);
            }
        }
        self.nonces.insert(n.clone());
        self.nonce_order.push_back(n.clone());
        n
    }

    /// Orders and authorizations past their time dropped.
    fn sweep(&mut self, now: i64) {
        self.orders.retain(|_, o| now - o.made < if o.cert.is_some() { DONE_SECONDS } else { PENDING_SECONDS });
        let live: HashSet<&String> = self.orders.values().flat_map(|o| o.authzs.iter()).collect();
        self.authzs.retain(|id, _| live.contains(id));
        let used: HashSet<&String> = self.nonces.iter().collect();
        let keep: VecDeque<String> = self.nonce_order.iter().filter(|n| used.contains(n)).cloned().collect();
        self.nonce_order = keep;
    }

    /// One request: `path` after PREFIX (`/directory`...), `base` the scheme and host the client used
    /// (`https://phai-server`), from which every URL given is made and the `url` header is checked.
    pub fn handle(&mut self, method: &str, path: &str, body: &[u8], base: &str, o: &dyn Office) -> Reply {
        let now = o.now();
        self.sweep(now);
        let root = format!("{base}{PREFIX}");
        let mut r = self.route(method, path, body, &root, o);
        if method != "GET" || path == "/new-nonce" {
            let n = self.nonce(o);
            r = r.with("Replay-Nonce", &n).with("Cache-Control", "no-store");
        }
        r.with("Link", &format!("<{root}/directory>;rel=\"index\""))
    }

    fn route(&mut self, method: &str, path: &str, body: &[u8], root: &str, o: &dyn Office) -> Reply {
        if path == "/directory" && (method == "GET" || method == "HEAD") {
            return Reply::json(
                200,
                &Value::object([
                    ("newNonce", Value::from(format!("{root}/new-nonce"))),
                    ("newAccount", Value::from(format!("{root}/new-account"))),
                    ("newOrder", Value::from(format!("{root}/new-order"))),
                    ("meta", Value::object([("website", Value::from(format!("{}/phai/ca", root.trim_end_matches(PREFIX))))])),
                ]),
            );
        }
        if path == "/new-nonce" && (method == "HEAD" || method == "GET") {
            return Reply { status: if method == "HEAD" { 200 } else { 204 }, headers: vec![], body: vec![] };
        }
        if method != "POST" {
            return problem(405, "malformed", "ACME asks by POST");
        }
        if body.len() > MAX_BODY {
            return problem(413, "malformed", "too large");
        }
        let url = format!("{root}{path}");
        let (account, jwk, payload) = match self.open(body, &url, root) {
            Ok(x) => x,
            Err(r) => return r,
        };
        match (path, account) {
            ("/new-account", _) => self.new_account(jwk, &payload, root, o),
            (_, None) => problem(400, "malformed", "a request after newAccount names its account by kid"),
            ("/new-order", Some(a)) => self.new_order(&a, &payload, root, o),
            (p, Some(a)) => {
                let (kind, id) = p.trim_start_matches('/').split_once('/').unwrap_or(("", ""));
                match kind {
                    "acct" if id == a => Reply::json(200, &Value::object([("status", Value::from("valid")), ("orders", Value::from(format!("{root}/acct/{a}/orders")))])),
                    "order" => self.order_reply(id, &a, root, 200),
                    "authz" => self.authz_reply(id, &a, root),
                    "chall" => self.challenge(id, &a, root, o),
                    "finalize" => self.finalize(id, &a, &payload, root, o),
                    "cert" => match self.orders.get(id).filter(|x| x.account == a).and_then(|x| x.cert.clone()) {
                        Some(pem) => Reply { status: 200, headers: vec![("Content-Type".into(), "application/pem-certificate-chain".into())], body: pem.into_bytes() },
                        None => problem(404, "malformed", "no such certificate"),
                    },
                    _ => problem(404, "malformed", "no such resource"),
                }
            }
        }
    }

    /// A JWS checked (6.2-6.5): the account (by kid), or the key given (jwk), and the payload.
    #[allow(clippy::type_complexity)]
    fn open(&mut self, body: &[u8], url: &str, root: &str) -> Result<(Option<String>, Option<(Key, String, String)>, Vec<u8>), Reply> {
        let bad = |d: &str| problem(400, "malformed", d);
        let jws = std::str::from_utf8(body).ok().and_then(|t| phai_json::parse(t).ok()).ok_or_else(|| bad("not a JWS in JSON"))?;
        let field = |n: &str| jws.get(n).and_then(Value::as_str).ok_or_else(|| bad("protected, payload and signature are needed"));
        let (p64, pl64, s64) = (field("protected")?, field("payload")?, field("signature")?);
        let header = unb64(p64).and_then(|h| String::from_utf8(h).ok()).and_then(|h| phai_json::parse(&h).ok()).ok_or_else(|| bad("the protected header"))?;
        let h = |n: &str| header.get(n).and_then(Value::as_str);
        let alg = h("alg").ok_or_else(|| bad("no alg"))?;
        if alg != "ES256" && alg != "RS256" {
            return Err(problem(400, "badSignatureAlgorithm", "ES256 or RS256"));
        }
        let nonce = h("nonce").unwrap_or("");
        if !self.nonces.remove(nonce) {
            return Err(problem(400, "badNonce", "a nonce from newNonce, once"));
        }
        if h("url") != Some(url) {
            return Err(problem(401, "unauthorized", "the url in the header is not the one asked"));
        }
        let (key, account, jwk) = match (header.get("jwk"), h("kid")) {
            (Some(j), None) => {
                let (k, thumb) = jwk_key(j).ok_or_else(|| problem(400, "badPublicKey", "a P-256 or RSA (2048 bits or more) key"))?;
                (k.clone(), None, Some((k, thumb, j.to_json())))
            }
            (None, Some(kid)) => {
                let id = kid.strip_prefix(&format!("{root}/acct/")).ok_or_else(|| problem(400, "accountDoesNotExist", "no such account"))?;
                let a = self.accounts.get(id).ok_or_else(|| problem(400, "accountDoesNotExist", "no such account"))?;
                (a.key.clone(), Some(id.to_string()), None)
            }
            _ => return Err(bad("jwk or kid, one of them")),
        };
        let sig = unb64(s64).ok_or_else(|| bad("the signature"))?;
        if !verify(&key, alg, format!("{p64}.{pl64}").as_bytes(), &sig) {
            return Err(problem(401, "unauthorized", "the signature does not verify"));
        }
        let payload = unb64(pl64).ok_or_else(|| bad("the payload"))?;
        Ok((account, jwk, payload))
    }

    fn new_account(&mut self, jwk: Option<(Key, String, String)>, payload: &[u8], root: &str, o: &dyn Office) -> Reply {
        let Some((key, thumb, json)) = jwk else { return problem(400, "malformed", "newAccount is signed with jwk") };
        let p = std::str::from_utf8(payload).ok().and_then(|t| phai_json::parse(t).ok()).unwrap_or(Value::Null);
        let body = |id: &str| Value::object([("status", Value::from("valid")), ("orders", Value::from(format!("{root}/acct/{id}/orders")))]);
        if let Some(id) = self.by_thumb.get(&thumb) {
            return Reply::json(200, &body(id)).with("Location", &format!("{root}/acct/{id}"));
        }
        if p.get("onlyReturnExisting").and_then(Value::as_bool) == Some(true) {
            return problem(400, "accountDoesNotExist", "no account for this key");
        }
        if self.accounts.len() >= MAX_ACCOUNTS {
            return problem(429, "rateLimited", "too many accounts");
        }
        let id = rid(o);
        if let Some(f) = &self.file {
            use std::io::Write;
            let written = std::fs::OpenOptions::new().append(true).create(true).open(f).and_then(|mut w| w.write_all(format!("{id}\t{json}\n").as_bytes()));
            if let Err(e) = written {
                return problem(500, "serverInternal", &format!("the accounts' file: {e}"));
            }
        }
        self.by_thumb.insert(thumb.clone(), id.clone());
        self.accounts.insert(id.clone(), Account { key, thumb });
        Reply::json(201, &body(&id)).with("Location", &format!("{root}/acct/{id}"))
    }

    fn new_order(&mut self, account: &str, payload: &[u8], root: &str, o: &dyn Office) -> Reply {
        let Some(p) = std::str::from_utf8(payload).ok().and_then(|t| phai_json::parse(t).ok()) else { return problem(400, "malformed", "the order") };
        let ids = p.get("identifiers").and_then(Value::as_array).unwrap_or(&[]);
        if ids.is_empty() || ids.len() > MAX_NAMES {
            return problem(400, "malformed", "1 to 100 identifiers");
        }
        let mut names = Vec::new();
        for i in ids {
            if i.get("type").and_then(Value::as_str) != Some("dns") {
                return problem(400, "unsupportedIdentifier", "dns names only");
            }
            let n = i.get("value").and_then(Value::as_str).unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
            if n.is_empty() || n.contains('*') || n.len() > 253 || !n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
                return problem(400, "rejectedIdentifier", &format!("{n:?}: a name, no wildcard (http-01 cannot prove one)"));
            }
            if !o.allowed(&n) {
                return problem(400, "rejectedIdentifier", &format!("{n}: outside the office's names"));
            }
            if !names.contains(&n) {
                names.push(n);
            }
        }
        if self.orders.len() >= MAX_ORDERS {
            return problem(429, "rateLimited", "too many orders at once; try again within the hour");
        }
        let now = o.now();
        let mut authzs = Vec::new();
        for n in &names {
            let id = rid(o);
            self.authzs.insert(id.clone(), Authz { account: account.into(), name: n.clone(), token: b64(&[o.random(), o.random()].concat()), status: St::Pending, error: None, made: now });
            authzs.push(id);
        }
        let id = rid(o);
        self.orders.insert(id.clone(), Order { account: account.into(), names, authzs, cert: None, made: now });
        self.order_reply(&id, account, root, 201).with("Location", &format!("{root}/order/{id}"))
    }

    fn order_status(&self, ord: &Order) -> &'static str {
        if ord.cert.is_some() {
            return "valid";
        }
        let sts: Vec<St> = ord.authzs.iter().filter_map(|a| self.authzs.get(a)).map(|a| a.status).collect();
        if sts.len() != ord.authzs.len() || sts.contains(&St::Invalid) {
            "invalid"
        } else if sts.iter().all(|s| *s == St::Valid) {
            "ready"
        } else {
            "pending"
        }
    }

    fn order_reply(&self, id: &str, account: &str, root: &str, status: u16) -> Reply {
        let Some(ord) = self.orders.get(id).filter(|x| x.account == account) else { return problem(404, "malformed", "no such order") };
        let mut v = vec![
            ("status".to_string(), Value::from(self.order_status(ord))),
            ("expires".into(), Value::from(iso(ord.made + PENDING_SECONDS))),
            ("identifiers".into(), Value::Array(ord.names.iter().map(|n| Value::object([("type", Value::from("dns")), ("value", Value::from(n.as_str()))])).collect())),
            ("authorizations".into(), Value::Array(ord.authzs.iter().map(|a| Value::from(format!("{root}/authz/{a}"))).collect())),
            ("finalize".into(), Value::from(format!("{root}/finalize/{id}"))),
        ];
        if ord.cert.is_some() {
            v.push(("certificate".into(), Value::from(format!("{root}/cert/{id}"))));
        }
        Reply::json(status, &Value::Object(v))
    }

    fn challenge_json(&self, id: &str, z: &Authz, root: &str) -> Value {
        let mut c = vec![("type".to_string(), Value::from("http-01")), ("url".into(), Value::from(format!("{root}/chall/{id}"))), ("token".into(), Value::from(z.token.as_str())), ("status".into(), Value::from(z.status.word()))];
        if let Some(e) = &z.error {
            c.push(("error".into(), Value::object([("type", Value::from("urn:ietf:params:acme:error:incorrectResponse")), ("detail", Value::from(e.as_str()))])));
        }
        Value::Object(c)
    }

    fn authz_reply(&self, id: &str, account: &str, root: &str) -> Reply {
        let Some(z) = self.authzs.get(id).filter(|z| z.account == account) else { return problem(404, "malformed", "no such authorization") };
        Reply::json(
            200,
            &Value::object([
                ("status", Value::from(z.status.word())),
                ("expires", Value::from(iso(z.made + PENDING_SECONDS))),
                ("identifier", Value::object([("type", Value::from("dns")), ("value", Value::from(z.name.as_str()))])),
                ("challenges", Value::Array(vec![self.challenge_json(id, z, root)])),
            ]),
        )
    }

    /// The client says it is ready (7.5.1): the name is asked for its token now, once.
    fn challenge(&mut self, id: &str, account: &str, root: &str, o: &dyn Office) -> Reply {
        let thumb = match self.accounts.get(account) {
            Some(a) => a.thumb.clone(),
            None => return problem(400, "accountDoesNotExist", "no such account"),
        };
        let Some(z) = self.authzs.get(id).filter(|z| z.account == account).cloned() else { return problem(404, "malformed", "no such challenge") };
        if z.status == St::Pending {
            let r = o.validate(&z.name, &z.token, &format!("{}.{thumb}", z.token));
            if let Some(zz) = self.authzs.get_mut(id) {
                match r {
                    Ok(()) => zz.status = St::Valid,
                    Err(e) => {
                        zz.status = St::Invalid;
                        zz.error = Some(e);
                    }
                }
            }
        }
        let z = &self.authzs[id];
        Reply::json(200, &self.challenge_json(id, z, root)).with("Link", &format!("<{root}/authz/{id}>;rel=\"up\""))
    }

    fn finalize(&mut self, id: &str, account: &str, payload: &[u8], root: &str, o: &dyn Office) -> Reply {
        let Some(ord) = self.orders.get(id).filter(|x| x.account == account).cloned() else { return problem(404, "malformed", "no such order") };
        if ord.cert.is_some() {
            return self.order_reply(id, account, root, 200);
        }
        if self.order_status(&ord) != "ready" {
            return problem(403, "orderNotReady", "every name must be proven first");
        }
        let csr = std::str::from_utf8(payload).ok().and_then(|t| phai_json::parse(t).ok()).and_then(|p| p.get("csr").and_then(Value::as_str).and_then(unb64));
        let Some(req) = csr.as_deref().and_then(phai_tls::cert::Request::parse) else { return problem(400, "badCSR", "a certificate request whose signature holds") };
        // the request names exactly the order's names (7.4): its subjectAltName, its common name among them
        let mut asked: Vec<String> = req.dns_names.clone();
        if let Some(cn) = req.common_name.as_ref().map(|c| c.to_ascii_lowercase()) {
            if !asked.contains(&cn) {
                asked.push(cn);
            }
        }
        let (mut a, mut b) = (asked.clone(), ord.names.clone());
        a.sort();
        b.sort();
        if a != b || !req.ip_addrs.is_empty() {
            return problem(400, "badCSR", "the request's names are not the order's");
        }
        match o.issue(csr.as_deref().unwrap_or(&[]), &ord.names) {
            Ok(pem) => {
                if let Some(x) = self.orders.get_mut(id) {
                    x.cert = Some(pem);
                }
                self.order_reply(id, account, root, 200)
            }
            Err(e) => problem(500, "serverInternal", &e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct Fake {
        n: Cell<u8>,
        answer: bool,
        seen: std::cell::RefCell<Vec<(String, String)>>,
    }

    impl Office for Fake {
        fn allowed(&self, name: &str) -> bool {
            name.ends_with(".home.arpa") || name.ends_with(".local")
        }
        fn validate(&self, name: &str, token: &str, key_auth: &str) -> Result<(), String> {
            self.seen.borrow_mut().push((name.into(), key_auth.into()));
            if self.answer && key_auth.starts_with(token) {
                Ok(())
            } else {
                Err("404 at /.well-known/acme-challenge/".into())
            }
        }
        fn issue(&self, _csr: &[u8], names: &[String]) -> Result<String, String> {
            Ok(format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", names.join(",")))
        }
        fn now(&self) -> i64 {
            1_797_000_000
        }
        fn random(&self) -> [u8; 16] {
            self.n.set(self.n.get().wrapping_add(1));
            [self.n.get(); 16]
        }
    }

    const BASE: &str = "https://phai-server";

    /// A client with a P-256 account key, as certbot or acme.sh signs.
    struct Client {
        key: [u8; 32],
        kid: Option<String>,
        nonce: String,
    }

    impl Client {
        fn jwk(&self) -> Value {
            let q = phai_crypto::p256::public_key(&self.key).unwrap();
            Value::object([("kty", Value::from("EC")), ("crv", Value::from("P-256")), ("x", Value::from(b64(&q[1..33]))), ("y", Value::from(b64(&q[33..])))])
        }
        fn post(&mut self, a: &mut Acme, o: &Fake, path: &str, payload: Option<&Value>) -> Reply {
            let url = format!("{BASE}{PREFIX}{path}");
            let mut h = vec![("alg".to_string(), Value::from("ES256")), ("nonce".into(), Value::from(self.nonce.as_str())), ("url".into(), Value::from(url))];
            match &self.kid {
                Some(k) => h.push(("kid".into(), Value::from(k.as_str()))),
                None => h.push(("jwk".into(), self.jwk())),
            }
            let p64 = b64(Value::Object(h).to_json().as_bytes());
            let pl64 = payload.map(|p| b64(p.to_json().as_bytes())).unwrap_or_default();
            let (r, s) = phai_crypto::p256::sign(&self.key, &phai_crypto::Sha256::digest(format!("{p64}.{pl64}").as_bytes())).unwrap();
            let body = Value::object([("protected", Value::from(p64)), ("payload", Value::from(pl64)), ("signature", Value::from(b64(&[r, s].concat())))]).to_json();
            let res = a.handle("POST", path, body.as_bytes(), BASE, o);
            if let Some(n) = res.header("Replay-Nonce") {
                self.nonce = n.to_string();
            }
            res
        }
    }

    fn json(r: &Reply) -> Value {
        phai_json::parse(std::str::from_utf8(&r.body).unwrap()).unwrap()
    }

    fn path_of(url: &str) -> String {
        url.strip_prefix(&format!("{BASE}{PREFIX}")).unwrap().to_string()
    }

    #[test]
    fn base64url_both_ways() {
        for b in [&b""[..], b"f", b"fo", b"foo", b"foob", &[0xfb, 0xff, 0xbf]] {
            assert_eq!(unb64(&b64(b)).unwrap(), b);
        }
        assert_eq!(b64(&[0xfb, 0xff]), "-_8");
        assert!(unb64("a").is_none() && unb64("ab=").is_none() && unb64("_9").is_none(), "not canonical");
    }

    /// RFC 7638 3.1's example: the thumbprint of its RSA key.
    #[test]
    fn the_thumbprint_of_rfc7638() {
        let n = "0vx7agoebGcQSuuPiLJXZptN9nndrQmbXEps2aiAFbWhM78LhWx4cbbfAAtVT86zwu1RK7aPFFxuhDR1L6tSoc_BJECPebWKRXjBZCiFV4n3oknjhMstn64tZ_2W-5JsGY4Hc5n9yBXArwl93lqt7_RN5w6Cf0h4QyQ5v-65YGjQR0_FDW2QvzqY368QQMicAtaSqzs8KJZgnYb9c7d0zgdAZHzu6qMQvRL5hajrn1n91CbOpbISD08qNLyrdkt-bFTWhAI4vMQFh6WeZu0fM4lFd2NcRwr3XPksINHaQ-G_xBniIqbw0Ls1jF44-csFCur-kEgU8awapJzKnqDKgw";
        let j = phai_json::parse(&format!(r#"{{"kty":"RSA","n":"{n}","e":"AQAB","alg":"RS256","kid":"2011-04-29"}}"#)).unwrap();
        assert_eq!(jwk_key(&j).unwrap().1, "NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs");
    }

    #[test]
    fn a_client_gets_its_certificate() {
        let o = Fake { n: Cell::new(0), answer: true, seen: Default::default() };
        let mut a = Acme::new(None);
        let d = json(&a.handle("GET", "/directory", b"", BASE, &o));
        assert_eq!(d.get("newOrder").and_then(Value::as_str), Some("https://phai-server/phai/acme/new-order"));
        let n = a.handle("HEAD", "/new-nonce", b"", BASE, &o);
        let mut c = Client { key: phai_tls::x509::key_from([42; 32]), kid: None, nonce: n.header("Replay-Nonce").unwrap().into() };
        // a nonce used once only
        let used = c.nonce.clone();
        let r = c.post(&mut a, &o, "/new-account", Some(&Value::object([("termsOfServiceAgreed", Value::from(true))])));
        assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
        let kid = r.header("Location").unwrap().to_string();
        let again = c.nonce.clone();
        c.nonce = used;
        let r = c.post(&mut a, &o, "/new-account", Some(&Value::Object(vec![])));
        assert!(String::from_utf8_lossy(&r.body).contains("badNonce"), "a nonce again");
        c.nonce = again;
        let r = c.post(&mut a, &o, "/new-account", Some(&Value::Object(vec![])));
        assert_eq!((r.status, r.header("Location")), (200, Some(kid.as_str())), "the same key: the same account");
        c.kid = Some(kid);
        // a name outside the office, a wildcard
        for bad in ["bank.example", "*.office.home.arpa"] {
            let r = c.post(&mut a, &o, "/new-order", Some(&Value::object([("identifiers", Value::Array(vec![Value::object([("type", Value::from("dns")), ("value", Value::from(bad))])]))])));
            assert!(String::from_utf8_lossy(&r.body).contains("rejectedIdentifier"), "{bad}");
        }
        let r = c.post(&mut a, &o, "/new-order", Some(&Value::object([("identifiers", Value::Array(vec![Value::object([("type", Value::from("dns")), ("value", Value::from("NAS.office.home.arpa"))])]))])));
        assert_eq!(r.status, 201);
        let order = json(&r);
        let order_url = r.header("Location").unwrap().to_string();
        let finalize = path_of(order.get("finalize").and_then(Value::as_str).unwrap());
        let authz = path_of(order.get("authorizations").and_then(Value::as_array).unwrap()[0].as_str().unwrap());
        // finalize before the name is proven
        assert!(String::from_utf8_lossy(&c.post(&mut a, &o, &finalize, Some(&Value::object([("csr", Value::from("x"))]))).body).contains("orderNotReady"));
        let z = json(&c.post(&mut a, &o, &authz, None));
        let ch = &z.get("challenges").and_then(Value::as_array).unwrap()[0];
        let token = ch.get("token").and_then(Value::as_str).unwrap().to_string();
        let r = c.post(&mut a, &o, &path_of(ch.get("url").and_then(Value::as_str).unwrap()), Some(&Value::Object(vec![])));
        assert_eq!(json(&r).get("status").and_then(Value::as_str), Some("valid"));
        let (name, key_auth) = o.seen.borrow()[0].clone();
        assert_eq!(name, "nas.office.home.arpa");
        assert_eq!(key_auth.split_once('.').unwrap().0, token, "token.thumbprint");
        assert_eq!(json(&c.post(&mut a, &o, &path_of(&order_url), None)).get("status").and_then(Value::as_str), Some("ready"));
        // a request for another name is refused; the right one makes the certificate
        let der = |pem: &str| {
            let body = pem.split("-----").nth(2).unwrap();
            phai_tls::cert::base64(body)
        };
        let r = c.post(&mut a, &o, &finalize, Some(&Value::object([("csr", Value::from(b64(&der(include_str!("../../phai-tls/tests/csr/p256.pem")))))])));
        assert!(String::from_utf8_lossy(&r.body).contains("badCSR"), "camera-1.local is not this order's");
        let r = c.post(&mut a, &o, &finalize, Some(&Value::object([("csr", Value::from(b64(&der(include_str!("../../phai-tls/tests/csr/rsa2048.pem")))))])));
        // rsa2048.pem asks for nas.office.home.arpa and an address: an address is not this order's
        assert!(String::from_utf8_lossy(&r.body).contains("badCSR"));
        // a request made here for exactly the order's name
        let csr = test_csr("nas.office.home.arpa");
        let r = c.post(&mut a, &o, &finalize, Some(&Value::object([("csr", Value::from(b64(&csr)))])));
        let done = json(&r);
        assert_eq!(done.get("status").and_then(Value::as_str), Some("valid"), "{}", String::from_utf8_lossy(&r.body));
        let cert = c.post(&mut a, &o, &path_of(done.get("certificate").and_then(Value::as_str).unwrap()), None);
        assert_eq!(cert.header("Content-Type"), Some("application/pem-certificate-chain"));
        assert!(String::from_utf8_lossy(&cert.body).contains("nas.office.home.arpa"));
        // another account cannot read it
        let mut other = Client { key: phai_tls::x509::key_from([43; 32]), kid: None, nonce: c.nonce.clone() };
        let r = other.post(&mut a, &o, "/new-account", Some(&Value::Object(vec![])));
        other.kid = r.header("Location").map(String::from);
        c.nonce = other.nonce.clone();
        assert_eq!(other.post(&mut a, &o, &path_of(&order_url), None).status, 404);
    }

    #[test]
    fn a_name_not_answered_is_invalid_and_bounds_hold() {
        let o = Fake { n: Cell::new(0), answer: false, seen: Default::default() };
        let mut a = Acme::new(None);
        let n = a.handle("HEAD", "/new-nonce", b"", BASE, &o);
        let mut c = Client { key: phai_tls::x509::key_from([44; 32]), kid: None, nonce: n.header("Replay-Nonce").unwrap().into() };
        let r = c.post(&mut a, &o, "/new-account", Some(&Value::Object(vec![])));
        c.kid = r.header("Location").map(String::from);
        let r = c.post(&mut a, &o, "/new-order", Some(&Value::object([("identifiers", Value::Array(vec![Value::object([("type", Value::from("dns")), ("value", Value::from("cam.local"))])]))])));
        let order = json(&r);
        let authz = path_of(order.get("authorizations").and_then(Value::as_array).unwrap()[0].as_str().unwrap());
        let z = json(&c.post(&mut a, &o, &authz, None));
        let url = path_of(z.get("challenges").and_then(Value::as_array).unwrap()[0].get("url").and_then(Value::as_str).unwrap());
        let r = json(&c.post(&mut a, &o, &url, Some(&Value::Object(vec![]))));
        assert_eq!(r.get("status").and_then(Value::as_str), Some("invalid"));
        assert!(r.get("error").is_some());
        // a signature from another key, a url not the one asked, a body too large
        let mut liar = Client { key: phai_tls::x509::key_from([45; 32]), kid: c.kid.clone(), nonce: c.nonce.clone() };
        assert!(String::from_utf8_lossy(&liar.post(&mut a, &o, &authz, None).body).contains("unauthorized"));
        c.nonce = liar.nonce.clone();
        assert_eq!(a.handle("POST", "/new-order", &vec![b' '; MAX_BODY + 1], BASE, &o).status, 413);
        // nonces kept bounded
        for _ in 0..MAX_NONCES + 50 {
            a.handle("HEAD", "/new-nonce", b"", BASE, &o);
        }
        assert!(a.nonces.len() <= MAX_NONCES && a.nonce_order.len() <= MAX_NONCES);
    }

    /// A PKCS #10 request for `name`, P-256, made here (as a client's library makes one).
    fn test_csr(name: &str) -> Vec<u8> {
        fn tlv(tag: u8, c: &[u8]) -> Vec<u8> {
            let mut v = vec![tag];
            if c.len() < 128 {
                v.push(c.len() as u8);
            } else if c.len() < 256 {
                v.extend([0x81, c.len() as u8]);
            } else {
                v.extend([0x82, (c.len() >> 8) as u8, c.len() as u8]);
            }
            v.extend_from_slice(c);
            v
        }
        let key = phai_tls::x509::key_from([46; 32]);
        let q = phai_crypto::p256::public_key(&key).unwrap();
        let oid = |b: &[u8]| tlv(0x06, b);
        let spki = tlv(0x30, &[tlv(0x30, &[oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01]), oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07])].concat()), tlv(0x03, &[&[0u8][..], &q].concat())].concat());
        let subject = tlv(0x30, &tlv(0x31, &tlv(0x30, &[oid(&[0x55, 0x04, 0x03]), tlv(0x0c, name.as_bytes())].concat())));
        let san = tlv(0x30, &[oid(&[0x55, 0x1d, 0x11]), tlv(0x04, &tlv(0x30, &tlv(0x82, name.as_bytes())))].concat());
        let ext_req = tlv(0x30, &[oid(&[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x0e]), tlv(0x31, &tlv(0x30, &san))].concat());
        let info = tlv(0x30, &[tlv(0x02, &[0]), subject, spki, tlv(0xa0, &ext_req)].concat());
        let (r, s) = phai_crypto::p256::sign(&key, &phai_crypto::Sha256::digest(&info)).unwrap();
        let alg = tlv(0x30, &oid(&[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x02]));
        tlv(0x30, &[info, alg, tlv(0x03, &[&[0u8][..], &phai_crypto::p256::der_signature(&r, &s)].concat())].concat())
    }
}
