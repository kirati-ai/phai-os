//! The Phai menu (ไผ่'s menu, the bamboo at the top left), as the Apple menu (the owner, 2026-12-06:
//! "คลิก menu ซ้ายบน ใน macos มีอะไร?", then "จัดมา"); the program panel stays on the Win key and the
//! dock's bamboo.
//!
//! It was drawn in shell.rs's code first (`draw_phai_menu`); it is now the menu `start` of the top
//! bar's form (topbar.phf), hanging from ไผ่ with no gap as one sheet in desktop.css's `menu` look,
//! each row's icon on a tile of its colour (its class `tile tile-<colour>`), laid out and drawn by
//! phai-surface ([`Menu::hanging`]; the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด").
//! This file gives it what the program knows (the programs opened lately as รายการล่าสุด's side
//! menu, the person's name on ออกจากระบบ) and says what a press chose; main.rs carries it out.
//!
//! It is drawn [`zoom`] times larger than designed, as large as the desktop's words (as การตั้งค่า
//! ด่วน is: phai-surface's Scaled): the menu is kept in the form's units (the screen divided by the
//! zoom, measured at Phai's own size), and every place given or asked here is the screen's.

use crate::canvas::Rect;
use crate::{shell, topbar};
use phai_surface::menu::{Menu, MenuHit};
use phai_surface::{Live, MenuItem};

/// A row of the Phai menu: its id in topbar.phf's menu `start` is [`PhaiItem::id`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhaiItem {
    About,
    Settings,
    Center,
    Recent,
    ForceQuit,
    Sleep,
    Restart,
    Shutdown,
    Lock,
    Logout,
}

impl PhaiItem {
    pub const ALL: [PhaiItem; 10] = [
        PhaiItem::About,
        PhaiItem::Settings,
        PhaiItem::Center,
        PhaiItem::Recent,
        PhaiItem::ForceQuit,
        PhaiItem::Sleep,
        PhaiItem::Restart,
        PhaiItem::Shutdown,
        PhaiItem::Lock,
        PhaiItem::Logout,
    ];

    /// Its row's id in the form.
    pub fn id(self) -> &'static str {
        match self {
            PhaiItem::About => "about",
            PhaiItem::Settings => "settings",
            PhaiItem::Center => "center",
            PhaiItem::Recent => "recent",
            PhaiItem::ForceQuit => "force_quit",
            PhaiItem::Sleep => "sleep",
            PhaiItem::Restart => "restart",
            PhaiItem::Shutdown => "shutdown",
            PhaiItem::Lock => "lock",
            PhaiItem::Logout => "logout",
        }
    }

    /// The row whose id is `id` (None: no row of the Phai menu).
    pub fn from_id(id: &str) -> Option<PhaiItem> {
        PhaiItem::ALL.into_iter().find(|i| i.id() == id)
    }
}

/// What a press chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    /// A row of the menu.
    Item(PhaiItem),
    /// The k-th program of รายการล่าสุด's side menu.
    Recent(usize),
    /// On the menu, on nothing to choose (a line, รายการล่าสุด itself, "nothing yet").
    On,
    /// Outside it.
    Off,
}

/// The menu's width in the form's units.
pub const WIDTH: i32 = 320;

/// How much larger than designed the menu is drawn: as large as the desktop's words are
/// (shell::text_k), as it grew with them before it was a form.
pub fn zoom() -> f32 {
    shell::text_k()
}

/// The form's units of a screen `w` wide (measured before Phai's own size is taken).
fn units(v: i32, k: f32) -> i32 {
    (v as f32 / k).floor() as i32
}

/// A place in the form's units on the screen, its edges `k` times out (as Scaled draws it).
fn on_screen(r: phai_surface::Rect, k: f32) -> Rect {
    let n = |v: i32| (v as f32 * k).round() as i32;
    Rect::new(n(r.x), n(r.y), n(r.right()) - n(r.x), n(r.bottom()) - n(r.y))
}

/// The bar's height as designed (topbar.phf's size).
fn bar_h() -> i32 {
    crate::topbar_ui::FORM.size[1]
}

/// Where the form stands in its units (the top bar, `fw` wide) as phai-surface counts it.
fn area(fw: i32) -> phai_surface::Rect {
    phai_surface::Rect::new(0, 0, fw.max(0), bar_h())
}

/// ไผ่'s place on the screen's bar `w` wide, the whole bar high: the menu hangs from it.
pub fn title(w: i32) -> Rect {
    topbar::place(w, "start").map_or(Rect::new(6, 0, 58, shell::menubar_h()), |r| Rect::new(r.x, 0, r.w, shell::menubar_h()))
}

/// The id of the k-th program in รายการล่าสุด's side menu.
fn recent_id(k: usize) -> String {
    format!("app{k}")
}

