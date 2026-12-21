//! A chart as an SVG picture (Export > SVG): the same drawing as on the screen, written as SVG's
//! shapes and words; its words measured by the platform's own fonts, so they sit as they do there.

use crate::{Across, Down, Rect, Rgba, Surface};

/// How wide words are, bold or not, as the platform's fonts have them.
type Measure<'a> = Box<dyn FnMut(&str, bool) -> f32 + 'a>;

/// A surface that writes SVG.
pub struct Svg<'a> {
    out: String,
    measure: Measure<'a>,
    line_h: f32,
    font: String,
    clips: usize,
    clipped: bool,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn paint(c: Rgba) -> String {
    if c.a == 255 {
        format!("rgb({},{},{})", c.r, c.g, c.b)
    } else {
        format!("rgba({},{},{},{:.3})", c.r, c.g, c.b, c.a as f32 / 255.0)
    }
}

impl<'a> Svg<'a> {
    /// A picture `w` by `h`; `measure` gives words' widths (bold or not), `line_h` a line's
    /// height, `font` the CSS font family.
    pub fn new(w: f32, h: f32, line_h: f32, font: &str, measure: impl FnMut(&str, bool) -> f32 + 'a) -> Svg<'a> {
        let out = format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w:.0}\" height=\"{h:.0}\" viewBox=\"0 0 {w:.0} {h:.0}\" font-family=\"{}\" font-size=\"{:.1}\">\n", esc(font), line_h * 0.8);
        Svg { out, measure: Box::new(measure), line_h, font: font.to_string(), clips: 0, clipped: false }
    }

    /// The picture, closed.
    pub fn finish(mut self) -> String {
        if self.clipped {
            self.out.push_str("</g>\n");
        }
        self.out.push_str("</svg>\n");
        self.out
    }

    fn points(pts: &[(f32, f32)]) -> String {
        pts.iter().map(|(x, y)| format!("{x:.1},{y:.1}")).collect::<Vec<_>>().join(" ")
    }
}

