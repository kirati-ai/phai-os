//! phai-chart's charts on a [`Painter`]: every chart phai-chart draws (columns, bars, lines, areas,
//! pies, doughnuts, scatter, radar, gauges, candlesticks...) shown by any Phai form, and by Phai
//! Office (ปล้องไผ่'s charts over a sheet, 2026-12-09). Shapes go through the painter's paths
//! ([`Painter::fill_path`], [`Painter::stroke_path`]), anti-aliased; words through its own text, so
//! Thai is drawn as the painter draws it.
//!
//! What it bears: a chart drawn inside a clip the program already has (a sheet's cells) keeps to
//! it, its own clips (the plot) within that one ([`ChartPainter::within`]); rectangles on whole
//! pixels are plain fills (a chart's background, its gridlines) and only those between pixels are
//! paths; words that do not fit their room are cut with "…" (phai-chart's promise); an area's
//! fading fill is laid at its middle strength (a painter has no gradient path yet), as phai-chart's
//! SVG does; turned words are written level (a painter has no turned words yet).

use crate::path::Path;
use crate::{Painter, Rect, RunFace};
pub use phai_chart;
use phai_chart::{Across, Down, Rgba, Surface};

/// A painter lent to phai-chart: [`phai_chart::Chart::draw`] draws on it.
pub struct ChartPainter<'a> {
    p: &'a mut dyn Painter,
    /// The size of its words, in the painter's units.
    size: f32,
    /// The face of its words (None: the painter's own).
    face: Option<String>,
    /// The clip the program has in force while the chart is drawn: the chart's own are kept inside
    /// it, and given back when the chart is done with its own.
    outer: Option<Rect>,
    metrics: Option<(f32, f32, f32)>,
}

/// A premultiplied colour of the painter's from phai-chart's.
pub fn colour(c: Rgba) -> u32 {
    crate::rgba(c.r, c.g, c.b, c.a)
}

fn near_whole(v: f32) -> bool {
    (v - v.round()).abs() < 0.01
}

impl<'a> ChartPainter<'a> {
    /// A chart's surface on `p`, its words `size` large in the painter's own face.
    pub fn new(p: &'a mut dyn Painter, size: f32) -> ChartPainter<'a> {
        ChartPainter { p, size: size.max(1.0), face: None, outer: None, metrics: None }
    }

    /// Its words in the face `face` (a workbook's theme font: `Calibri`, `Sarabun`).
    pub fn face(mut self, face: Option<&str>) -> ChartPainter<'a> {
        self.face = face.filter(|f| !f.is_empty()).map(str::to_string);
        self.metrics = None;
        self
    }

