//! The installer window ติดตั้งไผ่ (ด7), its pages out of Phai Studio: setup_disk.phf (the disk),
//! setup_machine.phf (this machine), setup_person.phf (who uses it), setup_progress.phf
//! (installing) and setup_end.phf (installed, already installed, failed), each a form for Phai OS
//! in desktop.css's look, laid out and drawn by phai-surface (the owner, 2026-12-08: "ทุกอย่าง
//! ต้องออกจาก phai studio ทั้งหมด"). They were drawn in shell.rs's code first (`draw_setup`,
//! `setup_controls`, `setup_rows`).
//!
//! The installer speaks the language chosen on its machine page ([`Setup::lang`]), not the
//! desktop's: each form's words from its `.en.phs` when English. Words in {braces} in a form are
//! filled here (the edition, the machine's name, the disk, the percent). What the pages show comes
//! from [`shell::Setup`], which main.rs keeps and changes; this file turns it into the page's form
//! state and says where each control is (`Ctl`) for main.rs's press, cursor and damage.

use crate::canvas::Rect;
use crate::shell::{self, Ctl, Setup, MACHINE_FIELD, ZONES};
use phai_surface::edit::Edit;
use phai_surface::{Form, Live, Painter, Springs};

/// The form of the page the installer is on.
pub fn form(s: &Setup) -> &'static Form<'static> {
    match s.page {
        0 => &crate::setup_disk_ui::FORM,
        6 => &crate::setup_machine_ui::FORM,
        4 => &crate::setup_person_ui::FORM,
        1 => &crate::setup_progress_ui::FORM,
        _ => &crate::setup_end_ui::FORM,
    }
}

/// The page's form in the installer's language, with its sheet.
fn blank(s: &Setup) -> Live {
    let lang = if s.lang == 1 { "en" } else { "th" };
    let mut live = Live::default();
    match s.page {
        0 => {
            live.css = crate::setup_disk_ui::sheet();
            crate::setup_disk_ui::set_language(&mut live, lang);
        }
        6 => {
            live.css = crate::setup_machine_ui::sheet();
            crate::setup_machine_ui::set_language(&mut live, lang);
        }
        4 => {
            live.css = crate::setup_person_ui::sheet();
            crate::setup_person_ui::set_language(&mut live, lang);
        }
        1 => {
            live.css = crate::setup_progress_ui::sheet();
            crate::setup_progress_ui::set_language(&mut live, lang);
        }
        _ => {
            live.css = crate::setup_end_ui::sheet();
            crate::setup_end_ui::set_language(&mut live, lang);
        }
    }
    live
}

/// Control `id`'s words as the form has them in its language, with each {key} put in.
fn fill(f: &Form, live: &mut Live, id: &str, with: &[(&str, &str)]) {
    let Some(c) = f.get(id) else { return };
    let mut t = live.designed(c).to_string();
    for (k, v) in with {
        t = t.replace(k, v);
    }
    live.text.insert(id.into(), t);
}

/// Segmented choice `id` with its items in the page's language and item `i` chosen.
fn pick(f: &Form, live: &mut Live, id: &str, i: usize) {
    let Some(c) = f.get(id) else { return };
    let items = live.designed(c).split('\n').map(String::from).collect();
    live.set_items(id, items);
    live.choose(id, Some(i));
}

/// The edition being installed, as the pages name it.
fn edition() -> &'static str {
    if shell::server() {
        "Phai Server"
    } else {
        "Phai Desktop"
    }
}

/// The title's second line, or what is wrong in its place (in amber).
fn line_or_note(live: &mut Live, s: &Setup) {
    if s.note.is_empty() {
        live.hidden.insert("note".into());
    } else {
        live.hidden.insert("line".into());
        live.text.insert("note".into(), s.note.clone());
    }
}

/// Hides every control of `f` but those named in `shown`.
fn only(f: &Form, live: &mut Live, shown: &[&str]) {
    for c in f.controls {
        if !shown.contains(&c.id) {
            live.hidden.insert(c.id.into());
        }
    }
}

