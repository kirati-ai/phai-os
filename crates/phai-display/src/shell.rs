//! What the desktop draws around the programs (desktop/docs/plan.md stages 2 and 6), in Phai's
//! water-drop glass on green-black, small and tidy as the owner asked (2026-12-02: "เล็กๆ compact",
//! "เมนูบาร์ด้านบน และ taskbar อยู่ตรงกลางด้านล่างเหมือนๆ osx"): a thin menu bar along the top (the
//! bamboo mark that opens the menu, the program in front, the language, Thai time), a dock in the
//! middle of the bottom (the programs, then the open windows), window frames with a low title bar
//! and three small lights on the left, the menu that searches in Thai, a toast, the pointer. Every
//! place a click can land is named here too, so drawing and input agree.
//!
//! Made by hand for now: decision 41 puts every Desktop screen in Phai Studio; these move to
//! `.phf` forms when phai-ui can draw on Phai Desktop (phai-studio/docs/requests.md, item 5).

use crate::canvas::{rgba, Canvas, Rect};
use phai_font::shape::{layout, Cache, Placed};
use std::collections::HashMap;
use phai_font::Font;

pub const MENUBAR_H: i32 = 28;
pub const TITLE_H: i32 = 28;
pub const FRAME_R: f32 = 10.0;
pub const DOCK_H: i32 = 58;
pub const DOCK_GAP: i32 = 8;
const TILE: i32 = 44;
/// The room the dock keeps at the bottom.
pub const BOTTOM: i32 = DOCK_H + 2 * DOCK_GAP;

pub const TEXT: (u8, u8, u8) = (232, 255, 243);
pub const DIM: (u8, u8, u8) = (150, 205, 175);
pub const EMERALD: (u8, u8, u8) = (52, 211, 153);

/// A program the menu starts.
pub struct App {
    pub th: &'static str,
    pub en: &'static str,
    pub cmd: &'static str,
    pub icon: &'static str,
}

pub const APPS: [App; 8] = [
    App { th: "จุดคลิก", en: "Click dot", cmd: "weston-clickdot", icon: "edit" },
    App { th: "ดอกไม้", en: "Flower", cmd: "weston-flower", icon: "add" },
    App { th: "ควันเขียว", en: "Smoke", cmd: "weston-smoke", icon: "network" },
    App { th: "ทดสอบปุ่มและเมาส์", en: "Event demo", cmd: "weston-eventdemo", icon: "settings" },
    App { th: "ปรับขนาดหน้าต่าง", en: "Resizor", cmd: "weston-resizor", icon: "restore" },
    App { th: "ภาพทดสอบ", en: "Simple SHM", cmd: "weston-simple-shm", icon: "office" },
    App { th: "ติดตั้งลงเครื่อง", en: "Install", cmd: "setup", icon: "install" },
    App { th: "เกี่ยวกับไผ่", en: "About Phai", cmd: "about", icon: "help" },
];

/// The apps a search finds, by Thai or English name.
pub fn find(query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    (0..APPS.len()).filter(|&i| q.is_empty() || APPS[i].th.contains(&q) || APPS[i].en.to_lowercase().contains(&q) || APPS[i].cmd.contains(&q)).collect()
}

/// A window to draw.
pub struct WinView<'a> {
    pub title: &'a str,
    /// Where its content is on the screen (the frame's title bar is above it).
    pub rect: Rect,
    /// The picture: pixels, their width, the part that is the window.
    pub pic: Option<(&'a [u32], usize, Rect)>,
    pub active: bool,
    /// A built-in panel's lines instead of a picture.
    pub lines: &'a [String],
    /// The installer, a built-in window.
    pub setup: Option<&'a Setup>,
    /// Subsurfaces and popups over it: pixels, width, height, where on the screen, a popup (shadow).
    pub extras: Vec<(&'a [u32], usize, usize, i32, i32, bool)>,
}

/// Which part of a window frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Title,
    Close,
    Maximize,
    Minimize,
    Grip,
    Content,
}

/// The frame around a window's content.
pub fn frame(content: Rect) -> Rect {
    Rect::new(content.x, content.y - TITLE_H, content.w, content.h + TITLE_H)
}

/// The three lights on the right, from the right: close, maximize, minimize (the owner,
/// 2026-12-02: "ปุ่ม max/mini/close เอาไว้ด้านขวาเหมือนเดิม").
fn button(content: Rect, k: i32) -> Rect {
    Rect::new(content.right() - 24 - k * 20, content.y - TITLE_H + 8, 12, 12)
}

