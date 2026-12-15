//! Switcher: what Alt+Tab shows now. Phai Studio made this file once; it is yours.
//! The form itself is in switcher_ui.rs, which Phai Studio writes from switcher.phf.
//!
//! Alt+Tab was drawn in shell.rs's code first (`shell::switcher`); it is now the form's frosted card
//! (desktop.css) and its list of cards (phai-surface's `View::Cards`), laid out and drawn by
//! phai-surface (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"). This file says
//! which windows are on it and which is chosen; main.rs moves the choice with Tab and brings the
//! window forward when Alt is let go.

use crate::canvas::Rect;
use crate::shell;
use crate::switcher_ui::{SwitcherEvents, FORM};
use phai_surface::list::{self, List, Row, View};
use phai_surface::{Live, Picture};

/// The list of cards' id in the form (switcher.phf).
pub const ID: &str = "cards";

/// How many cards wide the form is drawn (switcher.phf): a card's size is the list's share of that.
const DESIGNED: i32 = 3;

/// The most cards shown at once (more: the line scrolls to keep the chosen in view).
const MOST: i32 = 8;

/// The form's events (none: Alt+Tab is the keyboard's, in main.rs).
#[derive(Default)]
pub struct Switcher {}

impl SwitcherEvents for Switcher {}

/// The list as designed: its place in the form.
fn list_bounds() -> [i32; 4] {
    FORM.controls.iter().find(|c| c.id == ID).map(|c| c.bounds).unwrap_or([15, 16, 714, 200])
}

/// A card's picture's size (the list's cell less the room between cards, and its words under it).
pub fn card() -> (i32, i32) {
    let b = list_bounds();
    (b[2] / DESIGNED - list::CARD_GAP, b[3] - 50)
}

/// Where the form lies on a `w` x `h` screen with `count` windows: in the middle, as wide as the
/// cards that fit 40 pixels in from each side (at least one, at most [`MOST`]), as Alt+Tab was.
pub fn area(w: i32, h: i32, count: usize) -> Rect {
    let b = list_bounds();
    let cell = b[2] / DESIGNED;
    let margin = FORM.size[0] as i32 - b[2];
    let fh = FORM.size[1] as i32;
    let room = ((w - 80 + list::CARD_GAP) / cell).clamp(1, MOST);
    let n = (count as i32).clamp(1, room);
    let width = n * cell + margin;
    Rect::new((w - width) / 2, (h - fh) / 2, width, fh)
}

/// A window's picture made small once, for its card (`scale`: the screen's pixels for each of the
/// form's, so it stays sharp); None when it has none (minimized before it was seen).
pub fn picture(px: &[u32], pw: usize, ph: usize, scale: f32) -> Option<Picture> {
    let (cw, ch) = card();
    let s = scale.max(1.0);
    Picture::shrunk(px, pw, ph, (cw as f32 * s).round() as usize, (ch as f32 * s).round() as usize)
}

/// A window on Alt+Tab: its picture, its title, its program's icon.
pub struct Card<'a> {
    pub picture: Option<&'a Picture>,
    pub title: &'a str,
    pub icon: &'a str,
}

/// The card under (`x`, `y`) on a `w` x `h` screen with `count` cards, `chosen` kept in view as
/// [`live`] lays them out (Win+Tab's cards are clicked).
pub fn hit(count: usize, chosen: usize, w: i32, h: i32, x: i32, y: i32) -> Option<usize> {
    let rows = (0..count).map(|k| Row::new(k.to_string(), "")).collect();
    let mut l = List::new(rows);
    let (cw, ch) = card();
    l.view = View::Cards(cw, ch);
    l.chosen = Some(chosen.min(count.saturating_sub(1)));
    let r = FORM.rect(shell::to_surface(area(w, h, count)), ID)?;
    list::keep_chosen_in_view(r, &mut l);
    list::hit(r, &l, x, y)
}

/// Win+1..9 (Win+0 the tenth), as Windows' taskbar: the dock's tiles in order after ไผ่ (tile 0),
/// the pinned programs first, then the other programs with windows open; None past the last.
pub fn numbered(n: usize, pinned: usize, extras: usize) -> Option<crate::dock::Tile> {
    let k = if n == 0 { 10 } else { n };
    if k < pinned {
        Some(crate::dock::Tile::App(k))
    } else if k - pinned < extras {
        Some(crate::dock::Tile::Win(k - pinned))
    } else {
        None
    }
}

