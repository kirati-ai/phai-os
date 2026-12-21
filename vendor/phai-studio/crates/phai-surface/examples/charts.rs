//! A picture of phai-chart's charts drawn on a Painter (phai-surface's chart.rs over its paths):
//! `cargo run -p phai-surface --example charts -- charts.png`. Words are left out (this painter has
//! no font: a program's painter, phai-display's, draws them).

use phai_surface::chart::phai_chart::{Chart, Data, Look, Rgba, Type};
use phai_surface::path::{Ink, Path};
use phai_surface::{Painter, Pixels, Rect, Rgb};

struct Canvas(Pixels);

impl Painter for Canvas {
    fn fill(&mut self, r: Rect, color: u32) {
        self.0.fill(r, color);
    }
    fn round(&mut self, r: Rect, radius: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
        self.0.round(r, radius, paint);
    }
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, s: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
        s.chars().count() as f32 * 7.0
    }
    fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
        s.chars().count() as f32 * 7.0
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
    fn image(&mut self, rgba: &[u8], w: usize, h: usize, dest: Rect) {
        self.0.image(rgba, w, h, dest);
    }
    fn clip(&mut self, r: Option<Rect>) {
        self.0.set_clip(r);
    }
    fn fill_path(&mut self, path: &Path, color: u32) {
        self.0.fill_path(path, Ink::Fill, color);
    }
    fn stroke_path(&mut self, path: &Path, width: f32, round: bool, color: u32) {
        self.0.fill_path(path, Ink::Stroke { width, round }, color);
    }
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "charts.png".into());
    let kinds = [Type::Column, Type::Bar, Type::Line, Type::Area, Type::Pie, Type::Doughnut, Type::Scatter, Type::Radar, Type::Gauge];
    let (cw, ch) = (400, 260);
    let mut cv = Canvas(Pixels::new(cw * 3, ch * 3, 1.0));
    let look = Look::from_theme(Rgba::rgb(255, 255, 255), Rgba::rgb(30, 30, 30), None, None, Some(Rgba::rgb(0x12, 0x85, 0x5f)), false);
    for (i, kind) in kinds.iter().enumerate() {
        let mut c = Chart::new();
        c.kind = *kind;
        c.markers = matches!(kind, Type::Line);
        c.data = match kind {
            Type::Scatter => Data::parse("x,a,b\n1,3,2\n2,5,3\n3,4,6\n4,8,5\n5,7,9"),
            _ => Data::parse("m,a,b,c\n1,120,80,60\n2,150,90,75\n3,90,100,120\n4,180,110,95\n5,160,130,140"),
        };
        let (x, y) = ((i as i32 % 3) * cw, (i as i32 / 3) * ch);
        let r = Rect::new(x + 4, y + 4, cw - 8, ch - 8);
        phai_surface::chart::draw(&mut c, &mut cv, r, &look, 12.0, None, &|w| w.to_string());
    }
    let p = &cv.0;
    let mut rgba = Vec::with_capacity(p.px.len() * 4);
    for v in &p.px {
        let a = v >> 24;
        let un = |s: u32| (((v >> s) & 255) * 255 + a / 2).checked_div(a).map_or(0, |c| c.min(255) as u8);
        rgba.extend_from_slice(&[un(16), un(8), un(0), a as u8]);
    }
    let img = phai_icon_image(p.w as usize, p.h as usize, rgba);
    std::fs::write(&out, img).expect("written");
    println!("{out}: {} x {}", p.w, p.h);
}

/// PNG through phai-icon (phai-surface's own dependency).
fn phai_icon_image(w: usize, h: usize, rgba: Vec<u8>) -> Vec<u8> {
    phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })
}