const LIGHTS: [Part; 3] = [Part::Close, Part::Maximize, Part::Minimize];

/// The part of a window frame at (x, y).
pub fn part(content: Rect, x: i32, y: i32) -> Option<Part> {
    let f = frame(content);
    if !f.grow(2).contains(x, y) {
        return None;
    }
    if Rect::new(f.right() - 14, f.bottom() - 14, 16, 16).contains(x, y) {
        return Some(Part::Grip);
    }
    for k in 0..3 {
        if button(content, k).grow(3).contains(x, y) {
            return Some(LIGHTS[k as usize]);
        }
    }
    if y < content.y {
        Some(Part::Title)
    } else {
        Some(Part::Content)
    }
}

/// The menu bar's places.
pub struct MenuBar {
    pub bar: Rect,
    pub start: Rect,
    pub lang: Rect,
}

pub fn menubar(w: i32) -> MenuBar {
    MenuBar { bar: Rect::new(0, 0, w, MENUBAR_H), start: Rect::new(6, 2, 58, MENUBAR_H - 4), lang: Rect::new(w - 196, 4, 40, MENUBAR_H - 8) }
}

/// The dock's places: the programs, then the open windows.
pub struct Dock {
    pub dock: Rect,
    pub apps: Vec<Rect>,
    pub wins: Vec<Rect>,
}

pub fn dock(w: i32, h: i32, apps: usize, wins: usize) -> Dock {
    let gap = 6;
    let sep = if wins > 0 { 14 } else { 0 };
    let n = (apps + wins) as i32;
    let total = 16 + n * TILE + (n - 1).max(0) * gap + sep;
    let dock = Rect::new((w - total) / 2, h - DOCK_GAP - DOCK_H, total, DOCK_H);
    let y = dock.y + (DOCK_H - TILE) / 2;
    let apps_r = (0..apps as i32).map(|i| Rect::new(dock.x + 8 + i * (TILE + gap), y, TILE, TILE)).collect();
    let after = dock.x + 8 + apps as i32 * (TILE + gap) + sep;
    let wins_r = (0..wins as i32).map(|i| Rect::new(after + i * (TILE + gap), y, TILE, TILE)).collect();
    Dock { dock, apps: apps_r, wins: wins_r }
}

/// The menu's places, dropping from the bamboo mark: search, one row a program found, power.
pub struct Menu {
    pub panel: Rect,
    pub search: Rect,
    pub rows: Vec<Rect>,
    pub power: Rect,
}

pub fn menu(rows: usize) -> Menu {
    let n = rows.min(APPS.len()) as i32;
    let panel = Rect::new(6, MENUBAR_H + 4, 290, 10 + 30 + 8 + n.max(1) * 30 + 9 + 30 + 8);
    let search = Rect::new(panel.x + 10, panel.y + 10, panel.w - 20, 30);
    let rows = (0..n).map(|i| Rect::new(panel.x + 6, search.bottom() + 8 + i * 30, panel.w - 12, 28)).collect();
    let power = Rect::new(panel.x + 6, panel.bottom() - 38, panel.w - 12, 28);
    Menu { panel, search, rows, power }
}

/// Thai date and time (Thailand, UTC+7; the Buddhist year).
pub struct When {
    pub hour: u32,
    pub minute: u32,
    pub weekday: usize,
    pub day: u32,
    pub month: usize,
    pub year_be: i64,
}

pub const DAYS: [&str; 7] = ["อาทิตย์", "จันทร์", "อังคาร", "พุธ", "พฤหัสบดี", "ศุกร์", "เสาร์"];
pub const DAYS_SHORT: [&str; 7] = ["อา.", "จ.", "อ.", "พ.", "พฤ.", "ศ.", "ส."];
pub const MONTHS: [&str; 12] = ["มกราคม", "กุมภาพันธ์", "มีนาคม", "เมษายน", "พฤษภาคม", "มิถุนายน", "กรกฎาคม", "สิงหาคม", "กันยายน", "ตุลาคม", "พฤศจิกายน", "ธันวาคม"];
pub const MONTHS_SHORT: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];

impl When {
    /// From seconds since 1970 (UTC).
    pub fn from_unix(secs: i64) -> When {
        let t = secs + 7 * 3600;
        let days = t.div_euclid(86400);
        let sod = t.rem_euclid(86400);
        // civil from days (H. Hinnant's algorithm)
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        When { hour: (sod / 3600) as u32, minute: (sod / 60 % 60) as u32, weekday: (days + 4).rem_euclid(7) as usize, day: d as u32, month: (m - 1) as usize, year_be: y + 543 }
    }
}

