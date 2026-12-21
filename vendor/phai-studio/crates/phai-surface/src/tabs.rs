//! A row of tabs as a web browser has them ([`crate::Kind::Tabs`]): each tab its icon, its words
//! and a close mark; the tab shown in the colour of the bar under it ([`BAR`], a panel of class
//! `bar`), its top corners rounded and its foot flaring into the bar, so the two read as one
//! piece; thin lines between the other tabs; a soft light under the pointer; a `+` after the last.
//! The tabs' words and which is shown are the program's ([`crate::Live::tabs`]).

use crate::{fit, rgba, Painter, Rect, Rgb, Theme};

/// The tabs of one row: their words, and which one is shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tabs {
    pub names: Vec<String>,
    pub shown: usize,
    /// Each tab's own picture (a web site's icon), 16 x 16 R G B A; empty: the control's icon.
    pub pictures: Vec<Vec<u8>>,
    /// Each tab's group, if any (an index into `groups`).
    pub group: Vec<Option<usize>>,
    /// Groups of tabs, as Chrome's: a coloured label before the first tab of each, a line of its
    /// colour under its tabs; folded, its tabs hidden behind the label.
    pub groups: Vec<TabGroup>,
    /// Each tab's own colour, if any (a spreadsheet's tab colour, Excel's `tabColor`): a sheet tab
    /// not shown is filled with it, its words light or dark against it; the one shown keeps its
    /// look with a line of the colour under its words. Missing entries: no colour.
    pub colors: Vec<Option<Rgb>>,
}

/// How a sheet tab of colour `c` looks: (its fill, the line under its words, its words), `None`
/// where the theme's own is used. Shown: the theme's fill and words, a line of `c`. Not shown:
/// filled with `c`, words black or white, whichever stands out more (WCAG's relative luminance).
pub fn colored_tab(c: Rgb, on: bool) -> (Option<Rgb>, Option<Rgb>, Option<Rgb>) {
    if on {
        return (None, Some(c), None);
    }
    let lin = |v: u8| {
        let x = f64::from(v) / 255.0;
        if x <= 0.03928 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
    };
    let l = 0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2);
    // contrast with white (1.05 / (l + 0.05)) against black ((l + 0.05) / 0.05)
    let words = if 1.05 / (l + 0.05) >= (l + 0.05) / 0.05 { (255, 255, 255) } else { (0, 0, 0) };
    (Some(c), None, Some(words))
}

/// A group of tabs: its name (may be empty: a dot of its colour), its colour (an index into
/// [`GROUP_COLORS`]), and whether it is folded.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabGroup {
    pub name: String,
    pub color: usize,
    pub collapsed: bool,
}

/// Chrome's colours for groups: grey, blue, red, yellow, green, pink, purple, cyan, orange.
pub const GROUP_COLORS: [Rgb; 9] = [(95, 99, 104), (26, 115, 232), (217, 48, 37), (227, 116, 0), (24, 128, 56), (208, 24, 132), (161, 66, 244), (0, 123, 131), (250, 144, 62)];

/// What a click on a row of tabs does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabHit {
    /// Show tab n.
    Show(usize),
    /// Close tab n (its close mark, or the middle button anywhere on it).
    Close(usize),
    /// A new tab (the `+`).
    New,
    /// A group's label: fold or unfold it.
    Group(usize),
    /// Tab n's own menu (the right button on it).
    Menu(usize),
}

/// The colour of the tab shown and of the bar under the row (a panel of class `bar`).
pub const BAR: Rgb = (22, 52, 37);
/// Behind the tabs: darker than the bar.
pub const FRAME: Rgb = (6, 17, 12);

const GAP_TOP: i32 = 7;
const PLUS: i32 = 34;
const MIN_W: i32 = 64;
const MAX_W: i32 = 236;
const ROUND: f32 = 9.0;

