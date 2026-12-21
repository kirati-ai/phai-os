//! The installer window ติดตั้งไผ่ (ด7), its pages out of Phai Studio, in the owner's order (2026-12-21:
//! "เลือกภาษา --> เลือก disk -> สร้าง user -> ติดตั้ง"): setup_machine.phf (the language, with the Thai
//! keyboard and the time zone), setup_disk.phf (the disk), setup_person.phf (who uses it, and the
//! machine's name), setup_progress.phf (installing) and setup_end.phf (installed, already installed,
//! failed, or cancelling asked from the disk page), each a form for Phai OS
//! in desktop.css's look, laid out and drawn by phai-surface (the owner, 2026-12-08: "ทุกอย่าง
//! ต้องออกจาก phai studio ทั้งหมด"). They were drawn in shell.rs's code first (`draw_setup`,
//! `setup_controls`, `setup_rows`).
//!
//! The language is chosen once: back from the disk page is ยกเลิกการติดตั้ง, which asks, then restarts
//! the machine (the owner, 2026-12-21: "ถ้า back กลับ ถึงหน้าเลือกภาษา หมายถึงยกเลิกการติดตั้ง ต้อง boot ใหม่").
//!
//! The installer speaks the language chosen on its first page ([`Setup::lang`]), not the
//! desktop's: each form's words from its `.en.phs` when English. Words in {braces} in a form are
//! filled here (the edition, the machine's name, the disk, the percent). What the pages show comes
//! from [`shell::Setup`], which main.rs keeps and changes; this file turns it into the page's form
//! state and says where each control is (`Ctl`) for main.rs's press, cursor and damage.

use crate::canvas::Rect;
use crate::shell::{self, Caret, Ctl, Setup, MACHINE_FIELD, ZONES};
use phai_input::Press;
use phai_surface::edit::Edit;
use phai_surface::{EditKey, Form, Live, Painter, Springs};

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
    // at its designed size in the middle when the window is larger (the installer filling the screen on
    // the CD: main.rs's `content`, shell::installing_area); the same as before in a window its own size
    let mut live = Live { centred: true, ..Live::default() };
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

/// The edition being installed, as the pages name it: its Thai name in Thai, its English one in
/// English (the owner, 2026-12-10: Thai first).
fn edition(s: &Setup) -> &'static str {
    match (shell::server(), s.lang == 1) {
        (true, false) => "เซิร์ฟเวอร์ไผ่",
        (true, true) => "Phai Server",
        (false, false) => "เดสก์ท็อปไผ่",
        (false, true) => "Phai Desktop",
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
            fill(f, &mut live, "title", &[("{edition}", edition(s))]);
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
            if !(s.chosen.is_some() && s.agreed) {
                live.off.insert("next".into());
            }
        }
        6 => {
            // the title in both languages (the form's own), the rest in the one chosen
            line_or_note(&mut live, s);
            pick(f, &mut live, "lang", s.lang.min(1) as usize);
            pick(f, &mut live, "keys", s.thai_layout.min(1) as usize);
            let (tz, th, en) = ZONES[s.zone.min(ZONES.len() - 1)];
            live.text.insert("zone_name".into(), if s.lang == 1 { en } else { th }.into());
            live.text.insert("zone_tz".into(), tz.into());
            if !s.try_first {
                live.hidden.insert("try_first".into());
            }
        }
        4 => {
            line_or_note(&mut live, s);
            for (f, id) in PERSON_IDS.iter().enumerate() {
                live.edits.insert((*id).into(), edit_of(s, f));
            }
            // the field typed in, and its label brighter (label.dim:checked)
            let field = s.field.min(PERSON_IDS.len() - 1);
            live.focus = Some(PERSON_IDS[field].into());
            live.checked.insert(format!("{}_label", PERSON_IDS[field]));
            if s.show {
                live.shown.insert("password".into());
                live.shown.insert("again".into());
            }
            if s.person_problem().is_some() || s.machine_problem().is_some() {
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
            // the part of four and its name in the installer's language (hidden until phai-install says one)
            let (p, of) = s.part;
            if p >= 1 && p <= of {
                let name = phai_install::install::PARTS.iter().find(|(en, _)| *en == s.part_name).map(|(en, th)| if s.lang == 1 { *en } else { *th }).unwrap_or(s.part_name.as_str());
                fill(f, &mut live, "steps", &[("{part}", &p.to_string()), ("{parts}", &of.to_string()), ("{name}", name)]);
            } else {
                live.hidden.insert("steps".into());
            }
            // what is being installed: a package, a package's work, one of Phai's programs, or nothing
            let own = s.doing_own && matches!(&s.doing, Some((_, of, _)) if *of > 0);
            if !own {
                live.hidden.insert("doing_own".into());
            }
            match &s.doing {
                Some((n, of, name)) if own => {
                    fill(f, &mut live, "doing_own", &[("{n}", &n.to_string()), ("{total}", &of.to_string()), ("{name}", name)]);
                    live.hidden.insert("doing".into());
                    live.hidden.insert("doing_after".into());
                }
                Some((n, of, name)) if *of > 0 => {
                    fill(f, &mut live, "doing", &[("{n}", &n.to_string()), ("{total}", &of.to_string()), ("{name}", name)]);
                    live.hidden.insert("doing_after".into());
                }
                Some((_, _, name)) => {
                    fill(f, &mut live, "doing_after", &[("{name}", name)]);
                    live.hidden.insert("doing".into());
                }
                None => {
                    live.hidden.insert("doing".into());
                    live.hidden.insert("doing_after".into());
                }
            }
        }
        2 => {
            only(f, &mut live, &["ok", "done", "take_out", "then", "restart"]);
            fill(f, &mut live, "then", &[("{edition}", edition(s))]);
        }
        5 => {
            only(f, &mut live, &["ok", "already", "already_on", "press_restart", "over", "reinstall", "restart"]);
            fill(f, &mut live, "already", &[("{edition}", edition(s))]);
            fill(f, &mut live, "already_on", &[("{disk}", s.installed_on.as_deref().unwrap_or(""))]);
        }
        7 => only(f, &mut live, &["ask", "cancel_title", "cancel_line", "cancel_restart", "cancel_later", "stay", "restart"]),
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

/// What a press did to the installer's pages ([`go`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    /// Done here (a page changed, or a choice made), or nothing to do on this page.
    Done,
    /// Restart pressed when asked to cancel: main.rs restarts the machine (nothing was written).
    Cancelled,
    /// Not a page's move: main.rs does it (try, start, restart after installing, a field, the eye...).
    Main,
}