/// The form's state for the installer's page in `s`.
pub fn live(s: &Setup) -> Live {
    let f = form(s);
    let mut live = blank(s);
    match s.page {
        0 => {
            fill(f, &mut live, "title", &[("{edition}", edition())]);
            line_or_note(&mut live, s);
            // up to four disks, as water buttons: the one chosen lit (button:checked)
            for i in 0..4 {
                let (b, icon, name) = (format!("disk{i}"), format!("disk{i}_icon"), format!("disk{i}_name"));
                match s.disks.get(i) {
                    Some((_, shown)) => {
                        live.text.insert(name, shown.clone());
                        if s.chosen == Some(i) {
                            live.checked.insert(b);
                            live.checked.insert(icon);
                        }
                    }
                    None => {
                        live.hidden.extend([b, icon, name]);
                    }
                }
            }
            if !s.disks.is_empty() {
                live.hidden.insert("none".into());
            }
            if s.agreed {
                live.checked.insert("agree".into());
            }
            if !s.try_first {
                live.hidden.insert("try_first".into());
            }
            if !(s.chosen.is_some() && s.agreed) {
                live.off.insert("next".into());
            }
        }
        6 => {
            let m = if s.machine.is_empty() { "…" } else { s.machine.as_str() };
            fill(f, &mut live, "line", &[("{name}", m)]);
            line_or_note(&mut live, s);
            pick(f, &mut live, "lang", s.lang.min(1) as usize);
            pick(f, &mut live, "keys", s.thai_layout.min(1) as usize);
            live.edits.insert("machine".into(), Edit::new(s.machine.as_str()));
            live.focus = Some("machine".into());
            live.checked.insert("machine_label".into());
            let (tz, th, en) = ZONES[s.zone.min(ZONES.len() - 1)];
            live.text.insert("zone_name".into(), if s.lang == 1 { en } else { th }.into());
            live.text.insert("zone_tz".into(), tz.into());
            if s.machine_problem().is_some() {
                live.off.insert("next".into());
            }
        }
        4 => {
            line_or_note(&mut live, s);
            let ids = ["name", "login", "password", "again"];
            for (id, v) in ids.iter().zip([&s.full_name, &s.login, &s.password, &s.again]) {
                live.edits.insert((*id).into(), Edit::new(v.as_str()));
            }
            // the field typed in, and its label brighter (label.dim:checked)
            let field = s.field.min(ids.len() - 1);
            live.focus = Some(ids[field].into());
            live.checked.insert(format!("{}_label", ids[field]));
            if s.show {
                live.shown.insert("password".into());
                live.shown.insert("again".into());
            }
            if s.person_problem().is_some() {
                live.off.insert("start".into());
            }
        }
        1 => {
            let k = if s.fill > 0.0 {
                s.fill
            } else if s.total > 0 {
                s.done as f32 / s.total as f32
            } else {
                0.0
            };
            let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 0.0 };
            fill(f, &mut live, "pct", &[("{pct}", &((k * 100.0).round() as i32).to_string())]);
            live.text.insert("step".into(), s.step.clone());
            live.value.insert("bar".into(), k);
            live.phase = s.phase;
            fill(f, &mut live, "steps", &[("{done}", &s.done.to_string()), ("{total}", &s.total.to_string())]);
        }
        2 => {
            only(f, &mut live, &["ok", "done", "take_out", "then", "restart"]);
            fill(f, &mut live, "then", &[("{edition}", edition())]);
        }
        5 => {
            only(f, &mut live, &["ok", "already", "already_on", "press_restart", "over", "reinstall", "restart"]);
            fill(f, &mut live, "already", &[("{edition}", edition())]);
            fill(f, &mut live, "already_on", &[("{disk}", s.installed_on.as_deref().unwrap_or(""))]);
        }
        _ => {
            // what went wrong: its last five lines
            let last: Vec<&String> = s.error.iter().rev().take(5).rev().collect();
            let mut shown = vec!["error", "failed", "failed_line", "again"];
            let ids = ["error0", "error1", "error2", "error3", "error4"];
            for (id, l) in ids.iter().zip(&last) {
                live.text.insert((*id).into(), (*l).clone());
                shown.push(id);
            }
            only(f, &mut live, &shown);
        }
    }
    live
}

/// The page in the window's inside `r`, its buttons lit by `springs`.
pub fn draw(p: &mut dyn Painter, r: Rect, s: &Setup, springs: Option<&Springs>) {
    let f = form(s);
    let live = live(s);
    phai_surface::draw(p, f, shell::to_surface(r), &live, springs);
}

