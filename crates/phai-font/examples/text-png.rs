//! Draws Thai text to a PNG with phai-font (black on white), to compare with other programs.
//!
//!   text-png FONT.ttf SIZE "ข้อความ" OUT.png

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.len() < 5 {
        eprintln!("text-png FONT.ttf SIZE TEXT OUT.png");
        std::process::exit(2);
    }
    let font = phai_font::Font::parse(std::fs::read(&a[1]).expect("font")).expect("a font");
    let px: f32 = a[2].parse().expect("size");
    let fonts = [&font];
    let (_, w) = phai_font::shape::layout(&fonts, &a[3], px);
    let (iw, ih) = (w.ceil() as usize + 2 * px as usize, (px * 2.0) as usize);
    let mut rgba = vec![255u8; iw * ih * 4];
    let mut cache = phai_font::shape::Cache::default();
    let base = (px * 1.3) as i32;
    phai_font::shape::draw(&fonts, &mut cache, &a[3], px, px as i32, base, |x, y, c| {
        if x >= 0 && y >= 0 && (x as usize) < iw && (y as usize) < ih {
            let i = (y as usize * iw + x as usize) * 4;
            for k in 0..3 {
                rgba[i + k] = rgba[i + k].saturating_sub(c);
            }
        }
    });
    let png = phai_image::png::encode(&phai_icon::draw::Image { width: iw, height: ih, rgba });
    std::fs::write(&a[4], png).expect("write");
}