/// The installer's pages in the owner's order (2026-12-21: "เลือกภาษา --> เลือก disk -> สร้าง user ->
/// ติดตั้ง"): the language (6), then Phai already installed (5) or the disk (0), then the person
/// (4). The language is chosen once: back from the disk page is ยกเลิกการติดตั้ง, which asks first
/// (7) and, confirmed, restarts the machine ("ถ้า back กลับ ถึงหน้าเลือกภาษา หมายถึงยกเลิกการติดตั้ง ต้อง boot
/// ใหม่"); from the person back to the disk as always. Installing (1) and its end take none of these.
pub fn go(s: &mut Setup, ctl: Ctl) -> Went {
    let page = s.page;
    match ctl {
        Ctl::Lang(l) if page == 6 => {
            s.lang = l.min(1);
            s.note.clear();
        }
        Ctl::Zone(on) if page == 6 => {
            let n = ZONES.len();
            s.zone = if on { (s.zone + 1) % n } else { (s.zone + n - 1) % n };
        }
        Ctl::Next if page == 6 => {
            s.page = if s.installed_on.is_some() { 5 } else { 0 };
            s.note.clear();
        }
        Ctl::Disk(i) if page == 0 && i < s.disks.len() => s.chosen = Some(i),
        Ctl::Agree if page == 0 => s.agreed = !s.agreed,
        Ctl::Next if page == 0 && s.chosen.is_some() && s.agreed => {
            s.page = 4;
            s.field = 0;
            s.note.clear();
        }
        Ctl::Cancel if page == 0 => s.page = 7,
        Ctl::Back if page == 4 => {
            s.page = 0;
            s.field = 0;
            s.note.clear();
        }
        Ctl::Stay if page == 7 => s.page = 0,
        Ctl::Restart if page == 7 => return Went::Cancelled,
        Ctl::Lang(_) | Ctl::Zone(_) | Ctl::Next | Ctl::Disk(_) | Ctl::Agree | Ctl::Cancel | Ctl::Back | Ctl::Stay => {}
        _ => return Went::Main,
    }
    Went::Done
}

/// The ids of the person's page's fields, in `Setup::field`'s order: the machine's name last
/// ([`MACHINE_FIELD`]).
const PERSON_IDS: [&str; 5] = ["name", "login", "password", "again", "machine"];

/// The field the keyboard is in.
fn field_of(s: &Setup) -> (usize, &'static str) {
    let f = s.field.min(PERSON_IDS.len() - 1);
    (f, PERSON_IDS[f])
}

/// Field `f`'s box as Studio's text box has it: its words, with the caret and the choice where
/// they were left; at the end when none was kept or it no longer stands on the words (a name
/// changed by the program, or shortened).
pub fn edit_of(s: &Setup, f: usize) -> Edit {
    let text = s.field_str(f);
    let mut e = Edit::new(text);
    let on = |i: usize| i <= text.len() && text.is_char_boundary(i);
    if let Some(c) = s.carets.get(f).copied().flatten() {
        if on(c.at) && c.anchor.is_none_or(on) && on(c.top) {
            (e.caret, e.anchor, e.top) = (c.at, c.anchor, c.top);
        }
    }
    e
}

/// Box `e` kept as field `f`: its words and its caret.
fn keep(s: &mut Setup, f: usize, e: &Edit) {
    let t = s.field_text(f);
    if *t != e.text {
        t.clone_from(&e.text);
        s.note.clear();
    }
    if let Some(c) = s.carets.get_mut(f) {
        *c = Some(Caret { at: e.caret, anchor: e.anchor, top: e.top });
    }
}

/// The letter field `f` keeps for `c` typed (a name's letters made small), None when it takes no
/// such letter: the login name a-z 0-9 - _, the machine's name a-z 0-9 - (RFC 1123), the others
/// any letter that is not a control.
pub fn takes(f: usize, c: char) -> Option<char> {
    let c = if f == 1 || f == MACHINE_FIELD { c.to_ascii_lowercase() } else { c };
    let ok = match f {
        1 => c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_',
        MACHINE_FIELD => c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-',
        _ => !c.is_control(),
    };
    ok.then_some(c)
}

/// The most field `f` holds: the full name 64 letters, the login name 32, the machine's name 63
/// (a DNS label), a password 128.
pub fn most(f: usize) -> usize {
    match f {
        0 => 64,
        1 => 32,
        MACHINE_FIELD => 63,
        _ => 128,
    }
}

