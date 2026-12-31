//! Sudo (ยืนยันเจ้าของเครื่อง): the owner's password, asked by Phai itself before a program runs as
//! root. Phai Studio made this file once; it is yours. The form itself is in sudo_ui.rs, which Phai
//! Studio writes from sudo.phf.
//!
//! It was drawn in shell.rs's code first (`draw_sudo`, `sudo_controls`); it is now the form, in
//! desktop.css's look (`picture.warning`, `label.warning`, `label.danger`), laid out and drawn by
//! phai-surface inside its window (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด").
//! What it shows comes from [`shell::Sudo`], which main.rs keeps and changes; this file turns it into
//! the form's state and says where each control is.

use crate::canvas::Rect;
use crate::shell::{self, SudoCtl};
use crate::sudo_ui::{SudoEvents, FORM};
use phai_surface::edit::Edit;
use phai_surface::{Live, Painter, Springs};

/// The form's events (none: main.rs handles a press by [`controls`] and the keys itself).
#[derive(Default)]
pub struct Sudo {}

impl SudoEvents for Sudo {}

/// The form's state for `s`: who is asked, for what, the password (dots until its eye is pressed),
/// what went wrong; ตกลง not usable while nothing is typed.
pub fn live(s: &shell::Sudo) -> Live {
    let mut live = Live { css: crate::sudo_ui::sheet(), ..Live::default() };
    crate::sudo_ui::set_language(&mut live, &phai_surface::words::language());
    // Thai runs on without a space (เพื่อเปิดผู้ใช้); a name in Latin letters stands apart (เพื่อเปิด Phai DHCP)
    let gap = if s.what.starts_with(|c: char| c.is_ascii_alphanumeric()) { " " } else { "" };
    // a thing done reads after เพื่อ (เพื่อติดตั้งฟอนต์ X), a program after เพื่อเปิด
    let to = if s.act { "เพื่อ" } else { "เพื่อเปิด" };
    live.text.insert("line".into(), format!("ใส่รหัสผ่านของ {} {to}{gap}{}", s.who, s.what));
    if s.only {
        live.text.insert("warn".into(), "ทำเพียงเท่านี้ ด้วยสิทธิ์ของเจ้าของเครื่อง".into());
    }
    let field = if s.coding { "code" } else { "password" };
    if s.coding {
        live.text.insert("line".into(), if phai_surface::words::language() == "en" { "Type the 6 digits on your phone, or a recovery code".into() } else { format!("พิมพ์เลข 6 หลักจากมือถือของ {} หรือรหัสกู้คืน", s.who) });
        live.hidden.insert("password".into());
        live.hidden.remove("code");
    } else {
        live.hidden.insert("code".into());
    }
    live.edits.insert(field.into(), Edit::new(s.password.as_str()));
    live.focus = Some(field.into());
    if s.show {
        live.shown.insert("password".into());
    }
    if s.note.is_empty() {
        live.hidden.insert("note".into());
    } else {
        live.text.insert("note".into(), s.note.clone());
    }
    if s.password.is_empty() {
        live.off.insert("ok".into());
    }
    live
}

/// The window's inside `r` with `s`, its button under the pointer lit by `springs`.
pub fn draw(p: &mut dyn Painter, r: Rect, s: &shell::Sudo, springs: Option<&Springs>) {
    phai_surface::draw(p, &FORM, shell::to_surface(r), &live(s), springs);
}

/// Where each control is for the window's inside `r`: the eye first (it is in the field).
pub fn controls(r: Rect) -> Vec<(Rect, SudoCtl)> {
    let rects = FORM.layout(shell::to_surface(r));
    let at = |id: &str| FORM.controls.iter().position(|c| c.id == id).map(|i| rects[i]);
    let back = |b: phai_surface::Rect| Rect::new(b.x, b.y, b.w, b.h);
    let mut v = Vec::new();
    if let Some(f) = at("password") {
        v.push((back(phai_surface::eye_rect(f)), SudoCtl::Eye));
        v.push((back(f), SudoCtl::Field));
    }
    for (id, k) in [("cancel", SudoCtl::Cancel), ("ok", SudoCtl::Ok)] {
        if let Some(b) = at(id) {
            v.push((back(b), k));
        }
    }
    v
}

