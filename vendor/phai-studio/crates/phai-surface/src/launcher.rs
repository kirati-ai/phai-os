//! The program panel, as Windows 11's Start (phai-os's request 6). Lifted from phai-display's
//! shell, where it was made by hand first (`shell::menu`, its drawing and its keys; the owner,
//! 2026-12-05: "ต้องมี program panel ที่รวมทุก program", Windows' Start as the example; "ทำอะไรให้
//! เล็กๆ ดูมินิมอล หน่อย"): search on top; ปักหมุด as a grid and ทั้งหมด as group cards (four icons
//! each; a click shows its programs); what was searched for as a grid ([`crate::find`]: Thai without
//! its marks, the wrong keyboard too); the body scrolls; the person, lock, log out and power along
//! the bottom. A panel of class `launcher` in a Phai form, its programs the program's
//! ([`crate::Live::launchers`]); it fills the panel's place, so the form says where it stands.

use crate::{edit::EditKey, fit, rgba, Painter, Picture, Rect, Theme};

/// One program in the panel.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct App {
    /// What opening it sends the program (a command).
    pub id: String,
    /// Its name (Thai), shown.
    pub words: String,
    /// More names it is found by: English, its command.
    pub also: Vec<String>,
    /// Phai's icon, or its own picture.
    pub icon: String,
    pub picture: Option<Picture>,
    /// Its group among [`Launcher::groups`] (none, or one past them: อื่น ๆ).
    pub group: Option<usize>,
    /// Marks on its icon's corner, as a list row's ([`crate::list::Row::badges`]): `shield` for a program
    /// that asks for the owner's password first (Windows' shield; the owner, 2026-12-15).
    pub badges: Vec<String>,
}

impl App {
    pub fn new(id: impl Into<String>, words: impl Into<String>) -> App {
        App { id: id.into(), words: words.into(), ..App::default() }
    }
    pub fn icon(mut self, name: impl Into<String>) -> App {
        self.icon = name.into();
        self
    }
    pub fn also(mut self, words: impl Into<String>) -> App {
        self.also.push(words.into());
        self
    }
    pub fn group(mut self, g: usize) -> App {
        self.group = Some(g);
        self
    }
    pub fn badge(mut self, icon: impl Into<String>) -> App {
        self.badges.push(icon.into());
        self
    }
}

/// The panel's programs and its state: what is typed, the group open, the scroll, the one chosen.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Launcher {
    pub apps: Vec<App>,
    /// ปักหมุด: places in `apps`.
    pub pinned: Vec<usize>,
    /// The groups' names (อินเทอร์เน็ต, งานเอกสาร...); none: ทั้งหมด is a grid of every program.
    pub groups: Vec<String>,
    pub query: String,
    /// The group shown alone (a card clicked).
    pub open: Option<usize>,
    /// Pixels the body is scrolled.
    pub scroll: i32,
    /// The program chosen by the keys: its place among all the view's programs (the search's, the
    /// group's, or ปักหมุด then ทั้งหมด), scrolled into sight or not.
    pub chosen: usize,
    /// Who is signed in, at the bottom.
    pub person: String,
    /// The heading over the panel's programs in ทั้งหมด's place (บริการเซิร์ฟเวอร์: a panel of one kind of
    /// program); empty: ทั้งหมด.
    pub title: String,
    /// How much larger the words are than Phai's own (the desktop's text size over 13 px, as
    /// phai-display's แผงควบคุม > หน้าตา > ขนาดตัวอักษร sets it); 0 or 1: Phai's own. What holds
    /// words grows with them: the search field, the cells, the headings, the bottom row.
    pub text_k: f32,
}

/// A size that holds words, grown with them (phai-display's `tx`): never smaller than it is at
/// the smallest text, 11 px.
pub fn tx(l: &Launcher, v: i32) -> i32 {
    let k = if l.text_k > 0.0 { l.text_k } else { 1.0 };
    ((v as f32 * k).round() as i32).max(v * 11 / 13)
}

/// A place to click in the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    App(usize),
    Group(usize),
    /// Back from a group to ทั้งหมด.
    Back,
    Lock,
    Logout,
    Power,
}

impl Item {
    /// Its spring's part of a name (`#app3`, `#lock`).
    pub fn key(&self) -> String {
        match self {
            Item::App(i) => format!("#app{i}"),
            Item::Group(k) => format!("#group{k}"),
            Item::Back => "#back".into(),
            Item::Lock => "#lock".into(),
            Item::Logout => "#logout".into(),
            Item::Power => "#power".into(),
        }
    }
}