/// The keyboard arrives in field `f` (Tab, the arrows, Enter): all its words chosen, so what is
/// typed replaces them, as Studio's `Form::tab` does.
fn arrive(s: &mut Setup, f: usize) {
    s.field = f;
    let len = s.field_str(f).len();
    let top = edit_of(s, f).top;
    s.carets[f] = Some(Caret { at: len, anchor: (len > 0).then_some(0), top });
}

/// A key for the field the keyboard is in, through Studio's text box (`Form::type_key`): the
/// caret, Ctrl+A, Home, End, Delete and the arrows as in every box; a letter the field does not
/// take, or one past its most, changes nothing. True when the box took the key.
pub fn type_key(p: &mut dyn Painter, r: Rect, s: &mut Setup, k: EditKey) -> bool {
    if s.page != 4 {
        return false;
    }
    let (f, id) = field_of(s);
    let k = match k {
        EditKey::Char(c) => match takes(f, c) {
            Some(c) => EditKey::Char(c),
            None => return true,
        },
        EditKey::Enter => return false,
        k => k,
    };
    let mut live = live(s);
    live.focus = Some(id.into());
    if !form(s).type_key(p, shell::to_surface(r), &mut live, k) {
        return false;
    }
    let Some(e) = live.edits.get(id) else { return false };
    if e.text.chars().count() > most(f) {
        return true;
    }
    keep(s, f, e);
    true
}

/// A click in field `ctl`'s box at (x, y): the keyboard there and the caret where it landed
/// (Studio's `Form::click_text`).
pub fn click_field(p: &mut dyn Painter, r: Rect, s: &mut Setup, x: i32, y: i32) {
    if s.page != 4 {
        return;
    }
    let (f, id) = field_of(s);
    let mut live = live(s);
    if form(s).click_text(p, shell::to_surface(r), &mut live, x, y) && live.focus.as_deref() == Some(id) {
        if let Some(e) = live.edits.get(id) {
            keep(s, f, e);
        }
    }
}

/// The box's own key for `press` (Ctrl held: `ctrl`), in Studio's way of typing: a letter,
/// Backspace, Delete, ← →, Home, End, Ctrl+A to choose all.
pub fn edit_key(press: Option<Press>, ctrl: bool) -> Option<EditKey> {
    use phai_input::{KEY_BACKSPACE, KEY_DELETE, KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT};
    /// The A key (Linux input-event-codes.h).
    const KEY_A: u16 = 30;
    match press? {
        Press::Char(c) if !c.is_control() && !ctrl => Some(EditKey::Char(c)),
        Press::Key(KEY_A) if ctrl => Some(EditKey::SelectAll),
        Press::Key(KEY_BACKSPACE) => Some(EditKey::Backspace),
        Press::Key(KEY_DELETE) => Some(EditKey::Delete),
        Press::Key(KEY_LEFT) => Some(EditKey::Left),
        Press::Key(KEY_RIGHT) => Some(EditKey::Right),
        Press::Key(KEY_HOME) => Some(EditKey::Home),
        Press::Key(KEY_END) => Some(EditKey::End),
        _ => None,
    }
}

