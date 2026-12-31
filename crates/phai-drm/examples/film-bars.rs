//! Eight bars moving over the screen by the card's own plane, with no display server running: how long each picture takes to hand over.
//! `film-bars [WIDTH HEIGHT [SECONDS]]`; the bars are those of a test picture, white to black, so an eye can tell their colours.
#[cfg(target_os = "linux")]
fn main() -> std::io::Result<()> {
    use phai_drm::plane::Film;
    use std::time::Instant;
    let n: Vec<u32> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let (w, h, secs) = (n.first().copied().unwrap_or(1280) & !1, n.get(1).copied().unwrap_or(720) & !1, n.get(2).copied().unwrap_or(5));
    let screen = phai_drm::card::Screen::open("/dev/dri/card0")?;
    let mut plane = screen.film().ok_or_else(|| std::io::Error::other("the card has no plane for a film"))?;
    let (sw, sh) = (screen.mode.hdisplay as i32, screen.mode.vdisplay as i32);
    // BT.709, the narrow range: white, yellow, cyan, green, magenta, red, blue, black.
    const BARS: [[u8; 3]; 8] = [[235, 128, 128], [219, 16, 138], [188, 154, 16], [173, 42, 26], [78, 214, 230], [63, 102, 240], [32, 240, 118], [16, 128, 128]];
    let (wu, hu) = (w as usize, h as usize);
    let (mut light, mut colours) = (vec![0u8; wu * hu], vec![0u8; wu * hu / 2]);
    let (mut took, began) = (Vec::new(), Instant::now());
    let mut k = 0usize;
    while began.elapsed().as_secs() < u64::from(secs) {
        for x in 0..wu {
            let b = BARS[(x + k * 4) % wu * 8 / wu];
            (light[x], colours[x]) = (b[0], if x % 2 == 0 { b[1] } else { b[2] });
        }
        let (first, rest) = light.split_at_mut(wu);
        rest.chunks_mut(wu).for_each(|r| r.copy_from_slice(first));
        let (first, rest) = colours.split_at_mut(wu);
        rest.chunks_mut(wu).for_each(|r| r.copy_from_slice(first));
        let t = Instant::now();
        plane.show(&Film { width: w, height: h, hd: true, light: (wu, &light), colours: (wu, &colours) }, (0, 0, sw, sh))?;
        took.push(t.elapsed().as_micros());
        k += 1;
    }
    let all = began.elapsed().as_secs_f64();
    plane.off();
    took.sort_unstable();
    println!("{w}x{h} on {sw}x{sh}: {} pictures in {all:.2} s, {:.1} a second; handing one over: middle {} us, longest {} us", took.len(), took.len() as f64 / all, took[took.len() / 2], took[took.len() - 1]);
    Ok(())
}
#[cfg(not(target_os = "linux"))]
fn main() {}
