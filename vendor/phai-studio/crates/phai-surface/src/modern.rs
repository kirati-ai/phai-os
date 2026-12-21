//! Look 2's controls (phai-os desktop/docs/look2.md; the owner, 2026-12-06: "control panel ดูแล้วมัน
//! ล้าสมัยมากๆ ... ทำให้มันล้ำๆ หน่อยสิ", "รับ แก้ Studio เองเลย"), so every form of every Phai program
//! can have them: a switch (`checkbox` class `switch`), a slider, a segmented choice (`combo` class
//! `segmented`), a group of rows (`panel` class `group`), an icon on a coloured tile (`picture` class
//! `tile tile-<colour>`) and a group's small heading (`label` class `section`).

use crate::theme::Theme;
use crate::{rgba, Painter, Rect, Rgb};

/// The tiles' colours by name (`tile-blue`), as a phone's or a Mac's settings colour each kind.
pub const TILES: [(&str, Rgb); 28] = [
    ("gray", (100, 116, 139)),
    ("slate", (71, 85, 105)),
    ("blue", (37, 99, 235)),
    ("violet", (124, 58, 237)),
    ("green", (16, 185, 129)),
    ("orange", (234, 88, 12)),
    ("pink", (219, 39, 119)),
    ("teal", (14, 116, 144)),
    ("red", (220, 38, 38)),
    ("indigo", (79, 70, 229)),
    // Outlook's six categories' colours have yellow too (สารไผ่, 2026-12-10)
    ("yellow", (234, 179, 8)),
    // the rest of Outlook's 25 category colours (จดหมายไผ่, 2026-12-11): with red, orange, yellow, green, teal,
    // blue, violet (its purple), slate (its dark steel) and gray above, every one of them has a name here
    ("peach", (251, 146, 110)),
    ("olive", (132, 148, 52)),
    ("maroon", (157, 23, 77)),
    ("steel", (148, 163, 184)),
    ("dark-gray", (82, 82, 91)),
    ("black", (24, 24, 27)),
    ("dark-red", (153, 27, 27)),
    ("dark-orange", (154, 52, 18)),
    ("dark-peach", (180, 83, 9)),
    ("dark-yellow", (161, 98, 7)),
    ("dark-green", (6, 95, 70)),
    ("dark-teal", (17, 94, 89)),
    ("dark-olive", (77, 92, 32)),
    ("dark-blue", (30, 58, 138)),
    ("dark-purple", (76, 29, 149)),
    ("dark-maroon", (112, 26, 62)),
    ("dark-steel", (51, 65, 85)),
];

/// A tile's colour from its classes (`tile tile-blue`); green when none is named.
pub fn tile_colour(class: &str) -> Rgb {
    class
        .split_whitespace()
        .filter_map(|c| c.strip_prefix("tile-"))
        .find_map(|n| TILES.iter().find(|(k, _)| *k == n).map(|(_, c)| *c))
        .unwrap_or((16, 185, 129))
}

/// An icon, white, on a rounded square of `col`, lighter at its top.
pub fn tile(p: &mut dyn Painter, r: Rect, icon: &str, col: Rgb) {
    let top = (col.0.saturating_add(40), col.1.saturating_add(40), col.2.saturating_add(40));
    let (y0, h) = (r.y as f32, r.h.max(1) as f32);
    p.round(r, r.w.min(r.h) as f32 * 0.28, &mut |_, y, _| {
        let t = ((y as f32 - y0) / h).clamp(0.0, 1.0);
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t) as u8;
        rgba(m(top.0, col.0), m(top.1, col.1), m(top.2, col.2), 255)
    });
    if icon.ends_with("-16") {
        p.icon(icon, r.x + (r.w - 16) / 2, r.y + (r.h - 16) / 2, (255, 255, 255));
    } else if !icon.is_empty() {
        if r.w >= 28 {
            p.icon_sized(icon, r, (255, 255, 255));
        } else {
            // a small tile (a row's 24): the icon's 16 px drawing in its middle; the plain name is its
            // 24 px one, which ran 4 px out at the right and the bottom (phai-os's Ctrl+Alt+Delete page;
            // the owner, 2026-12-15: "จัด icon อยู่ตรงๆ กลาง ปุ่มหน่อยสิ")
            p.icon(&format!("{icon}-16"), r.x + (r.w - 16) / 2, r.y + (r.h - 16) / 2, (255, 255, 255));
        }
    }
}

/// Whether theme `t` is a light one: its words are dark.
pub fn is_light(t: &Theme) -> bool {
    (t.text.0 as u32 + t.text.1 as u32 + t.text.2 as u32) < 3 * 110
}

