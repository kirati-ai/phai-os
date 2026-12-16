//! The admin pages' PHS site (docs/admin.md 6): phaid passes `/phai/dash...` to it on 127.0.0.1 and answers what it
//! asks on a socket of its own. phaid stays the door: the ports, TLS, signing in and its two steps, the limits; the
//! site is told only the session (`Phai-Session`), never who someone is, and shows that session back for each
//! question, so a page that made up a person, or a program on the machine that reached the site's port, gets
//! nothing phaid would not show that session's admin.
//!
//! The socket: /run/phai-admin.sock, root's and the group phai-admin's (0660), and phaid checks the caller's uid
//! (SO_PEERCRED) as well: root or the user phai-admin, whom PHS runs the site as. A frame is phai-ipc's (4 bytes of
//! length, JSON); a question is `{"id":N,"cmd":C,"session":S}`; the commands are few and read only:
//! `whoami`, `status`, `history`.
//!
//! What if: the site is not there (503, said in Thai by phai-admin), slow (30 s for its whole answer), answers too
//! much (8 MiB at most, read no further), answers oddly (phai-admin keeps only what cannot reach beyond its pages);
//! a session ends while the site holds it (the next question is refused); many connect at once (16 at a time,
//! the rest closed); a frame too long or not JSON (refused, the connection closed); a stale socket file (removed).

#![cfg_attr(not(unix), allow(dead_code))]

use phai_json::Value;

/// Where the site answers (its toml: `listen = "127.0.0.1:9180"`, `fastcgi = false`).
pub const SITE_ADDR: &str = "127.0.0.1:9180";
/// The socket the site asks on.
pub const SOCKET: &str = "/run/phai-admin.sock";
/// Whom PHS runs the site as (`user = "phai-admin"`), and the socket's group.
pub const USER: &str = "phai-admin";
/// The commands the site may ask.
pub const COMMANDS: [&str; 3] = ["whoami", "status", "history"];
/// Connections answered at once.
const AT_ONCE: usize = 16;

/// The answer to one question `body`: `who` says whose a session is (login, name), `machine` the status.
pub fn answer(body: &str, who: &dyn Fn(&str) -> Option<(String, String)>, machine: &dyn Fn() -> Result<Value, String>) -> String {
    let fail = |id: Option<u64>, code: phai_ipc::Code, why: &str| phai_ipc::reply_err(id, &phai_ipc::Fault::new(code, why.to_string()));
    let Ok(v) = phai_json::parse(body) else { return fail(None, phai_ipc::Code::BadJson, "not JSON") };
    let id = v.get("id").and_then(Value::as_u64);
    let Some(id) = id else { return fail(None, phai_ipc::Code::BadRequest, "no id") };
    let cmd = v.get("cmd").and_then(Value::as_str).unwrap_or_default();
    if !COMMANDS.contains(&cmd) {
        return fail(Some(id), phai_ipc::Code::UnknownCommand, &format!("no command {cmd:?} for the site"));
    }
    let session = v.get("session").and_then(Value::as_str).unwrap_or_default();
    let Some((login, name)) = who(session) else { return fail(Some(id), phai_ipc::Code::BadArgs, "no such session") };
    let data = match cmd {
        "whoami" => Ok(Value::object([("login", Value::from(login.as_str())), ("name", Value::from(name.as_str()))])),
        "status" => machine().map_err(|e| phai_ipc::Fault::new(phai_ipc::Code::Failed, e)),
        "history" => Ok(crate::history::json()),
        _ => Err(phai_ipc::Fault::new(phai_ipc::Code::UnknownCommand, cmd.to_string())),
    };
    match data {
        Ok(d) => phai_ipc::reply_ok(Some(id), d),
        Err(f) => phai_ipc::reply_err(Some(id), &f),
    }
}

/// `ask` passed to the site, its answer read with a ceiling and a time limit; None when it is not there.
pub fn pass(ask: &phai_admin::SiteAsk) -> Option<phai_http::Response> {
    use std::io::Write;
    let to: std::net::SocketAddr = SITE_ADDR.parse().ok()?;
    let s = std::net::TcpStream::connect_timeout(&to, std::time::Duration::from_secs(2)).ok()?;
    let _ = s.set_write_timeout(Some(std::time::Duration::from_secs(30)));
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(30)));
    let head = request_head(ask)?;
    let mut w = s.try_clone().ok()?;
    w.write_all(head.as_bytes()).ok()?;
    w.write_all(&ask.body).ok()?;
    let mut r = std::io::BufReader::new(phai_http::Within::new(s, std::time::Duration::from_secs(30)));
    match phai_http::read_response_upto(&mut r, ask.method == "HEAD", phai_admin::SITE_MOST) {
        Ok(res) => Some(res),
        Err(e) => {
            eprintln!("phaid: the admin pages' site: {e:?}");
            Some(phai_http::Response::text(502, "the site's answer could not be read"))
        }
    }
}