impl Surface for Svg<'_> {
    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgba) {
        self.out.push_str(&format!("<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" fill=\"{}\"/>\n", paint(c)));
    }
    fn round_rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba, top_only: bool) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        if top_only && r > 0.0 {
            let d = format!("M{x:.1},{:.1} V{:.1} A{r:.1},{r:.1} 0 0 1 {:.1},{y:.1} H{:.1} A{r:.1},{r:.1} 0 0 1 {:.1},{:.1} V{:.1} Z", y + h, y + r, x + r, x + w - r, x + w, y + r, y + h);
            self.out.push_str(&format!("<path d=\"{d}\" fill=\"{}\"/>\n", paint(c)));
        } else {
            self.out.push_str(&format!("<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{w:.1}\" height=\"{h:.1}\" rx=\"{r:.1}\" fill=\"{}\"/>\n", paint(c)));
        }
    }
    fn line(&mut self, pts: &[(f32, f32)], c: Rgba, width: f32) {
        if pts.len() > 1 {
            self.out.push_str(&format!("<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{width:.2}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>\n", Self::points(pts), paint(c)));
        }
    }
    fn area(&mut self, pts: &[(f32, f32)], base: f32, _top: f32, c: Rgba, faint: u8) {
        if pts.len() < 2 {
            return;
        }
        let mut poly = pts.to_vec();
        poly.push((pts[pts.len() - 1].0, base));
        poly.push((pts[0].0, base));
        let mid = c.alpha(((c.a as u16 + faint as u16) / 2) as u8);
        self.out.push_str(&format!("<polygon points=\"{}\" fill=\"{}\"/>\n", Self::points(&poly), paint(mid)));
    }
    fn polygon(&mut self, pts: &[(f32, f32)], c: Rgba) {
        if pts.len() > 2 {
            self.out.push_str(&format!("<polygon points=\"{}\" fill=\"{}\"/>\n", Self::points(pts), paint(c)));
        }
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, c: Rgba) {
        self.out.push_str(&format!("<circle cx=\"{x:.1}\" cy=\"{y:.1}\" r=\"{r:.2}\" fill=\"{}\"/>\n", paint(c)));
    }
    fn pie(&mut self, x: f32, y: f32, d: f32, start: f32, sweep: f32, c: Rgba, edge: Rgba, edge_w: f32) {
        let (cx, cy, r) = (x + d / 2.0, y + d / 2.0, d / 2.0);
        let stroke = if edge_w > 0.0 { format!(" stroke=\"{}\" stroke-width=\"{edge_w:.1}\"", paint(edge)) } else { String::new() };
        if sweep.abs() >= 359.99 {
            self.out.push_str(&format!("<circle cx=\"{cx:.1}\" cy=\"{cy:.1}\" r=\"{r:.1}\" fill=\"{}\"{stroke}/>\n", paint(c)));
            return;
        }
        let (a, b) = (start.to_radians(), (start + sweep).to_radians());
        let large = if sweep.abs() > 180.0 { 1 } else { 0 };
        let dir = if sweep >= 0.0 { 1 } else { 0 };
        let d = format!("M{cx:.1},{cy:.1} L{:.1},{:.1} A{r:.1},{r:.1} 0 {large} {dir} {:.1},{:.1} Z", cx + a.cos() * r, cy + a.sin() * r, cx + b.cos() * r, cy + b.sin() * r);
        self.out.push_str(&format!("<path d=\"{d}\" fill=\"{}\"{stroke}/>\n", paint(c)));
    }
    fn text(&mut self, s: &str, r: Rect, c: Rgba, bold: bool, across: Across, down: Down) {
        if s.is_empty() {
            return;
        }
        let (x, anchor) = match across {
            Across::Left => (r.left, "start"),
            Across::Center => ((r.left + r.right) / 2.0, "middle"),
            Across::Right => (r.right, "end"),
        };
        let y = match down {
            Down::Top => r.top + self.line_h * 0.8,
            Down::Middle => (r.top + r.bottom) / 2.0 + self.line_h * 0.3,
            Down::Bottom => r.bottom - self.line_h * 0.2,
        };
        let weight = if bold { " font-weight=\"bold\"" } else { "" };
        self.out.push_str(&format!("<text x=\"{x:.1}\" y=\"{y:.1}\" text-anchor=\"{anchor}\" fill=\"{}\"{weight}>{}</text>\n", paint(c), esc(s)));
    }
    fn text_width(&mut self, s: &str, bold: bool) -> f32 {
        (self.measure)(s, bold)
    }
    fn text_height(&mut self) -> f32 {
        self.line_h
    }
    fn big_text(&mut self, s: &str, r: Rect, c: Rgba, bold: bool, size: f32) {
        let weight = if bold { " font-weight=\"bold\"" } else { "" };
        self.out.push_str(&format!("<text x=\"{:.1}\" y=\"{:.1}\" text-anchor=\"middle\" font-size=\"{size:.1}\" fill=\"{}\"{weight}>{}</text>\n", (r.left + r.right) / 2.0, (r.top + r.bottom) / 2.0 + size * 0.35, paint(c), esc(s)));
    }
    fn text_turned(&mut self, s: &str, x: f32, y: f32, degrees: f32, c: Rgba, bold: bool) {
        let weight = if bold { " font-weight=\"bold\"" } else { "" };
        let anchor = if degrees.abs() > 89.0 { "middle" } else { "end" };
        let dy = if degrees.abs() > 89.0 { self.line_h * if degrees < 0.0 { 0.8 } else { -0.2 } } else { self.line_h * 0.3 };
        self.out.push_str(&format!("<text transform=\"translate({x:.1},{y:.1}) rotate({degrees:.1})\" x=\"0\" y=\"{dy:.1}\" text-anchor=\"{anchor}\" fill=\"{}\"{weight}>{}</text>\n", paint(c), esc(s)));
    }
    fn clip(&mut self, r: Option<Rect>) {
        if self.clipped {
            self.out.push_str("</g>\n");
            self.clipped = false;
        }
        if let Some(r) = r {
            self.clips += 1;
            let id = format!("c{}", self.clips);
            self.out.push_str(&format!("<clipPath id=\"{id}\"><rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\"/></clipPath><g clip-path=\"url(#{id})\">\n", r.left, r.top, r.right - r.left, r.bottom - r.top));
            self.clipped = true;
        }
    }
}

impl Svg<'_> {
    /// The CSS font family it was made with.
    pub fn font(&self) -> &str {
        &self.font
    }
}
