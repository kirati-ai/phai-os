//! The boot page (boot.phf, designed in Phai Studio) as a file Phai's own kernel shows while it starts, before any program runs:
//! "PHAIBOOT", eight u32 (width, height, the bar's x, y, width, height, its colour, the log's lines at the end), then BGRX pixels.
//!
//!   cargo run -p phai-display --example boot_raw -- OUT.raw W H LINES
//!
//! The bar's place is found by drawing it empty and full: what differs is the bar, whatever the form says.
use phai_display::canvas::Canvas;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize| a.get(i).and_then(|v| v.parse::<usize>().ok()).filter(|n| (1..=8192).contains(n)).expect("OUT.raw W H LINES");
    let (w, h, lines) = (n(2), n(3), n(4));
    let ground = phai_display::boot_ground(w, h);
    let mut look = phai_display::look_with(1.0, ground.clone(), ground.clone());
    let mut page = |k: f32| {
        let mut c = Canvas::scaled(w, h, 1.0);
        c.copy_from(&ground);
        let mut l = phai_display::boot::screen(k, 0.0, "กำลังเปิดเครื่อง", "Phai Kernel", &[]);
        l.hidden.insert("percent".into());
        phai_display::boot::draw(&mut c, &mut look, &l);
        c.px
    };
    let (empty, full) = (page(0.0), page(1.0));
    let other: Vec<(usize, usize)> = (0..w * h).filter(|&i| (empty[i] ^ full[i]) & 0xFF_FFFF != 0).map(|i| (i % w, i / w)).collect();
    let (x0, x1) = (other.iter().map(|p| p.0).min().expect("a bar"), other.iter().map(|p| p.0).max().expect("a bar"));
    let (y0, y1) = (other.iter().map(|p| p.1).min().expect("a bar"), other.iter().map(|p| p.1).max().expect("a bar"));
    // inside its round ends and its shade
    let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
    let inset = (bh / 4).max(1);
    let (x, y, bw, bh) = (x0 + bh / 2, y0 + inset, bw.saturating_sub(bh / 2 * 2).max(1), bh.saturating_sub(inset * 2).max(1));
    let colour = full[(y + bh / 2) * w + x + bw / 2] & 0xFF_FFFF;
    let mut out = b"PHAIBOOT".to_vec();
    for v in [w, h, x, y, bw, bh, colour as usize, lines] {
        out.extend((v as u32).to_le_bytes());
    }
    out.extend(empty.iter().flat_map(|p| (p & 0xFF_FFFF).to_le_bytes()));
    std::fs::write(&a[1], out).expect("write");
    println!("{}: {w}x{h}, the bar {bw}x{bh} at {x},{y}, #{colour:06x}, {lines} lines", a[1]);
}
