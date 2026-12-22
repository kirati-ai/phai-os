//! Programs (แผงโปรแกรม): what its panel holds. Phai Studio made this file once; it is yours.
//! The form itself is in programs_ui.rs, which Phai Studio writes from programs.phf.
//!
//! The panel was made in shell.rs's code first (`shell::menu`, its drawing and its keys); it is
//! now the form's panel of class `launcher`, laid out, drawn and driven by phai-surface (the
//! owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file gives it the programs
//! (Phai's list, by category, ปักหมุด as the dock has them, the installer first from the CD) and
//! says where on the screen the form stands; main.rs opens it and carries out what is clicked.

use crate::programs_ui::FORM;
use crate::shell;
use phai_surface::launcher::{self, App, Item, Launcher};
use phai_surface::{Live, Rect};

/// The panel's id in the form (programs.phf).
pub const ID: &str = "programs";

/// The programs of the panel, from the CD (`live_cd`) or not, for `person`: every one listed
/// ([`shell::listed_for`]), each found by its Thai and English names and its command, in its
/// category; ปักหมุด the dock's pins that are listed, the installer first when trying Phai.
/// Whether opening `cmd` asks for the owner's password first (ผู้ใช้, เทอร์มินัลผู้ดูแล, a Server role's
/// program): the panel puts a shield on it.
pub fn asks_owner(cmd: &str) -> bool {
    matches!(cmd, "users" | "admin-terminal" | "admin-keys") || cmd.starts_with("phai-roles ")
}

pub fn launcher_for(live_cd: bool, person: &str) -> Launcher {
    let all = shell::listed_for(live_cd);
    let apps = all
        .iter()
        .map(|&i| {
            let a = &shell::apps()[i];
            let app = App::new(a.cmd, a.name()).also(a.th).also(a.en).also(a.cmd).icon(a.icon).group(shell::category(a.cmd));
            // Windows' shield: it asks for the owner's password before it opens (main.rs's launch)
            if asks_owner(a.cmd) { app.badge("shield") } else { app }
        })
        .collect();
    let at = |i: usize| all.iter().position(|&j| j == i);
    let mut pinned: Vec<usize> = shell::pinned().into_iter().filter_map(at).collect();
    if let Some(s) = shell::app_index("setup").filter(|_| live_cd).and_then(at) {
        pinned.retain(|&p| p != s);
        pinned.insert(0, s);
    }
    Launcher {
        apps,
        pinned,
        groups: shell::CATEGORIES.iter().map(|s| s.to_string()).collect(),
        person: person.to_string(),
        text_k: shell::text_k(),
        ..Launcher::default()
    }
}

/// The Server's other panel, บริการเซิร์ฟเวอร์ (the owner, 2026-12-22: "มันจะมี 2 panel นะ"): the services'
/// own programs among `list`, all in sight, on the same form.
pub fn services_of(list: &[shell::App], person: &str) -> Launcher {
    let apps = shell::services_among(list)
        .into_iter()
        .map(|i| {
            let a = &list[i];
            let app = App::new(a.cmd, a.name()).also(a.th).also(a.en).also(a.cmd).icon(a.icon);
            if asks_owner(a.cmd) { app.badge("shield") } else { app }
        })
        .collect();
    let title = if phai_surface::words::language() == "en" { "Server Services" } else { "บริการเซิร์ฟเวอร์" };
    Launcher { apps, person: person.to_string(), title: title.into(), text_k: shell::text_k(), ..Launcher::default() }
}

/// [`live`], of the services.
pub fn live_services(person: &str) -> Live {
    let mut live = live(person);
    live.launchers.insert(ID.into(), services_of(shell::apps(), person));
    live
}

/// Whether the panel open is the services'.
pub fn is_services(live: &Live) -> bool {
    live.launchers.get(ID).is_some_and(|l| !l.title.is_empty())
}

/// The form's state as it opens: no search, no group open, at the top.
pub fn live(person: &str) -> Live {
    let mut live = Live { css: crate::programs_ui::sheet(), ..Live::default() };
    crate::programs_ui::set_language(&mut live, &phai_surface::words::language());
    live.launchers.insert(ID.into(), launcher_for(shell::live(), person));
    live
}

/// Where the form stands on a `w` x `h` screen: as wide as its cells need (as many as fit with 40
/// on each side, at most six), centred, as tall as the form is designed (programs.phf) or the room
/// between the menu bar and the dock, resting on the dock's top edge (the owner, 2026-12-06: "ให้
/// ชิดติดกับ ขอบของ กลุ่ม icon ด้านล่าง").
pub fn area(live: &Live, w: i32, h: i32) -> crate::canvas::Rect {
    let own = Launcher::default();
    let l = live.launchers.get(ID).unwrap_or(&own);
    let pw = launcher::width_for(launcher::cols(Rect::new(0, 0, w - 80, h), l), l);
    let foot = h - shell::DOCK_GAP - shell::DOCK_H;
    let ph = (foot - shell::menubar_h() - 12).min(FORM.size[1]).max(0);
    crate::canvas::Rect::new((w - pw) / 2, foot - ph, pw, ph)
}