/// The empty part of a switch, a slider, a meter: seen on a light look as on a dark one (white on
/// white glass was not seen at all: the owner, 2026-12-19, "ตรวจทุกธีมเลย"); `a` its strength on dark.
pub fn groove(t: &Theme, a: u8) -> u32 {
    if is_light(t) {
        rgba(t.text.0, t.text.1, t.text.2, a.saturating_add(16))
    } else {
        rgba(255, 255, 255, a)
    }
}

/// A switch: a pill, emerald with the knob at the right when on.
/// `accent`: its track when on (its sheet's `accent-color`; Phai OS's own is emerald).
pub fn switch(p: &mut dyn Painter, r: Rect, on: bool, t: &Theme, accent: Rgb) {
    let h = r.h.min(26).max(16);
    let w = (h * 46 / 26).min(r.w);
    let s = Rect::new(r.x, r.y + (r.h - h) / 2, w, h);
    let track = if on { rgba(accent.0, accent.1, accent.2, 255) } else if t.glass { groove(t, 46) } else { t.lit(90) };
    p.round(s, h as f32 / 2.0, &mut |_, _, _| track);
    let d = h - 4;
    let k = Rect::new(if on { s.right() - d - 2 } else { s.x + 2 }, s.y + 2, d, d);
    p.round(k, d as f32 / 2.0, &mut |_, _, _| rgba(250, 255, 252, 255));
}

/// A tick box (a `checkbox` that is not a switch), its words after it; `accent` its box when ticked.
pub fn tick(p: &mut dyn Painter, r: Rect, on: bool, words: &str, t: &Theme, accent: Rgb) {
    let b = Rect::new(r.x, r.y + (r.h - 18) / 2, 18, 18);
    if on {
        p.round(b, 5.0, &mut |_, _, _| rgba(accent.0, accent.1, accent.2, 255));
        // the tick drawn by strokes, never an icon (an icon set's "ok" may be a ticked circle), as
        // Phai OS's installer drew its own (lifted from phai-display's draw_setup): white on a dark
        // box, dark on a light one (an amber warning's)
        let light = accent.0 as u32 * 299 + accent.1 as u32 * 587 + accent.2 as u32 * 114 > 160_000;
        let ink = if light { rgba(20, 30, 10, 255) } else { rgba(255, 255, 255, 255) };
        for k in 0..4 {
            p.fill(Rect::new(b.x + 4 + k, b.y + 8 + k, 2, 2), ink);
        }
        for k in 0..6 {
            p.fill(Rect::new(b.x + 7 + k, b.y + 11 - k, 2, 2), ink);
        }
    } else {
        let rim = Theme::solid(t.dim);
        p.round(b, 5.0, &mut |_, _, d| if d > -1.4 { rim } else { 0 });
    }
    if !words.is_empty() {
        p.text(words, 14.0, b.right() + 8, r.y + r.h / 2 + 5, t.text, false);
    }
}

/// Where a slider's bar is in its place `r` (after its icon when it has one).
pub fn slider_bar(r: Rect, has_icon: bool) -> Rect {
    let x = if has_icon { r.x + 26 } else { r.x + 10 };
    Rect::new(x, r.y + r.h / 2 - 3, (r.right() - 10 - x).max(1), 6)
}

/// The value (0..1) at `x` along a slider in `r`.
pub fn slider_value(r: Rect, has_icon: bool, x: i32) -> f32 {
    let b = slider_bar(r, has_icon);
    ((x - b.x) as f32 / b.w.max(1) as f32).clamp(0.0, 1.0)
}

/// A slider at `v` (0..1), its icon `icon` at the left when it has one; `accent` the part filled.
pub fn slider(p: &mut dyn Painter, r: Rect, v: f32, icon: &str, t: &Theme, accent: Rgb) {
    if !icon.is_empty() {
        p.icon(icon, r.x, r.y + (r.h - 16) / 2, t.dim);
    }
    let b = slider_bar(r, !icon.is_empty());
    let back = if t.glass { groove(t, 34) } else { t.lit(80) };
    p.round(b, 3.0, &mut |_, _, _| back);
    let fill = Rect::new(b.x, b.y, (b.w as f32 * v.clamp(0.0, 1.0)) as i32, b.h);
    if fill.w > 0 {
        p.round(fill, 3.0, &mut |_, _, _| rgba(accent.0, accent.1, accent.2, 255));
    }
    let k = Rect::new(fill.right() - 9, b.y - 6, 18, 18);
    p.round(k, 9.0, &mut |_, _, d| if d > -1.0 { rgba(0, 40, 24, 90) } else { rgba(250, 255, 252, 255) });
}

