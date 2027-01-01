//! A window's frame on Phai OS: the glass around a program's window, its title in the middle and the
//! three lights on the right (close, maximize, minimize; the owner, 2026-12-02: "ปุ่ม max/mini/close
//! เอาไว้ด้านขวาเหมือนเดิม"), lifted from phai-display's `shell::draw` (the owner, 2026-12-08: "ทุกอย่าง
//! ต้องออกจาก phai studio ทั้งหมด"). Every window of Phai Desktop is a form's window, so its frame is the
//! form's own, drawn here for every program; the desktop gives where it is and its state.
//!
//! Its look is the sheet's kind `window` (desktop.css, phai:os under it): `border-radius` its
//! corners, `border-color` its rim, `color` its title; `window:focus` the window in front (its title,
//! and the rim of light laid over its inside in its `accent-color`, [`draw_over`]). What a sheet does not say is Look 2's
//! own, as phai-display drew it.

use crate::sheet::{self, Query, Sheet, State};
use crate::{fit, rgba, Painter, Rect, Rgb};

/// The corners when the sheet says none (Look 2's).
pub const RADIUS: f32 = 10.0;

/// The lights' colours, from the right: close, maximize, minimize.
pub const LIGHTS: [Rgb; 3] = [(255, 95, 87), (40, 200, 120), (254, 188, 46)];

/// What the frame shows.
#[derive(Debug, Clone, Copy, Default)]
pub struct Frame<'a> {
    pub title: &'a str,
    /// In front (`window:focus`): its title bright, its lights in their colours, a rim of light.
    pub active: bool,
    /// The pointer is over its lights: they are lit in their colours and show what they do.
    pub hovered: bool,
    /// How far each light has swollen under the pointer (its spring, 0 at rest), from the right.
    pub lights: [f32; 3],
    /// The program's picture covers its inside (not see-through): the glass only on the title bar.
    pub opaque: bool,
    /// A window that may not be closed, made small or made large (the installer from the CD, which
    /// is left only by its own Cancel): no lights; its title stays in the middle.
    pub locked: bool,
    /// A window that fills the screen with no frame (the installer from the CD while installing): its
    /// glass edge to edge, no shadow, corners, rim, title or lights; `f` is its whole inside.
    pub whole: bool,
    /// Its corners no rounder than this, whatever the sheet says: a window that reaches the screen's sides has none, and no rim
    /// either (the owner, 2027-01-01: "ต้องขยายให้สุดเต็มจอเลย"; the wallpaper showed in its four corners). None: the sheet's.
    pub corners: Option<f32>,
}

impl Frame<'_> {
    /// Against the screen's sides: nothing of an edge is drawn.
    fn square(&self) -> bool {
        self.corners.is_some_and(|c| c < 0.5)
    }

    fn radius(&self, st: &sheet::Style) -> f32 {
        let r = st.border_radius.map_or(RADIUS, |v| v as f32);
        self.corners.map_or(r, |c| r.min(c.max(0.0)))
    }
}

/// The light `k` (0 close, 1 maximize, 2 minimize) of the frame `f`, from the right.
pub fn light(f: Rect, k: usize) -> Rect {
    Rect::new(f.right() - 24 - k as i32 * 20, f.y + 8, 12, 12)
}

/// The sheets' word on a window in front or not (the project's over Phai OS's own).
fn style(css: Option<&Sheet>, active: bool) -> sheet::Style {
    let q = Query { kind: "window", classes: &[], id: None, state: State { focus: active, ..Default::default() } };
    let own = sheet::glass().style(&q);
    match css {
        Some(p) => own.under(&crate::look::follow(p).map_or_else(|| p.style(&q), |f| f.style(&q))),
        None => own,
    }
}