/// The panel's parts in its place.
pub struct Places {
    pub panel: Rect,
    pub search: Rect,
    /// Where the body scrolls (items outside it are not drawn or hit).
    pub body: Rect,
    /// Every place to click, the scroll applied.
    pub items: Vec<(Rect, Item)>,
    /// Section names and where they are drawn.
    pub heads: Vec<(Rect, String)>,
    /// How tall the body's content is (the scroll stops at its end).
    pub content_h: i32,
    pub person: Rect,
}

/// A cell of the grid: room for the icon and its name on two lines (a long name, จัดการเซิร์ฟเวอร์ไผ่,
/// is broken between words rather than cut; phai-os, 2026-12-12).
pub const CELL: (i32, i32) = (88, 90);

/// A program's name in its cell, `room` pixels wide at 12 px: one line when it fits, else two broken
/// between words (the painter's breaks, so Thai between its words), the second cut with … when it is
/// still too long.
pub fn name_lines(p: &mut dyn Painter, s: &str, room: f32) -> Vec<String> {
    if p.width(s, 12.0, false) <= room {
        return vec![s.to_string()];
    }
    let lines = crate::edit::wrap(p, s, 12.0, room);
    match lines.as_slice() {
        [(a, b), _, ..] => vec![s[*a..*b].trim_end().to_string(), fit(p, s[*b..].trim_start(), 12.0, false, room)],
        _ => vec![fit(p, s, 12.0, false, room)],
    }
}

/// The words of the panel, in Thai or in English.
fn words(english: bool) -> [&'static str; 6] {
    if english {
        ["Pinned", "All", "Other", "Search programs", "No program by that name", "User"]
    } else {
        ["ปักหมุด", "ทั้งหมด", "อื่น ๆ", "ค้นหาโปรแกรม", "ไม่พบโปรแกรมชื่อนี้", "ผู้ใช้"]
    }
}

/// Program `i`'s group as drawn: one past the groups (อื่น ๆ) when it has none or one not there.
fn group_of(l: &Launcher, i: usize) -> usize {
    l.apps[i].group.filter(|&g| g < l.groups.len()).unwrap_or(l.groups.len())
}

/// The groups that have programs (อื่น ๆ last, when some program has no group).
fn used_groups(l: &Launcher) -> Vec<usize> {
    let mut has = vec![false; l.groups.len() + 1];
    for i in 0..l.apps.len() {
        has[group_of(l, i)] = true;
    }
    (0..has.len()).filter(|&g| has[g]).collect()
}

/// A group's name (อื่น ๆ for the one past them).
pub fn group_name(l: &Launcher, g: usize, english: bool) -> String {
    l.groups.get(g).cloned().unwrap_or_else(|| words(english)[2].to_string())
}

/// The programs a search finds, best first ([`crate::find`]).
pub fn found(l: &Launcher) -> Vec<usize> {
    crate::find::find(&l.query, l.apps.iter().map(|a| std::iter::once(a.words.as_str()).chain(a.also.iter().map(String::as_str))))
}

/// How many cells across a panel `r` holds.
pub fn cols(r: Rect, l: &Launcher) -> usize {
    ((r.w - 40) / tx(l, CELL.0)).clamp(1, 6) as usize
}

/// The width of a panel of `cols` cells (what [`cols`] gives back for it).
pub fn width_for(cols: usize, l: &Launcher) -> i32 {
    cols as i32 * tx(l, CELL.0) + 40
}