/// Icons as alpha masks, by name.
pub type Icons = std::collections::HashMap<String, (Vec<u8>, usize, usize)>;

/// Everything the desktop draws with.
pub struct Look {
    pub regular: Vec<Font>,
    pub bold: Vec<Font>,
    pub cache: Cache,
    /// Glyphs of the bold fonts (their own cache: font numbers repeat between the two lists).
    pub cache_bold: Cache,
    pub icons: Icons,
    pub wallpaper: Vec<u32>,
    pub frosted: Vec<u32>,
    /// Lines already shaped: (text, size, bold).
    pub layouts: HashMap<(String, u32, bool), (Vec<Placed>, f32)>,
}

/// Everything there is to draw now.
pub struct Scene<'a> {
    pub windows: Vec<WinView<'a>>,
    /// The open windows for the dock: title, in front.
    pub tasks: Vec<(&'a str, bool)>,
    /// The name of the program in front, for the menu bar.
    pub app: &'a str,
    pub menu: Option<(&'a str, usize)>,
    pub thai: bool,
    pub when: When,
    pub pointer: (i32, i32),
    pub hover: Option<(usize, Part)>,
    pub toast: Option<&'a str>,
}

impl Look {
    /// A line shaped once and kept.
    fn shaped(&mut self, s: &str, size: f32, bold: bool) -> &(Vec<Placed>, f32) {
        let key = (s.to_string(), size.to_bits(), bold);
        if !self.layouts.contains_key(&key) {
            if self.layouts.len() > 4000 {
                self.layouts.clear();
            }
            let fonts: Vec<&Font> = if bold { self.bold.iter().collect() } else { self.regular.iter().collect() };
            let l = layout(&fonts, s, size);
            self.layouts.insert(key.clone(), l);
        }
        &self.layouts[&key]
    }

    pub fn width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        self.shaped(s, size, bold).1
    }
}

fn text(c: &mut Canvas, look: &mut Look, s: &str, size: f32, x: i32, y: i32, color: (u8, u8, u8), bold: bool) -> f32 {
    let (glyphs, w) = look.shaped(s, size, bold).clone();
    let Look { regular, bold: heavy, cache, cache_bold, .. } = look;
    let (fonts, cache): (Vec<&Font>, &mut Cache) = if bold { (heavy.iter().collect(), cache_bold) } else { (regular.iter().collect(), cache) };
    for g in &glyphs {
        let gy = g.y.round() as i32;
        let (b, xi) = cache.glyph(&fonts, g, size);
        c.mask(&b.cov, b.w, b.h, x + xi + b.left, y - gy + b.top, color);
    }
    w
}

/// Text cut to fit `max` pixels, with an ellipsis.
fn fit(look: &mut Look, s: &str, size: f32, bold: bool, max: f32) -> String {
    if look.width(s, size, bold) <= max {
        return s.to_string();
    }
    let stops = phai_font::shape::caret_stops(s);
    for &end in stops.iter().rev() {
        let t = format!("{}…", &s[..end]);
        if look.width(&t, size, bold) <= max {
            return t;
        }
    }
    String::new()
}

fn icon(c: &mut Canvas, look: &Look, name: &str, x: i32, y: i32, color: (u8, u8, u8)) {
    if let Some((a, w, h)) = look.icons.get(name) {
        c.mask(a, *w, *h, x, y, color);
    }
}

/// A capsule of glass with emerald light inside (the "สถานะ" button the owner chose).
fn capsule(c: &mut Canvas, look: &Look, r: Rect, lit: f32) {
    c.glass(r, r.h as f32 / 2.0, &look.frosted, 0.45, 0.35 + lit * 0.6);
    if lit > 0.0 {
        let cy = r.bottom() as f32;
        let cx = r.x as f32 + r.w as f32 / 2.0;
        c.round(r, r.h as f32 / 2.0, |x, y, _| {
            let d = (((x as f32 - cx) / (r.w as f32 * 0.6)).powi(2) + ((y as f32 - cy) / (r.h as f32 * 0.9)).powi(2)).sqrt();
            let a = ((1.0 - d).max(0.0) * 70.0 * lit) as u8;
            rgba(52, 211, 153, a)
        });
    }
}

