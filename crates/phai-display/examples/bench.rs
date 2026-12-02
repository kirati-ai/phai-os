//! How long each kind of drawing takes on a 1280 x 800 canvas.
use phai_display::canvas::{Canvas, Rect};
fn main() {
    let (w, h) = (1280usize, 800usize);
    let look = phai_display::look(w, h);
    let mut c = Canvas::new(w, h);
    let t = |name: &str, f: &mut dyn FnMut()| {
        let s = std::time::Instant::now();
        for _ in 0..10 { f(); }
        eprintln!("{name:12} {:.2} ms", s.elapsed().as_secs_f64() * 100.0);
    };
    t("copy", &mut || c.copy_from(&look.wallpaper));
    t("glass 500k", &mut || c.glass(Rect::new(100, 100, 800, 625), 14.0, &look.frosted, 0.4, 0.2));
    t("shadow", &mut || c.shadow(Rect::new(100, 100, 800, 625), 14.0, 34.0, 12, 0.6));
    t("round 500k", &mut || c.round(Rect::new(100, 100, 800, 625), 14.0, |_, _, _| 0x80102030));
    let pic = vec![0xFF203040u32; 800 * 625];
    t("picture", &mut || c.picture(&pic, 800, Rect::new(0, 0, 800, 625), 100, 100, 14.0));
}