    /// The program's own clip in force on the painter (the chart's own kept inside it); the chart
    /// then gives it back when it is done with its own, not "everywhere".
    pub fn within(mut self, clip: Option<Rect>) -> ChartPainter<'a> {
        self.outer = clip;
        self
    }

    fn run(&self) -> RunFace<'_> {
        RunFace { face: self.face.as_deref(), size: self.size, bold: false, italic: false }
    }

    /// Above the baseline, below it, and a line's height.
    fn metrics(&mut self) -> (f32, f32, f32) {
        if let Some(m) = self.metrics {
            return m;
        }
        let f = RunFace { face: self.face.as_deref(), size: self.size, bold: false, italic: false };
        let m = match self.p.metrics_run(&f) {
            Some(m) if m.ascent > 0.0 => (m.ascent, m.descent.max(0.0), (m.ascent + m.descent.max(0.0) + m.gap.max(0.0)).max(self.size)),
            _ => (self.size * 0.95, self.size * 0.3, self.size * 1.35),
        };
        self.metrics = Some(m);
        m
    }

    fn words(&mut self, s: &str, size: f32, x: f32, baseline: f32, c: Rgba, bold: bool) {
        let col = (c.r, c.g, c.b);
        let f = RunFace { face: self.face.as_deref(), size, bold, italic: false };
        self.p.text_run(&f, s, x.round() as i32, baseline.round() as i32, col);
    }

    fn width_at(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        let f = RunFace { face: self.face.as_deref(), size, bold, italic: false };
        self.p.width_run(&f, s)
    }

    /// `s` cut with "…" to `room` wide.
    fn fit(&mut self, s: &str, room: f32, size: f32, bold: bool) -> String {
        if self.width_at(s, size, bold) <= room + 0.5 {
            return s.to_string();
        }
        let stops = self.p.stops(s);
        // halving over the caret stops (never between a letter and its marks)
        let (mut lo, mut hi) = (0usize, stops.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let cut = stops.get(mid).copied().unwrap_or(s.len());
            let t = format!("{}…", &s[..cut]);
            if self.width_at(&t, size, bold) <= room + 0.5 {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        let cut = stops.get(lo).copied().unwrap_or(0);
        if cut == 0 {
            return String::new();
        }
        format!("{}…", &s[..cut])
    }
}

impl Surface for ChartPainter<'_> {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        if w <= 0.0 || h <= 0.0 || !(x.is_finite() && y.is_finite() && w.is_finite() && h.is_finite()) {
            return;
        }
        if near_whole(x) && near_whole(y) && near_whole(w) && near_whole(h) {
            self.p.fill(Rect::new(x.round() as i32, y.round() as i32, w.round() as i32, h.round() as i32), colour(c));
        } else {
            self.p.fill_path(&Path::polygon(&[(x, y), (x + w, y), (x + w, y + h), (x, y + h)]), colour(c));
        }
    }
    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba, top_only: bool) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if r < 0.5 {
            return self.fill_rect(x, y, w, h, c);
        }
        let mut p = Path::new();
        p.move_to(x, y + h);
        p.arc(x + r, y + r, r, 180.0, 90.0);
        p.arc(x + w - r, y + r, r, 270.0, 90.0);
        if top_only {
            p.line_to(x + w, y + h);
        } else {
            p.arc(x + w - r, y + h - r, r, 0.0, 90.0);
            p.arc(x + r, y + h - r, r, 90.0, 90.0);
        }
        p.close();
        self.p.fill_path(&p, colour(c));
    }
    fn line(&mut self, pts: &[(f32, f32)], c: Rgba, width: f32) {
        if pts.len() < 2 {
            return;
        }
        // a level or upright line of whole width on whole pixels: a fill (gridlines, axes)
        if pts.len() == 2 && near_whole(width) && width >= 1.0 {
            let ((x0, y0), (x1, y1)) = (pts[0], pts[1]);
            let half = width / 2.0;
            if (y0 - y1).abs() < 0.01 && near_whole(y0 - half) && near_whole(x0) && near_whole(x1) {
                let (a, b) = (x0.min(x1), x0.max(x1));
                return self.fill_rect(a, y0 - half, b - a, width, c);
            }
            if (x0 - x1).abs() < 0.01 && near_whole(x0 - half) && near_whole(y0) && near_whole(y1) {
                let (a, b) = (y0.min(y1), y0.max(y1));
                return self.fill_rect(x0 - half, a, width, b - a, c);
            }
        }
        self.p.stroke_path(&Path::polyline(pts), width, true, colour(c));
    }
    fn area(&mut self, pts: &[(f32, f32)], base: f32, _top: f32, c: Rgba, faint: u8) {
        if pts.len() < 2 {
            return;
        }
        let mut poly = pts.to_vec();
        poly.push((pts[pts.len() - 1].0, base));
        poly.push((pts[0].0, base));
        let mid = c.alpha(((c.a as u16 + faint as u16) / 2) as u8);
        self.p.fill_path(&Path::polygon(&poly), colour(mid));
    }
    fn polygon(&mut self, pts: &[(f32, f32)], c: Rgba) {
        if pts.len() > 2 {
            self.p.fill_path(&Path::polygon(pts), colour(c));
        }
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgba) {
        if r > 0.0 {
            self.p.fill_path(&Path::circle(x, y, r), colour(c));
        }
    }
    fn pie(&mut self, x: f32, y: f32, d: f32, start: f32, sweep: f32, c: Rgba, edge: Rgba, edge_w: f32) {
        let (cx, cy, r) = (x + d / 2.0, y + d / 2.0, d / 2.0);
        if r <= 0.0 || sweep == 0.0 {
            return;
        }
        let p = if sweep.abs() >= 359.99 {
            Path::circle(cx, cy, r)
        } else {
            let mut p = Path::new();
            p.move_to(cx, cy).arc(cx, cy, r, start, sweep).close();
            p
        };
        self.p.fill_path(&p, colour(c));
        if edge_w > 0.0 && edge.a > 0 {
            self.p.stroke_path(&p, edge_w, false, colour(edge));
        }
    }
    fn text(&mut self, s: &str, r: phai_chart::Rect, c: Rgba, bold: bool, across: Across, down: Down) {
        if s.is_empty() || r.right <= r.left {
            return;
        }
        let size = self.size;
        let s = self.fit(s, r.right - r.left, size, bold);
        if s.is_empty() {
            return;
        }
        let w = self.width_at(&s, size, bold);
        let (asc, desc, _) = self.metrics();
        let x = match across {
            Across::Left => r.left,
            Across::Center => (r.left + r.right - w) / 2.0,
            Across::Right => r.right - w,
        };
        let baseline = match down {
            Down::Top => r.top + asc,
            Down::Middle => (r.top + r.bottom + asc - desc) / 2.0,
            Down::Bottom => r.bottom - desc,
        };
        self.words(&s, size, x, baseline, c, bold);
    }
    fn text_width(&mut self, s: &str, bold: bool) -> f32 {
        let size = self.size;
        self.width_at(s, size, bold)
    }
    fn text_height(&mut self) -> f32 {
        self.metrics().2
    }
    fn big_text(&mut self, s: &str, r: phai_chart::Rect, c: Rgba, bold: bool, size: f32) {
        let k = size / self.size;
        let (asc, desc, _) = self.metrics();
        let w = self.width_at(s, size, bold);
        let baseline = (r.top + r.bottom + (asc - desc) * k) / 2.0;
        self.words(s, size, (r.left + r.right - w) / 2.0, baseline, c, bold);
    }
    fn clip(&mut self, r: Option<phai_chart::Rect>) {
        let r = r.map(|r| {
            let (x0, y0) = (r.left.floor() as i32, r.top.floor() as i32);
            let own = Rect::new(x0, y0, r.right.ceil() as i32 - x0, r.bottom.ceil() as i32 - y0);
            match self.outer {
                Some(o) => intersect(own, o),
                None => own,
            }
        });
        self.p.clip(r.or(self.outer));
    }
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.max(b.x), a.y.max(b.y));
    let (x1, y1) = (a.right().min(b.right()), a.bottom().min(b.bottom()));
    Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
}

