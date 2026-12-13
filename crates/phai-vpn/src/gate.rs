//! Inside-tunnel session sign-in gate (`https://10.99.0.1:8443/`), Phai Directory user/group
//! resolver from `/etc/passwd`, `/etc/group`, `/etc/shadow`, and `/etc/phai/vpn/totp.json` store
//! (`docs/vpn.md` วพ3).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};

use phai_json::Value;

use crate::conf::{format_ipv4, AuthMode, DeviceConfig, VpnConfig};
use crate::engine::AuthState;
use crate::totp::{base32_decode, base32_encode, verify_totp};

pub const MAX_GATE_REQ_BYTES: usize = 8192;

/// Active directory people permitted to use Phai VPN, with their display names (Thai or ASCII).
#[derive(Debug, Clone, Default)]
pub struct DirectoryUsers {
    pub allowed: HashSet<String>,
    pub display_names: HashMap<String, String>,
}

impl DirectoryUsers {
    /// Resolves every active account (`uid` `1000..=59999`, not locked or expired in `/etc/shadow`)
    /// that belongs to at least one group in `allow_groups` (either as primary `gid` in
    /// `/etc/passwd` or listed in `/etc/group`).
    pub fn read(
        passwd: &str,
        group: &str,
        shadow: Option<&str>,
        allow_groups: &[String],
        now_days: u64,
    ) -> DirectoryUsers {
        let mut shadow_open: HashMap<&str, bool> = HashMap::new();
        if let Some(sh) = shadow {
            for line in sh.lines() {
                let cols: Vec<&str> = line.split(':').collect();
                if cols.len() < 2 {
                    continue;
                }
                let name = cols[0];
                let hash = cols[1];
                let locked = hash.is_empty() || hash.starts_with('!') || hash.starts_with('*');
                let expired = cols
                    .get(7)
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .is_some_and(|exp| exp > 0 && now_days >= exp);
                shadow_open.insert(name, !locked && !expired);
            }
        }

        let want_groups: HashSet<&str> = allow_groups.iter().map(String::as_str).collect();
        let mut allowed_gids: HashSet<u32> = HashSet::new();
        let mut group_members: HashSet<String> = HashSet::new();
        for line in group.lines() {
            let cols: Vec<&str> = line.split(':').collect();
            if cols.len() < 4 {
                continue;
            }
            let gname = cols[0];
            if !want_groups.contains(gname) {
                continue;
            }
            if let Ok(gid) = cols[2].parse::<u32>() {
                allowed_gids.insert(gid);
            }
            for m in cols[3].split(',').map(str::trim).filter(|m| !m.is_empty()) {
                group_members.insert(m.to_string());
            }
        }

        let mut out = DirectoryUsers::default();
        for line in passwd.lines() {
            let cols: Vec<&str> = line.split(':').collect();
            if cols.len() < 5 {
                continue;
            }
            let login = cols[0];
            let Ok(uid) = cols[2].parse::<u32>() else { continue };
            let Ok(gid) = cols[3].parse::<u32>() else { continue };
            if !(1000..=59999).contains(&uid) {
                continue;
            }
            // open only when /etc/shadow says so: an account it does not list, or a shadow that
            // could not be read, lets no one in (never "open because unknown")
            if shadow_open.get(login) != Some(&true) {
                continue;
            }
            if allowed_gids.contains(&gid) || group_members.contains(login) {
                let shown = cols[4]
                    .split(',')
                    .next()
                    .unwrap_or("")
                    .trim();
                let display = if shown.is_empty() { login.to_string() } else { shown.to_string() };
                out.allowed.insert(login.to_string());
                out.display_names.insert(login.to_string(), display);
            }
        }
        out
    }
}

/// Per-user TOTP secrets and replay-prevention step (`/etc/phai/vpn/totp.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TotpStore {
    pub entries: BTreeMap<String, TotpEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TotpEntry {
    pub secret: Vec<u8>,
    pub last_step: Option<u64>,
}