/// Draws the whole scene (inside the canvas's clip).
pub fn draw(c: &mut Canvas, look: &mut Look, s: &Scene) {
    let (w, h) = (c.w as i32, c.h as i32);
    let wallpaper = std::mem::take(&mut look.wallpaper);
    c.copy_from(&wallpaper);
    look.wallpaper = wallpaper;
    // windows, bottom to top
    for (i, win) in s.windows.iter().enumerate() {
        let f = frame(win.rect);
        c.shadow(f, FRAME_R, 22.0, 8, if win.active { 0.55 } else { 0.38 });
        // glass only where the program's picture will not cover it: the title bar
        let keep = c.clip;
        if win.pic.is_some() {
            c.clip = c.clip.intersect(&Rect::new(f.x, f.y, f.w, TITLE_H + 2));
        }
        c.glass(f, FRAME_R, &look.frosted, if win.active { 0.42 } else { 0.55 }, if win.active { 0.2 } else { 0.06 });
        c.clip = keep;
        // the title in the middle, clear of the lights on the right
        let title = fit(look, win.title, 13.0, true, (win.rect.w - 96).max(0) as f32);
        let tw = look.width(&title, 13.0, true) as i32;
        let tx = (f.x + (f.w - tw) / 2).min(f.right() - 80 - tw).max(f.x + 12);
        text(c, look, &title, 13.0, tx, f.y + 19, if win.active { TEXT } else { DIM }, true);
        let colors = [(255, 95, 87), (40, 200, 120), (254, 188, 46)];
        for k in 0..3 {
            let b = button(win.rect, k);
            let hovered = s.hover.is_some_and(|(n, _)| n == i);
            let col = if win.active || hovered { colors[k as usize] } else { (80, 105, 92) };
            let (cx, cy) = (b.x as f32 + 6.0, b.y as f32 + 6.0);
            c.round(b, 6.0, |x, y, _| {
                let l = 1.0 - (((x as f32 - cx).powi(2) + (y as f32 - cy + 2.5).powi(2)).sqrt() / 7.0).min(1.0);
                let add = (l * 60.0) as u16;
                rgba((col.0 as u16 + add).min(255) as u8, (col.1 as u16 + add).min(255) as u8, (col.2 as u16 + add).min(255) as u8, 240)
            });
            if hovered {
                let m = 0x70_000000u32 | 0x0C_1810;
                match k {
                    0 => {
                        for d in -2..=2 {
                            c.fill(Rect::new(b.x + 5 + d, b.y + 5 + d, 2, 2), m);
                            c.fill(Rect::new(b.x + 5 + d, b.y + 5 - d, 2, 2), m);
                        }
                    }
                    1 => {
                        c.fill(Rect::new(b.x + 3, b.y + 5, 6, 2), m);
                        c.fill(Rect::new(b.x + 5, b.y + 3, 2, 6), m);
                    }
                    _ => c.fill(Rect::new(b.x + 3, b.y + 5, 6, 2), m),
                }
            }
        }
        match win.pic {
            Some((px, pw, src)) => {
                c.picture(px, pw, src, win.rect.x, win.rect.y, FRAME_R);
                for &(epx, ew, eh, ex, ey, popup) in &win.extras {
                    let r = Rect::new(ex, ey, ew as i32, eh as i32);
                    if popup {
                        c.shadow(r, 6.0, 14.0, 4, 0.45);
                    }
                    c.picture(epx, ew, Rect::new(0, 0, ew as i32, eh as i32), ex, ey, 0.0);
                }
            }
            None if win.setup.is_some() => draw_setup(c, look, win.rect, win.setup.unwrap_or(&Setup::default())),
            None => {
                let r = win.rect;
                c.round(Rect::new(r.x + 1, r.y, r.w - 2, r.h - 1), FRAME_R - 1.0, |_, _, _| rgba(8, 22, 15, 236));
                let mut y = r.y + 32;
                for (n, l) in win.lines.iter().enumerate() {
                    let (size, col, bold) = if n == 0 { (18.0, TEXT, true) } else { (13.0, DIM, false) };
                    text(c, look, l, size, r.x + 20, y, col, bold);
                    y += if n == 0 { 32 } else { 23 };
                }
            }
        }
        if win.active {
            c.round(f, FRAME_R, |_, _, d| if d > -1.2 { rgba(52, 211, 153, 60) } else { 0 });
        }
    }
    // the menu bar
    let mb = menubar(w);
    c.glass(Rect::new(-20, -20, w + 40, MENUBAR_H + 20), 0.0, &look.frosted, 0.5, 0.0);
    c.fill(Rect::new(0, MENUBAR_H - 1, w, 1), rgba(120, 255, 180, 40));
    if s.menu.is_some() {
        c.round(mb.start, 6.0, |_, _, _| rgba(52, 211, 153, 60));
    }
    icon(c, look, "mark-18", mb.start.x + 6, 5, EMERALD);
    text(c, look, "ไผ่", 13.0, mb.start.x + 28, 19, TEXT, true);
    if !s.app.is_empty() {
        let a = fit(look, s.app, 13.0, true, (w / 2) as f32);
        text(c, look, &a, 13.0, mb.start.right() + 14, 19, TEXT, true);
    }
    let lang = if s.thai { "ไทย" } else { "EN" };
    let lw = look.width(lang, 12.0, true) as i32;
    c.round(mb.lang, 6.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 70) } else { rgba(52, 211, 153, 26) });
    text(c, look, lang, 12.0, mb.lang.x + (mb.lang.w - lw) / 2, 18, TEXT, true);
    let clock = format!("{} {} {}  {:02}:{:02}", DAYS_SHORT[s.when.weekday], s.when.day, MONTHS_SHORT[s.when.month], s.when.hour, s.when.minute);
    let cw = look.width(&clock, 13.0, false) as i32;
    text(c, look, &clock, 13.0, w - cw - 14, 19, TEXT, false);
    // the dock
    let d = dock(w, h, APPS.len(), s.tasks.len());
    c.shadow(d.dock, 18.0, 18.0, 5, 0.45);
    c.glass(d.dock, 18.0, &look.frosted, 0.36, 0.2);
    let mut label: Option<(String, Rect)> = None;
    for (i, r) in d.apps.iter().enumerate() {
        let over = r.contains(s.pointer.0, s.pointer.1);
        icon(c, look, APPS[i].icon, r.x + 10, r.y + 10, if over { EMERALD } else { (215, 245, 228) });
        if over {
            label = Some((APPS[i].th.to_string(), *r));
        }
    }
    if !d.wins.is_empty() {
        let x = d.wins[0].x - 10;
        c.fill(Rect::new(x, d.dock.y + 12, 1, DOCK_H - 24), rgba(150, 255, 200, 60));
    }
    for (k, (title, active)) in s.tasks.iter().enumerate() {
        let r = d.wins[k];
        let over = r.contains(s.pointer.0, s.pointer.1);
        // the first letter, past a leading vowel (เ แ โ ใ ไ)
        let skip = title.char_indices().find(|(_, ch)| !matches!(ch, 'เ'..='ไ')).map(|(i, _)| i).unwrap_or(0);
        let rest = &title[skip..];
        let first: String = phai_font::shape::caret_stops(rest).get(1).map(|&e| rest[..e].to_string()).unwrap_or_default();
        let fw = look.width(&first, 20.0, true) as i32;
        text(c, look, &first, 20.0, r.x + (r.w - fw) / 2, r.y + 30, if over { EMERALD } else if *active { TEXT } else { DIM }, true);
        let dot = if *active { rgba(52, 211, 153, 255) } else { rgba(150, 205, 175, 160) };
        c.round(Rect::new(r.x + r.w / 2 - 2, d.dock.bottom() - 6, 4, 4), 2.0, |_, _, _| dot);
        if over {
            label = Some((title.to_string(), r));
        }
    }
    if let Some((t, r)) = label {
        let t = fit(look, &t, 12.0, false, 260.0);
        let tw = look.width(&t, 12.0, false) as i32;
        let p = Rect::new(r.x + r.w / 2 - tw / 2 - 10, d.dock.y - 30, tw + 20, 22);
        c.glass(p, 11.0, &look.frosted, 0.55, 0.2);
        text(c, look, &t, 12.0, p.x + 10, p.y + 15, TEXT, false);
    }
    // the menu, dropping from the bamboo mark
    if let Some((query, sel)) = s.menu {
        let found = find(query);
        let m = menu(found.len());
        c.shadow(m.panel, 12.0, 24.0, 8, 0.55);
        c.glass(m.panel, 12.0, &look.frosted, 0.5, 0.18);
        c.round(m.search, 8.0, |_, _, d| if d > -1.2 { rgba(52, 211, 153, 110) } else { rgba(0, 10, 6, 120) });
        icon(c, look, "search-16", m.search.x + 8, m.search.y + 7, DIM);
        let qx = m.search.x + 32;
        if query.is_empty() {
            text(c, look, "ค้นหาโปรแกรม  (~ สลับภาษา)", 13.0, qx, m.search.y + 20, (100, 150, 125), false);
            c.fill(Rect::new(qx - 2, m.search.y + 8, 1, 15), rgba(52, 211, 153, 255));
        } else {
            let qw = text(c, look, query, 14.0, qx, m.search.y + 20, TEXT, false) as i32;
            c.fill(Rect::new(qx + qw + 1, m.search.y + 7, 1, 17), rgba(52, 211, 153, 255));
        }
        for (k, &i) in found.iter().take(m.rows.len()).enumerate() {
            let r = m.rows[k];
            if k == sel {
                c.round(r, 7.0, |_, _, _| rgba(52, 211, 153, 70));
            }
            icon(c, look, &format!("{}-16", APPS[i].icon), r.x + 10, r.y + 6, if k == sel { EMERALD } else { DIM });
            text(c, look, APPS[i].th, 14.0, r.x + 36, r.y + 19, TEXT, false);
            let ew = look.width(APPS[i].en, 11.0, false) as i32;
            text(c, look, APPS[i].en, 11.0, r.right() - ew - 10, r.y + 18, (110, 165, 138), false);
        }
        if found.is_empty() {
            text(c, look, "ไม่พบโปรแกรมชื่อนี้", 13.0, m.panel.x + 20, m.search.bottom() + 26, DIM, false);
        }
        c.fill(Rect::new(m.panel.x + 12, m.power.y - 5, m.panel.w - 24, 1), rgba(150, 255, 200, 40));
        icon(c, look, "power-16", m.power.x + 10, m.power.y + 6, (248, 140, 140));
        text(c, look, "ปิดเครื่อง", 14.0, m.power.x + 36, m.power.y + 19, TEXT, false);
    }
    if let Some(t) = s.toast {
        let tw = look.width(t, 13.0, true) as i32;
        let r = Rect::new((w - tw) / 2 - 18, MENUBAR_H + 14, tw + 36, 30);
        c.shadow(r, 15.0, 16.0, 5, 0.45);
        capsule(c, look, r, 0.7);
        text(c, look, t, 13.0, r.x + 18, r.y + 20, TEXT, true);
    }
    pointer(c, s.pointer.0, s.pointer.1);
}