/// A key on the installer's language page or person page, the window's inside `r`. The field's
/// own keys go to its box ([`type_key`]); Tab, ↑ ↓ and Enter go between the person's fields
/// (each arrived in all chosen), Esc goes back to the disk; on the language page ↑ ↓ step
/// through the zones and ← → choose the language. What main.rs is to do after: a control
/// pressed (the zone, the language, start).
pub fn key(p: &mut dyn Painter, r: Rect, s: &mut Setup, press: Option<Press>, shift: bool, ctrl: bool) -> Option<Ctl> {
    use phai_input::{KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_RIGHT, KEY_TAB, KEY_UP};
    if s.page == 6 {
        return match press {
            Some(Press::Key(k @ (KEY_UP | KEY_DOWN))) => Some(Ctl::Zone(k == KEY_DOWN)),
            Some(Press::Key(KEY_LEFT)) => Some(Ctl::Lang(0)),
            Some(Press::Key(KEY_RIGHT)) => Some(Ctl::Lang(1)),
            _ => None,
        };
    }
    if let Some(k) = edit_key(press, ctrl) {
        type_key(p, r, s, k);
        return None;
    }
    if s.page != 4 {
        return None;
    }
    let n = PERSON_IDS.len();
    let f = s.field.min(n - 1);
    match press {
        Some(Press::Key(KEY_TAB)) if shift => arrive(s, (f + n - 1) % n),
        Some(Press::Key(KEY_TAB | KEY_DOWN)) => arrive(s, (f + 1) % n),
        Some(Press::Key(KEY_UP)) if f > 0 => arrive(s, f - 1),
        Some(Press::Key(KEY_ENTER)) if f + 1 < n => arrive(s, f + 1),
        Some(Press::Key(KEY_ENTER)) => return Some(Ctl::Start),
        Some(Press::Key(KEY_ESC)) => {
            go(s, Ctl::Back);
        }
        _ => {}
    }
    None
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
            v.extend(one("cancel", Ctl::Cancel));
            v.extend(one("next", Ctl::Next));
        }
        6 => {
            if let Some(b) = at("lang") {
                v.extend(phai_surface::modern::segments(b, 2).into_iter().enumerate().map(|(k, s)| (back(s), Ctl::Lang(k as u8))));
            }
            if let Some(b) = at("keys") {
                v.extend(phai_surface::modern::segments(b, 2).into_iter().enumerate().map(|(k, s)| (back(s), Ctl::Layout(k as u8))));
            }
            v.extend(one("zone_back", Ctl::Zone(false)));
            v.extend(one("zone_next", Ctl::Zone(true)));
            v.extend(one("try_first", Ctl::Try));
            v.extend(one("next", Ctl::Next));
        }
        4 => {
            for id in ["password", "again"] {
                if let Some(b) = at(id) {
                    v.push((back(phai_surface::eye_rect(b)), Ctl::Eye));
                }
            }
            for (i, id) in PERSON_IDS.iter().enumerate() {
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
        7 => {
            v.extend(one("stay", Ctl::Stay));
            v.extend(one("restart", Ctl::Restart));
        }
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

    /// The installer filling the screen on the CD (the owner, 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close หน้าต่างออก"):
    /// on every page its controls stand where they stand in a window of the form's own size in the middle
    /// of the screen, at 1024 x 768, 1920 x 1080 and a screen smaller than the form.
    #[test]
    fn the_installer_filling_the_screen_keeps_its_page_in_the_middle() {
        for (w, h) in [(1024, 768), (1920, 1080), (1280, 800)] {
            let screen = shell::installing_area(w, h);
            assert_eq!((screen.x, screen.y, screen.w, screen.h), (0, shell::menubar_h(), w, h - shell::menubar_h()));
            let mid = Rect::new((w - shell::SETUP_W) / 2, screen.y + (screen.h - shell::SETUP_H) / 2, shell::SETUP_W, shell::SETUP_H);
            for page in [6, 0, 4, 1, 2, 3, 5, 7] {
                let s = setup(page);
                let a: Vec<_> = controls(screen, &s).into_iter().map(|(b, k)| ((b.x, b.y, b.w, b.h), k)).collect();
                let b: Vec<_> = controls(mid, &s).into_iter().map(|(b, k)| ((b.x, b.y, b.w, b.h), k)).collect();
                assert_eq!(a, b, "page {page} at {w}x{h}");
            }
        }
        // a screen smaller than the form: still laid out inside it, nothing negative
        let small = shell::installing_area(500, 300);
        for (b, k) in controls(small, &setup(6)) {
            assert!(b.w >= 0 && b.h >= 0 && b.x >= 0, "{k:?} {b:?}");
        }
        assert_eq!(shell::installing_area(0, 0).h, 0);
    }

    /// Each page's controls stand where the forms put them (window content 560 x 360).
    #[test]
    fn the_installer_s_pages_come_out_of_their_forms() {
        let r = Rect::new(360, 200, shell::SETUP_W, shell::SETUP_H);
        let next = Rect::new(r.right() - 164, r.bottom() - 54, 144, 34);
        let same = |a: Rect, b: Rect| (a.x, a.y, a.w, a.h) == (b.x, b.y, b.w, b.h);
        // the language: three rows 44 apart from 92 (the language, the Thai keyboard, the zone),
        // ลองใช้ก่อน from the CD, next; nothing to go back to
        let rows: Vec<Rect> = (0..3).map(|k| Rect::new(r.x + 170, r.y + 92 + k * 44, r.w - 194, 34)).collect();
        let c = controls(r, &setup(6));
        let thai = find(&c, Ctl::Lang(0));
        assert!(same(thai, Rect::new(rows[0].x + 2, rows[0].y + 2, 118, 30)), "{thai:?}");
        assert!(find(&c, Ctl::Lang(1)).x > thai.x);
        assert!(rows[1].contains(find(&c, Ctl::Layout(1)).x, find(&c, Ctl::Layout(1)).y) && find(&c, Ctl::Layout(1)).x > find(&c, Ctl::Layout(0)).x);
        assert!(same(find(&c, Ctl::Zone(false)), Rect::new(rows[2].x, rows[2].y, 34, 34)));
        assert!(same(find(&c, Ctl::Zone(true)), Rect::new(rows[2].right() - 34, rows[2].y, 34, 34)));
        assert!(same(find(&c, Ctl::Try), Rect::new(r.x + 20, r.bottom() - 54, 130, 34)));
        assert!(same(find(&c, Ctl::Next), next));
        assert!(!c.iter().any(|(_, k)| matches!(k, Ctl::Back | Ctl::Cancel | Ctl::Field(_))), "chosen once: no way back to it, no field");
        let mut s = setup(6);
        s.try_first = false;
        assert!(!controls(r, &s).iter().any(|(_, k)| *k == Ctl::Try), "not from the installed machine");
        // the disk: two disks, the warning, cancel, next
        let c = controls(r, &setup(0));
        assert!(same(find(&c, Ctl::Disk(1)), Rect::new(r.x + 20, r.y + 116 + 38, r.w - 40, 34)));
        assert!(same(find(&c, Ctl::Cancel), Rect::new(r.x + 20, r.bottom() - 54, 170, 34)));
        assert!(same(find(&c, Ctl::Next), next));
        assert!(!c.iter().any(|(_, k)| matches!(k, Ctl::Disk(2) | Ctl::Try | Ctl::Back)), "only the disks there are; cancel, not back");
        // the person: five rows 42 apart from 80, the machine's name last; the eyes first, in their fields
        let rows: Vec<Rect> = (0..5).map(|k| Rect::new(r.x + 170, r.y + 80 + k * 42, r.w - 194, 34)).collect();
        let c = controls(r, &setup(4));
        assert_eq!((c[0].1, c[1].1), (Ctl::Eye, Ctl::Eye));
        for i in 0..5 {
            assert!(same(find(&c, Ctl::Field(i)), rows[i]), "{i}");
        }
        assert_eq!(MACHINE_FIELD, 4);
        assert!(rows[2].contains(c[0].0.x + 4, c[0].0.y + 4) && rows[3].contains(c[1].0.x + 4, c[1].0.y + 4));
        assert!(same(find(&c, Ctl::Start), next) && same(find(&c, Ctl::Back), Rect::new(r.x + 20, r.bottom() - 54, 120, 34)));
        assert!(rows[4].bottom() + 8 <= next.y, "the last field above the buttons");
        // the end's buttons
        assert!(same(find(&controls(r, &setup(2)), Ctl::Restart), next));
        let c = controls(r, &setup(5));
        assert!(same(find(&c, Ctl::Reinstall), Rect::new(r.x + 20, r.bottom() - 54, 150, 34)) && same(find(&c, Ctl::Restart), next));
        assert!(same(find(&controls(r, &setup(3)), Ctl::Again), next));
        // asked to cancel: keep installing, or restart
        let c = controls(r, &setup(7));
        assert_eq!(c.iter().map(|(_, k)| *k).collect::<Vec<_>>(), [Ctl::Stay, Ctl::Restart]);
        assert!(same(find(&c, Ctl::Stay), Rect::new(r.x + 20, r.bottom() - 54, 150, 34)) && same(find(&c, Ctl::Restart), next));
        assert!(controls(r, &setup(1)).is_empty(), "nothing to press while installing");
    }

    /// The owner's order (2026-12-21: "เลือกภาษา --> เลือก disk -> สร้าง user -> ติดตั้ง"): the language
    /// first, the disk, the person; the language chosen once (back from the disk asks to cancel, and
    /// only a restart cancels: "ถ้า back กลับ ถึงหน้าเลือกภาษา หมายถึงยกเลิกการติดตั้ง ต้อง boot ใหม่");
    /// nothing moves while installing.
    #[test]
    fn language_then_disk_then_person() {
        let mut s = setup(6);
        s.chosen = None;
        // the language: English at once, the zone steps both ways around
        assert_eq!(go(&mut s, Ctl::Lang(1)), Went::Done);
        assert_eq!(s.lang, 1);
        go(&mut s, Ctl::Zone(false));
        assert_eq!(s.zone, ZONES.len() - 1);
        go(&mut s, Ctl::Zone(true));
        assert_eq!(s.zone, 0);
        // nothing of the other pages here
        for c in [Ctl::Disk(0), Ctl::Agree, Ctl::Back, Ctl::Cancel, Ctl::Stay] {
            go(&mut s, c);
        }
        assert_eq!((s.page, s.chosen, s.agreed), (6, None, false));
        assert_eq!(go(&mut s, Ctl::Next), Went::Done);
        assert_eq!(s.page, 0, "then the disk");
        // the disk: next only with a disk chosen and the warning ticked; a disk not there is not chosen
        go(&mut s, Ctl::Next);
        go(&mut s, Ctl::Disk(9));
        assert_eq!((s.page, s.chosen), (0, None));
        go(&mut s, Ctl::Disk(1));
        go(&mut s, Ctl::Next);
        assert_eq!(s.page, 0, "the warning not ticked");
        go(&mut s, Ctl::Agree);
        // the language cannot be changed from here
        go(&mut s, Ctl::Lang(0));
        assert_eq!(s.lang, 1);
        // back from the disk: asks to cancel; keep installing returns to the disk as it was
        go(&mut s, Ctl::Back);
        assert_eq!(s.page, 0, "no Back on the disk page");
        go(&mut s, Ctl::Cancel);
        assert_eq!(s.page, 7, "asked first");
        assert_eq!(go(&mut s, Ctl::Stay), Went::Done);
        assert_eq!((s.page, s.chosen, s.agreed, s.lang), (0, Some(1), true, 1));
        // asked, then Restart: cancelled (main.rs restarts; nothing written)
        go(&mut s, Ctl::Cancel);
        assert_eq!(go(&mut s, Ctl::Restart), Went::Cancelled);
        assert_eq!(s.page, 7);
        go(&mut s, Ctl::Stay);
        // on to the person, and back to the disk as always
        go(&mut s, Ctl::Next);
        assert_eq!((s.page, s.field), (4, 0));
        go(&mut s, Ctl::Cancel);
        assert_eq!(s.page, 4, "cancel is the disk page's");
        s.note = "x".into();
        go(&mut s, Ctl::Back);
        assert_eq!((s.page, s.note.as_str()), (0, ""));
        // Esc on the person's page: back to the disk too
        go(&mut s, Ctl::Next);
        press(&mut s, &[k(phai_input::KEY_ESC)]);
        assert_eq!(s.page, 0);
        // Restart elsewhere (installed, already installed) and Start are main.rs's; while installing
        // nothing moves
        let mut s = setup(2);
        assert_eq!(go(&mut s, Ctl::Restart), Went::Main);
        let mut s = setup(1);
        for c in [Ctl::Back, Ctl::Cancel, Ctl::Next, Ctl::Stay, Ctl::Lang(1)] {
            go(&mut s, c);
        }
        assert_eq!((s.page, s.lang), (1, 0));
        // Phai already on a disk: said after the language, in it
        let mut s = setup(6);
        s.installed_on = Some("/dev/sda".into());
        go(&mut s, Ctl::Lang(1));
        go(&mut s, Ctl::Next);
        assert_eq!(s.page, 5);
        assert!(live(&s).designed(form(&s).get("reinstall").unwrap()) == "Install again");
    }

    /// Each page speaks the language chosen on the first: every control's words English after English,
    /// Thai after Thai; the first page's title in both until then and after.
    #[test]
    fn the_pages_speak_the_language_chosen() {
        let thai = |t: &str| t.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
        for page in [6u8, 0, 4, 1, 2, 3, 5, 7] {
            for lang in [0u8, 1] {
                let mut s = setup(page);
                s.lang = lang;
                s.full_name = "Rung".into();
                let l = live(&s);
                let f = form(&s);
                for c in f.controls.iter().filter(|c| !l.hidden.contains(c.id) && matches!(c.kind, phai_surface::Kind::Label | phai_surface::Kind::Button | phai_surface::Kind::Check)) {
                    let words = l.text.get(c.id).cloned().unwrap_or_else(|| l.designed(c).to_string());
                    // the language's own name stays in its own script; the first page's title and its
                    // language label are in both
                    let both = page == 6 && matches!(c.id, "title" | "lang_label");
                    if both {
                        assert!(thai(&words) && words.contains("anguage"), "{page} {}: {words}", c.id);
                    } else if lang == 1 {
                        assert!(!thai(&words), "page {page} {}: {words:?} in English", c.id);
                    } else if !words.is_empty() && !words.chars().all(|c| c.is_ascii_punctuation() || c.is_ascii_digit() || c.is_whitespace()) && !matches!(c.id, "zone_tz" | "error0" | "error1" | "error2" | "error3" | "error4" | "disk0_name" | "disk1_name") {
                        assert!(thai(&words), "page {page} {}: {words:?} in Thai", c.id);
                    }
                }
            }
        }
        // the title of the first page is the same in both (nobody has chosen yet)
        let (mut th, mut en) = (setup(6), setup(6));
        en.lang = 1;
        th.lang = 0;
        let f = form(&th);
        let (a, b) = (live(&th).designed(f.get("title").unwrap()).to_string(), live(&en).designed(f.get("title").unwrap()).to_string());
        assert!(a.contains("เลือกภาษา") && a.contains("Choose your language") && b.contains("เลือกภาษา") && b.contains("Choose your language"), "{a} / {b}");
    }

    /// Presses `keys` on the installer at `s` (a window's inside 560 x 360), as main.rs does.
    fn press(s: &mut Setup, keys: &[(Option<Press>, bool, bool)]) -> Vec<Ctl> {
        let r = Rect::new(0, 0, shell::SETUP_W, shell::SETUP_H);
        let mut c = crate::canvas::Canvas::new(r.w as usize, r.h as usize);
        let mut look = crate::look(r.w as usize, r.h as usize);
        let mut p = shell::Surface { c: &mut c, look: &mut look };
        keys.iter().filter_map(|&(k, shift, ctrl)| key(&mut p, r, s, k, shift, ctrl)).collect()
    }

    fn ch(c: char) -> (Option<Press>, bool, bool) {
        (Some(Press::Char(c)), false, false)
    }

    fn k(code: u16) -> (Option<Press>, bool, bool) {
        (Some(Press::Key(code)), false, false)
    }

    const CTRL_A: (Option<Press>, bool, bool) = (Some(Press::Key(30)), false, true);

    /// The machine's name is Studio's text box: Ctrl+A then typing replaces it (found on QEMU on
    /// 2026-12-10: "phai-serveroffice-srv"), Home, End, ← → and Delete move and take where the
    /// caret is, the choice is the form's (drawn by phai-surface), and only a-z 0-9 - up to 63.
    #[test]
    fn the_machine_s_name_is_a_studio_text_box() {
        let mut s = setup(4);
        s.field = MACHINE_FIELD;
        s.machine = "phai-server".into();
        press(&mut s, &[CTRL_A]);
        assert_eq!(live(&s).edits["machine"].selection(), Some((0, 11)), "all of it chosen, drawn by the form");
        let typed: Vec<_> = "office-srv".chars().map(ch).collect();
        press(&mut s, &typed);
        assert_eq!(s.machine, "office-srv");
        assert_eq!(live(&s).edits["machine"].selection(), None);
        // Home, then Delete takes the first letter; End, then a letter at the end
        press(&mut s, &[k(phai_input::KEY_HOME), k(phai_input::KEY_DELETE), k(phai_input::KEY_END), ch('2')]);
        assert_eq!(s.machine, "ffice-srv2");
        // ← and a letter inside; Backspace before the caret
        press(&mut s, &[k(phai_input::KEY_LEFT), k(phai_input::KEY_LEFT), ch('x'), k(phai_input::KEY_BACKSPACE), k(phai_input::KEY_BACKSPACE)]);
        assert_eq!(s.machine, "ffice-sv2");
        assert_eq!(live(&s).edits["machine"].caret, "ffice-s".len());
        // capitals made small; a space, a Thai letter, an underscore are not a name's
        press(&mut s, &[k(phai_input::KEY_HOME), ch('O'), ch(' '), ch('ก'), ch('_')]);
        assert_eq!(s.machine, "office-sv2");
        // Ctrl+A then a letter it does not take: the name stays, still chosen
        press(&mut s, &[CTRL_A, ch('!')]);
        assert_eq!(s.machine, "office-sv2");
        assert_eq!(live(&s).edits["machine"].selection(), Some((0, 10)));
        // then Delete empties it
        press(&mut s, &[k(phai_input::KEY_DELETE)]);
        assert!(s.machine.is_empty());
        assert_eq!(live(&s).edits["machine"].selection(), None);
        // 63 at most, also when typed fast; one more changes nothing
        let long: Vec<_> = std::iter::repeat_n(ch('a'), 70).collect();
        press(&mut s, &long);
        assert_eq!(s.machine.len(), 63);
        // a name chosen all and typed over at its most: the new letter replaces all of it
        press(&mut s, &[CTRL_A, ch('b')]);
        assert_eq!(s.machine, "b");
        // the person's page's last field: Shift+Tab to the second password, Tab around to the name,
        // ↑ from the name stays, Enter on it installs
        press(&mut s, &[(Some(Press::Key(phai_input::KEY_TAB)), true, false)]);
        assert_eq!(s.field, 3);
        press(&mut s, &[k(phai_input::KEY_TAB), k(phai_input::KEY_TAB)]);
        assert_eq!(s.field, 0, "around to the name");
        press(&mut s, &[(Some(Press::Key(phai_input::KEY_TAB)), true, false)]);
        assert_eq!(s.field, MACHINE_FIELD);
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), [Ctl::Start]);
        assert_eq!((s.page, s.machine.as_str()), (4, "b"));
        // the language page takes no letters: ↑ ↓ step the zones, ← → choose the language
        let mut s = setup(6);
        let m = press(&mut s, &[ch('a'), k(phai_input::KEY_DOWN), k(phai_input::KEY_UP), k(phai_input::KEY_RIGHT), k(phai_input::KEY_LEFT), k(phai_input::KEY_TAB), k(phai_input::KEY_ESC)]);
        assert_eq!(m, [Ctl::Zone(true), Ctl::Zone(false), Ctl::Lang(1), Ctl::Lang(0)]);
        assert_eq!((s.page, s.machine.as_str()), (6, "office-1"));
    }

    /// The person's fields keep their rules, Tab, ↑ ↓ and Enter go between them as before (each
    /// arrived in all chosen, as Studio's Tab does), Enter on the last installs, Esc goes back.
    #[test]
    fn the_person_s_fields_are_studio_text_boxes() {
        let mut s = setup(4);
        s.full_name.clear();
        s.login.clear();
        // the name: Thai, up to 64 letters
        let thai: Vec<_> = "รุ่งโรจน์".chars().map(ch).collect();
        press(&mut s, &thai);
        assert_eq!(s.full_name, "รุ่งโรจน์");
        press(&mut s, &[k(phai_input::KEY_HOME), k(phai_input::KEY_DELETE)]);
        assert_eq!(s.full_name, "งโรจน์", "Delete takes a whole Thai letter with its marks");
        s.full_name = "ก".repeat(64);
        s.carets[0] = None;
        press(&mut s, &[ch('ข')]);
        assert_eq!(s.full_name.chars().count(), 64);
        // Tab to the login: all chosen; small English letters only, up to 32
        s.full_name = "รุ่ง".into();
        let m = press(&mut s, &[k(phai_input::KEY_TAB)]);
        assert!(m.is_empty() && s.field == 1);
        let typed: Vec<_> = "Rung Kit_1-ก".chars().map(ch).collect();
        press(&mut s, &typed);
        assert_eq!(s.login, "rungkit_1-");
        press(&mut s, &[CTRL_A, ch('x')]);
        assert_eq!(s.login, "x");
        let long: Vec<_> = std::iter::repeat_n(ch('y'), 40).collect();
        press(&mut s, &long);
        assert_eq!(s.login.len(), 32);
        // Shift+Tab back to the name: all of it chosen, typing replaces it
        press(&mut s, &[(Some(Press::Key(phai_input::KEY_TAB)), true, false)]);
        assert_eq!((s.field, live(&s).edits["name"].selection()), (0, Some((0, "รุ่ง".len()))));
        press(&mut s, &[ch('ส')]);
        assert_eq!(s.full_name, "ส");
        // ↓ ↓ to the password, Enter to the second, to the machine's name, Enter there installs;
        // ↑ at the top stays
        press(&mut s, &[k(phai_input::KEY_DOWN), k(phai_input::KEY_DOWN), ch('p'), ch('w')]);
        assert_eq!((s.field, s.password.as_str()), (2, "pw"));
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), []);
        assert_eq!(s.field, 3);
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), []);
        assert_eq!(s.field, MACHINE_FIELD);
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), [Ctl::Start]);
        press(&mut s, &[k(phai_input::KEY_UP), k(phai_input::KEY_UP), k(phai_input::KEY_UP), k(phai_input::KEY_UP), k(phai_input::KEY_UP)]);
        assert_eq!(s.field, 0);
        // typing clears what was wrong
        s.note = "x".into();
        press(&mut s, &[ch('a')]);
        assert!(s.note.is_empty());
        // Esc: back to the disk
        press(&mut s, &[k(phai_input::KEY_ESC)]);
        assert_eq!(s.page, 0);
    }

    /// A caret kept for words the program changed (or shortened) is not trusted: the box starts
    /// at the end, never inside a letter or past the words.
    #[test]
    fn a_caret_off_the_words_starts_at_the_end() {
        let mut s = setup(6);
        s.machine = "ไผ่".into();
        s.carets[MACHINE_FIELD] = Some(Caret { at: 1, anchor: Some(40), top: 0 });
        let e = edit_of(&s, MACHINE_FIELD);
        assert_eq!((e.caret, e.anchor), ("ไผ่".len(), None));
        s.machine = "ab".into();
        s.carets[MACHINE_FIELD] = Some(Caret { at: 9, anchor: None, top: 0 });
        assert_eq!(edit_of(&s, MACHINE_FIELD).caret, 2);
        s.carets[MACHINE_FIELD] = Some(Caret { at: 1, anchor: Some(0), top: 0 });
        assert_eq!(edit_of(&s, MACHINE_FIELD).selection(), Some((0, 1)));
        // a key with no window page for it: not taken
        let mut s = setup(0);
        assert!(press(&mut s, &[ch('a')]).is_empty());
        assert_eq!(s.machine, "office-1");
    }

    /// The box's keys from the keyboard's presses: Ctrl+A chooses all, a letter with Ctrl is not
    /// typed, the keys that move between fields are not the box's.
    #[test]
    fn the_box_s_keys() {
        assert_eq!(edit_key(Some(Press::Key(30)), true), Some(EditKey::SelectAll));
        assert_eq!(edit_key(Some(Press::Key(30)), false), None);
        assert_eq!(edit_key(Some(Press::Char('a')), false), Some(EditKey::Char('a')));
        assert_eq!(edit_key(Some(Press::Char('a')), true), None);
        assert_eq!(edit_key(Some(Press::Char('\u{8}')), false), None);
        for code in [phai_input::KEY_TAB, phai_input::KEY_UP, phai_input::KEY_DOWN, phai_input::KEY_ENTER, phai_input::KEY_ESC] {
            assert_eq!(edit_key(Some(Press::Key(code)), false), None, "{code}");
        }
        assert_eq!(edit_key(Some(Press::Key(phai_input::KEY_DELETE)), false), Some(EditKey::Delete));
        assert_eq!(edit_key(Some(Press::Key(phai_input::KEY_HOME)), false), Some(EditKey::Home));
        assert_eq!(edit_key(None, true), None);
    }

    /// What each page shows follows the installer's state and language.
    #[test]
    fn the_pages_follow_the_installer() {
        // the disk: the one chosen lit, next off until a disk is chosen and the warning ticked
        let mut s = setup(0);
        let l = live(&s);
        assert!(l.off.contains("next") && l.hidden.contains("disk2") && l.hidden.contains("none") && !l.checked.contains("disk0"));
        assert!(l.text["title"].contains("ติดตั้งเดสก์ท็อปไผ่ลงเครื่องนี้") || l.text["title"].contains("ติดตั้งเซิร์ฟเวอร์ไผ่ลงเครื่องนี้"), "{}", l.text["title"]);
        s.chosen = Some(1);
        s.agreed = true;
        let l = live(&s);
        assert!(!l.off.contains("next") && l.checked.contains("disk1") && l.checked.contains("agree"));
        s.disks.clear();
        assert!(!live(&s).hidden.contains("none"), "no disk: says so");
        // the language: the zone in the language chosen, ลองใช้ก่อน only from the CD
        let mut s = setup(6);
        s.lang = 1;
        s.zone = 6;
        let l = live(&s);
        assert_eq!((l.text["zone_name"].as_str(), l.text["zone_tz"].as_str()), ("Singapore", "Asia/Singapore"));
        assert_eq!(l.chosen_index("lang"), Some(1));
        assert_eq!(l.combos["keys"].items, ["Kedmanee", "Pattachote"], "the keyboards' names in English");
        assert_eq!(l.combos["lang"].items, ["ไทย", "English"], "each language by its own name");
        assert!(!l.off.contains("next") && !l.hidden.contains("try_first"));
        s.try_first = false;
        assert!(live(&s).hidden.contains("try_first"));
        // the person: a bad machine's name stops it too
        let mut s = setup(4);
        (s.password, s.again) = ("ไผ่ไผ่".into(), "ไผ่ไผ่".into());
        assert!(!live(&s).off.contains("start"));
        s.machine = "ไผ่".into();
        assert!(live(&s).off.contains("start"));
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
        assert_eq!(l.text["pct"].as_str(), "53%");
        assert!(l.hidden.contains("steps") && l.hidden.contains("doing") && l.hidden.contains("doing_after"), "nothing said yet: no part, no package");
        // the part of four, by phai-install's name, in Thai and in English; apk's package; its work after
        (s.part, s.part_name) = ((2, 4), "Installing the system".into());
        s.doing = Some((312, 540, "firefox".into()));
        let l = live(&s);
        assert_eq!((l.text["steps"].as_str(), l.text["doing"].as_str()), ("ช่วงที่ 2 จาก 4 · ติดตั้งระบบ", "แพ็กเกจ 312 จาก 540 · firefox"));
        assert!(!l.hidden.contains("steps") && !l.hidden.contains("doing") && l.hidden.contains("doing_after"));
        s.lang = 1;
        let l = live(&s);
        assert_eq!((l.text["steps"].as_str(), l.text["doing"].as_str()), ("Part 2 of 4 · Installing the system", "Package 312 of 540 · firefox"));
        // one of Phai's own programs: its own line, in both languages
        (s.doing, s.doing_own) = (Some((5, 31, "phai-dns".into())), true);
        let l = live(&s);
        assert_eq!(l.text["doing_own"].as_str(), "Phai program 5 of 31 · phai-dns");
        s.lang = 0;
        let l = live(&s);
        assert_eq!(l.text["doing_own"].as_str(), "โปรแกรมของไผ่ 5 จาก 31 · phai-dns");
        assert!(l.hidden.contains("doing") && l.hidden.contains("doing_after") && !l.hidden.contains("doing_own"));
        s.doing_own = false;
        assert!(live(&s).hidden.contains("doing_own"));
        s.doing = Some((0, 0, "mkinitfs".into()));
        let l = live(&s);
        assert_eq!(l.text["doing_after"].as_str(), "จัดระบบหลังลงแพ็กเกจ · mkinitfs");
        assert!(l.hidden.contains("doing") && !l.hidden.contains("doing_after"));
        // a part out of range or a name phai-install has not got: hidden, or its own words
        s.part = (5, 4);
        assert!(live(&s).hidden.contains("steps"));
        (s.part, s.part_name) = ((3, 5), "Something new".into());
        assert_eq!(live(&s).text["steps"].as_str(), "ช่วงที่ 3 จาก 5 · Something new");
        (s.part, s.doing) = ((0, 0), None);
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