impl TotpStore {
    pub fn parse(json_text: &str) -> TotpStore {
        let mut store = TotpStore::default();
        let Ok(Value::Object(map)) = phai_json::parse(json_text) else {
            return store;
        };
        for (user, val) in map {
            let Value::Object(obj) = val else { continue };
            let Some(Value::String(sec_b32)) = obj.iter().find(|(k, _)| k == "secret").map(|(_, v)| v) else {
                continue;
            };
            let Some(secret) = base32_decode(sec_b32) else { continue };
            if secret.is_empty() {
                continue;
            }
            let last_step = obj
                .iter()
                .find(|(k, _)| k == "last_step")
                .and_then(|(_, v)| match v {
                    Value::Number(n) => (*n >= 0.0).then_some(*n as u64),
                    _ => None,
                });
            store.entries.insert(user, TotpEntry { secret, last_step });
        }
        store
    }

    pub fn to_json(&self) -> String {
        let mut pairs = Vec::with_capacity(self.entries.len());
        for (user, e) in &self.entries {
            let mut inner = vec![("secret".to_string(), Value::String(base32_encode(&e.secret)))];
            if let Some(step) = e.last_step {
                inner.push(("last_step".to_string(), Value::Number(step as f64)));
            }
            pairs.push((user.clone(), Value::Object(inner)));
        }
        Value::Object(pairs).to_json()
    }

    /// Checks a user's 6-digit TOTP code and updates `last_step` on success so the code cannot be replayed.
    pub fn verify_and_advance(&mut self, user: &str, code: &str, now_secs: u64) -> bool {
        let Some(entry) = self.entries.get_mut(user) else {
            return false;
        };
        if let Some(step) = verify_totp(&entry.secret, code, now_secs, entry.last_step) {
            entry.last_step = Some(step);
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GateRequest {
    pub method: String,
    pub path: String,
    pub cli_client: bool,
    pub form: HashMap<String, String>,
    /// The page that sent it (`Origin`), when the browser says: a POST from any other page than
    /// the gate's own is refused, so a web page elsewhere cannot lock a tunnel or spend its tries.
    pub origin: Option<String>,
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hi = (bytes[i + 1] as char).to_digit(16);
                let lo = (bytes[i + 2] as char).to_digit(16);
                if let (Some(h), Some(l)) = (hi, lo) {
                    out.push(((h << 4) | l) as u8);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Reads a single bounded HTTP/1.1 request (`<= 8 KiB`) from `io`.
/// A reader that stops at a time: a request sent a byte now and then (to hold the gate's places)
/// ends when its whole time is up, whatever each read's own timeout.
pub struct Deadline<R> {
    pub inner: R,
    pub until: std::time::Instant,
}

impl<R: Read> Read for Deadline<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if std::time::Instant::now() >= self.until {
            return Err(std::io::Error::new(std::io::ErrorKind::TimedOut, "the request took too long"));
        }
        self.inner.read(buf)
    }
}

pub fn read_gate_request<R: Read>(io: &mut R) -> Option<GateRequest> {
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 512];
    // the end of the headers looked for only in what is new (and the 3 bytes before it): a request
    // sent a byte at a time is not read again whole at each byte
    let mut looked = 0usize;
    let header_end = loop {
        if let Some(pos) = buf[looked..].windows(4).position(|w| w == b"\r\n\r\n") {
            break looked + pos + 4;
        }
        looked = buf.len().saturating_sub(3);
        if buf.len() >= MAX_GATE_REQ_BYTES {
            return None;
        }
        let n = io.read(&mut tmp).ok()?;
        if n == 0 {
            return None;
        }
        let take = n.min(MAX_GATE_REQ_BYTES - buf.len());
        buf.extend_from_slice(&tmp[..take]);
    };

    let head_str = String::from_utf8_lossy(&buf[..header_end]);
    let mut lines = head_str.lines();
    let req_line = lines.next()?;
    let mut parts = req_line.split_whitespace();
    let method = parts.next()?.to_string();
    let raw_path = parts.next()?;
    let path = raw_path.split('?').next().unwrap_or("/").to_string();

    let mut content_len = 0usize;
    let mut cli_client = false;
    let mut origin = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let k = k.trim();
            let v = v.trim();
            if k.eq_ignore_ascii_case("Content-Length") {
                content_len = v.parse::<usize>().ok()?;
                if header_end.saturating_add(content_len) > MAX_GATE_REQ_BYTES {
                    return None;
                }
            } else if k.eq_ignore_ascii_case("X-Phai-Client") && v == "1" {
                cli_client = true;
            } else if k.eq_ignore_ascii_case("Origin") {
                origin = Some(v.to_string());
            }
        }
    }