/// The installer window (ด7), in the same glass: what it shows.
#[derive(Debug, Clone, Default)]
pub struct Setup {
    /// 0 choose a disk, 1 installing, 2 done, 3 failed.
    pub page: u8,
    /// (device, what a person reads).
    pub disks: Vec<(String, String)>,
    pub chosen: Option<usize>,
    pub agreed: bool,
    pub step: String,
    pub done: usize,
    pub total: usize,
    pub error: Vec<String>,
}

/// What a click in the installer means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ctl {
    Disk(usize),
    Agree,
    Start,
    Restart,
    Again,
}

pub const SETUP_W: i32 = 560;
pub const SETUP_H: i32 = 360;

/// Where the installer's controls are, for window content `r`.
pub fn setup_controls(r: Rect, s: &Setup) -> Vec<(Rect, Ctl)> {
    let button = Rect::new(r.right() - 164, r.bottom() - 54, 144, 34);
    match s.page {
        0 => {
            let mut v: Vec<(Rect, Ctl)> = (0..s.disks.len().min(4)).map(|i| (Rect::new(r.x + 20, r.y + 116 + i as i32 * 38, r.w - 40, 34), Ctl::Disk(i))).collect();
            v.push((Rect::new(r.x + 20, r.bottom() - 98, r.w - 40, 30), Ctl::Agree));
            v.push((button, Ctl::Start));
            v
        }
        2 => vec![(button, Ctl::Restart)],
        3 => vec![(button, Ctl::Again)],
        _ => vec![],
    }
}