impl ChartPainter<'_> {
    /// The words' face and size it draws with (for a program that lays out round the chart).
    pub fn run_face(&self) -> RunFace<'_> {
        self.run()
    }
}

/// `chart` drawn into `r` on `p` (words `size` large): its layout kept for its clicks
/// ([`phai_chart::Chart::hit`]). The words are the chart's own (`words` turns the few it writes
/// itself, "No data yet", into the program's language).
pub fn draw(chart: &mut phai_chart::Chart, p: &mut dyn Painter, r: Rect, look: &phai_chart::Look, size: f32, clip: Option<Rect>, words: &dyn Fn(&str) -> String) {
    let mut s = ChartPainter::new(p, size).within(clip);
    let area = phai_chart::Rect::new(r.x as f32, r.y as f32, r.right() as f32, r.bottom() as f32);
    chart.draw(&mut s, area, 1.0, look, words);
    s.clip(None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{rgba, Rgb};
    use phai_chart::{Chart, Data, Look, Type};

    /// A painter of pixels whose words are blocks (as wide as 7 a letter): enough to see where.
    struct Canvas {
        px: crate::Pixels,
        words: Vec<(String, i32, i32)>,
        clips: Vec<Option<Rect>>,
    }

    impl Painter for Canvas {
        fn fill(&mut self, r: Rect, color: u32) {
            self.px.fill(r, color);
        }
        fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
            self.px.round(r, radius, paint);
        }
        fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
        fn text(&mut self, s: &str, _: f32, x: i32, baseline: i32, _: Rgb, _: bool) -> f32 {
            self.words.push((s.to_string(), x, baseline));
            s.chars().count() as f32 * 7.0
        }
        fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
            s.chars().count() as f32 * 7.0
        }
        fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: Rect) {
            self.px.image(rgba, w, h, dest);
        }
        fn clip(&mut self, r: Option<Rect>) {
            self.clips.push(r);
            self.px.set_clip(r);
        }
        fn fill_path(&mut self, path: &Path, color: u32) {
            self.px.fill_path(path, crate::path::Ink::Fill, color);
        }
        fn stroke_path(&mut self, path: &Path, width: f32, round: bool, color: u32) {
            self.px.fill_path(path, crate::path::Ink::Stroke { width, round }, color);
        }
    }

    fn look() -> Look {
        Look::from_theme(Rgba::rgb(255, 255, 255), Rgba::rgb(30, 30, 30), None, None, Some(Rgba::rgb(0x12, 0x85, 0x5f)), false)
    }

    pub(crate) fn sample(kind: Type) -> Chart {
        let mut c = Chart::new();
        c.kind = kind;
        c.title = "ยอดขาย".into();
        c.data = match kind {
            Type::Scatter => Data::parse("x,y\n1,3\n2,5\n3,4\n4,8\n5,7"),
            _ => Data::parse("เดือน,ขาย,ทุน\nม.ค.,120,80\nก.พ.,150,90\nมี.ค.,90,100\nเม.ย.,180,110"),
        };
        c
    }

    fn drawn(kind: Type) -> Canvas {
        let mut cv = Canvas { px: crate::Pixels::new(480, 300, 1.0), words: Vec::new(), clips: Vec::new() };
        let mut c = sample(kind);
        draw(&mut c, &mut cv, Rect::new(0, 0, 480, 300), &look(), 12.0, None, &|w| w.to_string());
        cv
    }

    /// How many pixels are near `c`.
    fn count(p: &crate::Pixels, c: Rgba) -> usize {
        p.px.iter().filter(|v| {
            let (r, g, b) = ((*v >> 16) & 255, (*v >> 8) & 255, *v & 255);
            (r as i32 - c.r as i32).abs() < 12 && (g as i32 - c.g as i32).abs() < 12 && (b as i32 - c.b as i32).abs() < 12 && *v >> 24 == 255
        }).count()
    }

    #[test]
    fn every_chart_is_drawn_in_its_colours() {
        let pal = look().palette;
        for kind in [Type::Column, Type::Bar, Type::Line, Type::Area, Type::Pie, Type::Doughnut, Type::Scatter, Type::Radar] {
            let cv = drawn(kind);
            let first = count(&cv.px, pal[0]);
            assert!(first > 60, "{kind:?}: the first series' colour on {first} pixels");
            if !matches!(kind, Type::Scatter) {
                let second = count(&cv.px, pal[1]);
                assert!(second > 30, "{kind:?}: the second's on {second}");
            }
            // its words: the title, in the middle at the top
            assert!(cv.words.iter().any(|w| w.0 == "ยอดขาย" && w.2 < 60), "{kind:?}: {:?}", cv.words);
            // the background is the look's
            assert_eq!(cv.px.at(2, 2), rgba(255, 255, 255, 255), "{kind:?}");
            // its clips given back
            assert_eq!(cv.clips.last().copied().flatten(), None, "{kind:?}");
        }
    }

    #[test]
    fn columns_stand_where_their_values_say() {
        let cv = drawn(Type::Column);
        let green = look().palette[0];
        // the tallest green column (เม.ย., 180) is higher than the lowest (มี.ค., 90)
        let col_top = |x0: i32, x1: i32| (0..300).find(|y| (x0..x1).any(|x| {
            let v = cv.px.at(x, *y);
            let (r, g, b) = ((v >> 16) & 255, (v >> 8) & 255, v & 255);
            (r as i32 - green.r as i32).abs() < 8 && (g as i32 - green.g as i32).abs() < 8 && (b as i32 - green.b as i32).abs() < 8
        }));
        let quarters: Vec<Option<i32>> = (0..4).map(|i| col_top(60 + i * 100, 60 + (i + 1) * 100)).collect();
        let (mar, apr) = (quarters[2].unwrap(), quarters[3].unwrap());
        assert!(apr < mar, "{quarters:?}");
    }

    #[test]
    fn a_pie_is_round_and_its_edges_smooth() {
        let cv = drawn(Type::Pie);
        let soft = cv.px.px.iter().filter(|v| (1..255).contains(&(**v >> 24)) || {
            let g = (**v >> 8) & 255;
            **v >> 24 == 255 && g > 140 && g < 250 && (**v >> 16) & 255 > 60
        }).count();
        assert!(soft > 20, "{soft}");
    }

    #[test]
    fn a_chart_in_a_program_s_clip_keeps_to_it() {
        let mut cv = Canvas { px: crate::Pixels::new(480, 300, 1.0), words: Vec::new(), clips: Vec::new() };
        let mut c = sample(Type::Line);
        let keep = Rect::new(0, 0, 240, 300);
        cv.clip(Some(keep));
        draw(&mut c, &mut cv, Rect::new(0, 0, 480, 300), &look(), 12.0, Some(keep), &|w| w.to_string());
        assert!(cv.clips.iter().skip(1).all(|c| c.is_some_and(|c| c.right() <= 240)), "{:?}", cv.clips);
        assert_eq!(cv.px.at(400, 150), 0);
        assert_eq!(cv.px.at(100, 5), rgba(255, 255, 255, 255));
    }

    #[test]
    fn words_that_do_not_fit_are_cut() {
        let mut cv = Canvas { px: crate::Pixels::new(100, 40, 1.0), words: Vec::new(), clips: Vec::new() };
        let mut s = ChartPainter::new(&mut cv, 12.0);
        s.text("สวัสดีปีใหม่ทุกคน", phai_chart::Rect::new(0.0, 0.0, 50.0, 20.0), Rgba::rgb(0, 0, 0), false, Across::Left, Down::Top);
        let w = &cv.words[0].0;
        assert!(w.ends_with('…') && w.chars().count() <= 7, "{w}");
    }
}