/// The request line and fields phaid sends the site: the method and target as asked (only those a browser sends
/// for a page), the session, the body's type and length; nothing of the asker's other fields.
fn request_head(ask: &phai_admin::SiteAsk) -> Option<String> {
    let plain = |t: &str| !t.is_empty() && t.len() <= 4096 && t.bytes().all(|b| b.is_ascii_graphic());
    if !matches!(ask.method.as_str(), "GET" | "HEAD" | "POST") || !plain(&ask.target) || !ask.target.starts_with(phai_admin::SITE_PREFIX) || !plain(&ask.session) {
        return None;
    }
    let mut h = format!("{} {} HTTP/1.1\r\nHost: phai-admin\r\nConnection: close\r\nPhai-Session: {}\r\nContent-Length: {}\r\n", ask.method, ask.target, ask.session, ask.body.len());
    if let Some(t) = ask.content_type.as_deref().filter(|t| t.len() <= 200 && t.bytes().all(|b| (0x20..0x7f).contains(&b))) {
        h += &format!("Content-Type: {t}\r\n");
    }
    h += "\r\n";
    Some(h)
}

#[cfg(unix)]
pub use listen::start;

#[cfg(unix)]
mod listen {
    use std::io;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    #[repr(C)]
    struct Ucred {
        pid: i32,
        uid: u32,
        gid: u32,
    }

    extern "C" {
        fn getsockopt(fd: i32, level: i32, name: i32, value: *mut Ucred, len: *mut u32) -> i32;
        fn chown(path: *const std::os::raw::c_char, owner: u32, group: u32) -> i32;
    }