/// A slim slider (class `slim`, Word's zoom on its status bar) at `v`: a thin line, a short mark at its middle (100%),
/// a small upright knob in the words' colour; the same place along as [`slider`]'s, so a click means the same.
pub fn slim_slider(p: &mut dyn Painter, r: Rect, v: f32, t: &Theme) {
    let b = slider_bar(r, false);
    let mid = b.y + b.h / 2;
    let line = rgba(t.dim.0, t.dim.1, t.dim.2, 150);
    p.fill(Rect::new(b.x, mid, b.w, 1), line);
    p.fill(Rect::new(b.x + b.w / 2, mid - 4, 1, 9), line);
    let x = b.x + (b.w as f32 * v.clamp(0.0, 1.0)) as i32;
    p.round(Rect::new(x - 3, mid - 7, 6, 15), 2.0, &mut |_, _, _| rgba(t.text.0, t.text.1, t.text.2, 255));
}

/// Each choice's place in a segmented choice of `n` in `r`.
pub fn segments(r: Rect, n: usize) -> Vec<Rect> {
    let n = n.max(1) as i32;
    let w = (r.w - 4) / n;
    (0..n).map(|k| Rect::new(r.x + 2 + k * w, r.y + 2, w, r.h - 4)).collect()
}

/// A segmented choice: the items side by side in one pill, the chosen one lit.
pub fn segmented(p: &mut dyn Painter, r: Rect, items: &[String], chosen: Option<usize>, t: &Theme) {
    // on glass a shade under it: deep on a dark look, light on a light one (the person's look)
    let light = is_light(t);
    let back = if t.glass { rgba(0, 0, 0, if light { 22 } else { 70 }) } else { t.lit(60) };
    p.round(r, r.h as f32 / 2.0, &mut |_, _, _| back);
    for (k, (s, words)) in segments(r, items.len()).into_iter().zip(items).enumerate() {
        let on = chosen == Some(k);
        // the one chosen: the primary button's water, not a solid pill ("ปุ่ม ก็โปร่งใสด้วย")
        if on {
            p.water(s, s.h as f32 / 2.0, t.accent, PRIMARY_TINT + 0.1);
        }
        let size = 13.0;
        let w = p.width(words, size, false) as i32;
        p.text(words, size, s.x + (s.w - w) / 2, s.y + s.h / 2 + 5, if on { t.text } else { t.dim }, false);
    }
}

/// How tall a button's drop is drawn in its place `r`: slim (the owner, 2026-12-06: "เล็ก เรียว"),
/// at most 30, in the middle of its place; a key larger than a button (a calculator's, 45 and up)
/// keeps its whole place, and so does a key as wide as it is high (a round icon key: Phai Desktop's
/// quick settings' แผงควบคุม and power, 36 x 36; 2026-12-09).
pub fn drop_rect(r: Rect) -> Rect {
    let h = if r.h > 44 || r.w == r.h { r.h } else { r.h.min(30) };
    Rect::new(r.x, r.y + (r.h - h) / 2, r.w, h)
}

/// How much emerald is in a primary button's water: a fifth, so most of what is below shows through
/// (it was 0.42, which read as a solid green pill).
pub const PRIMARY_TINT: f32 = 0.2;

/// A button as a drop of water (the owner, 2026-12-06: "โปร่งใสเหมือนหยดน้ำของ iphone", and again:
/// "ปุ่ม ก็โปร่งใสด้วย"): what is below seen through it, bent at its rim; `primary` with a little
/// emerald in the water ([`PRIMARY_TINT`]: what is below still shows through it); `swell` (the
/// pointer on it, 0..1) a little more light. A soft shadow under it.
pub fn drop_button(p: &mut dyn Painter, r: Rect, primary: bool, swell: f32) {
    // from Phai OS's own sheet, as a form's button is (phai:os): a button drawn by
    // hand on a screen and a form's button are one button
    let c = crate::Control { kind: crate::Kind::Button, id: "", text: "", bounds: [r.x, r.y, r.w, r.h], anchor: 0, class: if primary { "primary" } else { "" }, image: "", font_size: 0, bold: false, on_click: "" };
    let rest = crate::sheet::style(None, "button", &c, crate::sheet::State::default());
    let over = crate::sheet::style(None, "button", &c, crate::sheet::State { hover: true, ..Default::default() });
    css_button(p, r, &rest, &over, swell);
}