fn draw_setup(c: &mut Canvas, look: &mut Look, r: Rect, s: &Setup) {
    c.round(Rect::new(r.x + 1, r.y, r.w - 2, r.h - 1), FRAME_R - 1.0, |_, _, _| rgba(8, 22, 15, 236));
    let ctl = setup_controls(r, s);
    let button = |c: &mut Canvas, look: &mut Look, b: Rect, label: &str, on: bool| {
        capsule(c, look, b, if on { 0.9 } else { 0.1 });
        let lw = look.width(label, 15.0, true) as i32;
        text(c, look, label, 15.0, b.x + (b.w - lw) / 2, b.y + 23, if on { TEXT } else { (110, 150, 130) }, true);
    };
    match s.page {
        0 => {
            icon(c, look, "install", r.x + 22, r.y + 20, EMERALD);
            text(c, look, "ติดตั้ง Phai Desktop ลงเครื่องนี้", 20.0, r.x + 56, r.y + 40, TEXT, true);
            text(c, look, "ใช้ของในแผ่นนี้ทั้งหมด ไม่ต้องต่ออินเทอร์เน็ต ใช้เวลาไม่กี่นาที", 13.0, r.x + 56, r.y + 64, DIM, false);
            text(c, look, "เลือกดิสก์", 14.0, r.x + 24, r.y + 104, TEXT, true);
            if s.disks.is_empty() {
                text(c, look, "ไม่พบดิสก์ที่ติดตั้งได้ (ต้องมีอย่างน้อย 2 GB และไม่ได้ใช้อยู่)", 13.0, r.x + 24, r.y + 140, (251, 191, 36), false);
            }
            for (b, k) in &ctl {
                match k {
                    Ctl::Disk(i) => {
                        let on = s.chosen == Some(*i);
                        if on {
                            capsule(c, look, *b, 0.8);
                        } else {
                            c.round(*b, 10.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 50) } else { rgba(52, 211, 153, 14) });
                        }
                        icon(c, look, "disk-16", b.x + 12, b.y + 9, if on { EMERALD } else { DIM });
                        let t = fit(look, &s.disks[*i].1, 14.0, false, (b.w - 50) as f32);
                        text(c, look, &t, 14.0, b.x + 38, b.y + 22, TEXT, on);
                    }
                    Ctl::Agree => {
                        let bx = Rect::new(b.x + 4, b.y + 7, 16, 16);
                        c.round(bx, 4.0, |_, _, d| if d > -1.2 { rgba(251, 191, 36, 200) } else if s.agreed { rgba(251, 191, 36, 220) } else { rgba(0, 0, 0, 80) });
                        if s.agreed {
                            for k in 0..4 {
                                c.fill(Rect::new(bx.x + 3 + k, bx.y + 7 + k, 2, 2), rgba(20, 30, 10, 255));
                            }
                            for k in 0..6 {
                                c.fill(Rect::new(bx.x + 6 + k, bx.y + 10 - k, 2, 2), rgba(20, 30, 10, 255));
                            }
                        }
                        text(c, look, "ลบทุกอย่างบนดิสก์ที่เลือก ข้อมูลเดิมจะหายหมด", 14.0, b.x + 30, b.y + 21, (251, 205, 120), false);
                    }
                    Ctl::Start => button(c, look, *b, "ติดตั้ง", s.chosen.is_some() && s.agreed),
                    _ => {}
                }
            }
        }
        1 => {
            icon(c, look, "install", r.x + 22, r.y + 20, EMERALD);
            text(c, look, "กำลังติดตั้ง…", 20.0, r.x + 56, r.y + 40, TEXT, true);
            text(c, look, "อย่าปิดเครื่องระหว่างนี้", 13.0, r.x + 56, r.y + 64, DIM, false);
            text(c, look, &s.step, 16.0, r.x + 28, r.y + 140, TEXT, false);
            let bar = Rect::new(r.x + 28, r.y + 160, r.w - 56, 14);
            c.round(bar, 7.0, |_, _, d| if d > -1.2 { rgba(150, 255, 200, 60) } else { rgba(0, 0, 0, 110) });
            let k = if s.total > 0 { s.done as f32 / s.total as f32 } else { 0.0 };
            let fill = Rect::new(bar.x, bar.y, ((bar.w as f32) * k).max(14.0) as i32, bar.h);
            let (fx, fw) = (fill.x as f32, fill.w.max(1) as f32);
            c.round(fill, 7.0, |x, _, _| {
                let t = (x as f32 - fx) / fw;
                rgba((30.0 + 40.0 * t) as u8, (160.0 + 70.0 * t) as u8, (110.0 + 40.0 * t) as u8, 255)
            });
            let n = format!("ขั้นที่ {} จาก {}", s.done, s.total);
            text(c, look, &n, 13.0, r.x + 28, r.y + 200, DIM, false);
        }
        2 => {
            icon(c, look, "ok", r.x + 22, r.y + 20, EMERALD);
            text(c, look, "ติดตั้งเสร็จแล้ว", 20.0, r.x + 56, r.y + 40, TEXT, true);
            text(c, look, "เอาแผ่นออก แล้วเริ่มเครื่องใหม่", 15.0, r.x + 28, r.y + 110, TEXT, false);
            text(c, look, "เครื่องจะเปิดเข้า Phai Desktop จากดิสก์ได้เลย", 13.0, r.x + 28, r.y + 136, DIM, false);
            for (b, _) in &ctl {
                button(c, look, *b, "เริ่มเครื่องใหม่", true);
            }
        }
        _ => {
            icon(c, look, "error", r.x + 22, r.y + 20, (248, 113, 113));
            text(c, look, "ติดตั้งไม่สำเร็จ", 20.0, r.x + 56, r.y + 40, TEXT, true);
            text(c, look, "ดิสก์ยังใช้ไม่ได้ ลองอีกครั้งได้เลย ตัวติดตั้งจะเริ่มใหม่ตั้งแต่ต้น", 13.0, r.x + 56, r.y + 64, DIM, false);
            let mut y = r.y + 110;
            for l in s.error.iter().rev().take(5).rev() {
                let t = fit(look, l, 12.0, false, (r.w - 56) as f32);
                text(c, look, &t, 12.0, r.x + 28, y, (250, 170, 160), false);
                y += 20;
            }
            for (b, _) in &ctl {
                button(c, look, *b, "ลองอีกครั้ง", true);
            }
        }
    }
}

