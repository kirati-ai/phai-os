//! The security page, Ctrl+Alt+Delete (secure.phf): over the whole screen, the person's grove dimmed,
//! their name and what can be done from here, as Windows' page has it (the owner, 2026-12-15: "ต้องมี
//! เหมือนๆ windows", "ทำ Ctrl+Alt+Del ต่อ"): ล็อก, สลับผู้ใช้, ออกจากระบบ, เปลี่ยนรหัสผ่าน,
//! บังคับปิดโปรแกรม, ยกเลิก, and the power key at the corner with the lock screen's menu.
//!
//! phai-display grabs the keyboard (EVIOCGRAB), so the kernel never sees Ctrl+Alt+Delete and never
//! restarts the machine on it: the keys are Phai's to give this page. This file fills the form and
//! says what a press chose; main.rs carries it out. The arrows choose a row, Enter does it, Escape
//! (or ยกเลิก, or a press on nothing) goes back to the desktop as it was.

use crate::canvas::Rect;
use crate::secure_ui::{SecureEvents, FORM};
use crate::shell;
use phai_surface::menu::{Menu, MenuHit};
use phai_surface::{Live, Painter};

#[derive(Default)]
pub struct Secure {}

impl SecureEvents for Secure {}

/// The rows, top to bottom, as the form has them.
pub const ROWS: [&str; 5] = ["lock", "switch", "logout", "password", "tasks"];

/// What a press, a key or a row of the power menu chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// ล็อก.
    Lock,
    /// สลับผู้ใช้: the screen locked with ผู้ใช้อื่น chosen, to type another's name.
    Switch,
    /// ออกจากระบบ.
    Logout,
    /// เปลี่ยนรหัสผ่าน: the old one, then the new one twice.
    Password,
    /// บังคับปิดโปรแกรม: the open windows, a press ends one.
    Tasks,
    /// ยกเลิก, Escape, or a press on nothing: back to the desktop.
    Cancel,
    /// The power key: its menu opened or closed.
    Power,
    /// The power menu's rows.
    Sleep,
    Restart,
    Shutdown,
    /// Off the open power menu: it closes, and is only that.
    MenuOff,
    /// On the page but on nothing that does anything (the name, the words).
    Nothing,
}

/// The page while it is open.
#[derive(Debug, Clone, Default)]
pub struct Page {
    /// The person's name as people read it.
    pub who: String,
    /// The row chosen by the arrows (lit), if any.
    pub chosen: Option<usize>,
    /// The power key's menu, open above the key.
    pub menu: Option<Menu>,
}

impl Page {
    /// The page as it opens: ล็อก chosen, as Windows' page has the keyboard on its first item, so
    /// Enter at once locks (tried on QEMU: with none chosen, Enter did nothing).
    pub fn new(who: &str) -> Page {
        Page { who: who.to_string(), chosen: Some(0), ..Page::default() }
    }

    /// Down (`1`) or up (`-1`) a row, round from the last to the first; from none, the first or the last.
    pub fn step(&mut self, by: i32) {
        let n = ROWS.len() as i32;
        self.chosen = Some(match self.chosen {
            None if by < 0 => n as usize - 1,
            None => 0,
            Some(i) => (i as i32 + by).rem_euclid(n) as usize,
        });
    }

    /// What Enter does: the row chosen, or nothing when none is.
    pub fn enter(&self) -> Option<Press> {
        self.chosen.map(|i| row_press(ROWS[i]))
    }
}

fn row_press(id: &str) -> Press {
    match id {
        "lock" => Press::Lock,
        "switch" => Press::Switch,
        "logout" => Press::Logout,
        "password" => Press::Password,
        "tasks" => Press::Tasks,
        _ => Press::Nothing,
    }
}

/// The page fills the screen.
pub fn area(w: i32, h: i32) -> Rect {
    Rect::new(0, 0, w.max(0), h.max(0))
}

/// The form's state for `p`.
pub fn live(p: &Page) -> Live {
    let mut live = Live { css: crate::secure_ui::sheet(), ..Live::default() };
    crate::secure_ui::set_language(&mut live, &phai_surface::words::language());
    live.text.insert("who".into(), p.who.clone());
    if let Some(i) = p.chosen {
        live.checked.insert(ROWS[i].into());
    }
    live.menu = p.menu.clone();
    live
}