/// The frame `f` of a window whose inside starts `title_h` below its top: its shadow, its glass
/// (the desktop's frost), its rim, its title and its lights; the program's picture is drawn after.
pub fn draw(p: &mut dyn Painter, f: Rect, title_h: i32, w: &Frame, css: Option<&Sheet>) {
    if w.whole {
        p.frost_in(f, 0.0, 0.5, f);
        return;
    }
    let st = style(css, w.active);
    let radius = w.radius(&st);
    p.shadow_soft(f, radius, 22.0, 8, if w.active { 0.55 } else { 0.38 });
    // glass where the program's picture will not cover it: the title bar, or all of it when the
    // picture is see-through (the owner, 2026-12-06: "พื้นหลังของโปรแกรม ก็ให้มัน โปร่งแสงด้วย")
    let only = if w.opaque { Rect::new(f.x, f.y, f.w, title_h + 2) } else { f };
    p.frost_in(f, radius, if w.active { 0.5 } else { 0.62 }, only);
    let rim = st.border_color.map_or(rgba(0x2e, 0x5c, 0x46, 255), |c| rgba(c.r, c.g, c.b, c.a.max(1)));
    if !w.square() {
        p.round(f, radius, &mut |_, _, d| if d > -1.0 { rim } else { 0 });
    }
    // the title in the middle, clear of the lights on the right
    let size = 13.0;
    let title = fit(p, w.title, size, true, (f.w - 96).max(0) as f32);
    let tw = p.width(&title, size, true) as i32;
    let tx = (f.x + (f.w - tw) / 2).min(f.right() - 80 - tw).max(f.x + 12);
    let ink = st.color.map_or(if w.active { (232, 255, 243) } else { (150, 205, 175) }, |c| (c.r, c.g, c.b));
    p.text(&title, size, tx, f.y + title_h * 2 / 3, ink, true);
    for (k, col) in LIGHTS.iter().enumerate() {
        if w.locked {
            break;
        }
        let b0 = light(f, k);
        let g = (w.lights[k] * 2.0).round() as i32;
        let b = Rect::new(b0.x - g, b0.y - g, b0.w + 2 * g, b0.h + 2 * g);
        let col = if w.active || w.hovered { *col } else { (80, 105, 92) };
        let (cx, cy) = (b.x as f32 + b.w as f32 / 2.0, b.y as f32 + b.h as f32 / 2.0);
        p.round(b, b.w as f32 / 2.0, &mut |x, y, _| {
            let l = 1.0 - (((x as f32 - cx).powi(2) + (y as f32 - cy + 2.5).powi(2)).sqrt() / (7.0 + g as f32)).min(1.0);
            let add = (l * 60.0) as u16;
            rgba((col.0 as u16 + add).min(255) as u8, (col.1 as u16 + add).min(255) as u8, (col.2 as u16 + add).min(255) as u8, 240)
        });
        if w.hovered {
            // what it does: ×, +, −
            let m = 0x70_000000u32 | 0x0C_1810;
            match k {
                0 => {
                    for d in -2..=2 {
                        p.fill(Rect::new(b0.x + 5 + d, b0.y + 5 + d, 2, 2), m);
                        p.fill(Rect::new(b0.x + 5 + d, b0.y + 5 - d, 2, 2), m);
                    }
                }
                1 => {
                    p.fill(Rect::new(b0.x + 3, b0.y + 5, 6, 2), m);
                    p.fill(Rect::new(b0.x + 5, b0.y + 3, 2, 6), m);
                }
                _ => p.fill(Rect::new(b0.x + 3, b0.y + 5, 6, 2), m),
            }
        }
    }
}