/// Where each of `n` tabs is in the row `r`, and where the `+` is.
pub fn places(r: Rect, n: usize) -> (Vec<Rect>, Rect) {
    let n = n.max(1) as i32;
    let room = r.w - 12 - PLUS - 10;
    let w = (room / n).clamp(MIN_W, MAX_W);
    let (y, h) = (r.y + GAP_TOP, r.h - GAP_TOP);
    let tabs: Vec<Rect> = (0..n).map(|i| Rect::new(r.x + 12 + i * w, y, w, h)).collect();
    let last = tabs.last().copied().unwrap_or(Rect::new(r.x + 12, y, 0, h));
    let plus = Rect::new(last.right() + 6, y + (h - 28) / 2 - 1, 28, 28);
    (tabs, plus)
}

/// Where each tab is (None: folded into its group), each group's label, and the `+`, in the row
/// `r`; a label as wide as its name (8 a letter, a dot when it has none).
pub fn layout(r: Rect, tabs: &Tabs) -> (Vec<Option<Rect>>, Vec<Option<Rect>>, Rect) {
    let n = tabs.names.len().max(1);
    let group = |i: usize| tabs.group.get(i).copied().flatten().filter(|g| *g < tabs.groups.len());
    let label_w = |g: usize| {
        let letters = tabs.groups[g].name.chars().filter(|c| !matches!(*c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)).count() as i32;
        if letters == 0 { 24 } else { (letters * 8 + 20).min(120) }
    };
    // which tabs show, which labels come where
    let mut seen = vec![false; tabs.groups.len()];
    let mut labels_w = 0;
    let mut visible = 0;
    for i in 0..n {
        if let Some(g) = group(i) {
            if !seen[g] {
                seen[g] = true;
                labels_w += label_w(g) + 4;
            }
            if tabs.groups[g].collapsed {
                continue;
            }
        }
        visible += 1;
    }
    let room = r.w - 12 - PLUS - 10 - labels_w;
    let w = (room / visible.max(1) as i32).clamp(MIN_W, MAX_W);
    let (y, h) = (r.y + GAP_TOP, r.h - GAP_TOP);
    let mut x = r.x + 12;
    let mut places = Vec::with_capacity(n);
    let mut labels = vec![None; tabs.groups.len()];
    for i in 0..n {
        if let Some(g) = group(i) {
            if labels[g].is_none() {
                let lw = label_w(g);
                labels[g] = Some(Rect::new(x + 2, y + (h - 22) / 2 - 1, lw, 22));
                x += lw + 4;
            }
            if tabs.groups[g].collapsed {
                places.push(None);
                continue;
            }
        }
        places.push(Some(Rect::new(x, y, w, h)));
        x += w;
    }
    let plus = Rect::new(x + 6, y + (h - 28) / 2 - 1, 28, 28);
    (places, labels, plus)
}

/// What is at (x, y) in the row `r` of `tabs` (groups and all): a tab, its close mark, a group's
/// label, the `+`; `middle`: the middle button, which closes the tab it is on.
pub fn hit_in(r: Rect, tabs: &Tabs, x: i32, y: i32, middle: bool) -> Option<TabHit> {
    let (places, labels, plus) = layout(r, tabs);
    let n = tabs.names.len().max(1);
    if plus.contains(x, y) {
        return (!middle).then_some(TabHit::New);
    }
    if let Some(g) = labels.iter().position(|l| l.is_some_and(|l| l.contains(x, y))) {
        return (!middle).then_some(TabHit::Group(g));
    }
    let i = places.iter().position(|t| t.is_some_and(|t| t.contains(x, y)))?;
    let t = places[i]?;
    if middle || (n > 1 && close_rect(t).contains(x, y)) {
        return (n > 1).then_some(TabHit::Close(i));
    }
    Some(TabHit::Show(i))
}

/// The close mark of a tab at `t`.
pub fn close_rect(t: Rect) -> Rect {
    Rect::new(t.right() - 28, t.y + (t.h - 20) / 2, 20, 20)
}

