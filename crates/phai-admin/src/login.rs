//! เข้าสู่ระบบ: the page is the form login.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html; this file says which way of signing in it shows and what its buttons ask.
//! The form itself is in login_ui.rs, which Phai Studio writes from login.phf.
//!
//! Two ways: an admin's name and password, or the PIN on the machine's own screen (on the CD,
//! where there are no accounts yet, or `?pin` for a forgotten password). The fields keep their
//! names from before the form (`login`, `password`, `pin`), so phaid reads a POST as it did: a
//! POST that carries `pin` is the PIN's.

use crate::login_ui::{self, LoginEvents, FORM};
use phai_surface::{edit::Edit, html, Control, Live};

/// Which way the page signs in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    Password,
    /// The PIN; `on_cd`: the only way, nothing to go back to.
    Pin { on_cd: bool },
    /// The password was right: the 6-digit code of the phone's authenticator app (docs/decisions.md 2026-12-16).
    Code,
    /// The password was right and the phone is lost: one of the recovery codes on paper.
    Spare,
}

/// What a POST asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Asked {
    /// The page again, the other way (ลืมรหัสผ่าน, back to the password).
    Page(Way),
    /// Sign in with what was sent.
    SignIn,
    /// ดาวน์โหลดใบรับรองของเครื่องนี้: the machine's authority, nothing signed in, nothing tried
    /// (what was typed in the boxes is not read).
    Cert,
}

fn live(way: Way, said: Option<(bool, &str)>, login: &str) -> Live {
    let mut live = FORM.live();
    if let Way::Pin { on_cd } = way {
        for id in ["l_login", "login", "l_password", "password", "forgot", "note"] {
            live.hidden.insert(id.into());
        }
        for id in ["why", "l_pin", "pin"] {
            live.hidden.remove(id);
        }
        if !on_cd {
            live.hidden.remove("by_password");
            // one line on a phone at 200 %: the whole of it is the tooltip
            live.set_tooltip("by_password", "เข้าสู่ระบบด้วยชื่อและรหัสผ่าน");
            live.set_text("why", "ลืมรหัสผ่าน: ใช้ PIN 6 หลักที่แสดงบนจอของเครื่อง เพื่อตั้งรหัสผ่านใหม่ให้ผู้ดูแล");
        }
        live.hidden.remove("note");
        live.set_text("note", "PIN เปลี่ยนทุกครั้งที่เปิดเครื่อง เห็นได้ที่จอของเครื่องเท่านั้น");
    }
    if way == Way::Code {
        for id in ["l_login", "login", "l_password", "password", "forgot"] {
            live.hidden.insert(id.into());
        }
        for id in ["why", "l_code", "code", "by_password"] {
            live.hidden.remove(id);
        }
        live.set_text("why", "ใส่รหัส 6 หลักจากแอปในมือถือที่ใช้สแกนตอนตั้ง (Google Authenticator หรือ Microsoft Authenticator)");
        // one line on a phone at 200 %: the whole of it is the tooltip
        live.set_text("by_password", "เริ่มใหม่");
        live.set_tooltip("by_password", "เริ่มใหม่ด้วยชื่อและรหัสผ่าน");
        live.set_text("note", "รหัสเปลี่ยนทุก 30 วินาที ใช้ได้ครั้งเดียว");
        live.hidden.remove("forgot");
        live.set_text("forgot", "มือถือหาย");
        live.set_tooltip("forgot", "ใช้รหัสกู้คืนที่จดไว้แทน");
    }
    if way == Way::Spare {
        for id in ["l_login", "login", "l_password", "password", "forgot"] {
            live.hidden.insert(id.into());
        }
        for id in ["why", "l_spare", "spare", "by_password"] {
            live.hidden.remove(id);
        }
        live.set_text("why", "ใส่รหัสกู้คืนที่จดไว้ตอนตั้งเครื่อง แล้วตั้งกับมือถือเครื่องใหม่ต่อได้เลย");
        live.set_text("by_password", "เริ่มใหม่");
        live.set_tooltip("by_password", "เริ่มใหม่ด้วยชื่อและรหัสผ่าน");
        live.set_text("note", "ใช้ได้ชุดละครั้ง ใช้แล้วขีดชุดนั้นทิ้ง");
    }
    live.edits.insert("login".into(), Edit::new(login));
    if let Some((good, words)) = said {
        let id = if good { "done" } else { "said" };
        live.hidden.remove(id);
        live.set_text(id, words);
    }
    live
}

/// The page's body: signing in `way`, with `said` (done, or what was wrong) on top and the name
/// typed before kept; the machine's authority (`ca`, its DER) under the form: the button that
/// downloads it, its fingerprint and the short steps (ca.rs), none where there is none.
pub fn body(ca: Option<&[u8]>, way: Way, said: Option<(bool, &str)>, login: &str) -> String {
    let mut live = live(way, said, login);
    crate::ca::fill(&mut live, ca);
    let step = match way {
        Way::Pin { .. } => "pin",
        Way::Code => "code",
        Way::Spare => "spare",
        Way::Password => "password",
    };
    html::page_with_icons(&FORM, &live, "/phai/login", &[("way", step)], |n| crate::icons::icon(n, 20))
}

struct Step {
    on_cd: bool,
    /// On the code's page: ลืมรหัสผ่าน is มือถือหาย there.
    coding: bool,
    then: Asked,
}