/// The Phai menu opened on a `w` x `h` screen: the form's rows in the desktop's language,
/// รายการล่าสุด's side menu of `recent` (the programs' names, the newest first; the form's
/// `recent_none` when there are none), and ออกจากระบบ with `person`'s name.
pub fn open(w: i32, h: i32, person: &str, recent: &[&str]) -> Menu {
    let k = zoom();
    let t = title(w);
    let (x, tw) = ((t.x as f32 / k).round() as i32, (t.w as f32 / k).round() as i32);
    let (fw, fh) = (units(w, k), units(h, k));
    shell::words_at_own_size(|| hanging(fw, fh, Rect::new(x, 0, tw, bar_h()), person, recent))
}

/// The menu in the form's units: a room `fw` x `fh`, hanging from ไผ่'s `title`.
fn hanging(fw: i32, fh: i32, title: Rect, person: &str, recent: &[&str]) -> Menu {
    let table = topbar::live(&topbar::Status::default()).words;
    let mut items = crate::topbar_ui::menu_start_in(table);
    for it in items.iter_mut() {
        match PhaiItem::from_id(&it.id) {
            Some(PhaiItem::Recent) => {
                it.sub = if recent.is_empty() {
                    crate::topbar_ui::menu_recent_none_in(table)
                } else {
                    recent.iter().enumerate().map(|(k, name)| MenuItem::new(&recent_id(k), name)).collect()
                };
            }
            Some(PhaiItem::Logout) if !person.trim().is_empty() => it.words = format!("{} {}…", it.words, person.trim()),
            _ => {}
        }
    }
    let room = phai_surface::Rect::new(0, 0, fw.max(0), fh.max(0));
    Menu::hanging(items, "start", shell::to_surface(title), WIDTH, room)
}

/// The form's state with the menu `m` open (the bar's own words at Phai's own size, for ไผ่ drawn
/// again on its sheet).
fn live(m: &Menu) -> Live {
    let mut live = shell::words_at_own_size(|| topbar::live(&topbar::Status::default()));
    live.menu = Some(m.clone());
    live
}

/// The menu drawn on a screen `w` wide, [`zoom`] times larger than designed, its row under the
/// pointer lit by `springs`. ไผ่ is drawn again on its sheet as the bar draws it (its words grown,
/// its mark not), not grown with the menu.
pub fn draw(p: &mut dyn phai_surface::Painter, m: &Menu, w: i32, springs: Option<&phai_surface::Springs>) {
    let k = zoom();
    let (fw, mut live) = (units(w, k), live(m));
    live.hidden.insert(topbar::ID.into());
    shell::words_at_own_size(|| phai_surface::draw_over(&mut phai_surface::Scaled { inner: p, scale: k }, &crate::topbar_ui::FORM, area(fw), &live, springs));
    topbar::draw_title(p, &topbar::live(&topbar::Status::default()), w, "start");
}

/// The pointer at (x, y): รายการล่าสุด's side menu opens or closes. True when it did (draw again).
pub fn point(m: &mut Menu, w: i32, x: i32, y: i32) -> bool {
    let k = zoom();
    m.point(area(units(w, k)), units(x, k), units(y, k))
}

/// What a press at (x, y) chose.
pub fn hit(m: &Menu, w: i32, x: i32, y: i32) -> Choice {
    let k = zoom();
    match m.hit(area(units(w, k)), units(x, k), units(y, k)) {
        MenuHit::Item(id) => match id.strip_prefix("app").and_then(|k| k.parse().ok()) {
            Some(k) => Choice::Recent(k),
            None => PhaiItem::from_id(&id).map_or(Choice::On, Choice::Item),
        },
        MenuHit::Part(_) | MenuHit::Inside => Choice::On,
        MenuHit::Outside => Choice::Off,
    }
}

/// Everything the menu covers (its sheet, ไผ่'s tab, the side menu when open, their shadows): what
/// is drawn again when it opens, closes or lights.
pub fn covers(m: &Menu, w: i32) -> Rect {
    let k = zoom();
    let a = area(units(w, k));
    let mut r = on_screen(m.frame(a).paper, k).union(&title(w));
    if let Some((s, _)) = m.sub_frame(a) {
        r = r.union(&on_screen(s, k));
    }
    r.grow((24.0 * k).ceil() as i32)
}

/// Row `id`'s place on the screen (None: no such row, or scrolled out of view).
pub fn place(m: &Menu, w: i32, id: &str) -> Option<Rect> {
    let k = zoom();
    let i = m.items.iter().position(|i| i.id == id)?;
    let (_, rows) = m.places(area(units(w, k)));
    rows.get(i).filter(|r| r.h > 0).map(|r| on_screen(*r, k))
}