/// What is at (x, y) in a row `r` of `n` tabs (the close marks only when there are two or more);
/// `middle`: the middle button, which closes the tab it is on.
pub fn hit(r: Rect, n: usize, x: i32, y: i32, middle: bool) -> Option<TabHit> {
    let (tabs, plus) = places(r, n);
    if plus.contains(x, y) {
        return (!middle).then_some(TabHit::New);
    }
    let i = tabs.iter().position(|t| t.contains(x, y))?;
    if middle || (n > 1 && close_rect(tabs[i]).contains(x, y)) {
        return (n > 1).then_some(TabHit::Close(i));
    }
    Some(TabHit::Show(i))
}

/// The springs' names for a row's parts: tab n, its close mark, the `+`.
pub fn part_key(control: &str, part: TabHit) -> String {
    match part {
        TabHit::Show(i) => format!("{control}#{i}"),
        TabHit::Close(i) => format!("{control}#{i}x"),
        TabHit::New => format!("{control}#new"),
        TabHit::Group(g) => format!("{control}#g{g}"),
        TabHit::Menu(i) => format!("{control}#{i}"),
    }
}

fn color(c: Rgb, a: u8) -> u32 {
    rgba(c.0, c.1, c.2, a)
}

/// The two flares at the foot of the tab shown: the bar's colour curving out into the frame.
fn flares(p: &mut dyn Painter, t: Rect, bar: Rgb) {
    let r = ROUND as i32;
    let foot = t.bottom();
    for (cx, dir) in [(t.x - r, -1), (t.right() + r, 1)] {
        // a square of the bar's colour beside the foot, less a quarter circle around (cx, foot - r)
        for dy in 0..r {
            for dx in 0..r {
                let (px, py) = (if dir < 0 { cx + dx } else { cx - dx - 1 }, foot - r + dy);
                let fx = px as f32 + 0.5 - cx as f32;
                let fy = py as f32 + 0.5 - (foot - r) as f32;
                let d = (fx * fx + fy * fy).sqrt();
                let a = (d - ROUND + 0.5).clamp(0.0, 1.0);
                if a > 0.0 {
                    p.fill(Rect::new(px, py, 1, 1), color(bar, (a * 255.0) as u8));
                }
            }
        }
    }
}

/// Draws a row of tabs in `r`; `swell(part)` is how lit each part is under the pointer (0 to 1).
pub fn draw(p: &mut dyn Painter, r: Rect, tabs: &Tabs, icon: &str, swell: &dyn Fn(TabHit) -> f32) {
    draw_in(p, r, tabs, icon, swell, &Theme::PHAI)
}