/// A button as its sheet says ([`crate::sheet`]; Phai OS's own is phai:os): its
/// `background` see-through is a drop of water of that colour as strong as its alpha (as
/// [`drop_button`]), solid an opaque capsule with its `border-color` rim; `rest` at rest, `over`
/// where it swells to under the pointer (`swell`, 0..1); `border-radius` its corners (none: a
/// pill); `box-shadow: none` no shadow. Slim as [`drop_rect`] says.
pub fn css_button(p: &mut dyn Painter, r: Rect, rest: &crate::sheet::Style, over: &crate::sheet::Style, swell: f32) {
    use crate::sheet::{mix, Color};
    let r = drop_rect(r);
    let pill = r.h as f32 / 2.0;
    let rad = rest.border_radius.map_or(pill, |v| (v as f32).min(pill));
    if rest.shadow != Some(None) {
        for (g, a) in [(3, 10u8), (1, 18)] {
            let sh = Rect::new(r.x - g, r.y - g + 2, r.w + 2 * g, r.h + 2 * g);
            p.round(sh, rad + g as f32, &mut |_, _, _| rgba(0, 0, 0, a));
        }
    }
    let clear = Color { r: 255, g: 255, b: 255, a: 0 };
    let a = rest.background.unwrap_or(clear);
    let bg = mix(a, over.background.unwrap_or(a), swell);
    // opaque, or see-through with no backdrop effect (`backdrop-filter: none`: a flat tile of that
    // colour over what is behind, as Snap's zones; Phai Desktop, 2026-12-09): a plain rounded fill
    if bg.a == 255 || rest.blur == Some(0) {
        let fill = rgba(bg.r, bg.g, bg.b, bg.a);
        let width = rest.border_width.unwrap_or(if rest.border_color.is_some() { 1 } else { 0 }) as f32;
        let rim = rest.border_color.map(|c| rgba(c.r, c.g, c.b, c.a)).unwrap_or(fill);
        p.round(r, rad, &mut |_, _, d| if width > 0.0 && d > -width - 0.2 { rim } else { fill });
    } else {
        // half a step over, so the painter's `* 255` floors back to the very alpha the sheet gave
        p.water(r, rad, (bg.r, bg.g, bg.b), (bg.a as f32 + 0.5) / 255.0);
    }
}

/// A quieter button (class `quiet`: a scientific calculator's sin, cos, memory): a slim pill of a
/// faint rim and almost nothing inside, a little light under the pointer (`swell`).
pub fn quiet_button(p: &mut dyn Painter, r: Rect, swell: f32, t: &Theme) {
    let r = drop_rect(r);
    let k = swell.clamp(0.0, 1.0);
    let (rim, inside) = if t.glass { (crate::look::rim((40.0 + 50.0 * k) as u8), rgba(255, 255, 255, (8.0 + 22.0 * k) as u8)) } else { (t.lit((60.0 + 40.0 * k) as u8), t.lit((10.0 + 30.0 * k) as u8)) };
    p.round(r, r.h as f32 / 2.0, &mut |_, _, d| if d > -1.0 { rim } else { inside });
}

/// A group of rows: a rounded card, faint, with a rim.
pub fn group(p: &mut dyn Painter, r: Rect, t: &Theme) {
    let (inside, rim) = if t.glass { (rgba(255, 255, 255, 16), crate::look::rim(34)) } else { (t.lit(30), t.lit(70)) };
    p.round(r, 12.0, &mut |_, _, d| if d > -1.0 { rim } else { inside });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buttons_slim_keys_whole() {
        assert_eq!(drop_rect(Rect::new(0, 10, 100, 38)), Rect::new(0, 14, 100, 30), "a button: slim, in the middle");
        assert_eq!(drop_rect(Rect::new(0, 10, 100, 26)), Rect::new(0, 10, 100, 26));
        assert_eq!(drop_rect(Rect::new(0, 10, 66, 58)), Rect::new(0, 10, 66, 58), "a calculator's key keeps its place");
        assert_eq!(drop_rect(Rect::new(0, 10, 36, 36)), Rect::new(0, 10, 36, 36), "a round icon key keeps its shape");
    }

    #[test]
    fn tiles_by_their_class() {
        assert_eq!(tile_colour("tile tile-blue"), (37, 99, 235));
        assert_eq!(tile_colour("tile"), (16, 185, 129), "green when none is named");
        assert_eq!(tile_colour("tile tile-nothing"), (16, 185, 129));
        assert_eq!(tile_colour("tile tile-dark-red"), (153, 27, 27), "a name with a dash");
        // every name once
        for (i, (n, _)) in TILES.iter().enumerate() {
            assert!(!TILES[..i].iter().any(|(k, _)| k == n), "{n} twice");
        }
    }

    #[test]
    fn a_slider_from_one_end_to_the_other() {
        let r = Rect::new(100, 10, 236, 30);
        let b = slider_bar(r, true);
        assert_eq!((b.x, b.right()), (126, 326));
        assert_eq!(slider_value(r, true, b.x), 0.0);
        assert_eq!(slider_value(r, true, b.x + b.w / 2), 0.5);
        assert_eq!(slider_value(r, true, 999), 1.0);
        assert_eq!(slider_value(r, true, 0), 0.0);
    }

    #[test]
    fn segments_side_by_side() {
        let s = segments(Rect::new(0, 0, 404, 30), 4);
        assert_eq!(s.len(), 4);
        assert_eq!((s[0].x, s[1].x, s[3].right()), (2, 102, 402));
        assert!(s.windows(2).all(|w| w[0].right() == w[1].x), "touching, no gaps");
    }
}