/// Where each control of the page is for the window's inside `r`, as main.rs presses them: the
/// passwords' eyes before their fields (they are inside them).
pub fn controls(r: Rect, s: &Setup) -> Vec<(Rect, Ctl)> {
    let f = form(s);
    let live = live(s);
    let rects = f.layout_live(shell::to_surface(r), &live);
    let at = |id: &str| f.controls.iter().position(|c| c.id == id).filter(|_| !live.hidden.contains(id)).map(|i| rects[i]);
    let back = |b: phai_surface::Rect| Rect::new(b.x, b.y, b.w, b.h);
    let one = |id: &str, k: Ctl| at(id).map(|b| (back(b), k));
    let mut v: Vec<(Rect, Ctl)> = Vec::new();
    match s.page {
        0 => {
            for i in 0..s.disks.len().min(4) {
                v.extend(one(&format!("disk{i}"), Ctl::Disk(i)));
            }
            v.extend(one("agree", Ctl::Agree));
            v.extend(one("try_first", Ctl::Try));
            v.extend(one("next", Ctl::Next));
        }
        6 => {
            if let Some(b) = at("lang") {
                v.extend(phai_surface::modern::segments(b, 2).into_iter().enumerate().map(|(k, s)| (back(s), Ctl::Lang(k as u8))));
            }
            v.extend(one("machine", Ctl::Field(MACHINE_FIELD)));
            v.extend(one("zone_back", Ctl::Zone(false)));
            v.extend(one("zone_next", Ctl::Zone(true)));
            if let Some(b) = at("keys") {
                v.extend(phai_surface::modern::segments(b, 2).into_iter().enumerate().map(|(k, s)| (back(s), Ctl::Layout(k as u8))));
            }
            v.extend(one("back", Ctl::Back));
            v.extend(one("next", Ctl::Next));
        }
        4 => {
            for id in ["password", "again"] {
                if let Some(b) = at(id) {
                    v.push((back(phai_surface::eye_rect(b)), Ctl::Eye));
                }
            }
            for (i, id) in ["name", "login", "password", "again"].iter().enumerate() {
                v.extend(one(id, Ctl::Field(i)));
            }
            v.extend(one("back", Ctl::Back));
            v.extend(one("start", Ctl::Start));
        }
        2 => v.extend(one("restart", Ctl::Restart)),
        5 => {
            v.extend(one("reinstall", Ctl::Reinstall));
            v.extend(one("restart", Ctl::Restart));
        }
        3 => v.extend(one("again", Ctl::Again)),
        _ => {}
    }
    v
}

