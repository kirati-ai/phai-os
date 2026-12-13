//! ติดตั้ง: the page is the form install.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html; this file fills it. The form itself is in install_ui.rs, which Phai Studio
//! writes from install.phf. The fields keep their names from before the form (`disk`, `erase`,
//! `hostname`, `full_name`, `login`, `password`, `again`), so phaid checks a POST as it did; what
//! was typed stays after a problem, except the passwords.

use crate::install_ui::FORM;
use crate::{size_text, Disk};
use phai_surface::{edit::Edit, html, List, Row};

/// The page's body for `disks`, with `said` (what is wrong) on top and `typed` kept.
pub fn body(disks: &[Disk], said: Option<&str>, typed: &[(String, String)]) -> String {
    let field = |k: &str| typed.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string());
    let mut live = FORM.live();
    if let Some(m) = said {
        live.hidden.remove("said");
        live.set_text("said", m);
    }
    if disks.is_empty() {
        live.hidden.remove("none");
        for c in FORM.controls.iter().filter(|c| !["title", "said", "none"].contains(&c.id)) {
            live.hidden.insert(c.id.into());
        }
        return html::page_with_icons(&FORM, &live, "/phai/install", &[], |n| crate::icons::icon(n, 20));
    }
    let rows: Vec<Row> = disks
        .iter()
        .map(|d| Row { id: d.path.clone(), words: format!("{} · {}", d.path, size_text(d.bytes)), more: d.model.clone(), ..Row::default() })
        .collect();
    let chosen = field("disk").and_then(|d| disks.iter().position(|x| x.path == d)).unwrap_or(0);
    let mut list = List::new(rows);
    list.chosen = Some(chosen);
    live.lists.insert("disk".into(), list);
    if matches!(field("erase").as_deref(), Some("yes" | "on")) {
        live.checked.insert("erase".into());
    }
    live.edits.insert("hostname".into(), Edit::new(field("hostname").unwrap_or_else(|| "phai-server".into())));
    for id in ["full_name", "login"] {
        live.edits.insert(id.into(), Edit::new(field(id).unwrap_or_default()));
    }
    html::page_with_icons(&FORM, &live, "/phai/install", &[], |n| crate::icons::icon(n, 20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disks_then_the_machine_then_the_person() {
        let disks = vec![Disk { path: "/dev/sda".into(), bytes: 32 << 30, model: "QEMU <HD>".into() }, Disk { path: "/dev/sdb".into(), bytes: 8 << 30, model: String::new() }];
        let typed: Vec<(String, String)> = [("disk", "/dev/sdb"), ("erase", "on"), ("hostname", "office"), ("full_name", "สมชาย"), ("login", "somchai"), ("password", "secret")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
        let p = body(&disks, Some("ติ๊กยืนยันก่อน"), &typed);
        assert!(p.contains("value=\"/dev/sdb\" checked>") && p.contains("QEMU &lt;HD&gt;"), "{p}");
        assert!(p.contains("name=\"erase\" id=\"erase\" value=\"on\" checked"));
        assert!(p.contains("value=\"office\"") && p.contains("value=\"สมชาย\"") && !p.contains("secret"));
        assert!(p.find("name=\"disk\"") < p.find("name=\"hostname\"") && p.find("name=\"hostname\"") < p.find("name=\"login\""), "the screen installer's order");
        let fresh = body(&disks, None, &[]);
        assert!(fresh.contains("value=\"/dev/sda\" checked>") && fresh.contains("value=\"phai-server\"") && !fresh.contains("name=\"erase\" id=\"erase\" value=\"on\" checked"));
        let none = body(&[], None, &[]);
        assert!(none.contains("ไม่พบดิสก์ที่ติดตั้งได้") && !none.contains("name=\"hostname\"") && !none.contains("value=\"install\""));
    }
}
