//! A form drawn sharp on a screen Windows (or Phai Desktop) scales: 125 %, 150 %, 200 %. The form
//! is laid out in its own units, as designed (a pixel at 100 %); [`Scaled`] draws each of them
//! `scale` device pixels across, so words, lines and pictures are drawn at the screen's own
//! resolution instead of being stretched afterwards (soft). The owner, 2026-12-04, of Phai
//! Browser's words at 150 %: "ตัวอักษรไม่ชัด".

use crate::{Painter, Rect, Rgb};

/// A painter in device pixels lent to a form laid out in its own units: every place and size
/// times `scale`.
pub struct Scaled<'a> {
    pub inner: &'a mut dyn Painter,
    pub scale: f32,
}

impl Scaled<'_> {
    fn n(&self, v: i32) -> i32 {
        (v as f32 * self.scale).round() as i32
    }
    /// A rectangle in device pixels: its edges scaled, so neighbours stay touching.
    pub fn rect(&self, r: Rect) -> Rect {
        let (x0, y0, x1, y1) = (self.n(r.x), self.n(r.y), self.n(r.right()), self.n(r.bottom()));
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
    /// An icon at this scale: a 16-unit one (`name-16`) or a 24-unit one (`name`), drawn from the
    /// size every Phai icon is made at (16, 24, 32, 40 pixels) nearest to its units times the
    /// scale, never enlarged (a 16 at 150 % is the 24; at 200 % the 32; a 24 at 200 % the 40).
    /// Any other size its name asks for (`mark-18`: Phai's mark at 18, as a menu bar's title has
    /// it) is asked for at that size times the scale (`mark-27` at 150 %), as a painter that draws
    /// any size draws it.
    /// Its name at that size, the pixels, and its units.
    fn icon_name(&self, name: &str) -> (String, i32, i32) {
        let (base, units) = match name.strip_suffix("-16") {
            Some(b) => (b, 16),
            None => match name.rsplit_once('-').and_then(|(b, n)| Some((b, n.parse::<i32>().ok().filter(|n| (1..=512).contains(n))?))) {
                Some((b, n)) => {
                    let px = ((n as f32 * self.scale).round() as i32).max(1);
                    return (format!("{b}-{px}"), px, n);
                }
                None => (name, 24),
            },
        };
        let want = units as f32 * self.scale;
        // the nearest; a tie goes to the smaller (125 %: the 16 stays)
        let px = [16, 24, 32, 40].into_iter().min_by(|a, b| ((*a as f32 - want).abs(), *a).partial_cmp(&((*b as f32 - want).abs(), *b)).unwrap_or(std::cmp::Ordering::Equal)).unwrap_or(units);
        let named = match px {
            24 => base.to_string(),
            n => format!("{base}-{n}"),
        };
        (named, px, units)
    }
}