/// Draws the page over the grove (the wallpaper already drawn), its power menu over it.
pub fn draw(p: &mut dyn Painter, w: i32, h: i32, page: &Page, springs: Option<&phai_surface::Springs>) {
    let at = shell::to_surface(area(w, h));
    let live = live(page);
    phai_surface::draw(p, &FORM, at, &live, springs);
    if live.menu.is_some() {
        phai_surface::draw_over(p, &FORM, at, &live, springs);
    }
}

/// What a press at (x, y) chose.
pub fn hit(w: i32, h: i32, p: &Page, x: i32, y: i32) -> Press {
    let at = shell::to_surface(area(w, h));
    let live = live(p);
    if let Some(m) = &p.menu {
        match m.hit(at, x, y) {
            MenuHit::Item(id) => {
                return match id.as_str() {
                    "sleep" => Press::Sleep,
                    "restart" => Press::Restart,
                    "shutdown" => Press::Shutdown,
                    _ => Press::Nothing,
                }
            }
            MenuHit::Part(_) | MenuHit::Inside => return Press::Nothing,
            MenuHit::Outside => {
                let on_key = place(w, h, p, "power").is_some_and(|r| r.contains(x, y));
                return if on_key { Press::Power } else { Press::MenuOff };
            }
        }
    }
    // a row is its tile, its icon and its words alike
    match FORM.hit(at, &live, x, y).map(|c| c.id) {
        Some("cancel") => Press::Cancel,
        Some("power") => Press::Power,
        Some(id) => {
            let row = id.strip_prefix("t_").or_else(|| id.strip_prefix("l_")).unwrap_or(id);
            match row_press(row) {
                Press::Nothing if id == "shade" => Press::Cancel,
                p => p,
            }
        }
        None => Press::Cancel,
    }
}

/// The spring keys of what is under the pointer (a row's tile swells when the pointer is on its icon
/// or words too).
pub fn hover_keys(w: i32, h: i32, p: &Page, x: i32, y: i32) -> Vec<String> {
    let at = shell::to_surface(area(w, h));
    let live = live(p);
    let mut keys = FORM.hover_keys(at, &live, x, y);
    if let Some(row) = FORM.hit(at, &live, x, y).map(|c| c.id).and_then(|id| id.strip_prefix("t_").or_else(|| id.strip_prefix("l_"))) {
        keys.extend(FORM.hover_keys(at, &live, place(w, h, p, row).map(|r| r.x + 2).unwrap_or(x), place(w, h, p, row).map(|r| r.y + 2).unwrap_or(y)));
    }
    keys
}

/// Control `id`'s place on a `w` x `h` screen.
pub fn place(w: i32, h: i32, p: &Page, id: &str) -> Option<Rect> {
    let i = FORM.controls.iter().position(|c| c.id == id)?;
    let r = FORM.layout_live(shell::to_surface(area(w, h)), &live(p))[i];
    Some(Rect::new(r.x, r.y, r.w, r.h))
}

/// The power key's menu, above the key; พักเครื่อง left out where the machine cannot sleep.
pub fn power_menu(w: i32, h: i32, p: &Page, can_sleep: bool) -> Option<Menu> {
    let key = place(w, h, p, "power")?;
    let items: Vec<_> = crate::secure_ui::menu_power_in(crate::secure_ui::words(&phai_surface::words::language())).into_iter().filter(|i| can_sleep || i.id != "sleep").collect();
    let mut m = Menu::from_bar(items, "", shell::to_surface(key));
    m.above = Some(key.y);
    m.right = key.x + key.w;
    Some(m)
}