    while buf.len() < header_end + content_len {
        let want = (header_end + content_len - buf.len()).min(tmp.len());
        let n = io.read(&mut tmp[..want]).ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
    }

    let body_str = String::from_utf8_lossy(&buf[header_end..header_end + content_len]);
    let mut form = HashMap::new();
    for pair in body_str.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        form.insert(url_decode(k), url_decode(v));
    }

    Some(GateRequest { method, path, cli_client, form, origin })
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Renders the Thai water-drop glass HTML sign-in page for the inside-tunnel login gate (no JS).
pub fn render_gate_html(
    device: &DeviceConfig,
    display_name: &str,
    auth_mode: AuthMode,
    state: AuthState,
    message: Option<(&str, bool)>,
) -> String {
    let user_esc = html_escape(display_name);
    let login_esc = html_escape(&device.user);
    let dev_esc = html_escape(&device.name);
    let ip_str = format_ipv4(device.ip);
    let unlocked = matches!(state, AuthState::Unlocked { .. });

    let banner = match message {
        Some((msg, true)) => {
            format!("<div class=\"msg ok\">{}</div>", html_escape(msg))
        }
        Some((msg, false)) => {
            format!("<div class=\"msg err\">{}</div>", html_escape(msg))
        }
        None => String::new(),
    };

    let totp_field = if auth_mode == AuthMode::PasswordTotp && !unlocked {
        "<label>รหัส 6 หลักตามเวลา (TOTP)<input type=\"text\" name=\"totp\" inputmode=\"numeric\" pattern=\"[0-9]{6}\" maxlength=\"6\" autocomplete=\"one-time-code\" required></label>"
    } else {
        ""
    };

    let body_form = if unlocked {
        "<p class=\"status ok-dot\">เชื่อมต่อและเปิดทางเข้าสู่ออฟฟิศแล้ว</p>\
         <form method=\"POST\" action=\"/logout\">\
           <button type=\"submit\" class=\"btn secondary\">ล็อกทางเข้า</button>\
         </form>"
            .to_string()
    } else {
        format!(
            "<p class=\"status wait-dot\">ท่อเชื่อมต่อแล้ว — กรุณายืนยันรหัสผ่านเพื่อเข้าสู่เครือข่ายออฟฟิศ</p>\
             <form method=\"POST\" action=\"/login\">\
               <label>รหัสผ่านของออฟฟิศ<input type=\"password\" name=\"password\" autofocus required></label>\
               {totp_field}\
               <button type=\"submit\" class=\"btn\">เข้าสู่ออฟฟิศ</button>\
             </form>"
        )
    };

    format!(
        "<!DOCTYPE html><html lang=\"th\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>ทางเข้าออฟฟิศ · Phai VPN</title>\
         <style>\
           body{{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;\
           background:#091712;color:#eaf6f0;font-family:sans-serif;padding:16px;box-sizing:border-box}}\
           .card{{width:100%;max-width:400px;background:rgba(18,46,36,0.82);border:1px solid rgba(90,210,160,0.28);\
           border-radius:18px;padding:24px;box-shadow:0 16px 40px rgba(0,0,0,0.45)}}\
           h1{{margin:0 0 6px;font-size:20px;color:#7ef0be}}\
           .who{{margin:0 0 16px;font-size:14px;color:#b7d8c9}}\
           .status{{font-size:14px;margin:0 0 16px;padding:10px 12px;border-radius:10px;background:rgba(255,255,255,0.05)}}\
           .ok-dot{{border-left:4px solid #3ce096}} .wait-dot{{border-left:4px solid #f0c35a}}\
           label{{display:block;font-size:14px;margin-bottom:14px;color:#cfe8dc}}\
           input{{display:block;width:100%;box-sizing:border-box;margin-top:6px;padding:10px 12px;border-radius:10px;\
           border:1px solid rgba(126,240,190,0.3);background:rgba(6,18,14,0.85);color:#fff;font-size:16px}}\
           .btn{{width:100%;padding:11px 16px;border-radius:12px;border:1px solid rgba(126,240,190,0.45);\
           background:rgba(36,158,107,0.38);color:#fff;font-size:16px;white-space:nowrap;cursor:pointer}}\
           .btn.secondary{{background:rgba(255,255,255,0.08);border-color:rgba(255,255,255,0.22)}}\
           .msg{{padding:10px 12px;border-radius:10px;margin-bottom:14px;font-size:14px}}\
           .msg.ok{{background:rgba(46,184,122,0.22);border:1px solid rgba(82,224,158,0.45)}}\
           .msg.err{{background:rgba(214,68,68,0.24);border:1px solid rgba(240,112,112,0.45)}}\
         </style></head><body><main class=\"card\">\
         <h1>ทางเข้าออฟฟิศ · Phai VPN</h1>\
         <p class=\"who\">{user_esc} ({login_esc}) · {dev_esc} ({ip_str})</p>\
         {banner}{body_form}</main></body></html>"
    )
}

