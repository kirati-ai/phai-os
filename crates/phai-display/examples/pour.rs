//! The flow into the dock as a sheet of pictures, and how long each takes to draw:
//!   cargo run --release --example pour -- OUT.png W H WINDOW.png [EACH]
use phai_display::canvas::{Canvas, Rect};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h) = (a.get(2).and_then(|v| v.parse().ok()).unwrap_or(2560usize), a.get(3).and_then(|v| v.parse().ok()).unwrap_or(1440usize));
    let pic = phai_image::decode(&std::fs::read(&a[4]).expect("a picture of a window")).expect("a picture");
    let (pw, ph) = (pic.width, pic.height);
    let px: Vec<u32> = pic.rgba.chunks_exact(4).map(|p| 0xFF00_0000 | (p[0] as u32) << 16 | (p[1] as u32) << 8 | p[2] as u32).collect();
    let from = Rect::new((w as i32 - pw as i32) / 2, (h as i32 - ph as i32) / 3, pw as i32, ph as i32);
    let tile = Rect::new(w as i32 / 2 + 180, h as i32 - 66, 48, 48);
    let steps = 8;
    let (tw, th) = (w / 4, h / 4);
    let mut sheet = Canvas::new(tw * 4, th * 2);
    let mut worst = 0.0f64;
    for k in 0..steps {
        let mut c = Canvas::new(w, h);
        c.px.fill(0xFF12_3A2C);
        let t0 = std::time::Instant::now();
        c.genie(&px, pw, ph, from, tile, k as f32 / steps as f32);
        worst = worst.max(t0.elapsed().as_secs_f64() * 1000.0);
        for y in 0..th {
            for x in 0..tw {
                sheet.px[(k / 4 * th + y) * tw * 4 + k % 4 * tw + x] = c.px[y * 4 * w + x * 4];
            }
        }
        if let Some(d) = a.get(5) {
            std::fs::write(format!("{d}-{k}.png"), png(&c)).expect("written");
        }
    }
    println!("the longest step {worst:.1} ms");
    std::fs::write(&a[1], png(&sheet)).expect("written");
}

fn png(c: &Canvas) -> Vec<u8> {
    let rgba = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
    phai_image::png::encode(&phai_icon::draw::Image { width: c.w, height: c.h, rgba })
}