/// The arrow pointer at (x, y), its tip there.
pub fn pointer(c: &mut Canvas, x: i32, y: i32) {
    use phai_font::Cmd;
    let pts = [(0.0, 0.0), (0.0, 18.0), (4.6, 14.2), (7.6, 21.0), (10.8, 19.6), (7.9, 13.0), (13.4, 13.0)];
    let shape = |k: f32| {
        let mut v = vec![Cmd::Move(pts[0].0 * k, -pts[0].1 * k)];
        for p in &pts[1..] {
            v.push(Cmd::Line(p.0 * k, -p.1 * k));
        }
        v.push(Cmd::Close);
        v
    };
    let paint = |c: &mut Canvas, b: &phai_font::raster::Bitmap, ox: i32, oy: i32, col: (u8, u8, u8), alpha: f32| {
        let a: Vec<u8> = b.cov.iter().map(|&v| (v as f32 * alpha) as u8).collect();
        c.mask(&a, b.w, b.h, ox + b.left, oy + b.top, col);
    };
    let outer = phai_font::raster::rasterize(&shape(1.18), 1.0, 0.0);
    paint(c, &outer, x + 1, y + 2, (0, 0, 0), 0.35);
    paint(c, &outer, x - 1, y - 1, (4, 30, 18), 1.0);
    let inner = phai_font::raster::rasterize(&shape(1.0), 1.0, 0.0);
    paint(c, &inner, x + 1, y + 2, (240, 255, 247), 1.0);
}