/// The panel's parts when it fills `r`.
pub fn places(r: Rect, l: &Launcher, english: bool) -> Places {
    // a cell: the icon (32) and its name under it, the name's room grown with the words
    let cw = tx(l, CELL.0);
    let ch = CELL.1 - 32 + tx(l, 32);
    let cols = cols(r, l) as i32;
    let panel = r;
    let pw = panel.w;
    let search = Rect::new(panel.x + 20, panel.y + 14, pw - 40, tx(l, 28));
    let top = 24 + tx(l, 28);
    let bar_h = tx(l, 30);
    let body = Rect::new(panel.x + 8, panel.y + top, pw - 16, (panel.h - top - bar_h - 22).max(0));
    let mut items = Vec::new();
    let mut heads = Vec::new();
    let x0 = panel.x + 20 + ((pw - 40) - cols * cw) / 2;
    let mut y = body.y + 6 - l.scroll;
    let grid = |items: &mut Vec<(Rect, Item)>, y: &mut i32, list: &[usize]| {
        for (k, &i) in list.iter().enumerate() {
            let k = k as i32;
            items.push((Rect::new(x0 + (k % cols) * cw, *y + (k / cols) * ch, cw - 4, ch - 4), Item::App(i)));
        }
        *y += (list.len() as i32 + cols - 1) / cols * ch;
    };
    let w = words(english);
    let groups = used_groups(l);
    if !l.query.trim().is_empty() {
        grid(&mut items, &mut y, &found(l));
    } else if let Some(g) = l.open.filter(|g| groups.contains(g)) {
        heads.push((Rect::new(x0 + 40, y, pw - 80, 30), group_name(l, g, english)));
        items.push((Rect::new(x0, y, 34, 30), Item::Back));
        y += 40;
        let list: Vec<usize> = (0..l.apps.len()).filter(|&i| group_of(l, i) == g).collect();
        grid(&mut items, &mut y, &list);
    } else {
        let pinned: Vec<usize> = l.pinned.iter().copied().filter(|&i| i < l.apps.len()).collect();
        if !pinned.is_empty() {
            heads.push((Rect::new(x0 + 6, y, 200, tx(l, 22)), w[0].into()));
            y += tx(l, 26);
            grid(&mut items, &mut y, &pinned);
        }
        let all = if l.title.is_empty() { w[1].into() } else { l.title.clone() };
        heads.push((Rect::new(x0 + 6, y + 4, 200, tx(l, 22)), all));
        y += tx(l, 30);
        if l.groups.is_empty() {
            // no groups: every program in one grid
            let all: Vec<usize> = (0..l.apps.len()).collect();
            grid(&mut items, &mut y, &all);
        } else {
            let per = 3;
            let card_w = (pw - 40 - (per - 1) * 12) / per;
            // a card: four icons in two rows, its name under them
            let card_h = 80 + tx(l, 20);
            for (k, &g) in groups.iter().enumerate() {
                let k = k as i32;
                items.push((Rect::new(panel.x + 20 + (k % per) * (card_w + 12), y + (k / per) * (card_h + 4), card_w, card_h), Item::Group(g)));
            }
            y += (groups.len() as i32 + per - 1) / per * (card_h + 4);
        }
    }
    let content_h = y + l.scroll - body.y + 8;
    let mut items: Vec<(Rect, Item)> = items.into_iter().filter(|(r, it)| matches!(it, Item::Back) || (r.bottom() > body.y && r.y < body.bottom())).collect();
    let bar_y = panel.bottom() - bar_h - 10;
    let person = Rect::new(panel.x + 20, bar_y, (pw - 40 - 3 * 36).clamp(0, tx(l, 240)), bar_h);
    items.push((Rect::new(panel.right() - 20 - 3 * 36, bar_y, 32, bar_h), Item::Lock));
    items.push((Rect::new(panel.right() - 20 - 2 * 36, bar_y, 32, bar_h), Item::Logout));
    items.push((Rect::new(panel.right() - 20 - 36, bar_y, 32, bar_h), Item::Power));
    Places { panel, search, body, items, heads, content_h, person }
}

/// The programs shown, in order (what the keys move through and Enter opens).
pub fn shown(p: &Places) -> Vec<usize> {
    p.items.iter().filter_map(|(_, it)| if let Item::App(i) = it { Some(*i) } else { None }).collect()
}

/// What is at (x, y) in the panel filling `r`.
pub fn hit(r: Rect, l: &Launcher, x: i32, y: i32) -> Option<Item> {
    let p = places(r, l, false);
    p.items.iter().find(|(ir, it)| ir.contains(x, y) && (!matches!(it, Item::App(_) | Item::Group(_)) || p.body.contains(x, y))).map(|(_, it)| *it)
}

/// A click: a group opens, back closes it (both scroll to the top); the item, for the program to
/// open a program, lock, log out or turn off.
pub fn click(r: Rect, l: &mut Launcher, x: i32, y: i32) -> Option<Item> {
    let it = hit(r, l, x, y)?;
    match it {
        Item::Group(g) => {
            l.open = Some(g);
            l.scroll = 0;
            l.chosen = 0;
        }
        Item::Back => {
            l.open = None;
            l.scroll = 0;
            l.chosen = 0;
        }
        _ => {}
    }
    Some(it)
}

/// The wheel: `px` pixels down (up when negative), kept between the top and the content's end.
pub fn scroll(r: Rect, l: &mut Launcher, px: i32) {
    let p = places(r, l, false);
    l.scroll = (l.scroll + px).clamp(0, (p.content_h - p.body.h).max(0));
}

/// What a key did to the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyDid {
    /// Enter: open program `i` (the chosen, or the first found).
    Open(usize),
    /// The words or the choice changed: draw again.
    Changed,
    Nothing,
}

