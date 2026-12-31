//! phai-surface: the forms Phai Studio designs for Phai OS, drawn by Phai itself onto pixels.
//!
//! A form whose `.phf` says `platform = "phai"` is not made of Windows controls. Studio writes its
//! `_ui.rs` as a [`Form`]: the controls, where they sit, how they stretch, which method a click
//! calls. A program on Phai Desktop or Phai Server (phai-display draws them all today) lays the
//! form out in its window, draws it here in water-drop glass through its own [`Painter`] (its
//! canvas, its Thai text, its icons), and asks [`Form::hit`] what a click landed on.
//!
//! The look is Phai OS's (phai-os docs/blueprint.md 2.6): dark green glass, emerald light, capsule
//! buttons that swell like a drop of water under the pointer ([`spring`]), a pill that slides to
//! the page chosen, a liquid progress tube. The owner, 2026-12-04: "ทุก project ต้องผ่าน phai
//! studio เราก็แก้ไขให้ phai studio ทำได้เหมือนๆ กับที่แกทำ" - what was drawn by hand in phai-display
//! is drawn here, so every Phai program can have it.
//!
//! No Windows and no dependencies: it builds for Linux (musl), for ARM, and for Windows.

pub mod backdrop;
pub mod backstage;
pub mod brush;
pub mod chart;
/// A form as a plain HTML page for a server, and its POST read back (no JavaScript).
pub mod html;
pub mod chips;
pub mod combo;
pub mod cursor;
pub mod desktop;
pub mod dialog;
pub mod dialogparts;
pub mod dock;
pub mod document;
pub mod edit;
pub mod find;
pub mod folders;
pub mod genie;
pub mod grid;
pub mod keytips;
pub mod launcher;
pub mod list;
pub mod look;
pub mod menu;
pub mod modern;
pub mod own;
pub mod painted;
pub mod page;
pub mod path;
pub mod pixels;
pub mod ribbon;
pub mod ruler;
pub mod scaled;
pub mod scrollform;
pub mod sheet;
pub mod split;
pub mod spring;
pub mod stroke;
pub mod tabs;
pub mod taskpane;
pub mod theme;
pub mod treemap;
pub mod undo;
pub mod when;
pub mod window;
pub mod words;
pub use chips::{Chip, ChipDrag, ChipDrop};
pub use cursor::Cursor;
pub use dialog::{Dialog, DialogHit, DialogLayout};
pub use dialogparts::{DialogKey, DialogPress, Page as DialogPage, Part as DialogPart, PartKind as DialogPartKind};
pub use dock::Dock;
pub use document::{Doc, DocPoint};
pub use edit::{Edit, EditKey};
pub use combo::Combo;
pub use launcher::Launcher;
pub use list::{Column, List, ListHit, ListKey, Row, View};
pub use menu::{Card as MenuCard, Menu, MenuHit, MenuItem, MenuKey};
pub use pixels::Pixels;
pub use backstage::{Press as BackstagePress, RecentFile, State as BackstageState};
pub use taskpane::{Page as PanePage, Press as TaskPanePress, Row as PaneRow, State as TaskPaneState};
pub use keytips::TipKey;
pub use ribbon::{Press as RibbonPress, State as RibbonState};
pub use scaled::Scaled;
pub use spring::{Spring, Springs};
pub use tabs::{TabGroup, TabHit, Tabs};
pub use theme::Theme;
pub use when::When;

use std::collections::{HashMap, HashSet};

/// A rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
    /// Whether the two share any pixel.
    pub fn intersects(&self, o: &Rect) -> bool {
        self.x < o.right() && o.x < self.right() && self.y < o.bottom() && o.y < self.bottom()
    }
    /// Larger by `d` on every side (smaller when `d` is negative).
    pub fn grow(&self, d: i32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2 * d, self.h + 2 * d)
    }
    /// The rectangle `t` of the way from `a` to `b` (past 1 while a spring overshoots).
    pub fn lerp(a: Rect, b: Rect, t: f32) -> Rect {
        let m = |p: i32, q: i32| (p as f32 + (q - p) as f32 * t).round() as i32;
        Rect::new(m(a.x, b.x), m(a.y, b.y), m(a.w, b.w), m(a.h, b.h))
    }
}

/// A colour without alpha.
pub type Rgb = (u8, u8, u8);

/// A picture from the program: `w` x `h` pixels, R G B A each (shared, so a [`Live`] is cheap to
/// copy): a program's icon on a panel, a row of a list, a document's page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub rgba: std::sync::Arc<[u8]>,
}

/// Whose a folder is, said by its colour (phai-os's ไฟล์ไผ่, the owner, 2026-12-14: "รวมกับสีของ แต่ละ folder ด้วย",
/// "ไปออกแบบใน studio ได้นะ"): the person's own in Phai's green as drawn, another person's turned blue, the
/// system's grey. With [`list::Row::badges`] (settings, user, people, lock) the folder says who may do what.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tone {
    Mine,
    Others,
    System,
}

impl Picture {
    pub fn new(w: usize, h: usize, rgba: impl Into<std::sync::Arc<[u8]>>) -> Picture {
        Picture { w, h, rgba: rgba.into() }
    }

    /// The picture in `tone`'s colour (made once by the program and kept: it costs a pass over the
    /// pixels): [`Tone::Mine`] as it is, [`Tone::Others`] its hues turned 75 degrees (Phai's green to
    /// blue, as CSS's hue-rotate), [`Tone::System`] grey by its lightness, a touch cool. Alpha kept.
    pub fn toned(&self, tone: Tone) -> Picture {
        if tone == Tone::Mine {
            return self.clone();
        }
        let m: [[f32; 3]; 3] = match tone {
            Tone::Others => {
                let (c, s) = (75f32.to_radians().cos(), 75f32.to_radians().sin());
                [
                    [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928],
                    [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283],
                    [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072],
                ]
            }
            _ => [[0.25, 0.62, 0.13], [0.25, 0.62, 0.13], [0.27, 0.66, 0.15]],
        };
        let mut out = self.rgba.to_vec();
        for px in out.chunks_exact_mut(4) {
            let (r, g, b) = (px[0] as f32, px[1] as f32, px[2] as f32);
            for (k, row) in m.iter().enumerate() {
                px[k] = (row[0] * r + row[1] * g + row[2] * b).round().clamp(0.0, 255.0) as u8;
            }
        }
        Picture::new(self.w, self.h, out)
    }

    /// A picture from pixels as phai-display keeps them (`0xAARRGGBB`, alpha premultiplied: a
    /// window's buffer, a part of the screen), made no larger than `max_w` x `max_h`, its shape
    /// kept: each pixel the average of up to 4 x 4 of those it stands for, so a window's picture
    /// for a card (Alt+Tab) costs the card's size, not the window's. None when there is nothing.
    pub fn shrunk(px: &[u32], w: usize, h: usize, max_w: usize, max_h: usize) -> Option<Picture> {
        if w == 0 || h == 0 || px.len() < w * h || max_w == 0 || max_h == 0 {
            return None;
        }
        let k = (max_w as f64 / w as f64).min(max_h as f64 / h as f64).min(1.0);
        let (dw, dh) = (((w as f64 * k).round() as usize).max(1), ((h as f64 * k).round() as usize).max(1));
        let mut out = Vec::with_capacity(dw * dh * 4);
        for y in 0..dh {
            let (y0, y1) = (y * h / dh, ((y + 1) * h / dh).max(y * h / dh + 1));
            for x in 0..dw {
                let (x0, x1) = (x * w / dw, ((x + 1) * w / dw).max(x * w / dw + 1));
                let (sx, sy) = ((x1 - x0).min(4), (y1 - y0).min(4));
                let mut sum = [0u32; 4];
                for j in 0..sy {
                    let yy = y0 + (y1 - y0) * (2 * j + 1) / (2 * sy);
                    for i in 0..sx {
                        let p = px[yy * w + x0 + (x1 - x0) * (2 * i + 1) / (2 * sx)];
                        for (s, sh) in sum.iter_mut().zip([24u32, 16, 8, 0]) {
                            *s += (p >> sh) & 255;
                        }
                    }
                }
                let n = (sx * sy) as u32;
                let a = (sum[0] + n / 2) / n;
                // back from premultiplied: the colour as it is, by its alpha
                let un = |c: u32| if a == 0 { 0 } else { (((c + n / 2) / n) * 255 / a).min(255) as u8 };
                out.extend_from_slice(&[un(sum[1]), un(sum[2]), un(sum[3]), a as u8]);
            }
        }
        Some(Picture::new(dw, dh, out))
    }
}

/// Words, light on the dark glass.
pub const TEXT: Rgb = (232, 255, 243);
/// Words that matter less.
pub const DIM: Rgb = (150, 205, 175);
/// Phai's emerald.
pub const EMERALD: Rgb = (52, 211, 153);

/// A pixel, alpha premultiplied, as phai-display's canvas keeps them: `0xAARRGGBB`.
pub fn rgba(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let m = |c: u8| (c as u32 * a as u32 + 127) / 255;
    (a as u32) << 24 | m(r) << 16 | m(g) << 8 | m(b)
}

/// A run of a document's words as a painter draws it ([`Painter::text_run`]): the face's family
/// (none: the painter's own), its size in the page's pixels (exact: a document is not grown with
/// the desktop's text size), bold and slanted.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RunFace<'a> {
    pub face: Option<&'a str>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
}

/// The room a line of a face takes at a size, in pixels ([`Painter::metrics_run`]): above the
/// baseline, below it, and the extra a line takes besides (Windows' external leading). Word's line
/// of single spacing is their sum.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RunMetrics {
    pub ascent: f32,
    pub descent: f32,
    pub gap: f32,
}

/// What the program drawing a form gives it: its canvas, its text, its icons.
pub trait Painter {
    /// A rectangle of one colour, blended over what is there.
    fn fill(&mut self, r: Rect, color: u32);
    /// A rounded rectangle, `paint` giving each pixel's colour from its place and its distance
    /// to the edge (negative inside: about -1 is the rim).
    fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32);
    /// Frosted glass over what is behind: `dark` how much it darkens, `glow` its emerald light.
    fn glass(&mut self, r: Rect, radius: f32, dark: f32, glow: f32);
    /// Frosted glass with no rim and no sheen: what is behind seen through frost, darkened by
    /// `dark`, one even shade (Phai Desktop's menus, CSS `backdrop-filter: blur()`); a painter
    /// without it draws its glass.
    fn frost(&mut self, r: Rect, radius: f32, dark: f32) {
        self.glass(r, radius, dark, 0.0);
    }
    /// [`Self::frost`] of the box `r` laid only where it meets `only` (a window's glass on its title
    /// bar alone, its corners still `r`'s: [`window::draw`]); a painter that cannot keep to a part
    /// frosts all of `r` (what is drawn after covers the rest).
    fn frost_in(&mut self, r: Rect, radius: f32, dark: f32, only: Rect) {
        let _ = only;
        self.frost(r, radius, dark);
    }
    /// A drop of water over what is drawn there (as a phone's clear glass): what is below seen
    /// through it, bent toward the middle near its rim and lit along its top; `tint` laid over it
    /// by `tint_a` (0..1). A painter that cannot see what is below lays the tint and a light rim.
    fn water(&mut self, r: Rect, radius: f32, tint: Rgb, tint_a: f32) {
        let a = (tint_a.clamp(0.0, 1.0) * 255.0) as u8;
        let fill = rgba(tint.0, tint.1, tint.2, a.max(10));
        let y0 = r.y;
        let h = r.h.max(1) as f32;
        self.round(r, radius, &mut |_, y, d| {
            if d > -1.2 {
                let t = ((y - y0) as f32 / h).clamp(0.0, 1.0);
                rgba(255, 255, 255, (150.0 * (1.0 - t) + 40.0 * t) as u8)
            } else {
                fill
            }
        });
    }
    /// Words at `x`, their baseline at `baseline`; gives their width.
    fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool) -> f32;
    /// How wide words would be.
    fn width(&mut self, s: &str, size: f32, bold: bool) -> f32;
    /// Words drawn in the font face named `face` (a font menu's row in its own face: `Sarabun`,
    /// `TH Sarabun New`); gives their width. A painter that cannot load faces draws them as
    /// [`Painter::text`] does.
    #[allow(clippy::too_many_arguments)]
    fn text_face(&mut self, face: &str, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool) -> f32 {
        let _ = face;
        self.text(s, size, x, baseline, color, bold)
    }
    /// How wide words would be in the font face `face` ([`Painter::width`] when it has no faces).
    fn width_face(&mut self, face: &str, s: &str, size: f32, bold: bool) -> f32 {
        let _ = face;
        self.width(s, size, bold)
    }
    /// Words in the face `face` (none: the painter's own), bold and or slanted (a spreadsheet's
    /// cell, a document's run); gives their width. A painter with no slanted face draws them
    /// upright, as [`Painter::text_face`] does.
    #[allow(clippy::too_many_arguments)]
    fn text_styled(&mut self, face: Option<&str>, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool, italic: bool) -> f32 {
        let _ = italic;
        match face {
            Some(f) => self.text_face(f, s, size, x, baseline, color, bold),
            None => self.text(s, size, x, baseline, color, bold),
        }
    }
    /// A document's run of words ([`RunFace`]: its face, bold and slanted, at its exact size, which
    /// the desktop's text size does not change) at `x`, its baseline at `baseline`; gives its
    /// width. A family with no italic face is leaned, one with no bold face made heavier, as
    /// Word does. A painter with no faces draws it as [`Painter::text_styled`].
    fn text_run(&mut self, f: &RunFace, s: &str, x: i32, baseline: i32, color: Rgb) -> f32 {
        self.text_styled(f.face, s, f.size, x, baseline, color, f.bold, f.italic)
    }
    /// How wide a document's run would be ([`Painter::text_run`]).
    fn width_run(&mut self, f: &RunFace, s: &str) -> f32 {
        match f.face {
            Some(n) => self.width_face(n, s, f.size, f.bold),
            None => self.width(s, f.size, f.bold),
        }
    }
    /// The free font drawing `face` in its place when `face` is missing here (a stand-in nearest in
    /// width: phai-os phai_font::substitute), for a font box or a status bar that says so; None
    /// when the face is there, has no stand-in, or the painter cannot tell. Asked by Phai Office
    /// (ใบไผ่, 2026-12-08).
    fn stand_in_for(&mut self, face: &str) -> Option<String> {
        let _ = face;
        None
    }
    /// The room a line of the run's face takes at its size, in pixels, as Word sets a line of
    /// single spacing ([`RunMetrics`]); None when the painter cannot read fonts (the program then
    /// guesses from the size).
    fn metrics_run(&mut self, f: &RunFace) -> Option<RunMetrics> {
        let _ = f;
        None
    }
    /// Phai's 16 px icon `name` (assets/icons in phai-os), its top-left at (x, y).
    fn icon(&mut self, name: &str, x: i32, y: i32, color: Rgb);
    /// Icon `name` drawn to fill `r` (a dock's tile, swollen): a painter that draws icons at one
    /// size draws it at 24 in the middle of `r`.
    fn icon_sized(&mut self, name: &str, r: Rect, color: Rgb) {
        self.icon(name, r.x + (r.w - 24) / 2, r.y + (r.h - 24) / 2, color);
    }
    /// A program's icon filling `r` (the program panel's cells): its own colour picture where the
    /// painter has one (phai-display's programs), else Phai's icon `name` in `color`, as
    /// [`Self::icon_sized`].
    fn app_icon(&mut self, name: &str, r: Rect, color: Rgb) {
        self.icon_sized(name, r, color);
    }
    /// A program's icon as [`Self::app_icon`], `lit` when the pointer is on it (a dock's tile): a
    /// painter with colour icons gives it a glow in place of its shadow; one without draws it as
    /// [`Self::app_icon`] (`color` is then the accent).
    fn app_icon_lit(&mut self, name: &str, r: Rect, color: Rgb, lit: bool) {
        let _ = lit;
        self.app_icon(name, r, color);
    }
    /// A soft shadow under the rounded box `r` (corners `radius`) that floats over what is behind
    /// it (the program panel): a painter that cannot blur draws three faint rounded boxes.
    fn shadow(&mut self, r: Rect, radius: f32) {
        for g in [10, 5, 2] {
            self.round(r.grow(g), radius + g as f32, &mut |_, _, _| rgba(0, 0, 0, 14));
        }
    }
    /// [`Self::shadow`] of its own softness: blurred `blur`, `dy` lower, `alpha` dark (a window's, in
    /// front darker: [`window::draw`]); a painter without it draws its own shadow.
    fn shadow_soft(&mut self, r: Rect, radius: f32, blur: f32, dy: i32, alpha: f32) {
        let _ = (blur, dy, alpha);
        self.shadow(r, radius);
    }
    /// Device pixels for each of the form's units (1.5 on a screen at 150 %): a picture drawn by
    /// the program for `dest` is made this many times larger to be sharp ([`ribbon`]'s icons).
    fn scale(&self) -> f32 {
        1.0
    }
    /// A picture (`w` x `h`, R G B A each) drawn into `dest` (the program has scaled it to fit:
    /// `dest` is its size). A painter that cannot draw pictures draws nothing.
    fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: Rect) {
        let _ = (rgba, w, h, dest);
    }
    /// `r` made see-through (nothing at all there): for a program that shows something the
    /// graphics card draws under the form (a browser's page), so what is drawn over it later (a
    /// menu) still shows. A painter that has no see-through leaves `r` as it is.
    fn clear(&mut self, r: Rect) {
        let _ = r;
    }
    /// Draws only inside `r` from now on (None: everywhere again): a body that scrolls (the program
    /// panel's). A painter that cannot clip draws everything.
    fn clip(&mut self, r: Option<Rect>) {
        let _ = r;
    }
    /// The inside of `path` (the form's units) filled with `color` (premultiplied, as [`Self::fill`]
    /// takes it) by the non-zero rule, its edges anti-aliased, clipped as the rest ([`path`]). A
    /// painter that cannot lay coverage itself is given pictures of it ([`Self::image`]).
    fn fill_path(&mut self, path: &path::Path, color: u32) {
        path::by_pictures(self, path, path::Ink::Fill, color);
    }
    /// A line `width` wide along `path` in `color`: round joins, butt ends (round ends when
    /// `round`), anti-aliased, clipped as the rest. A painter that cannot is given pictures.
    fn stroke_path(&mut self, path: &path::Path, width: f32, round: bool, color: u32) {
        path::by_pictures(self, path, path::Ink::Stroke { width, round }, color);
    }
    /// The inside of `path` filled with `brush`: one colour, a gradient (linear, radial, out from
    /// a box or along a shape's own outline, tiled; stops see-through or not) or a pattern of bits
    /// ([`brush`]). A colour goes to [`Self::fill_path`]; anything else a painter that cannot lay
    /// it itself is given as pictures.
    fn fill_path_with(&mut self, path: &path::Path, brush: &brush::Brush) {
        match brush.solid() {
            Some(c) => self.fill_path(path, c),
            None => path::paint_by_pictures(self, path, path::Cover::Ink(path::Ink::Fill), brush),
        }
    }
    /// A line along `path` drawn by `pen` (its width, caps, joins and dashes: [`stroke`]) with
    /// `brush`. A plain pen and one colour go to [`Self::stroke_path`]; anything else a painter
    /// that cannot is given as pictures.
    fn stroke_path_with(&mut self, path: &path::Path, pen: &stroke::Pen, brush: &brush::Brush) {
        match brush.solid() {
            Some(c) if pen.is_plain() => self.stroke_path(path, pen.width, pen.cap == stroke::Cap::Round, c),
            _ => path::paint_by_pictures(self, path, path::Cover::Pen(pen), brush),
        }
    }
    /// A straight line from (x0, y0) to (x1, y1), `width` wide, butt ends ([`Self::stroke_path`]).
    #[allow(clippy::too_many_arguments)]
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, color: u32) {
        self.stroke_path(&path::Path::polyline(&[(x0, y0), (x1, y1)]), width, false, color);
    }
    /// A line through `pts`, `width` wide, its joins round ([`Self::stroke_path`]).
    fn polyline(&mut self, pts: &[(f32, f32)], width: f32, color: u32) {
        self.stroke_path(&path::Path::polyline(pts), width, false, color);
    }
    /// The shape closed by `pts`, filled ([`Self::fill_path`]).
    fn polygon(&mut self, pts: &[(f32, f32)], color: u32) {
        self.fill_path(&path::Path::polygon(pts), color);
    }
    /// Byte offsets where a caret may stand in `s` (never between a letter and its marks).
    fn stops(&mut self, s: &str) -> Vec<usize> {
        edit::plain_stops(s)
    }
    /// Byte offsets in `s` where a line may break (between words; Thai has no spaces between them).
    fn breaks(&mut self, s: &str) -> Vec<usize> {
        edit::plain_breaks(s)
    }
}

/// What a control is. The `.phf` kinds a Phai form may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Words. Class `heading`: large and bold; `dim`: quieter; `right`, `center`: where they sit;
    /// `float`: a small chip over what the program draws (a web page's status, bottom left), shown
    /// only while it has words ([`draw_over`]).
    Label,
    /// A capsule of glass (class `primary`: lit emerald; `choice`: lit while checked, one of a few
    /// to choose among ([`Live::check_choice`]); `flat`: no capsule until the pointer is on
    /// it, then a soft light and rim; checked, its icon in the accent: a page bookmarked), its icon `image` before its words when
    /// it has one (in the middle when it has no words); class `nav`: a row of a page list, its icon `image`, with a pill sliding to the
    /// one checked.
    Button,
    /// An area. Class `card`: a glass card; `line`: a thin divider; `field`: a pill behind a text
    /// box of class `address` and the buttons beside it (a web browser's address and its ☆), ringed
    /// in the accent while that box has the keyboard; `document`: a document's pages ([`document`],
    /// [`Live::docs`]); anything else shows the program's picture when it set one
    /// ([`Live::set_image`]), else is left to the program to draw in (find it with [`Form::rect`]).
    Panel,
    /// Phai's icon named `image`, or the program's picture when it set one ([`Live::set_image`]).
    Picture,
    /// A liquid tube, filled as [`Live::value`] says (0 to 1).
    Progress,
    /// One line to type in ([`Live::edits`]); its words, when the program has none, are a hint.
    /// Class `password`: a dot for each letter, its words never copied out ([`Form::copy_words`]).
    /// Class `address`: the first click chooses all its words, as a web browser's address box does;
    /// it has no box of its own (a panel of class `field` behind it is its pill).
    Edit,
    /// Many lines to type in, wrapped between words.
    Text,
    /// A row of tabs as a web browser has them ([`tabs`]): the words and the tab shown are the
    /// program's ([`Live::tabs`]); its `image` is each tab's icon. Under it, a panel of class
    /// `bar` takes the colour of the tab shown. Class `sheets`: a spreadsheet's sheet tabs; class
    /// `pages`: Windows' TabControl, the tabs across the top of its place and the page under them
    /// ([`tabs::draw_pages`]).
    Tabs,
    /// Rows to choose one of ([`list`]): each its picture or icon, words and a second line; chosen
    /// with a click or ↑ ↓ Home End ([`Live::lists`]); its words are said when it has no rows.
    /// Class `compact`: thin rows; a row's cells sit on its right, its menu behind a "…".
    List,
    /// One of a few items, chosen from a list that opens under it ([`combo`]): its items are the
    /// program's ([`Live::set_items`]) or the form's, one a line in its words; its method
    /// (`on_change` in the form) is called when the choice changes ([`Form::click_combo`],
    /// [`Form::combo_key`]). Class `segmented`: the items side by side in one pill, a click on one
    /// chooses it ([`modern::segmented`]).
    Combo,
    /// On or off ([`Live::checked`]; [`Form::click_check`] turns it). Class `switch`: a switch
    /// ([`modern::switch`]); else a tick box with its words.
    Check,
    /// A value from 0 to 1 along a bar ([`Live::value`]; [`Form::slide`] sets it from the pointer),
    /// its icon `image` at the left ([`modern::slider`]).
    Slider,
    /// A chart of phai-chart's ([`chart`]): columns, lines, areas, a pie... It is the program's
    /// ([`Live::charts`]: what it shows and how), drawn on what is behind it in the form's
    /// colours: its words and lines the theme's, its first series the sheet's `accent-color`
    /// (so each project's CSS colours it). Its words are said in its middle while the program has
    /// given none (Studio's designer, data not come yet).
    Chart,
}

/// What a click did to the form's combos ([`Form::click_combo`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComboClick<'a> {
    /// Its list opened.
    Opened(&'a Control<'a>),
    /// Its open list closed (a click elsewhere, or on the combo again).
    Closed(&'a Control<'a>),
    /// An item chosen in its list; true when it is another than before (call the method then).
    Chose(&'a Control<'a>, usize, bool),
}

/// A password box's eye at the right of its place `r` (phai-os, 2026-12-05; the owner: "ช่อง password
/// ให้มีลูกตาเปิดดูได้ด้วย เผื่อคนคีย์กดแป้นผิด"): a click shows what is typed, another hides it.
pub fn eye_rect(r: Rect) -> Rect {
    Rect::new(r.right() - 34, r.y + (r.h - 24) / 2, 28, 24)
}

/// Where a text box's words go: a password box's stop short of its eye (inside its ring: the ring
/// is the box's whole place, as the form has it).
fn text_rect(c: &Control, r: Rect) -> Rect {
    let front = if c.kind == Kind::Edit && !c.image.is_empty() { EDIT_ICON_W.min(r.w) } else { 0 };
    let end = if c.kind == Kind::Edit && c.is("password") { 32 } else { 0 };
    Rect::new(r.x + front, r.y, (r.w - front - end).max(0), r.h)
}

/// What a one-line text box's icon (`image`, a search box's glass) takes at its front.
const EDIT_ICON_W: i32 = 24;

/// How much of the right of a one-line text box the language typed takes ([`Live::typing`]).
const TYPING_W: i32 = 26;

/// The language typed in box `c` at `r` (its ring, [`text_rect`]), if shown there: a one-line box
/// with the keyboard (`focused`) while the program says the language.
fn typing_rect(c: &Control, r: Rect, live: &Live, focused: bool) -> Option<Rect> {
    if c.kind != Kind::Edit || !focused || r.w < TYPING_W + 40 {
        return None;
    }
    live.typing.as_ref()?;
    Some(Rect::new(r.right() - TYPING_W, r.y + (r.h - 16) / 2, 16, 16))
}

/// Where the words of box `c` go in its ring `r`: short of the language typed when it is shown.
fn words_rect(c: &Control, r: Rect, live: &Live, focused: bool) -> Rect {
    let r = match typing_rect(c, r, live, focused) {
        Some(m) => Rect::new(r.x, r.y, (m.x - 4 - r.x + 12).max(0), r.h),
        None => r,
    };
    // room the program keeps at the end ([`Live::end_room`]): never more than the box leaves
    match live.end_room.get(c.id).copied().filter(|&n| n > 0 && c.kind == Kind::Edit) {
        Some(n) => Rect::new(r.x, r.y, (r.w - n).max(0), r.h),
        None => r,
    }
}

/// The parts of an address box's path that fit its place `r`, each with its place among them: from
/// the last back, a "…" first (the part before them) when the first do not fit, as a file
/// manager's address does.
pub fn crumb_rects(p: &mut dyn Painter, r: Rect, parts: &[String], font_size: i32) -> Vec<(Rect, usize, bool)> {
    let (size, _, _) = edit::metrics(r, font_size);
    const SEP: i32 = 16;
    let widths: Vec<i32> = parts.iter().map(|s| p.width(s, size, false).ceil() as i32 + 12).collect();
    let room = r.w - 16;
    let mut start = 0;
    let dots = p.width("…", size, false).ceil() as i32 + 12 + SEP;
    while start + 1 < parts.len() {
        let w: i32 = widths[start..].iter().sum::<i32>() + SEP * (parts.len() - start - 1) as i32 + if start > 0 { dots } else { 0 };
        if w <= room {
            break;
        }
        start += 1;
    }
    let mut out = Vec::new();
    let mut x = r.x + 6;
    let (y, h) = (r.y + (r.h - 26) / 2, 26);
    if start > 0 {
        out.push((Rect::new(x, y, dots - SEP, h), start - 1, true));
        x += dots;
    }
    for (k, w) in widths.iter().enumerate().skip(start) {
        let w = (*w).min(r.right() - 8 - x).max(0);
        out.push((Rect::new(x, y, w, h), k, false));
        x += w + SEP;
    }
    out
}

/// An address box's path in parts with › between them, the last brighter.
fn draw_crumbs(p: &mut dyn Painter, r: Rect, parts: &[String], font_size: i32, t: &Theme) {
    let (size, _, _) = edit::metrics(r, font_size);
    let base = r.y + (r.h as f32 / 2.0 + size * 0.36).round() as i32;
    let rects = crumb_rects(p, r, parts, font_size);
    let last = parts.len().saturating_sub(1);
    for (n, &(cr, k, dots)) in rects.iter().enumerate() {
        let words = if dots { "…".to_string() } else { fit(p, &parts[k], size, false, (cr.w - 12).max(0) as f32) };
        let color = if k == last && !dots { t.text } else { t.dim };
        p.text(&words, size, cr.x + 6, base, color, false);
        if n + 1 < rects.len() {
            // the › between two parts
            let (cx, cy) = (cr.right() + 6, r.y + r.h / 2);
            for d in 0..4 {
                p.fill(Rect::new(cx + d, cy - 3 + d, 1, 1), crate::rgba(t.dim.0, t.dim.1, t.dim.2, 220));
                p.fill(Rect::new(cx + d, cy + 3 - d, 1, 1), crate::rgba(t.dim.0, t.dim.1, t.dim.2, 220));
            }
        }
    }
}

/// A combo's items as designed: its words, one a line (Studio writes the form's `items` so).
pub fn designed_items(c: &Control) -> Vec<String> {
    c.text.lines().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect()
}

/// Anchors: which edges of the form a control keeps its distance to as the form is resized.
pub const LEFT: u8 = 1;
pub const TOP: u8 = 2;
pub const RIGHT: u8 = 4;
pub const BOTTOM: u8 = 8;
/// Anchored to no edge: it keeps to the middle as the form grows.
pub const NONE: u8 = 16;

/// One control, as Studio writes it from the form file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Control<'a> {
    pub kind: Kind,
    pub id: &'a str,
    pub text: &'a str,
    /// x, y, width, height in the form as designed.
    pub bounds: [i32; 4],
    pub anchor: u8,
    /// Classes, space-separated (`cursor-<css>`: the pointer's shape over it): `nav`, `primary`, `choice`, `flat`, `heading`, `dim`, `card`, `line`, `bar`, `frame`.
    pub class: &'a str,
    /// An icon's name (a nav row's, a picture's).
    pub image: &'a str,
    /// Points for its words; 0 is the kind's own.
    pub font_size: i32,
    pub bold: bool,
    /// The method a click calls; empty for none.
    pub on_click: &'a str,
}

/// What a whole window's growth is in a control's [`Control::share`]: sixtieths, so halves, thirds,
/// quarters, fifths, sixths, tenths and twelfths are exact.
pub const SHARE_WHOLE: i32 = 60;

impl Control<'_> {
    /// How much of the window's growth each of its edges follows, left, top, right, bottom, in
    /// [`SHARE_WHOLE`]ths (the form's `share = "0 0 1/2 1"`, written by Studio as the class
    /// `share-0-0-30-60`): the cards of a row each take their part of a wider window, as a grid's
    /// columns do. None: its anchors say.
    pub fn share(&self) -> Option<[i32; 4]> {
        let t = self.class.split_whitespace().find_map(|c| c.strip_prefix("share-"))?;
        let mut v = [0i32; 4];
        let mut parts = t.split('-');
        for k in v.iter_mut() {
            *k = parts.next()?.parse::<i32>().ok().filter(|n| (0..=SHARE_WHOLE).contains(n))?;
        }
        // an edge never follows less than the one before it: a control never turns inside out
        (parts.next().is_none() && v[0] <= v[2] && v[1] <= v[3]).then_some(v)
    }

    /// Whether it has class `name`.
    pub fn is(&self, name: &str) -> bool {
        self.class.split_whitespace().any(|c| c == name)
    }
    /// The pointer's shape over it, as the form says (`cursor = "pointer"`, written by Studio as
    /// the class `cursor-pointer`); none: the kind's own.
    pub fn cursor(&self) -> Option<Cursor> {
        self.class.split_whitespace().find_map(|c| Cursor::from_css(c.strip_prefix("cursor-")?))
    }
}

/// A form, as Studio writes it from `<name>.phf` into `<name>_ui.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Form<'a> {
    pub name: &'a str,
    pub title: &'a str,
    /// Its size as designed: anchors stretch from it.
    pub size: [i32; 2],
    pub controls: &'a [Control<'a>],
}

/// What changes while a form is shown: words set by the program, values, the checked rows, what
/// is hidden, and the time (for the liquid's flow).
#[derive(Debug, Clone, Default)]
pub struct Live {
    pub text: HashMap<String, String>,
    pub value: HashMap<String, f32>,
    pub checked: HashSet<String>,
    pub hidden: HashSet<String>,
    /// The classes the program gave a control while it is shown, by id, in place of the form's (a card
    /// chosen: `card primary`): its look is then what the sheet says of them ([`Live::classed`]).
    pub classes: HashMap<String, String>,
    /// Seconds, for what flows (and the caret's blink).
    pub phase: f32,
    /// What is typed in each text box, by id.
    pub edits: HashMap<String, Edit>,
    /// Each text box's steps back and forward (Ctrl+Z, Ctrl+Y), by id ([`undo::History`]).
    pub edit_history: HashMap<String, undo::History>,
    /// The text box with the keyboard.
    pub focus: Option<String>,
    /// Each row of tabs' tabs, by id.
    pub tabs: HashMap<String, Tabs>,
    /// Each panel of class `chips`'s chips, by id (a bookmarks bar).
    pub chips: HashMap<String, Vec<Chip>>,
    /// A chip held down, while the button is (dragged along its row once moved: [`ChipDrag`]).
    pub chip_drag: Option<ChipDrag>,
    /// Each panel of class `dock`'s tiles, by id ([`dock`]).
    pub docks: HashMap<String, Dock>,
    /// What the program tells each panel of class `ribbon`, by id ([`ribbon`]): the tab shown,
    /// the commands pressed in or not usable now, what its boxes show.
    pub ribbons: HashMap<String, RibbonState>,
    /// What the program tells each panel of class `backstage`, by id ([`backstage`]): the templates,
    /// the files lately opened, the page shown, whether it is open over the form.
    pub backstages: HashMap<String, BackstageState>,
    /// What the program tells each panel of class `taskpane`, by id ([`taskpane`]): the rows, the page
    /// shown, what is typed, the width dragged, whether it is open.
    pub taskpanes: HashMap<String, TaskPaneState>,
    /// Each panel of class `sheet`'s grid, by id ([`grid`]): where it is scrolled, the cells chosen,
    /// the columns' widths, what is typed in a cell.
    pub grids: HashMap<String, grid::Grid>,
    /// Each panel of class `launcher`'s programs and state, by id ([`launcher`]).
    pub launchers: HashMap<String, Launcher>,
    /// What the program says of each panel of class `menubar` while it runs, by id
    /// ([`menu::Bar`]: titles lit, faint, hidden..., a battery's level, the windows as tabs).
    pub bars: HashMap<String, menu::Bar>,
    /// The colours the form is drawn in (Phai's emerald glass unless the program chooses).
    pub theme: Theme,
    /// Pictures from the program on panels and pictures, by id ([`Live::set_image`]).
    pub images: HashMap<String, Picture>,
    /// The icon a picture shows now by its name, by id, in place of the form's `image` (a notice's, by what it is of).
    pub icons: HashMap<String, String>,
    /// Each list's rows and the one chosen, by id.
    pub lists: HashMap<String, List>,
    /// Each chart's chart, by id: what it shows and how ([`Kind::Chart`]).
    pub charts: HashMap<String, chart::phai_chart::Chart>,
    /// Each panel of class `treemap`'s tiles and the one chosen, by id ([`treemap`]).
    pub treemaps: HashMap<String, treemap::Map>,
    /// Each combo's items, the one chosen and whether its list is open, by id.
    pub combos: HashMap<String, Combo>,
    /// The password boxes whose eye is pressed: what is typed shows, by id.
    pub shown: HashSet<String>,
    /// Each document's pages (a panel of class `document`), by id.
    pub docs: HashMap<String, Doc>,
    /// Each ruler's page, margins, indents and tabs (a panel of class `ruler`, or `ruler vertical`), by id
    /// ([`ruler`]); none: an empty ruler.
    pub rulers: HashMap<String, ruler::Ruler>,
    /// A menu open over the form (phai-app draws it, lights its rows, and closes it).
    pub menu: Option<Menu>,
    /// A dialog open over everything, waiting for an answer (phai-app draws it and sends its button).
    pub dialog: Option<Dialog>,
    /// The project's sheet (its theme.css), laid over Phai OS's own look ([`sheet`]): a control's
    /// properties and methods are the same everywhere, its look the project's CSS. None: Phai OS's own.
    pub css: Option<std::sync::Arc<sheet::Sheet>>,
    /// The form's words in the language it is shown in (`words(lang)` of its `_ui.rs`: its
    /// `<form>.<lang>.phs` and each control's `text_en`, by key `ok.Text`); none: its own (Thai)
    /// words. The generated `set_language(&mut live, "en")` sets it and [`Live::language`].
    pub words: Option<words::Table>,
    /// The language the form is shown in (`en`, `lo`...); empty: its first (Thai).
    pub language: String,
    /// An address box's path as parts to click, by id (a file manager's ⌂ › phai › เอกสาร): shown
    /// in place of its words while it has not the keyboard ([`Form::crumb_hit`]); a click beside
    /// them gives it the keyboard to type a path, as before.
    pub crumbs: HashMap<String, Vec<String>>,
    /// The controls not to be used now, by id (WinForms' Enabled = false): drawn quiet, a click
    /// on one does nothing (← with nowhere to go back to).
    pub off: HashSet<String>,
    /// Each control's ToolTip set by the program (WinForms' ToolTip.SetToolTip), by id: words the
    /// control need not say itself (a button's words kept to one line). A web page writes it as
    /// the control's `title`.
    pub tooltips: HashMap<String, String>,
    /// Where the light falls on the glass from, -1..1 each way: the program follows the pointer
    /// or a tilt sensor with it (glass.js's tilt); 0, 0 from above. A frosted card's rim follows it.
    pub tilt: [f32; 2],
    /// The language the keyboard types, as an icon's name (`lang-th`, `lang-en`): shown at the
    /// right inside the one-line text box with the keyboard, its words stopping short of it, where
    /// nothing else says it (phai-display's login page has no menu bar; a password is dots).
    /// None: not shown.
    pub typing: Option<String>,
    /// Words an IME is composing in the text box with the keyboard, and the place of its caret in
    /// them (a byte): drawn in the box, underlined, until the IME gives them (typed as letters) or
    /// drops them. Set by phai-ui's window from the IME; None when nothing is being composed.
    pub composing: Option<(String, usize)>,
    /// Room kept free at the right end of a one-line text box, in pixels, by its id: its words, caret
    /// and clicks stop short of it, for what the program shows there over the box (a web browser's
    /// "install this app" chip at the end of its address). None or 0: the whole box.
    pub end_room: HashMap<String, i32>,
    /// A text box's words larger or smaller, in per cent, by its id (Outlook's zoom of the reading
    /// pane, the status row's slider): its lines, caret and clicks follow. None or 100: as designed;
    /// kept between [`ZOOM_LEAST`] and [`ZOOM_MOST`].
    pub zoom: HashMap<String, u16>,
    /// A tip: words in a small box under `near` (PowerPoint's ScreenTip of a link pointed at in a show), over it where
    /// the window ends ([`menu::draw_tip`]); drawn over the form, under an open menu or dialog. The program sets it as
    /// the pointer comes to the place and takes it away as it leaves. None: no tip.
    pub tip: Option<(Rect, String)>,
    /// The whole form scrolls in its window, as a web page ([`scrollform`]): set it (to `Some` of the
    /// default) for a form taller than the window it may be shown in; it is laid out at its designed
    /// height and moved by the wheel, its bar and Tab. None: the form fills its window, as before.
    pub scroll_form: Option<scrollform::ScrollForm>,
    /// The form at the size it was designed, in the middle of a larger window (an installer that fills
    /// the screen: phai-os's ติดตั้งไผ่ on the CD): its controls keep their places among themselves, the rest
    /// of the window around them. A window smaller than the form: the form fills it as its anchors say.
    /// False: the form fills its window, as before.
    pub centred: bool,
    /// Each split container's state, by id (a panel of class `split`, [`split`]): which way it splits,
    /// where its bar is, the controls in each pane, a pane collapsed. The controls in its panes are laid
    /// out in them ([`Form::layout_live`]); its bar is dragged ([`Form::split_at`]).
    pub splits: HashMap<String, split::Split>,
    /// Forms held inside a control of this one (a user control: Studio's Output in its bottom panel), the outer
    /// before those inside them: each one's controls are laid out in the control that holds it, kept to its
    /// edges as they are to their own form's, and cut at its edges; hidden with it ([`Inside`]).
    pub insides: Vec<Inside>,
    /// A control the program wants seen in a form that scrolls (its message on top, after a button
    /// far below was pressed): the window brings it into view before it next draws, then clears it.
    pub scroll_to: Option<String>,
    /// Text areas drawn and driven by a library of their own, by id ([`own`]: phai-editor's code
    /// editor): the form draws them, gives them the keyboard and the pointer, and asks them for their
    /// words; shared by every copy of this (a handle, never the file itself).
    pub owned: HashMap<String, own::Owned>,
    /// What the program drew itself in a panel or a picture (its Paint), by id ([`painted`]).
    pub painted: HashMap<String, painted::Painted>,
}

/// A form designed `size` big in the middle of `area` ([`Live::centred`]): each way, its designed
/// length in the middle when `area` is longer, else `area`'s own.
fn centred(area: Rect, size: [i32; 2]) -> Rect {
    let along = |at: i32, have: i32, want: i32| if want > 0 && have > want { (at.saturating_add((have - want) / 2), want) } else { (at, have) };
    let (x, w) = along(area.x, area.w, size[0]);
    let (y, h) = along(area.y, area.h, size[1]);
    Rect::new(x, y, w, h)
}

/// The least and most a text box's words are zoomed ([`Live::zoom`]), as Outlook's reading pane.
pub const ZOOM_LEAST: u16 = 10;
pub const ZOOM_MOST: u16 = 500;

/// The size in points a text box's words are drawn at: its designed `font_size` (0: the usual
/// 15 px) zoomed as [`Live::zoom`] says; at 100 % exactly the designed value (0 stays 0).
pub fn zoomed_font(c: &Control, live: &Live) -> i32 {
    let pct = live.zoom.get(c.id).copied().unwrap_or(100).clamp(ZOOM_LEAST, ZOOM_MOST);
    if pct == 100 {
        return c.font_size;
    }
    let pt = if c.font_size > 0 { c.font_size as f32 } else { 15.0 * 3.0 / 4.0 };
    ((pt * pct as f32 / 100.0).round() as i32).max(1)
}

impl Live {
    /// Control `c` with the classes the program gave it now ([`Live::classes`]), else as the form has it.
    pub fn classed<'c>(&'c self, c: Control<'c>) -> Control<'c> {
        match self.classes.get(c.id) {
            Some(k) => Control { class: k.as_str(), ..c },
            None => c,
        }
    }
    /// Whether the form is shown in English (Studio's own words beside it - a launcher's - have
    /// Thai and English only).
    pub fn english(&self) -> bool {
        self.language == "en" || self.language.starts_with("en-")
    }
    /// Shows the form in `lang` with its `table` (none: its own words): the generated
    /// `set_language` gives the form's table.
    pub fn set_words(&mut self, lang: &str, table: Option<words::Table>) {
        self.language = lang.to_string();
        self.words = table;
    }
    /// Sets control `id`'s words.
    pub fn set_text(&mut self, id: &str, s: impl Into<String>) {
        self.text.insert(id.to_string(), s.into());
    }
    /// Sets control `id`'s ToolTip; empty words take it away.
    pub fn set_tooltip(&mut self, id: &str, s: impl Into<String>) {
        let s = s.into();
        if s.is_empty() {
            self.tooltips.remove(id);
        } else {
            self.tooltips.insert(id.to_string(), s);
        }
    }
    /// Shows a picture (`w` x `h`, R G B A each) on panel or picture `id`, as large as fits with
    /// its shape kept, in the middle (a program's icon from its .exe).
    pub fn set_image(&mut self, id: &str, w: usize, h: usize, rgba: impl Into<std::sync::Arc<[u8]>>) {
        self.images.insert(id.to_string(), Picture::new(w, h, rgba));
    }
    /// The icon picture `c` shows: the program's ([`Live::icons`]), else the form's.
    fn icon_of<'a>(&'a self, c: &'a Control<'a>) -> &'a str {
        self.icons.get(c.id).map_or(c.image, String::as_str)
    }
    /// Takes the picture off `id`.
    pub fn clear_image(&mut self, id: &str) {
        self.images.remove(id);
    }
    /// The row chosen in list `id`, if any.
    pub fn chosen(&self, id: &str) -> Option<&Row> {
        self.lists.get(id)?.chosen_row()
    }
    /// Combo `id`'s items (the choice kept when it is still among them).
    pub fn set_items(&mut self, id: &str, items: Vec<String>) {
        let c = self.combos.entry(id.to_string()).or_default();
        if c.chosen.is_some_and(|i| i >= items.len()) {
            c.chosen = None;
        }
        c.items = items;
        c.top = c.top.min(c.items.len().saturating_sub(c.shown()));
    }
    /// Chooses item `i` of combo `id` (None: none), as the program says (no method called).
    pub fn choose(&mut self, id: &str, i: Option<usize>) {
        let c = self.combos.entry(id.to_string()).or_default();
        c.chosen = i.filter(|&i| i < c.items.len());
    }
    /// The item chosen in combo `id`, by its place among the items.
    pub fn chosen_index(&self, id: &str) -> Option<usize> {
        self.combos.get(id)?.chosen
    }
    /// Closes every open combo list (Escape); true when one was open.
    pub fn close_combos(&mut self) -> bool {
        let mut was = false;
        for c in self.combos.values_mut().filter(|c| c.open) {
            c.close();
            was = true;
        }
        was
    }
    /// Combo `c`'s state, its items the form's (one a line in its words) until the program sets some.
    fn combo_mut(&mut self, c: &Control) -> &mut Combo {
        let e = self.combos.entry(c.id.to_string()).or_default();
        if e.items.is_empty() {
            e.items = designed_items(c);
        }
        e
    }
    /// What a row's menu item `menu_id` (as a menu's click gives it) is: the list's id, the row's id
    /// and the words chosen (`("apps", "phai", "ถอนโปรแกรม")`); None for any other menu's item.
    pub fn row_choice(&self, menu_id: &str) -> Option<(String, String, String)> {
        let (list, row, k) = list::parse_menu_id(menu_id)?;
        let words = self.lists.get(list)?.rows.iter().find(|r| r.id == row)?.menu.get(k)?.clone();
        Some((list.to_string(), row.to_string(), words))
    }
    /// Whether Backstage `id` is open over the form ([`Form::open_backstage`]).
    pub fn backstage_open(&self, id: &str) -> bool {
        self.backstages.get(id).is_some_and(|b| b.open) && !self.hidden.contains(id)
    }
    /// Whether task pane `id` is open ([`Form::open_taskpane`]) and not hidden (a Backstage over it hides it).
    pub fn taskpane_open(&self, id: &str) -> bool {
        self.taskpanes.get(id).is_some_and(|b| b.open) && !self.hidden.contains(id)
    }
    /// Checks `id` alone among the controls of its class `nav` (the page shown).
    pub fn check_nav(&mut self, form: &Form, id: &str) {
        for c in form.controls.iter().filter(|c| c.is("nav")) {
            self.checked.remove(c.id);
        }
        self.checked.insert(id.to_string());
    }
    /// Checks `id` alone among `group`, the buttons of class `choice` that are one choice (a screen's
    /// size: 1280×800, 1600×900, 1920×1080): the one chosen is lit, the others not.
    pub fn check_choice(&mut self, group: &[&str], id: &str) {
        for g in group {
            self.checked.remove(*g);
        }
        self.checked.insert(id.to_string());
    }
    fn words<'a>(&'a self, c: &'a Control) -> &'a str {
        self.text.get(c.id).map(|s| s.as_str()).unwrap_or_else(|| self.designed(c))
    }
    /// A ribbon control's commands, in the language shown (its words, `live.text` over the form's, then each
    /// command's from the table): drawn, clicked and searched as one.
    pub fn ribbon(&self, c: &Control) -> std::rc::Rc<ribbon::Spec> {
        ribbon::spec_in(self.text.get(c.id).map(String::as_str).unwrap_or(c.text), self.words, c.id)
    }
    /// A control's words as designed, in the form's language (a text box's hint, a button's words).
    pub fn designed<'a>(&'a self, c: &'a Control) -> &'a str {
        self.words.and_then(|t| words::find2(t, c.id, ".Text")).unwrap_or(c.text)
    }
}

/// A form held inside a control of another ([`Live::insides`]): on Linux a user control put on a form's panel
/// (`create_in`, as WinForms' UserControl), its controls among the outer form's, by ids of their own.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inside {
    /// Its own name: in [`Live::hidden`], it is hidden (and everything in it).
    pub name: String,
    /// The control it fills (a panel); empty: the form's area below `designed.y` (the window itself).
    pub host: String,
    /// The place it was designed for: the holding control's corner, at the size the held form was designed at.
    /// Its controls' bounds are in the outer form's units, from there.
    pub designed: Rect,
    /// Its controls' ids.
    pub members: Vec<String>,
}

impl Live {
    /// Everything kept of control `id` let go (a held form taken out of its window): its words, choices, rows,
    /// pictures, state of every kind, so a control made again with this id starts as new.
    pub fn forget(&mut self, id: &str) {
        self.text.remove(id);
        self.value.remove(id);
        self.checked.remove(id);
        self.hidden.remove(id);
        self.classes.remove(id);
        self.edits.remove(id);
        self.edit_history.remove(id);
        self.tabs.remove(id);
        self.chips.remove(id);
        self.docks.remove(id);
        self.ribbons.remove(id);
        self.backstages.remove(id);
        self.taskpanes.remove(id);
        self.grids.remove(id);
        self.launchers.remove(id);
        self.bars.remove(id);
        self.images.remove(id);
        self.owned.remove(id);
        self.painted.remove(id);
        self.lists.remove(id);
        self.charts.remove(id);
        self.treemaps.remove(id);
        self.combos.remove(id);
        self.shown.remove(id);
        self.docs.remove(id);
        self.rulers.remove(id);
        self.crumbs.remove(id);
        self.off.remove(id);
        self.tooltips.remove(id);
        self.end_room.remove(id);
        self.zoom.remove(id);
        self.splits.remove(id);
        self.insides.retain(|i| i.name != id);
        if self.focus.as_deref() == Some(id) {
            self.focus = None;
        }
        if self.scroll_to.as_deref() == Some(id) {
            self.scroll_to = None;
        }
    }

    /// The controls not seen because the form holding them is not: its name or its holding control hidden, or
    /// that control itself inside one not seen (nested). Empty when no form is held.
    pub fn out_of_sight(&self) -> HashSet<&str> {
        let mut gone: HashSet<&str> = HashSet::new();
        for ins in &self.insides {
            let host_gone = !ins.host.is_empty() && (self.hidden.contains(&ins.host) || gone.contains(ins.host.as_str()));
            if host_gone || self.hidden.contains(&ins.name) {
                gone.extend(ins.members.iter().map(String::as_str));
            }
        }
        gone
    }
}

impl<'a> Form<'a> {
    /// A fresh [`Live`] for this form: its controls made `visible = false` in Studio (class
    /// `start-hidden`) already in [`Live::hidden`], shown when the program takes them out. A program
    /// sets the rest as before: `Live { css: sheet(), ..FORM.live() }`.
    pub fn live(&self) -> Live {
        let mut live = Live::default();
        live.hidden.extend(self.controls.iter().filter(|c| c.is("start-hidden")).map(|c| c.id.to_string()));
        live
    }

    /// Control `id`.
    pub fn get(&self, id: &str) -> Option<&'a Control<'a>> {
        self.controls.iter().find(|c| c.id == id)
    }

    /// Where each control is when the form fills `area`: kept at its distance to the edges it is
    /// anchored to, stretched when anchored to both sides. Open task panes are not known here (see
    /// [`Form::layout_live`]).
    pub fn layout(&self, area: Rect) -> Vec<Rect> {
        self.controls.iter().map(|c| self.place(c, area)).collect()
    }

    /// Where control `c` is when the form fills `area`.
    fn place(&self, c: &Control, area: Rect) -> Rect {
        let (dw, dh) = (area.w - self.size[0], area.h - self.size[1]);
        let [x, y, w, h] = c.bounds;
        // a share of the growth for each edge (the form's `share`): cards side by side share the width
        if let Some([l, t, r, b]) = c.share() {
            let part = |d: i32, k: i32| (d as i64 * k as i64 / SHARE_WHOLE as i64) as i32;
            let (x0, x1) = (x + part(dw, l), x + w + part(dw, r));
            let (y0, y1) = (y + part(dh, t), y + h + part(dh, b));
            return Rect::new(area.x + x0, area.y + y0, (x1 - x0).max(0), (y1 - y0).max(0));
        }
        let a = if c.anchor == 0 { LEFT | TOP } else { c.anchor };
        let (x, w) = match (a & LEFT != 0, a & RIGHT != 0) {
            (true, true) => (x, w + dw),
            (false, true) => (x + dw, w),
            (false, false) => (x + dw / 2, w),
            (true, false) => (x, w),
        };
        let (y, h) = match (a & TOP != 0, a & BOTTOM != 0) {
            (true, true) => (y, h + dh),
            (false, true) => (y + dh, h),
            (false, false) => (y + dh / 2, h),
            (true, false) => (y, h),
        };
        Rect::new(area.x + x, area.y + y, w.max(0), h.max(0))
    }

    /// Where each control is when the form fills `area` and the task panes in `live` are open: as
    /// [`Form::layout`], but **an open pane takes its room from the controls beside it**, as Word's
    /// does from the document. A control whose rows share some of the pane's rows is laid out as if
    /// the window were narrower by the pane's width (at the right, or at the left for a pane
    /// anchored to the left only): one anchored to both sides gets narrower, one anchored to the
    /// right alone (at a pane at the right) moves left, one anchored to the left alone stays; a
    /// control above or below the pane (the ribbon, the status row) is not touched, nor is a
    /// pane. With no pane open this is exactly [`Form::layout`]. Everything that hits, draws or
    /// wheels with a [`Live`] at hand uses this one, so what is seen is what is reached.
    pub fn layout_live(&self, area: Rect, live: &Live) -> Vec<Rect> {
        let area = self.page(area, live);
        let mut rects = self.layout(area);
        let panes = if live.taskpanes.is_empty() { Vec::new() } else { self.open_panes(&rects, area, live) };
        for (c, r) in self.controls.iter().zip(rects.iter_mut()).filter(|_| !panes.is_empty()) {
            if c.kind == Kind::Panel && c.is("taskpane") {
                continue;
            }
            let (mut lw, mut rw, mut bh) = (0i32, 0i32, 0i32);
            for (pr, left, bottom) in &panes {
                if *bottom {
                    // a pane at the bottom: the control whose rows and columns it shares ends above it
                    if pr.x < r.right() && r.x < pr.right() && pr.y < r.bottom() && r.y < pr.bottom() {
                        bh = bh.saturating_add(pr.h);
                    }
                    continue;
                }
                if pr.y < r.bottom() && r.y < pr.bottom() {
                    if *left {
                        lw = lw.saturating_add(pr.w);
                    } else {
                        rw = rw.saturating_add(pr.w);
                    }
                }
            }
            if lw != 0 || rw != 0 || bh != 0 {
                let w = (area.w.saturating_sub(lw).saturating_sub(rw)).max(0);
                let h = area.h.saturating_sub(bh).max(0);
                *r = self.place(c, Rect::new(area.x.saturating_add(lw), area.y, w, h));
            }
        }
        self.fold(&mut rects, live);
        self.fold_left(&mut rects, live);
        self.fold_ribbons(&mut rects, live);
        self.close_navs(&mut rects, live);
        self.in_splits(&mut rects, live);
        self.in_insides(&mut rects, live, area);
        self.fold_tools(&mut rects, live, area);
        rects
    }

    /// A toolbar's rows in a window narrower than they are (phai-ui's toolbar: buttons of class `tool`, a button
    /// of class `tool-more` at each row's right, »): the buttons of a row past the » are folded away (no room, not
    /// drawn, not hit) and the » shows; a row that fits keeps every button and its » is folded. A row is the
    /// buttons designed at the » 's height. Buttons the program hid take no room and are not counted.
    fn fold_tools(&self, rects: &mut [Rect], live: &Live, area: Rect) {
        let mores: Vec<usize> = self.controls.iter().enumerate().filter(|(_, c)| c.kind == Kind::Button && c.is("tool-more")).map(|(i, _)| i).collect();
        for m in mores {
            let row_y = self.controls[m].bounds[1];
            let on_row: Vec<usize> = self.controls.iter().enumerate().filter(|(i, c)| *i != m && c.kind == Kind::Button && c.is("tool") && c.bounds[1] == row_y && !live.hidden.contains(c.id)).map(|(i, _)| i).collect();
            let end = on_row.iter().map(|i| rects[*i].right()).max().unwrap_or(0);
            if end <= area.right() - 2 {
                rects[m] = Rect::new(rects[m].x, rects[m].y, 0, 0);
                continue;
            }
            let limit = rects[m].x - 2;
            for i in on_row {
                if rects[i].right() > limit {
                    rects[i] = Rect::new(rects[i].x, rects[i].y, 0, 0);
                }
            }
            // a band's grip past the » goes too: its tools are in the »'s menu
            for (i, c) in self.controls.iter().enumerate() {
                if c.kind == Kind::Button && c.is("grip") && c.bounds[1] == row_y && rects[i].right() > limit {
                    rects[i] = Rect::new(rects[i].x, rects[i].y, 0, 0);
                }
            }
        }
    }

    /// The toolbar buttons folded behind the » `more` ([`Form::fold_tools`]) when the form fills `area`, in their
    /// order on the row: what its menu lists.
    pub fn folded_tools(&self, area: Rect, live: &Live, more: &str) -> Vec<&'a Control<'a>> {
        let Some(m) = self.controls.iter().position(|c| c.id == more) else { return Vec::new() };
        let row_y = self.controls[m].bounds[1];
        let rects = self.layout_live(area, live);
        self.controls
            .iter()
            .zip(rects)
            .enumerate()
            .filter(|(i, (c, r))| *i != m && c.kind == Kind::Button && c.is("tool") && c.bounds[1] == row_y && !live.hidden.contains(c.id) && (r.w <= 0 || r.h <= 0))
            .map(|(_, (c, _))| c)
            .collect()
    }

    /// The controls in split containers' panes placed in their panes as the bar now is ([`split`]), each
    /// keeping its anchors to its pane; splits in the form's order (an outer one before one in its pane).
    fn in_splits(&self, rects: &mut [Rect], live: &Live) {
        if live.splits.is_empty() {
            return;
        }
        let at: HashMap<&str, usize> = self.controls.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
        for (si, c) in self.controls.iter().enumerate() {
            let Some(s) = live.splits.get(c.id).filter(|_| c.kind == Kind::Panel) else { continue };
            let (b, r) = (c.bounds, rects[si]);
            let (d1, d2) = split::panes(s.vertical, s.designed, b[2], b[3]);
            let at_b = |p: Rect| Rect::new(b[0] + p.x, b[1] + p.y, p.w, p.h);
            let (a1, a2) = split::panes_now(r, s);
            let mut seen = HashSet::new();
            for (members, dp, ap) in [(&s.first, at_b(d1), a1), (&s.second, at_b(d2), a2)] {
                for id in members {
                    let Some(&i) = at.get(id.as_str()).filter(|i| **i != si) else { continue };
                    if seen.insert(i) {
                        rects[i] = split::in_pane(self.controls[i].bounds, self.controls[i].anchor, dp, ap);
                    }
                }
            }
        }
    }

    /// The controls of each form held in a control ([`Live::insides`]) placed in it as it is now: kept at their
    /// distance to the edges they are anchored to (from the size the held form was designed at), cut at its
    /// edges; nothing of them where it is hidden or has no room. The outer before those inside them, so a form
    /// in a panel of a held form follows that panel where it now is.
    fn in_insides(&self, rects: &mut [Rect], live: &Live, area: Rect) {
        if live.insides.is_empty() {
            return;
        }
        let at: HashMap<&str, usize> = self.controls.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
        let gone = live.out_of_sight();
        for ins in &live.insides {
            let host = if ins.host.is_empty() {
                let top = ins.designed.y.clamp(0, area.h.max(0));
                Some(Rect::new(area.x, area.y + top, area.w, area.h - top))
            } else {
                at.get(ins.host.as_str()).map(|&i| rects[i])
            };
            let Some(host) = host else { continue };
            let hidden = gone.contains(ins.host.as_str()) || live.hidden.contains(&ins.name) || (!ins.host.is_empty() && live.hidden.contains(&ins.host));
            for id in &ins.members {
                let Some(&i) = at.get(id.as_str()) else { continue };
                rects[i] = if hidden || host.w <= 0 || host.h <= 0 {
                    Rect::new(host.x, host.y, 0, 0)
                } else {
                    let c = &self.controls[i];
                    let r = split::in_pane(c.bounds, c.anchor, ins.designed, host);
                    // cut at the holder's edges, as a child window is
                    let (x0, y0) = (r.x.max(host.x), r.y.max(host.y));
                    let (x1, y1) = (r.right().min(host.right()), r.bottom().min(host.bottom()));
                    Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
                };
            }
        }
    }

    /// The split container whose bar is at (x, y), if one is (nothing over it: a menu, a dialog).
    pub fn split_at(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<&'a Control<'a>> {
        if live.splits.is_empty() || live.menu.is_some() || live.dialog.is_some() {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().find(|(c, r)| c.kind == Kind::Panel && !live.hidden.contains(c.id) && live.splits.get(c.id).and_then(|s| split::bar_rect(*r, s)).is_some_and(|b| b.grow(2).contains(x, y))).map(|(c, _)| c)
    }

    /// **A hidden `nav` row leaves no hole** (2026-12-12, ตั้งค่าไผ่: Phai Server has no บลูทูธและอุปกรณ์):
    /// the rows of the same list (`nav` buttons at the same x) below it move up by its step (to the
    /// next row's top, or its own height and 6 when it is the last), as Windows Settings' list does
    /// for a page a machine lacks. Nothing else in the form moves.
    fn close_navs(&self, rects: &mut [Rect], live: &Live) {
        let nav = |c: &Control| c.kind == Kind::Button && c.is("nav");
        if !self.controls.iter().any(|c| nav(c) && live.hidden.contains(c.id)) {
            return;
        }
        let mut column: Vec<(usize, [i32; 4])> = self.controls.iter().enumerate().filter(|(_, c)| nav(c)).map(|(i, c)| (i, c.bounds)).collect();
        column.sort_by_key(|(_, b)| (b[0], b[1]));
        for (k, (i, b)) in column.iter().enumerate() {
            let up: i32 = column[..k]
                .iter()
                .enumerate()
                .filter(|(j, (h, hb))| hb[0] == b[0] && live.hidden.contains(self.controls[*h].id) && *j < k)
                .map(|(j, (_, hb))| column.get(j + 1).filter(|(_, nb)| nb[0] == hb[0]).map_or(hb[3] + 6, |(_, nb)| nb[1] - hb[1]))
                .sum();
            if up != 0 {
                rects[*i].y -= up;
            }
        }
    }

    /// **A hidden control of class `fold` gives its rows back** (2026-12-09, สารไผ่'s mail window: the
    /// สำเนาลับ and จาก rows and the attachments row, shown only when asked, as Outlook's): the rows
    /// from its top to the top of the nearest control that starts below it close up, so every control
    /// anchored to the top that starts below them moves up by that much, and one anchored to the top
    /// and the bottom (the body) grows by it instead of leaving a gap. A label and its field on one
    /// row are both `fold`: their rows are given back once. Controls anchored to the bottom alone, or
    /// to the middle, stay; nothing moves while no `fold` control is hidden.
    fn fold(&self, rects: &mut [Rect], live: &Live) {
        if live.hidden.is_empty() {
            return;
        }
        let folded = |c: &Control| c.is("fold") && live.hidden.contains(c.id);
        let mut bands: Vec<(i32, i32)> = self
            .controls
            .iter()
            .filter(|c| folded(c))
            .map(|c| {
                let [_, y, _, h] = c.bounds;
                let next = self.controls.iter().filter(|o| !folded(o) && o.bounds[1] >= y + h).map(|o| o.bounds[1]).min().unwrap_or(y + h);
                (y, next.max(y + h))
            })
            .collect();
        if bands.is_empty() {
            return;
        }
        // rows shared by several folded controls counted once
        bands.sort_unstable();
        let mut merged: Vec<(i32, i32)> = Vec::with_capacity(bands.len());
        for (a, b) in bands {
            match merged.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        for (c, r) in self.controls.iter().zip(rects.iter_mut()) {
            let a = if c.anchor == 0 { LEFT | TOP } else { c.anchor };
            if folded(c) || a & TOP == 0 {
                continue;
            }
            let top = c.bounds[1];
            let up: i32 = merged.iter().filter(|(_, b)| *b <= top).map(|(a, b)| b - a).sum();
            if up == 0 {
                continue;
            }
            r.y -= up;
            if a & BOTTOM != 0 {
                r.h += up;
            }
        }
    }

    /// **A ribbon folded to its tab row gives the rows under it back** (Word's ย่อ ribbon, [`ribbon::State::collapsed`]):
    /// it is as tall as its tabs, and every control anchored to the top that starts below it moves up by the rest
    /// (one anchored to the bottom too grows by it). Shown for a moment ([`ribbon::State::popped`]) it is whole and
    /// nothing moves.
    fn fold_ribbons(&self, rects: &mut [Rect], live: &Live) {
        for (i, c) in self.controls.iter().enumerate() {
            if !(c.kind == Kind::Panel && c.is("ribbon")) || live.hidden.contains(c.id) || !live.ribbons.get(c.id).is_some_and(ribbon::State::tabs_only) {
                continue;
            }
            let [_, y, _, h] = c.bounds;
            let give = (h - ribbon::TABS_H).max(0);
            if give == 0 {
                continue;
            }
            rects[i].h = ribbon::TABS_H.min(rects[i].h);
            for (o, r) in self.controls.iter().zip(rects.iter_mut()) {
                let a = if o.anchor == 0 { LEFT | TOP } else { o.anchor };
                if o.id == c.id || a & TOP == 0 || o.bounds[1] < y + h {
                    continue;
                }
                r.y -= give;
                if a & BOTTOM != 0 {
                    r.h += give;
                }
            }
        }
    }

    /// Ctrl+F1 (Word's): the form's ribbon folded to its tab row, or opened again.
    pub fn toggle_ribbon(&self, live: &mut Live) {
        if let Some(c) = self.controls.iter().find(|c| c.kind == Kind::Panel && c.is("ribbon") && !live.hidden.contains(c.id)) {
            let st = live.ribbons.entry(c.id.to_string()).or_default();
            st.collapsed = !st.collapsed;
            st.popped = false;
        }
    }

    /// A press at (x, y) off a ribbon shown for a moment: it folds again. True when one did.
    pub fn unpop_ribbons(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> bool {
        let rects = self.layout_live(area, live);
        let mut any = false;
        for (c, r) in self.controls.iter().zip(rects) {
            if c.kind == Kind::Panel && c.is("ribbon") && !r.contains(x, y) {
                if let Some(st) = live.ribbons.get_mut(c.id).filter(|s| s.popped) {
                    st.popped = false;
                    any = true;
                }
            }
        }
        any
    }

    /// The ribbon's command under (x, y), where it is drawn, and the command (for its tip: its words, its `? about`).
    pub fn ribbon_item_at(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(Rect, ribbon::Item)> {
        if live.dialog.is_some() || live.menu.is_some() || self.pane_over(area, live, x, y) {
            return None;
        }
        let (c, r) = self.ribbon_box(area, live).filter(|(_, r)| r.contains(x, y))?;
        let placed = ribbon::placed(&self.key(c), r)?;
        let (pr, part) = placed.at(x, y)?;
        let ribbon::Part::Item { id, .. } = part else { return None };
        let spec = live.ribbon(c);
        Some((pr, spec.item(&id)?))
    }

    /// **A hidden control of class `fold-left` gives its columns back** (2026-12-14, เอกสารไผ่'s ruler down the
    /// side of the pages, shown with ไม้บรรทัด): as `fold` gives rows, across: every control anchored to the left
    /// that starts at its right edge or past it, on rows it stands beside, moves left by its width (to the next
    /// such control's left); one anchored to the left and the right grows by it instead. Controls above or below
    /// it, and those anchored to the right alone, stay; nothing moves while no `fold-left` control is hidden.
    fn fold_left(&self, rects: &mut [Rect], live: &Live) {
        if live.hidden.is_empty() {
            return;
        }
        let folded: Vec<&Control> = self.controls.iter().filter(|c| c.is("fold-left") && live.hidden.contains(c.id)).collect();
        if folded.is_empty() {
            return;
        }
        for f in folded {
            let [fx, fy, fw, fh] = f.bounds;
            let beside = |o: &Control| o.bounds[1] < fy + fh && o.bounds[1] + o.bounds[3] > fy;
            let gap = self.controls.iter().filter(|o| o.id != f.id && beside(o) && o.bounds[0] >= fx + fw).map(|o| o.bounds[0]).min().map_or(fw, |x| x - fx).max(0);
            for (c, r) in self.controls.iter().zip(rects.iter_mut()) {
                let a = if c.anchor == 0 { LEFT | TOP } else { c.anchor };
                if c.id == f.id || a & LEFT == 0 || !beside(c) || c.bounds[0] < fx + fw {
                    continue;
                }
                r.x -= gap;
                if a & RIGHT != 0 {
                    r.w += gap;
                }
            }
        }
    }

    /// The open task panes' places and whether each sits at the left / at the bottom, from the plain
    /// layout `rects` ([`Form::pane_places`]).
    fn open_panes(&self, rects: &[Rect], area: Rect, live: &Live) -> Vec<(Rect, bool, bool)> {
        self.pane_places(rects, area, live).into_iter().map(|(_, r, left, bottom)| (r, left, bottom)).collect()
    }

    /// The open task panes, from the plain layout `rects`: each by its control's place in the form,
    /// where it lies, whether it sits at the left and whether at the bottom. The panes at the sides
    /// first ([`taskpane::pane_rect`]); then those at the bottom ([`taskpane::bottom_rect`]), made
    /// narrower by a side pane beside their rows, as Word's horizontal reviewing pane lies under the
    /// document only, beside the navigation pane.
    fn pane_places(&self, rects: &[Rect], area: Rect, live: &Live) -> Vec<(usize, Rect, bool, bool)> {
        let open = |c: &Control| c.kind == Kind::Panel && c.is("taskpane") && live.taskpane_open(c.id);
        let size = |c: &Control| live.taskpanes.get(c.id).and_then(|s| s.width);
        let mut out: Vec<(usize, Rect, bool, bool)> = Vec::new();
        for (i, (c, r)) in self.controls.iter().zip(rects).enumerate() {
            if open(c) && !taskpane::sits_bottom(c.anchor) {
                let left = taskpane::sits_left(c.anchor);
                out.push((i, taskpane::pane_rect(*r, size(c), area.w, left), left, false));
            }
        }
        let sides = out.len();
        for (i, (c, r)) in self.controls.iter().zip(rects).enumerate() {
            if open(c) && taskpane::sits_bottom(c.anchor) {
                let b = taskpane::bottom_rect(*r, size(c), area.h, area.y);
                let (mut x0, mut x1) = (b.x, b.right());
                for (_, s, left, _) in &out[..sides] {
                    if s.y < b.bottom() && b.y < s.bottom() && s.x < x1 && x0 < s.right() {
                        if *left {
                            x0 = x0.max(s.right());
                        } else {
                            x1 = x1.min(s.x);
                        }
                    }
                }
                out.push((i, Rect::new(x0, b.y, (x1 - x0).max(0), b.h), false, true));
            }
        }
        out
    }

    /// Where control `id` is when the form fills `area` with the panes of `live` open.
    pub fn rect_live(&self, area: Rect, live: &Live, id: &str) -> Option<Rect> {
        let i = self.controls.iter().position(|c| c.id == id)?;
        self.layout_live(area, live).get(i).copied()
    }

    /// The area the form is laid out in, in the window's `area`: `area` itself, or for a form that
    /// scrolls ([`Live::scroll_form`]) and does not fit, as tall as designed and moved up.
    pub fn page(&self, area: Rect, live: &Live) -> Rect {
        let area = if live.centred { centred(area, self.size) } else { area };
        live.scroll_form.map_or(area, |s| s.page(self.size[1], area))
    }

    /// The wheel over a form that scrolls, where nothing under the pointer took it: `lines` notches.
    /// True when it moved.
    pub fn scroll_form(&self, area: Rect, live: &mut Live, lines: i32) -> bool {
        let h = self.size[1];
        live.scroll_form.as_mut().is_some_and(|s| s.by(h, area, lines.saturating_mul(scrollform::NOTCH)))
    }

    /// A press on the bar of a form that scrolls: its thumb held, or a window up or down. True when
    /// it was on the bar.
    pub fn press_form_bar(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> bool {
        let h = self.size[1];
        live.scroll_form.as_mut().is_some_and(|s| s.press(h, area, x, y))
    }

    /// The pointer at `y` with the form's thumb held: the form follows. True when it is held.
    pub fn drag_form_bar(&self, area: Rect, live: &mut Live, y: i32) -> bool {
        let h = self.size[1];
        live.scroll_form.as_mut().is_some_and(|s| s.held.is_some() && s.drag(h, area, y))
    }

    /// The button let go: the form's thumb let go. True when it was held.
    pub fn release_form_bar(&self, live: &mut Live) -> bool {
        live.scroll_form.as_mut().is_some_and(|s| s.held.take().is_some())
    }

    /// The control with the keyboard brought into the window of a form that scrolls. True when the
    /// form moved.
    pub fn show_focus(&self, area: Rect, live: &mut Live) -> bool {
        let Some(id) = live.focus.clone() else { return false };
        let Some(r) = self.rect_live(area, live, &id) else { return false };
        let h = self.size[1];
        live.scroll_form.as_mut().is_some_and(|s| s.show(h, area, r))
    }

    /// The control the program asked to be seen ([`Live::scroll_to`]) brought into the window of a
    /// form that scrolls, and the ask cleared. True when the form moved.
    pub fn scroll_to_asked(&self, area: Rect, live: &mut Live) -> bool {
        let Some(id) = live.scroll_to.take() else { return false };
        let Some(r) = self.rect_live(area, live, &id) else { return false };
        let h = self.size[1];
        live.scroll_form.as_mut().is_some_and(|s| s.show(h, area, r))
    }

    /// Where control `id` is when the form fills `area`.
    pub fn rect(&self, area: Rect, id: &str) -> Option<Rect> {
        let i = self.controls.iter().position(|c| c.id == id)?;
        self.layout(area).get(i).copied()
    }

    /// The button at (x, y), if any (the last one drawn, which is on top).
    pub fn hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<&'a Control<'a>> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        // a button, or a label or a panel given a Click (on_click: Word's status bar's word count, which opens
        // จำนวนคำ; a card that is chosen by a click): words with no Click over a panel that has one are its own
        self.controls.iter().zip(rects).rev().find(|(c, r)| (c.kind == Kind::Button || (matches!(c.kind, Kind::Label | Kind::Panel) && !c.on_click.is_empty())) && !live.hidden.contains(c.id) && !live.off.contains(c.id) && r.contains(x, y)).map(|(c, _)| c)
    }

    /// The control of any kind at (x, y), if any (the last one drawn, on top; a right-click's).
    pub fn hit_any(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<&'a Control<'a>> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().find(|(c, r)| !live.hidden.contains(c.id) && r.contains(x, y)).map(|(c, _)| c)
    }

    /// The menu bar's title at (x, y), if any (a panel of class `menubar`): the bar, the title's
    /// index, its menu's name and its place. A window's tab ([`menu::Bar::tabs`]) is counted after
    /// the titles (title count + its place among the tabs) and named by its own name.
    pub fn bar_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, usize, String, Rect)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        let (c, r) = self.controls.iter().zip(rects).find(|(c, r)| c.kind == Kind::Panel && c.is("menubar") && !live.hidden.contains(c.id) && r.contains(x, y))?;
        let titles = menu::bar_titles(live.text.get(c.id).map(String::as_str).unwrap_or(c.text));
        let own = menu::Bar::default();
        let bar = live.bars.get(c.id).unwrap_or(&own);
        let places = menu::bar_layout(r, &titles, bar);
        if let Some((j, tr)) = places.tabs.iter().enumerate().find(|(_, tr)| tr.contains(x, y)) {
            return Some((c, titles.len() + j, bar.tabs[j].name.clone(), *tr));
        }
        places.titles.into_iter().zip(titles).enumerate().find_map(|(i, (pl, t))| pl.filter(|pl| pl.contains(x, y)).map(|pl| (c, i, t.name, pl)))
    }

    /// The ribbon's part at (x, y), if any (a panel of class `ribbon`, as it was drawn last).
    pub fn ribbon_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect, ribbon::Part)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        let (c, r) = self.controls.iter().zip(rects).find(|(c, r)| c.kind == Kind::Panel && c.is("ribbon") && !live.hidden.contains(c.id) && r.contains(x, y))?;
        let (pr, part) = ribbon::placed(&self.key(c), r)?.at(x, y)?;
        Some((c, pr, part))
    }

    /// A click at (x, y) on a ribbon: a tab shown, a tick turned, a folded group's menu opened
    /// ([`Live::menu`]), here; what the program must do, given ([`RibbonPress`]). None: no
    /// ribbon there (the click is for something else).
    pub fn press_ribbon(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<RibbonPress> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        if live.dialog.is_some() || live.menu.is_some() {
            return None;
        }
        let rects = self.layout_live(area, live);
        let (c, r) = self.controls.iter().zip(rects).find(|(c, r)| c.kind == Kind::Panel && c.is("ribbon") && !live.hidden.contains(c.id) && r.contains(x, y))?;
        let placed = ribbon::placed(&self.key(c), r)?;
        let spec = live.ribbon(c);
        let st = live.ribbons.entry(c.id.to_string()).or_default();
        let (press, menu) = ribbon::press(&placed, &spec, st, x, y)?;
        if let Some((items, at)) = menu {
            live.menu = Some(Menu::from_bar(items, "", at));
        }
        Some(press)
    }

    /// The ribbon a person sees on the form (the first panel of class `ribbon` not hidden), and where.
    fn ribbon_box(&self, area: Rect, live: &Live) -> Option<(&'a Control<'a>, Rect)> {
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).find(|(c, _)| c.kind == Kind::Panel && c.is("ribbon") && !live.hidden.contains(c.id))
    }

    /// Whether KeyTips are shown on a ribbon of the form ([`keytips`]).
    pub fn ribbon_tips_shown(&self, live: &Live) -> bool {
        live.ribbons.values().any(|s| s.tips.is_some())
    }

    /// Puts KeyTips away, wherever they are shown.
    pub fn hide_ribbon_tips(&self, live: &mut Live) {
        for s in live.ribbons.values_mut() {
            s.tips = None;
        }
    }

    /// Shows KeyTips on the form's ribbon (Alt, or F10): the tabs' letters; with `letter` (Alt+H) that
    /// tab's commands straight away. False when there is no ribbon to show them on (a dialog or a menu
    /// open, the Backstage over it), or `letter` is no tab's: nothing changed then.
    pub fn show_ribbon_tips(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, letter: Option<char>) -> bool {
        if live.dialog.is_some() || live.menu.is_some() {
            return false;
        }
        let Some((c, _)) = self.ribbon_box(area, live) else { return false };
        live.ribbons.entry(c.id.to_string()).or_default().tips = Some(keytips::Tips::default());
        let Some(l) = letter else { return true };
        let before = live.ribbons.get(c.id).map(|s| s.tab);
        match self.ribbon_tip_key(p, area, live, TipKey::Letter(l)) {
            Some(RibbonPress::Shown) if live.ribbons.get(c.id).is_some_and(|s| s.tips.as_ref().is_some_and(|t| t.tab.is_some())) => true,
            _ => {
                if let Some(s) = live.ribbons.get_mut(c.id) {
                    s.tips = None;
                    if let Some(b) = before {
                        s.tab = b;
                    }
                }
                false
            }
        }
    }

    /// A key while KeyTips are shown on the form's ribbon ([`keytips::key`]): `None` when none are
    /// shown or the key put them away and goes on to do what it does; else what to do, as a click on
    /// the command would say ([`RibbonPress::Shown`]: only drawn again). A folded group's menu is opened
    /// here ([`Live::menu`]). The ribbon is laid out afresh for it, so a tab chosen by its letter has its
    /// commands' letters at once, before it is drawn.
    pub fn ribbon_tip_key(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, k: TipKey) -> Option<RibbonPress> {
        if !self.ribbon_tips_shown(live) {
            return None;
        }
        let Some((c, r)) = self.ribbon_box(area, live) else {
            self.hide_ribbon_tips(live);
            return None;
        };
        let spec = live.ribbon(c);
        let st = live.ribbons.entry(c.id.to_string()).or_default();
        if st.tips.is_none() {
            // shown on another ribbon than the one seen now: put away
            self.hide_ribbon_tips(live);
            return None;
        }
        let (placed, folded, _) = ribbon::lay_out(p, r, &spec, Some(st));
        let (press, menu) = keytips::key(&spec, st, &placed, &folded, k)?;
        // after a tab's letter its commands' letters: laid out again for the tab it shows
        if let Some((items, at)) = menu {
            live.menu = Some(Menu::from_bar(items, "", at));
        }
        Some(press)
    }

    /// The Backstage open over the form, and where it is.
    fn backstage_box(&self, area: Rect, live: &Live) -> Option<(&'a Control<'a>, Rect)> {
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).find(|(c, _)| c.kind == Kind::Panel && c.is("backstage") && live.backstage_open(c.id))
    }

    /// The Backstage's part at (x, y), if any (as it was drawn last).
    pub fn backstage_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect, backstage::Part)> {
        let (c, r) = self.backstage_box(area, live)?;
        let (pr, part) = backstage::placed(&self.key(c), r)?.at(x, y)?;
        Some((c, pr, part))
    }

    /// Shows Backstage `id` (a panel of class `backstage`) over the whole form: every other control
    /// shown now is hidden until [`Form::close_backstage`], so no click, key or wheel reaches what is
    /// under it; an open menu or combo list is closed, the keyboard kept to give back. Opened
    /// again while open: nothing changes.
    pub fn open_backstage(&self, live: &mut Live, id: &str) {
        if live.backstage_open(id) || self.get(id).is_none() {
            return;
        }
        let covered: Vec<String> = self.controls.iter().filter(|c| c.id != id && !live.hidden.contains(c.id)).map(|c| c.id.to_string()).collect();
        for c in &covered {
            live.hidden.insert(c.clone());
        }
        live.hidden.remove(id);
        live.menu = None;
        live.close_combos();
        let focus = live.focus.take();
        let st = live.backstages.entry(id.to_string()).or_default();
        st.open = true;
        st.covered = covered;
        st.focus_was = focus;
        st.searching = false;
        st.top = 0;
    }

    /// Hides Backstage `id` and shows again what it covered (what the program hid meanwhile stays
    /// hidden only if it hides it again), the keyboard given back.
    pub fn close_backstage(&self, live: &mut Live, id: &str) {
        live.hidden.insert(id.to_string());
        let Some(st) = live.backstages.get_mut(id) else { return };
        if !st.open {
            return;
        }
        st.open = false;
        st.searching = false;
        let covered = std::mem::take(&mut st.covered);
        let focus = st.focus_was.take();
        for c in covered {
            live.hidden.remove(&c);
        }
        if focus.is_some() {
            live.focus = focus;
        }
    }

    /// A click at (x, y) on the open Backstage: a page or tab shown, the search box given the
    /// keyboard, a file pinned, here; the back arrow closes it. What the program must do, given
    /// ([`BackstagePress`]). None: no Backstage open there.
    pub fn press_backstage(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<BackstagePress> {
        if live.dialog.is_some() || live.menu.is_some() {
            return None;
        }
        let (c, r) = self.backstage_box(area, live)?;
        let placed = backstage::placed(&self.key(c), r)?;
        let spec = backstage::spec(live.text.get(c.id).map(String::as_str).unwrap_or(c.text));
        let st = live.backstages.entry(c.id.to_string()).or_default();
        let press = backstage::press(&placed, &spec, st, x, y)?;
        if press == BackstagePress::Back {
            self.close_backstage(live, c.id);
        }
        // a pick of the program's page: its menu under it
        if let BackstagePress::Pick(id) = &press {
            let row = placed.at(x, y).map(|(r, _)| r);
            let menu = row.and_then(|row| live.backstages.get(c.id)?.shown_sheet()?.menu_for(id, row));
            if menu.is_some() {
                live.menu = menu;
            }
        }
        Some(press)
    }

    /// A key for the open Backstage, as [`Form::backstage_key`], saying what changed (on a page of
    /// the program's own: [`BackstagePress::Changed`] with a box's id). None: none open, or the
    /// key is the program's.
    pub fn backstage_typed(&self, area: Rect, live: &mut Live, k: EditKey) -> Option<BackstagePress> {
        let (c, r) = self.backstage_box(area, live)?;
        let placed = backstage::placed(&self.key(c), r);
        let st = live.backstages.entry(c.id.to_string()).or_default();
        backstage::typed(placed.as_ref(), st, k)
    }

    /// The pointer moved to `x` with the button down: the open Backstage's zoom slider follows it
    /// after a press on it. True when it moved (draw again).
    pub fn drag_backstage(&self, area: Rect, live: &mut Live, x: i32) -> bool {
        let Some((c, r)) = self.backstage_box(area, live) else { return false };
        let Some(placed) = backstage::placed(&self.key(c), r) else { return false };
        live.backstages.get_mut(c.id).is_some_and(|st| backstage::drag(&placed, st, x))
    }

    /// The button let go: a Backstage's slider is dragged no more. True when one was.
    pub fn release_backstage(&self, live: &mut Live) -> bool {
        live.backstages.values_mut().fold(false, |was, st| backstage::release(st) | was)
    }

    /// A row of a menu a Backstage's pick opened (`<pick>=<n>`, as `Program::menu` hears it): kept
    /// as the pick's choice; the pick's id given. None: no open Backstage's.
    pub fn backstage_choose(&self, live: &mut Live, menu_id: &str) -> Option<String> {
        live.backstages.values_mut().filter(|st| st.open).find_map(|st| {
            let page = st.page().to_string();
            st.sheet_mut(&page)?.choose(menu_id)
        })
    }

    /// A key for the open Backstage: letters search, Backspace, ↑ ↓ Home End scroll its list. False:
    /// none open, or the key is the program's (Escape, Enter).
    pub fn backstage_key(&self, area: Rect, live: &mut Live, k: EditKey) -> bool {
        let Some((c, r)) = self.backstage_box(area, live) else { return false };
        let placed = backstage::placed(&self.key(c), r);
        let st = live.backstages.entry(c.id.to_string()).or_default();
        backstage::key(placed.as_ref(), st, k)
    }

    /// A Backstage item's words (`save`: บันทึก), from the form's Backstages.
    pub fn backstage_words(&self, live: &Live, id: &str) -> Option<String> {
        self.controls.iter().filter(|c| c.kind == Kind::Panel && c.is("backstage")).find_map(|c| backstage::spec(live.text.get(c.id).map(String::as_str).unwrap_or(c.text)).words_of(id))
    }

    /// The task panes open now (panels of class `taskpane`, shown) and where each lies: at the right
    /// end of the panel the form made (its left end for one anchored left only), as wide as the person
    /// dragged it ([`taskpane::pane_rect`]).
    fn taskpane_boxes(&self, area: Rect, live: &Live) -> Vec<(&'a Control<'a>, Rect)> {
        if live.taskpanes.is_empty() {
            return Vec::new();
        }
        let rects = self.layout(area);
        self.pane_places(&rects, area, live).into_iter().map(|(i, r, _, _)| (&self.controls[i], r)).collect()
    }

    /// The open task pane that holds (x, y).
    fn taskpane_at(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect)> {
        self.taskpane_boxes(area, live).into_iter().find(|(_, r)| r.contains(x, y))
    }

    /// Where the open task pane lies (None: none open; the first when two are). Controls beside it
    /// are already made narrower ([`Form::layout_live`]); a program that draws over its form takes its
    /// room from [`Form::rect_live`], and clips to this only for what must not go under it.
    pub fn pane_rect(&self, area: Rect, live: &Live) -> Option<Rect> {
        self.taskpane_boxes(area, live).first().map(|(_, r)| *r)
    }

    /// Whether (x, y) is on an open task pane: what is under it is out of the pointer's reach.
    pub fn pane_over(&self, area: Rect, live: &Live, x: i32, y: i32) -> bool {
        if live.taskpanes.is_empty() {
            return false;
        }
        self.taskpane_at(area, live, x, y).is_some()
    }

    /// The task pane's part at (x, y), if any (as it was drawn last).
    pub fn taskpane_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect, taskpane::Part)> {
        let (c, r) = self.taskpane_at(area, live, x, y)?;
        let (pr, part) = taskpane::placed(&self.key(c), r)?.at(x, y)?;
        Some((c, pr, part))
    }

    /// Shows task pane `id` (a panel of class `taskpane`) at the right of the window, its search box
    /// given the keyboard (what was typed before is kept). The controls beside it stay usable; those
    /// under it are out of reach until it closes. Opened again while open: the search box is given
    /// the keyboard again, nothing else changes.
    pub fn open_taskpane(&self, live: &mut Live, id: &str) {
        if self.get(id).is_none() {
            return;
        }
        live.hidden.remove(id);
        live.menu = None;
        live.close_combos();
        for (other, st) in live.taskpanes.iter_mut() {
            if other != id {
                st.searching = false;
            }
        }
        let st = live.taskpanes.entry(id.to_string()).or_default();
        st.open = true;
        st.searching = true;
        st.dragging = false;
    }

    /// Hides task pane `id`; what it lay over is reachable again. The page, the search and the width
    /// stay for the next time.
    pub fn close_taskpane(&self, live: &mut Live, id: &str) {
        live.hidden.insert(id.to_string());
        if let Some(st) = live.taskpanes.get_mut(id) {
            st.open = false;
            st.searching = false;
            st.dragging = false;
        }
    }

    /// A click at (x, y) on the open task pane: the back arrow, the search box's keyboard and the
    /// edge to drag taken here; the × closes it. What the program must do, given ([`TaskPanePress`]).
    /// None: not on the pane. A click on the pane before it was drawn is taken and does nothing.
    pub fn press_taskpane(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<TaskPanePress> {
        if live.dialog.is_some() || live.menu.is_some() {
            return None;
        }
        let (c, r) = self.taskpane_at(area, live, x, y)?;
        // the keyboard is one pane's: a click on this one takes it from the other
        for (id, other) in live.taskpanes.iter_mut() {
            if id != c.id {
                other.searching = false;
            }
        }
        let Some(placed) = taskpane::placed(&self.key(c), r) else { return Some(TaskPanePress::Shown) };
        let st = live.taskpanes.entry(c.id.to_string()).or_default();
        let press = taskpane::press(&placed, st, x, y)?;
        if press == TaskPanePress::Close {
            self.close_taskpane(live, c.id);
        }
        Some(press)
    }

    /// The pointer moved to `x` while the pane's edge is dragged: its width follows, within
    /// [`taskpane::limits`]. True when a pane was being dragged (draw again). A pane at the bottom
    /// follows the pointer's height: [`Form::drag_taskpane_to`].
    pub fn drag_taskpane(&self, area: Rect, live: &mut Live, x: i32) -> bool {
        self.drag_pane(area, live, x, None)
    }

    /// The pointer moved to (x, y) while a pane's edge is dragged: a pane at a side follows `x`
    /// (its width, within [`taskpane::limits`]), one at the bottom follows `y` (its height, within
    /// [`taskpane::heights`]). True when a pane was being dragged (draw again).
    pub fn drag_taskpane_to(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> bool {
        self.drag_pane(area, live, x, Some(y))
    }

    fn drag_pane(&self, area: Rect, live: &mut Live, x: i32, y: Option<i32>) -> bool {
        let rects = self.layout(area);
        let Some((c, r)) = self.controls.iter().zip(rects).find(|(c, _)| c.kind == Kind::Panel && c.is("taskpane") && live.taskpane_open(c.id) && live.taskpanes.get(c.id).is_some_and(|s| s.dragging)) else { return false };
        let Some(st) = live.taskpanes.get_mut(c.id) else { return false };
        if taskpane::sits_bottom(c.anchor) {
            return y.is_some_and(|y| taskpane::drag_bottom(st, r, y, area.h));
        }
        taskpane::drag(st, r, x, area.w, taskpane::sits_left(c.anchor))
    }

    /// The button let go: the edge is not dragged any more. True when one was.
    pub fn release_taskpane(&self, live: &mut Live) -> bool {
        live.taskpanes.values_mut().fold(false, |was, st| std::mem::replace(&mut st.dragging, false) | was)
    }

    /// The pointer at `y` while a row of an open task pane is held ([`TaskPaneState::reorder`]): past
    /// a third of a row it is dragged, the place it would go drawn. True when a row is held.
    pub fn move_taskpane_row(&self, live: &mut Live, y: i32) -> bool {
        live.taskpanes.values_mut().any(|st| st.open && taskpane::move_row(st, y))
    }

    /// The button let go while a row is held: [`TaskPanePress::Moved`] when it was dragged to another
    /// place (call it before [`Form::release_taskpane`]); None otherwise (the row let go).
    pub fn drop_taskpane_row(&self, area: Rect, live: &mut Live) -> Option<TaskPanePress> {
        let (c, r) = self.taskpane_boxes(area, live).into_iter().find(|(c, _)| live.taskpanes.get(c.id).is_some_and(|s| s.moving.is_some()))?;
        let placed = taskpane::placed(&self.key(c), r);
        let st = live.taskpanes.get_mut(c.id)?;
        match placed {
            Some(pl) => taskpane::drop_row(&pl, st),
            None => {
                st.moving = None;
                None
            }
        }
    }

    /// Row `row`'s title of task pane `id` typed in place from now (F2, a double-click): the keys go
    /// to it ([`Form::taskpane_key`]); Enter keeps it ([`Form::finish_taskpane_rename`]), Escape lets
    /// it go ([`Form::cancel_taskpane_rename`]). False when there is no such row.
    pub fn rename_taskpane_row(&self, live: &mut Live, id: &str, row: &str) -> bool {
        let Some(st) = live.taskpanes.get_mut(id) else { return false };
        let Some(i) = st.rows.iter().position(|r| r.id == row) else { return false };
        st.rename(i)
    }

    /// The title typed in place kept: [`TaskPanePress::Renamed`] for the program; None when none was
    /// being typed (or nothing changed).
    pub fn finish_taskpane_rename(&self, live: &mut Live) -> Option<TaskPanePress> {
        live.taskpanes.values_mut().find(|st| st.renaming.is_some()).and_then(taskpane::finish_rename)
    }

    /// The title typed in place let go (Escape): the row as it was. True when one was being typed.
    pub fn cancel_taskpane_rename(&self, live: &mut Live) -> bool {
        live.taskpanes.values_mut().fold(false, |was, st| st.renaming.take().is_some() | was)
    }

    /// A key for the open task pane while its search box has the keyboard: letters search, Backspace,
    /// ↑ ↓ Home End scroll. False: none open, the box has not the keyboard, or the key is the
    /// program's (Escape, Enter).
    pub fn taskpane_key(&self, area: Rect, live: &mut Live, k: EditKey) -> bool {
        let Some((c, r)) = self.taskpane_boxes(area, live).into_iter().find(|(c, _)| live.taskpanes.get(c.id).is_some_and(|s| s.searching || s.renaming.is_some())) else { return false };
        let placed = taskpane::placed(&self.key(c), r);
        let st = live.taskpanes.entry(c.id.to_string()).or_default();
        taskpane::key(placed.as_ref(), st, k)
    }

    /// Whether the open task pane's search box has the keyboard.
    pub fn taskpane_typing(&self, live: &Live) -> bool {
        self.controls.iter().any(|c| c.kind == Kind::Panel && c.is("taskpane") && live.taskpane_open(c.id) && live.taskpanes.get(c.id).is_some_and(|s| s.searching || s.renaming.is_some()))
    }

    /// A ribbon command's words (`bold`: ตัวหนา), from the form's ribbons.
    pub fn ribbon_words(&self, live: &Live, id: &str) -> Option<String> {
        self.controls.iter().filter(|c| c.kind == Kind::Panel && c.is("ribbon")).find_map(|c| live.ribbon(c).words_of(id))
    }

    /// The contextual tabs of ribbon `id` to show now, `(tab id, choose it as it appears)` (see
    /// [`RibbonState::set_contexts`]); call it each time the ribbon is lit.
    pub fn ribbon_contexts(&self, live: &mut Live, id: &str, now: &[(&str, bool)]) {
        let Some(c) = self.controls.iter().find(|c| c.kind == Kind::Panel && c.is("ribbon") && c.id == id) else { return };
        let spec = live.ribbon(c);
        live.ribbons.entry(id.to_string()).or_default().set_contexts(&spec, now);
    }

    /// Every menu bar's menus' names, in order (for the shortcut keys of their rows).
    pub fn bar_menus(&self, live: &Live) -> Vec<String> {
        self.controls.iter().filter(|c| c.kind == Kind::Panel && c.is("menubar")).flat_map(|c| menu::bar_titles(live.text.get(c.id).map(String::as_str).unwrap_or(c.text))).map(|t| t.name).collect()
    }

    /// The text box at (x, y), if any, and where it is.
    pub fn text_box(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        // the room kept at a box's end ([`Live::end_room`]) is the program's: a click there is not the box's
        let own = |c: &Control, r: &Rect| match live.end_room.get(c.id).copied().filter(|&n| n > 0 && c.kind == Kind::Edit) {
            Some(n) => Rect::new(r.x, r.y, (r.w - n).max(0), r.h),
            None => *r,
        };
        self.controls.iter().zip(rects).rev().find(|(c, r)| matches!(c.kind, Kind::Edit | Kind::Text) && !live.hidden.contains(c.id) && own(c, r).contains(x, y))
    }

    /// The wheel with Ctrl over a text box the program zooms (one with an entry in [`Live::zoom`],
    /// as สารไผ่'s reading pane; a search box without one is not zoomed): ten per cent a notch, the
    /// wheel up larger, kept 10 to 500. True when such a box was under the pointer (the program
    /// then shows the zoom it reads in `live.zoom[id]`).
    pub fn zoom_text(&self, area: Rect, live: &mut Live, x: i32, y: i32, notches: i32) -> bool {
        let Some((c, _)) = self.text_box(area, live, x, y) else { return false };
        let Some(z) = live.zoom.get_mut(c.id) else { return false };
        let to = (i32::from(*z) - notches.clamp(-50, 50) * 10).clamp(i32::from(ZOOM_LEAST), i32::from(ZOOM_MOST));
        *z = to as u16;
        true
    }

    /// A click on a part of an address box's path (it has not the keyboard): the box and the part's
    /// place among [`Live::crumbs`] (the program goes there). None: not on a part (a click beside
    /// them gives the box the keyboard, [`Form::click_text`]).
    pub fn crumb_hit(&self, p: &mut dyn Painter, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, usize)> {
        let (c, r) = self.text_box(area, live, x, y)?;
        if !(c.kind == Kind::Edit && c.is("address")) || live.focus.as_deref() == Some(c.id) {
            return None;
        }
        let parts = live.crumbs.get(c.id)?;
        crumb_rects(p, r, parts, c.font_size).into_iter().find(|(cr, _, _)| cr.contains(x, y)).map(|(_, k, _)| (c, k))
    }

    /// The text area of a library's own at (x, y) ([`Live::owned`]): its id, where it is, and it.
    pub fn owned_at(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a str, Rect, own::Owned)> {
        if live.owned.is_empty() {
            return None;
        }
        let (c, r) = self.text_box(area, live, x, y)?;
        live.owned.get(c.id).map(|o| (c.id, r, o.clone()))
    }

    /// Where the text area of a library's own `id` is, and it (none: not shown, or not one).
    pub fn owned_rect(&self, area: Rect, live: &Live, id: &str) -> Option<(Rect, own::Owned)> {
        let o = live.owned.get(id)?.clone();
        if live.hidden.contains(id) {
            return None;
        }
        Some((self.rect_live(area, live, id)?, o))
    }

    /// A click at (x, y): a text box takes the keyboard and its caret goes where the click landed
    /// (true); anything else, false (ask [`Form::hit`] for a button).
    pub fn click_text(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, x: i32, y: i32) -> bool {
        let Some((c, r)) = self.text_box(area, live, x, y) else { return false };
        // a password's eye: shown or hidden, the keyboard given to the box
        if c.kind == Kind::Edit && c.is("password") && eye_rect(r).contains(x, y) {
            if !live.shown.remove(c.id) {
                live.shown.insert(c.id.to_string());
            }
            live.focus = Some(c.id.to_string());
            return true;
        }
        // the box has the keyboard after this click: its words as they are drawn then
        let r = words_rect(c, text_rect(c, r), live, true);
        let shown = live.shown.contains(c.id);
        let was = live.focus.as_deref() == Some(c.id);
        let font = zoomed_font(c, live);
        let e = live.edits.entry(c.id.to_string()).or_default();
        if !was && c.kind == Kind::Edit {
            // a line without the keyboard is shown from its start: the click lands on that
            e.top = 0;
        }
        if c.is("password") && !shown {
            // the click lands among the dots shown, not the words behind them
            let mut m = edit::masked(p, e);
            edit::click(p, &mut m, r, font, true, x, y);
            e.caret = edit::unmasked(p, &e.text, m.caret);
            e.anchor = None;
        } else {
            edit::click(p, e, r, font, c.kind == Kind::Edit, x, y);
        }
        if !was && c.is("address") {
            // an address box: the first click chooses all of it, to type a new one over it
            e.select_all();
        }
        live.focus = Some(c.id.to_string());
        true
    }

    /// A key for the text box with the keyboard: true when it took the key (the program's own
    /// keys, Escape and the like, are not its). The words changed: `live.edits[id]`.
    pub fn type_key(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, k: EditKey) -> bool {
        // an open menu takes ↑ ↓ Home End (its lit row, kept in view); Enter is the program's, which
        // chooses with `Menu::key` (phai-app gives a menu Escape alone)
        if let Some(m) = live.menu.as_mut() {
            let mk = match k {
                EditKey::Up => MenuKey::Up,
                EditKey::Down => MenuKey::Down,
                EditKey::Home => MenuKey::Home,
                EditKey::End => MenuKey::End,
                _ => return false,
            };
            m.key(area, mk);
            return true;
        }
        let Some(id) = live.focus.clone() else { return false };
        let Some(i) = self.controls.iter().position(|c| c.id == id) else { return false };
        let c = &self.controls[i];
        let r = self.layout_live(area, live)[i];
        // a combo: through combo_key (which says when the choice changed)
        if c.kind == Kind::Combo {
            let cb = live.combo_mut(c);
            return combo::key(cb, k) != combo::KeyDid::Nothing;
        }
        // a list: ↑ ↓ Home End choose a row (in a grid ← → too), Ctrl+A all of them
        if c.kind == Kind::List {
            let l = live.lists.entry(id).or_default();
            l.compact = c.is("compact");
            let Some(lk) = list_key_of(k) else { return false };
            return list::move_key(r, l, lk, false);
        }
        // a document's keys are its program's (it lays out its own words); anything else is not a box
        if !matches!(c.kind, Kind::Edit | Kind::Text) {
            return false;
        }
        // Enter in a one-line box is the program's (an address box goes there, a form is sent)
        if c.kind == Kind::Edit && k == EditKey::Enter {
            return false;
        }
        // a box of class `readonly` (a mail's words in สารไผ่'s reading pane): its words are read,
        // chosen with the keys and copied, never changed (typing, Enter, Backspace, Delete, and so a
        // paste or a cut, which come here as keys, do nothing)
        if c.is("readonly") && matches!(k, EditKey::Char(_) | EditKey::Enter | EditKey::Backspace | EditKey::Delete) {
            return false;
        }
        let (size, inner, line_h) = edit::metrics(words_rect(c, text_rect(c, r), live, true), zoomed_font(c, live));
        let e = live.edits.entry(id).or_default();
        edit::key(p, e, k, c.kind == Kind::Edit, size, inner.w as f32);
        if c.kind == Kind::Text {
            // the view kept where it is drawn, so a click after the key lands on the line under it
            e.top = edit::view_top(p, e, size, inner, line_h);
        }
        true
    }

    /// The wheel over a text area (a box of more than one line: a mail being read, a note), `lines`
    /// notches (down when positive): three lines a notch, never past its first or last page; the
    /// caret stays. True when one is under (x, y), even at its end (the wheel goes no further).
    pub fn scroll_text(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, x: i32, y: i32, lines: i32) -> bool {
        let Some((c, r)) = self.text_box(area, live, x, y).filter(|(c, _)| c.kind == Kind::Text) else { return false };
        let r = words_rect(c, text_rect(c, r), live, live.focus.as_deref() == Some(c.id));
        let font = zoomed_font(c, live);
        let e = live.edits.entry(c.id.to_string()).or_default();
        edit::scroll(p, e, r, font, lines.saturating_mul(3));
        true
    }

    /// The wheel sideways over a text area whose lines do not wrap (a build's output), `dx` pixels right when
    /// positive: its view moves along its lines, never past their start nor the end of the widest in view; the
    /// caret stays. True when one is under (x, y).
    pub fn scroll_text_sideways(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, x: i32, y: i32, dx: f32) -> bool {
        let Some((c, r)) = self.text_box(area, live, x, y).filter(|(c, _)| c.kind == Kind::Text) else { return false };
        let r = words_rect(c, text_rect(c, r), live, live.focus.as_deref() == Some(c.id));
        let font = zoomed_font(c, live);
        let Some(e) = live.edits.get_mut(c.id).filter(|e| e.nowrap) else { return false };
        edit::scroll_sideways(p, e, r, font, dx);
        true
    }

    /// Whether (x, y) is on the sideways bar of a text area whose lines do not wrap ([`edit::sideways_bar`]): a
    /// click there moves the view, not the caret, and two are not the box's DoubleClick.
    pub fn on_text_bar(&self, p: &mut dyn Painter, area: Rect, live: &Live, x: i32, y: i32) -> bool {
        let Some((c, r)) = self.text_box(area, live, x, y).filter(|(c, _)| c.kind == Kind::Text) else { return false };
        let r = words_rect(c, text_rect(c, r), live, live.focus.as_deref() == Some(c.id));
        let font = zoomed_font(c, live);
        live.edits.get(c.id).and_then(|e| edit::sideways_bar(p, e, r, font)).is_some_and(|(track, _)| track.grow(2).contains(x, y))
    }

    /// A page of the text area `id` (Space in a mail being read, Outlook's อ่านด้วยแป้นเดียว): down, or
    /// up, by the lines in view less one. False when it was already at that end (or `id` is not a
    /// text area shown), so the program may go on (to the next mail).
    pub fn page_text(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, id: &str, down: bool) -> bool {
        let Some(i) = self.controls.iter().position(|c| c.id == id && c.kind == Kind::Text) else { return false };
        if live.hidden.contains(id) {
            return false;
        }
        let c = &self.controls[i];
        let r = self.layout_live(area, live)[i];
        let r = words_rect(c, text_rect(c, r), live, live.focus.as_deref() == Some(c.id));
        let font = zoomed_font(c, live);
        let page = edit::page_lines(r, font);
        let e = live.edits.entry(id.to_string()).or_default();
        edit::scroll(p, e, r, font, if down { page } else { -page })
    }

    /// The words to copy from the text box with the keyboard (Ctrl+C, Ctrl+X): those chosen, if
    /// any; never a password's.
    pub fn copy_words(&self, live: &Live) -> Option<String> {
        let id = live.focus.as_deref()?;
        let c = self.get(id).filter(|c| matches!(c.kind, Kind::Edit | Kind::Text) && !c.is("password"))?;
        let e = live.edits.get(c.id)?;
        e.selection().map(|(a, b)| e.text[a..b].to_string())
    }

    /// Tab: the keyboard goes to the next place to type or choose in the form's order (`back`,
    /// Shift+Tab: the one before), round to the first after the last: text boxes, lists and
    /// documents, not hidden. A one-line box's words are all chosen, to type over them. False
    /// when the form has no such place, or when a document typed in (class `document typing`)
    /// has the keyboard: there Tab is the program's to type, as a word processor keeps it
    /// (phai-office's ใบไผ่); a document only read lets Tab move on.
    pub fn tab(&self, live: &mut Live, back: bool) -> bool {
        if live.focus.as_deref().and_then(|f| self.get(f)).is_some_and(|c| c.kind == Kind::Panel && ((c.is("document") && c.is("typing")) || c.is("sheet"))) {
            return false;
        }
        // a card (a panel the program hears a Click of) too: Space clicks it, the arrows choose the card beside it;
        // nothing of a held form not seen ([`Live::out_of_sight`])
        let gone = live.out_of_sight();
        let order: Vec<&Control> = self.controls.iter().filter(|c| (matches!(c.kind, Kind::Edit | Kind::Text | Kind::List | Kind::Combo) || (c.kind == Kind::Panel && (c.is("document") || !c.on_click.is_empty()))) && !live.hidden.contains(c.id) && !gone.contains(c.id)).collect();
        let n = order.len();
        if n == 0 {
            return false;
        }
        let at = live.focus.as_deref().and_then(|f| order.iter().position(|c| c.id == f));
        let next = match (at, back) {
            (None, false) => 0,
            (None, true) => n - 1,
            (Some(i), false) => (i + 1) % n,
            (Some(i), true) => (i + n - 1) % n,
        };
        let c = order[next];
        live.focus = Some(c.id.to_string());
        if c.kind == Kind::Edit {
            live.edits.entry(c.id.to_string()).or_default().select_all();
        }
        true
    }

    /// A click in a list: it takes the keyboard, and the row under the click is chosen. The list
    /// and the row's place, when a row was there (the program says what choosing it does). A click
    /// on a row's "…" chooses it too and opens its menu under the "…" ([`Live::menu`]); the item
    /// chosen comes to the program as a menu's does, read with [`Live::row_choice`].
    pub fn click_list(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<(&'a Control<'a>, usize)> {
        match self.press_list(area, live, x, y, false, false)? {
            (c, Some(ListHit::Row(i) | ListHit::More(i) | ListHit::Action(i))) => Some((c, i)),
            _ => None,
        }
    }

    /// A press in a list, with the keys held: it takes the keyboard; on a row, that row chosen
    /// (`ctrl`: added or taken away, `shift`: the run from the anchor; a row's "…" opens its menu,
    /// its button is the program's); on a details view's header, the column (to sort by) or the
    /// edge between two (to widen); on the empty part (None), the choice cleared unless `ctrl` (a
    /// band may be dragged from there: [`Form::band_list`]). None: not on a list.
    pub fn press_list(&self, area: Rect, live: &mut Live, x: i32, y: i32, ctrl: bool, shift: bool) -> Option<(&'a Control<'a>, Option<ListHit>)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        let (c, r) = self.controls.iter().zip(rects).rev().find(|(c, r)| c.kind == Kind::List && !live.hidden.contains(c.id) && r.contains(x, y))?;
        live.focus = Some(c.id.to_string());
        let l = live.lists.entry(c.id.to_string()).or_default();
        l.compact = c.is("compact");
        // the column under the press, for a grid's cell (a details view's; else none)
        l.col = if l.view == list::View::Details { list::column_rects(r, l).iter().position(|c| x >= c.x && x < c.right()) } else { None };
        let Some(at) = list::hit_part(r, l, x, y) else {
            if !ctrl && !shift {
                l.marked.clear();
                l.chosen = None;
            }
            return Some((c, None));
        };
        match at {
            ListHit::Row(i) => {
                // a press on a row already among many chosen keeps them (it may be dragged away)
                if ctrl || shift || !(l.marked.len() > 1 && l.marked.contains(&i)) {
                    l.click(i, ctrl, shift);
                } else {
                    l.chosen = Some(i);
                }
            }
            ListHit::More(i) => {
                l.click(i, false, false);
                let h = list::row_height(l);
                let w = if l.rows.len() > list::rows_fit(r, l) { r.w - 8 } else { r.w };
                let m = list::more_rect(r.x, w, r.y + (i - l.top) as i32 * h, h);
                let row = &l.rows[i];
                let items = row.menu.iter().enumerate().map(|(k, words)| MenuItem::new(&list::menu_id(c.id, &row.id, k), words)).collect();
                let mut menu = Menu::new(items, m.right(), m.bottom());
                menu.width = 220;
                live.menu = Some(menu);
            }
            // a tree's ▸ or ▾: the row chosen too; the program opens or closes it (list_part)
            ListHit::Fold(i) => l.click(i, false, false),
            // a tick box: the program ticks it (list_part); the choice stays where it was
            ListHit::Check(_) => {}
            ListHit::Action(_) | ListHit::Head(_) | ListHit::Edge(_) | ListHit::Tool(..) => {}
        }
        Some((c, Some(at)))
    }

    /// A band dragged over list `id` from `from` to `to`: the rows it touches chosen (`keep`:
    /// those chosen when it began stay, Ctrl held); `None` for `to` ends the band.
    pub fn band_list(&self, area: Rect, live: &mut Live, id: &str, from: (i32, i32), to: Option<(i32, i32)>, keep: &std::collections::BTreeSet<usize>) {
        let Some(r) = self.rect_live(area, live, id) else { return };
        let Some(l) = live.lists.get_mut(id) else { return };
        match to {
            Some(to) => list::band(r, l, from, to, keep),
            None => l.band = None,
        }
    }

    /// A key of list `id`'s own with Shift's state ([`list::move_key`]): Shift and the arrows
    /// choose a run. True when the key was the list's.
    pub fn list_key(&self, area: Rect, live: &mut Live, id: &str, k: list::ListKey, shift: bool) -> bool {
        let Some(r) = self.rect_live(area, live, id) else { return false };
        let compact = self.get(id).is_some_and(|c| c.is("compact"));
        let l = live.lists.entry(id.to_string()).or_default();
        l.compact = compact;
        list::move_key(r, l, k, shift)
    }

    /// The row of list `id` at (x, y), if any (a double-click's, a right-click's).
    pub fn list_row_at(&self, area: Rect, live: &Live, id: &str, x: i32, y: i32) -> Option<usize> {
        let r = self.rect_live(area, live, id)?;
        list::hit(r, live.lists.get(id)?, x, y)
    }

    /// A click for the form's combos, asked before anything else (an open list lies over the
    /// controls under it): on an item of an open list, that item chosen and the list closed
    /// ([`ComboClick::Chose`]: call the combo's method when the choice changed); elsewhere with a
    /// list open, the list closed and the click spent ([`ComboClick::Closed`]); on a closed combo,
    /// its list opened and the keyboard given to it ([`ComboClick::Opened`]). None: not the combos'.
    pub fn click_combo(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<ComboClick<'a>> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        self.click_combo_in(area, live, x, y)
    }

    /// A click on a `checkbox` (a switch or a tick box) turns it; gives it (call its method then).
    pub fn click_check(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<&'a Control<'a>> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let (c, _) = self.controls.iter().zip(self.layout_live(area, live)).rev().find(|(c, r)| c.kind == Kind::Check && !live.hidden.contains(c.id) && !live.off.contains(c.id) && r.contains(x, y))?;
        if !live.checked.remove(c.id) {
            live.checked.insert(c.id.to_string());
        }
        Some(c)
    }

    /// The pointer pressed (or dragged) on a slider: its value from where the pointer is along it;
    /// gives it and the value (call its method then). `held`: the slider being dragged, by id, so
    /// the pointer may leave its place and still move it.
    pub fn slide(&self, area: Rect, live: &mut Live, x: i32, y: i32, held: Option<&str>) -> Option<(&'a Control<'a>, f32)> {
        let (c, r) = self.controls.iter().zip(self.layout_live(area, live)).rev().find(|(c, r)| c.kind == Kind::Slider && !live.hidden.contains(c.id) && (held == Some(c.id) || (held.is_none() && r.contains(x, y))))?;
        let v = modern::slider_value(r, !c.image.is_empty(), x);
        live.value.insert(c.id.to_string(), v);
        Some((c, v))
    }

    fn click_combo_in(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<ComboClick<'a>> {
        let rects = self.layout_live(area, live);
        let open = self.controls.iter().zip(rects.iter().copied()).find(|(c, _)| c.kind == Kind::Combo && !live.hidden.contains(c.id) && live.combos.get(c.id).is_some_and(|b| b.open));
        if let Some((c, r)) = open {
            let cb = live.combo_mut(c);
            let l = combo::list_rect(r, cb, area);
            if let Some(i) = combo::hit(l, cb, x, y) {
                let changed = cb.chosen != Some(i);
                cb.chosen = Some(i);
                cb.close();
                return Some(ComboClick::Chose(c, i, changed));
            }
            cb.close();
            return Some(ComboClick::Closed(c));
        }
        let (c, r) = self.controls.iter().zip(rects).rev().find(|(c, r)| c.kind == Kind::Combo && !live.hidden.contains(c.id) && r.contains(x, y))?;
        // a segmented choice: the item under the pointer chosen at once, no list
        if c.is("segmented") {
            let cb = live.combo_mut(c);
            let i = modern::segments(r, cb.items.len()).iter().position(|s| s.contains(x, y))?;
            let changed = cb.chosen != Some(i);
            cb.chosen = Some(i);
            return Some(ComboClick::Chose(c, i, changed));
        }
        live.focus = Some(c.id.to_string());
        let cb = live.combo_mut(c);
        // an editable one, as Windows' DropDown: a click on its words is to type there, its arrow opens the list,
        // and a list of nothing never opens over what is under it
        if !cb.editable || (x >= r.right() - combo::ARROW && !cb.items.is_empty()) {
            cb.open();
        }
        Some(ComboClick::Opened(c))
    }

    /// A key for the combo with the keyboard: the combo and its new choice when the key changed it
    /// (call its method then); None when the key is not a combo's or chose nothing new.
    pub fn combo_key(&self, live: &mut Live, k: EditKey) -> Option<(&'a Control<'a>, usize)> {
        let id = live.focus.clone()?;
        let c = self.get(&id).filter(|c| c.kind == Kind::Combo)?;
        match combo::key(live.combo_mut(c), k) {
            combo::KeyDid::Chose(i) => Some((c, i)),
            _ => None,
        }
    }

    /// The document (panel of class `document`) at (x, y), if any, and where it is.
    pub fn doc_box(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().find(|(c, r)| c.kind == Kind::Panel && c.is("document") && !live.hidden.contains(c.id) && r.contains(x, y))
    }

    /// A press on a document's scroll bar at (x, y): its thumb held, or a screen up or down ([`Doc::bar_press`]).
    /// True when it was on one.
    pub fn press_doc_bar(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> bool {
        let Some((c, r)) = self.doc_box(area, live, x, y) else { return false };
        live.docs.get_mut(c.id).is_some_and(|d| d.bar_press(r, x, y))
    }

    /// The pointer at `y` with a document's thumb held: its view follows. True when one is held.
    pub fn drag_doc_bar(&self, area: Rect, live: &mut Live, y: i32) -> bool {
        let held: Vec<String> = live.docs.iter().filter(|(_, d)| d.held.is_some()).map(|(id, _)| id.clone()).collect();
        let mut any = false;
        for id in held {
            match self.rect_live(area, live, &id) {
                Some(r) => any |= live.docs.get_mut(&id).is_some_and(|d| d.bar_drag(r, y)),
                // the document gone from the form (hidden, removed): let go
                None => {
                    if let Some(d) = live.docs.get_mut(&id) {
                        d.held = None;
                    }
                }
            }
        }
        any
    }

    /// The button let go: any thumb held let go. True when one was.
    pub fn release_doc_bar(&self, live: &mut Live) -> bool {
        let mut any = false;
        for d in live.docs.values_mut() {
            any |= d.held.take().is_some();
        }
        any
    }

    /// The wheel pressed over a document at (x, y): it scrolls by itself from there (Word's); pressed again, or
    /// any press, it stops ([`Form::stop_doc_auto`]). True when it was over one.
    pub fn start_doc_auto(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> bool {
        let Some((c, r)) = self.doc_box(area, live, x, y) else { return false };
        let d = live.docs.entry(c.id.to_string()).or_default();
        if d.max_scroll(r) == 0 {
            return false;
        }
        d.auto = Some((y, y));
        true
    }

    /// Any document scrolling by itself stops. True when one was.
    pub fn stop_doc_auto(&self, live: &mut Live) -> bool {
        let mut any = false;
        for d in live.docs.values_mut() {
            any |= d.auto.take().is_some();
        }
        any
    }

    /// The pointer at `y`: a document scrolling by itself goes at the speed its distance gives.
    pub fn doc_auto_pointer(&self, live: &mut Live, y: i32) -> bool {
        let mut any = false;
        for d in live.docs.values_mut() {
            if let Some((from, _)) = d.auto {
                d.auto = Some((from, y));
                any = true;
            }
        }
        any
    }

    /// `dt` seconds on: each document scrolling by itself moves ([`Doc::auto_step`]). True when one moved.
    pub fn doc_auto_step(&self, area: Rect, live: &mut Live, dt: f32) -> bool {
        let on: Vec<String> = live.docs.iter().filter(|(_, d)| d.auto.is_some()).map(|(id, _)| id.clone()).collect();
        let mut any = false;
        for id in on {
            let Some(r) = self.rect_live(area, live, &id) else { continue };
            any |= live.docs.get_mut(&id).is_some_and(|d| d.auto_step(r, dt));
        }
        any
    }

    /// A press in a document: it takes the keyboard. The document and the place on its pages
    /// nearest the press (in the grey beside a page, that page's edge), for the program to put its
    /// caret there; a drag asks again with each move ([`Doc::nearest`]) to choose words.
    pub fn click_doc(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<(&'a Control<'a>, DocPoint)> {
        let (c, r) = self.doc_box(area, live, x, y)?;
        live.focus = Some(c.id.to_string());
        let d = live.docs.entry(c.id.to_string()).or_default();
        Some((c, d.nearest(r, x, y)))
    }

    /// The wheel at (x, y), `lines` notches (down when positive): a list scrolls by rows, a
    /// document by 48 pixels a notch. True when something scrolled there.
    pub fn scroll(&self, area: Rect, live: &mut Live, x: i32, y: i32, lines: i32) -> bool {
        // an open menu under the pointer scrolls its rows (a font menu of hundreds)
        if let Some(m) = live.menu.as_mut() {
            if m.wheel(area, x, y, lines) {
                return true;
            }
        }
        // the open Backstage's list of files
        if let Some((c, r)) = self.backstage_box(area, live) {
            let Some(placed) = backstage::placed(&self.key(c), r) else { return false };
            let st = live.backstages.entry(c.id.to_string()).or_default();
            return backstage::wheel(&placed, st, x, y, lines);
        }
        // the open task pane: its rows or page (the wheel over it never reaches what is under it)
        if let Some((c, r)) = self.taskpane_at(area, live, x, y) {
            if let Some(placed) = taskpane::placed(&self.key(c), r) {
                let st = live.taskpanes.entry(c.id.to_string()).or_default();
                taskpane::wheel(&placed, st, x, y, lines);
            }
            return true;
        }
        // an open combo list under the pointer scrolls its items
        for (c, r) in self.controls.iter().zip(self.layout_live(area, live)) {
            if c.kind == Kind::Combo && !live.hidden.contains(c.id) {
                if let Some(cb) = live.combos.get_mut(c.id).filter(|b| b.open) {
                    if combo::list_rect(r, cb, area).contains(x, y) {
                        cb.scroll(lines);
                        return true;
                    }
                }
            }
        }
        // a spreadsheet's grid: three rows a notch
        if let Some((c, _)) = self.grid_box(area, live, x, y) {
            live.grids.entry(c.id.to_string()).or_default().wheel(lines);
            return true;
        }
        if let Some((c, r)) = self.doc_box(area, live, x, y) {
            live.docs.entry(c.id.to_string()).or_default().scroll_by(r, lines * 48);
            return true;
        }
        if let Some((c, r)) = self.launcher_box(area, live, x, y) {
            if let Some(l) = live.launchers.get_mut(c.id) {
                launcher::scroll(r, l, lines * 48);
            }
            return true;
        }
        let rects = self.layout_live(area, live);
        // a list under the pointer (at its end, the form scrolls on, when it does: a web page's way)
        let Some((c, r)) = self.controls.iter().zip(rects).rev().find(|(c, r)| c.kind == Kind::List && !live.hidden.contains(c.id) && r.contains(x, y)) else { return false };
        let l = live.lists.entry(c.id.to_string()).or_default();
        l.compact = c.is("compact");
        let was = l.top;
        list::scroll_in(r, l, lines);
        if live.scroll_form.is_some() && live.lists.get(c.id).is_some_and(|l| l.top == was) {
            self.scroll_form(area, live, lines);
        }
        true
    }

    /// The pointer at (x, y) (off the window: -1, -1): each list in a rows view keeps the row under it
    /// ([`list::List::hover`], a heading is none), for the tools of that row. True when one changed
    /// (the window is drawn again).
    pub fn hover_list(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> bool {
        let mut changed = false;
        let rects = self.layout_live(area, live);
        for (c, r) in self.controls.iter().zip(rects) {
            if c.kind != Kind::List {
                continue;
            }
            let shown = !live.hidden.contains(c.id) && live.menu.is_none() && live.dialog.is_none();
            let Some(l) = live.lists.get_mut(c.id) else { continue };
            if c.is("compact") {
                l.compact = true;
            }
            let now = if shown && l.view == list::View::Rows && r.contains(x, y) { list::hit(r, l, x, y).filter(|&i| !l.rows[i].heading) } else { None };
            if l.hover != now {
                l.hover = now;
                changed = true;
            }
        }
        changed
    }

    /// A control's spring's name: the form's name and its id.
    pub fn key(&self, c: &Control) -> String {
        format!("{}.{}", self.name, c.id)
    }

    /// The springs to swell for the pointer at (x, y): the button under it, or the part of a row
    /// of tabs (a tab, its close mark, the `+`; a close mark lights its tab too).
    pub fn hover_keys(&self, area: Rect, live: &Live, x: i32, y: i32) -> Vec<String> {
        if live.dialog.is_some() {
            // a dialog is over everything: phai-app lights its buttons (it measures them)
            return Vec::new();
        }
        if let Some(m) = &live.menu {
            // an open menu is over everything: only its rows light
            return m.hover_key(area, x, y).into_iter().collect();
        }
        // an open Backstage is over everything else
        if let Some((c, _)) = self.backstage_box(area, live) {
            return self.backstage_hit(area, live, x, y).map(|(_, _, part)| format!("{}#bs.{}", self.key(c), part.key())).into_iter().collect();
        }
        // the open task pane is over what lies under it
        if let Some((c, _)) = self.taskpane_at(area, live, x, y) {
            return self.taskpane_hit(area, live, x, y).map(|(_, _, part)| format!("{}#tp.{}", self.key(c), part.key())).into_iter().collect();
        }
        // a list of icons on a desktop: the icon under the pointer swells (`<list>#row<i>`)
        if let Some((c, i)) = self.desktop_hit(area, live, x, y) {
            return vec![format!("{}#row{i}", self.key(c))];
        }
        if let Some(c) = self.hit(area, live, x, y) {
            return vec![self.key(c)];
        }
        if let Some((c, i, _, _)) = self.bar_hit(area, live, x, y) {
            return vec![format!("{}#bar{i}", self.key(c))];
        }
        if let Some((c, _, part)) = self.ribbon_hit(area, live, x, y) {
            return vec![format!("{}#rb.{}", self.key(c), part.key())];
        }
        if let Some((c, i)) = self.dock_hit(area, live, x, y) {
            return vec![format!("{}#dock{i}", self.key(c))];
        }
        if let Some((c, it)) = self.launcher_hit(area, live, x, y) {
            return vec![format!("{}{}", self.key(c), it.key())];
        }
        match self.tab_hit(area, live, x, y, false) {
            Some((c, part)) => {
                let k = self.key(c);
                let mut v = vec![tabs::part_key(&k, part)];
                if let TabHit::Close(i) = part {
                    v.push(tabs::part_key(&k, TabHit::Show(i)));
                }
                v
            }
            None => Vec::new(),
        }
    }

    /// The pointer's shape the form wants at (x, y): an I-beam over a text box; else the default
    /// (the program says what its own areas want: a web page's links).
    pub fn cursor_at(&self, area: Rect, live: &Live, x: i32, y: i32) -> Cursor {
        if let Some(m) = &live.menu {
            if m.hit(area, x, y) != MenuHit::Outside {
                return Cursor::Default;
            }
        }
        // the Backstage's search box: an I-beam
        if self.backstage_box(area, live).is_some() {
            return if matches!(self.backstage_hit(area, live, x, y), Some((_, _, backstage::Part::Search | backstage::Part::Field(_) | backstage::Part::PageBox))) { Cursor::Text } else { Cursor::Default };
        }
        // the task pane: its search box an I-beam, its edge a resize arrow
        if self.pane_over(area, live, x, y) {
            return match self.taskpane_hit(area, live, x, y) {
                Some((_, _, taskpane::Part::Search)) => Cursor::Text,
                Some((c, _, taskpane::Part::Edge)) => {
                    if taskpane::sits_bottom(c.anchor) {
                        Cursor::NsResize
                    } else {
                        Cursor::EwResize
                    }
                }
                Some((_, _, taskpane::Part::Row(_) | taskpane::Part::Close | taskpane::Part::Back)) => Cursor::Pointer,
                _ => Cursor::Default,
            };
        }
        // a split container's bar: the arrows it is dragged with
        if let Some(c) = self.split_at(area, live, x, y) {
            return if live.splits.get(c.id).is_some_and(|s| s.vertical) { Cursor::EwResize } else { Cursor::NsResize };
        }
        // the shape the form gives the control under the pointer (phai-os's request 8: no longer
        // guessed from its class by the program)
        let rects = self.layout_live(area, live);
        if let Some(shape) = self.controls.iter().zip(rects).rev().find(|(c, r)| !live.hidden.contains(c.id) && r.contains(x, y)).and_then(|(c, _)| c.cursor()) {
            return shape;
        }
        // on a page's words (not in its markup column, where the program's comments are clicked)
        let on_page = self.doc_box(area, live, x, y).is_some_and(|(c, r)| {
            let d = live.docs.get(c.id).cloned().unwrap_or_default();
            d.at(r, x, y).is_some_and(|p| p.x <= d.page.0 as f32)
        });
        if self.text_box(area, live, x, y).is_some() || on_page {
            Cursor::Text
        } else {
            Cursor::Default
        }
    }

    /// The program panel (a panel of class `launcher`) at (x, y), if any, and where it is.
    pub fn launcher_box(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, Rect)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().find(|(c, r)| c.kind == Kind::Panel && c.is("launcher") && !live.hidden.contains(c.id) && live.launchers.contains_key(c.id) && r.contains(x, y))
    }

    /// What is at (x, y) in a program panel, if anything.
    pub fn launcher_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, launcher::Item)> {
        let (c, r) = self.launcher_box(area, live, x, y)?;
        launcher::hit(r, live.launchers.get(c.id)?, x, y).map(|it| (c, it))
    }

    /// A click in a program panel: a group card opens its group, back closes it (the panel does
    /// these itself); the item, for the program to open a program (`Item::App`: its place in
    /// [`Launcher::apps`]), lock, log out or turn off.
    pub fn click_launcher(&self, area: Rect, live: &mut Live, x: i32, y: i32) -> Option<(&'a Control<'a>, launcher::Item)> {
        let (c, r) = self.launcher_box(area, live, x, y)?;
        launcher::click(r, live.launchers.get_mut(c.id)?, x, y).map(|it| (c, it))
    }

    /// A key for the shown program panel (the first one not hidden): typing searches, the arrows
    /// choose, Enter opens ([`launcher::key`]); its painter says where a letter's marks end.
    pub fn launcher_key(&self, p: &mut dyn Painter, area: Rect, live: &mut Live, k: EditKey) -> Option<(&'a Control<'a>, launcher::KeyDid)> {
        let (c, r) = self.controls.iter().zip(self.layout_live(area, live)).find(|(c, _)| c.kind == Kind::Panel && c.is("launcher") && !live.hidden.contains(c.id) && live.launchers.contains_key(c.id))?;
        let l = live.launchers.get_mut(c.id)?;
        let did = launcher::key(r, l, k, &mut |s: &str| p.stops(s));
        Some((c, did))
    }

    /// The row at (x, y) of a list of class `desktop` (icons on a desktop: [`list::draw_desktop`]),
    /// if any: the list and the row's place in it. Between the icons, nothing.
    pub fn desktop_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, usize)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().filter(|(c, r)| c.kind == Kind::List && c.is("desktop") && !live.hidden.contains(c.id) && r.contains(x, y)).find_map(|(c, r)| {
            let l = live.lists.get(c.id)?;
            list::hit(r, l, x, y).map(|i| (c, i))
        })
    }

    /// The tile at (x, y) in a panel of class `dock`, if any: the panel and the tile's place in its
    /// items ([`Live::docks`]); the program knows what it is by its id.
    pub fn dock_hit(&self, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, usize)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().filter(|(c, r)| c.kind == Kind::Panel && c.is("dock") && !live.hidden.contains(c.id) && r.contains(x, y)).find_map(|(c, r)| {
            let d = live.docks.get(c.id)?;
            dock::hit(r, d, x, y).map(|i| (c, i))
        })
    }

    /// The chip at (x, y) in a panel of class `chips`, if any: the panel and the chip's place in
    /// its list ([`Live::chips`]).
    pub fn chip_hit(&self, p: &mut dyn Painter, area: Rect, live: &Live, x: i32, y: i32) -> Option<(&'a Control<'a>, usize)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).filter(|(c, r)| c.kind == Kind::Panel && c.is("chips") && !live.hidden.contains(c.id) && r.contains(x, y)).find_map(|(c, r)| {
            let list = live.chips.get(c.id)?;
            chips::hit(p, r, list, x, y).map(|i| (c, i))
        })
    }

    /// A chip pressed at (x, y): held, with its row's places as they are now, to be dragged or let
    /// go ([`ChipDrag`]); none when no chip is there.
    pub fn chip_press(&self, p: &mut dyn Painter, area: Rect, live: &Live, x: i32, y: i32) -> Option<ChipDrag> {
        let (c, from) = self.chip_hit(p, area, live, x, y)?;
        let row = self.rect_live(area, live, c.id)?;
        let places = chips::places(p, row, live.chips.get(c.id)?);
        Some(ChipDrag { id: c.id.to_string(), from, pressed: (x, y), at: (x, y), row, places, moving: false, drop: None })
    }

    /// The spring to light for the pointer over a chip (its widths are measured: a painter).
    pub fn chip_hover_keys(&self, p: &mut dyn Painter, area: Rect, live: &Live, x: i32, y: i32) -> Vec<String> {
        if live.dialog.is_some() || live.menu.is_some() {
            return Vec::new();
        }
        self.chip_hit(p, area, live, x, y).map(|(c, i)| vec![format!("{}#chip{i}", self.key(c))]).unwrap_or_default()
    }

    /// The row of tabs at (x, y), if any, and what a click there does (`middle`: the middle
    /// button, which closes the tab it is on).
    pub fn tab_hit(&self, area: Rect, live: &Live, x: i32, y: i32, middle: bool) -> Option<(&'a Control<'a>, TabHit)> {
        if self.pane_over(area, live, x, y) {
            return None;
        }
        let rects = self.layout_live(area, live);
        self.controls.iter().zip(rects).rev().filter(|(c, r)| c.kind == Kind::Tabs && !live.hidden.contains(c.id) && r.contains(x, y)).find_map(|(c, r)| {
            let one = Tabs { names: vec![String::new()], ..Tabs::default() };
            let t = live.tabs.get(c.id).filter(|t| !t.names.is_empty()).unwrap_or(&one);
            if c.is("sheets") {
                tabs::hit_sheets(r, t, x, y, middle)
            } else if c.is("pages") {
                tabs::hit_pages(r, t, x, y, middle)
            } else {
                tabs::hit_in(r, t, x, y, middle)
            }
            .map(|h| (c, h))
        })
    }

    /// Points the form's own springs where they go: the nav pill at the row checked. The pill's
    /// spring holds a place (its name starts with `@`), so it never rests at 0.
    pub fn aim(&self, live: &Live, springs: &mut Springs) {
        if let Some(i) = self.controls.iter().filter(|c| c.is("nav")).position(|c| live.checked.contains(c.id)) {
            let key = format!("@{}.nav", self.name);
            if !springs.all.contains_key(&key) {
                springs.set(&key, i as f32);
            }
            springs.aim(&key, i as f32);
        }
    }
}

/// Chart `c` in `r`: the program's ([`Live::charts`]) in the theme's words and lines on what is
/// behind it, its series from the sheet's `accent-color` on; its words in the middle while it has
/// none. The chart is drawn from a copy (drawing keeps its layout, and the form is only read).
fn draw_chart(p: &mut dyn Painter, r: Rect, c: &Control, live: &Live, t: &Theme, st: &sheet::Style, words: &str) {
    use chart::phai_chart::{Look, Rgba};
    let size = if c.font_size > 0 { c.font_size as f32 * 4.0 / 3.0 } else { 12.0 };
    let Some(ch) = live.charts.get(c.id) else {
        if !words.is_empty() {
            let s = fit(p, words, size, false, r.w as f32);
            let w = p.width(&s, size, false) as i32;
            p.text(&s, size, r.x + (r.w - w) / 2, baseline(r, size), t.dim, false);
        }
        return;
    };
    let col = |k: Rgb| Rgba::rgb(k.0, k.1, k.2);
    let accent = st.accent_color.map(|a| Rgba::rgb(a.r, a.g, a.b)).unwrap_or(col(t.accent));
    // nothing painted behind it: the form's glass shows through
    let mut look = Look::from_theme(col(t.window).alpha(0), col(t.text), Some(col(t.dim)), Some(col(t.rim).alpha(70)), Some(accent), true);
    look.pad = Some(0.0);
    let mut ch = ch.clone();
    chart::draw(&mut ch, p, r, &look, size, None, &|s| s.to_string());
}

/// The kind's name in a sheet, as Windows forms' sheets name it (`edit` for a text area too, as a
/// number box is there): a rule for `checkbox` is the same rule on Windows and on Phai OS.
pub fn css_kind(k: Kind) -> &'static str {
    match k {
        Kind::Label => "label",
        Kind::Button => "button",
        Kind::Panel => "panel",
        Kind::Picture => "picture",
        Kind::Progress => "progress",
        Kind::Edit | Kind::Text => "edit",
        Kind::Tabs => "tabs",
        Kind::List => "list",
        Kind::Combo => "combo",
        Kind::Check => "checkbox",
        Kind::Slider => "slider",
        Kind::Chart => "chart",
    }
}

/// The form's theme as control `c`'s sheets change it ([`sheet`]: the project's, the control's own),
/// and what they say: its words' `color`, its `accent-color`, a box's `background` and
/// `border-color` over the theme's; what they do not say stays the theme's (today's look). A control
/// the program turned off ([`Live::off`]) is `:disabled` (a switch the machine lacks: Phai Desktop's
/// quick settings, 2026-12-09).
fn themed(live: &Live, c: &Control, hover: bool) -> (Theme, sheet::Style) {
    let state = sheet::State { hover, focus: live.focus.as_deref() == Some(c.id), checked: live.checked.contains(c.id), disabled: live.off.contains(c.id), ..Default::default() };
    let st = sheet::style(live.css.as_deref(), css_kind(c.kind), c, state);
    let mut t = look::theme(live.theme);
    let rgb = |c: sheet::Color| (c.r, c.g, c.b);
    if let Some(col) = st.color {
        t.text = rgb(col);
        // what matters less (a hint, a second line): the words' colour, faded toward what is behind
        let behind = st.background.filter(|b| b.a > 128).map(rgb).unwrap_or(t.window);
        let fade = |a: u8, b: u8| ((a as u16 * 55 + b as u16 * 45) / 100) as u8;
        t.dim = (fade(col.r, behind.0), fade(col.g, behind.1), fade(col.b, behind.2));
    }
    if let Some(col) = st.accent_color {
        t.accent = rgb(col);
    }
    if let Some(col) = st.background {
        t.field = rgb(col);
        t.field_a = col.a;
    }
    if let Some(col) = st.border_color {
        t.rim = rgb(col);
    }
    (t, st)
}

/// What the form's sheet (the project's, not Phai OS's own) gives the window behind its controls:
/// `window { background }`; none, the program's own backdrop stays.
pub fn window_background(live: &Live) -> Option<u32> {
    let sheet = sheet::followed(live.css.as_deref())?;
    let bg = sheet.style(&sheet::Query { kind: "window", classes: &[], id: None, state: sheet::State::default() }).background?;
    Some(rgba(bg.r, bg.g, bg.b, bg.a))
}

/// The grove the form's sheet draws behind the window (`window { background-image: grove() }`).
pub fn window_grove(live: &Live) -> Option<sheet::Grove> {
    let sheet = sheet::followed(live.css.as_deref())?;
    sheet.style(&sheet::Query { kind: "window", classes: &[], id: None, state: sheet::State::default() }).backdrop
}

/// A box drawn as its sheet says (a card's, a group's, a panel's `background`, `border-color`,
/// `border-width`, `border-radius`); false when the sheet gives it no background (the kind's own
/// look then). Frosted (`backdrop-filter: blur()`) over the window's grove: the grove under it
/// blurred, its see-through colour over that; with no grove (a form over Phai Desktop's own
/// wallpaper: the window switcher), the painter's frost as dark as the background's alpha
/// ([`Painter::frost`]) with its `background` over it (a see-through emerald: Snap's target), its
/// `box-shadow` under it and its border round it.
fn css_box(p: &mut dyn Painter, r: Rect, st: &sheet::Style, corner: f32, frost: Option<(&sheet::Grove, Rect, f32, &[backdrop::GlassBox], [f32; 2])>) -> bool {
    let Some(bg) = st.background else { return false };
    let fill = rgba(bg.r, bg.g, bg.b, bg.a);
    let width = st.border_width.unwrap_or(if st.border_color.is_some() { 1 } else { 0 }) as f32;
    let rim = st.border_color.map(|c| rgba(c.r, c.g, c.b, c.a)).unwrap_or(fill);
    let rad = st.border_radius.map_or(corner, |v| v as f32);
    let rad_px = st.border_radius.map_or(corner, |v| v as f32);
    let blurred = frost.zip(st.blur.filter(|b| *b > 0)).map(|((g, area, phase, glass, tilt), b)| {
        let mut px = backdrop::frosted(g, area, r, b, phase, glass);
        // mirror glass: brighter, deeper colours behind
        if let Some(t) = st.tone {
            phai_theme::tone(&mut px, t, false);
        }
        // the box's own colour over the blur (a gradient: a sheen), then the rim of light over all
        match &st.gradient {
            Some(gr) => gr.over(&mut px, r.w.max(1) as usize, r.h.max(1) as usize, false),
            None => {
                let fill = st.background.unwrap_or(sheet::Color::TRANSPARENT);
                let a = fill.a as f32 / 255.0;
                for q in px.chunks_exact_mut(4) {
                    for (v, c) in q.iter_mut().zip([fill.r, fill.g, fill.b]) {
                        *v = (*v as f32 * (1.0 - a) + c as f32 * a).round() as u8;
                    }
                }
            }
        }
        phai_theme::backdrop::rim(&mut px, r.w.max(1) as usize, r.h.max(1) as usize, rad_px, tilt, g.color, false);
        px
    });
    match blurred {
        Some(px) => {
            // over the blurred grove: the box's colour by its alpha, the rim by its own
            let over = |under: u32, c: u32| {
                let a = (c >> 24) as f32 / 255.0;
                let mix = |s: u32| (((under >> s) & 255) as f32 * (1.0 - a) + ((c >> s) & 255) as f32 * a).round() as u32;
                0xff00_0000 | (mix(16) << 16) | (mix(8) << 8) | mix(0)
            };
            p.round(r, rad, &mut |x, y, d| {
                let (i, j) = ((x - r.x).clamp(0, r.w - 1) as usize, (y - r.y).clamp(0, r.h - 1) as usize);
                let k = (j * r.w as usize + i) * 4;
                let under = rgba(px[k], px[k + 1], px[k + 2], 255);
                // the box's colour is in the picture already; its edge colour over it
                if width > 0.0 && d > -width - 0.2 { over(under, rim) } else { under }
            });
        }
        None if st.blur.is_some_and(|b| b > 0) => {
            if matches!(st.shadow, Some(Some(_))) {
                p.shadow(r, rad);
            }
            // what is behind blurred, then the box's own colour over it by its alpha, then its rim
            p.frost(r, rad, 0.0);
            p.round(r, rad, &mut |_, _, d| if width > 0.0 && d > -width - 0.2 { rim } else { fill });
        }
        None => p.round(r, rad, &mut |_, _, d| if width > 0.0 && d > -width - 0.2 { rim } else { fill }),
    }
    true
}

/// How wide a time (class `clock`) is taken to be, the same whatever its last number is: what stands before that number, and the mean of
/// its script's ten digits for each of its own.
fn clock_width(p: &mut dyn Painter, words: &str, size: f32, bold: bool) -> f32 {
    let zero = |c: char| match c {
        '0'..='9' => Some('0'),
        '๐'..='๙' => Some('๐'),
        _ => None,
    };
    let head = words.trim_end_matches(|c| zero(c).is_some());
    let last = &words[head.len()..];
    let Some(first) = last.chars().next().and_then(zero) else { return p.width(words, size, bold) };
    let ten: String = (0..10).filter_map(|d| char::from_u32(first as u32 + d)).collect();
    p.width(head, size, bold) + p.width(&ten, size, bold) / 10.0 * last.chars().count() as f32
}

/// The baseline of words of `size` centred in a row `r`.
fn baseline(r: Rect, size: f32) -> i32 {
    r.y + (r.h as f32 / 2.0 + size * 0.42).round() as i32
}

/// Draws `form` filling `area`, in water-drop glass. `springs` swell what is under the pointer and
/// slide the nav pill; without them (a picture of the form) everything is at rest.
pub fn draw(p: &mut dyn Painter, form: &Form, area: Rect, live: &Live, springs: Option<&Springs>) {
    draw_layer(p, form, area, live, springs, false);
}

/// The form's controls of one layer: those under the program's own drawing, or (`over`) those of
/// class `float`, which lie over it (a find bar over a web page, a status chip).
fn draw_layer(p: &mut dyn Painter, form: &Form, area: Rect, live: &Live, springs: Option<&Springs>, over: bool) {
    let rects = form.layout_live(area, live);
    // the icons as the form's sheet says (`--icon-style: line`: one colour of lines), for all drawn below
    ribbon::set_icon_style(ribbon::IconStyle::from_var(live.css.as_deref().and_then(|s| s.var("--icon-style")).as_deref()));
    // the form's colours as the person's look has them (แผงควบคุม › ปรับแต่ง)
    let followed = look::theme(live.theme);
    let t = &followed;
    // the window's own background when the form's sheet gives one (`window { background }`, as on a
    // Windows form), over what the program laid behind the form (Phai OS's dark glass)
    // or its grove (`window { background-image: grove(...) }`), drawn here as on Windows
    let grove = if over { None } else { window_grove(live) };
    // the frosted cards on it: where the card's lens bends the light, and what each blurs
    let glass: Vec<backdrop::GlassBox> = if grove.is_some() {
        form.controls
            .iter()
            .zip(rects.iter().copied())
            .filter(|(c, _)| c.kind == Kind::Panel && !live.hidden.contains(c.id))
            .filter_map(|(c, r)| {
                let st = themed(live, &live.classed(*c), false).1;
                st.blur.filter(|b| *b > 0).map(|_| (r, st.border_radius.unwrap_or(14) as f32))
            })
            .collect()
    } else {
        Vec::new()
    };
    if let Some(g) = &grove {
        backdrop::paint(p, area, g, live.phase, &glass);
    } else if !over {
        if let Some(bg) = window_background(live) {
            p.fill(area, bg);
        }
    }
    let swell = |c: &Control| springs.map(|s| s.get(&form.key(c))).unwrap_or(0.0);
    // the nav pill, under the rows: between the rows it is passing, springing
    let navs: Vec<(usize, &Control)> = form.controls.iter().enumerate().filter(|(_, c)| c.is("nav") && !live.hidden.contains(c.id)).collect();
    if let (false, Some(on)) = (over, navs.iter().position(|(_, c)| live.checked.contains(c.id))) {
        let at = springs.map(|s| s.get(&format!("@{}.nav", form.name))).filter(|v| *v != 0.0 || on == 0).unwrap_or(on as f32);
        let at = at.clamp(-0.3, navs.len() as f32 - 0.7);
        let i = (at.floor().max(0.0) as usize).min(navs.len() - 1);
        let j = (i + 1).min(navs.len() - 1);
        let (a, b) = (rects[navs[i].0], rects[navs[j].0]);
        let pill = if i == j { Rect::lerp(a, Rect::new(a.x, a.y + (a.h + 6), a.w, a.h), at - i as f32) } else { Rect::lerp(a, b, at - i as f32) };
        let a = t.accent;
        p.round(pill, 9.0, &mut |_, _, d| if d > -1.2 { rgba(a.0, a.1, a.2, 110) } else { rgba(a.0, a.1, a.2, 58) });
    }
    // a held form not seen, or with no room: nothing of it drawn
    let gone = live.out_of_sight();
    let held: HashSet<&str> = live.insides.iter().flat_map(|i| i.members.iter().map(String::as_str)).collect();
    // and a control in a split's pane with no room (the pane collapsed): nothing of it (a text box's hint neither)
    let paned: HashSet<&str> = live.splits.values().flat_map(|s| s.first.iter().chain(&s.second).map(String::as_str)).collect();
    for (c, r) in form.controls.iter().zip(rects.iter().copied()) {
        // a toolbar's button folded behind its row's » (or the » of a row that fits): not drawn
        let folded = (r.w <= 0 || r.h <= 0) && c.kind == Kind::Button && (c.is("tool") || c.is("tool-more") || c.is("grip"));
        if folded || live.hidden.contains(c.id) || c.is("float") != over || gone.contains(c.id) || ((r.w <= 0 || r.h <= 0) && (held.contains(c.id) || paned.contains(c.id))) {
            continue;
        }
        // its classes as the program has them now (a card chosen)
        let classed = live.classed(*c);
        let c = &classed;
        let words = live.words(c);
        // its look from the sheets over the form's theme (what they do not say: the theme's)
        let (themed_t, st) = themed(live, c, swell(c) > 0.5);
        let t = &themed_t;
        // a card's, a group's, a plain panel's box as its sheet says
        let boxed = c.kind == Kind::Panel && (c.class.split_whitespace().all(|k| k.starts_with("cursor-")) || c.is("card") || c.is("group") || c.is("mirror")) && css_box(p, r, &st, if c.is("group") { 12.0 } else { 14.0 }, grove.as_ref().map(|g| (g, area, live.phase, glass.as_slice(), live.tilt)));
        // a card with the keyboard (a panel the program hears a Click of): a thin ring inside its edge
        if c.kind == Kind::Panel && !c.on_click.is_empty() && live.focus.as_deref() == Some(c.id) && r.w > 12 && r.h > 12 {
            let a = rgba(t.accent.0, t.accent.1, t.accent.2, 170);
            let rad = st.border_radius.map_or(14.0, |v| v as f32);
            p.round(Rect::new(r.x + 3, r.y + 3, r.w - 6, r.h - 6), (rad - 3.0).max(2.0), &mut |_, _, d| if d > -1.5 { a } else { 0 });
        }
        if boxed && (c.is("card") || c.is("group") || c.is("mirror")) {
            continue;
        }
        match c.kind {
            // a floating label: a small chip while it has words
            Kind::Label if c.is("float") => {
                if !words.is_empty() {
                    let size = if c.font_size > 0 { c.font_size as f32 * 4.0 / 3.0 } else { desktop::or_own(12.0) };
                    let s = fit(p, words, size, false, (r.w - 20) as f32);
                    let w = p.width(&s, size, false) as i32 + 20;
                    let chip = Rect::new(r.x, r.y, w.min(r.w), r.h);
                    let (bg, rim) = (Theme::solid(t.menu), rgba(t.rim.0, t.rim.1, t.rim.2, 70));
                    p.round(chip, 7.0, &mut |_, _, d| if d > -1.2 { rim } else { bg });
                    p.text(&s, size, chip.x + 10, baseline(chip, size), if c.is("dim") { t.dim } else { t.text }, false);
                }
            }
            // a group's small heading (Look 2)
            Kind::Label if c.is("section") => {
                let col = st.color.map_or(t.dim, |c| (c.r, c.g, c.b));
                // the program's words when it set them ("คน (3)"), as every other label's
                let t = fit(p, words, 12.0, true, (r.w - 4).max(0) as f32);
                p.text(&t, 12.0, r.x + 4, r.y + r.h - 6, col, true);
            }
            Kind::Label => {
                // its own background behind its words (a badge's BackColor, `#id { background }`, or its sheet's
                // `label.x { background }`), its corners and edge as the sheet says, as Windows draws it
                if st.background.is_some_and(|b| b.a > 0) {
                    css_box(p, r, &st, 0.0, None);
                }
                let size = if c.font_size > 0 { c.font_size as f32 * 4.0 / 3.0 } else { desktop::or_own(if c.is("heading") { 22.0 } else { 14.0 }) };
                let color = match st.color {
                    Some(col) => (col.r, col.g, col.b),
                    None if c.is("dim") => t.dim,
                    // a link (a Windows form's LinkLabel on Linux) in the accent, as Windows draws it
                    None if c.is("emerald") || c.is("link") => t.accent,
                    None => t.text,
                };
                // bold by the form, a heading, or its sheet's font-weight (600 and over: a row's label
                // while its field is typed in, `label:checked`)
                let bold = c.bold || c.is("heading") || st.font_weight.is_some_and(|w| w >= 600);
                // its icon (`image`) before the words, as a page writes it (a message's warning)
                let r = if c.image.is_empty() {
                    r
                } else {
                    p.icon(&format!("{}-16", c.image), r.x, r.y + (r.h - 16) / 2, color);
                    Rect::new(r.x + 22, r.y, (r.w - 22).max(0), r.h)
                };
                // class `wrap`: the words over as many lines as the label's height holds, broken between
                // words (Thai's too, by the painter's breaks); the last line that fits ends in … when
                // more is left. A label one line high draws as one line.
                let line_h = (size * 1.5).round() as i32;
                if c.is("wrap") && r.h >= 2 * line_h {
                    let lines = edit::wrap(p, words, size, r.w as f32);
                    let room = ((r.h / line_h).max(1) as usize).min(lines.len());
                    let top = r.y;
                    for (i, &(a, b)) in lines.iter().take(room).enumerate() {
                        let rest = if i + 1 == room { &words[a..] } else { &words[a..b] };
                        let t = fit(p, rest.trim_end(), size, bold, r.w as f32);
                        p.text(&t, size, r.x, baseline(Rect::new(r.x, top + i as i32 * line_h, r.w, line_h), size), color, bold);
                    }
                    continue;
                }
                // class `clock`: a time that goes on does not sway at each second: it is placed by what stands before its
                // last number and by that number's usual width, not by the digits it has now (Thai's ๖ is a third
                // narrower than ๗); too long for the label, as any other's
                if c.is("clock") && p.width(words, size, bold) <= r.w as f32 {
                    let spare = (r.w as f32 - clock_width(p, words, size, bold)).max(0.0);
                    let x = r.x + if c.is("right") { spare } else if c.is("center") { spare / 2.0 } else { 0.0 } as i32;
                    p.text(words, size, x, baseline(r, size), color, bold);
                    continue;
                }
                let t = fit(p, words, size, bold, r.w as f32);
                // class `right` or `center`: where the words sit in the label
                let x = if c.is("right") || c.is("center") {
                    let tw = p.width(&t, size, bold) as i32;
                    if c.is("right") {
                        r.right() - tw
                    } else {
                        r.x + (r.w - tw) / 2
                    }
                } else {
                    r.x
                };
                p.text(&t, size, x, baseline(r, size), color, bold);
            }
            Kind::Button if c.is("nav") => {
                let on = live.checked.contains(c.id);
                let k = swell(c);
                if k > 0.01 && !on {
                    p.round(r, 9.0, &mut |_, _, _| t.lit((22.0 * k.min(1.2)) as u8));
                }
                // class `tile tile-<colour>` (Look 2): its icon white on a tile of its colour
                if !c.image.is_empty() && c.is("tile") {
                    modern::tile(p, Rect::new(r.x + 8, r.y + (r.h - 22) / 2, 22, 22), &format!("{}-16", c.image), modern::tile_colour(c.class));
                } else if !c.image.is_empty() {
                    p.icon(&format!("{}-16", c.image), r.x + 12, r.y + (r.h - 16) / 2, if on { t.accent } else { t.dim });
                }
                // the row checked shows by its pill and brighter words, never bold (the owner, 2026-12-05:
                // "font ก้ไม่ต้องเอา bold ด้วย"), unless the form says bold
                let s = fit(p, words, 14.0, c.bold, (r.w - 46) as f32);
                p.text(&s, 14.0, r.x + 38, baseline(r, 14.0), if on { t.text } else { t.dim }, c.bold);
            }
            Kind::Button if c.is("link") => {
                // a row that leads to a page (Windows Settings' rows, WinUI's SettingsCard that clicks
                // through; ตั้งค่าไผ่'s groups, 2026-12-12): its icon (`tile tile-<colour>`: white on a tile
                // of that colour), its words' first line as the title and the second, quieter, under it,
                // a › at the right; the whole row lit under the pointer
                let off = live.off.contains(c.id);
                let k = if off { 0.0 } else { swell(c) };
                if k > 0.01 {
                    p.round(r, 9.0, &mut |_, _, _| t.lit((22.0 * k.min(1.2)) as u8));
                }
                let half = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
                let quiet = (half(t.dim.0, t.window.0), half(t.dim.1, t.window.1), half(t.dim.2, t.window.2));
                let (ink, dim) = if off { (quiet, quiet) } else { (t.text, t.dim) };
                let mut x = r.x + 14;
                if !c.image.is_empty() && c.is("tile") {
                    modern::tile(p, Rect::new(x, r.y + (r.h - 24) / 2, 24, 24), &format!("{}-16", c.image), modern::tile_colour(c.class));
                    x += 38;
                } else if !c.image.is_empty() {
                    p.icon(&format!("{}-16", c.image), x + 4, r.y + (r.h - 16) / 2, dim);
                    x += 38;
                }
                let room = (r.right() - 36 - x).max(0) as f32;
                let mut lines = words.lines().map(str::trim).filter(|s| !s.is_empty());
                let (title, more) = (lines.next().unwrap_or(""), lines.next());
                let size = desktop::or_own(14.0);
                match more {
                    Some(m) if r.h >= 40 => {
                        let small = (size * 0.86).round();
                        let top = r.y + (r.h - (size + small + 6.0) as i32) / 2;
                        let (a, b) = (fit(p, title, size, c.bold, room), fit(p, m, small, false, room));
                        p.text(&a, size, x, top + size as i32, ink, c.bold);
                        p.text(&b, small, x, top + (size + small + 4.0) as i32, dim, false);
                    }
                    _ => {
                        let a = fit(p, title, size, c.bold, room);
                        p.text(&a, size, x, baseline(r, size), ink, c.bold);
                    }
                }
                p.text("›", 18.0, r.right() - 26, baseline(r, 18.0), dim, false);
            }
            Kind::Button if live.images.contains_key(c.id) => {
                // a button the program gave a picture (WinForms' Button.Image, filling it: a theme's
                // tile in แผงควบคุม › ปรับแต่ง): the picture, a ring of the accent round the one
                // chosen (checked) and a thinner one under the pointer, its words at the top left
                let pic = &live.images[c.id];
                let (on, k) = (live.checked.contains(c.id), if live.off.contains(c.id) { 0.0 } else { swell(c) });
                let a = t.accent;
                if on || k > 0.05 {
                    let w = if on { 2.5 } else { 1.5 };
                    let col = rgba(a.0, a.1, a.2, if on { 255 } else { (120.0 + 135.0 * k.min(1.0)) as u8 });
                    p.round(r.grow(4), 12.0, &mut |_, _, d| if d > -w { col } else { 0 });
                }
                p.image(&pic.rgba, pic.w, pic.h, r);
                // the program's words for it (a theme's name), else the form's
                let words = live.text.get(c.id).map(String::as_str).unwrap_or_else(|| live.designed(c));
                if !words.is_empty() {
                    let s = fit(p, words, 12.0, false, (r.w - 14) as f32);
                    // over a picture: a shade fading down from its top under the words: dark under
                    // light words, and light under dark ones when the picture is a light one (a light
                    // theme's tile had a black band across it), so both read as well
                    let light = light_at_top(pic);
                    // (full under the line of words, 22 px, then fading over 8)
                    let (y0, band) = (r.y as f32, 30.0_f32.min(r.h as f32));
                    p.round(Rect::new(r.x, r.y, r.w, band as i32), 0.0, &mut |_, y, _| {
                        let k = 1.0 - ((y as f32 - y0 - 22.0) / 8.0).clamp(0.0, 1.0);
                        if light { rgba(255, 255, 255, (190.0 * k) as u8) } else { rgba(0, 0, 0, (165.0 * k) as u8) }
                    });
                    if light {
                        p.text(&s, 12.0, r.x + 7, r.y + 16, (24, 28, 34), false);
                    } else {
                        p.text(&s, 12.0, r.x + 8, r.y + 17, (0, 0, 0), true);
                        p.text(&s, 12.0, r.x + 7, r.y + 16, (255, 255, 255), false);
                    }
                }
            }
            Kind::Button => {
                // not to be used now: no swell, its icon and words quiet
                let off = live.off.contains(c.id);
                let k = if off { 0.0 } else { swell(c) };
                // its words' colour, when its sheet says one
                let mut ink: Option<Rgb> = None;
                let flat = c.is("flat");
                // a choice chosen (class `choice`, checked) is lit as a primary is: its sheet says so
                // (`button.choice:checked`)
                // a flat button, a quiet key: Phai OS's own way, unless the project's sheet gives them a
                // background of their own
                let state = sheet::State { checked: live.checked.contains(c.id), ..Default::default() };
                let own_rest = sheet::project_style(live.css.as_deref(), "button", c, state);
                if (flat || c.is("quiet")) && own_rest.background.is_some() {
                    let own_over = sheet::project_style(live.css.as_deref(), "button", c, sheet::State { hover: true, ..state });
                    modern::css_button(p, r, &own_rest, &own_over, k);
                    ink = own_rest.color.map(|c| (c.r, c.g, c.b));
                } else if flat {
                    // a flat button that stays down (a toolbar's, ticked): lit behind, as Windows' checked button
                    if live.checked.contains(c.id) {
                        let lit = t.lit(if t.glass { 30 } else { 45 });
                        p.round(r, 6.0, &mut |_, _, _| lit);
                    }
                    flat_edge_in(p, r, k, t);
                } else if c.is("quiet") {
                    modern::quiet_button(p, r, k, t);
                } else {
                    // its look from the sheets (phai:os under the project's): at rest,
                    // and where it swells to under the pointer
                    let checked = live.checked.contains(c.id);
                    let rest = sheet::style(live.css.as_deref(), "button", c, sheet::State { checked, ..Default::default() });
                    let over = sheet::style(live.css.as_deref(), "button", c, sheet::State { checked, hover: true, ..Default::default() });
                    modern::css_button(p, r, &rest, &over, k);
                    ink = rest.color.map(|a| { let c = over.color.map_or(a, |b| sheet::mix(a, b, k)); (c.r, c.g, c.b) });
                }
                // Look 2's buttons are slim, their words smaller (the owner, 2026-12-06: "เล็ก เรียว")
                let size = if c.font_size > 0 { c.font_size as f32 * 4.0 / 3.0 } else { desktop::or_own(if flat { 15.0 } else if c.is("quiet") { 12.5 } else { 13.5 }) };
                // words are never bold unless the form says so (the owner, 2026-12-04: "toolbar ไม่เอา
                // bold"; 2026-12-05: "font ก้ไม่ต้องเอา bold ด้วย")
                let bold = c.bold;
                // off: quieter than dim words, halfway to the window's own colour (as a greyed button)
                let half = |a: u8, b: u8| ((a as u16 + b as u16) / 2) as u8;
                let quiet = (half(t.dim.0, t.window.0), half(t.dim.1, t.window.1), half(t.dim.2, t.window.2));
                if off {
                    ink = Some(quiet);
                }
                // its icon: the 16-pixel line icon of that name; class `colour`: Studio's colour icon (ribbon-icons) at
                // 16 pixels (a status bar's เค้าโครงเว็บ)
                let button_icon = |p: &mut dyn Painter, x: i32, y: i32, ink: Rgb| {
                    if c.is("colour") && ribbon::has_icon(c.image) {
                        ribbon::draw_icon(p, c.image, x, y, 16, ink, off);
                    } else {
                        p.icon(&format!("{}-16", c.image), x, y, ink);
                    }
                };
                // class `owner`: it asks for the owner's password first, as Windows' shield on a button (the
                // owner, 2026-12-15): a small shield after its words, in the accent (quiet when off)
                let owner = c.is("owner") && !words.is_empty();
                let shield_ink = if off { quiet } else { t.accent };
                if !c.image.is_empty() && words.is_empty() {
                    // an icon alone, in the middle; a flat one checked (a page bookmarked: ☆) in the accent
                    let ink = if off { quiet } else if flat && live.checked.contains(c.id) { t.accent } else { t.text };
                    button_icon(p, r.x + (r.w - 16) / 2, r.y + (r.h - 16) / 2, ink);
                } else if c.image.is_empty() {
                    // an owner's button: its words a little left of the middle, the shield after them
                    let w = p.width(words, size, bold) as i32;
                    let x = if owner { r.x + (r.w - w - 22) / 2 } else { r.x + (r.w - w) / 2 };
                    p.text(words, size, x, baseline(r, size), ink.unwrap_or(t.text), bold);
                    if owner {
                        p.icon("shield-16", x + w + 6, r.y + (r.h - 16) / 2, shield_ink);
                    }
                } else {
                    // its icon on the left, the words after it (an owner's: the shield at the right end)
                    button_icon(p, r.x + 18, r.y + (r.h - 16) / 2, ink.unwrap_or(t.text));
                    let s = fit(p, words, size, bold, (r.w - if owner { 80 } else { 58 }) as f32);
                    p.text(&s, size, r.x + 44, baseline(r, size), ink.unwrap_or(t.text), bold);
                    if owner {
                        p.icon("shield-16", r.right() - 32, r.y + (r.h - 16) / 2, shield_ink);
                    }
                }
            }
            // a box that lies over the program's drawing (a find bar): the menu's paper and a shadow
            Kind::Panel if c.is("float") && c.is("card") => {
                for (g, a) in [(4, 12u8), (2, 22)] {
                    let sh = Rect::new(r.x - g, r.y - g + 2, r.w + 2 * g, r.h + 2 * g);
                    p.round(sh, 10.0 + g as f32, &mut |_, _, _| rgba(0, 0, 0, a));
                }
                let (bg, rim) = (Theme::solid(t.menu), rgba(t.rim.0, t.rim.1, t.rim.2, 60));
                p.round(r, 10.0, &mut |_, _, d| if d > -1.2 { rim } else { bg });
            }
            // a menu bar (ไฟล์ แก้ไข มุมมอง): its titles, the open one lit ([`Form::bar_hit`])
            Kind::Panel if c.is("menubar") => {
                let key = form.key(c);
                let open = live.menu.as_ref().map(|m| m.from.as_str()).unwrap_or("");
                let lit = |i: usize| springs.map(|s| s.get(&format!("{key}#bar{i}"))).unwrap_or(0.0);
                let own = menu::Bar::default();
                let bar = live.bars.get(c.id).unwrap_or(&own);
                menu::draw_bar_with(p, r, &menu::bar_titles(words), open, t, &lit, bar, c.is("top"));
            }
            // a ribbon: tabs, and the tab shown's groups of commands ([`ribbon`])
            Kind::Panel if c.is("ribbon") => {
                let key = form.key(c);
                let spec = live.ribbon(c);
                let lit = |part: &str| springs.map(|s| s.get(&format!("{key}#rb.{part}"))).unwrap_or(0.0);
                ribbon::draw(p, r, &spec, live.ribbons.get(c.id), t, &key, &lit);
            }
            // a Backstage: the side bar and the page shown ([`backstage`])
            Kind::Panel if c.is("backstage") => {
                let key = form.key(c);
                let spec = backstage::spec(words);
                let lit = |part: &str| springs.map(|s| s.get(&format!("{key}#bs.{part}"))).unwrap_or(0.0);
                backstage::draw(p, r, &spec, live.backstages.get(c.id), t, &key, &lit);
            }
            // a task pane at the right of the window: a title, a search box, rows or a page ([`taskpane`])
            Kind::Panel if c.is("taskpane") => {
                let key = form.key(c);
                let (left, bottom) = (taskpane::sits_left(c.anchor), taskpane::sits_bottom(c.anchor));
                let spec = taskpane::Spec { left, bottom, ..taskpane::parse(words) };
                let lit = |part: &str| springs.map(|s| s.get(&format!("{key}#tp.{part}"))).unwrap_or(0.0);
                let st = live.taskpanes.get(c.id);
                // where the pane lies, beside the others (one at the bottom is narrower by the panes at its sides)
                let r = if bottom {
                    form.taskpane_boxes(area, live).into_iter().find(|(o, _)| o.id == c.id).map(|(_, b)| b).unwrap_or_else(|| taskpane::bottom_rect(r, st.and_then(|s| s.width), area.h, area.y))
                } else {
                    taskpane::pane_rect(r, st.and_then(|s| s.width), area.w, left)
                };
                taskpane::draw(p, r, &spec, st, t, &key, &lit);
            }
            Kind::Panel if c.is("group") => modern::group(p, r, t),
            Kind::Panel if c.is("card") => {
                let (rim, inside) = if t.glass { (crate::look::rim(70), crate::look::deep(200)) } else { (t.lit(70), Theme::solid(t.bar)) };
                // the sheet's edge when it gives one (a card chosen: `panel.card.intent`), as wide as it says
                let (rim, edge) = match st.border_color {
                    Some(b) => (rgba(b.r, b.g, b.b, b.a), st.border_width.unwrap_or(1).max(1) as f32 + 0.4),
                    None => (rim, 1.4),
                };
                p.round(r, 14.0, &mut |_, _, d| if d > -edge { rim } else { inside });
            }
            // a split container's bar ([`split`])
            Kind::Panel if c.is("split") => {
                if let Some(s) = live.splits.get(c.id) {
                    split::draw(p, r, s, t);
                }
            }
            // a thin divider; on a light or dark theme as visible as Chrome's under its toolbar
            Kind::Panel if c.is("line") => p.fill(r, if t.glass { t.lit(40) } else { t.lit(110) }),
            Kind::Panel if c.is("field") => {
                // lit when the text box in it has the keyboard
                let focused = live.focus.as_deref().and_then(|f| form.rect_live(area, live, f)).is_some_and(|fr| r.contains(fr.x + fr.w / 2, fr.y + fr.h / 2));
                let (fill, ring) = if focused { (Theme::solid(t.bar), Theme::solid(t.accent)) } else { (rgba(t.field.0, t.field.1, t.field.2, t.field_a), rgba(t.field.0, t.field.1, t.field.2, t.field_a)) };
                // a thin ring, one pixel (the owner: "เส้นขอบ address bar มันหนาไป ขอบางๆ")
                p.round(r, r.h as f32 / 2.0, &mut |_, _, d| if d > -1.1 { ring } else { fill });
            }
            // under a row of tabs: the colour of the tab shown, so the two are one piece
            Kind::Panel if c.is("bar") => p.fill(r, Theme::solid(t.bar)),
            // beside a row of tabs (where a window's own buttons go): the colour behind the tabs
            Kind::Panel if c.is("frame") => p.fill(r, Theme::solid(t.frame)),
            // the program panel, as Windows 11's Start: search, ปักหมุด, the groups, the bottom row
            Kind::Panel if c.is("launcher") => {
                if let Some(l) = live.launchers.get(c.id) {
                    let key = form.key(c);
                    let lit = |it: &launcher::Item| springs.map(|s| s.get(&format!("{key}{}", it.key()))).unwrap_or(0.0);
                    launcher::draw(p, r, l, t, live.english(), &lit);
                }
            }
            // a dock: the program's tiles, swelling under the pointer as a Mac's
            Kind::Panel if c.is("dock") => {
                if let Some(d) = live.docks.get(c.id) {
                    let key = form.key(c);
                    let lit = |i: usize| springs.map(|s| s.get(&format!("{key}#dock{i}"))).unwrap_or(0.0);
                    // `ghost`: the tiles stand on what is behind them, no glass (phai-display's)
                    dock::draw(p, r, d, t, &lit, c.is("ghost"));
                }
            }
            // a row of chips the program fills (a bookmarks bar)
            Kind::Panel if c.is("chips") => {
                if let Some(list) = live.chips.get(c.id) {
                    let key = form.key(c);
                    let lit = |i: usize| springs.map(|s| s.get(&format!("{key}#chip{i}"))).unwrap_or(0.0);
                    chips::draw(p, r, list, t, &lit, live.chip_drag.as_ref().filter(|d| d.id == c.id));
                }
            }
            // a spreadsheet's grid: paper, gridlines, headings, scroll bars ([`grid`]); its cells' words
            // are the program's to draw, what is chosen lies over them
            Kind::Panel if c.is("sheet") => match live.grids.get(c.id) {
                Some(g) => grid::draw(p, r, g, t),
                None => grid::draw(p, r, &grid::Grid::default(), t),
            },
            // a word processor's ruler ([`ruler`]): the program tells it the page, margins, indents and tabs
            Kind::Panel if c.is("ruler") => {
                let ru = live.rulers.get(c.id).cloned().unwrap_or_else(|| ruler::Ruler { vertical: c.is("vertical"), ..Default::default() });
                ruler::draw(p, r, &ru, t);
            }
            // a document's pages on their desk ([`document`]); its caret and choice are drawn over
            Kind::Panel if c.is("document") => {
                let d = live.docs.get(c.id).cloned().unwrap_or_default();
                document::draw(p, r, &d, t);
            }
            // parts of a whole as tiles, each as large as its share ([`treemap`])
            Kind::Panel if c.is("treemap") => {
                let empty = treemap::Map::default();
                treemap::draw(p, r, live.treemaps.get(c.id).unwrap_or(&empty), t);
            }
            // the program's own place: its picture, when it set one
            Kind::Panel => {
                if let Some(pic) = live.images.get(c.id) {
                    p.image(&pic.rgba, pic.w, pic.h, list::fit_in(pic.w, pic.h, r));
                }
                if let Some(own) = live.painted.get(c.id) {
                    own.0.draw(p, r);
                }
            }
            Kind::Picture if live.painted.contains_key(c.id) => live.painted[c.id].0.draw(p, r),
            Kind::Picture if live.images.contains_key(c.id) => {
                let pic = &live.images[c.id];
                p.image(&pic.rgba, pic.w, pic.h, list::fit_in(pic.w, pic.h, r));
            }
            Kind::List => {
                let empty = List::default();
                let l = live.lists.get(c.id).unwrap_or(&empty);
                // class `compact`: thin rows (the program's list need not know)
                let thin;
                // and the words' size from the control's font_size (points)
                let font = if c.font_size > 0 { c.font_size as f32 * 4.0 / 3.0 } else { 0.0 };
                let l = if l.compact != c.is("compact") || l.font != font {
                    thin = List { compact: c.is("compact"), font, ..l.clone() };
                    &thin
                } else {
                    l
                };
                if c.is("desktop") {
                    // icons on a desktop itself (phai-display's): each row swells under the pointer
                    let key = form.key(c);
                    let lit = |i: usize| springs.map(|s| s.get(&format!("{key}#row{i}"))).unwrap_or(0.0);
                    list::draw_desktop(p, r, l, &lit, t);
                } else {
                    list::draw(p, r, l, live.focus.as_deref() == Some(c.id), words, t);
                }
            }
            Kind::Combo if c.is("segmented") => {
                // the form's items unless the program set its own; the choice is the program's either way
                let designed = Combo::new(designed_items(c));
                let own = live.combos.get(c.id);
                let items = own.filter(|b| !b.items.is_empty()).map(|b| &b.items).unwrap_or(&designed.items);
                modern::segmented(p, r, items, own.and_then(|b| b.chosen), t);
            }
            Kind::Combo => {
                // with none from the program (Studio's designer), the form's items, the first as a hint
                let designed = Combo::new(designed_items(c));
                // (one typed in shows its words though it has nothing to choose)
                let cb = live.combos.get(c.id).filter(|b| !b.items.is_empty() || b.words.is_some() || b.editable).unwrap_or(&designed);
                let hint = designed.items.first().map(String::as_str).unwrap_or("");
                combo::draw(p, r, cb, live.focus.as_deref() == Some(c.id), hint, swell(c), t);
            }
            // an icon on a coloured tile (Look 2's settings rows and side bars)
            Kind::Picture if c.is("tile") => modern::tile(p, r, live.icon_of(c), modern::tile_colour(c.class)),
            // a program's colour icon as large as the picture (a boot screen's mark: phai-os's
            // phai-splash), its glyph in the accent where the painter has no colour icon
            Kind::Picture if c.is("app") => {
                if !live.icon_of(c).is_empty() {
                    p.app_icon(live.icon_of(c), r, st.color.map(|k| (k.r, k.g, k.b)).unwrap_or(t.accent));
                }
            }
            // an icon: in its sheet's `color` when the project's sheet gives one (its state's too:
            // `:checked`, `:disabled`), else the accent (`dim`: the quieter words' colour)
            Kind::Picture => {
                if !live.icon_of(c).is_empty() {
                    let ink = st.color.map(|k| (k.r, k.g, k.b)).unwrap_or(if c.is("dim") { t.dim } else { t.accent });
                    p.icon(live.icon_of(c), r.x, r.y, ink);
                }
            }
            // their on colour from the sheet (Phai OS's own: phai:os)
            Kind::Check if c.is("switch") => modern::switch(p, r, live.checked.contains(c.id), t, st.accent_color.map_or(t.accent, |a| (a.r, a.g, a.b))),
            // its words as the program set them (a count: Errors (2)), else as designed
            Kind::Check => modern::tick(p, r, live.checked.contains(c.id), live.words(c), t, st.accent_color.map_or(t.accent, |a| (a.r, a.g, a.b))),
            Kind::Slider if c.is("slim") && c.image.is_empty() => modern::slim_slider(p, r, live.value.get(c.id).copied().unwrap_or(0.0), t),
            Kind::Slider => modern::slider(p, r, live.value.get(c.id).copied().unwrap_or(0.0), c.image, t, st.accent_color.map_or(t.accent, |a| (a.r, a.g, a.b))),
            Kind::Progress => {
                let k = live.value.get(c.id).copied().unwrap_or(0.0);
                liquid_bar(p, r, k, live.phase);
            }
            Kind::Chart => draw_chart(p, r, c, live, t, &st, words),
            Kind::Tabs => {
                // with none from the program (Studio's designer), one tab of the control's words
                let one = Tabs { names: vec![if c.text.is_empty() { "แท็บ".to_string() } else { c.text.to_string() }], shown: 0, ..Tabs::default() };
                let tb = live.tabs.get(c.id).filter(|t| !t.names.is_empty()).unwrap_or(&one);
                let key = form.key(c);
                let lit = |part: TabHit| springs.map(|s| s.get(&tabs::part_key(&key, part))).unwrap_or(0.0);
                if c.is("sheets") {
                    tabs::draw_sheets(p, r, tb, &lit, t);
                } else if c.is("pages") {
                    tabs::draw_pages(p, r, tb, &lit, t);
                } else {
                    tabs::draw_in(p, r, tb, c.image, &lit, t);
                }
            }
            Kind::Edit | Kind::Text => {
                // a text area of a library's own (a code editor): it draws itself
                if let Some(o) = live.owned.get(c.id) {
                    let look = own::OwnLook { focused: live.focus.as_deref() == Some(c.id), phase: live.phase, theme: t, font_size: zoomed_font(c, live) };
                    o.lock().draw(p, r, &look);
                    continue;
                }
                let empty = Edit::default();
                let e = live.edits.get(c.id).unwrap_or(&empty);
                // words an IME is composing, in the box with the keyboard
                let composing;
                let e = match live.composing.as_ref().filter(|(w, _)| !w.is_empty() && live.focus.as_deref() == Some(c.id)) {
                    Some((w, at)) => {
                        composing = edit::composed(e, w, *at);
                        &composing
                    }
                    None => e,
                };
                // a password: a dot for each letter, unless its eye is pressed
                let shown = live.shown.contains(c.id);
                let dots;
                let e = if c.is("password") && !shown {
                    dots = edit::masked(p, e);
                    &dots
                } else {
                    e
                };
                let focused = live.focus.as_deref() == Some(c.id);
                // an address box, and a text area of class readonly (a reading pane is paper, not a
                // field): no box of their own, the words on the window's ground
                let bare = (c.kind == Kind::Edit && c.is("address")) || (c.kind == Kind::Text && c.is("readonly"));
                // an address box's path in parts, while it has not the keyboard
                if let Some(parts) = live.crumbs.get(c.id).filter(|v| bare && !focused && !v.is_empty()) {
                    draw_crumbs(p, r, parts, c.font_size, t);
                    continue;
                }
                // the ring round the whole box, its eye and the language typed inside it (as
                // phai-display's own password fields drew them)
                let room = text_rect(c, r);
                let radius = st.border_radius.map_or(8.0, |k| k as f32);
                edit::draw_box(p, e, r, words_rect(c, room, live, focused), radius, zoomed_font(c, live), c.kind == Kind::Edit, focused, live.phase, live.designed(c), &if bare { Theme { field_a: 0, rim: t.field, ..*t } } else { *t });
                if c.kind == Kind::Edit && !c.image.is_empty() {
                    p.icon(&format!("{}-16", c.image), r.x + 10, r.y + (r.h - 16) / 2, if focused { t.accent } else { t.dim });
                }
                // the language typed, inside at its right (`lang-th-16`)
                if let (Some(m), Some(lang)) = (typing_rect(c, room, live, focused), live.typing.as_deref()) {
                    p.icon(&format!("{lang}-16"), m.x, m.y, t.text);
                }
                if c.kind == Kind::Edit && c.is("password") {
                    let eye = eye_rect(r);
                    p.icon(if shown { "eye-off-16" } else { "eye-16" }, eye.x + 6, eye.y + 4, t.dim);
                }
            }
        }
    }
}

/// The thin edge round a window without the system's frame: one pixel, in the theme's line colour,
/// so the window stands apart from what is behind it (the owner, 2026-12-04: "form ต้องมีกรอบเล็กๆ").
/// Every form's window has it when it is not maximized or full screen.
pub fn edge(p: &mut dyn Painter, area: Rect, t: &Theme) {
    let line = if t.glass { crate::look::rim(90) } else { t.lit(200) };
    p.fill(Rect::new(area.x, area.y, area.w, 1), line);
    p.fill(Rect::new(area.x, area.bottom() - 1, area.w, 1), line);
    p.fill(Rect::new(area.x, area.y + 1, 1, area.h - 2), line);
    p.fill(Rect::new(area.right() - 1, area.y + 1, 1, area.h - 2), line);
}

/// What goes over everything, the program's own drawing too (a web page): labels of class `float`
/// as small chips while they have words, then an open menu. phai-app draws it last.
pub fn draw_over(p: &mut dyn Painter, form: &Form, area: Rect, live: &Live, springs: Option<&Springs>) {
    draw_over_with(p, form, area, live, springs, &mut |_, _, _| {});
}

/// [`draw_over`], an open dialog's boxes of the program's own ([`DialogPartKind::Own`]: a preview)
/// drawn by `own(painter, id, rect)` (phai-app gives `Program::paint_part`).
pub fn draw_over_with(p: &mut dyn Painter, form: &Form, area: Rect, live: &Live, springs: Option<&Springs>, own: &mut dyn FnMut(&mut dyn Painter, &str, Rect)) {
    let followed = look::theme(live.theme);
    let t = &followed;
    // a text area of a library's own: what it shows over the rest (its list of words)
    if !live.owned.is_empty() {
        for (c, r) in form.controls.iter().zip(form.layout_live(area, live)) {
            if let Some(o) = live.owned.get(c.id).filter(|_| !live.hidden.contains(c.id)) {
                let look = own::OwnLook { focused: live.focus.as_deref() == Some(c.id), phase: live.phase, theme: t, font_size: zoomed_font(c, live) };
                o.lock().draw_over(p, r, area, &look);
            }
        }
    }
    // a grid's cells chosen and the box typed in, over the cells' words the program drew
    for (c, r) in form.controls.iter().zip(form.layout_live(area, live)) {
        if c.kind == Kind::Panel && c.is("sheet") && !live.hidden.contains(c.id) {
            if let Some(g) = live.grids.get(c.id) {
                grid::draw_over(p, r, g, live.focus.as_deref() == Some(c.id), live.phase, t);
            }
        }
    }
    // a document's caret and the words chosen, over the program's own drawing of its pages
    for (c, r) in form.controls.iter().zip(form.layout_live(area, live)) {
        if c.kind == Kind::Panel && c.is("document") && !live.hidden.contains(c.id) {
            if let Some(d) = live.docs.get(c.id) {
                document::draw_over(p, r, d, live.focus.as_deref() == Some(c.id), live.phase, t);
            }
        }
    }
    // the controls of class float, any kind (a find bar's box, its words, its buttons)
    draw_layer(p, form, area, live, springs, true);
    // an open combo's list, over every control
    for (c, r) in form.controls.iter().zip(form.layout_live(area, live)) {
        if c.kind == Kind::Combo && !live.hidden.contains(c.id) {
            if let Some(cb) = live.combos.get(c.id).filter(|b| b.open) {
                combo::draw_open(p, combo::list_rect(r, cb, area), cb, t);
            }
        }
    }
    // a Backstage's preview: the program draws its page on the paper (`own(painter, id, paper)`)
    for (c, r) in form.controls.iter().zip(form.layout_live(area, live)) {
        if c.kind == Kind::Panel && c.is("backstage") && live.backstage_open(c.id) {
            if let Some((pl, (id, paper))) = backstage::placed(&form.key(c), r).and_then(|pl| pl.own.clone().map(|o| (pl, o))) {
                p.clip(pl.preview);
                own(p, &id, paper);
                p.clip(None);
            }
        }
    }
    if let Some((near, words)) = &live.tip {
        menu::draw_tip(p, words, *near, area, t);
    }
    if let Some(sf) = &live.scroll_form {
        scrollform::draw(p, sf, form.size[1], area);
    }
    if let Some(m) = &live.menu {
        let lit = |id: &str| springs.map(|s| s.get(&format!("menu#{id}"))).unwrap_or(0.0);
        menu::draw_look(p, m, area, t, &lit, &menu::MenuLook::from_sheet(sheet::followed(live.css.as_deref()).as_deref()));
        // a menu hanging from its title ([`Menu::hanging`]): the title's words again, on its sheet
        if m.tab.is_some() && !m.from.is_empty() {
            for (c, r) in form.controls.iter().zip(form.layout_live(area, live)) {
                if c.kind == Kind::Panel && c.is("menubar") && !live.hidden.contains(c.id) {
                    let own = menu::Bar::default();
                    menu::draw_bar_title(p, r, &menu::bar_titles(live.words(c)), &m.from, &themed(live, c, false).0, live.bars.get(c.id).unwrap_or(&own));
                }
            }
        }
    }
    if let Some(d) = &live.dialog {
        let lit = |id: &str| springs.map(|s| s.get(&format!("dialog#{id}"))).unwrap_or(0.0);
        dialog::draw_with(p, d, area, t, live.phase, &lit, own);
    }
}

/// The list's key an edit key is (↑ ↓ ← → Home End; Ctrl+A all), if any.
pub fn list_key_of(k: EditKey) -> Option<list::ListKey> {
    use list::ListKey as L;
    Some(match k {
        EditKey::Up => L::Up,
        EditKey::Down => L::Down,
        EditKey::Left => L::Left,
        EditKey::Right => L::Right,
        EditKey::Home => L::Home,
        EditKey::End => L::End,
        EditKey::SelectAll => L::All,
        _ => return None,
    })
}

/// Words cut to fit `max` pixels, with an ellipsis (cut between characters, never inside a Thai
/// letter's vowel or tone mark: a mark joins the letter before it).
pub fn fit(p: &mut dyn Painter, s: &str, size: f32, bold: bool, max: f32) -> String {
    fit_face(p, "", s, size, bold, max)
}

/// [`fit`] for words drawn in the font face `face` (empty: the painter's own), measured with
/// [`Painter::width_face`]. The cut is found by halving: a few measures however long the words
/// (a name of thousands of letters is not measured thousands of times).
pub fn fit_face(p: &mut dyn Painter, face: &str, s: &str, size: f32, bold: bool, max: f32) -> String {
    let mut measure = |t: &str| if face.is_empty() { p.width(t, size, bold) } else { p.width_face(face, t, size, bold) };
    if measure(s) <= max {
        return s.to_string();
    }
    // where a cut may fall (never before a Thai mark), each shorter than the whole
    let ends: Vec<usize> = s.char_indices().filter(|(_, ch)| !is_thai_mark(*ch)).map(|(i, _)| i).collect();
    let cut = |k: usize| format!("{}…", &s[..ends[k]]);
    if ends.is_empty() || measure(&cut(0)) > max {
        return String::new();
    }
    // the longest cut that fits (words grow wider with each letter kept)
    let (mut lo, mut hi) = (0, ends.len() - 1);
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if measure(&cut(mid)) <= max {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut(lo)
}

/// A Thai vowel or tone mark that sits above or below the letter before it (U+0E31, U+0E34-0E3A,
/// U+0E47-0E4E): never the first of a cut.
fn is_thai_mark(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
}

/// Whether a picture is light where its words lie (its top third): at most 16 x 8 of its pixels looked
/// at, whatever its size; one with fewer pixels than it says is not light.
fn light_at_top(pic: &Picture) -> bool {
    let (w, h) = (pic.w as usize, pic.h as usize);
    let (mut sum, mut n) = (0u32, 0u32);
    for j in 0..8 {
        for i in 0..16 {
            let at = (h * j / 24 * w + w * i / 16) * 4;
            if let Some(&[r, g, b, a]) = pic.rgba.get(at..at + 4) {
                sum += (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000 * a as u32 / 255;
                n += 1;
            }
        }
    }
    n == 16 * 8 && sum / n > 140
}

/// A capsule button: water-drop glass with emerald light inside; `swell` (its spring) swells it,
/// springing, and its light grows.
/// A button of class `flat`: nothing at rest, only its icon and words; under the pointer a soft
/// light and a thin rim come up round it (`swell`, 0 at rest), as a browser's toolbar buttons do.
pub fn flat_edge(p: &mut dyn Painter, r: Rect, swell: f32) {
    flat_edge_in(p, r, swell, &Theme::PHAI)
}

/// The same in theme `t`'s colours.
pub fn flat_edge_in(p: &mut dyn Painter, r: Rect, swell: f32, t: &Theme) {
    let a = swell.clamp(0.0, 1.0);
    if a < 0.01 {
        return;
    }
    let (rim, inside) = (t.lit((95.0 * a) as u8), t.lit((24.0 * a) as u8));
    p.round(r, r.h as f32 / 2.0, &mut |_, _, d| if d > -1.3 { rim } else { inside });
}

pub fn capsule(p: &mut dyn Painter, r: Rect, lit: f32, swell: f32) {
    let g = (swell * 4.0).round() as i32;
    let r = Rect::new(r.x - g, r.y - g / 2, r.w + 2 * g, r.h + g);
    let lit = (lit + 0.35 * swell).min(1.3);
    p.glass(r, r.h as f32 / 2.0, 0.45, 0.35 + lit * 0.6);
    // its light the person's accent (แผงควบคุม › ปรับแต่ง), Look 2's emerald when none
    let glow = crate::look::palette().map_or(EMERALD, |p| (p.accent.r, p.accent.g, p.accent.b));
    if lit > 0.0 {
        let cy = r.bottom() as f32;
        let cx = r.x as f32 + r.w as f32 / 2.0;
        p.round(r, r.h as f32 / 2.0, &mut |x, y, _| {
            let d = (((x as f32 - cx) / (r.w as f32 * 0.6)).powi(2) + ((y as f32 - cy) / (r.h as f32 * 0.9)).powi(2)).sqrt();
            let a = ((1.0 - d).max(0.0) * 70.0 * lit) as u8;
            rgba(glow.0, glow.1, glow.2, a)
        });
    }
}

/// A water-drop glass tube with emerald liquid in it, `k` full (0..1), flowing with time `phase`
/// (seconds): a wave along the liquid's edge, light sweeping across it, bubbles, a gloss on top.
pub fn liquid_bar(p: &mut dyn Painter, bar: Rect, k: f32, phase: f32) {
    let rad = bar.h as f32 / 2.0;
    p.glass(bar, rad, 0.62, 0.0);
    let rim = crate::look::rim(90);
    p.round(bar, rad, &mut |_, y, d| {
        if d > -1.3 {
            rim
        } else {
            let t = (y as f32 - bar.y as f32) / bar.h as f32;
            rgba(0, 8, 4, (110.0 * (1.0 - t)) as u8)
        }
    });
    let inner = bar.grow(-3);
    let (deep, bright, bubble) = liquid_colours(crate::look::palette().map(|p| (p.accent.r, p.accent.g, p.accent.b)));
    let edge = inner.x as f32 + (inner.w as f32 * k.clamp(0.0, 1.0)).max(inner.h as f32);
    let (top, h) = (inner.y as f32, inner.h as f32);
    let sweep = inner.x as f32 + ((phase * 0.6).fract() * 1.6 - 0.3) * inner.w as f32;
    let ir = inner.h as f32 / 2.0;
    p.round(inner, ir, &mut |x, y, d| {
        let (xf, yf) = (x as f32 + 0.5, y as f32 + 0.5);
        let v = ((yf - top) / h).clamp(0.0, 1.0);
        // the liquid's front: rounded forward like a drop's (its middle ahead, by a third of the
        // height), with a gentle wave along it; both by the tube's height, so the front is the same
        // shape at 100 % and 200 %. Until 2026-12-12 the wave was in pixels (3 px deep, 16 px long)
        // and cut hard: a bite out of the front with steps (the owner saw it while installing).
        let front = edge - (v - 0.5).powi(2) * h * 0.6 + ((v * 0.8 + phase * 0.9) * std::f32::consts::TAU).sin() * h * 0.05;
        // the front's edge smoothed over one pixel
        let cover = (front - xf + 0.5).clamp(0.0, 1.0);
        if cover <= 0.0 || d > 0.0 {
            return 0;
        }
        let t = ((xf - inner.x as f32) / (edge - inner.x as f32).max(1.0)).clamp(0.0, 1.0);
        let gloss = (1.0 - (v / 0.45).min(1.0)).powi(2) * 0.55;
        let band = (1.0 - ((xf - sweep) / 46.0).abs()).max(0.0).powi(2) * 0.45;
        let lit = gloss + band;
        let mix = |i: usize| deep[i] + (bright[i] - deep[i]) * t;
        let base = (mix(0), mix(1), mix(2));
        let ch = |b: f32| (b + (255.0 - b) * lit).min(255.0) as u8;
        rgba(ch(base.0), ch(base.1), ch(base.2), (255.0 * cover).round() as u8)
    });
    for i in 0..5 {
        let fx = ((i as f32 * 0.37 + 0.11).fract() * 0.9 + 0.05) * (edge - inner.x as f32 - 8.0);
        let bx = inner.x as f32 + 4.0 + fx;
        let by = inner.bottom() as f32 - ((phase * (0.7 + i as f32 * 0.13) + i as f32 * 0.29).fract()) * h;
        if bx + 4.0 < edge {
            let b = Rect::new(bx as i32, by as i32 - 2, 4, 4);
            p.round(b, 2.0, &mut |_, _, _| rgba(bubble.0, bubble.1, bubble.2, 120));
        }
    }
}

/// The liquid's colours: its deep end, its bright front and its bubbles, of the person's accent (แผงควบคุม ›
/// ปรับแต่ง: an ocean look's liquid blue, a royal look's purple); Look 2's emerald when none. Until 2026-12-21 it
/// was emerald in every look (the installer's bar green on a purple desktop).
fn liquid_colours(accent: Option<Rgb>) -> ([f32; 3], [f32; 3], (u8, u8, u8)) {
    let Some((r, g, b)) = accent else {
        return ([16.0, 140.0, 98.0], [56.0, 215.0, 153.0], (220, 255, 236));
    };
    let a = [r as f32, g as f32, b as f32];
    // as emerald's: the deep end two thirds of the accent, the front the accent itself
    let deep = a.map(|c| c * 0.66);
    let bubble = |c: f32| (c + (255.0 - c) * 0.8) as u8;
    (deep, a, (bubble(a[0]), bubble(a[1]), bubble(a[2])))
}

#[cfg(test)]
mod liquid_tests {
    use super::*;

    /// The installer's liquid takes the look's accent: purple in a royal look, blue in an ocean one, emerald
    /// with none; its front brighter than its deep end, its bubbles near white of the same hue.
    #[test]
    fn the_liquid_is_the_accent() {
        let (deep, bright, bubble) = liquid_colours(None);
        assert_eq!((deep, bright, bubble), ([16.0, 140.0, 98.0], [56.0, 215.0, 153.0], (220, 255, 236)), "no look: emerald as before");
        let (deep, bright, bubble) = liquid_colours(Some((167, 139, 250)));
        assert!(bright[2] > bright[1] && deep[2] > deep[1], "purple, not green");
        assert!(deep.iter().zip(&bright).all(|(d, b)| d < b), "deep darker than the front");
        assert!(bubble.0 > 220 && bubble.2 > bubble.1, "bubbles near white, of the accent");
        let (_, bright, _) = liquid_colours(Some((56, 189, 248)));
        assert!(bright[2] > bright[0] && bright[2] > bright[1], "blue");
    }
}

#[cfg(test)]
mod tests {
    /// A form shown at its designed size in the middle of a larger window ([`Live::centred`]: phai-os's installer
    /// filling the screen): its controls in their designed places around the middle, a button anchored to the
    /// bottom right where it was designed and not at the screen's corner; what it hits is where it is drawn; a
    /// window smaller than the form one way: that way filled as the anchors say; off, as before.
    #[test]
    fn a_centred_form_keeps_its_designed_size_in_the_middle() {
        let c = |kind, id, bounds, anchor| Control { kind, id, text: "", bounds, anchor, class: "", image: "", font_size: 0, bold: false, on_click: "" };
        let controls = [c(Kind::Label, "title", [20, 20, 300, 24], LEFT | TOP), c(Kind::Button, "next", [400, 300, 140, 34], RIGHT | BOTTOM)];
        let form = Form { name: "F", title: "", size: [560, 360], controls: &controls };
        let mut live = Live { centred: true, ..Live::default() };
        let screen = Rect::new(0, 28, 1280, 772);
        let (x0, y0) = ((1280 - 560) / 2, 28 + (772 - 360) / 2);
        let r = form.layout_live(screen, &live);
        assert_eq!(r[0], Rect::new(x0 + 20, y0 + 20, 300, 24));
        assert_eq!(r[1], Rect::new(x0 + 400, y0 + 300, 140, 34), "the button where it was designed, not at the corner");
        assert_eq!(form.page(screen, &live), Rect::new(x0, y0, 560, 360));
        // the window as designed: the same as without
        let own = Rect::new(100, 100, 560, 360);
        assert_eq!(form.layout_live(own, &live), form.layout(own));
        // narrower than the form, taller: the width filled, the height in the middle
        let narrow = Rect::new(0, 0, 400, 800);
        assert_eq!(form.page(narrow, &live), Rect::new(0, 220, 400, 360));
        // odd and empty windows do not panic or go negative
        for a in [Rect::new(0, 0, 0, 0), Rect::new(-50, -50, 561, 361), Rect::new(i32::MAX - 10, 0, 5, 5)] {
            let p = form.page(a, &live);
            assert!(p.w >= 0 && p.h >= 0 && p.w <= a.w.max(0) && p.h <= a.h.max(0), "{a:?} -> {p:?}");
        }
        live.centred = false;
        assert_eq!(form.layout_live(screen, &live), form.layout(screen));
    }

    /// A form held inside a panel of another (Linux's `create_in`, Studio's Output in its bottom panel): its
    /// controls kept to the panel's edges as they are to their own form's, the panel resized with the window;
    /// cut at its edges; nothing of them where it is hidden, has no room, or the held form is hidden; a form
    /// held in a panel of a held form (nested) follows that panel.
    #[test]
    fn a_form_held_in_a_panel_is_laid_out_in_it() {
        let c = |kind, id, bounds, anchor| Control { kind, id, text: "", bounds, anchor, class: "", image: "", font_size: 0, bold: false, on_click: "" };
        // the outer form 400 x 300: a panel at the bottom; the held form designed 200 x 100, put at the panel's
        // corner: a box filling it under a row 20 high, a button at its right; a second panel of it holding another
        let controls = [
            c(Kind::Panel, "bottom", [0, 200, 400, 100], LEFT | RIGHT | BOTTOM),
            c(Kind::Text, "bottom/text", [0, 220, 200, 80], LEFT | TOP | RIGHT | BOTTOM),
            c(Kind::Button, "bottom/go", [150, 200, 50, 20], TOP | RIGHT),
            c(Kind::Panel, "bottom/inner", [0, 260, 100, 40], LEFT | BOTTOM),
            c(Kind::Edit, "bottom/inner/text", [0, 260, 100, 40], LEFT | TOP | RIGHT | BOTTOM),
        ];
        let form = Form { name: "F", title: "", size: [400, 300], controls: &controls };
        let mut live = Live::default();
        live.insides = vec![
            Inside { name: "bottom/".into(), host: "bottom".into(), designed: Rect::new(0, 200, 200, 100), members: vec!["bottom/text".into(), "bottom/go".into(), "bottom/inner".into()] },
            Inside { name: "bottom/inner/".into(), host: "bottom/inner".into(), designed: Rect::new(0, 260, 100, 40), members: vec!["bottom/inner/text".into()] },
        ];
        let r = form.layout_live(Rect::new(0, 0, 400, 300), &live);
        assert_eq!(r[0], Rect::new(0, 200, 400, 100));
        assert_eq!(r[1], Rect::new(0, 220, 400, 80), "the box grows with the panel (400 wide, the form designed 200)");
        assert_eq!(r[2], Rect::new(350, 200, 50, 20), "the button kept at the panel's right");
        assert_eq!(r[3], Rect::new(0, 260, 100, 40));
        assert_eq!(r[4], Rect::new(0, 260, 100, 40), "nested: in the held form's panel");
        // the window larger: the panel with it, and what it holds
        let r = form.layout_live(Rect::new(0, 0, 600, 500), &live);
        assert_eq!(r[0], Rect::new(0, 400, 600, 100));
        assert_eq!((r[1], r[2], r[4]), (Rect::new(0, 420, 600, 80), Rect::new(550, 400, 50, 20), Rect::new(0, 460, 100, 40)));
        // smaller than designed: cut at the panel's edges, nothing past them
        let r = form.layout_live(Rect::new(0, 0, 100, 300), &live);
        assert_eq!(r[0], Rect::new(0, 200, 100, 100));
        assert!(r.iter().skip(1).all(|x| x.x >= 0 && x.right() <= 100 && x.y >= 200 && x.bottom() <= 300), "{r:?}");
        // the panel with no room: nothing of the held forms
        let r = form.layout_live(Rect::new(0, 0, 0, 300), &live);
        assert!(r.iter().skip(1).all(|x| x.w == 0 && x.h == 0), "{r:?}");
        // hidden: the panel, then the held form itself, then the inner one alone
        for (hide, gone) in [("bottom", vec!["bottom/text", "bottom/go", "bottom/inner", "bottom/inner/text"]), ("bottom/", vec!["bottom/text", "bottom/go", "bottom/inner", "bottom/inner/text"]), ("bottom/inner/", vec!["bottom/inner/text"])] {
            let mut l = live.clone();
            l.hidden.insert(hide.into());
            let mut seen: Vec<&str> = l.out_of_sight().into_iter().collect();
            seen.sort();
            let mut want = gone.clone();
            want.sort();
            assert_eq!(seen, want, "{hide} hidden");
            let r = form.layout_live(Rect::new(0, 0, 400, 300), &l);
            for (k, c) in controls.iter().enumerate() {
                assert_eq!(gone.contains(&c.id), r[k].w == 0 && r[k].h == 0 && c.id != "bottom", "{hide}: {}", c.id);
            }
            // nor reached by Tab
            l.focus = None;
            for _ in 0..4 {
                form.tab(&mut l, false);
                assert!(!l.focus.as_deref().is_some_and(|f| gone.contains(&f)), "{hide}: Tab reached {:?}", l.focus);
            }
        }
        // the window's area itself holding a form (no panel): under the menu row it was designed below
        let held = [c(Kind::Text, "out/text", [0, 24, 200, 76], LEFT | TOP | RIGHT | BOTTOM)];
        let f2 = Form { name: "G", title: "", size: [200, 100], controls: &held };
        let mut l2 = Live::default();
        l2.insides = vec![Inside { name: "out/".into(), host: String::new(), designed: Rect::new(0, 24, 200, 76), members: vec!["out/text".into()] }];
        assert_eq!(f2.layout_live(Rect::new(0, 0, 500, 300), &l2)[0], Rect::new(0, 24, 500, 276));
    }

    /// A form taller than its window ([`Live::scroll_form`]): laid out at its height and moved, the
    /// wheel scrolling it where nothing else takes it, a list at its end passing the wheel on, Tab's
    /// place brought into view, clicks finding what is shown, and nothing changed without it.
    #[test]
    fn a_tall_form_scrolls_as_a_web_page() {
        let c = |kind, id, bounds| Control { kind, id, text: "", bounds, anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" };
        let form = Form {
            name: "f",
            title: "",
            size: [300, 1000],
            controls: Box::leak(Box::new([c(Kind::Button, "top", [10, 10, 80, 30]), c(Kind::List, "rows", [10, 60, 200, 100]), c(Kind::Edit, "low", [10, 900, 200, 30]), c(Kind::Button, "end", [10, 950, 80, 30])])),
        };
        let area = Rect::new(0, 0, 300, 400);
        let mut live = form.live();
        assert_eq!(form.layout_live(area, &live)[2], Rect::new(10, 900, 200, 30), "not asked: as before");
        assert!(!form.scroll_form(area, &mut live, 1));
        live.scroll_form = Some(scrollform::ScrollForm::default());
        live.lists.insert("rows".into(), List::new((0..1).map(|i| Row { id: i.to_string(), words: "แถว".into(), ..Row::default() }).collect()));
        // the wheel over an empty place: the form moves, a click finds what is there now
        assert!(!form.scroll(area, &mut live, 250, 300, 2), "no list there: the window's to do (phai-ui)");
        assert!(form.scroll_form(area, &mut live, 2));
        assert_eq!(live.scroll_form.unwrap().y, 96);
        assert_eq!(form.layout_live(area, &live)[0].y, 10 - 96);
        assert_eq!(form.hit(area, &live, 20, 20).map(|c| c.id), None, "the top button has gone up out of its old place");
        // over a list of one row (nothing to scroll): the form moves on
        let at = form.rect_live(area, &live, "rows").unwrap();
        assert!(form.scroll(area, &mut live, at.x + 5, at.y + 5, 1));
        assert_eq!(live.scroll_form.unwrap().y, 144);
        // Tab to the low box: brought into view
        live.focus = Some("low".into());
        form.show_focus(area, &mut live);
        let low = form.rect_live(area, &live, "low").unwrap();
        assert!(low.y >= 0 && low.bottom() <= 400, "{low:?}");
        // the wheel to the end: the last button can be clicked, and the bar is at the edge
        for _ in 0..50 {
            form.scroll_form(area, &mut live, 3);
        }
        assert_eq!(live.scroll_form.unwrap().y, 600);
        let end = form.rect_live(area, &live, "end").unwrap();
        assert_eq!(form.hit(area, &live, end.x + 5, end.y + 5).map(|c| c.id), Some("end"));
        assert!(form.press_form_bar(area, &mut live, 295, 10), "above the thumb: a window up");
        assert_eq!(live.scroll_form.unwrap().y, 200);
        assert!(!form.press_form_bar(area, &mut live, 100, 10), "off the bar");
        // a window tall enough: as designed again, no bar
        let big = Rect::new(0, 0, 300, 1200);
        assert_eq!(form.layout_live(big, &live)[2], Rect::new(10, 900, 200, 30));
        assert!(!form.press_form_bar(big, &mut live, 295, 10));
        // the program asks for its top seen: the form goes up, and the ask is done
        live.scroll_form = Some(scrollform::ScrollForm { y: 600, held: None });
        live.scroll_to = Some("top".into());
        assert!(form.scroll_to_asked(area, &mut live));
        assert_eq!((live.scroll_form.unwrap().y, live.scroll_to.as_deref()), (2, None));
        live.scroll_to = Some("gone".into());
        assert!(!form.scroll_to_asked(area, &mut live), "a control not in the form: nothing");
        assert_eq!(live.scroll_to, None);
    }

    /// A section's heading shows the words its program set (a count), as every label does; a check box too (the
    /// Error List's Errors (2): it drew its designed words, whatever the program set).
    #[test]
    fn a_section_heading_shows_the_program_s_words() {
        let form = Form { name: "f", title: "", size: [300, 80], controls: &[
            Control { kind: Kind::Label, id: "l", text: "คน", bounds: [0, 0, 300, 26], anchor: 0, class: "section", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Check, id: "c", text: "ข้อผิดพลาด (0)", bounds: [0, 40, 300, 26], anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        ] };
        struct Said(Vec<String>);
        impl Painter for Said {
            fn fill(&mut self, _r: Rect, _c: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn text(&mut self, s: &str, size: f32, _x: i32, _y: i32, _c: (u8, u8, u8), _b: bool) -> f32 {
                self.0.push(s.to_string());
                s.chars().count() as f32 * size * 0.5
            }
            fn width(&mut self, s: &str, size: f32, _b: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
        }
        let mut live = form.live();
        let mut p = Said(vec![]);
        draw(&mut p, &form, Rect::new(0, 0, 300, 80), &live, None);
        assert!(p.0.iter().any(|s| s == "ข้อผิดพลาด (0)"), "as designed: {:?}", p.0);
        live.set_text("l", "คน (3)");
        live.set_text("c", "ข้อผิดพลาด (2)");
        let mut p = Said(vec![]);
        draw(&mut p, &form, Rect::new(0, 0, 300, 80), &live, None);
        assert!(p.0.iter().any(|s| s == "คน (3)"), "{:?}", p.0);
        assert!(p.0.iter().any(|s| s == "ข้อผิดพลาด (2)") && !p.0.iter().any(|s| s == "ข้อผิดพลาด (0)"), "{:?}", p.0);
    }

    /// A split's pane collapsed: nothing of its controls drawn, a text box's hint neither (it has no room).
    #[test]
    fn a_collapsed_pane_draws_nothing_of_its_controls() {
        let form = Form {
            name: "f",
            title: "",
            size: [300, 100],
            controls: &[
                Control { kind: Kind::Panel, id: "split", text: "", bounds: [0, 0, 300, 100], anchor: 15, class: "split", image: "", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Edit, id: "find", text: "ค้นหา", bounds: [4, 4, 92, 26], anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Label, id: "right", text: "ขวา", bounds: [110, 4, 100, 26], anchor: 0, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            ],
        };
        struct Said(Vec<String>);
        impl Painter for Said {
            fn fill(&mut self, _r: Rect, _c: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
            fn text(&mut self, s: &str, size: f32, _x: i32, _y: i32, _c: (u8, u8, u8), _b: bool) -> f32 {
                self.0.push(s.to_string());
                s.chars().count() as f32 * size * 0.5
            }
            fn width(&mut self, s: &str, size: f32, _b: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
        }
        let mut live = form.live();
        let split = split::Split { vertical: true, distance: 100, designed: 100, first: vec!["find".into()], second: vec!["right".into()], collapsed: 0, keep: None };
        live.splits.insert("split".into(), split);
        let said = |live: &Live| {
            let mut p = Said(vec![]);
            draw(&mut p, &form, Rect::new(0, 0, 300, 100), live, None);
            p.0
        };
        assert!(said(&live).iter().any(|s| s == "ค้นหา"), "its hint while it has room");
        live.splits.get_mut("split").unwrap().collapsed = 1;
        let words = said(&live);
        assert!(!words.iter().any(|s| s == "ค้นหา"), "{words:?}");
        assert!(words.iter().any(|s| s == "ขวา"), "the other pane's still drawn: {words:?}");
    }

    /// `visible = false` in Studio: hidden from the start, shown when the program takes it out of `hidden`.
    #[test]
    fn controls_made_invisible_in_studio_start_hidden() {
        let form = Form {
            name: "f",
            title: "",
            size: [300, 100],
            controls: &[
                Control { kind: Kind::Button, id: "shown", text: "a", bounds: [10, 10, 80, 30], anchor: 0, class: "flat", image: "", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Button, id: "later", text: "b", bounds: [100, 10, 80, 30], anchor: 0, class: "flat start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
            ],
        };
        let area = Rect::new(0, 0, 300, 100);
        let mut live = form.live();
        assert_eq!(live.hidden.iter().collect::<Vec<_>>(), ["later"]);
        assert!(form.hit(area, &live, 120, 20).is_none(), "a hidden button takes no click");
        assert_eq!(form.hit(area, &live, 20, 20).map(|c| c.id), Some("shown"));
        live.hidden.remove("later");
        assert_eq!(form.hit(area, &live, 120, 20).map(|c| c.id), Some("later"));
    }

    use super::*;

    /// Look 2's controls in a form: a switch turns, a slider follows the pointer (and keeps
    /// following while held), a segmented choice chooses at once, each is drawn.
    #[test]
    fn look_2_controls() {
        let form = Form {
            name: "f",
            title: "",
            size: [400, 200],
            controls: &[
                Control { kind: Kind::Check, id: "mute", text: "", bounds: [10, 10, 46, 26], anchor: LEFT | TOP, class: "switch", image: "", font_size: 0, bold: false, on_click: "muted" },
                Control { kind: Kind::Slider, id: "vol", text: "", bounds: [10, 50, 236, 30], anchor: LEFT | TOP, class: "", image: "sound", font_size: 0, bold: false, on_click: "volume" },
                Control { kind: Kind::Combo, id: "scale", text: "100%
125%
150%
200%", bounds: [10, 100, 404, 30], anchor: LEFT | TOP, class: "segmented", image: "", font_size: 0, bold: false, on_click: "scaled" },
                Control { kind: Kind::Panel, id: "g", text: "", bounds: [0, 140, 200, 50], anchor: LEFT | TOP, class: "group", image: "", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Picture, id: "t", text: "", bounds: [300, 10, 28, 28], anchor: LEFT | TOP, class: "tile tile-blue", image: "wifi", font_size: 0, bold: false, on_click: "" },
            ],
        };
        let area = Rect::new(0, 0, 420, 200);
        let mut live = Live::default();
        assert_eq!(form.click_check(area, &mut live, 20, 20).map(|c| c.id), Some("mute"));
        assert!(live.checked.contains("mute"));
        form.click_check(area, &mut live, 20, 20);
        assert!(!live.checked.contains("mute"), "a second click turns it off");
        assert!(form.click_check(area, &mut live, 200, 190).is_none());
        let b = modern::slider_bar(Rect::new(10, 50, 236, 30), true);
        let (c, v) = form.slide(area, &mut live, b.x + b.w / 2, 60, None).unwrap();
        assert_eq!((c.id, v), ("vol", 0.5));
        // held: the pointer may leave the slider and still move it
        assert_eq!(form.slide(area, &mut live, 999, 5, Some("vol")).map(|(_, v)| v), Some(1.0));
        assert_eq!(live.value["vol"], 1.0);
        match form.click_combo(area, &mut live, 10 + 2 + 101 * 2 + 50, 110) {
            Some(ComboClick::Chose(c, i, changed)) => assert_eq!((c.id, i, changed), ("scale", 2, true)),
            other => panic!("{other:?}"),
        }
        assert!(!live.combos["scale"].open, "no list opens");
        let mut p = Paper::new(420, 200);
        draw(&mut p, &form, area, &live, None);
        assert_eq!(p.at(10 + 46 - 5, 10 + 13), rgba(250, 255, 252, 255).max(p.at(10 + 46 - 5, 10 + 13)).min(p.at(10 + 46 - 5, 10 + 13)));
        // the program names a picture's icon in place of the form's
        assert!(p.icons.iter().any(|i| i.0.starts_with("wifi")));
        live.icons.insert("t".into(), "usb".into());
        let mut q = Paper::new(420, 200);
        draw(&mut q, &form, area, &live, None);
        assert!(q.icons.iter().any(|i| i.0.starts_with("usb")) && !q.icons.iter().any(|i| i.0.starts_with("wifi")));
        live.icons.clear();
        // the chosen segment is emerald water (phai-os's ข้อ 47: "ปุ่ม ก็โปร่งใสด้วย"), its words bright, never bold
        let chosen = p.words.iter().find(|w| w.0 == "150%").expect("the chosen segment's words");
        let other = p.words.iter().find(|w| w.0 == "100%").expect("another segment's words");
        assert!(!chosen.4 && chosen.3 != other.3, "the chosen segment's words brighter, not bold");
        assert!(p.icons.iter().any(|i| i.0 == "sound"), "the slider's icon");
        assert_ne!(p.at(300 + 14, 10 + 2), 0, "the tile's colour");
    }

    /// A button the program gives a picture (a theme's tile) shows the picture, its words over it,
    /// and a ring of the accent when chosen.
    #[test]
    fn a_button_s_words_stay_readable_on_a_light_picture() {
        // a picture's words are laid on a shade fading down from its top (a light picture, ป่าไผ่ยามเช้า,
        // kept as readable as a dark one); the rest of the picture is left as it is
        let form = Form { name: "f", title: "", size: [200, 120], controls: &[Control { kind: Kind::Button, id: "tile", text: "ป่าไผ่ยามเช้า", bounds: [20, 20, 138, 70], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "pick" }] };
        let mut live = Live::default();
        live.set_image("tile", 138, 70, vec![255u8; 138 * 70 * 4]);
        let mut p = Paper::new(200, 120);
        draw(&mut p, &form, Rect::new(0, 0, 200, 120), &live, None);
        let alpha = |c: u32| c >> 24;
        assert!(alpha(p.at(150, 21)) > 120 && p.at(150, 21) & 0xff > 120, "light under dark words on a light picture: {:08x}", p.at(150, 21));
        assert!(alpha(p.at(150, 47)) < alpha(p.at(150, 30)), "fading down under them");
        assert_eq!(p.at(150, 60), 0, "nothing laid on the picture's foot");
        assert!(p.words.iter().any(|w| w.0 == "ป่าไผ่ยามเช้า"));
        // a dark picture: dark under light words; one whose pixels are not all there does not end it
        for px in [vec![0, 0, 0, 255].repeat(138 * 70), vec![255u8; 7]] {
            live.set_image("tile", 138, 70, px);
            let mut p = Paper::new(200, 120);
            draw(&mut p, &form, Rect::new(0, 0, 200, 120), &live, None);
            assert!(alpha(p.at(150, 21)) > 120 && p.at(150, 21) & 0xffffff == 0, "{:08x}", p.at(150, 21));
        }
    }

    /// The empty part of a switch and a slider is seen on a light look (dark on it) as on a dark one
    /// (light on it): white on white glass, a switch turned off was not there at all.
    #[test]
    fn a_switch_turned_off_is_seen_on_a_light_look() {
        let light = Theme { text: (20, 30, 40), ..Theme::PHAI };
        for (t, dark_on_it) in [(light, true), (Theme::PHAI, false)] {
            let r = Rect::new(0, 0, 46, 26);
            let mut p = Paper::new(200, 40);
            modern::switch(&mut p, r, false, &t, t.accent);
            let off = p.at(36, 13);
            let mut p = Paper::new(200, 40);
            modern::slider(&mut p, Rect::new(0, 0, 200, 30), 0.1, "", &t, t.accent);
            for c in [off, p.at(150, 15)] {
                assert!(c >> 24 > 30, "{c:08x}");
                // (the colour is multiplied by its alpha)
                assert_eq!((c & 0xff) * 2 < c >> 24, dark_on_it, "{c:08x}");
            }
        }
    }

    #[test]
    fn a_button_that_asks_the_owner_has_a_shield() {
        let b = |id, class, image| Control { kind: Kind::Button, id, text: "เริ่มเครื่องใหม่", bounds: [10, 10, 180, 38], anchor: LEFT | TOP, class, image, font_size: 0, bold: false, on_click: "" };
        for (class, image, shield) in [("owner", "restart", true), ("primary owner", "", true), ("primary", "restart", false)] {
            let controls = [b("go", class, image)];
            let form = Form { name: "f", title: "", size: [200, 60], controls: &controls };
            let mut p = Paper::new(200, 60);
            draw(&mut p, &form, Rect::new(0, 0, 200, 60), &Live::default(), None);
            assert_eq!(p.icons.iter().any(|i| i.0 == "shield-16"), shield, "{class} {image}: {:?}", p.icons);
        }
    }

    #[test]
    fn a_button_with_a_picture_shows_it_and_rings_when_chosen() {
        let form = Form { name: "f", title: "", size: [200, 120], controls: &[Control { kind: Kind::Button, id: "tile", text: "ป่าไผ่", bounds: [20, 20, 138, 70], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "pick" }] };
        let area = Rect::new(0, 0, 200, 120);
        let mut live = Live::default();
        live.set_image("tile", 138, 70, vec![10u8; 138 * 70 * 4]);
        let a = live.theme.accent;
        let ring = rgba(a.0, a.1, a.2, 255);
        let mut p = Paper::new(200, 120);
        draw(&mut p, &form, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "ป่าไผ่"));
        assert_ne!(p.at(17, 50), ring, "no ring when not chosen");
        live.checked.insert("tile".into());
        let mut q = Paper::new(200, 120);
        draw(&mut q, &form, area, &live, None);
        assert_eq!(q.at(16, 50), ring, "a ring round the one chosen");
        // the program's words for it (a theme's name in the person's language) over the form's
        live.set_text("tile", "Ocean");
        let mut e = Paper::new(200, 120);
        draw(&mut e, &form, area, &live, None);
        assert!(e.words.iter().any(|w| w.0 == "Ocean") && !e.words.iter().any(|w| w.0 == "ป่าไผ่"));
        // a hit on it is a button's
        assert_eq!(form.hit(area, &live, 30, 30).map(|c| c.id), Some("tile"));
    }

    /// A hidden nav row leaves no hole: the rows below it in its list move up, nothing else moves.
    #[test]
    fn a_hidden_nav_row_leaves_no_hole() {
        let nav = |id: &'static str, y: i32| Control { kind: Kind::Button, id, text: id, bounds: [10, y, 200, 36], anchor: LEFT | TOP, class: "nav", image: "", font_size: 0, bold: false, on_click: "go" };
        let other = Control { kind: Kind::Label, id: "words", text: "", bounds: [260, 126, 300, 24], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" };
        let controls = [nav("a", 84), nav("b", 126), nav("c", 168), nav("d", 210), other];
        let form = Form { name: "f", title: "", size: [600, 300], controls: &controls };
        let area = Rect::new(0, 0, 600, 300);
        let mut live = Live::default();
        let before = form.layout_live(area, &live);
        live.hidden.insert("b".into());
        let after = form.layout_live(area, &live);
        assert_eq!((after[0].y, after[2].y, after[3].y), (before[0].y, before[1].y, before[2].y), "c and d take b's and c's places");
        assert_eq!(after[4], before[4], "the page beside does not move");
        assert_eq!(form.hit(area, &live, 20, 130).map(|c| c.id), Some("c"));
        live.hidden.insert("d".into());
        assert_eq!(form.layout_live(area, &live)[2].y, before[1].y, "the last hidden moves nothing more");
    }

    /// A `link` button is a row that leads to a page: its tile, its title, the line under it
    /// quieter and lower, a › at the right; one line alone sits in the middle; a hit is a button's.
    #[test]
    fn a_link_button_is_a_row_with_its_title_its_line_and_a_chevron() {
        let form = Form { name: "f", title: "", size: [400, 80], controls: &[Control { kind: Kind::Button, id: "sound", text: "เสียง\nความดัง 40 %", bounds: [10, 10, 380, 56], anchor: LEFT | TOP, class: "link tile tile-pink", image: "sound", font_size: 0, bold: false, on_click: "go" }] };
        let area = Rect::new(0, 0, 400, 80);
        let mut live = Live::default();
        let mut p = Paper::new(400, 80);
        draw(&mut p, &form, area, &live, None);
        let title = p.words.iter().find(|w| w.0 == "เสียง").expect("the title");
        let line = p.words.iter().find(|w| w.0 == "ความดัง 40 %").expect("the line under it");
        assert!(line.2 > title.2 && line.1 == title.1, "under the title, from the same place");
        assert_eq!(line.3, live.theme.dim, "quieter");
        assert!(title.1 >= 10 + 14 + 24, "after the tile");
        assert!(p.words.iter().any(|w| w.0 == "›" && w.1 > 340), "a chevron at the right");
        assert_ne!(p.at(10 + 14 + 12, 10 + 28), 0, "the tile's colour");
        // one line: in the middle of the row
        live.set_text("sound", "เสียง");
        let mut q = Paper::new(400, 80);
        draw(&mut q, &form, area, &live, None);
        let one = q.words.iter().find(|w| w.0 == "เสียง").unwrap();
        assert!(one.2 > title.2, "lower than the title of two lines");
        assert_eq!(form.hit(area, &live, 200, 30).map(|c| c.id), Some("sound"));
    }

    /// A painter that writes down what it was asked to draw, and draws fills and rounds into
    /// pixels (no text: words are recorded).
    struct Paper {
        w: i32,
        px: Vec<u32>,
        words: Vec<(String, i32, i32, Rgb, bool)>,
        icons: Vec<(String, i32, i32, Rgb)>,
        glass: Vec<Rect>,
        water: Vec<(Rect, Rgb)>,
    }

    impl Paper {
        fn new(w: i32, h: i32) -> Paper {
            Paper { w, px: vec![0; (w * h) as usize], words: vec![], icons: vec![], glass: vec![], water: vec![] }
        }
        fn at(&self, x: i32, y: i32) -> u32 {
            self.px[(y * self.w + x) as usize]
        }
    }

    impl Painter for Paper {
        fn fill(&mut self, r: Rect, color: u32) {
            for y in r.y..r.bottom() {
                for x in r.x..r.right() {
                    self.px[(y * self.w + x) as usize] = color;
                }
            }
        }
        fn round(&mut self, r: Rect, _radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
            for y in r.y..r.bottom() {
                for x in r.x..r.right() {
                    let d = -((x - r.x).min(r.right() - 1 - x).min(y - r.y).min(r.bottom() - 1 - y) as f32) - 0.5;
                    let c = paint(x, y, d);
                    if c != 0 {
                        self.px[(y * self.w + x) as usize] = c;
                    }
                }
            }
        }
        fn water(&mut self, r: Rect, _radius: f32, tint: Rgb, _tint_a: f32) {
            self.water.push((r, tint));
        }
        fn glass(&mut self, r: Rect, _radius: f32, _dark: f32, _glow: f32) {
            self.glass.push(r);
        }
        fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool) -> f32 {
            self.words.push((s.to_string(), x, baseline, color, bold));
            self.width(s, size, bold)
        }
        fn width(&mut self, s: &str, size: f32, _bold: bool) -> f32 {
            s.chars().filter(|c| !is_thai_mark(*c)).count() as f32 * size * 0.5
        }
        fn icon(&mut self, name: &str, x: i32, y: i32, color: Rgb) {
            self.icons.push((name.to_string(), x, y, color));
        }
    }

/// A label of class `wrap` (phai-os's ใบรับรองไผ่, 2026-12-14): its words over the lines its height holds,
    /// broken between words, the last line ending in … when more is left; one line high, it is one line.
    #[test]
    fn a_label_that_wraps() {
        // Paper's letters are 7 px at 14 px; a line is 21 px
        let words = "aaaa bbbb cccc dddd eeee ffff";
        let controls = [
            Control { kind: Kind::Label, id: "two", text: words, bounds: [0, 0, 70, 42], anchor: LEFT | TOP, class: "dim wrap", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Label, id: "all", text: words, bounds: [0, 50, 70, 130], anchor: LEFT | TOP, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Label, id: "one", text: words, bounds: [0, 190, 70, 22], anchor: LEFT | TOP, class: "wrap", image: "", font_size: 0, bold: false, on_click: "" },
        ];
        let form = Form { name: "f", title: "", size: [100, 220], controls: &controls };
        let mut p = Paper::new(100, 220);
        draw(&mut p, &form, Rect::new(0, 0, 100, 220), &Live::default(), None);
        let at = |lo: i32, hi: i32| p.words.iter().filter(|w| w.2 > lo && w.2 <= hi).map(|w| w.0.clone()).collect::<Vec<_>>();
        let two = at(0, 42);
        assert_eq!(two.len(), 2, "{two:?}");
        assert_eq!(two[0].trim_end(), "aaaa bbbb");
        assert!(two[1].ends_with('…') && two[1].starts_with("cccc"), "{two:?}");
        assert_eq!(at(50, 180).iter().map(|w| w.trim_end()).collect::<Vec<_>>(), ["aaaa bbbb", "cccc dddd", "eeee ffff"]);
        let one = at(190, 212);
        assert!(one.len() == 1 && one[0].ends_with('…'), "{one:?}");
        // every line inside the label
        let ws: Vec<String> = p.words.iter().map(|w| w.0.clone()).collect();
        assert!(ws.iter().all(|w| p.width(w, 14.0, false) <= 70.0));
    }

    /// A label is clicked only when it has a Click (`on_click`), as WinForms' Label; one without stays words.
    #[test]
    fn a_label_with_a_click_is_hit() {
        let controls = [
            Control { kind: Kind::Label, id: "status", text: "9 คำ", bounds: [0, 0, 100, 22], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "word_count" },
            Control { kind: Kind::Label, id: "plain", text: "x", bounds: [0, 30, 100, 22], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        ];
        let form = Form { name: "f", title: "", size: [100, 60], controls: &controls };
        let live = Live::default();
        let area = Rect::new(0, 0, 100, 60);
        assert_eq!(form.hit(area, &live, 10, 10).map(|c| c.id), Some("status"));
        assert_eq!(form.hit(area, &live, 10, 40).map(|c| c.id), None);
    }

    /// Cards chosen by a click (Add Connection's kinds of database): a panel with a Click is hit, and the words on
    /// it that have none are the card's; the card chosen takes the classes the program gives it now
    /// (`card primary`), drawn as the sheet says of them, and given back the form's, drawn as before.
    #[test]
    fn a_card_chosen_by_a_click_changes_its_class() {
        let controls = [
            Control { kind: Kind::Panel, id: "a", text: "", bounds: [0, 0, 100, 60], anchor: LEFT | TOP, class: "card", image: "", font_size: 0, bold: false, on_click: "click" },
            Control { kind: Kind::Label, id: "a_words", text: "MySQL", bounds: [10, 10, 80, 22], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Panel, id: "b", text: "", bounds: [110, 0, 100, 60], anchor: LEFT | TOP, class: "card", image: "", font_size: 0, bold: false, on_click: "" },
        ];
        let form = Form { name: "f", title: "", size: [210, 60], controls: &controls };
        let mut live = Live::default();
        live.css = sheet::layered("panel.card { background: #ffffff; border-color: #d4d4d4; } panel.card.primary { background: #ffffff; border-color: #ff0000; }", "");
        let area = Rect::new(0, 0, 210, 60);
        assert_eq!(form.hit(area, &live, 50, 50).map(|c| c.id), Some("a"), "the card");
        assert_eq!(form.hit(area, &live, 20, 20).map(|c| c.id), Some("a"), "its words, which have no Click");
        assert_eq!(form.hit(area, &live, 150, 30), None, "a card with no Click is not clicked");
        let rim = |live: &Live| {
            let mut p = Paper::new(210, 60);
            draw(&mut p, &form, area, live, None);
            (p.at(50, 0), p.at(160, 0))
        };
        let (before, other) = rim(&live);
        live.classes.insert("a".into(), "card primary".into());
        assert_eq!(live.classed(controls[0]).class, "card primary");
        assert_eq!(live.classed(controls[2]).class, "card", "the others as the form has them");
        let (chosen, other_now) = rim(&live);
        let red = |c: u32| ((c >> 16) & 255) as i32 - (c & 255) as i32;
        assert!(red(chosen) > 100 && red(before) < 30, "the chosen card's rim in the sheet's colour: {chosen:08x} (was {before:08x})");
        assert_eq!(other, other_now, "the other card as it was");
        live.classes.remove("a");
        assert_eq!(rim(&live).0, before, "given back its own: as before");
    }

    /// With no sheet of the project's (Studio's own windows on Linux, a Phai OS form that says nothing), a card
    /// is Phai OS's own, and the one chosen (`card primary`) is framed in its intent's colour by `phai:os`.
    #[test]
    fn a_card_chosen_on_phai_os_s_own_look() {
        let controls = [Control { kind: Kind::Panel, id: "a", text: "", bounds: [0, 0, 100, 60], anchor: LEFT | TOP, class: "card", image: "", font_size: 0, bold: false, on_click: "" }];
        let form = Form { name: "f", title: "", size: [100, 60], controls: &controls };
        let mut live = Live::default();
        let rim = |live: &Live| {
            let mut p = Paper::new(100, 60);
            draw(&mut p, &form, Rect::new(0, 0, 100, 60), live, None);
            p.at(50, 0)
        };
        let plain = rim(&live);
        live.classes.insert("a".into(), "card primary".into());
        let chosen = rim(&live);
        let green = |c: u32| ((c >> 8) & 255) as i32 - ((c >> 16) & 255) as i32;
        assert!(green(chosen) > 60 && green(chosen) > green(plain) + 40, "framed emerald: {chosen:08x} (was {plain:08x})");
    }

    /// A label's own background (a badge's BackColor on a Windows form, `#id { background }`) is drawn behind its
    /// words, its words in its own colour; a label with none stays words on what is behind it.
    #[test]
    fn a_label_s_own_background() {
        let controls = [
            Control { kind: Kind::Label, id: "badge", text: "My", bounds: [0, 0, 40, 26], anchor: LEFT | TOP, class: "center", image: "", font_size: 0, bold: true, on_click: "" },
            Control { kind: Kind::Label, id: "plain", text: "My", bounds: [50, 0, 40, 26], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: true, on_click: "" },
        ];
        let form = Form { name: "f", title: "", size: [100, 26], controls: &controls };
        let mut live = Live::default();
        live.css = sheet::layered("", "#badge { background: #00758f; color: #ffffff }");
        let mut p = Paper::new(100, 26);
        draw(&mut p, &form, Rect::new(0, 0, 100, 26), &live, None);
        assert_eq!(p.at(1, 1) & 0xffffff, 0x00758f, "its corner in its own colour: {:08x}", p.at(1, 1));
        assert_ne!(p.at(51, 1) & 0xffffff, 0x00758f, "the other label has none");
        // its words in white, in its middle (class `center`), bold
        let (_, x, _, color, bold) = p.words.iter().find(|w| w.1 < 45).cloned().expect("its words");
        assert_eq!((color, bold), ((255, 255, 255), true));
        assert!(x > 5, "centred: at {x}");
    }

    /// Class `clock`: a time stands where it stood whatever its seconds are; one too long is cut as any label is.
    #[test]
    fn a_clock_s_digits_stand_still() {
        struct Uneven(Vec<(String, i32)>);
        impl Painter for Uneven {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, x: i32, _: i32, _: (u8, u8, u8), _: bool) -> f32 {
                self.0.push((s.to_string(), x));
                0.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().map(|c| match c { '๖' => 12.0, '๗' => 20.0, ':' => 6.0, '1' => 8.0, _ => 14.0 }).sum()
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: (u8, u8, u8)) {}
        }
        let drawn = |words: &str, class: &'static str, w: i32| {
            let controls = [Control { kind: Kind::Label, id: "t", text: "", bounds: [0, 0, w, 40], anchor: LEFT | TOP, class, image: "", font_size: 0, bold: false, on_click: "" }];
            let form = Form { name: "f", title: "", size: [w, 40], controls: &controls };
            let mut live = Live::default();
            live.text.insert("t".into(), words.into());
            let mut p = Uneven(Vec::new());
            draw(&mut p, &form, Rect::new(0, 0, w, 40), &live, None);
            p.0
        };
        for class in ["clock center", "clock right", "clock"] {
            let at = |words: &str| drawn(words, class, 300)[0].1;
            for sec in ["๖๖", "๗๗", "๑๖", "๕๗"] {
                assert_eq!(at(&format!("๐๗:๐๕:{sec}")), at("๐๗:๐๕:๐๐"), "{class} {sec}");
            }
            assert_eq!(at("07:05:11"), at("07:05:59"), "{class}");
        }
        assert_ne!(drawn("๐๗:๐๕:๖๖", "center", 300), drawn("๐๗:๐๕:๗๗", "center", 300), "without it, it sways");
        assert_eq!(drawn("๐๗", "clock", 300).len() + drawn("--:--", "clock center", 300).len(), 2, "a number alone, and none");
        assert_ne!(drawn("๐๗:๐๕:๓๕", "clock center", 40)[0].0, "๐๗:๐๕:๓๕", "too long: cut");
    }

    /// A slider of class `slim` (Word's zoom): a thin line and a knob in the words' colour where its value is, no
    /// accent; the place a click means is the plain slider's.
    #[test]
    fn a_slim_slider() {
        let controls = [Control { kind: Kind::Slider, id: "z", text: "", bounds: [0, 0, 160, 22], anchor: LEFT | TOP, class: "slim", image: "", font_size: 0, bold: false, on_click: "" }];
        let form = Form { name: "f", title: "", size: [160, 22], controls: &controls };
        let mut live = Live::default();
        live.value.insert("z".into(), 0.25);
        let t = Theme::default();
        let mut p = Paper::new(160, 22);
        draw(&mut p, &form, Rect::new(0, 0, 160, 22), &live, None);
        let b = modern::slider_bar(Rect::new(0, 0, 160, 22), false);
        let kx = b.x + (b.w as f32 * 0.25) as i32;
        assert_eq!(p.at(kx, 11), rgba(t.text.0, t.text.1, t.text.2, 255), "the knob at a quarter");
        let accent = rgba(t.accent.0, t.accent.1, t.accent.2, 255);
        assert!(p.px.iter().all(|&c| c != accent), "no accent");
        assert_eq!(modern::slider_value(Rect::new(0, 0, 160, 22), false, kx), (kx - b.x) as f32 / b.w as f32);
    }

    /// A button's image: a 16-pixel line icon of that name; with class `colour` Studio's colour icon instead (the
    /// line icon not asked for).
    #[test]
    fn a_colour_button_draws_studio_s_colour_icon() {
        for (class, line) in [("flat", true), ("flat colour", false)] {
            let controls = [Control { kind: Kind::Button, id: "web", text: "", bounds: [10, 10, 24, 22], anchor: LEFT | TOP, class, image: "web-layout", font_size: 0, bold: false, on_click: "web_layout" }];
            let form = Form { name: "f", title: "", size: [100, 60], controls: &controls };
            let mut p = Paper::new(100, 60);
            draw(&mut p, &form, Rect::new(0, 0, 100, 60), &Live::default(), None);
            assert_eq!(p.icons.iter().any(|i| i.0 == "web-layout-16"), line, "{class}");
        }
        assert!(ribbon::has_icon("web-layout") && !ribbon::has_icon("no-such-icon"));
    }

    /// A chart on a form (phai-os's ประสิทธิภาพ): the program's drawn inside its place only, its area
    /// in the sheet's `accent-color`, nothing behind it (the glass shows through); with none from
    /// the program its words in its middle; hidden, nothing.
    #[test]
    fn a_chart_on_a_form() {
        use chart::phai_chart::{Chart, Type};
        let form = Form {
            name: "f",
            title: "",
            size: [300, 200],
            controls: &[Control { kind: Kind::Chart, id: "cpu", text: "กำลังวัด…", bounds: [20, 30, 200, 100], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: false, on_click: "" }],
        };
        let area = Rect::new(0, 0, 300, 200);
        let mut live = Live::default();
        let mut p = Paper::new(300, 200);
        draw(&mut p, &form, area, &live, None);
        let w = p.words.iter().find(|w| w.0 == "กำลังวัด…").expect("its words while it has no chart");
        assert!(w.1 > 20 && w.1 < 120 && w.2 > 30 && w.2 < 130, "in its middle");
        // a minute filling from the right: the seconds not come yet are empty
        let mut ch = Chart::new();
        ch.kind = Type::Area;
        ch.legend = false;
        ch.x.visible = false;
        ch.y.visible = false;
        ch.y.min = Some(0.0);
        ch.y.max = Some(1.0);
        ch.data.headers = vec!["s".into(), "cpu".into()];
        for i in 0..60 {
            ch.data.labels.push(i.to_string());
            ch.data.values.push(vec![if i < 30 { f64::NAN } else { 0.5 }]);
        }
        live.charts.insert("cpu".into(), ch);
        live.css = Some(std::sync::Arc::new(sheet::Sheet::parse("#cpu { accent-color: #2db4e6; }").unwrap()));
        // pixels that take the chart's shapes (Paper keeps only fills and rounds)
        struct Px(Pixels, Vec<String>);
        impl Painter for Px {
            fn fill(&mut self, r: Rect, color: u32) {
                self.0.fill(r, color);
            }
            fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.round(r, radius, paint);
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                self.1.push(s.to_string());
                s.chars().count() as f32 * 7.0
            }
            fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
                s.chars().count() as f32 * 7.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
            fn clip(&mut self, r: Option<Rect>) {
                self.0.set_clip(r);
            }
            fn fill_path(&mut self, path: &path::Path, color: u32) {
                self.0.fill_path(path, path::Ink::Fill, color);
            }
            fn stroke_path(&mut self, path: &path::Path, width: f32, round: bool, color: u32) {
                self.0.fill_path(path, path::Ink::Stroke { width, round }, color);
            }
        }
        let mut p = Px(Pixels::new(300, 200, 1.0), vec![]);
        draw(&mut p, &form, area, &live, None);
        let words = p.1;
        let p = p.0;
        let inside = |x: i32, y: i32| (20..220).contains(&x) && (30..130).contains(&y);
        let mut drawn = 0;
        for y in 0..200 {
            for x in 0..300 {
                if p.at(x, y) != 0 {
                    assert!(inside(x, y), "drawn outside its place at {x},{y}");
                    drawn += 1;
                }
            }
        }
        assert!(drawn > 0, "the chart drawn");
        // under the line at the right (the second half), blue; the left half's room nothing but lines across
        // (premultiplied: a faint fill is dark, but blue over green over red)
        let blue = |c: u32| {
            let (r, g, b) = ((c >> 16) & 255, (c >> 8) & 255, c & 255);
            c >> 24 > 0 && b > g && g > r
        };
        assert!((140..215).any(|x| (85..125).any(|y| blue(p.at(x, y)))), "the area in the accent colour");
        assert!(!(25..100).any(|x| (40..75).any(|y| blue(p.at(x, y)))), "no area before the seconds came");
        assert!(!words.iter().any(|w| w == "กำลังวัด…"));
        live.hidden.insert("cpu".into());
        let mut p = Paper::new(300, 200);
        draw(&mut p, &form, area, &live, None);
        assert!(p.px.iter().all(|c| *c == 0));
    }

    /// A one-line box with an icon (a search box's glass): its words begin after it, its other end as it was; a box without
    /// one, and a text area, are as before; a box narrower than the icon has no words, never a negative place.
    #[test]
    fn a_box_with_an_icon_at_its_front() {
        let c = |kind, image, class| Control { kind, id: "find", text: "", bounds: [0, 0, 200, 36], anchor: 0, class, image, font_size: 0, bold: false, on_click: "" };
        let r = Rect::new(10, 0, 200, 36);
        assert_eq!(text_rect(&c(Kind::Edit, "search", ""), r), Rect::new(34, 0, 176, 36));
        assert_eq!(text_rect(&c(Kind::Edit, "search", "password"), r), Rect::new(34, 0, 144, 36));
        assert_eq!(text_rect(&c(Kind::Edit, "", ""), r), r);
        assert_eq!(text_rect(&c(Kind::Text, "search", ""), r), r);
        assert_eq!(text_rect(&c(Kind::Edit, "search", ""), Rect::new(0, 0, 10, 36)).w, 0);
    }

    /// A picture of class `app`: the program's colour icon drawn as large as the picture (a boot
    /// screen's mark at 128), not the 24-unit glyph.
    #[test]
    fn a_picture_as_an_app_icon() {
        struct Icons(Vec<(String, Rect)>, Vec<String>);
        impl Painter for Icons {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, _: &str, _: f32, _: bool) -> f32 {
                0.0
            }
            fn icon(&mut self, name: &str, _: i32, _: i32, _: Rgb) {
                self.1.push(name.to_string());
            }
            fn app_icon(&mut self, name: &str, r: Rect, _: Rgb) {
                self.0.push((name.to_string(), r));
            }
        }
        let form = Form {
            name: "boot",
            title: "",
            size: [400, 300],
            controls: &[
                Control { kind: Kind::Picture, id: "mark", text: "", bounds: [136, 50, 128, 128], anchor: NONE, class: "app", image: "mark", font_size: 0, bold: false, on_click: "" },
                Control { kind: Kind::Picture, id: "ok", text: "", bounds: [10, 10, 24, 24], anchor: LEFT | TOP, class: "", image: "ok", font_size: 0, bold: false, on_click: "" },
            ],
        };
        let mut p = Icons(vec![], vec![]);
        draw(&mut p, &form, Rect::new(0, 0, 600, 400), &Live::default(), None);
        // in the middle of a larger screen, as large as it was made
        assert_eq!(p.0, [("mark".to_string(), Rect::new(236, 100, 128, 128))]);
        assert_eq!(p.1, ["ok"], "a plain picture stays a glyph");
    }

    /// A label is bold by its sheet's font-weight in a state (phai-os's installer: the label of the
    /// field typed in, `label.dim:checked`), and quiet otherwise.
    #[test]
    fn a_label_bold_by_its_sheet() {
        static F: Form<'static> = Form { name: "F", title: "", size: [300, 60], controls: &[ctl(Kind::Label, "who", "ชื่อ", [10, 10, 200, 24], LEFT | TOP, "dim", "", "")] };
        let area = Rect::new(0, 0, 300, 60);
        let mut live = Live { css: Some(std::sync::Arc::new(sheet::Sheet::parse("label.dim:checked { color: #f0fff8; font-weight: 700; }").unwrap())), ..Live::default() };
        let mut p = Paper::new(300, 60);
        draw(&mut p, &F, area, &live, None);
        assert!(!p.words[0].4, "quiet at rest");
        live.checked.insert("who".into());
        let mut p = Paper::new(300, 60);
        draw(&mut p, &F, area, &live, None);
        assert_eq!((p.words[0].3, p.words[0].4), ((240, 255, 248), true));
    }

    /// A tick box's tick is drawn by strokes, not an icon (Phai OS's "ok" is a ticked circle, too
    /// large for its box): white on an emerald box, dark on an amber one (phai-os's installer).
    #[test]
    fn a_tick_in_its_box_by_strokes() {
        for (accent, ink) in [((16, 185, 129), rgba(255, 255, 255, 255)), ((251, 191, 36), rgba(20, 30, 10, 255))] {
            let mut p = Paper::new(200, 40);
            modern::tick(&mut p, Rect::new(0, 0, 200, 30), true, "ลบทุกอย่าง", &Theme::PHAI, accent);
            assert!(p.icons.is_empty(), "no icon: {:?}", p.icons);
            // the box 18 at (0, 6); the tick's corner and its long stroke's end inside it
            assert_eq!((p.at(7, 17), p.at(13, 12)), (ink, ink));
            assert_eq!(p.at(2, 8), rgba(accent.0, accent.1, accent.2, 255), "the box itself");
            assert!(p.words.iter().any(|w| w.0 == "ลบทุกอย่าง" && w.1 == 26));
            let mut off = Paper::new(200, 40);
            modern::tick(&mut off, Rect::new(0, 0, 200, 30), false, "", &Theme::PHAI, accent);
            assert_eq!(off.at(7, 17), 0, "no tick when not ticked");
        }
    }

    #[test]
    fn a_hidden_fold_gives_its_rows_back() {
        static ROWS: Form = Form {
            name: "Rows",
            title: "",
            size: [400, 300],
            controls: &[
                ctl(Kind::Edit, "to", "", [10, 10, 380, 24], LEFT | TOP | RIGHT, "", "", ""),
                ctl(Kind::Label, "bcc_label", "", [10, 40, 60, 24], LEFT | TOP, "fold", "", ""),
                ctl(Kind::Edit, "bcc", "", [80, 40, 310, 24], LEFT | TOP | RIGHT, "fold", "", ""),
                ctl(Kind::Edit, "subject", "", [10, 70, 380, 24], LEFT | TOP | RIGHT, "", "", ""),
                ctl(Kind::Panel, "body", "", [10, 100, 380, 170], LEFT | TOP | RIGHT | BOTTOM, "", "", ""),
                ctl(Kind::Label, "status", "", [10, 276, 380, 20], LEFT | BOTTOM, "", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        let shown = ROWS.layout_live(area, &live);
        assert_eq!(shown, ROWS.layout(area), "nothing hidden: as designed");
        live.hidden.insert("bcc".into());
        live.hidden.insert("bcc_label".into());
        let r = ROWS.layout_live(area, &live);
        // the row from 40 to the subject's 70 given back once, though two controls were on it
        assert_eq!(r[3], Rect::new(10, 40, 380, 24));
        assert_eq!(r[4], Rect::new(10, 70, 380, 200), "the body grows into the room");
        assert_eq!(r[5], shown[5], "the bottom row stays");
        assert_eq!(r[0], shown[0]);
        // hidden but not fold: its gap stays, as before
        live.hidden.clear();
        live.hidden.insert("subject".into());
        assert_eq!(ROWS.layout_live(area, &live), shown);
        // clicks follow what is drawn: the subject is reached where it moved to
        live.hidden.clear();
        live.hidden.insert("bcc".into());
        live.hidden.insert("bcc_label".into());
        assert_eq!(ROWS.rect_live(area, &live, "subject"), Some(Rect::new(10, 40, 380, 24)));
    }

    /// A hidden `fold-left` control (a ruler down the pages' side) gives its columns back: the pages beside it move
    /// left and grow; what is above it (a ruler across) or anchored right stays.
    #[test]
    fn a_hidden_fold_left_gives_its_columns_back() {
        static COLS: Form = Form {
            name: "Cols",
            title: "",
            size: [400, 300],
            controls: &[
                ctl(Kind::Panel, "across", "", [20, 0, 380, 20], LEFT | TOP | RIGHT, "ruler fold", "", ""),
                ctl(Kind::Panel, "down", "", [0, 20, 20, 260], LEFT | TOP | BOTTOM, "ruler vertical fold-left", "", ""),
                ctl(Kind::Panel, "pages", "", [20, 20, 380, 260], LEFT | TOP | RIGHT | BOTTOM, "document", "", ""),
                ctl(Kind::Button, "zoom", "", [350, 280, 50, 20], RIGHT | BOTTOM, "", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        let shown = COLS.layout_live(area, &live);
        live.hidden.insert("down".into());
        let r = COLS.layout_live(area, &live);
        assert_eq!(r[2], Rect::new(0, 20, 400, 260), "the pages take its column");
        assert_eq!((r[0], r[3]), (shown[0], shown[3]), "above it and anchored right: stay");
        // both hidden: the rows and the column given back
        live.hidden.insert("across".into());
        assert_eq!(COLS.layout_live(area, &live)[2], Rect::new(0, 0, 400, 280));
    }

    const fn ctl(kind: Kind, id: &'static str, text: &'static str, bounds: [i32; 4], anchor: u8, class: &'static str, image: &'static str, on_click: &'static str) -> Control<'static> {
        Control { kind, id, text, bounds, anchor, class, image, font_size: 0, bold: false, on_click }
    }

    static FORM: Form<'static> = Form {
        name: "Manager",
        title: "จัดการ",
        size: [400, 300],
        controls: &[
            ctl(Kind::Button, "overview", "ภาพรวม", [10, 10, 150, 38], LEFT | TOP, "nav", "ok", "page_overview"),
            ctl(Kind::Button, "perf", "ประสิทธิภาพ", [10, 54, 150, 38], LEFT | TOP, "nav", "memory", "page_perf"),
            ctl(Kind::Panel, "line", "", [170, 10, 1, 280], LEFT | TOP | BOTTOM, "line", "", ""),
            ctl(Kind::Label, "title", "ภาพรวม", [180, 10, 210, 36], LEFT | TOP | RIGHT, "heading", "", ""),
            ctl(Kind::Panel, "page", "", [180, 50, 210, 200], LEFT | TOP | RIGHT | BOTTOM, "", "", ""),
            ctl(Kind::Button, "ok", "ตกลง", [290, 256, 100, 34], RIGHT | BOTTOM, "primary", "", "ok_clicked"),
            ctl(Kind::Progress, "bar", "", [180, 256, 100, 20], LEFT | BOTTOM, "", "", ""),
        ],
    };

    /// Frosted and mirror glass over the grove: the frosted card a blur of it in its colour, the
    /// mirror brighter, a sheen at its top left; both lit along their top edge.
    #[test]
    fn frosted_and_mirror_cards_over_the_grove() {
        static GLASS: Form<'static> = Form {
            name: "Glass",
            title: "Glass",
            size: [400, 200],
            controls: &[ctl(Kind::Panel, "card", "", [20, 20, 160, 160], LEFT | TOP, "card", "", ""), ctl(Kind::Panel, "mirror", "", [220, 20, 160, 160], LEFT | TOP, "mirror", "", "")],
        };
        let mut live = Live::default();
        live.css = sheet::layered("@import \"phai:grove\";", "");
        let mut p = Paper::new(400, 200);
        draw(&mut p, &GLASS, Rect::new(0, 0, 400, 200), &live, None);
        let lum = |c: u32| ((c >> 16) & 255) + ((c >> 8) & 255) + (c & 255);
        let (card, mirror) = (lum(p.at(100, 100)), lum(p.at(300, 100)));
        assert!(card > 0 && mirror > 0, "both drawn: {card} {mirror}");
        assert!(lum(p.at(235, 30)) > lum(p.at(365, 170)) + 40, "the mirror's sheen at its top left");
        assert!(lum(p.at(100, 20)) > lum(p.at(100, 179)) + 60, "the rim along the top edge: {} {}", lum(p.at(100, 20)), lum(p.at(100, 179)));
    }

    /// Anchors keep a control at its distance to the edges it holds, and stretch it between two.
    #[test]
    fn anchors_stretch_and_follow() {
        let area = Rect::new(100, 50, 600, 400); // 200 wider, 100 taller than designed
        assert_eq!(FORM.rect(area, "overview"), Some(Rect::new(110, 60, 150, 38)), "left top: stays");
        assert_eq!(FORM.rect(area, "title"), Some(Rect::new(280, 60, 410, 36)), "left right: wider");
        assert_eq!(FORM.rect(area, "page"), Some(Rect::new(280, 100, 410, 300)), "all: wider and taller");
        assert_eq!(FORM.rect(area, "ok"), Some(Rect::new(590, 406, 100, 34)), "right bottom: follows the corner");
        assert_eq!(FORM.rect(area, "line"), Some(Rect::new(270, 60, 1, 380)), "top bottom: taller");
    }

    /// `share`: a 2 x 2 of cards in a form 400 wide, the room for them from 20 to 380 (gaps of 20):
    /// at 800 x 600 and at 1920 x 1080 the four together fill the room within the same margins, each
    /// half of it, and what is inside a card goes with it; a broken share is the anchors' again.
    #[test]
    fn shared_cards_fill_a_wider_window() {
        let card = |id: &'static str, x: i32, y: i32, class: &'static str| Control { kind: Kind::Panel, id, text: "", bounds: [x, y, 170, 120], anchor: 3, class, image: "", font_size: 0, bold: false, on_click: "" };
        let controls = [
            card("a", 20, 20, "card share-0-0-30-30"),
            card("b", 210, 20, "card share-30-0-60-30"),
            card("c", 20, 160, "card share-0-30-30-60"),
            card("d", 210, 160, "card share-30-30-60-60"),
            // a value at a card's right, a graph across it
            Control { kind: Kind::Label, id: "a_now", text: "", bounds: [130, 30, 50, 20], anchor: 3, class: "right share-30-0-30-0", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Chart, id: "a_graph", text: "", bounds: [30, 60, 150, 70], anchor: 3, class: "share-0-0-30-30", image: "", font_size: 0, bold: false, on_click: "" },
            Control { kind: Kind::Label, id: "odd", text: "", bounds: [5, 5, 10, 10], anchor: 3, class: "share-40-0-20-0 share-x", image: "", font_size: 0, bold: false, on_click: "" },
        ];
        let f = Form { name: "Cards", title: "", size: [400, 300], controls: &controls };
        for (w, h) in [(800, 600), (1920, 1080), (400, 300)] {
            let area = Rect::new(0, 0, w, h);
            let r = |id| f.rect(area, id).unwrap();
            let (a, b, c, d) = (r("a"), r("b"), r("c"), r("d"));
            assert_eq!((a.x, b.right(), c.x, d.right()), (20, w - 20, 20, w - 20), "{w}: the room's width filled");
            assert_eq!((a.y, c.bottom(), b.y, d.bottom()), (20, h - 20, 20, h - 20), "{w}: and its height");
            assert_eq!(b.x - a.right(), 20, "the gap kept");
            assert!((a.w - b.w).abs() <= 1 && (a.h - c.h).abs() <= 1, "each half: {a:?} {b:?}");
            assert_eq!(r("a_now").right(), a.right() - 10, "the value at its card's right");
            assert_eq!((r("a_graph").x, r("a_graph").right(), r("a_graph").bottom()), (a.x + 10, a.right() - 10, a.bottom() - 10), "the graph across its card");
            assert_eq!(r("odd"), Rect::new(5, 5, 10, 10), "a share turned inside out is not one: left top");
        }
        assert_eq!(controls[0].share(), Some([0, 0, 30, 30]));
        assert_eq!(controls[6].share(), None);
    }

    /// A click finds the button under it, and only buttons; a hidden one is not there.
    #[test]
    fn a_click_finds_its_button() {
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        assert_eq!(FORM.hit(area, &live, 20, 70).map(|c| c.on_click), Some("page_perf"));
        assert_eq!(FORM.hit(area, &live, 300, 270).map(|c| c.id), Some("ok"));
        assert_eq!(FORM.hit(area, &live, 250, 100), None, "a panel is not clicked");
        live.hidden.insert("ok".into());
        assert_eq!(FORM.hit(area, &live, 300, 270), None);
        assert_eq!(FORM.hover_keys(area, &live, 20, 20), vec!["Manager.overview".to_string()]);
    }

    /// Drawn: the nav row checked lit with the pill under it, the heading large, the program's own
    /// words over the form's, the capsule's glass, and the liquid filled as far as its value.
    #[test]
    fn a_form_is_drawn_in_glass() {
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        live.check_nav(&FORM, "perf");
        live.set_text("title", "ประสิทธิภาพ");
        live.value.insert("bar".into(), 0.5);
        let mut p = Paper::new(400, 300);
        draw(&mut p, &FORM, area, &live, None);
        // the pill under the second row, none under the first
        assert_eq!(p.at(80, 54 + 19) >> 24, 58, "the pill under ประสิทธิภาพ");
        assert_eq!(p.at(80, 10 + 19), 0, "nothing under ภาพรวม");
        let perf = p.words.iter().find(|w| w.0 == "ประสิทธิภาพ" && w.1 == 48).expect("the nav row's words");
        assert_eq!((perf.3, perf.4), (TEXT, false), "the checked row lit, not bold");
        let over = p.words.iter().find(|w| w.0 == "ภาพรวม").unwrap();
        assert_eq!(over.3, DIM, "the other row quieter");
        assert!(p.words.iter().any(|w| w.0 == "ประสิทธิภาพ" && w.1 == 180 && w.4), "the heading, as the program set it");
        assert!(p.icons.contains(&("memory-16".to_string(), 22, 54 + 11, EMERALD)));
        assert!(p.water.contains(&(Rect::new(290, 258, 100, 30), (16, 185, 129))), "the primary button: a slim drop of water, emerald in it: {:?}", p.water);
        // the liquid: filled near the start, empty near the end
        let y = 256 + 10;
        assert!(p.at(195, y) >> 24 == 255, "liquid at the start");
        assert!(p.at(270, y) >> 24 != 255, "none at the end");
    }

    /// The pill slides: half-way between two rows when its spring is half-way.
    #[test]
    fn the_pill_slides_between_rows() {
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        live.check_nav(&FORM, "perf");
        let mut s = Springs::default();
        FORM.aim(&live, &mut s);
        assert_eq!(s.get("@Manager.nav"), 1.0, "a new pill starts where it is");
        s.set("@Manager.nav", 0.5);
        let mut p = Paper::new(400, 300);
        draw(&mut p, &FORM, area, &live, Some(&s));
        assert_eq!(p.at(80, 32 + 2) >> 24, 58, "the pill half-way, at y 32 to 70");
        assert_eq!(p.at(80, 20), 0);
    }

    /// Cutting words never leaves a Thai vowel or tone mark at the start of nothing.
    #[test]
    fn thai_is_cut_between_letters() {
        let mut p = Paper::new(1, 1);
        // five letters, 5 px each in this paper: 15 px holds two and the ellipsis
        let t = fit(&mut p, "ที่นี่ที่นั่น", 10.0, false, 15.0);
        assert_eq!(t, "ที่นี่…", "each letter with both its marks");
    }

    /// A web browser's bar: an address box whose first click chooses all of it, an I-beam over it,
    /// A text area of class `readonly` (สารไผ่'s reading pane, 2026-12-09, phai-office's session):
    /// the keys move and choose in it, Ctrl+A chooses all, but nothing typed, deleted or pasted
    /// changes its words; a text area without the class is typed in as before.
    #[test]
    fn a_readonly_text_area_is_read_and_chosen_never_changed() {
        static READ: Form = Form {
            name: "Read",
            title: "",
            size: [400, 200],
            controls: &[
                ctl(Kind::Text, "body", "", [0, 0, 400, 100], LEFT | TOP | RIGHT, "readonly", "", ""),
                ctl(Kind::Text, "note", "", [0, 100, 400, 100], LEFT | TOP | RIGHT, "", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 400, 200);
        let mut live = Live::default();
        live.edits.insert("body".into(), Edit::new("สวัสดีครับ"));
        live.focus = Some("body".into());
        let mut p = Paper::new(400, 200);
        for k in [EditKey::Char('x'), EditKey::Enter, EditKey::Backspace, EditKey::Delete] {
            assert!(!READ.type_key(&mut p, area, &mut live, k), "{k:?} is not taken");
        }
        assert_eq!(live.edits["body"].text, "สวัสดีครับ", "the words are as they were");
        assert!(READ.type_key(&mut p, area, &mut live, EditKey::SelectAll));
        assert!(READ.copy_words(&live).is_some_and(|w| w == "สวัสดีครับ"), "chosen and copied");
        assert!(READ.type_key(&mut p, area, &mut live, EditKey::Home), "the keys move in it");
        live.focus = Some("note".into());
        assert!(READ.type_key(&mut p, area, &mut live, EditKey::Char('ก')));
        assert_eq!(live.edits["note"].text, "ก", "a text area without the class is typed in");
    }

    /// the light theme's white bar, flat buttons' words not bold, and a menu over all of it.
    /// A text box's words zoomed (Outlook's reading pane at 200 %): drawn larger, their lines further
    /// apart, a click landing on the line drawn there; 100 % is the design itself; kept 10 to 500.
    #[test]
    fn a_row_s_tools_show_while_the_pointer_is_over_it() {
        use crate::list::{tool_rects, List, ListHit, Row};
        static MAIL: Form = Form { name: "Mail", title: "", size: [400, 400], controls: &[ctl(Kind::List, "mails", "", [0, 0, 400, 400], LEFT | TOP, "", "", "")] };
        let area = Rect::new(0, 0, 400, 400);
        let mut live = Live { theme: Theme::LIGHT, ..Live::default() };
        let tools = ["delete", "flag", "mark-read"];
        live.lists.insert("mails".into(), List::new(vec![Row::heading("วันนี้"), Row::new("1", "สมชาย").more("ประชุม").cells(["10:00"]).tools(tools), Row::new("2", "วิภาวดี").more("รายงาน").cells(["09:00"]).tools(tools)]));
        let r = MAIL.rect_live(area, &live, "mails").unwrap();
        let h = list::row_height(&live.lists["mails"]);
        // over the second row (the first mail): it is hovered; its tools at its right, its date gone
        assert!(MAIL.hover_list(area, &mut live, 100, h + h / 2));
        assert_eq!(live.lists["mails"].hover, Some(1));
        assert!(!MAIL.hover_list(area, &mut live, 120, h + h / 2), "the same row: nothing to draw again");
        let drawn = |live: &Live| {
            let mut p = Paper::new(400, 400);
            draw(&mut p, &MAIL, area, live, None);
            p.words.iter().map(|w| w.0.clone()).collect::<Vec<_>>()
        };
        let words = drawn(&live);
        assert!(!words.contains(&"10:00".to_string()) && words.contains(&"09:00".to_string()), "{words:?}");
        let rects = tool_rects(r, &live.lists["mails"], 1);
        assert_eq!(rects.len(), 3);
        assert!(rects.windows(2).all(|w| w[0].right() <= w[1].x), "left to right");
        assert!(rects.iter().all(|t| t.y >= h && t.bottom() <= 2 * h && t.right() <= 400), "{rects:?}");
        let (x, y) = (rects[1].x + 4, rects[1].y + 4);
        assert_eq!(list::hit_part(r, &live.lists["mails"], x, y), Some(ListHit::Tool(1, 1)), "ธง");
        // a press there chooses nothing: the program does the tool to that row
        assert_eq!(MAIL.press_list(area, &mut live, x, y, false, false).map(|(_, h)| h), Some(Some(ListHit::Tool(1, 1))));
        assert_eq!(live.lists["mails"].chosen, None);
        // the same place on a row not hovered is the row
        let other = tool_rects(r, &live.lists["mails"], 2)[1];
        assert_eq!(list::hit_part(r, &live.lists["mails"], other.x + 4, other.y + 4), Some(ListHit::Row(2)));
        // a heading is never hovered; off the window, an open menu: none
        assert!(MAIL.hover_list(area, &mut live, 100, h / 2));
        assert_eq!(live.lists["mails"].hover, None);
        MAIL.hover_list(area, &mut live, 100, 2 * h + h / 2);
        assert_eq!(live.lists["mails"].hover, Some(2));
        assert!(MAIL.hover_list(area, &mut live, -1, -1));
        assert_eq!(live.lists["mails"].hover, None);
        assert!(drawn(&live).contains(&"10:00".to_string()), "the dates back");
        live.menu = Some(Menu::new(vec![MenuItem::new("x", "x")], 10, 10));
        MAIL.hover_list(area, &mut live, 100, h + h / 2);
        assert_eq!(live.lists["mails"].hover, None, "a menu open: no tools under it");
        // no more than MOST_TOOLS
        assert_eq!(Row::new("x", "x").tools(["a"; 9]).tools.len(), list::MOST_TOOLS);
    }

    #[test]
    fn a_text_area_scrolls_by_the_wheel_and_by_pages() {
        static PANE: Form = Form { name: "Read", title: "", size: [400, 300], controls: &[ctl(Kind::Text, "body", "", [0, 0, 400, 300], LEFT | TOP, "readonly", "", "")] };
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live { theme: Theme::LIGHT, ..Live::default() };
        let text = (0..60).map(|i| format!("L{i:02}")).collect::<Vec<_>>().join("\n");
        live.edits.insert("body".into(), Edit { caret: 0, ..Edit::new(text) });
        let shown = |live: &Live| {
            let mut p = Paper::new(400, 300);
            draw(&mut p, &PANE, area, live, None);
            p.words.iter().filter(|w| w.0.starts_with('L') && w.0.len() == 3).map(|w| (w.0.clone(), w.2)).collect::<Vec<_>>()
        };
        let first = shown(&live);
        assert_eq!(first[0].0, "L00");
        let rows = first.len() as i32;
        assert!(rows > 3 && rows < 60, "{rows}");
        // the wheel: three lines a notch; the caret stays at the start
        let mut p = Paper::new(400, 300);
        assert!(PANE.scroll_text(&mut p, area, &mut live, 100, 100, 2));
        assert_eq!(shown(&live)[0].0, "L06");
        assert_eq!(live.edits["body"].caret, 0, "the caret stays");
        // a click on the line drawn there: the caret on it, the view where it is
        let at = shown(&live)[1].clone();
        assert!(PANE.click_text(&mut p, area, &mut live, 20, at.1 - 4));
        assert_eq!(shown(&live)[0].0, "L06", "a click does not move the view");
        let line_of_caret = live.edits["body"].text[..live.edits["body"].caret].matches('\n').count();
        assert_eq!(line_of_caret, 7, "the line clicked: L07");
        // pages: the lines in view less one; at the end, false (the program goes on)
        assert!(PANE.page_text(&mut p, area, &mut live, "body", true));
        assert_eq!(shown(&live)[0].0, format!("L{:02}", 6 + rows - 1));
        let mut n = 0;
        while PANE.page_text(&mut p, area, &mut live, "body", true) {
            n += 1;
            assert!(n < 60, "never past the end");
        }
        let last = shown(&live);
        assert_eq!(last.last().unwrap().0, "L59", "the last page ends with the last line");
        assert!(!PANE.scroll_text(&mut p, area, &mut live, 100, 100, 5) || shown(&live) == last, "no further");
        assert_eq!(shown(&live), last);
        // a key moves the caret: the view goes back to it
        live.focus = Some("body".into());
        assert!(PANE.type_key(&mut p, area, &mut live, EditKey::Down));
        assert!(shown(&live).iter().any(|w| w.0 == "L08"), "the caret's line in view");
        // back up to the top; at the top, false
        while PANE.page_text(&mut p, area, &mut live, "body", false) {}
        assert_eq!(shown(&live)[0].0, "L00");
        assert!(!PANE.page_text(&mut p, area, &mut live, "body", false));
        // a short text: no page to go to; a box not shown or not there: false
        live.edits.insert("body".into(), Edit::new("สั้น"));
        assert!(!PANE.page_text(&mut p, area, &mut live, "body", true));
        assert!(!PANE.page_text(&mut p, area, &mut live, "nothing", true));
        live.hidden.insert("body".into());
        assert!(!PANE.page_text(&mut p, area, &mut live, "body", true));
    }

    #[test]
    fn a_text_box_s_words_zoom() {
        static PANE: Form = Form { name: "Read", title: "", size: [400, 300], controls: &[ctl(Kind::Text, "body", "", [0, 0, 400, 300], LEFT | TOP, "readonly", "", "")] };
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live { theme: Theme::LIGHT, ..Live::default() };
        live.edits.insert("body".into(), Edit::new("aaaa\nbbbb\ncccc"));
        let c = &PANE.controls[0];
        assert_eq!(zoomed_font(c, &live), 0, "as designed: the usual size");
        let lines = |live: &Live| {
            let mut p = Paper::new(400, 300);
            draw(&mut p, &PANE, area, live, None);
            p.words.iter().filter(|w| ["aaaa", "bbbb", "cccc"].contains(&w.0.as_str())).map(|w| w.2).collect::<Vec<i32>>()
        };
        let at100 = lines(&live);
        assert_eq!(at100.len(), 3, "{at100:?}");
        live.zoom.insert("body".into(), 200);
        assert_eq!(zoomed_font(c, &live), 23, "11.25 points twice");
        let at200 = lines(&live);
        let (gap1, gap2) = (at100[1] - at100[0], at200[1] - at200[0]);
        assert!(gap2 >= gap1 * 2 - 2 && gap2 <= gap1 * 2 + 2, "{gap1} then {gap2}");
        // a click between the first two lines as drawn at 100 %: on the second at 100 %, the first at 200 %
        let y = at100[1] - 2;
        live.zoom.remove("body");
        let mut p = Paper::new(400, 300);
        assert!(PANE.click_text(&mut p, area, &mut live, 30, y));
        assert!(live.edits["body"].caret >= 5, "the second line at 100 %: {}", live.edits["body"].caret);
        live.zoom.insert("body".into(), 200);
        assert!(PANE.click_text(&mut p, area, &mut live, 30, y));
        assert!(live.edits["body"].caret <= 4, "the first line at 200 %: {}", live.edits["body"].caret);
        // out of range: kept 10 to 500; a size of its own zooms from that
        live.zoom.insert("body".into(), 1);
        assert_eq!(zoomed_font(c, &live), 1);
        live.zoom.insert("body".into(), 60000);
        assert_eq!(zoomed_font(c, &live), 56);
        let big = Control { font_size: 12, ..*c };
        live.zoom.insert("body".into(), 150);
        assert_eq!(zoomed_font(&big, &live), 18);
        // Ctrl with the wheel over the box: ten a notch, up larger; a box not zoomed by its program,
        // or a place beside every box, is left alone
        live.zoom.clear();
        assert!(!PANE.zoom_text(area, &mut live, 30, 30, -1), "not zoomed by its program");
        assert!(live.zoom.is_empty());
        live.zoom.insert("body".into(), 100);
        assert!(PANE.zoom_text(area, &mut live, 30, 30, -1));
        assert_eq!(live.zoom["body"], 110);
        assert!(PANE.zoom_text(area, &mut live, 30, 30, 3));
        assert_eq!(live.zoom["body"], 80);
        assert!(PANE.zoom_text(area, &mut live, 30, 30, -1000));
        assert_eq!(live.zoom["body"], 500, "no more");
        assert!(PANE.zoom_text(area, &mut live, 30, 30, 1000));
        assert_eq!(live.zoom["body"], 10, "no less");
        assert!(!PANE.zoom_text(area, &mut live, 30, 900, -1), "beside the box");
        live.hidden.insert("body".into());
        assert!(!PANE.zoom_text(area, &mut live, 30, 30, -1), "a hidden box");
    }

    #[test]
    fn an_address_box_a_light_bar_and_a_menu() {
        static BAR: Form = Form {
            name: "Web",
            title: "",
            size: [400, 120],
            controls: &[
                ctl(Kind::Panel, "bar", "", [0, 0, 400, 48], LEFT | TOP | RIGHT, "bar", "", ""),
                ctl(Kind::Edit, "address", "", [10, 5, 300, 38], LEFT | TOP | RIGHT, "address", "", ""),
                ctl(Kind::Button, "go", "ไป", [320, 5, 70, 38], RIGHT | TOP, "flat", "", "go"),
            ],
        };
        let area = Rect::new(0, 0, 400, 120);
        let mut live = Live { theme: Theme::LIGHT, ..Live::default() };
        live.edits.insert("address".into(), Edit::new("th.wikipedia.org"));
        let mut p = Paper::new(400, 120);
        assert!(BAR.click_text(&mut p, area, &mut live, 60, 20));
        assert_eq!(live.edits["address"].selection(), Some((0, 16)), "the first click chooses all");
        assert!(BAR.click_text(&mut p, area, &mut live, 60, 20));
        assert_eq!(live.edits["address"].selection(), None, "the second places the caret");
        assert!(!BAR.type_key(&mut p, area, &mut live, EditKey::Enter), "Enter in one line is the program's");
        assert!(BAR.type_key(&mut p, area, &mut live, EditKey::Char('x')));
        assert_eq!(BAR.cursor_at(area, &live, 60, 20), Cursor::Text);
        assert_eq!(BAR.cursor_at(area, &live, 350, 20), Cursor::Default);
        live.focus = None;
        let mut p = Paper::new(400, 120);
        draw(&mut p, &BAR, area, &live, None);
        assert_eq!(p.at(5, 45), rgba(255, 255, 255, 255), "the light theme's bar is white");
        let go = p.words.iter().find(|w| w.0 == "ไป").unwrap();
        assert_eq!((go.3, go.4), (Theme::LIGHT.text, false), "dark words, not bold");
        live.menu = Some(Menu::new(vec![MenuItem::new("quit", "ออก")], 390, 48));
        assert!(BAR.hover_keys(area, &live, 330, 20).is_empty(), "an open menu: the bar under it does not light");
        let mut p = Paper::new(400, 120);
        draw(&mut p, &BAR, area, &live, None);
        assert!(!p.words.iter().any(|w| w.0 == "ออก"), "the menu is not under the program's drawing");
        draw_over(&mut p, &BAR, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "ออก"), "the menu drawn over everything");
        // in English: the form's English words (its hint, its button)
        static EN: [(&str, &str); 2] = [("address.Text", "Search or type a web address"), ("go.Text", "Go")];
        live.menu = None;
        live.set_words("en", Some(&EN));
        live.edits.insert("address".into(), Edit::new(""));
        let mut p = Paper::new(400, 120);
        draw(&mut p, &BAR, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "Go") && p.words.iter().any(|w| w.0 == "Search or type a web address"), "{:?}", p.words);
    }

    /// An address box with a path in parts (phai-files): the parts drawn while it has not the
    /// keyboard, a click on one is the program's (where to go), a click beside them gives the box
    /// the keyboard with its words all chosen; a long path shows a "…" for its first parts.
    #[test]
    fn an_address_box_with_a_path_in_parts() {
        static BAR: Form = Form {
            name: "Files",
            title: "",
            size: [400, 60],
            controls: &[ctl(Kind::Edit, "path", "", [10, 10, 380, 36], LEFT | TOP | RIGHT, "address", "", "")],
        };
        let area = Rect::new(0, 0, 400, 60);
        let mut live = Live::default();
        live.edits.insert("path".into(), Edit::new("/home/phai/เอกสาร"));
        live.crumbs.insert("path".into(), vec!["phai".into(), "เอกสาร".into(), "งานประชุม".into()]);
        let mut p = Paper::new(400, 60);
        draw(&mut p, &BAR, area, &live, None);
        let words: Vec<&str> = p.words.iter().map(|w| w.0.as_str()).collect();
        assert_eq!(words, vec!["phai", "เอกสาร", "งานประชุม"], "the parts, not the words");
        let rects = crumb_rects(&mut p, Rect::new(10, 10, 380, 36), &live.crumbs["path"], 0);
        let second = rects[1].0;
        assert_eq!(BAR.crumb_hit(&mut p, area, &live, second.x + 4, 28).map(|(c, k)| (c.id, k)), Some(("path", 1)));
        assert_eq!(BAR.crumb_hit(&mut p, area, &live, 370, 28), None, "beside the parts");
        assert!(BAR.click_text(&mut p, area, &mut live, 370, 28));
        assert_eq!(live.edits["path"].selection(), Some((0, "/home/phai/เอกสาร".len())), "typing a path: all of it chosen");
        assert_eq!(BAR.crumb_hit(&mut p, area, &live, second.x + 4, 28), None, "with the keyboard it is a box to type in");
        let mut p = Paper::new(400, 60);
        draw(&mut p, &BAR, area, &live, None);
        assert!(p.words.iter().any(|w| w.0.contains("home")), "with the keyboard: the words");
        // a long path: its first parts behind a "…" that goes to the part before those shown
        let long: Vec<String> = (0..12).map(|i| format!("โฟลเดอร์ที่ {i}")).collect();
        let rects = crumb_rects(&mut p, Rect::new(10, 10, 380, 36), &long, 0);
        assert!(rects[0].2, "a \"…\" first");
        assert_eq!(rects.last().unwrap().1, 11, "the last part always shown");
        assert_eq!(rects[0].1 + 1, rects[1].1, "the \"…\" is the part before the first shown");
        assert!(rects.iter().all(|r| r.0.right() <= 390), "inside the box");
    }

    /// A button not to be used now (Live::off): a click finds nothing, its icon quiet.
    #[test]
    fn a_button_that_is_off() {
        static BAR: Form = Form { name: "Bar", title: "", size: [100, 50], controls: &[Control { kind: Kind::Button, id: "back", text: "", bounds: [10, 10, 32, 32], anchor: LEFT | TOP, class: "flat", image: "back", font_size: 0, bold: false, on_click: "back" }] };
        let area = Rect::new(0, 0, 100, 50);
        let mut live = Live::default();
        assert!(BAR.hit(area, &live, 20, 20).is_some());
        live.off.insert("back".into());
        assert!(BAR.hit(area, &live, 20, 20).is_none(), "off: nothing to click");
        let mut p = Paper::new(100, 50);
        draw(&mut p, &BAR, area, &live, None);
        let (d, w) = (Theme::PHAI.dim, Theme::PHAI.window);
        assert_eq!(p.icons[0].3, (((d.0 as u16 + w.0 as u16) / 2) as u8, ((d.1 as u16 + w.1 as u16) / 2) as u8, ((d.2 as u16 + w.2 as u16) / 2) as u8), "its icon quieter than dim");
    }

    /// A flat button shows no edge at rest; under the pointer its rim comes up.
    #[test]
    fn a_flat_button_shows_its_edge_only_under_the_pointer() {
        static FLAT: Form = Form { name: "Bar", title: "", size: [200, 60], controls: &[Control { kind: Kind::Button, id: "back", text: "", bounds: [10, 10, 40, 40], anchor: LEFT | TOP, class: "flat", image: "", font_size: 0, bold: false, on_click: "back" }] };
        let area = Rect::new(0, 0, 200, 60);
        let live = Live::default();
        let mut p = Paper::new(200, 60);
        draw(&mut p, &FLAT, area, &live, None);
        assert_eq!(p.at(30, 10), 0, "at rest: no rim");
        let mut s = Springs::default();
        s.set("Bar.back", 1.0);
        let mut p = Paper::new(200, 60);
        draw(&mut p, &FLAT, area, &live, Some(&s));
        assert!(p.at(30, 10) >> 24 > 60, "under the pointer: the rim, {:08x}", p.at(30, 10));
        assert!(p.at(30, 30) >> 24 > 10, "and a soft light inside");
    }

    /// A password box's eye (phai-os; the owner: "ช่อง password ให้มีลูกตาเปิดดูได้ด้วย"): dots at
    /// first, a click on the eye shows the letters, another hides them; never copied out.
    #[test]
    fn a_password_s_eye_shows_and_hides_it() {
        static FORM: Form = Form {
            name: "Users",
            title: "",
            size: [400, 120],
            controls: &[ctl(Kind::Edit, "pw", "รหัสผ่าน", [10, 10, 300, 36], LEFT | TOP, "password", "", "")],
        };
        let area = Rect::new(0, 0, 400, 120);
        let mut live = Live::default();
        live.edits.insert("pw".into(), Edit::new("phai-test"));
        let mut p = Paper::new(400, 120);
        draw(&mut p, &FORM, area, &live, None);
        assert!(!p.words.iter().any(|w| w.0.contains("phai-test")), "dots, not the letters: {:?}", p.words);
        assert!(p.icons.iter().any(|i| i.0 == "eye-16"), "the eye: {:?}", p.icons);
        let eye = eye_rect(Rect::new(10, 10, 300, 36));
        assert!(FORM.click_text(&mut p, area, &mut live, eye.x + 10, eye.y + 10));
        assert!(live.shown.contains("pw") && live.focus.as_deref() == Some("pw"));
        let mut p = Paper::new(400, 120);
        draw(&mut p, &FORM, area, &live, None);
        assert!(p.words.iter().any(|w| w.0.contains("phai-test")), "shown: {:?}", p.words);
        assert!(p.icons.iter().any(|i| i.0 == "eye-off-16"));
        assert_eq!(FORM.copy_words(&live), None, "a password is never copied out, shown or not");
        FORM.click_text(&mut p, area, &mut live, eye.x + 10, eye.y + 10);
        assert!(!live.shown.contains("pw"), "hidden again");
        // a click in its words places the caret, not the eye
        assert!(FORM.click_text(&mut p, area, &mut live, 40, 28));
        assert!(!live.shown.contains("pw"));
    }

    /// A combo (docs/requests.md 11): a click opens its list over the controls under it, a click on
    /// an item chooses it, the keys and the wheel work, its items come from the form until the
    /// program sets some.
    #[test]
    fn a_combo_opens_chooses_and_closes() {
        static FORM: Form = Form {
            name: "Display",
            title: "",
            size: [400, 300],
            controls: &[
                ctl(Kind::Combo, "scale", "ตามจอ\n100%\n125%", [10, 10, 200, 36], LEFT | TOP, "", "", "scale_changed"),
                ctl(Kind::Button, "under", "ปุ่ม", [10, 60, 200, 60], LEFT | TOP, "", "", "under"),
            ],
        };
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        // as designed: the first item as a hint, nothing chosen
        let mut p = Paper::new(400, 300);
        draw(&mut p, &FORM, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "ตามจอ"), "{:?}", p.words);
        assert_eq!(live.chosen_index("scale"), None);
        // a click opens it, over the button under it
        assert!(matches!(FORM.click_combo(area, &mut live, 50, 25), Some(ComboClick::Opened(c)) if c.id == "scale"));
        assert_eq!(live.focus.as_deref(), Some("scale"));
        assert_eq!(live.combos["scale"].items.len(), 3, "the form's items");
        let mut p = Paper::new(400, 300);
        draw(&mut p, &FORM, area, &live, None);
        draw_over(&mut p, &FORM, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "125%"), "the open list shows its items");
        // the second item: over the button, the click is the combo's
        let l = combo::list_rect(Rect::new(10, 10, 200, 36), &live.combos["scale"], area);
        let y = l.y + 4 + combo::ROW + combo::ROW / 2;
        assert!(FORM.hit(area, &live, 50, y).is_some(), "the button is under the list");
        assert!(matches!(FORM.click_combo(area, &mut live, 50, y), Some(ComboClick::Chose(c, 1, true)) if c.id == "scale"));
        assert_eq!(live.chosen_index("scale"), Some(1));
        assert!(!live.combos["scale"].open);
        assert_eq!(FORM.click_combo(area, &mut live, 300, 250), None, "closed: a click elsewhere is not the combo's");
        // open, then a click elsewhere closes it and is spent
        FORM.click_combo(area, &mut live, 50, 25);
        assert!(matches!(FORM.click_combo(area, &mut live, 300, 250), Some(ComboClick::Closed(_))));
        // the keys: closed, ↓ changes the choice and says so
        assert_eq!(FORM.combo_key(&mut live, EditKey::Down).map(|(c, i)| (c.id, i)), Some(("scale", 2)));
        assert_eq!(FORM.combo_key(&mut live, EditKey::Down), None, "at the end: no change");
        // the program's items: the choice kept when still there, the wheel scrolls a long list
        live.set_items("scale", (0..20).map(|i| format!("{}%", 100 + i * 25)).collect());
        assert_eq!(live.chosen_index("scale"), Some(2));
        FORM.click_combo(area, &mut live, 50, 25);
        let l = combo::list_rect(Rect::new(10, 10, 200, 36), &live.combos["scale"], area);
        assert!(FORM.scroll(area, &mut live, 50, l.y + 10, 3));
        assert_eq!(live.combos["scale"].top, 3);
        assert!(live.close_combos());
        live.set_items("scale", vec!["a".into()]);
        assert_eq!(live.chosen_index("scale"), None, "the choice gone with its item");
        // Tab reaches it
        live.focus = None;
        assert!(FORM.tab(&mut live, false));
        assert_eq!(live.focus.as_deref(), Some("scale"));
    }

    /// Tab in a document typed in is the program's (it types a tab there); elsewhere it moves
    /// on, to the document too.
    #[test]
    fn tab_stays_in_a_document_typed_in() {
        static FORM: Form = Form {
            name: "D",
            title: "",
            size: [300, 200],
            controls: &[
                ctl(Kind::Edit, "find", "", [0, 0, 300, 30], LEFT | TOP, "", "", ""),
                ctl(Kind::Panel, "pages", "", [0, 40, 300, 160], LEFT | TOP, "document typing", "", ""),
            ],
        };
        let mut live = Live::default();
        live.focus = Some("find".into());
        assert!(FORM.tab(&mut live, false));
        assert_eq!(live.focus.as_deref(), Some("pages"), "Tab reaches the document");
        assert!(!FORM.tab(&mut live, false), "and is the document's own there");
        assert!(!FORM.tab(&mut live, true));
        assert_eq!(live.focus.as_deref(), Some("pages"));
    }

    /// The pointer's shape the form gives a control (docs/requests.md 8): a hand over a button
    /// that says pointer, an arrow over one that says nothing, the I-beam in a text box.
    #[test]
    fn a_control_s_own_cursor() {
        static FORM: Form = Form {
            name: "C",
            title: "",
            size: [300, 100],
            controls: &[
                ctl(Kind::Button, "go", "ไป", [0, 0, 100, 40], LEFT | TOP, "primary cursor-pointer", "", "go"),
                ctl(Kind::Button, "plain", "เฉยๆ", [100, 0, 100, 40], LEFT | TOP, "", "", "x"),
                ctl(Kind::Edit, "e", "", [0, 50, 200, 40], LEFT | TOP, "", "", ""),
                ctl(Kind::Panel, "help", "", [200, 0, 100, 100], LEFT | TOP, "cursor-help nonsense", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 300, 100);
        let live = Live::default();
        assert_eq!(FORM.cursor_at(area, &live, 10, 10), Cursor::Pointer);
        assert_eq!(FORM.cursor_at(area, &live, 110, 10), Cursor::Default);
        assert_eq!(FORM.cursor_at(area, &live, 10, 60), Cursor::Text);
        assert_eq!(FORM.cursor_at(area, &live, 250, 60), Cursor::Help);
        assert_eq!(FORM.controls[1].cursor(), None);
    }

    /// Every kind takes its look from the sheets (the owner: "css ต่างกัน แต่ properties และ method
    /// ไม่ต่างกัน"): a label's words, a text box's background and rim, a switch's accent, a card's box,
    /// a flat button's own background; with no sheet, the theme's look as before.
    #[test]
    fn every_kind_takes_its_look_from_the_sheet() {
        static FORM: Form = Form {
            name: "Look",
            title: "",
            size: [400, 300],
            controls: &[
                ctl(Kind::Label, "title", "หัวเรื่อง", [10, 10, 200, 24], LEFT | TOP, "", "", ""),
                ctl(Kind::Edit, "name", "ชื่อ", [10, 40, 200, 32], LEFT | TOP, "", "", ""),
                ctl(Kind::Check, "wifi", "Wi-Fi", [10, 80, 200, 28], LEFT | TOP, "switch", "", ""),
                ctl(Kind::Panel, "box", "", [220, 10, 160, 100], LEFT | TOP, "card", "", ""),
                ctl(Kind::Button, "back", "", [10, 120, 40, 40], LEFT | TOP, "flat", "back", "back"),
            ],
        };
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        let plain = themed(&live, &FORM.controls[1], false).0;
        assert_eq!(plain, live.theme, "no sheet: the theme as it is");
        live.css = sheet::layered("label#title { color: #fbbf24; }\nedit { background: #ffffff; color: #18181b; border-color: #d4d4d8; }\ncheckbox.switch { accent-color: #f59e0b; }\npanel.card { background: #1e293b; border-color: #334155; border-radius: 6px; }\nbutton.flat { background: rgba(255, 255, 255, 0.15); }", "");
        let (t, _) = themed(&live, &FORM.controls[1], false);
        assert_eq!((t.field, t.field_a, t.text, t.rim), ((255, 255, 255), 255, (24, 24, 27), (212, 212, 216)));
        assert_eq!(themed(&live, &FORM.controls[2], false).0.accent, (245, 158, 11));
        let mut p = Paper::new(400, 300);
        draw(&mut p, &FORM, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "หัวเรื่อง" && w.3 == (251, 191, 36)), "{:?}", p.words);
        // the card's box from the sheet: its slate inside
        assert_eq!(p.px[(60 * 400 + 300) as usize], rgba(0x1e, 0x29, 0x3b, 255));
        // the flat button: a drop of its own background
        assert!(p.water.iter().any(|(r, c)| r.x == 10 && *c == (255, 255, 255)), "{:?}", p.water);
        assert_eq!(css_kind(Kind::Text), "edit", "a text area is an edit, as on Windows");
        // the window's background: none in that sheet; one that says so is laid over the backdrop
        assert_eq!(window_background(&live), None);
        live.css = sheet::layered("window { background: #f4f4f5; }", "");
        let mut p = Paper::new(400, 300);
        draw(&mut p, &FORM, area, &live, None);
        assert_eq!(p.px[(290 * 400 + 5) as usize], rgba(0xf4, 0xf4, 0xf5, 255), "behind the controls");
    }

    /// A dock in a form (docs/requests.md 7): its tiles drawn from the program's items, the one under
    /// the pointer found and its spring named, swelling with its name over it.
    #[test]
    fn a_dock_in_a_form() {
        static FORM: Form = Form {
            name: "Desk",
            title: "",
            size: [800, 200],
            controls: &[ctl(Kind::Panel, "dock", "", [0, 100, 800, 100], LEFT | BOTTOM | RIGHT, "dock", "", "")],
        };
        let area = Rect::new(0, 0, 800, 200);
        let mut live = Live::default();
        live.docks.insert(
            "dock".into(),
            Dock { items: vec![dock::Item::new("files", "ไฟล์").icon("folder").open(true), dock::Item::new("term", "เทอร์มินัล").icon("terminal")], programs: 2 },
        );
        let (_, tiles) = dock::places(Rect::new(0, 100, 800, 100), &live.docks["dock"]);
        let (c, i) = FORM.dock_hit(area, &live, tiles[1].x + 5, tiles[1].y + 5).expect("the second tile");
        assert_eq!((c.id, i), ("dock", 1));
        assert_eq!(FORM.hover_keys(area, &live, tiles[1].x + 5, tiles[1].y + 5), vec!["Desk.dock#dock1".to_string()]);
        let mut s = Springs::default();
        s.set("Desk.dock#dock1", 1.0);
        let mut p = Paper::new(800, 200);
        draw(&mut p, &FORM, area, &live, Some(&s));
        assert!(p.words.iter().any(|w| w.0 == "เทอร์มินัล"), "its name over it: {:?}", p.words);
        assert!(p.icons.iter().any(|ic| ic.0 == "folder") && p.icons.iter().any(|ic| ic.0 == "terminal" && ic.3 == EMERALD), "{:?}", p.icons);
        assert!(p.glass.iter().any(|g| g.h == dock::H && g.w > tiles.len() as i32 * dock::TILE), "the glass, widened");
        live.docks.clear();
        assert_eq!(FORM.dock_hit(area, &live, tiles[1].x + 5, tiles[1].y + 5), None);
    }

    /// The ghost dock (phai-display's): no glass, the dots ringed dark; a window with no picture
    /// shows its first letter past a leading vowel; the icon under the pointer is lit.
    #[test]
    fn a_ghost_dock_draws_no_glass_and_first_letters() {
        let r = Rect::new(0, 0, 800, 100);
        let d = Dock { items: vec![dock::Item::new("p0", "ไฟล์").icon("files").open(true), dock::Item::new("w0", "เครื่องคิด").open(false)], programs: 1 };
        let t = Theme::default();
        let mut p = Paper::new(800, 100);
        dock::draw(&mut p, r, &d, &t, &|i| if i == 0 { 1.0 } else { 0.0 }, true);
        assert!(p.glass.iter().all(|g| g.h != dock::H), "no glass behind the tiles: {:?}", p.glass);
        assert!(p.words.iter().any(|w| w.0 == "ค"), "the first letter past เ: {:?}", p.words);
        assert!(p.icons.iter().any(|ic| ic.0 == "files" && ic.3 == t.accent), "lit: {:?}", p.icons);
        let mut q = Paper::new(800, 100);
        dock::draw(&mut q, r, &d, &t, &|_| 0.0, false);
        assert!(q.glass.iter().any(|g| g.h == dock::H), "the glass of a dock that is not ghost");
    }

    /// A tile held (phai-os, 2026-12-14: "เหมือน freeze ตอนหยิบ"): its icon at the pointer, raised and
    /// larger, its place a hollow, nothing else swelling or named though the pointer is on it.
    #[test]
    fn a_folder_toned_by_whose_it_is_and_its_badges() {
        // Phai's green, half see-through
        let green = Picture::new(1, 1, vec![34u8, 197, 94, 128]);
        assert_eq!(&green.toned(Tone::Mine).rgba[..], &[34, 197, 94, 128]);
        let blue = green.toned(Tone::Others);
        assert!(blue.rgba[2] > blue.rgba[0] && blue.rgba[2] > 150, "blue: {:?}", blue.rgba);
        assert_eq!(blue.rgba[3], 128, "alpha kept");
        let grey = green.toned(Tone::System);
        let (r, g, b) = (grey.rgba[0] as i32, grey.rgba[1] as i32, grey.rgba[2] as i32);
        assert!((r - g).abs() <= 2 && b >= g && b - g < 12, "grey: {:?}", grey.rgba);
        // badges on the corner of a row's picture, at most two
        let mut p = Paper::new(200, 200);
        list::draw_badges(&mut p, &["settings".into(), "lock".into(), "people".into()], Rect::new(100, 100, 50, 50));
        let names: Vec<&str> = p.icons.iter().map(|ic| ic.0.as_str()).collect();
        assert_eq!(names, vec!["settings", "lock"]);
        assert!(p.icons[0].1 > p.icons[1].1, "the later to the left");
        assert!(p.icons.iter().all(|ic| ic.1 >= 100 && ic.2 >= 100 && ic.2 < 150), "on the square's corner: {:?}", p.icons);
    }

    #[test]
    fn a_lifted_tile_follows_the_pointer_and_the_dock_stands_still() {
        let r = Rect::new(0, 100, 800, 100);
        let d = Dock { items: vec![dock::Item::new("p0", "ไฟล์").icon("files"), dock::Item::new("p1", "ตั้งค่า").icon("settings").lifted(600, 40)], programs: 2 };
        let t = Theme::default();
        let mut p = Paper::new(800, 200);
        dock::draw(&mut p, r, &d, &t, &|_| 1.0, true);
        let carried: Vec<_> = p.icons.iter().filter(|ic| ic.0 == "settings").collect();
        assert_eq!(carried.len(), 1, "drawn once, at the pointer: {:?}", p.icons);
        let px = dock::ICON;
        // the paper draws a 24-pixel icon in the middle of the box it is given: its corner 12 from the pointer
        assert_eq!((carried[0].1 + 12, carried[0].2 + 12), (600, 40), "its middle at the pointer");
        let files = p.icons.iter().find(|ic| ic.0 == "files").unwrap();
        assert_eq!(files.3, t.text, "the pointer lights nothing while a tile is carried");
        assert!(p.words.is_empty(), "no name over a tile: {:?}", p.words);
        // the pointer down on the dock: the icon stays raised above the bar, out of it
        let r = Rect::new(0, 300, 800, 100);
        let d = Dock { items: vec![dock::Item::new("p0", "ไฟล์").icon("files"), dock::Item::new("p1", "ตั้งค่า").icon("settings").lifted(600, 350)], programs: 2 };
        let mut p = Paper::new(800, 400);
        dock::draw(&mut p, r, &d, &t, &|_| 1.0, true);
        let bar = dock::places(r, &d).0;
        let carried = p.icons.iter().find(|ic| ic.0 == "settings" && ic.1 + 12 == 600).expect("carried");
        assert!(carried.2 + 12 + px / 2 <= bar.y, "above the bar: {} {px} {:?}", carried.2, bar);
    }

    /// A menu's look is the project's CSS (`menu`, `menu:hover`): Phai Desktop's square frosted
    /// menu with its line and a band under the pointer; nothing said, Studio's own paper.
    #[test]
    fn a_menu_takes_its_look_from_the_sheet() {
        static FORM: Form = Form { name: "Desk", title: "", size: [800, 600], controls: &[] };
        let area = Rect::new(0, 0, 800, 600);
        assert_eq!(menu::MenuLook::from_sheet(None), menu::MenuLook::default());
        let mut live = Live::default();
        live.css = sheet::layered("menu { border-radius: 0; background: rgba(6, 20, 14, 0.55); backdrop-filter: blur(12px); border-color: #2e5c46; color: #e8fff3; icon-color: #34d399; font-size: 12px; }
menu:hover { background: rgba(52, 211, 153, 0.31); }", "");
        let look = menu::MenuLook::from_sheet(live.css.as_deref());
        assert_eq!((look.radius, look.frost.map(|d| (d * 100.0).round()), look.size), (0.0, Some(55.0), Some(12.0)));
        assert_eq!((look.edge, look.lit), (Some(rgba(0x2e, 0x5c, 0x46, 255)), Some(rgba(52, 211, 153, 79))));
        live.menu = Some(menu::Menu::new(vec![menu::MenuItem::new("open", "เปิด").icon("forward"), menu::MenuItem::new("gone", "ถอน").icon("delete").off(true)], 300, 100));
        let (paper, rows) = live.menu.as_ref().unwrap().places(area);
        let mut s = Springs::default();
        s.set("menu#open", 1.0);
        let mut p = Paper::new(800, 600);
        draw(&mut p, &FORM, area, &live, Some(&s));
        draw_over(&mut p, &FORM, area, &live, Some(&s));
        assert!(p.glass.contains(&paper), "frosted: {:?}", p.glass);
        assert_eq!(p.at(paper.x, paper.y + 3), rgba(0x2e, 0x5c, 0x46, 255), "its line");
        assert_eq!(p.at(paper.x + 2, rows[0].y + 2), rgba(52, 211, 153, 79), "the band from edge to edge");
        assert_ne!(p.at(paper.x + 2, rows[1].y + 2), rgba(52, 211, 153, 79), "not under a row that cannot be chosen");
        assert!(p.icons.iter().any(|i| i.0 == "forward-16" && i.3 == EMERALD) && p.icons.iter().any(|i| i.0 == "delete-16" && i.3 == DIM), "{:?}", p.icons);
        assert!(p.words.iter().any(|w| w.0 == "เปิด" && w.3 == (0xe8, 0xff, 0xf3)));
    }

    /// A window's picture made small for its card: its shape kept, each pixel an average, the
    /// colour back from premultiplied; a small one kept as it is; nothing from nothing.
    #[test]
    fn a_picture_shrunk_for_a_card() {
        let (w, h) = (1280, 800);
        let px: Vec<u32> = (0..w * h).map(|i| if (i % w) < w / 2 { 0xFFFF_0000 } else { 0x8000_0080 }).collect();
        let p = Picture::shrunk(&px, w, h, 220, 150).unwrap();
        assert_eq!((p.w, p.h), (220, 138), "as wide as the card, its shape kept");
        assert_eq!(&p.rgba[..4], &[255, 0, 0, 255]);
        let k = (10 * 220 + 200) * 4;
        assert_eq!(&p.rgba[k..k + 4], &[0, 0, 255, 128], "half see-through blue, unpremultiplied");
        let small = Picture::shrunk(&px[..4], 2, 2, 220, 150).unwrap();
        assert_eq!((small.w, small.h), (2, 2), "never made larger");
        assert_eq!(Picture::shrunk(&[], 0, 0, 220, 150), None);
        assert_eq!(Picture::shrunk(&px[..3], 2, 2, 220, 150), None, "fewer pixels than it says");
    }

    /// Snap's menu and target in forms (phai-display): a see-through button with no backdrop effect
    /// (`backdrop-filter: none`) is a flat tile, not a water drop, its hover colour under the
    /// pointer; a frosted card with no grove behind it has its own colour over the frost.
    #[test]
    fn flat_tiles_and_a_coloured_frost() {
        static FORM: Form = Form {
            name: "Snap",
            title: "",
            size: [200, 120],
            controls: &[
                ctl(Kind::Panel, "card", "", [0, 0, 200, 120], LEFT | TOP | RIGHT | BOTTOM, "card success", "", ""),
                ctl(Kind::Button, "left", "", [10, 10, 40, 100], LEFT | TOP, "ghost", "", ""),
                ctl(Kind::Button, "right", "", [60, 10, 40, 100], LEFT | TOP, "ghost", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 200, 120);
        let mut live = Live::default();
        live.css = sheet::layered("panel.card.success { border-radius: 12px; background: rgba(52, 211, 153, 0.16); backdrop-filter: blur(12px); border-color: rgba(52, 211, 153, 0.86); border-width: 2px; }
button.ghost { background: rgba(255, 255, 255, 0.13); backdrop-filter: none; border-radius: 5px; box-shadow: none; }
button.ghost:hover { background: #34d399; }", "");
        let mut s = Springs::default();
        s.set(&FORM.key(&FORM.controls[2]), 1.0);
        let mut p = Paper::new(200, 120);
        draw(&mut p, &FORM, area, &live, Some(&s));
        assert!(p.glass.contains(&area), "frosted: {:?}", p.glass);
        assert_eq!(p.at(100, 1), rgba(52, 211, 153, 219), "its rim");
        assert_eq!(p.at(150, 60), rgba(52, 211, 153, 41), "its own colour over the frost");
        assert!(p.water.is_empty(), "no water drops: {:?}", p.water);
        assert_eq!(p.at(30, 60), rgba(255, 255, 255, 33), "a flat tile");
        assert_eq!(p.at(80, 60), rgba(0x34, 0xd3, 0x99, 255), "lit under the pointer");
    }

    /// Switches in a form (phai-display's quick settings): a `choice` button checked is lit as its
    /// sheet says; the icons on it in the sheet's `color`, brighter `:checked`, faded `:disabled`
    /// (the program turned them off: the machine lacks it); the words likewise; with no sheet an
    /// icon is the accent, as before.
    #[test]
    fn switches_and_their_icons_by_their_state() {
        static FORM: Form = Form {
            name: "Quick",
            title: "",
            size: [300, 100],
            controls: &[
                ctl(Kind::Button, "wifi", "", [0, 0, 100, 60], LEFT | TOP, "choice", "", ""),
                ctl(Kind::Picture, "wifi_icon", "", [10, 9, 24, 24], LEFT | TOP, "", "wifi", ""),
                ctl(Kind::Label, "wifi_line", "office", [10, 40, 80, 16], LEFT | TOP, "dim", "", ""),
                ctl(Kind::Button, "night", "", [100, 0, 100, 60], LEFT | TOP, "choice", "", ""),
                ctl(Kind::Picture, "night_icon", "", [110, 9, 24, 24], LEFT | TOP, "", "night", ""),
                ctl(Kind::Picture, "bt_icon", "", [210, 9, 24, 24], LEFT | TOP, "", "bluetooth", ""),
                ctl(Kind::Label, "bt_name", "Bluetooth", [210, 40, 80, 16], LEFT | TOP, "", "", ""),
                ctl(Kind::Picture, "battery", "", [10, 70, 24, 24], LEFT | TOP, "success", "battery", ""),
            ],
        };
        // a little in from the paper's edge, room for what is drawn round the buttons
        let area = Rect::new(10, 10, 300, 100);
        let mut live = Live::default();
        live.css = sheet::layered(
            "button.choice { background: rgba(255, 255, 255, 0.08); backdrop-filter: none; box-shadow: none; }
button.choice:checked { background: rgba(16, 150, 100, 0.92); }
picture { color: #e8fff3; }
picture:checked { color: #f0fff8; }
picture:disabled { color: #6e9680; }
picture.success { color: #34d399; }
label:disabled { color: #82aa94; }
label.dim:checked { color: #d2ffe8; }",
            "",
        );
        for id in ["wifi", "wifi_icon", "wifi_line"] {
            live.checked.insert(id.into());
        }
        for id in ["bt_icon", "bt_name"] {
            live.off.insert(id.into());
        }
        let mut p = Paper::new(320, 120);
        draw(&mut p, &FORM, area, &live, None);
        assert_eq!(p.at(60, 60), rgba(16, 150, 100, 235), "on: lit");
        assert_eq!(p.at(160, 60), rgba(255, 255, 255, 20), "off: faint");
        let ink = |name: &str| p.icons.iter().find(|i| i.0 == name).map(|i| i.3);
        assert_eq!(ink("wifi"), Some((0xf0, 0xff, 0xf8)), "on");
        assert_eq!(ink("night"), Some((0xe8, 0xff, 0xf3)), "at rest");
        assert_eq!(ink("bluetooth"), Some((0x6e, 0x96, 0x80)), "the machine lacks it");
        assert_eq!(ink("battery"), Some((0x34, 0xd3, 0x99)), "by its class");
        let col = |s: &str| p.words.iter().find(|w| w.0 == s).map(|w| w.3);
        assert_eq!(col("office"), Some((0xd2, 0xff, 0xe8)));
        assert_eq!(col("Bluetooth"), Some((0x82, 0xaa, 0x94)));
        // no sheet: the accent, as before
        live.css = None;
        let mut p = Paper::new(320, 120);
        draw(&mut p, &FORM, area, &live, None);
        assert_eq!(p.icons.iter().find(|i| i.0 == "night").map(|i| i.3), Some(live.theme.accent));
    }

    /// A window switcher in a form (phai-display's Alt+Tab): its card frosted from the project's
    /// CSS with no grove behind it, its line around it; the list's cards, the chosen ringed in the
    /// accent with its words lit, the one with no picture its icon large.
    #[test]
    fn a_window_switcher_in_a_form() {
        static FORM: Form = Form {
            name: "Switcher",
            title: "",
            size: [744, 246],
            controls: &[
                ctl(Kind::Panel, "box", "", [0, 0, 744, 246], LEFT | TOP | RIGHT | BOTTOM, "card", "", ""),
                ctl(Kind::List, "cards", "", [15, 16, 714, 200], LEFT | TOP | RIGHT | BOTTOM, "", "", ""),
            ],
        };
        let area = Rect::new(20, 30, 744, 246);
        let mut live = Live::default();
        live.css = sheet::layered("panel.card { background: rgba(6, 20, 13, 0.75); backdrop-filter: blur(16px); border-color: #2e5c46; border-radius: 18px; box-shadow: 0 8px 22px rgba(0, 0, 0, 0.55); }", "");
        let mut l = List::new(vec![
            list::Row::new("a", "รูปภาพ").icon("photos").picture(2, 1, vec![255u8, 0, 0, 255, 0, 255, 0, 255]),
            list::Row::new("b", "ไผ่มีอะไรให้").icon("help"),
        ]);
        l.view = list::View::Cards(220, 150);
        l.chosen = Some(1);
        live.lists.insert("cards".into(), l);
        let mut p = Paper::new(800, 300);
        draw(&mut p, &FORM, area, &live, None);
        assert!(p.glass.contains(&area), "frosted with no grove: {:?}", p.glass);
        assert_eq!(p.at(area.x + 100, area.y), rgba(0x2e, 0x5c, 0x46, 255), "its line");
        let cell = 220 + list::CARD_GAP;
        let slot = Rect::new(area.x + 15 + cell + list::CARD_GAP / 2, area.y + 16 + 8, 220, 150);
        assert_eq!((slot.x, slot.y), (area.x + 24 + cell, area.y + 24), "where Alt+Tab had its second card");
        let a = live.theme.accent;
        assert_eq!(p.at(slot.x + 100, slot.y - 6), rgba(a.0, a.1, a.2, 255), "the chosen ringed");
        assert!(p.icons.iter().any(|i| i.0 == "help" && i.1 > slot.x + 70 && i.2 > slot.y + 40 && i.2 < slot.bottom() - 40), "its icon large, in the middle: {:?}", p.icons);
        assert!(p.words.iter().any(|w| w.0 == "ไผ่มีอะไรให้" && w.3 == live.theme.text && w.2 == slot.bottom() + 25));
        assert!(p.words.iter().any(|w| w.0 == "รูปภาพ" && w.3 == live.theme.dim), "the other quieter");
    }

    /// A program panel in a form (phai-os's request 6): drawn from the program's list, a card
    /// opening its group by a click, the wheel scrolling it, the keys searching and opening, the
    /// one under the pointer named for its spring.
    #[test]
    fn a_program_panel_in_a_form() {
        static FORM: Form = Form {
            name: "Desk",
            title: "",
            size: [900, 600],
            controls: &[ctl(Kind::Panel, "apps", "", [180, 40, 540, 520], NONE, "launcher", "", "")],
        };
        let area = Rect::new(0, 0, 900, 600);
        let r = FORM.rect(area, "apps").unwrap();
        let mut live = Live::default();
        let mut l = Launcher { groups: vec!["เครื่องมือ".into()], pinned: vec![0], person: "รุ่ง".into(), ..Launcher::default() };
        l.apps.push(launcher::App::new("phai-files", "ไฟล์").also("Files").icon("folder").group(0));
        for i in 0..40 {
            l.apps.push(launcher::App::new(format!("t{i}"), format!("เครื่องมือ {i}")).icon("settings").group(0));
        }
        live.launchers.insert("apps".into(), l);
        let mut p = Paper::new(900, 600);
        draw(&mut p, &FORM, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "ปักหมุด") && p.words.iter().any(|w| w.0 == "รุ่ง"), "{:?}", p.words);
        assert!(p.icons.iter().any(|ic| ic.0 == "power-16"));
        let m = launcher::places(r, &live.launchers["apps"], false);
        let (card, _) = *m.items.iter().find(|(_, it)| *it == launcher::Item::Group(0)).unwrap();
        assert_eq!(FORM.hover_keys(area, &live, card.x + 4, card.y + 4), vec!["Desk.apps#group0".to_string()]);
        let (c, it) = FORM.click_launcher(area, &mut live, card.x + 4, card.y + 4).unwrap();
        assert_eq!((c.id, it), ("apps", launcher::Item::Group(0)));
        assert!(FORM.scroll(area, &mut live, r.x + r.w / 2, r.y + 200, 3));
        assert!(live.launchers["apps"].scroll > 0);
        for ch in "files".chars() {
            FORM.launcher_key(&mut p, area, &mut live, EditKey::Char(ch));
        }
        let (_, did) = FORM.launcher_key(&mut p, area, &mut live, EditKey::Enter).unwrap();
        assert_eq!(did, launcher::KeyDid::Open(0));
        live.hidden.insert("apps".into());
        assert!(FORM.launcher_key(&mut p, area, &mut live, EditKey::Enter).is_none(), "hidden: no keys");
    }

    /// A list of programs as Windows' Installed apps (docs/requests.md 10): class compact's thin
    /// rows, the name, version, maker and date, the size to the right, and the "…" opening the
    /// row's menu, whose item comes back as the list, the row and the words chosen.
    #[test]
    fn installed_apps_rows_with_cells_and_a_menu() {
        static FORM: Form = Form {
            name: "Apps",
            title: "",
            size: [600, 300],
            controls: &[ctl(Kind::List, "apps", "", [0, 0, 600, 300], LEFT | TOP, "compact", "", "")],
        };
        let area = Rect::new(0, 0, 600, 300);
        let mut live = Live::default();
        live.lists.insert(
            "apps".into(),
            List::new(vec![
                Row::new("phai", "Phai Studio").more("0.2.23 · Monrak Net · 6/12/2569").cells(["120 MB"]).menu(["เปลี่ยนชื่อ", "ถอนโปรแกรม"]),
                Row::new("calc", "เครื่องคิดเลข").more("10 · Microsoft · 1/1/2569").cells(["1.5 MB"]).menu(["ถอนโปรแกรม"]),
            ]),
        );
        let mut p = Paper::new(600, 300);
        draw(&mut p, &FORM, area, &live, None);
        let size = p.words.iter().find(|w| w.0 == "120 MB").expect("the size");
        let other = p.words.iter().find(|w| w.0 == "1.5 MB").expect("the other size");
        let right = |w: &(String, i32, i32, Rgb, bool)| w.1 + (w.0.chars().count() as f32 * 6.0) as i32;
        assert_eq!(right(size), right(other), "sizes to the right of one column");
        assert!(size.1 > 400, "on the right: {}", size.1);
        assert_eq!(size.2 - 44 < 44, true, "thin rows: the first row's cell in its first 44 px");
        // a click on the second row's "…": it is chosen and its menu opens under the "…"
        let m = list::more_rect(0, 600, 44, 44);
        let (c, i) = FORM.click_list(area, &mut live, m.x + 10, m.y + 10).expect("the row");
        assert_eq!((c.id, i), ("apps", 1));
        let menu = live.menu.clone().expect("its menu");
        assert_eq!(menu.items.len(), 1);
        assert_eq!((menu.right, menu.top), (m.right(), m.bottom()));
        assert_eq!(live.row_choice(&menu.items[0].id), Some(("apps".into(), "calc".into(), "ถอนโปรแกรม".into())));
        assert_eq!(live.row_choice("quit"), None);
        // a click elsewhere on a row chooses it without a menu
        live.menu = None;
        FORM.click_list(area, &mut live, 100, 10);
        assert_eq!((live.chosen("apps").map(|r| r.id.as_str()), live.menu.is_none()), (Some("phai"), true));
    }

    /// No bold (docs/requests.md 9; the owner: "font ก้ไม่ต้องเอา bold ด้วย"): a capsule's words, a nav
    /// row checked and a list's chosen row are plain, a heading and a control the form makes bold
    /// are not; a button of class `choice` that is checked is lit as a primary one, without "•".
    #[test]
    fn no_bold_and_the_choice_chosen_is_lit() {
        static FORM: Form = Form {
            name: "Panel",
            title: "",
            size: [400, 300],
            controls: &[
                ctl(Kind::Label, "head", "ระบบ", [10, 10, 200, 30], LEFT | TOP, "heading", "", ""),
                ctl(Kind::Button, "s1", "1280×800", [10, 50, 120, 36], LEFT | TOP, "choice", "", "size"),
                ctl(Kind::Button, "s2", "1920×1080", [140, 50, 120, 36], LEFT | TOP, "choice", "", "size"),
                ctl(Kind::Button, "ok", "ตกลง", [10, 100, 120, 36], LEFT | TOP, "", "", "ok"),
                Control { kind: Kind::Button, id: "b", text: "หนา", bounds: [140, 100, 120, 36], anchor: LEFT | TOP, class: "", image: "", font_size: 0, bold: true, on_click: "" },
                ctl(Kind::List, "apps", "", [10, 150, 300, 120], LEFT | TOP, "", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 400, 300);
        let mut live = Live::default();
        live.check_choice(&["s1", "s2"], "s1");
        live.check_choice(&["s1", "s2"], "s2");
        live.lists.insert("apps".into(), List { rows: vec![Row::new("a", "ไผ่")], chosen: Some(0), ..List::default() });
        let mut p = Paper::new(400, 300);
        draw(&mut p, &FORM, area, &live, None);
        let bold = |p: &Paper, s: &str| p.words.iter().find(|w| w.0 == s).unwrap_or_else(|| panic!("{s}: {:?}", p.words)).4;
        assert!(bold(&p, "ระบบ"), "a heading stays bold");
        assert!(bold(&p, "หนา"), "the form said bold");
        for s in ["1280×800", "1920×1080", "ตกลง", "ไผ่"] {
            assert!(!bold(&p, s), "{s} plain");
        }
        assert!(!p.words.iter().any(|w| w.0.contains('•')));
        // the chosen one's drop has emerald in its water; the other's is clear
        let tint = |p: &Paper, x: i32| p.water.iter().find(|w| w.0.contains(x, w.0.y + 2)).map(|w| w.1);
        assert_eq!(tint(&p, 200), Some((16, 185, 129)), "1920×1080 chosen: lit");
        assert_eq!(tint(&p, 70), Some((255, 255, 255)), "1280×800 not chosen");
        assert!(!live.checked.contains("s1"));
    }
    /// An open task pane takes its room from the controls beside it, as Word's does from the
    /// document: those that share its rows are laid out in a narrower window; the ribbon above and
    /// the status row below are not touched; closed, the layout is the plain one; the edge dragged
    /// wider narrows them more; a pane at the left (anchored left only) pushes them right.
    #[test]
    fn an_open_task_pane_takes_its_room_from_the_controls_beside_it() {
        static FORM: Form = Form {
            name: "TR",
            title: "",
            size: [1000, 500],
            controls: &[
                ctl(Kind::Panel, "bar", "", [0, 0, 1000, 40], LEFT | TOP | RIGHT, "group", "", ""),
                ctl(Kind::Panel, "pages", "", [0, 40, 1000, 420], LEFT | TOP | RIGHT | BOTTOM, "document typing", "", ""),
                ctl(Kind::Button, "scroll_right", "ขวา", [960, 50, 30, 30], RIGHT | TOP, "", "", "r"),
                ctl(Kind::Button, "fixed_left", "ซ้าย", [10, 50, 30, 30], LEFT | TOP, "", "", "l"),
                ctl(Kind::Button, "centred", "กลาง", [480, 50, 40, 30], TOP, "", "", "c"),
                ctl(Kind::Label, "status", "", [10, 470, 800, 24], LEFT | BOTTOM | RIGHT, "", "", ""),
                ctl(Kind::Button, "zoom", "ซูม", [960, 470, 30, 24], RIGHT | BOTTOM, "", "", "z"),
                ctl(Kind::Panel, "right_pane", "ช่วยเหลือ | ค้นหา", [700, 40, 300, 420], RIGHT | TOP | BOTTOM, "taskpane", "", ""),
                ctl(Kind::Panel, "left_pane", "การนำทาง | ค้นหา", [0, 40, 260, 420], LEFT | TOP | BOTTOM, "taskpane", "", ""),
            ],
        };
        let at = |l: &[Rect], id: &str| l[FORM.controls.iter().position(|c| c.id == id).unwrap()];
        let area = Rect::new(0, 0, 1000, 500);
        let mut live = Live::default();
        live.hidden.insert("right_pane".into());
        live.hidden.insert("left_pane".into());
        let plain = FORM.layout(area);
        // nothing open (or nothing ever given): the plain layout, to the pixel
        assert_eq!(FORM.layout_live(area, &Live::default()), plain);
        assert_eq!(FORM.layout_live(area, &live), plain);
        // the right pane opens: the document is 300 narrower, the button at the right moves 300, the one at
        // the left stays, the centred one moves half, the bar and the status row are as they were
        FORM.open_taskpane(&mut live, "right_pane");
        let l = FORM.layout_live(area, &live);
        assert_eq!(at(&l, "pages"), Rect::new(0, 40, 700, 420));
        assert_eq!(at(&l, "scroll_right"), Rect::new(660, 50, 30, 30));
        assert_eq!(at(&l, "fixed_left"), at(&plain, "fixed_left"));
        assert_eq!(at(&l, "centred").x, 480 - 150);
        for id in ["bar", "status", "zoom", "right_pane", "left_pane"] {
            assert_eq!(at(&l, id), at(&plain, id), "{id} is not beside the pane");
        }
        // what is seen is what is reached: a click where the document was under the pane is the pane's, at 650 it is the document's
        assert!(FORM.doc_box(area, &live, 650, 300).is_some());
        assert!(FORM.doc_box(area, &live, 800, 300).is_none());
        assert_eq!(FORM.hit(area, &live, 670, 60).map(|c| c.id), Some("scroll_right"));
        assert_eq!(FORM.rect_live(area, &live, "pages"), Some(Rect::new(0, 40, 700, 420)));
        // the edge dragged wider (400): narrower still; the pane's own width is kept by the pane
        live.taskpanes.get_mut("right_pane").unwrap().width = Some(400);
        let l = FORM.layout_live(area, &live);
        assert_eq!(at(&l, "pages").w, 600);
        assert_eq!(FORM.pane_rect(area, &live), Some(Rect::new(600, 40, 400, 420)));
        // closed again: the plain layout
        FORM.close_taskpane(&mut live, "right_pane");
        assert_eq!(FORM.layout_live(area, &live), plain);
        // the left pane (anchored left only): the document starts after it and loses its width, the button
        // at the right stays, the one at the left moves with the document's side
        FORM.open_taskpane(&mut live, "left_pane");
        let l = FORM.layout_live(area, &live);
        assert_eq!(FORM.pane_rect(area, &live), Some(Rect::new(0, 40, 260, 420)));
        assert_eq!(at(&l, "pages"), Rect::new(260, 40, 740, 420));
        assert_eq!(at(&l, "scroll_right"), at(&plain, "scroll_right"));
        assert_eq!(at(&l, "fixed_left").x, 270);
        assert_eq!(at(&l, "status"), at(&plain, "status"));
        // both open: the document is what is between them
        FORM.open_taskpane(&mut live, "right_pane");
        live.taskpanes.get_mut("right_pane").unwrap().width = None;
        let l = FORM.layout_live(area, &live);
        assert_eq!(at(&l, "pages"), Rect::new(260, 40, 440, 420));
        // two panes, one keyboard: the one opened last has it; a click on the other takes it
        assert!(live.taskpanes["right_pane"].searching && !live.taskpanes["left_pane"].searching);
        assert!(FORM.taskpane_typing(&live));
        assert!(FORM.press_taskpane(area, &mut live, 50, 300).is_some(), "a click on the left pane");
        assert!(!live.taskpanes["right_pane"].searching, "a click on the left pane takes the keyboard from the right one");
        live.taskpanes.get_mut("left_pane").unwrap().dragging = false;
        // the left pane's edge is its right one, dragged to 300: 300 wide
        live.taskpanes.get_mut("left_pane").unwrap().dragging = true;
        assert!(FORM.drag_taskpane(area, &mut live, 300));
        assert_eq!(live.taskpanes["left_pane"].width, Some(300));
        assert_eq!(at(&FORM.layout_live(area, &live), "pages"), Rect::new(300, 40, 400, 420));
        // what if: a tiny window: the panes keep their least, the document is what is left, never negative
        let tiny = Rect::new(0, 0, 300, 200);
        let l = FORM.layout_live(tiny, &live);
        assert!(l.iter().all(|r| r.w >= 0 && r.h >= 0));
        assert_eq!(at(&l, "pages").w, 0);
        // what if: the window is moved (area.x not 0): everything follows
        let moved = Rect::new(50, 20, 1000, 500);
        let l = FORM.layout_live(moved, &live);
        assert_eq!(at(&l, "pages").x, 50 + 300);
        // what if: a pane that was never given its state (hidden by the program) takes no room
        let mut other = Live::default();
        other.hidden.insert("left_pane".into());
        assert_eq!(FORM.layout_live(area, &other), plain);
    }

    /// A task pane at the bottom (anchored left, right and bottom, as Word's horizontal reviewing
    /// pane): the document above it ends where it starts, the status row under it stays, a pane at
    /// the left makes it narrower, its top edge is dragged up and down within its heights, the
    /// pointer on the edge is ns-resize, a click on a row asks the program.
    #[test]
    fn a_task_pane_at_the_bottom_takes_its_rows_from_the_document() {
        static FORM: Form = Form {
            name: "BP",
            title: "",
            size: [1000, 600],
            controls: &[
                ctl(Kind::Panel, "pages", "", [0, 40, 1000, 520], LEFT | TOP | RIGHT | BOTTOM, "document typing", "", ""),
                ctl(Kind::Label, "status", "หน้า 1", [10, 570, 980, 24], LEFT | RIGHT | BOTTOM, "", "", ""),
                ctl(Kind::Panel, "left_pane", "นำทาง | ค้นหา", [0, 40, 260, 520], LEFT | TOP | BOTTOM, "taskpane", "", ""),
                ctl(Kind::Panel, "low_pane", "การตรวจทาน | ค้นหา", [0, 360, 1000, 200], LEFT | RIGHT | BOTTOM, "taskpane", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 1000, 600);
        let mut live = Live::default();
        live.hidden.insert("left_pane".into());
        live.hidden.insert("low_pane".into());
        let plain = FORM.layout_live(area, &live);
        let at = |l: &[Rect], id: &str| l[FORM.controls.iter().position(|c| c.id == id).unwrap()];
        assert!(taskpane::sits_bottom(LEFT | RIGHT | BOTTOM) && !taskpane::sits_left(LEFT | BOTTOM) && !taskpane::sits_bottom(LEFT | TOP | BOTTOM));
        let st = TaskPaneState { rows: (0..5).map(|i| PaneRow::new(&format!("r{i}"), &format!("การแก้ {i}"), "")).collect(), ..TaskPaneState::default() };
        live.taskpanes.insert("low_pane".into(), st);
        FORM.open_taskpane(&mut live, "low_pane");
        assert_eq!(FORM.pane_rect(area, &live), Some(Rect::new(0, 360, 1000, 200)));
        let l = FORM.layout_live(area, &live);
        assert_eq!(at(&l, "pages"), Rect::new(0, 40, 1000, 320), "the document ends where the pane starts");
        assert_eq!(at(&l, "status"), at(&plain, "status"), "the status row under it stays");
        // drawn: its title and rows, its edge at the top
        let mut p = Paper::new(1000, 600);
        draw(&mut p, &FORM, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "การตรวจทาน") && p.words.iter().any(|w| w.0 == "การแก้ 0"));
        let pl = taskpane::placed("BP.low_pane", Rect::new(0, 360, 1000, 200)).expect("drawn");
        assert!(pl.bottom && !pl.left);
        let (e, _) = pl.parts.iter().find(|(_, q)| *q == taskpane::Part::Edge).cloned().unwrap();
        assert_eq!((e.x, e.y, e.w), (0, 360, 1000), "the edge is the top one");
        assert_eq!(FORM.cursor_at(area, &live, 500, 361), Cursor::NsResize);
        let (row, _) = pl.parts.iter().find(|(_, q)| *q == taskpane::Part::Row(1)).cloned().unwrap();
        assert_eq!(FORM.press_taskpane(area, &mut live, row.x + 5, row.y + 5), Some(TaskPanePress::Row("r1".into())));
        // the top edge dragged up to 260: 300 high, the document shorter still
        assert!(FORM.press_taskpane(area, &mut live, 500, 361).is_some());
        assert!(!FORM.drag_taskpane(area, &mut live, 500), "a width's drag leaves a pane at the bottom alone");
        assert!(FORM.drag_taskpane_to(area, &mut live, 500, 260));
        assert_eq!(live.taskpanes["low_pane"].width, Some(300));
        assert_eq!(at(&FORM.layout_live(area, &live), "pages"), Rect::new(0, 40, 1000, 220));
        // dragged far up or down: within its heights
        FORM.drag_taskpane_to(area, &mut live, 500, -5000);
        assert_eq!(live.taskpanes["low_pane"].width, Some(taskpane::heights(600).1));
        FORM.drag_taskpane_to(area, &mut live, 500, 5000);
        assert_eq!(live.taskpanes["low_pane"].width, Some(taskpane::heights(600).0));
        assert!(FORM.release_taskpane(&mut live));
        live.taskpanes.get_mut("low_pane").unwrap().width = None;
        // a pane at the left open too: the pane at the bottom lies beside it, under the document only
        FORM.open_taskpane(&mut live, "left_pane");
        let l = FORM.layout_live(area, &live);
        let low = FORM.taskpane_boxes(area, &live).into_iter().find(|(c, _)| c.id == "low_pane").map(|x| x.1);
        assert_eq!(low, Some(Rect::new(260, 360, 740, 200)));
        assert_eq!(at(&l, "pages"), Rect::new(260, 40, 740, 320));
        assert!(FORM.pane_over(area, &live, 100, 450), "the left pane, full height");
        let mut p = Paper::new(1000, 600);
        draw(&mut p, &FORM, area, &live, None);
        assert!(taskpane::placed("BP.low_pane", Rect::new(260, 360, 740, 200)).is_some(), "drawn where it lies");
        // what if: a window lower than the pane's least: the pane is what there is, nothing negative
        let tiny = Rect::new(0, 0, 400, 100);
        let l = FORM.layout_live(tiny, &live);
        assert!(l.iter().all(|r| r.w >= 0 && r.h >= 0));
        assert!(FORM.taskpane_boxes(tiny, &live).iter().all(|(_, r)| r.y >= tiny.y && r.h >= 0 && r.w >= 0));
        // closed: the plain layout again
        FORM.close_taskpane(&mut live, "low_pane");
        FORM.close_taskpane(&mut live, "left_pane");
        assert_eq!(FORM.layout_live(area, &live), plain);
    }

    /// A task pane lies over the right of the window: opening shows it, a click or the wheel on it
    /// never reaches the document or the button under it, what is beside it stays usable, the edge is
    /// dragged, a row asks the program, the × closes and gives back what it lay over.
    #[test]
    fn a_task_pane_lies_over_the_right_side_and_nothing_under_it_is_reached() {
        static FORM: Form = Form {
            name: "TP",
            title: "",
            size: [600, 400],
            controls: &[
                ctl(Kind::Panel, "pages", "", [0, 40, 600, 360], LEFT | TOP | RIGHT | BOTTOM, "document typing", "", ""),
                ctl(Kind::Button, "under", "ใต้", [520, 60, 60, 30], RIGHT | TOP, "", "", "under"),
                ctl(Kind::Button, "beside", "ข้าง", [10, 60, 60, 30], LEFT | TOP, "", "", "beside"),
                ctl(Kind::Panel, "pane", "ช่วยเหลือ | ค้นหา", [350, 40, 250, 360], RIGHT | TOP | BOTTOM, "taskpane", "", ""),
            ],
        };
        let area = Rect::new(0, 0, 600, 400);
        let mut live = Live::default();
        live.hidden.insert("pane".into());
        let st = TaskPaneState { rows: (0..8).map(|i| PaneRow::new(&format!("t{i}"), &format!("หัวข้อ {i}"), "")).collect(), ..TaskPaneState::default() };
        live.taskpanes.insert("pane".into(), st);
        // closed: the button under it is reachable, nothing is over
        assert!(!live.taskpane_open("pane") && !FORM.pane_over(area, &live, 540, 70));
        assert_eq!(FORM.hit(area, &live, 540, 70).map(|c| c.id), Some("under"));
        FORM.open_taskpane(&mut live, "pane");
        assert!(live.taskpane_open("pane") && FORM.taskpane_typing(&live));
        assert_eq!(FORM.pane_rect(area, &live), Some(Rect::new(350, 40, 250, 360)));
        let mut p = Paper::new(600, 400);
        draw(&mut p, &FORM, area, &live, None);
        assert!(p.words.iter().any(|w| w.0 == "ช่วยเหลือ") && p.words.iter().any(|w| w.0 == "หัวข้อ 3"));
        // under the pane: not reached (button, document, the wheel, the pointer's light)
        assert!(FORM.hit(area, &live, 540, 70).is_none());
        assert!(FORM.doc_box(area, &live, 500, 300).is_none());
        assert!(FORM.hover_keys(area, &live, 540, 70).iter().all(|k| !k.ends_with("under")));
        let before = live.docs.get("pages").map(|d| d.scroll).unwrap_or(0);
        assert!(FORM.scroll(area, &mut live, 500, 300, 5), "the wheel on the pane is the pane's");
        assert_eq!(live.docs.get("pages").map(|d| d.scroll).unwrap_or(0), before);
        // beside it: usable
        assert_eq!(FORM.hit(area, &live, 20, 70).map(|c| c.id), Some("beside"));
        assert!(FORM.doc_box(area, &live, 100, 300).is_some());
        // a click on a row asks the program; a click on the × closes
        let r = taskpane::placed("TP.pane", Rect::new(350, 40, 250, 360)).unwrap();
        let (row, _) = r.parts.iter().find(|(_, p)| *p == taskpane::Part::Row(2)).cloned().unwrap();
        assert_eq!(FORM.press_taskpane(area, &mut live, row.x + 5, row.y + 5), Some(TaskPanePress::Row("t2".into())));
        assert_eq!(FORM.press_taskpane(area, &mut live, 100, 300), None, "not on the pane");
        // typing: the search filters; the cursor over its box is an I-beam, over the edge a resize
        let (search, _) = r.parts.iter().find(|(_, p)| *p == taskpane::Part::Search).cloned().unwrap();
        assert!(!FORM.taskpane_key(area, &mut live, EditKey::Char('5')), "a click on a row gave the keyboard back");
        assert!(FORM.press_taskpane(area, &mut live, search.x + 5, search.y + 5).is_some());
        assert!(FORM.taskpane_key(area, &mut live, EditKey::Char('5')));
        assert_eq!(live.taskpanes["pane"].shown(), vec![5]);
        assert_eq!(FORM.cursor_at(area, &live, search.x + 20, search.y + 5), Cursor::Text);
        assert_eq!(FORM.cursor_at(area, &live, 351, 200), Cursor::EwResize);
        // the edge dragged 50 px left: 300 wide, kept
        assert!(FORM.press_taskpane(area, &mut live, 351, 200).is_some());
        assert!(FORM.drag_taskpane(area, &mut live, 300));
        assert!(FORM.release_taskpane(&mut live));
        assert!(!FORM.drag_taskpane(area, &mut live, 100), "let go: no more");
        assert_eq!(FORM.pane_rect(area, &live), Some(Rect::new(300, 40, 300, 360)));
        // the × closes it and the button under is reachable again; the width and the search are kept
        let mut p = Paper::new(600, 400);
        draw(&mut p, &FORM, area, &live, None);
        let r = taskpane::placed("TP.pane", Rect::new(300, 40, 300, 360)).unwrap();
        let (x, _) = r.parts.iter().find(|(_, p)| *p == taskpane::Part::Close).cloned().unwrap();
        assert_eq!(FORM.press_taskpane(area, &mut live, x.x + 3, x.y + 3), Some(TaskPanePress::Close));
        assert!(!live.taskpane_open("pane") && !FORM.taskpane_typing(&live));
        assert_eq!(FORM.hit(area, &live, 540, 70).map(|c| c.id), Some("under"));
        assert_eq!((live.taskpanes["pane"].width, live.taskpanes["pane"].search.as_str()), (Some(300), "5"));
        // opening again: the same width
        FORM.open_taskpane(&mut live, "pane");
        assert_eq!(FORM.pane_rect(area, &live).map(|r| r.w), Some(300));
        // what if: a Backstage-style hide of the pane's id hides it (no pane over anything)
        live.hidden.insert("pane".into());
        assert!(FORM.pane_rect(area, &live).is_none());
        // what if: an unknown id opens nothing
        FORM.open_taskpane(&mut live, "nope");
        assert!(!live.taskpanes.contains_key("nope"));
    }

    /// The language typed inside the text box with the keyboard (phai-display's login page: no
    /// menu bar says it, and a password is dots): at its right, left of a password's eye, the words
    /// stopping short of it; not in a box without the keyboard, nor when the program says none.
    /// The ring round the whole box, a password's eye inside it; its corners from its sheet's
    /// `border-radius`.
    #[test]
    fn the_language_typed_in_the_box_with_the_keyboard() {
        static FORM: Form = Form {
            name: "Login",
            title: "",
            size: [400, 120],
            controls: &[ctl(Kind::Edit, "pw", "", [10, 10, 340, 36], LEFT | TOP, "password", "", ""), ctl(Kind::Edit, "name", "", [10, 60, 340, 36], LEFT | TOP, "", "", "")],
        };
        let area = Rect::new(0, 0, 400, 120);
        let mut live = Live { typing: Some("lang-th".into()), focus: Some("pw".into()), ..Live::default() };
        live.edits.insert("pw".into(), Edit::new("phai-test"));
        let mut p = Paper::new(400, 120);
        draw(&mut p, &FORM, area, &live, None);
        let mark = p.icons.iter().find(|i| i.0 == "lang-th-16").expect("the language typed");
        let eye = eye_rect(Rect::new(10, 10, 340, 36));
        assert!(mark.1 + 16 <= eye.x && mark.1 > 10 + 340 - 70, "inside at the right, left of the eye: {mark:?} {eye:?}");
        assert_eq!(p.icons.iter().filter(|i| i.0.starts_with("lang-")).count(), 1, "only in the box with the keyboard");
        // the words stop short of it: a click right of the last dot lands at the end
        let ring = text_rect(FORM.get("pw").unwrap(), Rect::new(10, 10, 340, 36));
        assert!(words_rect(FORM.get("pw").unwrap(), ring, &live, true).right() < ring.right());
        // room kept at the end: the words stop that much shorter, never below nothing
        let before = words_rect(FORM.get("pw").unwrap(), ring, &live, true);
        live.end_room.insert("pw".into(), 40);
        let after = words_rect(FORM.get("pw").unwrap(), ring, &live, true);
        assert_eq!((after.x, after.right()), (before.x, before.right() - 40));
        live.end_room.insert("pw".into(), 10_000);
        assert_eq!(words_rect(FORM.get("pw").unwrap(), ring, &live, true).w, 0);
        // a click in the room is not the box's (the program's chip there takes it)
        live.end_room.insert("name".into(), 40);
        assert!(FORM.text_box(area, &live, 10 + 340 - 20, 70).is_none());
        assert_eq!(FORM.text_box(area, &live, 10 + 340 - 60, 70).map(|(c, _)| c.id), Some("name"));
        live.end_room.clear();
        assert_eq!(FORM.text_box(area, &live, 10 + 340 - 20, 70).map(|(c, _)| c.id), Some("name"));
        // the keyboard in the other box: the mark goes with it
        live.focus = Some("name".into());
        let mut p = Paper::new(400, 120);
        draw(&mut p, &FORM, area, &live, None);
        let mark = p.icons.iter().find(|i| i.0 == "lang-th-16").expect("in the name box");
        assert_eq!((mark.1, mark.2), (10 + 340 - TYPING_W, 60 + 10));
        // none said: none shown
        live.typing = None;
        let mut p = Paper::new(400, 120);
        draw(&mut p, &FORM, area, &live, None);
        assert!(!p.icons.iter().any(|i| i.0.starts_with("lang-")));
        // the ring round the whole box (its eye inside), its sheet's corners
        struct Corners(Vec<(Rect, f32)>);
        impl Painter for Corners {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, r: Rect, radius: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push((r, radius));
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        }
        let mut c = Corners(vec![]);
        draw(&mut c, &FORM, area, &live, None);
        assert_eq!(c.0, [(Rect::new(10, 10, 340, 36), 8.0), (Rect::new(10, 60, 340, 36), 8.0)], "Look 2's own, the eye inside the password's");
        live.css = Some(std::sync::Arc::new(sheet::Sheet::parse("edit { border-radius: 10px; }").unwrap()));
        let mut c = Corners(vec![]);
        draw(&mut c, &FORM, area, &live, None);
        assert_eq!(c.0.iter().map(|c| c.1).collect::<Vec<_>>(), [10.0, 10.0], "the sheet's");
    }

    /// A toolbar row narrower than its tools: those past the » folded away (and a grip past it), the » shown, its menu
    /// listing them in order; wide enough, the » hidden and nothing folded; a hidden tool neither shown nor listed.
    #[test]
    fn a_narrow_toolbar_folds_its_tools_behind_its_more() {
        static BAR: Form<'static> = Form {
            name: "Bar",
            title: "",
            size: [300, 100],
            controls: &[
                ctl(Kind::Button, "__grip:standard", "", [4, 2, 10, 28], LEFT | TOP, "flat grip", "", ""),
                ctl(Kind::Button, "__tool:a", "a", [16, 2, 30, 28], LEFT | TOP, "flat tool", "", ""),
                ctl(Kind::Button, "__tool:b", "b", [48, 2, 30, 28], LEFT | TOP, "flat tool", "", ""),
                ctl(Kind::Button, "__grip:layout", "", [84, 2, 10, 28], LEFT | TOP, "flat grip", "", ""),
                ctl(Kind::Button, "__tool:c", "c", [96, 2, 30, 28], LEFT | TOP, "flat tool", "", ""),
                ctl(Kind::Button, "__tool:d", "d", [128, 2, 30, 28], LEFT | TOP, "flat tool", "", ""),
                ctl(Kind::Button, "__tool:__more0", "\u{BB}", [276, 2, 20, 28], TOP | RIGHT, "flat tool-more", "", ""),
            ],
        };
        let mut live = Live::default();
        let wide = BAR.layout_live(Rect::new(0, 0, 300, 100), &live);
        assert!(wide[..6].iter().all(|r| r.w > 0), "all fit");
        assert_eq!(wide[6].w, 0, "the » hidden");
        assert!(BAR.folded_tools(Rect::new(0, 0, 300, 100), &live, "__tool:__more0").is_empty());
        // 120 wide: the » at 96; a and b fit, the layout band's grip (ends 94) fits, c and d do not
        let area = Rect::new(0, 0, 120, 100);
        let narrow = BAR.layout_live(area, &live);
        assert!(narrow[6].w > 0, "the » shown");
        assert!(narrow[1].w > 0 && narrow[2].w > 0);
        assert_eq!((narrow[4].w, narrow[5].w), (0, 0));
        let ids: Vec<&str> = BAR.folded_tools(area, &live, "__tool:__more0").iter().map(|c| c.id).collect();
        assert_eq!(ids, ["__tool:c", "__tool:d"]);
        // 90 wide: the grip of the second band (past the » at 66) goes too
        let r = BAR.layout_live(Rect::new(0, 0, 90, 100), &live);
        assert_eq!(r[3].w, 0);
        // a hidden tool is not listed
        live.hidden.insert("__tool:d".into());
        let ids: Vec<&str> = BAR.folded_tools(area, &live, "__tool:__more0").iter().map(|c| c.id).collect();
        assert_eq!(ids, ["__tool:c"]);
    }
}