    fn peer_uid(s: &UnixStream) -> io::Result<u32> {
        let mut cred = Ucred { pid: 0, uid: u32::MAX, gid: u32::MAX };
        let mut len = std::mem::size_of::<Ucred>() as u32;
        // SAFETY: the kernel writes at most `len` bytes into `cred`, a plain C struct of that size living for the
        // whole call; `s` keeps the descriptor open (socket(7) SO_PEERCRED, level SOL_SOCKET = 1, name 17).
        let r = unsafe { getsockopt(s.as_raw_fd(), 1, 17, &mut cred, &mut len) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(cred.uid)
    }

    /// The socket made: the user phai-admin first (no login, no shell), a stale file removed, bound, then root's and
    /// phai-admin's group's alone (0660; until then 0600, so nobody else ever reaches it).
    fn bind(path: &str) -> Result<(UnixListener, u32), String> {
        let (uid, gid) = phai_sys::account::system_user(super::USER, "/var/lib/phs/data/phai-admin")?;
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{path}: {e}")),
        }
        let l = UnixListener::bind(path).map_err(|e| format!("{path}: {e}"))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|e| format!("{path}: {e}"))?;
        let c = std::ffi::CString::new(path).map_err(|e| e.to_string())?;
        // SAFETY: chown(2) reads the NUL-ended path `c`, which lives for the call.
        if unsafe { chown(c.as_ptr(), 0, gid) } != 0 {
            return Err(format!("{path}: {}", io::Error::last_os_error()));
        }
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660)).map_err(|e| format!("{path}: {e}"))?;
        Ok((l, uid))
    }

    fn talk(mut s: UnixStream, site_uid: u32, admin: &phai_admin::Admin<crate::web::Machine>) {
        match peer_uid(&s) {
            Ok(u) if u == 0 || u == site_uid => {}
            Ok(u) => {
                eprintln!("phaid: {}: refused uid {u}", super::SOCKET);
                return;
            }
            Err(_) => return,
        }
        let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(5)));
        let who = |t: &str| admin.admin_of(t, crate::web::now());
        loop {
            match phai_ipc::read_frame(&mut s) {
                Ok(Some(Ok(body))) => {
                    if phai_ipc::write_frame(&mut s, &super::answer(&body, &who, &crate::machine_now)).is_err() {
                        return;
                    }
                }
                Ok(Some(Err(fault))) => {
                    let _ = phai_ipc::write_frame(&mut s, &phai_ipc::reply_err(None, &fault));
                    return;
                }
                _ => return,
            }
        }
    }

    /// The socket, on a thread of its own; said in phaid's log when it cannot be made (tried again in 30 s).
    pub fn start(admin: Arc<phai_admin::Admin<crate::web::Machine>>) {
        let _ = std::thread::Builder::new().name("site".into()).spawn(move || loop {
            match bind(super::SOCKET) {
                Ok((l, uid)) => {
                    let busy = Arc::new(AtomicUsize::new(0));
                    for c in l.incoming() {
                        let Ok(s) = c else { continue };
                        if busy.fetch_add(1, Ordering::SeqCst) >= super::AT_ONCE {
                            busy.fetch_sub(1, Ordering::SeqCst);
                            continue;
                        }
                        let (a, b) = (admin.clone(), busy.clone());
                        if std::thread::Builder::new().stack_size(256 << 10).spawn(move || {
                            talk(s, uid, &a);
                            b.fetch_sub(1, Ordering::SeqCst);
                        }).is_err() {
                            busy.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                }
                Err(e) => eprintln!("phaid: the admin pages' site socket: {e}; trying again in 30 s"),
            }
            std::thread::sleep(Duration::from_secs(30));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each question carries a session the door knows; only the site's three commands; nobody's session is nothing.
    #[test]
    fn the_sites_questions() {
        let who = |s: &str| (s == "a1").then(|| ("rung".to_string(), "รุ่ง".to_string()));
        let machine = || Ok(Value::object([("hostname", Value::from("phai"))]));
        let r = phai_json::parse(&answer(r#"{"id":7,"cmd":"whoami","session":"a1"}"#, &who, &machine)).unwrap();
        assert_eq!(r.get("id").and_then(Value::as_u64), Some(7));
        assert_eq!(r.get("data").and_then(|d| d.get("name")).and_then(Value::as_str), Some("รุ่ง"), "{}", r.to_json());
        let r = answer(r#"{"id":8,"cmd":"status","session":"a1"}"#, &who, &machine);
        assert!(r.contains("\"hostname\":\"phai\""), "{r}");
        for (q, why) in [
            (r#"{"id":1,"cmd":"status","session":"b2"}"#, "no such session"),
            (r#"{"id":1,"cmd":"status"}"#, "no such session"),
            (r#"{"id":1,"cmd":"dir-change","session":"a1"}"#, "no command"),
            (r#"{"id":1,"cmd":"backup","session":"a1"}"#, "no command"),
            (r#"{"cmd":"whoami","session":"a1"}"#, "no id"),
            ("not json", "not JSON"),
        ] {
            let r = answer(q, &who, &machine);
            assert!(r.contains("\"ok\":false") && r.contains(why), "{q}: {r}");
        }
    }

    /// What phaid sends the site: the asked target under /phai/dash, the session, nothing a line break could add to.
    #[test]
    fn what_the_site_is_sent() {
        let ask = |m: &str, t: &str, s: &str, ct: Option<&str>| phai_admin::SiteAsk { method: m.into(), target: t.into(), content_type: ct.map(str::to_string), body: b"a=1".to_vec(), session: s.into() };
        let h = request_head(&ask("POST", "/phai/dash/x?y=1", "ab12", Some("application/x-www-form-urlencoded"))).unwrap();
        assert_eq!(h, "POST /phai/dash/x?y=1 HTTP/1.1\r\nHost: phai-admin\r\nConnection: close\r\nPhai-Session: ab12\r\nContent-Length: 3\r\nContent-Type: application/x-www-form-urlencoded\r\n\r\n");
        assert!(request_head(&ask("GET", "/phai/dash", "ab12", Some("x\r\nPhai-Session: other"))).unwrap().matches("Phai-Session").count() == 1);
        for bad in [ask("PUT", "/phai/dash", "s", None), ask("GET", "/phai/people", "s", None), ask("GET", "/phai/dash x", "s", None), ask("GET", "/phai/dash", "s\r\nX: 1", None), ask("GET", "/phai/dash", "", None)] {
            assert!(request_head(&bad).is_none(), "{bad:?}");
        }
    }
}
