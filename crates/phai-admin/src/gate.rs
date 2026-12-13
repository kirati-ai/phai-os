//! ทางเข้าออฟฟิศ, Phai VPN's gate (docs/vpn.md): the page is the form gate.phf, designed in Phai
//! Studio and written as plain HTML by phai_surface::html, with the admin pages' look carried in
//! the page itself (the gate is served by phai-vpn inside the tunnel, where /phai/ is not). This
//! file says what shows when, and which button a POST pressed.
//! The form itself is in gate_ui.rs, which Phai Studio writes from gate.phf.
//!
//! The fields keep their names from before the form (`password`, `totp`), so phai-vpn's command
//! line client posts to /login and /logout as it did; a browser posts the form to `/` with the
//! button pressed, and a button the page does not show cannot be pressed by a crafted request.

use crate::gate_ui::{self, GateEvents, FORM};
use crate::icons::icon;
use crate::look::STYLE;
use phai_surface::{html, Control, Live};

/// What the page shows.
#[derive(Debug, Clone, Default)]
pub struct Gate<'a> {
    /// The device's owner: shown name and login.
    pub name: &'a str,
    pub login: &'a str,
    /// The device's name and its address in the tunnel.
    pub device: &'a str,
    pub ip: &'a str,
    /// The 6-digit code is asked too.
    pub totp: bool,
    /// Signed in: the way to the office is open.
    pub unlocked: bool,
    /// Done (true) or what was wrong (false), on top.
    pub said: Option<(bool, &'a str)>,
}

/// What a POST of the page asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    SignIn,
    Lock,
}

fn live(g: &Gate) -> Live {
    let mut live = FORM.live();
    let who = if g.name == g.login || g.name.is_empty() { g.login.to_string() } else { format!("{} ({})", g.name, g.login) };
    live.set_text("who", format!("{who} · {} ({})", g.device, g.ip));
    if g.unlocked {
        live.set_text("state", "เปิดทางเข้าออฟฟิศแล้ว ใช้เครือข่ายของออฟฟิศได้");
        for id in ["l_password", "password", "sign_in"] {
            live.hidden.insert(id.into());
        }
        live.hidden.remove("lock");
    } else if g.totp {
        live.hidden.remove("l_totp");
        live.hidden.remove("totp");
    }
    if let Some((good, words)) = g.said {
        let id = if good { "done" } else { "said" };
        live.hidden.remove(id);
        live.set_text(id, words);
    }
    live
}

/// The page's body alone (the form).
pub fn body(g: &Gate) -> String {
    html::page_with_icons(&FORM, &live(g), "/", &[], |n| icon(n, 20))
}

/// The whole page: the admin pages' look inside it, nothing fetched from elsewhere (no picture
/// behind, no script, no icon file: the gate answers only its own page).
pub fn page(g: &Gate) -> String {
    let style = STYLE.replace("url(/phai/grove.svg) center/cover no-repeat,", "");
    format!(
        "<!DOCTYPE html>\n<html lang=\"th\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{t}</title><link rel=\"icon\" href=\"data:,\"><meta name=\"theme-color\" content=\"#000000\"><style>{style}</style></head>\
<body><div class=\"sky\" aria-hidden=\"true\"></div><main>{b}</main></body></html>\n",
        t = html::escape(FORM.title),
        b = body(g)
    )
}

struct Pressed(Option<Asked>);

impl GateEvents for Pressed {
    fn sign_in(&mut self, _sender: &Control) {
        self.0 = Some(Asked::SignIn);
    }
    fn lock(&mut self, _sender: &Control) {
        self.0 = Some(Asked::Lock);
    }
}

/// A POST of the page (`raw`, its body) read against the page as it was (`totp`, `unlocked`):
/// the button pressed; Enter in a box (no button) signs in on the locked page. None: a button
/// the page did not show, or nothing to do.
pub fn asked(raw: &str, totp: bool, unlocked: bool) -> Option<Asked> {
    let fields = html::fields(raw);
    if !fields.iter().any(|(k, _)| k == "button") {
        return (!unlocked).then_some(Asked::SignIn);
    }
    let mut live = live(&Gate { totp, unlocked, ..Gate::default() });
    let mut pressed = Pressed(None);
    if let Some(c) = html::post(&FORM, &mut live, raw) {
        gate_ui::clicked(&mut pressed, c);
    }
    pressed.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(totp: bool, unlocked: bool, said: Option<(bool, &'static str)>) -> String {
        page(&Gate { name: "สมชาย <ใจดี>", login: "somchai", device: "somchai-phone", ip: "10.99.0.11", totp, unlocked, said })
    }

    #[test]
    fn locked_unlocked_and_the_code() {
        let p = gate(false, false, None);
        assert!(p.starts_with("<!DOCTYPE html>") && p.contains("<title>ทางเข้าออฟฟิศ · Phai VPN</title>"));
        assert!(p.contains("สมชาย &lt;ใจดี&gt; (somchai) · somchai-phone (10.99.0.11)"), "names escaped");
        assert!(p.contains("type=\"password\" name=\"password\"") && p.contains("autocomplete=\"current-password\""));
        assert!(p.contains("value=\"sign_in\"") && !p.contains("value=\"lock\"") && !p.contains("name=\"totp\""));
        assert!(!p.contains("/phai/") && !p.contains("<script") && !p.contains("src="), "nothing fetched from elsewhere");
        assert!(p.contains("method=\"post\" action=\"/\"") || p.contains("action=\"/\""));
        let t = gate(true, false, Some((false, "รหัสผ่านหรือรหัส 6 หลักไม่ถูกต้อง")));
        assert!(t.contains("name=\"totp\"") && t.contains("autocomplete=\"one-time-code\"") && t.contains("inputmode=\"numeric\""));
        assert!(t.contains("class=\"phai-label danger\"") && t.contains("รหัสผ่านหรือรหัส 6 หลักไม่ถูกต้อง"));
        let u = gate(true, true, Some((true, "ลงชื่อแล้ว")));
        assert!(u.contains("value=\"lock\"") && !u.contains("value=\"sign_in\"") && !u.contains("name=\"password\"") && !u.contains("name=\"totp\""));
        assert!(u.contains("เปิดทางเข้าออฟฟิศแล้ว") && u.contains("class=\"phai-label success\""));
    }

    #[test]
    fn only_the_buttons_shown_can_be_pressed() {
        assert_eq!(asked("password=a&button=sign_in", false, false), Some(Asked::SignIn));
        assert_eq!(asked("password=a&totp=123456&button=sign_in", true, false), Some(Asked::SignIn));
        assert_eq!(asked("password=a", false, false), Some(Asked::SignIn), "Enter in the box");
        assert_eq!(asked("button=lock", false, true), Some(Asked::Lock));
        assert_eq!(asked("button=lock", false, false), None, "lock is not on the locked page");
        assert_eq!(asked("button=sign_in", false, true), None, "nor sign in on the open one");
        assert_eq!(asked("", false, true), None);
        assert_eq!(asked("button=nothing", false, false), None);
    }
}