/// The same in theme `th`'s colours. The tabs' words are never bold, the shown one's included,
/// as a web browser's are (the owner, 2026-12-04: "toolbar ไม่เอา bold").
pub fn draw_in(p: &mut dyn Painter, r: Rect, tabs: &Tabs, icon: &str, swell: &dyn Fn(TabHit) -> f32, th: &Theme) {
    p.fill(r, color(th.frame, 255));
    let n = tabs.names.len().max(1);
    let (places, labels, plus) = layout(r, tabs);
    let shown = tabs.shown.min(n - 1);
    // the groups' labels: a capsule of the group's colour with its name, or a dot of it
    for (g, l) in labels.iter().enumerate() {
        let (Some(l), Some(grp)) = (l, tabs.groups.get(g)) else { continue };
        let c = GROUP_COLORS[grp.color % GROUP_COLORS.len()];
        let k = swell(TabHit::Group(g));
        if grp.name.is_empty() {
            p.round(Rect::new(l.x + 6, l.y + 5, 12, 12), 6.0, &mut |_, _, _| color(c, 255));
        } else {
            p.round(*l, 8.0, &mut |_, _, _| color(c, if k > 0.3 { 230 } else { 255 }));
            let s = fit(p, &grp.name, 12.0, false, (l.w - 12) as f32);
            p.text(&s, 12.0, l.x + 8, l.y + (l.h as f32 / 2.0 + 12.0 * 0.42).round() as i32, (255, 255, 255), false);
        }
    }
    for (i, t) in places.iter().enumerate() {
        let Some(t) = *t else { continue };
        let on = i == shown;
        // a grouped tab: a line of its group's colour along its foot
        if let Some(grp) = tabs.group.get(i).copied().flatten().and_then(|g| tabs.groups.get(g)) {
            p.fill(Rect::new(t.x + 4, t.bottom() - 3, t.w - 8, 2), color(GROUP_COLORS[grp.color % GROUP_COLORS.len()], 255));
        }
        if on {
            // the tab shown: the bar's colour, the top corners round, the foot open into the bar
            p.round(Rect::new(t.x, t.y, t.w, t.h + ROUND as i32 + 2), ROUND, &mut |_, _, _| color(th.bar, 255));
            p.fill(Rect::new(t.x, t.y + t.h - 1, t.w, 1), color(th.bar, 255));
            flares(p, t, th.bar);
        } else {
            let k = swell(TabHit::Show(i));
            if k > 0.01 {
                p.round(Rect::new(t.x + 3, t.y + 2, t.w - 6, t.h - 7), 8.0, &mut |_, _, _| th.lit((26.0 * k.min(1.2)) as u8));
            }
            // a thin line after it, unless the next one is the tab shown (or it is the last)
            if i + 1 < n && i + 1 != shown && places.get(i + 1).is_some_and(|p| p.is_some()) {
                p.fill(Rect::new(t.right(), t.y + 9, 1, t.h - 18), th.lit(45));
            }
        }
        let text_color = if on { th.text } else { th.dim };
        let close = n > 1;
        let own = tabs.pictures.get(i).filter(|px| px.len() == 16 * 16 * 4);
        if let (Some(px), true) = (own, t.w >= 60) {
            p.image(px, 16, 16, Rect::new(t.x + 12, t.y + (t.h - 16) / 2 - 1, 16, 16));
        } else if !icon.is_empty() && t.w >= 60 {
            p.icon(&format!("{icon}-16"), t.x + 12, t.y + (t.h - 16) / 2 - 1, if on { th.accent } else { th.dim });
        }
        let left = if icon.is_empty() || t.w < 60 { t.x + 12 } else { t.x + 36 };
        let room = t.right() - (if close { 32 } else { 10 }) - left;
        let words = tabs.names.get(i).map(String::as_str).unwrap_or("");
        let size = 12.0;
        let s = fit(p, words, size, false, room as f32);
        p.text(&s, size, left, t.y + (t.h as f32 / 2.0 + size * 0.42 - 1.0).round() as i32, text_color, false);
        if close {
            let c = close_rect(t);
            let k = swell(TabHit::Close(i));
            if k > 0.01 {
                p.round(c, 10.0, &mut |_, _, _| th.lit((40.0 * k.min(1.2)) as u8));
            }
            p.icon("close-16", c.x + 2, c.y + 2, if on || k > 0.3 { th.text } else { th.dim });
        }
    }
    let k = swell(TabHit::New);
    // the + bare until the pointer is on it, as the toolbar's flat buttons
    if k > 0.01 {
        p.round(plus, 14.0, &mut |_, _, _| th.lit((34.0 * k.min(1.2)) as u8));
    }
    p.icon("add-16", plus.x + 6, plus.y + 6, th.text);
}

