//! ตั้งรหัสผ่านใหม่: the page is the form recover.phf, designed in Phai Studio, written as plain HTML
//! by phai_surface::html; this file says what it shows. The form itself is in recover_ui.rs, which
//! Phai Studio writes from recover.phf.
//!
//! Reached only with the PIN of the machine's own screen: a new password for an admin (chosen in
//! the list), or, on a machine with no admin yet, the first admin. The hidden `op` (`reset` or
//! `first`) says which, as before the form: phaid checks it against the machine, not the button.

use crate::recover_ui::FORM;
use phai_surface::{edit::Edit, html, List, Live, Row};

/// The page's body: `admins` (login, shown name), `said` on top, what was typed kept (not the
/// passwords).
pub fn body(admins: &[(String, String)], said: Option<(bool, &str)>, typed: &[(String, String)]) -> String {
    let field = |k: &str| typed.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let mut live: Live = FORM.live();
    let op = if admins.is_empty() {
        for id in ["l_admins", "admins", "reset", "note", "l_spare", "spare"] {
            live.hidden.insert(id.into());
        }
        for id in ["first", "l_display", "display", "l_login", "login", "make_first"] {
            live.hidden.remove(id);
        }
        live.edits.insert("display".into(), Edit::new(field("display")));
        live.edits.insert("login".into(), Edit::new(field("login")));
        live.set_text("l_password", "รหัสผ่าน");
        live.set_text("l_again", "รหัสผ่านอีกครั้ง");
        "first"
    } else {
        let rows: Vec<Row> = admins
            .iter()
            .map(|(login, display)| Row { id: login.clone(), words: if display.is_empty() || display == login { login.clone() } else { format!("{display} ({login})") }, ..Row::default() })
            .collect();
        let chosen = field("login");
        let mut list = List::new(rows);
        list.chosen = Some(admins.iter().position(|(l, _)| *l == chosen).unwrap_or(0));
        live.lists.insert("admins".into(), list);
        "reset"
    };
    if let Some((good, words)) = said {
        let id = if good { "done" } else { "said" };
        live.hidden.remove(id);
        live.set_text(id, words);
    }
    html::page_with_icons(&FORM, &live, "/phai/recover", &[("op", op)], |n| crate::icons::icon(n, 20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_password_or_the_first_admin() {
        let admins = vec![("somchai".to_string(), "สมชาย".to_string()), ("boss".to_string(), "boss".to_string())];
        let p = body(&admins, Some((false, "รหัสผ่านสองช่องไม่ตรงกัน")), &[("login".into(), "boss".into())]);
        assert!(p.contains("name=\"op\" value=\"reset\""));
        assert!(p.contains("value=\"somchai\"> สมชาย (somchai)") && p.contains("value=\"boss\" checked> boss"), "{p}");
        assert!(p.contains("autocomplete=\"new-password\"") && p.contains("รหัสผ่านสองช่องไม่ตรงกัน"));
        assert!(!p.contains("name=\"display\""));
        let first = body(&[], None, &[("display".into(), "สุดา".into()), ("login".into(), "suda".into()), ("password".into(), "secret12".into())]);
        assert!(first.contains("name=\"op\" value=\"first\"") && first.contains("ยังไม่มีผู้ดูแล"));
        assert!(first.contains("value=\"สุดา\"") && first.contains("value=\"suda\"") && !first.contains("secret12"), "typed kept, the password never");
        assert!(!first.contains("type=\"radio\""));
    }
}