/// Over the program's picture, the window in front: a rim of light (`window:focus`'s
/// `accent-color`, else emerald).
pub fn draw_over(p: &mut dyn Painter, f: Rect, w: &Frame, css: Option<&Sheet>) {
    if !w.active || w.whole || w.square() {
        return;
    }
    let st = style(css, true);
    let radius = w.radius(&st);
    let ring = st.accent_color.map_or_else(|| crate::look::palette().map_or(rgba(52, 211, 153, 60), |p| rgba(p.accent.r, p.accent.g, p.accent.b, 60)), |c| rgba(c.r, c.g, c.b, c.a));
    p.round(f, radius, &mut |_, _, d| if d > -1.2 { ring } else { 0 });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Rec {
        frost: Vec<(Rect, f32, Rect)>,
        shadow: Vec<(Rect, f32)>,
        words: Vec<(String, i32, i32, Rgb)>,
        rounds: Vec<(Rect, u32)>,
        fills: usize,
        radii: Vec<f32>,
    }

    impl Painter for Rec {
        fn fill(&mut self, _: Rect, _: u32) {
            self.fills += 1;
        }
        fn round(&mut self, r: Rect, _: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
            self.rounds.push((r, paint(r.x, r.y + r.h / 2, -0.5)));
        }
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn frost_in(&mut self, r: Rect, radius: f32, dark: f32, only: Rect) {
            self.radii.push(radius);
            self.frost.push((r, dark, only));
        }
        fn shadow_soft(&mut self, _: Rect, _: f32, _: f32, _: i32, alpha: f32) {
            self.shadow.push((Rect::default(), alpha));
        }
        fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool) -> f32 {
            self.words.push((s.into(), x, baseline, color));
            self.width(s, size, bold)
        }
        fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
            s.chars().count() as f32 * size * 0.5
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
    }

    /// The frame as phai-display drew it: the frost over all of it, or the title bar alone when the
    /// program covers its inside; the title in the middle, clear of the lights; the lights where a
    /// press finds them, lit in front, showing what they do under the pointer.
    /// A locked window (the installer from the CD) has no lights: nothing round but its rim, no marks
    /// under the pointer, its title where an unlocked one has it.
    #[test]
    fn a_locked_window_has_no_lights() {
        let f = Rect::new(100, 50, 400, 300);
        let mut open = Rec::default();
        draw(&mut open, f, 28, &Frame { title: "ติดตั้ง", active: true, hovered: true, ..Frame::default() }, None);
        let mut shut = Rec::default();
        draw(&mut shut, f, 28, &Frame { title: "ติดตั้ง", active: true, hovered: true, locked: true, ..Frame::default() }, None);
        assert_eq!(open.rounds.len(), 1 + 3, "the rim and three lights");
        assert_eq!(shut.rounds.len(), 1, "the rim alone");
        assert_eq!(shut.fills, 0, "no ×, + or − under the pointer");
        assert_eq!(shut.words[0].1, open.words[0].1, "the title in the same place");
    }

    /// A whole window (the installer filling the screen): its glass edge to edge and nothing else, no rim
    /// of light over it either.
    #[test]
    fn a_whole_window_is_glass_alone() {
        let f = Rect::new(0, 28, 1280, 772);
        let mut p = Rec::default();
        let w = Frame { title: "ติดตั้ง", active: true, hovered: true, locked: true, whole: true, ..Frame::default() };
        draw(&mut p, f, 0, &w, None);
        draw_over(&mut p, f, &w, None);
        assert_eq!(p.frost, [(f, 0.5, f)]);
        assert!(p.shadow.is_empty() && p.words.is_empty() && p.rounds.is_empty() && p.fills == 0);
    }

    /// A window that fills the screen: its title and lights as ever, no corners and no rim; on its way there its corners are as
    /// round as it is told, never rounder than the sheet's.
    #[test]
    fn a_window_that_fills_the_screen_has_no_corners() {
        let f = Rect::new(0, 0, 1280, 800);
        let mut p = Rec::default();
        let w = Frame { title: "ไผ่", active: true, corners: Some(0.0), ..Frame::default() };
        draw(&mut p, f, 28, &w, None);
        draw_over(&mut p, f, &w, None);
        assert_eq!((p.rounds.len(), p.words.len(), p.radii[0]), (3, 1, 0.0), "three lights, no rim");
        for (say, is) in [(Some(4.0), 4.0), (Some(40.0), RADIUS), (Some(-3.0), 0.0), (None, RADIUS)] {
            let mut p = Rec::default();
            draw(&mut p, f, 28, &Frame { corners: say, ..w }, None);
            assert_eq!(p.radii[0], is);
        }
    }

    #[test]
    fn a_window_s_frame_as_phai_desktop_drew_it() {
        let f = Rect::new(100, 50, 400, 300);
        let mut p = Rec::default();
        draw(&mut p, f, 28, &Frame { title: "ไผ่", active: true, ..Frame::default() }, None);
        assert_eq!(p.frost, [(f, 0.5, f)]);
        assert_eq!(p.shadow[0].1, 0.55);
        let (s, x, base, ink) = p.words[0].clone();
        assert_eq!((s.as_str(), base, ink), ("ไผ่", 50 + 18, (232, 255, 243)));
        assert_eq!(x, 100 + (400 - 20) / 2, "in the middle");
        assert_eq!(p.rounds[0], (f, rgba(0x2e, 0x5c, 0x46, 255)), "the rim");
        assert_eq!(p.fills, 0, "no marks until the pointer is over the lights");
        // the lights from the right: close at 24 from the edge, 20 apart, 8 below the top
        assert_eq!((light(f, 0), light(f, 2)), (Rect::new(476, 58, 12, 12), Rect::new(436, 58, 12, 12)));
        // behind, opaque, the pointer over the lights, a long title
        let mut p = Rec::default();
        let long = "ก".repeat(200);
        draw(&mut p, f, 28, &Frame { title: &long, hovered: true, opaque: true, lights: [1.0, 0.0, 0.0], ..Frame::default() }, None);
        assert_eq!(p.frost, [(f, 0.62, Rect::new(100, 50, 400, 30))], "the glass on the title bar only");
        assert_eq!(p.words[0].3, (150, 205, 175));
        assert!(p.words[0].0.ends_with('…') && p.words[0].1 + p.words[0].0.chars().count() as i32 * 13 / 2 <= f.right() - 80 + 7);
        let close = p.rounds.iter().find(|(r, _)| r.w == 16).expect("the close light swollen by 2");
        assert_eq!(close.0, Rect::new(474, 56, 16, 16));
        assert_eq!(p.fills, 10 + 2 + 1, "×, + and − under the pointer");
        // the rim of light over the inside, in front only
        let mut p = Rec::default();
        draw_over(&mut p, f, &Frame { active: false, ..Frame::default() }, None);
        assert!(p.rounds.is_empty());
        draw_over(&mut p, f, &Frame { active: true, ..Frame::default() }, None);
        assert_eq!(p.rounds, [(f, rgba(52, 211, 153, 60))]);
    }

    /// The sheet's `window` says its corners, rim and title; `window:focus` the one in front.
    #[test]
    fn a_window_s_look_from_its_sheet() {
        let css = Sheet::parse("window { border-radius: 14px; border-color: #112233; color: #445566; } window:focus { color: #ffffff; accent-color: rgba(250, 200, 0, 0.5); }").unwrap();
        let f = Rect::new(0, 0, 300, 200);
        let mut p = Rec::default();
        draw(&mut p, f, 28, &Frame { title: "a", ..Frame::default() }, Some(&css));
        assert_eq!((p.rounds[0].1, p.words[0].3), (rgba(0x11, 0x22, 0x33, 255), (0x44, 0x55, 0x66)));
        let mut p = Rec::default();
        draw(&mut p, f, 28, &Frame { title: "a", active: true, ..Frame::default() }, Some(&css));
        assert_eq!(p.words[0].3, (255, 255, 255));
        draw_over(&mut p, f, &Frame { active: true, ..Frame::default() }, Some(&css));
        assert_eq!(p.rounds.last().unwrap().1, rgba(250, 200, 0, 128));
    }
}
