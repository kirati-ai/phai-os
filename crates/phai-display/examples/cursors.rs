//! Phai's cursors on one sheet (to look at them): each at 24 and 48 px, on the bamboo wallpaper and
//! on white, its hotspot marked by a red dot.
//!   cargo run -p phai-display --example cursors -- OUT.png
use phai_display::canvas::{over, Canvas, Rect};
fn main() {
    let out = std::env::args().nth(1).unwrap_or("cursors.png".into());
    let set24 = phai_display::cursor::all(24);
    let set48 = phai_display::cursor::all(48);
    let (cols, cell) = (9usize, 120usize);
    let rows = set24.len().div_ceil(cols);
    let (w, h) = (cols * cell, rows * cell * 2);
    let (wall, _) = phai_display::wallpaper(w, h);
    let mut c = Canvas::new(w, h);
    c.px.copy_from_slice(&wall);
    // the lower half white
    c.fill(Rect::new(0, (rows * cell) as i32, w as i32, (rows * cell) as i32), 0xFFF4F6F5);
    for half in 0..2 {
        for (i, ((name, f24), (_, f48))) in set24.iter().zip(&set48).enumerate() {
            let (x0, y0) = ((i % cols * cell) as i32, ((i / cols + half * rows) * cell) as i32);
            for (cur, x) in [(&f24[0], x0 + 14), (&f48[0], x0 + 52)] {
                for y in 0..cur.h {
                    for xx in 0..cur.w {
                        let j = (y0 + 30 + y as i32) as usize * w + (x + xx as i32) as usize;
                        c.px[j] = over(c.px[j], cur.px[y * cur.w + xx]);
                    }
                }
                let j = (y0 + 30 + cur.hot.1) as usize * w + (x + cur.hot.0) as usize;
                c.px[j] = 0xFFFF0000;
            }
            let _ = name;
        }
    }
    let rgba: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
    std::fs::write(&out, phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })).unwrap();
    for (i, (n, _)) in set24.iter().enumerate() {
        eprint!("{n}{}", if i % cols == cols - 1 { "\n" } else { " | " });
    }
    eprintln!();
}
