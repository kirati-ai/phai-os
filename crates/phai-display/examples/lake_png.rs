//! The lake as pictures to look at: `cargo run --release --example lake_png -- W H OUTDIR` (the twelve
//! themes small, the night at the size given at 0 and 3 seconds) and how long each takes.
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (w, h): (usize, usize) = (a[1].parse().expect("W"), a[2].parse().expect("H"));
    let save = |name: &str, px: &[u32], w: usize, h: usize| {
        let rgba: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        std::fs::write(format!("{}/{name}.png", a[3]), phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })).expect("written");
    };
    let t = std::time::Instant::now();
    let l = phai_display::lake::Lake::new_tinted(w, h, phai_surface::look::Tint::NONE);
    let made = t.elapsed();
    let t = std::time::Instant::now();
    let px = l.still();
    eprintln!("{w}x{h}: made in {} ms, a frame in {} ms", made.as_millis(), t.elapsed().as_millis());
    save("night", &px, w, h);
    save("night-3s", &l.frame(3.0), w, h);
    for p in phai_surface::look::PRESETS.iter() {
        let look = phai_surface::look::Look::of(p);
        let pal = look.palette(if p.light { 12 } else { 0 }, None);
        save(&format!("t-{}", p.id), &phai_display::lake::Lake::new_tinted(480, 300, pal.tint()).still(), 480, 300);
    }
}