impl LoginEvents for Step {
    fn sign_in(&mut self, _sender: &Control) {
        self.then = Asked::SignIn;
    }
    fn forgot(&mut self, _sender: &Control) {
        self.then = Asked::Page(if self.coding { Way::Spare } else { Way::Pin { on_cd: self.on_cd } });
    }
    fn by_password(&mut self, _sender: &Control) {
        self.then = Asked::Page(Way::Password);
    }
    fn cert(&mut self, _sender: &Control) {
        self.then = Asked::Cert;
    }
}

/// A POST of the page read: the way it was at (`way`), then the button pressed on that form. A
/// POST without a button (the page before it was a form, or Enter in a box) signs in.
pub fn asked(form: &[(String, String)], raw: &str, on_cd: bool) -> Asked {
    let field = |k: &str| form.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    if field("button").is_none() {
        return Asked::SignIn;
    }
    let way = if on_cd || field("way") == Some("pin") {
        Way::Pin { on_cd }
    } else if field("way") == Some("code") {
        Way::Code
    } else if field("way") == Some("spare") {
        Way::Spare
    } else {
        Way::Password
    };
    let mut step = Step { on_cd, coding: way == Way::Code, then: Asked::Page(way) };
    let mut live = live(way, None, "");
    if let Some(c) = html::post(&FORM, &mut live, raw) {
        login_ui::clicked(&mut step, c);
    }
    step.then
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(body: &str, on_cd: bool) -> Asked {
        asked(&html::fields(body), body, on_cd)
    }

    #[test]
    fn both_ways_and_their_buttons() {
        let p = body(None, Way::Password, Some((false, "รหัสผ่านไม่ถูก <ลอง>")), "somchai\"x");
        assert!(p.contains("name=\"login\"") && p.contains("value=\"somchai&quot;x\"") && p.contains("autocomplete=\"username\""));
        assert!(p.contains("type=\"password\" name=\"password\"") && p.contains("autocomplete=\"current-password\""));
        assert!(p.contains("รหัสผ่านไม่ถูก &lt;ลอง&gt;") && p.contains("<svg"), "the warning with its icon");
        assert!(!p.contains("name=\"pin\"") && !p.contains("<script"));
        let pin = body(None, Way::Pin { on_cd: false }, None, "");
        assert!(pin.contains("name=\"pin\"") && pin.contains("inputmode=\"numeric\"") && pin.contains("ลืมรหัสผ่าน: ใช้ PIN"));
        assert!(!pin.contains("name=\"password\"") && pin.contains("value=\"by_password\""));
        let cd = body(None, Way::Pin { on_cd: true }, None, "");
        assert!(cd.contains("ติดตั้งเครื่องนี้ด้วย PIN") && !cd.contains("value=\"by_password\""), "on the CD the PIN is the only way");
        assert!(body(None, Way::Password, Some((true, "ตั้งรหัสผ่านแล้ว")), "a").contains("class=\"phai-label success\""));
        assert_eq!(ask("way=password&button=forgot", false), Asked::Page(Way::Pin { on_cd: false }));
        assert_eq!(ask("way=pin&button=by_password", false), Asked::Page(Way::Password));
        assert_eq!(ask("way=password&login=a&password=b&button=sign_in", false), Asked::SignIn);
        assert_eq!(ask("login=a&password=b", false), Asked::SignIn, "the page before");
        // a crafted request presses only what its way shows
        assert_eq!(ask("way=password&button=by_password", false), Asked::Page(Way::Password));
        // the certificate's button, whatever was typed and whichever way the page was at
        assert_eq!(ask("way=password&login=rung&password=x&button=cert", false), Asked::Cert);
        assert_eq!(ask("way=pin&pin=123456&button=cert", false), Asked::Cert);
        assert_eq!(ask("way=pin&button=cert", true), Asked::Cert);
        assert_eq!(ask("way=code&code=1&button=cert", false), Asked::Cert);
        assert_eq!(ask("way=pin&button=forgot", true), Asked::Page(Way::Pin { on_cd: true }));
        // the second step: the code alone, a way back to the password, no PIN
        let c = body(None, Way::Code, None, "");
        assert!(c.contains("name=\"code\"") && c.contains("autocomplete=\"one-time-code\"") && c.contains("value=\"code\""));
        assert!(!c.contains("name=\"password\"") && !c.contains("name=\"pin\"") && c.contains("title=\"เริ่มใหม่ด้วยชื่อและรหัสผ่าน\">") && c.contains(">เริ่มใหม่</button>"), "{c}");
        assert_eq!(ask("way=code&code=123456&button=sign_in", false), Asked::SignIn);
        assert_eq!(ask("way=code&button=by_password", false), Asked::Page(Way::Password));
        assert_eq!(ask("way=code&button=forgot", false), Asked::Page(Way::Spare), "มือถือหาย: a recovery code");
        let s = body(None, Way::Spare, None, "");
        assert!(s.contains("name=\"spare\"") && !s.contains("name=\"code\"") && !s.contains("name=\"password\"") && s.contains("value=\"spare\""));
        assert_eq!(ask("way=spare&spare=K7QM-4XNP&button=sign_in", false), Asked::SignIn);
        assert_eq!(ask("way=spare&button=forgot", false), Asked::Page(Way::Spare), "not on that page");
    }
}
