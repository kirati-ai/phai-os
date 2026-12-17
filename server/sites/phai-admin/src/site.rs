//! What every page of this site sees: the site's name, and phaid asked on its socket for the site (docs/ipc.md 5.1).
//!
//! What if: phaid is not running, or slow (each question waits at most 5 s, then the page says so); the session phaid
//! passed is missing or not an admin's (phaid refuses it: the page shows nothing of the machine); the reply is huge
//! (phai-ipc's frames have a ceiling) or not JSON (said as an error, never shown raw).

use phs::prelude::*;

/// The site's name, in the layout's <title>.
pub fn site_name() -> &'static str {
    t("Phai Server")
}

/// phaid's socket for this site: only the user phai-admin (and root) may open it.
pub const SOCKET: &str = "/run/phai-admin.sock";

/// How long one question may take.
const WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// Asks phaid `cmd` for the admin whose session is `session`; the reply's data, or why there is none (English, for
/// the log; the page says its own Thai words).
pub fn ask_phaid(cmd: &str, session: &str) -> std::result::Result<phai_json::Value, String> {
    let q = phai_json::Value::object([("id", phai_json::Value::from(1u64)), ("cmd", phai_json::Value::from(cmd)), ("session", phai_json::Value::from(session))]);
    ask_at(SOCKET, &q.to_json())
}

#[cfg(unix)]
fn ask_at(path: &str, q: &str) -> std::result::Result<phai_json::Value, String> {
    let mut s = std::os::unix::net::UnixStream::connect(path).map_err(|e| format!("{path}: {e}"))?;
    s.set_read_timeout(Some(WAIT)).map_err(|e| e.to_string())?;
    s.set_write_timeout(Some(WAIT)).map_err(|e| e.to_string())?;
    phai_ipc::write_frame(&mut s, q).map_err(|e| e.to_string())?;
    let body = match phai_ipc::read_frame(&mut s) {
        Ok(Some(Ok(b))) => b,
        other => return Err(format!("no reply: {other:?}")),
    };
    phai_ipc::parse_reply(&body).map_err(|f| f.message)?.result.map_err(|f| format!("{}: {}", f.code.as_str(), f.message))
}

#[cfg(not(unix))]
fn ask_at(path: &str, _q: &str) -> std::result::Result<phai_json::Value, String> {
    let _ = WAIT;
    Err(format!("{path}: phaid is asked on Linux only"))
}