/// Writes a complete HTTP/1.1 response with strict security headers and `Connection: close`.
pub fn write_http_response<W: Write>(
    io: &mut W,
    status: &str,
    content_type: &str,
    body: &str,
) -> std::io::Result<()> {
    let bytes = body.as_bytes();
    let head = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Connection: close\r\n\r\n",
        bytes.len()
    );
    io.write_all(head.as_bytes())?;
    io.write_all(bytes)?;
    io.flush()
}

/// Pure logic of the inside-tunnel HTTP login gate, decoupled from sockets/TLS for unit testing.
pub fn handle_gate_exchange<F>(
    req: &GateRequest,
    client_tunnel_ip: [u8; 4],
    cfg: &VpnConfig,
    dir: &DirectoryUsers,
    totp_store: &mut TotpStore,
    current_state: AuthState,
    now_secs: u64,
    check_password: F,
) -> (
    &'static str,
    &'static str,
    String,
    Option<bool>, // Some(true) => unlock device, Some(false) => lock device, None => unchanged
)
where
    F: FnOnce(&str, &str) -> Result<bool, &'static str>,
{
    let Some(dev) = cfg.devices.iter().find(|d| d.ip == client_tunnel_ip) else {
        let body = if req.cli_client {
            "ERR ไม่พบอุปกรณ์ของที่อยู่นี้ในระบบ\n".to_string()
        } else {
            "ไม่พบอุปกรณ์ของที่อยู่นี้ในระบบ".to_string()
        };
        return ("403 Forbidden", "text/plain; charset=utf-8", body, None);
    };

    let display = dir
        .display_names
        .get(&dev.user)
        .map(String::as_str)
        .unwrap_or(&dev.user);
    let auth_mode = cfg.effective_auth(dev);

    // a POST from a page that is not the gate's own (a browser says where it came from; `null`
    // too): refused before anything is counted or changed
    if req.method == "POST" {
        let own = format!("https://{}:{}", format_ipv4(cfg.subnet.addr), crate::GATE_PORT);
        if req.origin.as_deref().is_some_and(|o| o != own) {
            return ("403 Forbidden", "text/plain; charset=utf-8", "ERR origin\n".into(), None);
        }
    }
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => {
            if req.cli_client {
                let st = if matches!(current_state, AuthState::Unlocked { .. }) {
                    "OK unlocked\n"
                } else {
                    "OK locked\n"
                };
                return ("200 OK", "text/plain; charset=utf-8", st.into(), None);
            }
            let html = render_gate_html(dev, display, auth_mode, current_state, None);
            ("200 OK", "text/html; charset=utf-8", html, None)
        }
        ("POST", "/logout") => {
            let next_state = if auth_mode == AuthMode::KeyOnly {
                current_state
            } else {
                AuthState::Locked
            };
            if req.cli_client {
                return ("200 OK", "text/plain; charset=utf-8", "OK locked\n".into(), Some(false));
            }
            let html = render_gate_html(
                dev,
                display,
                auth_mode,
                next_state,
                Some(("ล็อกทางเข้าชั่วคราวแล้ว", true)),
            );
            ("200 OK", "text/html; charset=utf-8", html, Some(false))
        }
        ("POST", "/login") => {
            if !dir.allowed.contains(&dev.user) {
                let msg = "บัญชีนี้ไม่มีสิทธิ์ใช้งาน VPN หรือถูกระงับแล้ว";
                if req.cli_client {
                    return ("403 Forbidden", "text/plain; charset=utf-8", format!("ERR {msg}\n"), None);
                }
                let html = render_gate_html(dev, display, auth_mode, AuthState::Locked, Some((msg, false)));
                return ("403 Forbidden", "text/html; charset=utf-8", html, None);
            }
            // If caller sent an explicit `user` field, it MUST match the device owner (`docs/vpn.md`).
            if let Some(given_user) = req.form.get("user").filter(|u| !u.is_empty()) {
                if given_user != &dev.user {
                    let msg = "กุญแจอุปกรณ์นี้ผูกกับผู้ใช้คนอื่น ไม่สามารถใช้ลงชื่อแทนกันได้";
                    if req.cli_client {
                        return ("403 Forbidden", "text/plain; charset=utf-8", format!("ERR {msg}\n"), None);
                    }
                    let html = render_gate_html(dev, display, auth_mode, AuthState::Locked, Some((msg, false)));
                    return ("403 Forbidden", "text/html; charset=utf-8", html, None);
                }
            }
            let pass = req.form.get("password").map(String::as_str).unwrap_or("");
            match check_password(&dev.user, pass) {
                Err(rate_msg) => {
                    if req.cli_client {
                        return ("429 Too Many Requests", "text/plain; charset=utf-8", format!("ERR {rate_msg}\n"), None);
                    }
                    let html = render_gate_html(dev, display, auth_mode, AuthState::Locked, Some((rate_msg, false)));
                    ("429 Too Many Requests", "text/html; charset=utf-8", html, None)
                }
                Ok(false) => {
                    // the same words whichever was wrong, so a guess does not learn the password was right
                    let msg = if auth_mode == AuthMode::PasswordTotp { "รหัสผ่านหรือรหัส 6 หลักไม่ถูกต้อง" } else { "รหัสผ่านไม่ถูกต้อง" };
                    if req.cli_client {
                        return ("401 Unauthorized", "text/plain; charset=utf-8", format!("ERR {msg}\n"), None);
                    }
                    let html = render_gate_html(dev, display, auth_mode, AuthState::Locked, Some((msg, false)));
                    ("401 Unauthorized", "text/html; charset=utf-8", html, None)
                }
                Ok(true) => {
                    if auth_mode == AuthMode::PasswordTotp {
                        let code = req.form.get("totp").map(String::as_str).unwrap_or("");
                        if !totp_store.verify_and_advance(&dev.user, code, now_secs) {
                            let msg = "รหัสผ่านหรือรหัส 6 หลักไม่ถูกต้อง";
                            if req.cli_client {
                                return ("401 Unauthorized", "text/plain; charset=utf-8", format!("ERR {msg}\n"), None);
                            }
                            let html = render_gate_html(dev, display, auth_mode, AuthState::Locked, Some((msg, false)));
                            return ("401 Unauthorized", "text/html; charset=utf-8", html, None);
                        }
                    }
                    let unlocked = AuthState::Unlocked { signed_in_at: now_secs, last_active: now_secs };
                    if req.cli_client {
                        return ("200 OK", "text/plain; charset=utf-8", "OK unlocked\n".into(), Some(true));
                    }
                    let html = render_gate_html(
                        dev,
                        display,
                        auth_mode,
                        unlocked,
                        Some(("ยืนยันตัวตนสำเร็จ เข้าใช้งานเครือข่ายออฟฟิศได้แล้ว", true)),
                    );
                    ("200 OK", "text/html; charset=utf-8", html, Some(true))
                }
            }
        }
        _ => ("404 Not Found", "text/plain; charset=utf-8", "ไม่พบหน้านี้\n".into(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::totp::totp_at;

    #[test]
    fn directory_users_and_gate_password_plus_totp_flow() {
        let passwd = "\
root:x:0:0:root:/root:/bin/sh
somchai:x:20001:19999:สมชาย ใจดี:/home/somchai:/bin/sh
suda:x:20002:19999:สุดา:/home/suda:/bin/sh
closed:x:20003:19999:ปิดแล้ว:/home/closed:/bin/sh
";
        let group = "\
vpn:x:20100:somchai,closed
admins:x:20000:
";
        let shadow = "\
somchai:$6$rounds=5000$saltsalt$hash:20000:0:99999:7:::
suda:$6$rounds=5000$saltsalt$hash:20000:0:99999:7:::
closed:!$6$rounds=5000$saltsalt$hash:20000:0:99999:7:::
";
        let dir = DirectoryUsers::read(
            passwd,
            group,
            Some(shadow),
            &["vpn".into(), "admins".into()],
            20_500,
        );
        assert!(dir.allowed.contains("somchai"));
        assert!(!dir.allowed.contains("suda"), "suda is not in group vpn or admins");
        assert!(!dir.allowed.contains("closed"), "closed account is locked in shadow");
        assert_eq!(dir.display_names.get("somchai").map(String::as_str), Some("สมชาย ใจดี"));

        // TotpStore JSON round-trip + login gate exchange
        let seed = b"12345678901234567890";
        let mut store = TotpStore::default();
        store.entries.insert(
            "somchai".into(),
            TotpEntry { secret: seed.to_vec(), last_step: None },
        );
        let json = store.to_json();
        let mut store = TotpStore::parse(&json);

        let mut cfg = VpnConfig { auth: AuthMode::PasswordTotp, ..VpnConfig::default() };
        cfg.devices.push(DeviceConfig {
            name: "somchai-phone".into(),
            user: "somchai".into(),
            public_key: [0x22; 32],
            psk: [0x33; 32],
            ip: [10, 99, 0, 10],
            lan: None,
            auth: None,
            created: "2026-12-13".into(),
        });

        let code = format!("{:06}", totp_at(seed, 1_797_120_000));
        let raw_http = format!(
            "POST /login HTTP/1.1\r\nHost: 10.99.0.1:8443\r\nX-Phai-Client: 1\r\n\
             Content-Length: {}\r\n\r\npassword=secret123&totp={code}",
            "password=secret123&totp=".len() + code.len()
        );
        let req = read_gate_request(&mut raw_http.as_bytes()).unwrap();
        let (status, _, body, action) = handle_gate_exchange(
            &req,
            [10, 99, 0, 10],
            &cfg,
            &dir,
            &mut store,
            AuthState::Locked,
            1_797_120_000,
            |u, p| Ok(u == "somchai" && p == "secret123"),
        );
        assert_eq!(status, "200 OK");
        assert_eq!(body, "OK unlocked\n");
        assert_eq!(action, Some(true));

        // Replaying the exact same TOTP code in the same 30s window MUST fail!
        let (status2, _, _, action2) = handle_gate_exchange(
            &req,
            [10, 99, 0, 10],
            &cfg,
            &dir,
            &mut store,
            AuthState::Locked,
            1_797_120_005,
            |u, p| Ok(u == "somchai" && p == "secret123"),
        );
        assert_eq!(status2, "401 Unauthorized");
        assert_eq!(action2, None);

        // a wrong password and a wrong code say the same, so a guess learns nothing of which was right
        let fresh = format!("{:06}", totp_at(seed, 1_797_120_060));
        let wrong_code = if fresh == "000000" { "111111" } else { "000000" };
        let ask = |pass: &str, code: &str| {
            let body = format!("password={pass}&totp={code}");
            let raw = format!("POST /login HTTP/1.1\r\nX-Phai-Client: 1\r\nContent-Length: {}\r\n\r\n{body}", body.len());
            read_gate_request(&mut raw.as_bytes()).unwrap()
        };
        let mut said = Vec::new();
        for (pass, code) in [("wrong", fresh.as_str()), ("secret123", wrong_code)] {
            let (st, _, body, act) = handle_gate_exchange(&ask(pass, code), [10, 99, 0, 10], &cfg, &dir, &mut store, AuthState::Locked, 1_797_120_060, |u, p| Ok(u == "somchai" && p == "secret123"));
            assert_eq!((st, act), ("401 Unauthorized", None));
            said.push(body);
        }
        assert_eq!(said[0], said[1], "one message for both");

        // a POST from another page (Origin) is refused before anything; the gate's own is taken
        let from = |origin: &str| {
            let raw = format!("POST /logout HTTP/1.1\r\nOrigin: {origin}\r\nContent-Length: 0\r\n\r\n");
            read_gate_request(&mut raw.as_bytes()).unwrap()
        };
        let other = handle_gate_exchange(&from("https://evil.example"), [10, 99, 0, 10], &cfg, &dir, &mut store, AuthState::Locked, 1_797_120_060, |_, _| Ok(true));
        assert_eq!((other.0, other.3), ("403 Forbidden", None));
        let own = handle_gate_exchange(&from("https://10.99.0.1:8443"), [10, 99, 0, 10], &cfg, &dir, &mut store, AuthState::Locked, 1_797_120_060, |_, _| Ok(true));
        assert_eq!(own.3, Some(false), "logged out from its own page");

        // no shadow at all: no one is let in
        let blind = DirectoryUsers::read(passwd, group, None, &["vpn".into()], 20_500);
        assert!(blind.allowed.is_empty());
    }

    /// A request that comes a byte at a time is read the same; one that takes longer than its time
    /// ends at the deadline.
    #[test]
    fn slow_requests_are_read_and_end_in_time() {
        struct Drip<'a>(&'a [u8]);
        impl Read for Drip<'_> {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.0.is_empty() || buf.is_empty() {
                    return Ok(0);
                }
                buf[0] = self.0[0];
                self.0 = &self.0[1..];
                Ok(1)
            }
        }
        let raw = b"POST /login HTTP/1.1\r\nX-Phai-Client: 1\r\nContent-Length: 11\r\n\r\npassword=ab";
        let r = read_gate_request(&mut Drip(raw)).unwrap();
        assert_eq!((r.method.as_str(), r.path.as_str(), r.cli_client), ("POST", "/login", true));
        assert_eq!(r.form.get("password").map(String::as_str), Some("ab"));
        let mut late = Deadline { inner: Drip(raw), until: std::time::Instant::now() };
        assert!(read_gate_request(&mut late).is_none(), "past its time: nothing");
    }
}