/// The springs to light for the pointer at (x, y): the row under it.
pub fn hover_keys(m: &Menu, w: i32, x: i32, y: i32) -> Vec<String> {
    let k = zoom();
    crate::topbar_ui::FORM.hover_keys(area(units(w, k)), &live(m), units(x, k), units(y, k))
}

/// Where a window opened from the menu starts (บังคับปิดโปรแกรม's list): just inside its corner.
pub fn corner(w: i32) -> (i32, i32) {
    let t = title(w);
    (t.x + 20, t.bottom() + 20)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn centre(r: phai_surface::Rect) -> (i32, i32) {
        (r.x + r.w / 2, r.y + r.h / 2)
    }

    /// Every row of the form is a row of the program, and each is chosen by a press on its place.
    #[test]
    fn each_row_does_its_thing() {
        let m = open(1280, 800, "ไผ่ทดสอบ", &["เครื่องคิดเลข", "ไฟล์"]);
        let ids: Vec<&str> = m.items.iter().filter(|i| !i.id.is_empty()).map(|i| i.id.as_str()).collect();
        assert_eq!(ids, PhaiItem::ALL.iter().map(|i| i.id()).collect::<Vec<_>>());
        let (paper, rows) = m.places(area(1280));
        assert_eq!((paper.x, paper.y), (title(1280).x, shell::menubar_h()), "it hangs from ไผ่, no gap");
        for (item, r) in m.items.iter().zip(&rows) {
            let (x, y) = centre(*r);
            let want = match PhaiItem::from_id(&item.id) {
                None => Choice::On,
                Some(PhaiItem::Recent) => Choice::On,
                Some(it) => Choice::Item(it),
            };
            assert_eq!(hit(&m, 1280, x, y), want, "{}", item.id);
        }
        assert_eq!(hit(&m, 1280, paper.right() + 400, paper.bottom() + 40), Choice::Off);
        let logout = m.items.iter().find(|i| i.id == "logout").unwrap();
        assert!(logout.words.ends_with(" ไผ่ทดสอบ…"), "{}", logout.words);
    }

    /// รายการล่าสุด opens its programs beside it; a press on one opens it; with none, one row
    /// says so and does nothing.
    #[test]
    fn recent_items_beside_their_row() {
        let mut m = open(1280, 800, "", &["เครื่องคิดเลข", "ไฟล์", "สมุดจด"]);
        let i = m.items.iter().position(|i| i.id == "recent").unwrap();
        let row = m.places(area(1280)).1[i];
        assert!(point(&mut m, 1280, row.x + 20, row.y + 10));
        let (side, places) = m.sub_frame(area(1280)).expect("its side menu");
        assert!(side.x >= row.right() - 8 && places.len() == 3);
        for (k, p) in places.iter().enumerate() {
            let (x, y) = centre(*p);
            assert!(!point(&mut m, 1280, x, y), "it stays open");
            assert_eq!(hit(&m, 1280, x, y), Choice::Recent(k));
        }
        assert!(covers(&m, 1280).contains(side.x + side.w - 1, side.y + 1));
        let mut none = open(1280, 800, "", &[]);
        assert!(point(&mut none, 1280, row.x + 20, row.y + 10));
        let (_, places) = none.sub_frame(area(1280)).unwrap();
        assert_eq!(places.len(), 1);
        let (x, y) = centre(places[0]);
        assert_eq!(hit(&none, 1280, x, y), Choice::On);
        let logout = none.items.iter().find(|i| i.id == "logout").unwrap();
        assert!(!logout.words.contains('…'), "no name, no dots");
    }

    /// On a small screen the menu and its side menu stay on it: the rows scroll in a short room,
    /// the side menu opens on the left when the right has no room; a long name is cut, not spilt.
    #[test]
    fn a_small_screen_holds_it() {
        let long = "โปรแกรมที่ชื่อยาวมากจนไม่น่าจะพอดีกับเมนูเลยแม้แต่น้อย".repeat(3);
        let mut m = open(420, 260, &long, &[&long, "ไฟล์"]);
        let a = area(420);
        let f = m.frame(a);
        assert!(f.paper.right() <= 420 && f.paper.bottom() <= 260, "{:?}", f.paper);
        let rows = m.places(a).1;
        let i = m.items.iter().position(|i| i.id == "recent").unwrap();
        if rows[i].h > 0 {
            point(&mut m, 420, rows[i].x + 10, rows[i].y + rows[i].h / 2);
            let (side, _) = m.sub_frame(a).expect("its side menu");
            assert!(side.x >= 0 && side.right() <= 420 && side.bottom() <= 260, "{side:?}");
        }
        assert!(covers(&m, 420).w > 0);
    }
}