/// Class `sheets`: a spreadsheet's sheet tabs at the foot of the window (phai-office's ปล้องไผ่;
/// spec-plong `SheetTabs`): flat, as wide as their words, no close marks, the tab shown on the bar's
/// colour with a line of the accent under its words, a `+` after the last. Many sheets: the tabs
/// from the shown one's left go first until it fits, so the shown one is always in the row. Where
/// each tab is (None: out of the row) and the `+`.
pub fn sheet_places(r: Rect, tabs: &Tabs) -> (Vec<Option<Rect>>, Rect) {
    let n = tabs.names.len().max(1);
    let shown = tabs.shown.min(n - 1);
    // a tab's width from its words: 7 a letter (Thai's marks above and below take no room), room round them
    let w = |i: usize| {
        let letters = tabs.names.get(i).map_or(4, |s| s.chars().filter(|c| !matches!(*c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)).count()) as i32;
        (letters.min(40) * 7 + 24).clamp(44, 300)
    };
    let room = (r.w - SHEET_PLUS - 8).max(0);
    // the first tab in the row: as far left as the shown one still fits
    let mut first = 0;
    let mut upto: i32 = (0..=shown).map(w).sum();
    while first < shown && upto > room {
        upto -= w(first);
        first += 1;
    }
    let mut x = r.x + 4;
    let mut out = vec![None; n];
    for (i, slot) in out.iter_mut().enumerate().skip(first) {
        let tw = w(i);
        if x + tw > r.x + 4 + room && i != shown {
            break;
        }
        *slot = Some(Rect::new(x, r.y, tw, r.h));
        x += tw;
    }
    let plus = Rect::new((x + 4).min(r.right() - SHEET_PLUS), r.y + (r.h - 22) / 2, 22, 22);
    (out, plus)
}

/// The `+`'s room after the sheet tabs.
const SHEET_PLUS: i32 = 30;

/// What is at (x, y) in a row of sheet tabs: a tab, or the `+`; the middle button does nothing
/// (a sheet is not closed by a click).
pub fn hit_sheets(r: Rect, tabs: &Tabs, x: i32, y: i32, middle: bool) -> Option<TabHit> {
    if middle {
        return None;
    }
    let (places, plus) = sheet_places(r, tabs);
    if plus.contains(x, y) {
        return Some(TabHit::New);
    }
    places.iter().position(|t| t.is_some_and(|t| t.contains(x, y))).map(TabHit::Show)
}

/// Draws a row of sheet tabs (class `sheets`) in theme `th`'s colours.
pub fn draw_sheets(p: &mut dyn Painter, r: Rect, tabs: &Tabs, swell: &dyn Fn(TabHit) -> f32, th: &Theme) {
    p.fill(r, color(th.frame, 255));
    p.fill(Rect::new(r.x, r.y, r.w, 1), th.lit(50));
    let n = tabs.names.len().max(1);
    let shown = tabs.shown.min(n - 1);
    let (places, plus) = sheet_places(r, tabs);
    let size = crate::desktop::or_own(12.0);
    for (i, t) in places.iter().enumerate() {
        let Some(t) = *t else { continue };
        let on = i == shown;
        let own = tabs.colors.get(i).copied().flatten().map(|c| colored_tab(c, on));
        if on {
            p.fill(Rect::new(t.x, t.y, t.w, t.h - 1), color(th.bar, 255));
            let line = own.and_then(|o| o.1).unwrap_or(th.accent);
            p.fill(Rect::new(t.x + 6, t.bottom() - 4, t.w - 12, 2), color(line, 255));
        } else if let Some(fill) = own.and_then(|o| o.0) {
            p.fill(Rect::new(t.x, t.y + 1, t.w - 1, t.h - 2), color(fill, 255));
        } else {
            let k = swell(TabHit::Show(i));
            if k > 0.01 {
                p.fill(Rect::new(t.x, t.y + 1, t.w, t.h - 2), th.lit((26.0 * k.min(1.2)) as u8));
            }
        }
        // a thin line after each tab
        p.fill(Rect::new(t.right() - 1, t.y + 5, 1, t.h - 10), th.lit(60));
        let words = tabs.names.get(i).map(String::as_str).unwrap_or("");
        let s = fit(p, words, size, on, (t.w - 12) as f32);
        let tw = p.width(&s, size, on);
        let tx = t.x + ((t.w as f32 - tw) / 2.0).round() as i32;
        let words = own.and_then(|o| o.2).unwrap_or(if on { th.accent } else { th.dim });
        p.text(&s, size, tx, t.y + (t.h as f32 / 2.0 + size * 0.38).round() as i32, words, on);
    }
    let k = swell(TabHit::New);
    if k > 0.01 {
        p.round(plus, 11.0, &mut |_, _, _| th.lit((34.0 * k.min(1.2)) as u8));
    }
    p.icon("add-16", plus.x + 3, plus.y + 3, th.dim);
}