/// The springs to light for the pointer at (x, y) in the window's inside `r`: the button under it.
pub fn hover_keys(r: Rect, s: &Setup, x: i32, y: i32) -> Vec<String> {
    form(s).hover_keys(shell::to_surface(r), &live(s), x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(page: u8) -> Setup {
        Setup {
            page,
            try_first: true,
            disks: vec![("/dev/sda".into(), "/dev/sda · 21.5 GB".into()), ("/dev/vdb".into(), "/dev/vdb · 8 GB".into())],
            machine: "office-1".into(),
            full_name: "รุ่ง".into(),
            login: "rung".into(),
            ..Setup::default()
        }
    }

    fn find(c: &[(Rect, Ctl)], k: Ctl) -> Rect {
        c.iter().find(|(_, x)| *x == k).map(|(b, _)| *b).unwrap_or_else(|| panic!("{k:?} in {c:?}"))
    }

    /// Each page's controls stand where shell.rs had them (window content 560 x 360).
    #[test]
    fn the_installer_s_pages_come_out_of_their_forms() {
        let r = Rect::new(360, 200, shell::SETUP_W, shell::SETUP_H);
        let next = Rect::new(r.right() - 164, r.bottom() - 54, 144, 34);
        let same = |a: Rect, b: Rect| (a.x, a.y, a.w, a.h) == (b.x, b.y, b.w, b.h);
        // the disk: two disks, the warning, try first, next
        let c = controls(r, &setup(0));
        assert!(same(find(&c, Ctl::Disk(1)), Rect::new(r.x + 20, r.y + 116 + 38, r.w - 40, 34)));
        assert!(same(find(&c, Ctl::Try), Rect::new(r.x + 20, r.bottom() - 54, 130, 34)));
        assert!(same(find(&c, Ctl::Next), next));
        assert!(!c.iter().any(|(_, k)| *k == Ctl::Disk(2)), "only the disks there are");
        let mut s = setup(0);
        s.try_first = false;
        assert!(!controls(r, &s).iter().any(|(_, k)| *k == Ctl::Try), "not from the installed machine");
        // this machine: the rows 44 apart from 92, the choices in their pills
        let rows: Vec<Rect> = (0..4).map(|k| Rect::new(r.x + 170, r.y + 92 + k * 44, r.w - 194, 34)).collect();
        let c = controls(r, &setup(6));
        assert!(same(find(&c, Ctl::Field(MACHINE_FIELD)), rows[1]));
        assert!(same(find(&c, Ctl::Zone(false)), Rect::new(rows[2].x, rows[2].y, 34, 34)));
        assert!(same(find(&c, Ctl::Zone(true)), Rect::new(rows[2].right() - 34, rows[2].y, 34, 34)));
        let thai = find(&c, Ctl::Lang(0));
        assert!(same(thai, Rect::new(rows[0].x + 2, rows[0].y + 2, 118, 30)), "{thai:?}");
        assert!(find(&c, Ctl::Layout(1)).x > find(&c, Ctl::Layout(0)).x);
        // the person: the eyes first, in their fields
        let c = controls(r, &setup(4));
        assert_eq!((c[0].1, c[1].1), (Ctl::Eye, Ctl::Eye));
        for i in 0..4 {
            assert!(same(find(&c, Ctl::Field(i)), rows[i]));
        }
        assert!(rows[2].contains(c[0].0.x + 4, c[0].0.y + 4) && rows[3].contains(c[1].0.x + 4, c[1].0.y + 4));
        assert!(same(find(&c, Ctl::Start), next));
        // the end's buttons
        assert!(same(find(&controls(r, &setup(2)), Ctl::Restart), next));
        let c = controls(r, &setup(5));
        assert!(same(find(&c, Ctl::Reinstall), Rect::new(r.x + 20, r.bottom() - 54, 150, 34)) && same(find(&c, Ctl::Restart), next));
        assert!(same(find(&controls(r, &setup(3)), Ctl::Again), next));
        assert!(controls(r, &setup(1)).is_empty(), "nothing to press while installing");
    }

    /// What each page shows follows the installer's state and language.
    #[test]
    fn the_pages_follow_the_installer() {
        // the disk: the one chosen lit, next off until a disk is chosen and the warning ticked
        let mut s = setup(0);
        let l = live(&s);
        assert!(l.off.contains("next") && l.hidden.contains("disk2") && l.hidden.contains("none") && !l.checked.contains("disk0"));
        assert!(l.text["title"].contains("Phai Desktop") || l.text["title"].contains("Phai Server"));
        s.chosen = Some(1);
        s.agreed = true;
        let l = live(&s);
        assert!(!l.off.contains("next") && l.checked.contains("disk1") && l.checked.contains("agree"));
        s.disks.clear();
        assert!(!live(&s).hidden.contains("none"), "no disk: says so");
        // this machine: the name in the line, the zone in the language chosen, a bad name stops it
        let mut s = setup(6);
        s.lang = 1;
        s.zone = 6;
        let l = live(&s);
        assert!(l.text["line"].contains("\\\\office-1") && l.text["line"].contains("office-1.local") && l.text["line"].starts_with("Other"), "{}", l.text["line"]);
        assert_eq!((l.text["zone_name"].as_str(), l.text["zone_tz"].as_str()), ("Singapore", "Asia/Singapore"));
        assert_eq!(l.chosen_index("lang"), Some(1));
        assert_eq!(l.combos["keys"].items, ["Kedmanee", "Pattachote"], "the keyboards' names in English");
        s.machine = "ไผ่".into();
        let l = live(&s);
        assert!(l.off.contains("next"));
        s.note = "Only English letters".into();
        let l = live(&s);
        assert!(l.hidden.contains("line") && l.text["note"] == "Only English letters");
        // the person: the field typed in, the passwords shown together
        let mut s = setup(4);
        s.field = 2;
        s.show = true;
        let l = live(&s);
        assert_eq!(l.focus.as_deref(), Some("password"));
        assert!(l.checked.contains("password_label") && l.shown.contains("password") && l.shown.contains("again"));
        assert!(l.off.contains("start"), "no password yet");
        // installing: the percent, the bar, the steps; a fill that is not a number goes by the steps
        let mut s = setup(1);
        (s.done, s.total) = (9, 17);
        let l = live(&s);
        assert_eq!((l.text["pct"].as_str(), l.text["steps"].as_str()), ("53%", "ขั้นที่ 9 จาก 17"));
        s.fill = f32::NAN;
        let l = live(&s);
        assert_eq!((l.text["pct"].as_str(), l.value["bar"]), ("53%", 9.0 / 17.0));
        (s.done, s.total) = (0, 0);
        assert_eq!(live(&s).text["pct"], "0%", "nothing to go by");
        // the end: each its own words; failed shows the last five lines
        let l = live(&setup(2));
        assert!(!l.hidden.contains("done") && l.hidden.contains("failed") && l.hidden.contains("again"));
        let mut s = setup(5);
        s.installed_on = Some("/dev/sda".into());
        let l = live(&s);
        assert!(l.text["already_on"].ends_with("/dev/sda") && !l.hidden.contains("reinstall"));
        let mut s = setup(3);
        s.error = (0..8).map(|i| format!("line {i}")).collect();
        let l = live(&s);
        assert_eq!((l.text["error0"].as_str(), l.text["error4"].as_str()), ("line 3", "line 7"));
        assert!(l.hidden.contains("restart") && !l.hidden.contains("again"));
    }
}