/// A key typed while the panel is open: letters search (Backspace takes the last letter with its
/// marks, as `stops` says), ← → move the choice one, ↑ ↓ a row, Enter opens it. Escape is the
/// program's (it closes the panel).
pub fn key(r: Rect, l: &mut Launcher, k: EditKey, stops: &mut dyn FnMut(&str) -> Vec<usize>) -> KeyDid {
    let cols = cols(r, l);
    match k {
        EditKey::Char(c) if !c.is_control() => {
            l.query.push(c);
            l.chosen = 0;
            l.scroll = 0;
        }
        EditKey::Backspace => {
            let s = stops(&l.query);
            let cut = s.iter().rev().find(|&&i| i < l.query.len()).copied().unwrap_or(0);
            l.query.truncate(cut);
            l.chosen = 0;
            l.scroll = 0;
        }
        EditKey::Right => l.chosen += 1,
        EditKey::Left => l.chosen = l.chosen.saturating_sub(1),
        EditKey::Down => l.chosen += cols,
        EditKey::Up => l.chosen = l.chosen.saturating_sub(cols),
        EditKey::Enter => {
            let list = view_apps(r, l);
            return list.get(l.chosen.min(list.len().saturating_sub(1))).map_or(KeyDid::Nothing, |&i| KeyDid::Open(i));
        }
        _ => return KeyDid::Nothing,
    }
    let n = view_apps(r, l).len();
    l.chosen = l.chosen.min(n.saturating_sub(1));
    keep_chosen_shown(r, l);
    KeyDid::Changed
}

/// Scrolls so the chosen program's row is inside the body.
fn keep_chosen_shown(r: Rect, l: &mut Launcher) {
    // the chosen one's place with no scroll, against the body's
    let p = places(r, l, false);
    let all = full_rects(r, l);
    let Some(&(cr, _)) = all.iter().filter(|(_, it)| matches!(it, Item::App(_))).nth(l.chosen) else { return };
    let top = cr.y - p.body.y - 6;
    if top < l.scroll {
        l.scroll = top.max(0);
    } else if cr.bottom() - l.scroll > p.body.bottom() {
        l.scroll = cr.bottom() - p.body.bottom() + 6;
    }
}

/// Every program's place with no scroll and nothing cut off.
fn full_rects(r: Rect, l: &Launcher) -> Vec<(Rect, Item)> {
    let mut tall = l.clone();
    tall.scroll = 0;
    places(Rect::new(r.x, r.y, r.w, r.h.max(1) + 1_000_000), &tall, false).items
}

/// Every program of the view, in order, scrolled into sight or not (what the keys move through).
pub fn view_apps(r: Rect, l: &Launcher) -> Vec<usize> {
    full_rects(r, l).iter().filter_map(|(_, it)| if let Item::App(i) = it { Some(*i) } else { None }).collect()
}