/// The pointer at (x, y) over the open power menu: its row lit. True when that changed.
pub fn menu_point(w: i32, h: i32, p: &mut Page, x: i32, y: i32) -> bool {
    match p.menu.as_mut() {
        Some(m) => m.point(shell::to_surface(area(w, h)), x, y),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_and_key_does_its_thing() {
        let p = Page::new("ไผ่ทดสอบ");
        let want = [Press::Lock, Press::Switch, Press::Logout, Press::Password, Press::Tasks];
        for (w, h) in [(1280, 800), (1920, 1080), (1024, 600), (800, 600), (1366, 768)] {
            // the row's tile, its icon and its words all choose it
            for (id, want) in ROWS.iter().zip(want) {
                for part in [id.to_string(), format!("t_{id}"), format!("l_{id}")] {
                    let r = place(w, h, &p, &part).unwrap();
                    assert!(r.x >= 0 && r.y >= 0 && r.x + r.w <= w && r.y + r.h <= h, "{part} on {w}x{h}");
                    assert_eq!(hit(w, h, &p, r.x + r.w / 2, r.y + r.h / 2), want, "{part} on {w}x{h}");
                }
            }
            let c = place(w, h, &p, "cancel").unwrap();
            assert_eq!(hit(w, h, &p, c.x + c.w / 2, c.y + c.h / 2), Press::Cancel);
            assert_eq!(hit(w, h, &p, 8, 8), Press::Cancel, "a press on nothing goes back");
            let k = place(w, h, &p, "power").unwrap();
            assert!(k.x + k.w <= w && k.y + k.h <= h, "the key on the screen {w}x{h}");
            assert_eq!(hit(w, h, &p, k.x + k.w / 2, k.y + k.h / 2), Press::Power);
            // nothing over another: the rows, ยกเลิก and the key apart, under the name and the words
            let mut boxes: Vec<(&str, Rect)> = ROWS.iter().map(|id| (*id, place(w, h, &p, id).unwrap())).collect();
            boxes.extend([("cancel", c), ("power", k), ("who", place(w, h, &p, "who").unwrap()), ("hint", place(w, h, &p, "hint").unwrap())]);
            for (i, (a, ra)) in boxes.iter().enumerate() {
                for (b, rb) in &boxes[i + 1..] {
                    let apart = ra.x + ra.w <= rb.x || rb.x + rb.w <= ra.x || ra.y + ra.h <= rb.y || rb.y + rb.h <= ra.y;
                    assert!(apart, "{a} over {b} on {w}x{h}");
                }
            }
            // the power menu above its key, each row its own, off it only closes it
            for sleep in [true, false] {
                let mut open = p.clone();
                open.menu = power_menu(w, h, &p, sleep);
                let m = open.menu.clone().unwrap();
                let (paper, rows) = m.places(shell::to_surface(area(w, h)));
                assert!(paper.bottom() <= k.y && paper.y >= 0 && paper.right() <= w, "{paper:?} on {w}x{h}");
                let got: Vec<Press> = rows.iter().map(|r| hit(w, h, &open, r.x + r.w / 2, r.y + r.h / 2)).collect();
                let want = if sleep { vec![Press::Sleep, Press::Restart, Press::Shutdown] } else { vec![Press::Restart, Press::Shutdown] };
                assert_eq!(got, want);
                assert_eq!(hit(w, h, &open, 8, 8), Press::MenuOff);
                assert_eq!(hit(w, h, &open, k.x + k.w / 2, k.y + k.h / 2), Press::Power);
            }
        }
    }

    #[test]
    fn the_arrows_choose_and_enter_does_it() {
        let mut p = Page::new("x");
        assert_eq!(p.enter(), Some(Press::Lock), "as it opens: ล็อก chosen, Enter locks");
        p.chosen = None;
        assert_eq!(p.enter(), None, "nothing chosen: Enter does nothing");
        p.step(-1);
        assert_eq!(p.enter(), Some(Press::Tasks), "up from none: the last");
        p.step(1);
        assert_eq!(p.enter(), Some(Press::Lock), "round to the first");
        p.step(1);
        p.step(1);
        assert_eq!(p.enter(), Some(Press::Logout));
        assert!(live(&p).checked.contains("logout"), "the chosen row lit");
        let mut q = Page::new("x");
        q.chosen = None;
        q.step(1);
        assert_eq!(q.enter(), Some(Press::Lock), "down from none: the first");
    }

    #[test]
    fn its_look_comes_from_desktop_css() {
        let s = crate::secure_ui::sheet().expect("desktop.css read");
        let _ = s;
        assert_eq!(FORM.get("shade").map(|c| c.class), Some(""), "a plain panel, its box from #shade");
    }
}