/// The springs to light for the pointer at (x, y) in the window's inside `r`: the button under it.
pub fn hover_keys(r: Rect, s: &shell::Sudo, x: i32, y: i32) -> Vec<String> {
    FORM.hover_keys(shell::to_surface(r), &live(s), x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The controls stand where shell.rs had them, and the form follows the state.
    #[test]
    fn the_owner_s_password_comes_out_of_its_form() {
        let r = Rect::new(100, 50, shell::SUDO_W, shell::SUDO_H);
        let c = controls(r);
        let at = |k: SudoCtl| c.iter().find(|(_, x)| *x == k).map(|(b, _)| *b).unwrap();
        let f = at(SudoCtl::Field);
        assert_eq!((f.x, f.y, f.w, f.h), (r.x + 24, r.y + 104, r.w - 48, 34));
        let b = at(SudoCtl::Cancel);
        assert_eq!((b.x, b.y, b.w, b.h), (r.x + 24, r.bottom() - 52, 120, 34));
        let b = at(SudoCtl::Ok);
        assert_eq!((b.x, b.y, b.w, b.h), (r.right() - 144, r.bottom() - 52, 120, 34));
        assert!(f.contains(at(SudoCtl::Eye).x + 4, at(SudoCtl::Eye).y + 4), "the eye in the field");
        assert_eq!(c[0].1, SudoCtl::Eye, "found before the field under it");
        // nothing typed: ตกลง not usable, no note
        let mut s = shell::Sudo { who: "รุ่ง".into(), what: "เทอร์มินัลผู้ดูแล".into(), ..Default::default() };
        let l = live(&s);
        assert!(l.off.contains("ok") && l.hidden.contains("note"));
        assert!(l.text["line"].contains("รุ่ง") && l.text["line"].contains("เทอร์มินัลผู้ดูแล"));
        assert!(l.text["line"].contains("เพื่อเปิดเทอร์มินัลผู้ดูแล") && !l.text.contains_key("warn"), "a program: what opens can do anything");
        // a thing done as the owner, only that: read after เพื่อ, and the warning says it is only that
        let job = shell::Sudo { who: "รุ่ง".into(), what: "ติดตั้งฟอนต์ Kanit-Bold.ttf ให้ทุกคน".into(), act: true, only: true, ..Default::default() };
        let j = live(&job);
        assert_eq!(j.text["line"], "ใส่รหัสผ่านของ รุ่ง เพื่อติดตั้งฟอนต์ Kanit-Bold.ttf ให้ทุกคน");
        assert!(j.text["warn"].contains("เพียงเท่านี้"));
        // typed, wrong once, its eye pressed
        s.password = "ไผ่".into();
        s.note = "รหัสผ่านไม่ถูกต้อง".into();
        s.show = true;
        let l = live(&s);
        assert!(!l.off.contains("ok") && !l.hidden.contains("note") && l.shown.contains("password"));
        assert_eq!(l.edits["password"].text, "ไผ่");
        // the password was right: the phone's code in the same place, shown as typed
        let c = live(&shell::Sudo { coding: true, password: "123".into(), who: "รุ่ง".into(), ..Default::default() });
        assert!(c.hidden.contains("password") && !c.hidden.contains("code") && c.edits["code"].text == "123" && c.text["line"].contains("6 หลัก"));
        let of = |id: &str| FORM.controls.iter().find(|x| x.id == id).unwrap().bounds;
        assert_eq!(of("code"), of("password"), "where a press lands");
        // the buttons light under the pointer
        let ok = at(SudoCtl::Ok);
        assert!(!hover_keys(r, &s, ok.x + 10, ok.y + 10).is_empty());
    }
}