/// Draws the panel filling `r`; `lit(item)` is its spring (under the pointer).
pub fn draw(p: &mut dyn Painter, r: Rect, l: &Launcher, t: &Theme, english: bool, lit: &dyn Fn(&Item) -> f32) {
    let m = places(r, l, english);
    let w = words(english);
    let list = shown(&m);
    // on glass the person's look when one is set (its window colour, rim and field, as every other
    // glass of Phai's takes them through look::theme), Look 2's own deep green when none: until
    // 2026-12-12 the panel kept the deep green under a light look (ป่าไผ่ยามเช้า), its words the
    // look's dark ink on it (the owner: "ทำไมสีต่างกัน")
    let look = t.glass && crate::look::palette().is_some();
    let edge = if look { crate::look::rim(120) } else if t.glass { 0xFF2E_5C46 } else { t.lit(60) };
    // Look 2: rounded frosted glass, its rim the menu bar's line; a shadow under it
    p.shadow(m.panel, 16.0);
    p.glass(m.panel, 16.0, 0.5, 0.0);
    let inside = if look { rgba(t.menu.0, t.menu.1, t.menu.2, 190) } else if t.glass { rgba(6, 20, 13, 160) } else { rgba(t.menu.0, t.menu.1, t.menu.2, 235) };
    p.round(m.panel, 16.0, &mut |_, _, d| if d > -1.0 { edge } else { inside });
    // the search field: dark and rounded, its rim the line's colour, a caret after the words
    let field = if look { rgba(t.field.0, t.field.1, t.field.2, 150) } else if t.glass { rgba(0, 0, 0, 70) } else { rgba(t.field.0, t.field.1, t.field.2, t.field_a) };
    p.round(m.search, 10.0, &mut |_, _, d| if d > -1.0 { edge } else { field });
    p.icon("search-16", m.search.x + 10, m.search.y + (m.search.h - 16) / 2, t.dim);
    let qx = m.search.x + 32;
    let caret = rgba(t.accent.0, t.accent.1, t.accent.2, 255);
    if l.query.is_empty() {
        p.text(w[3], 12.0, qx, m.search.y + m.search.h * 2 / 3, t.dim, false);
        p.fill(Rect::new(qx - 2, m.search.y + m.search.h / 4, 1, m.search.h / 2), caret);
    } else {
        let q = fit(p, &l.query, 13.0, false, (m.search.right() - qx - 8) as f32);
        let qw = p.text(&q, 13.0, qx, m.search.y + m.search.h * 2 / 3, t.text, false) as i32;
        p.fill(Rect::new(qx + qw + 1, m.search.y + m.search.h / 4, 1, m.search.h / 2), caret);
    }
    // the body, clipped to where it scrolls
    p.clip(Some(m.body));
    for (hr, words) in &m.heads {
        p.text(words, 11.5, hr.x, hr.y + hr.h * 3 / 4, t.dim, true);
    }
    let view = view_apps(r, l);
    let chosen = view.get(l.chosen.min(view.len().saturating_sub(1))).copied();
    for (ir, it) in &m.items {
        match *it {
            Item::App(i) => {
                let a = &l.apps[i];
                let on = chosen == Some(i) && !list.is_empty();
                let over = lit(it);
                if on {
                    p.round(*ir, 10.0, &mut |_, _, _| rgba(t.accent.0, t.accent.1, t.accent.2, 64));
                } else if over > 0.01 {
                    p.round(*ir, 10.0, &mut |_, _, _| t.lit((over * 30.0) as u8));
                }
                // its icon at 32; its name under it, regular weight, on two lines when it is long
                let place = Rect::new(ir.x + (ir.w - 32) / 2, ir.y + 8, 32, 32);
                app_icon(p, a, place, if on { t.accent } else { t.text });
                crate::list::draw_badges(p, &a.badges, place.grow(3));
                for (k, name) in name_lines(p, &a.words, (ir.w - 6) as f32).iter().enumerate() {
                    let nw = p.width(name, 12.0, false) as i32;
                    p.text(name, 12.0, ir.x + (ir.w - nw) / 2, ir.y + 44 + tx(l, 14) + k as i32 * tx(l, 16), t.text, false);
                }
            }
            Item::Group(g) => {
                // a card of the group's first four programs, its name inside it at the foot
                let card = *ir;
                let over = lit(it) > 0.5;
                let fill = t.lit(if over { 26 } else { 14 });
                p.round(card, 12.0, &mut |_, _, d| if d > -1.0 { edge } else { fill });
                let mine: Vec<usize> = (0..l.apps.len()).filter(|&i| group_of(l, i) == g).take(4).collect();
                for (j, &i) in mine.iter().enumerate() {
                    let (gx, gy) = (card.x + card.w / 2 - 34 + (j as i32 % 2) * 40, card.y + 10 + (j as i32 / 2) * 32);
                    app_icon(p, &l.apps[i], Rect::new(gx, gy, 28, 28), t.text);
                }
                let name = fit(p, &group_name(l, g, english), 12.0, false, (card.w - 12) as f32);
                let nw = p.width(&name, 12.0, false) as i32;
                p.text(&name, 12.0, card.x + (card.w - nw) / 2, card.bottom() - 10, t.text, false);
            }
            Item::Back => {
                let (rim, fill) = (t.lit(60), rgba(t.accent.0, t.accent.1, t.accent.2, 20));
                p.round(*ir, 8.0, &mut |_, _, d| if d > -1.2 { rim } else { fill });
                p.icon("back-16", ir.x + (ir.w - 16) / 2, ir.y + (ir.h - 16) / 2, t.text);
            }
            _ => {}
        }
    }
    if list.is_empty() && !l.query.trim().is_empty() {
        let tw = p.width(w[4], 13.0, false) as i32;
        p.text(w[4], 13.0, m.panel.x + (m.panel.w - tw) / 2, m.body.y + 60, t.dim, false);
    }
    p.clip(None);
    // the bottom row: the person, then lock, log out and power
    p.fill(Rect::new(m.panel.x + 1, m.person.y - 8, m.panel.w - 2, 1), edge);
    p.icon("user-16", m.person.x + 2, m.person.y + (m.person.h - 16) / 2, t.accent);
    let who = fit(p, if l.person.is_empty() { w[5] } else { &l.person }, 12.0, false, (m.person.w - 30) as f32);
    p.text(&who, 12.0, m.person.x + 26, m.person.y + m.person.h * 2 / 3, t.text, false);
    for (ir, it) in &m.items {
        let (ic, col) = match it {
            Item::Lock => ("key-16", t.text),
            Item::Logout => ("user-16", t.text),
            Item::Power => ("power-16", if crate::modern::is_light(t) { (200, 40, 40) } else { (248, 140, 140) }),
            _ => continue,
        };
        if lit(it) > 0.01 {
            p.round(*ir, 8.0, &mut |_, _, _| rgba(t.accent.0, t.accent.1, t.accent.2, 50));
        }
        p.icon(ic, ir.x + (ir.w - 16) / 2, ir.y + (ir.h - 16) / 2, col);
    }
    // icons alone do not say what they do: a tip while one is pointed at, over all the rest
    let pointed = m.items.iter().filter_map(|(ir, it)| Some((lit(it), ir, tip(it, english)?))).filter(|x| x.0 > 0.5);
    if let Some((_, ir, words)) = pointed.max_by(|a, b| a.0.total_cmp(&b.0)) {
        crate::menu::draw_tip(p, words, *ir, m.panel, t);
    }
}