/// The height of a row of page tabs (class `pages`) at the top of its control.
pub const PAGES_H: i32 = 30;

/// Class `pages`: a form's pages, as Windows' TabControl (a Windows form on Linux, phai-ui's `os`): the
/// control's whole place is the tabs across its top, [`PAGES_H`] tall, and a framed page under them on which
/// the page's controls lie. The tabs are as wide as their words, with no close marks and no `+`; the one
/// shown is joined to the page. Many tabs: the ones from the shown one's left go first until it fits, as
/// sheet tabs do ([`sheet_places`]). Where each tab is (None: out of the row).
pub fn page_places(r: Rect, tabs: &Tabs) -> Vec<Option<Rect>> {
    // the sheet tabs' widths and scrolling, in a row as wide as the control (no room for a `+`)
    let row = Rect::new(r.x - 4, r.y, r.w + SHEET_PLUS + 4, PAGES_H.min(r.h));
    sheet_places(row, tabs).0
}

/// The page under the tabs of a control of class `pages` at `r`.
pub fn page_rect(r: Rect) -> Rect {
    let h = PAGES_H.min(r.h);
    Rect::new(r.x, r.y + h - 1, r.w, (r.h - h + 1).max(0))
}

/// What is at (x, y) in a control of class `pages`: a tab to show; nothing on its page or with the middle
/// button (a page is not closed by a click).
pub fn hit_pages(r: Rect, tabs: &Tabs, x: i32, y: i32, middle: bool) -> Option<TabHit> {
    if middle {
        return None;
    }
    page_places(r, tabs).iter().position(|t| t.is_some_and(|t| t.contains(x, y))).map(TabHit::Show)
}