/// Where the pointer is drawn (to redraw only there when only it moved).
pub fn pointer_rect(x: i32, y: i32) -> Rect {
    Rect::new(x - 3, y - 3, 22, 30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thai_time() {
        // 2026-12-02 12:00 UTC = 19:00 in Thailand, a Wednesday, 2569 BE
        let w = When::from_unix(1_796_212_800);
        assert_eq!((w.hour, w.minute, w.day, w.month, w.year_be, DAYS[w.weekday]), (19, 0, 2, 11, 2569, "พุธ"));
        let w = When::from_unix(0);
        assert_eq!((w.hour, w.day, w.month, w.year_be, DAYS[w.weekday]), (7, 1, 0, 2513, "พฤหัสบดี"));
    }

    #[test]
    fn search_finds_thai_and_english() {
        assert_eq!(find("คลิก"), vec![0]);
        assert_eq!(find("click"), vec![0]);
        assert_eq!(find("").len(), APPS.len());
        assert!(find("zzz").is_empty());
    }

    #[test]
    fn frame_parts() {
        let c = Rect::new(100, 100, 400, 300);
        assert_eq!(part(c, 300, 85), Some(Part::Title));
        assert_eq!(part(c, 200, 200), Some(Part::Content));
        let b = button(c, 0);
        assert_eq!(part(c, b.x + 6, b.y + 6), Some(Part::Close));
        assert!(b.x > 470, "on the right");
        assert_eq!(part(c, button(c, 1).x + 6, b.y + 6), Some(Part::Maximize));
        assert_eq!(part(c, button(c, 2).x + 6, b.y + 6), Some(Part::Minimize));
        assert_eq!(part(c, 498, 398), Some(Part::Grip));
        assert_eq!(part(c, 50, 50), None);
    }

    #[test]
    fn the_dock_is_in_the_middle() {
        let d = dock(1280, 800, 7, 2);
        assert_eq!(d.dock.x + d.dock.w / 2, 640);
        assert_eq!(d.dock.bottom(), 800 - DOCK_GAP);
        assert!(d.wins[0].x > d.apps[6].right() + 10);
    }
}