/// Program `i` of the panel as one of `shell::apps()`.
pub fn app_of(live: &Live, i: usize) -> Option<usize> {
    live.launchers.get(ID).and_then(|l| l.apps.get(i)).and_then(|a| shell::app_index(&a.id))
}

/// What is at (x, y) on a `w` x `h` screen: an item of the panel, or the panel itself (None
/// inside: nothing there), or nothing (outside).
pub fn hit(live: &Live, w: i32, h: i32, x: i32, y: i32) -> Option<Option<(Item, crate::canvas::Rect)>> {
    let r = shell::to_surface(area(live, w, h));
    let (c, pr) = FORM.launcher_box(r, live, x, y)?;
    let l = live.launchers.get(c.id)?;
    let m = launcher::places(pr, l, false);
    let it = launcher::hit(pr, l, x, y);
    Some(it.map(|it| {
        let ir = m.items.iter().find(|(_, x)| *x == it).map(|(r, _)| *r).unwrap_or(pr);
        (it, crate::canvas::Rect::new(ir.x, ir.y, ir.w, ir.h))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every program listed is in the panel, in its category, found by its names; ปักหมุด are
    /// the dock's (not ไผ่ itself); the installer only from the CD, and then first.
    #[test]
    fn the_panel_holds_every_listed_program() {
        for cd in [false, true] {
            let l = launcher_for(cd, "รุ่ง");
            let listed = shell::listed_for(cd);
            assert_eq!(l.apps.len(), listed.len());
            for (a, &i) in l.apps.iter().zip(&listed) {
                assert_eq!(a.id, shell::apps()[i].cmd);
                assert_eq!(a.group, Some(shell::category(a.id.as_str())));
            }
            assert!(l.pinned.iter().all(|&p| p < l.apps.len()));
            assert!(l.pinned.iter().all(|&p| l.apps[p].id != "programs"));
            let setup = l.apps.iter().position(|a| a.id == "setup");
            assert_eq!(setup.is_some(), cd, "the installer only from the CD");
            if cd {
                assert_eq!(l.pinned.first().copied(), setup, "and first");
            }
            assert_eq!(l.groups.len(), shell::CATEGORIES.len());
        }
    }

    /// บริการเซิร์ฟเวอร์: every service in sight without a scroll on the smallest screen Phai is made for,
    /// found by both names, a shield on each that asks the owner; the machine's panel is not it.
    #[test]
    fn the_services_have_their_own_panel() {
        let l = services_of(&shell::SERVER_APPS, "รุ่ง");
        assert_eq!((l.apps.len(), l.apps[0].id.as_str()), (16, "server-manager"));
        assert!(l.groups.is_empty() && l.pinned.is_empty() && !l.title.is_empty());
        let mut v = live("");
        assert!(!is_services(&v));
        v.launchers.insert(ID.into(), l);
        assert!(is_services(&v));
        let r = shell::to_surface(area(&v, 1280, 800));
        let (_, pr) = FORM.launcher_box(r, &v, r.x + 5, r.y + 5).unwrap();
        let l = v.launchers.get_mut(ID).unwrap();
        let m = launcher::places(pr, l, false);
        let whole = m.items.iter().filter(|(r, it)| matches!(it, Item::App(_)) && r.bottom() <= m.body.bottom()).count();
        assert_eq!(whole, 16);
        l.query = "dhcp".into();
        assert_eq!(launcher::found(l).len(), 1);
    }

    /// The form stands on the dock, inside the screen, as wide as its cells, at every size.
    #[test]
    fn the_panel_stands_on_the_dock() {
        let live = live("");
        for (w, h) in [(800, 600), (1024, 768), (1280, 800), (1920, 1080), (3840, 2160), (300, 200)] {
            let r = area(&live, w, h);
            assert_eq!(r.y + r.h, h - shell::DOCK_GAP - shell::DOCK_H, "{w}x{h}");
            assert!(r.h <= FORM.size[1] && r.y >= shell::menubar_h() || r.h == 0, "{w}x{h}");
            assert_eq!(r.x * 2 + r.w, w - (w - r.w) % 2, "centred: {w}x{h}");
            if w >= 800 {
                assert!(r.x >= 40, "{w}x{h}");
            }
        }
    }

    /// A click on a program names it among Phai's programs; the panel itself is not "outside".
    #[test]
    fn a_program_clicked_is_one_of_phai_s() {
        let live = live("");
        let (w, h) = (1280, 800);
        let r = shell::to_surface(area(&live, w, h));
        let (c, pr) = FORM.launcher_box(r, &live, r.x + 4, r.y + 4).unwrap();
        let m = launcher::places(pr, &live.launchers[c.id], false);
        let (ir, it) = *m.items.iter().find(|(_, it)| matches!(it, Item::App(_))).unwrap();
        let Item::App(i) = it else { unreachable!() };
        let s = app_of(&live, i).unwrap();
        assert_eq!(live.launchers[ID].apps[i].words, shell::apps()[s].name());
        assert_eq!(hit(&live, w, h, ir.x + 2, ir.y + 2).unwrap().unwrap().0, it);
        assert_eq!(hit(&live, w, h, pr.x + 2, pr.y + pr.h / 2).map(|x| x.is_none()), Some(true), "the panel, nothing there");
        assert!(hit(&live, w, h, 2, 2).is_none(), "outside");
    }
}
