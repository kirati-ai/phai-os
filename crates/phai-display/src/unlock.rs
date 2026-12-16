//! The disk's lock at boot from unlock.phf (designed in Phai Studio; docs/disk-encryption.md ข3):
//! what `phai-splash --unlock` shows while Phai's initramfs waits for the disk's password or its
//! recovery key, filled here; Studio writes unlock_ui.rs.
//!
//! The password itself never goes into the form: the box is given one dot for each letter typed,
//! so no copy of the secret is left in the form's state, which is made anew each frame and freed
//! without being wiped.

use crate::unlock_ui::FORM;
use phai_surface::{Edit, Live};

/// What the page shows now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Unlock {
    /// How many letters are typed (only their count is shown).
    pub typed: usize,
    /// The password is being checked (Enter waits).
    pub busy: bool,
    /// The last try was wrong.
    pub wrong: bool,
    /// The disk is open and the boot is making room for its encryption (ข4).
    pub prepare: bool,
    /// Seconds still to wait before the next try (after several wrong ones).
    pub wait: u32,
    /// Thai is being typed (Grave switches).
    pub thai: bool,
    /// Which disk: its label and size, as `disk_line` writes them.
    pub disk: String,
    /// The TPM did not give the key, though it holds one (ข6): the boot is not the one it was
    /// sealed to (an update, or someone changed it), and the page says so in place of `asks`.
    pub changed: bool,
}

/// The disk named for people: the system's disk, or its label, and its size.
pub fn disk_line(label: &str, bytes: u64) -> String {
    let name = if label.is_empty() || label.starts_with("phai") { "ดิสก์ของระบบ".to_string() } else { format!("ดิสก์ {label}") };
    let gb = bytes as f64 / 1e9;
    let size = if gb >= 10.0 { format!("{:.0} GB", gb) } else if gb >= 1.0 { format!("{:.1} GB", gb) } else { format!("{} MB", (bytes as f64 / 1e6).round() as u64) };
    format!("{name} · {size}")
}

pub fn live(u: &Unlock) -> Live {
    let mut l = Live::default();
    crate::unlock_ui::set_language(&mut l, &phai_surface::words::language());
    l.css = crate::unlock_ui::sheet();
    l.edits.insert("password".into(), Edit::new(&"•".repeat(u.typed.min(256))));
    l.focus = Some("password".into());
    l.typing = Some(if u.thai { "lang-th" } else { "lang-en" }.into());
    if u.busy {
        // no caret while it is checked
        l.phase = 0.4;
    }
    let line = if u.prepare {
        "prepare"
    } else if u.busy {
        "busy"
    } else if u.wait > 0 {
        l.set_text("wrong", format!("ผิดหลายครั้ง รออีก {} วินาที", u.wait));
        "wrong"
    } else if u.wrong {
        "wrong"
    } else {
        "hint"
    };
    for id in ["hint", "busy", "prepare", "wrong"] {
        if id != line {
            l.hidden.insert(id.into());
        }
    }
    l.hidden.insert(if u.changed { "asks" } else { "changed" }.into());
    if u.disk.is_empty() {
        l.hidden.insert("disk".into());
    } else {
        l.set_text("disk", u.disk.clone());
    }
    l
}

/// The page drawn over the whole of `c` (its green ground already there).
pub fn draw(c: &mut crate::canvas::Canvas, look: &mut crate::shell::Look, u: &Unlock) {
    let area = crate::shell::to_surface(c.logical());
    phai_surface::draw(&mut crate::shell::Surface { c, look }, &FORM, area, &live(u), None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_surface::Rect;

    /// The card in the middle of any screen with everything inside it; one line under the box at
    /// a time; the box holds dots, never the words; the disk named for people.
    #[test]
    fn the_unlock_page() {
        for (w, h) in [(1280, 800), (1920, 1080), (1024, 768), (800, 600)] {
            let area = Rect::new(0, 0, w, h);
            let card = FORM.rect(area, "card").unwrap();
            assert_eq!(card.x + card.w / 2, w / 2, "{w}x{h}");
            for id in ["lock", "title", "asks", "changed", "password", "hint", "busy", "prepare", "wrong", "disk"] {
                let r = FORM.rect(area, id).unwrap();
                assert!(r.x >= card.x && r.right() <= card.right() && r.y >= card.y && r.bottom() <= card.bottom(), "{id} at {w}x{h}");
            }
            let m = FORM.rect(area, "mark").unwrap();
            assert!(m.y >= 0 && m.bottom() < card.y, "{w}x{h}");
        }
        let u = Unlock { typed: 5, disk: disk_line("phai-root", 20_000_000_000), ..Default::default() };
        let l = live(&u);
        assert_eq!(l.edits["password"].text, "•••••");
        assert!(!l.hidden.contains("hint") && l.hidden.contains("busy") && l.hidden.contains("wrong"));
        assert!(!l.hidden.contains("asks") && l.hidden.contains("changed"));
        let c = live(&Unlock { changed: true, ..u.clone() });
        assert!(c.hidden.contains("asks") && !c.hidden.contains("changed"), "a changed boot says why the password is asked");
        assert_eq!(l.text["disk"], "ดิสก์ของระบบ · 20 GB");
        let l = live(&Unlock { busy: true, wrong: true, ..u.clone() });
        assert!(!l.hidden.contains("busy") && l.hidden.contains("wrong") && l.hidden.contains("hint") && l.hidden.contains("prepare"));
        let l = live(&Unlock { busy: true, prepare: true, ..u.clone() });
        assert!(!l.hidden.contains("prepare") && l.hidden.contains("busy") && l.hidden.contains("wrong") && l.hidden.contains("hint"));
        let l = live(&Unlock { wrong: true, ..u.clone() });
        assert!(!l.hidden.contains("wrong") && l.hidden.contains("hint"));
        let l = live(&Unlock { wrong: true, wait: 8, ..u.clone() });
        assert_eq!(l.text["wrong"], "ผิดหลายครั้ง รออีก 8 วินาที");
        assert!(live(&Unlock::default()).hidden.contains("disk"));
        assert_eq!(live(&Unlock { typed: 100_000, ..Default::default() }).edits["password"].text.chars().count(), 256);
        assert_eq!(disk_line("data", 1_500_000_000), "ดิสก์ data · 1.5 GB");
        assert_eq!(disk_line("", 256 << 20), "ดิสก์ของระบบ · 268 MB");
    }
}