/// What a button that is only an icon says while it is pointed at: its name, then what a press brings.
pub fn tip(it: &Item, english: bool) -> Option<&'static str> {
    Some(match (it, english) {
        (Item::Lock, false) => "ล็อกหน้าจอ\nโปรแกรมที่เปิดไว้ยังอยู่",
        (Item::Lock, true) => "Lock\nOpen programs stay open",
        (Item::Logout, false) => "ออกจากระบบ\nปิดโปรแกรมที่เปิดไว้ กลับไปหน้าเข้าระบบ",
        (Item::Logout, true) => "Log out\nCloses open programs, back to sign-in",
        (Item::Power, false) => "ปิดเครื่อง\nถามก่อนปิด",
        (Item::Power, true) => "Shut down\nAsks first",
        (Item::Back, false) => "กลับไปทุกหมวด",
        (Item::Back, true) => "Back to all groups",
        _ => return None,
    })
}

/// A program's own picture, or Phai's icon, filling `place`.
fn app_icon(p: &mut dyn Painter, a: &App, place: Rect, colour: crate::Rgb) {
    if let Some(pic) = &a.picture {
        p.image(&pic.rgba, pic.w, pic.h, crate::list::fit_in(pic.w, pic.h, place));
    } else if !a.icon.is_empty() {
        p.app_icon(&a.icon, place, colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// phai-display's programs, as its shell had them (its test `the_program_panel_fits_the_screen`).
    fn desktop() -> Launcher {
        let groups = ["อินเทอร์เน็ต", "งานเอกสาร", "รูป เพลง และวิดีโอ", "เครื่องมือ", "โปรแกรม Windows", "ทดลอง"].map(String::from).to_vec();
        let mut apps = vec![
            App::new("phai-files", "ไฟล์").also("Files").icon("folder").group(3),
            App::new("phai-notes", "สมุดจด").also("Notes").icon("document").group(1),
            App::new("phai-view", "ดูรูป").also("Pictures").icon("picture").group(2),
            App::new("foot", "เทอร์มินัล").also("Terminal").icon("terminal").group(3),
            App::new("phai-calc", "เครื่องคิดเลข").also("Calculator").icon("calc").group(3),
            App::new("phai-win run a", "โปรแกรม Windows").icon("window").group(4),
            App::new("weston-flower", "ดอกไม้").icon("flower").group(5),
        ];
        for i in 0..60 {
            apps.push(App::new(format!("tool{i}"), format!("เครื่องมือ {i}")).icon("settings").group(3));
        }
        apps.push(App::new("loose", "ไม่มีกลุ่ม").icon("help"));
        Launcher { apps, pinned: vec![0, 1, 2, 3, 4], groups, ..Launcher::default() }
    }

    fn panel(w: i32, h: i32) -> Rect {
        let pw = width_for(cols(Rect::new(0, 0, w - 80, h), &Launcher::default()), &Launcher::default());
        Rect::new((w - pw) / 2, 28 + 12, pw, (h - 74 - 40).min(540))
    }

    /// Larger words (the desktop's text size, phai-display's 11 to 24 px): the cells, the field and
    /// the rows grow with them, as phai-display's own panel did; everything still in the panel.
    #[test]
    fn a_long_name_takes_two_lines_broken_between_words() {
        struct Mono;
        impl Painter for Mono {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.width(s, size, b)
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        // 7 px a letter: "Phai Server " (a line keeps the space it breaks after, as edit::wrap does) is 84
        let room = 90.0;
        assert_eq!(name_lines(&mut Mono, "Phai Files", room), vec!["Phai Files"], "one line when it fits");
        assert_eq!(name_lines(&mut Mono, "Phai Server Manager", room), vec!["Phai Server", "Manager"]);
        let three = name_lines(&mut Mono, "Phai Server Manager Of The Whole Office", room);
        assert_eq!(three.len(), 2, "never more than two lines");
        assert!(three[1].ends_with('…') && Mono.width(&three[1], 12.0, false) <= room, "{three:?}");
        // the grid has room for both lines under the icon
        let l = Launcher::default();
        assert!(44 + tx(&l, 14) + tx(&l, 16) + 4 <= CELL.1 - 4, "the second line inside its cell");
    }

    /// Pointed at, a button of the foot says what it does, inside the panel; not pointed at, nothing is said.
    #[test]
    fn the_foot_s_icons_say_what_they_do() {
        #[derive(Default)]
        struct Words(Vec<(String, i32, i32)>);
        impl Painter for Words {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, x: i32, y: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.0.push((s.to_string(), x, y));
                self.width(s, size, b)
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 6.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let (l, r) = (desktop(), panel(1366, 768));
        for (it, name) in [(Item::Lock, "ล็อกหน้าจอ"), (Item::Logout, "ออกจากระบบ"), (Item::Power, "ปิดเครื่อง")] {
            let mut p = Words::default();
            draw(&mut p, r, &l, &Theme::default(), false, &|i| if *i == it { 1.0 } else { 0.0 });
            let button = places(r, &l, false).items.iter().find(|(_, i)| *i == it).unwrap().0;
            let (_, x, y) = p.0.iter().find(|(s, ..)| s == name).unwrap_or_else(|| panic!("{name}: {:?}", p.0));
            assert!(r.contains(*x, *y) && *y < button.y, "{name} at {x},{y}, its button {button:?}");
            for (en, lines) in [(false, 2), (true, 2)] {
                assert_eq!(tip(&it, en).unwrap().lines().count(), lines);
            }
        }
        let mut p = Words::default();
        draw(&mut p, r, &l, &Theme::default(), false, &|_| 0.0);
        assert!(!p.0.iter().any(|(s, ..)| s == "ปิดเครื่อง"));
    }

    #[test]
    fn a_program_that_asks_the_owner_has_a_shield_on_its_icon() {
        #[derive(Default)]
        struct Icons(Vec<String>);
        impl Painter for Icons {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, _: i32, _: i32, _: (u8, u8, u8), b: bool) -> f32 {
                self.width(s, size, b)
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, name: &str, _: i32, _: i32, _: (u8, u8, u8)) {
                self.0.push(name.to_string());
            }
        }
        let mut l = desktop();
        l.apps[3] = l.apps[3].clone().badge("shield");
        let mut p = Icons::default();
        draw(&mut p, panel(1280, 800), &l, &Theme::default(), false, &|_| 0.0);
        assert_eq!(p.0.iter().filter(|n| *n == "shield").count(), 1, "one shield, on เทอร์มินัล: {:?}", p.0);
    }

    #[test]
    fn the_panel_grows_with_the_desktop_s_words() {
        let own = desktop();
        assert_eq!((tx(&own, 88), tx(&own, 28)), (88, 28), "0: Phai's own size");
        for k in [11.0 / 13.0, 1.0, 18.0 / 13.0, 24.0 / 13.0] {
            let mut l = desktop();
            l.text_k = k;
            let pw = width_for(3, &l);
            assert_eq!(cols(Rect::new(0, 0, pw, 600), &l), 3, "the width for three cells holds three: {k}");
            let r = Rect::new(100, 40, pw, 600);
            let m = places(r, &l, false);
            assert_eq!(m.search.h, tx(&l, 28));
            assert!(m.items.iter().all(|(ir, _)| ir.x >= m.panel.x && ir.right() <= m.panel.right()), "{k}");
            let cell = m.items.iter().find(|(_, it)| matches!(it, Item::App(_))).unwrap().0;
            assert_eq!(cell.w, tx(&l, CELL.0) - 4);
            assert!(m.person.bottom() <= m.panel.bottom() && m.body.bottom() <= m.person.y, "{k}");
        }
        let mut big = desktop();
        big.text_k = 24.0 / 13.0;
        assert!(tx(&big, 88) > 150 && tx(&own, 88) == 88);
        let mut small = desktop();
        small.text_k = 0.5;
        assert_eq!(tx(&small, 26), 22, "never below the smallest text's room");
    }

    #[test]
    fn the_program_panel_fits_its_place() {
        let l = desktop();
        for (w, h) in [(800, 600), (1280, 800), (1920, 1080), (1024, 768), (300, 200)] {
            let r = panel(w, h);
            let m = places(r, &l, false);
            assert!(m.items.iter().all(|(ir, _)| ir.x >= m.panel.x && ir.right() <= m.panel.right()), "{w}x{h}");
            assert!(m.heads.iter().any(|(_, t)| t == "ปักหมุด") && m.heads.iter().any(|(_, t)| t == "ทั้งหมด"));
            for it in [Item::Lock, Item::Logout, Item::Power] {
                assert!(m.items.iter().any(|(_, x)| *x == it));
            }
        }
        let r = panel(1280, 800);
        // a group alone, and a way back
        let mut g = desktop();
        g.open = Some(3);
        let m = places(r, &g, false);
        assert!(m.items.iter().any(|(_, x)| *x == Item::Back));
        assert!(shown(&m).iter().all(|&i| group_of(&g, i) == 3));
        // the one without a group is under อื่น ๆ, a card of its own
        let all = places(r, &l, false);
        assert!(all.items.iter().any(|(_, x)| *x == Item::Group(6)));
        assert_eq!(group_name(&l, 6, false), "อื่น ๆ");
        // a search finds by Thai, English, and the wrong keyboard; nothing: no programs
        let mut s = desktop();
        s.query = "เครื่องคิด".into();
        assert_eq!(shown(&places(r, &s, false)).first(), Some(&4));
        s.query = "calc".into();
        assert_eq!(shown(&places(r, &s, false)), [4]);
        s.query = crate::find::swap_layout("calc");
        assert_eq!(shown(&places(r, &s, false)), [4]);
        s.query = "zzzz-nothing".into();
        assert!(shown(&places(r, &s, false)).is_empty());
        // scrolled to its end, the last row is still inside the body
        let mut end = desktop();
        end.open = Some(3);
        scroll(r, &mut end, 1_000_000);
        let m = places(r, &end, false);
        assert!(end.scroll > 0 && end.scroll == (m.content_h - m.body.h).max(0));
        let last = shown(&m).last().copied();
        assert_eq!(last, Some(66), "the last tool");
        scroll(r, &mut end, -2_000_000);
        assert_eq!(end.scroll, 0);
    }

    #[test]
    fn clicks_and_keys_as_the_desktop_had_them() {
        let r = panel(1280, 800);
        let mut l = desktop();
        // a card opens its group, back closes it
        let (card, _) = *places(r, &l, false).items.iter().find(|(_, x)| *x == Item::Group(3)).unwrap();
        assert_eq!(click(r, &mut l, card.x + 5, card.y + 5), Some(Item::Group(3)));
        assert_eq!(l.open, Some(3));
        let (back, _) = *places(r, &l, false).items.iter().find(|(_, x)| *x == Item::Back).unwrap();
        assert_eq!(click(r, &mut l, back.x + 5, back.y + 5), Some(Item::Back));
        assert_eq!(l.open, None);
        // typing searches, Enter opens the best found
        let mut stops = |s: &str| crate::edit::plain_stops(s);
        for c in "สมุ".chars() {
            key(r, &mut l, EditKey::Char(c), &mut stops);
        }
        assert_eq!(key(r, &mut l, EditKey::Enter, &mut stops), KeyDid::Open(1));
        // Backspace takes ุ with its letter
        key(r, &mut l, EditKey::Backspace, &mut stops);
        assert_eq!(l.query, "ส");
        l.query.clear();
        // the arrows move along the grid, never past its end, and scroll it into sight
        l.open = Some(3);
        for _ in 0..100 {
            key(r, &mut l, EditKey::Down, &mut stops);
        }
        let m = places(r, &l, false);
        let n = shown(&m).len();
        assert!(n > 0);
        let want = view_apps(r, &l).len() - 1;
        assert_eq!(l.chosen, want);
        assert_eq!(key(r, &mut l, EditKey::Enter, &mut stops), KeyDid::Open(66));
        // nothing found: Enter opens nothing
        l.query = "zzzz".into();
        assert_eq!(key(r, &mut l, EditKey::Enter, &mut stops), KeyDid::Nothing);
    }

    #[test]
    fn thousands_of_programs_are_laid_out_quickly() {
        let mut l = desktop();
        for i in 0..5_000 {
            l.apps.push(App::new(format!("p{i}"), format!("โปรแกรม {i}")));
        }
        l.open = Some(l.groups.len());
        let r = panel(1280, 800);
        let t = std::time::Instant::now();
        for _ in 0..20 {
            key(r, &mut l, EditKey::Down, &mut |s: &str| crate::edit::plain_stops(s));
        }
        assert!(t.elapsed().as_secs() < 3, "{:?}", t.elapsed());
        assert!(l.scroll > 0, "the chosen row scrolled into sight");
    }
}