/// Draws a control of class `pages`: its page framed in the theme's field colour, its tabs over it, the one
/// shown on the page's colour and joined to it, a line of the accent along its top.
pub fn draw_pages(p: &mut dyn Painter, r: Rect, tabs: &Tabs, swell: &dyn Fn(TabHit) -> f32, th: &Theme) {
    let page = page_rect(r);
    let paper = color(th.field, th.field_a.max(40));
    p.fill(page, paper);
    // its frame: a thin line round the page
    let line = th.lit(70);
    p.fill(Rect::new(page.x, page.y, page.w, 1), line);
    p.fill(Rect::new(page.x, page.bottom() - 1, page.w, 1), line);
    p.fill(Rect::new(page.x, page.y, 1, page.h), line);
    p.fill(Rect::new(page.right() - 1, page.y, 1, page.h), line);
    let n = tabs.names.len().max(1);
    let shown = tabs.shown.min(n - 1);
    let size = crate::desktop::or_own(12.0);
    for (i, t) in page_places(r, tabs).iter().enumerate() {
        let Some(t) = *t else { continue };
        let t = Rect::new(t.x, t.y + 2, t.w - 2, t.h - 2);
        let on = i == shown;
        if on {
            // on the page's colour, its foot open into the page
            p.fill(Rect::new(t.x, t.y, t.w, t.h + 1), paper);
            p.fill(Rect::new(t.x, t.y, t.w, 2), color(th.accent, 255));
            p.fill(Rect::new(t.x, t.y, 1, t.h), line);
            p.fill(Rect::new(t.right() - 1, t.y, 1, t.h), line);
        } else {
            let k = swell(TabHit::Show(i));
            p.fill(Rect::new(t.x, t.y + 2, t.w, t.h - 2), th.lit((14.0 + 26.0 * k.min(1.2)) as u8));
        }
        let words = tabs.names.get(i).map(String::as_str).unwrap_or("");
        let s = fit(p, words, size, on, (t.w - 12) as f32);
        let tw = p.width(&s, size, on);
        let tx = t.x + ((t.w as f32 - tw) / 2.0).round() as i32;
        p.text(&s, size, tx, t.y + (t.h as f32 / 2.0 + size * 0.38).round() as i32, if on { th.text } else { th.dim }, on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Class `pages` (Windows' TabControl): tabs across the top as wide as their words, no close marks or `+`,
    /// the page under them; a click on the page is nobody's tab; the shown one always in the row.
    #[test]
    fn pages_tabs_sit_on_top_of_their_page() {
        let r = Rect::new(10, 20, 400, 300);
        let t = Tabs { names: vec!["ทั่วไป".into(), "ขั้นสูง".into(), "About".into()], shown: 1, ..Tabs::default() };
        let places = page_places(r, &t);
        let p: Vec<Rect> = places.iter().map(|p| p.expect("all three fit")).collect();
        assert_eq!(p[0].x, r.x, "from the control's left edge");
        assert!(p.iter().all(|t| t.y == r.y && t.h == PAGES_H), "across the top, {PAGES_H} tall");
        assert!(p[0].right() <= p[1].x && p[1].right() <= p[2].x);
        assert_eq!(hit_pages(r, &t, p[2].x + 3, r.y + 10, false), Some(TabHit::Show(2)));
        assert_eq!(hit_pages(r, &t, p[2].x + 3, r.y + 10, true), None, "no middle-click close");
        assert_eq!(hit_pages(r, &t, r.x + 50, r.y + 100, false), None, "the page is not a tab");
        assert_eq!(hit_pages(r, &t, p[2].right() + 20, r.y + 10, false), None, "no + after the last");
        assert_eq!(page_rect(r), Rect::new(10, 20 + PAGES_H - 1, 400, 300 - PAGES_H + 1));
        // a control shorter than its tabs: no page, nothing negative
        assert_eq!(page_rect(Rect::new(0, 0, 100, 10)).h, 1);
        // two hundred pages, the last shown: it is in the row
        let many = Tabs { names: (0..200).map(|i| format!("หน้า {i}")).collect(), shown: 199, ..Tabs::default() };
        let places = page_places(r, &many);
        assert!(places[199].is_some_and(|t| t.right() <= r.right()), "the shown one fits");
        assert!(places[0].is_none());
    }

    #[test]
    fn groups_have_labels_and_fold() {
        let r = Rect::new(0, 0, 1100, 42);
        let mut t = Tabs { names: vec!["a".into(), "b".into(), "c".into()], shown: 0, ..Tabs::default() };
        t.groups = vec![TabGroup { name: "งาน".into(), color: 1, collapsed: false }];
        t.group = vec![None, Some(0), Some(0)];
        let (places, labels, _) = layout(r, &t);
        let l = labels[0].unwrap();
        assert!(l.x > places[0].unwrap().right() - 1 && l.right() <= places[1].unwrap().x, "the label before the group's first tab");
        assert_eq!(hit_in(r, &t, l.x + 5, l.y + 5, false), Some(TabHit::Group(0)));
        assert_eq!(hit_in(r, &t, places[2].unwrap().x + 30, 25, false), Some(TabHit::Show(2)));
        t.groups[0].collapsed = true;
        let (places, labels, plus) = layout(r, &t);
        assert_eq!((places[1], places[2]), (None, None), "folded: its tabs hidden");
        assert!(plus.x < labels[0].unwrap().right() + 20, "the + right after the folded label");
        // without groups, as before
        let plain = Tabs { names: vec!["a".into(), "b".into()], ..Tabs::default() };
        assert_eq!(layout(r, &plain).0.iter().map(|p| p.unwrap()).collect::<Vec<_>>(), places_of(r, 2));
    }

    /// A coloured sheet tab: filled when not shown, its words readable on it; a line when shown.
    #[test]
    fn coloured_sheet_tabs_look_as_excel_s() {
        assert_eq!(colored_tab((0, 112, 192), false), (Some((0, 112, 192)), None, Some((255, 255, 255))), "dark blue: white words");
        assert_eq!(colored_tab((255, 255, 0), false), (Some((255, 255, 0)), None, Some((0, 0, 0))), "yellow: black words");
        assert_eq!(colored_tab((255, 0, 0), true), (None, Some((255, 0, 0)), None), "shown: a red line, the theme's look");
        let t = Tabs { names: vec!["a".into(), "b".into()], colors: vec![None, Some((0, 176, 80))], ..Tabs::default() };
        assert_eq!(t.colors.get(5).copied().flatten(), None, "past the list: no colour");
    }

    /// Sheet tabs: as wide as their words, no close marks, the shown one always in the row.
    #[test]
    fn sheet_tabs_fit_their_words_and_keep_the_shown_one_in_the_row() {
        let r = Rect::new(0, 770, 600, 24);
        let t = Tabs { names: vec!["Sheet1".into(), "ยอดขาย".into(), "สรุปทั้งปี".into()], shown: 1, ..Tabs::default() };
        let (places, plus) = sheet_places(r, &t);
        let p: Vec<Rect> = places.iter().map(|p| p.unwrap()).collect();
        assert_eq!((p[0].x, p[0].w, p[1].x), (4, 6 * 7 + 24, 4 + 66));
        assert_eq!(p[2].w, 6 * 7 + 24, "สรุปทั้งปี: six letters, its four marks take no room");
        assert_eq!(plus.x, p[2].right() + 4);
        assert_eq!(hit_sheets(r, &t, p[2].x + 5, 780, false), Some(TabHit::Show(2)));
        assert_eq!(hit_sheets(r, &t, plus.x + 5, plus.y + 5, false), Some(TabHit::New));
        assert_eq!(hit_sheets(r, &t, p[2].x + 5, 780, true), None, "no middle-click close");
        // two hundred sheets, the last shown: it is in the row, the first ones are not
        let many = Tabs { names: (1..=200).map(|i| format!("ชีต{i}")).collect(), shown: 199, ..Tabs::default() };
        let (places, plus) = sheet_places(r, &many);
        let last = places[199].expect("the shown one is in the row");
        assert!(last.right() <= r.right() && places[0].is_none() && plus.right() <= r.right());
        assert!(places.iter().flatten().all(|t| t.x >= r.x && t.right() <= r.right()));
    }

    fn places_of(r: Rect, n: usize) -> Vec<Rect> {
        places(r, n).0
    }

    #[test]
    fn tabs_share_the_row_as_a_browser_s_do() {
        let r = Rect::new(0, 0, 1100, 42);
        let (t, plus) = places(r, 2);
        assert_eq!((t[0].w, t[1].x), (236, 248), "few tabs: each at its widest");
        assert_eq!(plus.x, t[1].right() + 6, "the + right after the last tab");
        let (t, _) = places(r, 30);
        assert_eq!(t[0].w, 64, "many tabs: each at its narrowest");
        // a click on a tab shows it; on its close mark closes it; the + opens a new one
        let (t, plus) = places(r, 3);
        assert_eq!(hit(r, 3, t[1].x + 40, 25, false), Some(TabHit::Show(1)));
        let c = close_rect(t[2]);
        assert_eq!(hit(r, 3, c.x + 10, c.y + 10, false), Some(TabHit::Close(2)));
        assert_eq!(hit(r, 3, plus.x + 10, plus.y + 10, false), Some(TabHit::New));
        assert_eq!(hit(r, 3, t[0].x + 40, 25, true), Some(TabHit::Close(0)), "the middle button closes");
        // one tab alone has no close mark
        let (t, _) = places(r, 1);
        let c = close_rect(t[0]);
        assert_eq!(hit(r, 1, c.x + 10, c.y + 10, false), Some(TabHit::Show(0)));
        assert_eq!(hit(r, 3, 1090, 25, false), None, "past the + is nothing");
        assert_eq!(part_key("Browser.tabs", TabHit::Close(2)), "Browser.tabs#2x");
    }
}