/// The form's state on a `w` x `h` screen: the windows as cards in a line, `chosen` ringed and
/// kept in view.
pub fn live(cards: &[Card], chosen: usize, w: i32, h: i32) -> Live {
    let rows = cards
        .iter()
        .enumerate()
        .map(|(k, c)| {
            let mut r = Row::new(k.to_string(), c.title).icon(c.icon);
            r.picture = c.picture.cloned();
            r
        })
        .collect();
    let mut l = List::new(rows);
    let (cw, ch) = card();
    l.view = View::Cards(cw, ch);
    l.chosen = Some(chosen.min(cards.len().saturating_sub(1)));
    let a = shell::to_surface(area(w, h, cards.len()));
    if let Some(r) = FORM.rect(a, ID) {
        list::keep_chosen_in_view(r, &mut l);
    }
    let mut live = Live::default();
    crate::switcher_ui::set_language(&mut live, &phai_surface::words::language());
    live.lists.insert(ID.into(), l);
    live.focus = Some(ID.into());
    live.css = crate::switcher_ui::sheet();
    live
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Alt+Tab comes out of its form: as wide as the windows that fit, in the middle, the
    /// cards as Alt+Tab had them (220 x 150, 18 between), the chosen kept in view.
    #[test]
    fn alt_tab_comes_out_of_its_form() {
        assert_eq!(card(), (220, 150));
        assert_eq!(area(1280, 800, 2), Rect::new((1280 - 506) / 2, (800 - 246) / 2, 506, 246), "two cards, as Alt+Tab had them (2 x 220 + 18 + 48)");
        assert_eq!(area(1280, 800, 20).w, 5 * 238 + 30, "as many as fit");
        assert_eq!(area(1280, 800, 0).w, 238 + 30, "at least one");
        assert_eq!(area(200, 300, 3).w, 238 + 30, "a narrow screen: one");
        let pic = Picture::new(1, 1, vec![9u8, 9, 9, 255]);
        let cards: Vec<Card> = (0..7).map(|k| Card { picture: if k == 0 { Some(&pic) } else { None }, title: "หน้าต่าง", icon: "files" }).collect();
        let live = live(&cards, 6, 1280, 800);
        let l = &live.lists[ID];
        assert_eq!((l.chosen, l.top, l.view), (Some(6), 2, View::Cards(220, 150)), "the seventh the last of five shown");
        assert_eq!(l.rows[0].picture, Some(pic.clone()));
        assert!(live.css.is_some(), "desktop.css's card");
        let big: Vec<u32> = vec![0xFF10_2030; 1920 * 1080];
        let p = picture(&big, 1920, 1080, 1.0).unwrap();
        assert_eq!((p.w, p.h), (220, 124), "made small once, its shape kept");
        assert_eq!(picture(&big, 1920, 1080, 2.0).map(|p| p.w), Some(440), "sharp on a screen at 200 %");
        assert_eq!(picture(&[], 0, 0, 1.0), None);
    }

    /// Win+Tab's cards are clicked where live() draws them; Win+N counts the dock's tiles after ไผ่.
    #[test]
    fn win_tab_and_win_numbers() {
        let a = area(1280, 800, 3);
        let r = FORM.rect(shell::to_surface(a), ID).unwrap();
        let (cw, ch) = card();
        assert_eq!(hit(3, 0, 1280, 800, r.x + cw / 2, r.y + ch / 2), Some(0));
        assert_eq!(hit(3, 0, 1280, 800, r.x + cw + list::CARD_GAP + cw / 2, r.y + ch / 2), Some(1));
        assert_eq!(hit(3, 0, 1280, 800, 5, 5), None, "outside");
        use crate::dock::Tile;
        // ไผ่ + 4 pinned, 2 others open
        assert_eq!(numbered(1, 5, 2), Some(Tile::App(1)));
        assert_eq!(numbered(4, 5, 2), Some(Tile::App(4)));
        assert_eq!(numbered(5, 5, 2), Some(Tile::Win(0)));
        assert_eq!(numbered(6, 5, 2), Some(Tile::Win(1)));
        assert_eq!(numbered(7, 5, 2), None);
        assert_eq!(numbered(0, 5, 2), None, "the tenth");
        assert_eq!(numbered(0, 11, 0), Some(Tile::App(10)));
    }
}