impl Painter for Scaled<'_> {
    fn fill(&mut self, r: Rect, color: u32) {
        let r = self.rect(r);
        self.inner.fill(r, color);
    }
    fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
        let s = self.scale;
        let dr = self.rect(r);
        // the paint is asked in the form's units (a gradient across the control keeps its
        // place); the edge's distance too, so a 1-unit rim is `scale` pixels wide
        self.inner.round(dr, radius * s, &mut |x, y, d| paint((x as f32 / s) as i32, (y as f32 / s) as i32, d / s));
    }
    fn clip(&mut self, r: Option<Rect>) {
        let r = r.map(|r| self.rect(r));
        self.inner.clip(r);
    }
    fn clear(&mut self, r: Rect) {
        let r = self.rect(r);
        self.inner.clear(r);
    }
    fn water(&mut self, r: Rect, radius: f32, tint: Rgb, tint_a: f32) {
        let r = self.rect(r);
        self.inner.water(r, radius * self.scale, tint, tint_a);
    }
    fn glass(&mut self, r: Rect, radius: f32, dark: f32, glow: f32) {
        let r = self.rect(r);
        self.inner.glass(r, radius * self.scale, dark, glow);
    }
    // the painter's own frost, shadow and icons, not the trait's stand-ins for a painter without
    // them (a frosted card drawn as large as the desktop's words: Phai Desktop's quick settings,
    // 2026-12-09)
    fn frost(&mut self, r: Rect, radius: f32, dark: f32) {
        let r = self.rect(r);
        self.inner.frost(r, radius * self.scale, dark);
    }
    fn shadow(&mut self, r: Rect, radius: f32) {
        let r = self.rect(r);
        self.inner.shadow(r, radius * self.scale);
    }
    fn frost_in(&mut self, r: Rect, radius: f32, dark: f32, only: Rect) {
        let (r, only) = (self.rect(r), self.rect(only));
        self.inner.frost_in(r, radius * self.scale, dark, only);
    }
    fn shadow_soft(&mut self, r: Rect, radius: f32, blur: f32, dy: i32, alpha: f32) {
        let r = self.rect(r);
        self.inner.shadow_soft(r, radius * self.scale, blur * self.scale, (dy as f32 * self.scale).round() as i32, alpha);
    }
    fn icon_sized(&mut self, name: &str, r: Rect, color: Rgb) {
        let r = self.rect(r);
        self.inner.icon_sized(name, r, color);
    }
    fn app_icon(&mut self, name: &str, r: Rect, color: Rgb) {
        let r = self.rect(r);
        self.inner.app_icon(name, r, color);
    }
    fn app_icon_lit(&mut self, name: &str, r: Rect, color: Rgb, lit: bool) {
        let r = self.rect(r);
        self.inner.app_icon_lit(name, r, color, lit);
    }
    fn stand_in_for(&mut self, face: &str) -> Option<String> {
        self.inner.stand_in_for(face)
    }
    fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool) -> f32 {
        let (x, b) = (self.n(x), self.n(baseline));
        self.inner.text(s, size * self.scale, x, b, color, bold) / self.scale
    }
    fn width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        self.inner.width(s, size * self.scale, bold) / self.scale
    }
    fn text_face(&mut self, face: &str, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool) -> f32 {
        let (x, b) = (self.n(x), self.n(baseline));
        self.inner.text_face(face, s, size * self.scale, x, b, color, bold) / self.scale
    }
    fn width_face(&mut self, face: &str, s: &str, size: f32, bold: bool) -> f32 {
        self.inner.width_face(face, s, size * self.scale, bold) / self.scale
    }
    fn text_styled(&mut self, face: Option<&str>, s: &str, size: f32, x: i32, baseline: i32, color: Rgb, bold: bool, italic: bool) -> f32 {
        let (x, b) = (self.n(x), self.n(baseline));
        self.inner.text_styled(face, s, size * self.scale, x, b, color, bold, italic) / self.scale
    }
    fn text_run(&mut self, f: &crate::RunFace, s: &str, x: i32, baseline: i32, color: Rgb) -> f32 {
        let (x, b) = (self.n(x), self.n(baseline));
        self.inner.text_run(&crate::RunFace { size: f.size * self.scale, ..*f }, s, x, b, color) / self.scale
    }
    fn width_run(&mut self, f: &crate::RunFace, s: &str) -> f32 {
        self.inner.width_run(&crate::RunFace { size: f.size * self.scale, ..*f }, s) / self.scale
    }
    fn metrics_run(&mut self, f: &crate::RunFace) -> Option<crate::RunMetrics> {
        let k = self.scale;
        self.inner.metrics_run(&crate::RunFace { size: f.size * k, ..*f }).map(|m| crate::RunMetrics { ascent: m.ascent / k, descent: m.descent / k, gap: m.gap / k })
    }
    fn icon(&mut self, name: &str, x: i32, y: i32, color: Rgb) {
        let (name, px, units) = self.icon_name(name);
        // centred on where the icon's middle would be at its own units
        let (cx, cy) = (self.n(x) + self.n(units / 2), self.n(y) + self.n(units / 2));
        self.inner.icon(&name, cx - px / 2, cy - px / 2, color);
    }
    fn scale(&self) -> f32 {
        self.scale * self.inner.scale()
    }
    fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: Rect) {
        let d = self.rect(dest);
        if (d.w - w as i32).abs() <= 1 && (d.h - h as i32).abs() <= 1 {
            // already at the device's size (a web page Servo drew at the screen's resolution;
            // a pixel either way is rounding): drawn as it is
            return self.inner.image(rgba, w, h, Rect::new(d.x, d.y, w as i32, h as i32));
        }
        // else made the device's size (nearest pixel): a picture drawn by the program in units
        let (dw, dh) = (d.w.max(1) as usize, d.h.max(1) as usize);
        let mut out = vec![0u8; dw * dh * 4];
        for y in 0..dh {
            let sy = (y * h / dh).min(h.saturating_sub(1));
            for x in 0..dw {
                let sx = (x * w / dw).min(w.saturating_sub(1));
                let (o, i) = ((y * dw + x) * 4, (sy * w + sx) * 4);
                if i + 4 <= rgba.len() {
                    out[o..o + 4].copy_from_slice(&rgba[i..i + 4]);
                }
            }
        }
        self.inner.image(&out, dw, dh, d);
    }
    // a path at the device's own pixels (sharp), by the painter's own drawing of paths
    fn fill_path(&mut self, path: &crate::path::Path, color: u32) {
        self.inner.fill_path(&path.scaled(self.scale), color);
    }
    fn stroke_path(&mut self, path: &crate::path::Path, width: f32, round: bool, color: u32) {
        self.inner.stroke_path(&path.scaled(self.scale), width * self.scale, round, color);
    }
    fn fill_path_with(&mut self, path: &crate::path::Path, brush: &crate::brush::Brush) {
        self.inner.fill_path_with(&path.scaled(self.scale), &brush.scaled(self.scale));
    }
    fn stroke_path_with(&mut self, path: &crate::path::Path, pen: &crate::stroke::Pen, brush: &crate::brush::Brush) {
        self.inner.stroke_path_with(&path.scaled(self.scale), &pen.scaled(self.scale), &brush.scaled(self.scale));
    }
    fn stops(&mut self, s: &str) -> Vec<usize> {
        self.inner.stops(s)
    }
    fn breaks(&mut self, s: &str) -> Vec<usize> {
        self.inner.breaks(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Log {
        fills: Vec<Rect>,
        own: Vec<(&'static str, Rect, f32)>,
        words: Vec<(f32, i32, i32)>,
        icons: Vec<(String, i32, i32)>,
        images: Vec<(usize, usize, Rect)>,
    }
    impl Painter for Log {
        fn fill(&mut self, r: Rect, _: u32) {
            self.fills.push(r);
        }
        fn round(&mut self, _: Rect, _: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
            let _ = paint(30, 15, -3.0);
        }
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn frost(&mut self, r: Rect, radius: f32, _: f32) {
            self.own.push(("frost", r, radius));
        }
        fn shadow(&mut self, r: Rect, radius: f32) {
            self.own.push(("shadow", r, radius));
        }
        fn app_icon(&mut self, _: &str, r: Rect, _: Rgb) {
            self.own.push(("app_icon", r, 0.0));
        }
        fn stand_in_for(&mut self, face: &str) -> Option<String> {
            (face == "Calibri").then(|| "Carlito".into())
        }
        fn text(&mut self, s: &str, size: f32, x: i32, b: i32, _: Rgb, bold: bool) -> f32 {
            self.words.push((size, x, b));
            self.width(s, size, bold)
        }
        fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
            s.chars().count() as f32 * size * 0.5
        }
        fn icon(&mut self, name: &str, x: i32, y: i32, _: Rgb) {
            self.icons.push((name.into(), x, y));
        }
        fn image(&mut self, _: &[u8], w: usize, h: usize, dest: Rect) {
            self.images.push((w, h, dest));
        }
    }

    #[test]
    fn a_form_at_150_percent_is_drawn_in_the_screen_s_pixels() {
        let mut log = Log::default();
        let mut s = Scaled { inner: &mut log, scale: 1.5 };
        s.fill(Rect::new(10, 10, 20, 20), 0);
        let w = s.width("abcd", 12.0, false);
        assert_eq!(w, 24.0, "widths in the form's units: as at 100 %");
        s.text("ไผ่", 12.0, 10, 20, (0, 0, 0), false);
        s.icon("web-16", 0, 0, (0, 0, 0));
        s.image(&[0; 4 * 30 * 30], 30, 30, Rect::new(0, 0, 20, 20));
        s.image(&[0; 4 * 4], 2, 2, Rect::new(0, 0, 4, 4));
        let mut got = None;
        s.round(Rect::new(0, 0, 40, 20), 4.0, &mut |x, y, d| {
            got = Some((x, y, d));
            0
        });
        assert_eq!(log.fills[0], Rect::new(15, 15, 30, 30));
        assert_eq!(log.words[0], (18.0, 15, 30), "12 px words drawn at 18 device pixels");
        assert_eq!(log.icons[0], ("web".into(), 0, 0), "a 24-pixel icon in place of the 16 at 150 %");
        assert_eq!(log.images[0], (30, 30, Rect::new(0, 0, 30, 30)), "a picture at the device's size drawn as it is");
        assert_eq!(log.images[1], (6, 6, Rect::new(0, 0, 6, 6)), "a small one made the device's size");
        assert_eq!(got, Some((20, 10, -2.0)), "the paint asked in the form's units");
        let mut log = Log::default();
        Scaled { inner: &mut log, scale: 1.25 }.icon("web-16", 0, 0, (0, 0, 0));
        assert_eq!(log.icons[0].0, "web-16", "at 125 % the 16 stays");
        // at 200 %: a 16 is the 32, a 24 the 40, each centred where it was
        let mut log = Log::default();
        let mut s = Scaled { inner: &mut log, scale: 2.0 };
        s.icon("folder-16", 10, 10, (0, 0, 0));
        s.icon("folder", 10, 10, (0, 0, 0));
        assert_eq!(log.icons[0], ("folder-32".into(), 20, 20));
        assert_eq!(log.icons[1], ("folder-40".into(), 24, 24), "the 24-unit icon's middle at (22, 22) units");
        // a size of its own (a menu bar's mark at 18): that size times the scale, centred
        let mut log = Log::default();
        let mut s = Scaled { inner: &mut log, scale: 1.5 };
        s.icon("mark-18", 10, 10, (0, 0, 0));
        s.icon("lang-th-16", 10, 10, (0, 0, 0));
        s.icon("lang-th", 10, 10, (0, 0, 0));
        assert_eq!(log.icons[0], ("mark-27".into(), 16, 16), "18 units at 150 %: 27 pixels, its middle where it was");
        assert_eq!(log.icons[1].0, "lang-th", "a name with a dash, at 16: the 24 as before");
        assert_eq!(log.icons[2].0, "lang-th-32", "a name with a dash and no size: the 24-unit one (36: the 32)");
    }

    /// A font menu's row in its own face at 150 %: the face passed on, its size and place
    /// scaled as plain words are; a painter without faces draws them in its own.
    #[test]
    fn words_in_a_face_are_scaled_as_words_are() {
        #[derive(Default)]
        struct Faces {
            drawn: Vec<(String, f32, i32, i32)>,
        }
        impl Painter for Faces {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, s: &str, size: f32, x: i32, b: i32, _: Rgb, _: bool) -> f32 {
                self.drawn.push((String::new(), size, x, b));
                s.chars().count() as f32 * size * 0.5
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn text_face(&mut self, face: &str, s: &str, size: f32, x: i32, b: i32, _: Rgb, _: bool) -> f32 {
                self.drawn.push((face.into(), size, x, b));
                s.chars().count() as f32 * size
            }
            fn width_face(&mut self, _: &str, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        }
        let mut f = Faces::default();
        let mut s = Scaled { inner: &mut f, scale: 1.5 };
        assert_eq!(s.width_face("Sarabun", "abcd", 12.0, false), 48.0, "in the form's units");
        assert_eq!(s.text_face("Sarabun", "ab", 12.0, 10, 20, (0, 0, 0), false), 24.0);
        assert_eq!(f.drawn[0], ("Sarabun".into(), 18.0, 15, 30));
        // a painter with no faces: drawn as words
        let mut log = Log::default();
        assert_eq!(log.width_face("Sarabun", "abcd", 12.0, false), log.width("abcd", 12.0, false));
        log.text_face("Sarabun", "ab", 12.0, 10, 20, (0, 0, 0), false);
        assert_eq!(log.words[0], (12.0, 10, 20));
    }

    /// A document's run at 150 %: its face, bold and slant passed on, its size and place scaled
    /// as words are, its width and its line's room given back in the form's units.
    #[test]
    fn a_document_s_runs_are_scaled_as_words_are() {
        #[derive(Default)]
        struct Runs {
            drawn: Vec<(Option<String>, f32, bool, bool, i32, i32)>,
        }
        impl Painter for Runs {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
            fn text_run(&mut self, f: &crate::RunFace, s: &str, x: i32, b: i32, _: Rgb) -> f32 {
                self.drawn.push((f.face.map(str::to_string), f.size, f.bold, f.italic, x, b));
                self.width_run(f, s)
            }
            fn width_run(&mut self, f: &crate::RunFace, s: &str) -> f32 {
                s.chars().count() as f32 * f.size * 0.6
            }
            fn metrics_run(&mut self, f: &crate::RunFace) -> Option<crate::RunMetrics> {
                Some(crate::RunMetrics { ascent: f.size, descent: f.size / 4.0, gap: 0.0 })
            }
        }
        let mut log = Runs::default();
        let mut s = Scaled { inner: &mut log, scale: 1.5 };
        let f = crate::RunFace { face: Some("Sarabun"), size: 20.0, bold: true, italic: true };
        assert_eq!(s.text_run(&f, "ไผ่ab", 10, 20, (0, 0, 0)), 60.0, "the width in the form's units");
        assert_eq!(s.width_run(&f, "ab"), 24.0);
        assert_eq!(s.metrics_run(&f), Some(crate::RunMetrics { ascent: 20.0, descent: 5.0, gap: 0.0 }));
        assert_eq!(log.drawn, vec![(Some("Sarabun".into()), 30.0, true, true, 15, 30)]);
        // a painter that reads no fonts: no room said, the words drawn as styled words
        let mut plain = Log::default();
        let mut s = Scaled { inner: &mut plain, scale: 2.0 };
        assert_eq!(s.metrics_run(&f), None);
        assert_eq!(s.width_run(&crate::RunFace { face: None, size: 10.0, bold: false, italic: false }, "abcd"), 20.0);
    }

    /// The painter's own frost, shadow and program icons go through, scaled (not the trait's
    /// stand-ins: three faint boxes for a shadow, glass for frost), and so does its answer of a
    /// missing face.
    #[test]
    fn the_painter_s_own_frost_and_shadow_go_through() {
        let mut log = Log::default();
        let mut s = Scaled { inner: &mut log, scale: 1.5 };
        s.frost(Rect::new(10, 10, 100, 40), 14.0, 0.0);
        s.shadow(Rect::new(10, 10, 100, 40), 14.0);
        s.app_icon("notes", Rect::new(0, 0, 32, 32), (0, 0, 0));
        assert_eq!(s.stand_in_for("Calibri").as_deref(), Some("Carlito"));
        assert_eq!(log.own, vec![("frost", Rect::new(15, 15, 150, 60), 21.0), ("shadow", Rect::new(15, 15, 150, 60), 21.0), ("app_icon", Rect::new(0, 0, 48, 48), 0.0)]);
        assert!(log.fills.is_empty());
    }
}
