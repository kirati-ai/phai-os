//! A draft for the owner, not a program (2026-12-10): the login curtain over the grove in the wind.
//! The curtain (only the time and the date) for a while, then a key: the login card comes up, the
//! grove keeps swaying behind it. Frames as PNG into OUTDIR, for a moving picture.
//!
//!   cargo run --release -p phai-display --example curtain_draft -- OUTDIR [W H SCALE SECONDS FPS KEY_AT]

use phai_display::canvas::Canvas;
use phai_display::shell::{draw, Login, Scene};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(a.get(1).cloned().unwrap_or("curtain".into()));
    let num = |i: usize, d: f32| a.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(d);
    let (w, h, sc) = (num(2, 1280.0) as usize, num(3, 800.0) as usize, num(4, 1.0));
    let (seconds, fps, key_at) = (num(5, 10.0), num(6, 20.0), num(7, 4.0));
    std::fs::create_dir_all(&out).expect("the folder");
    let mut look = phai_display::look_scaled(w, h, sc);
    let mut c = Canvas::scaled(w, h, sc);
    let when = phai_display::shell::when(1_796_900_400);
    let mut login = Login { who: "รุ่ง กิตติคุณ".into(), ..Default::default() };
    // the wind's clock starts where a gust comes in the middle of the draft
    let start = 4.5f32;
    let frames = (seconds * fps).round() as usize;
    let tg = std::time::Instant::now();
    let mut grove = phai_display::bamboo::Grove::new(w, h, 0x5EED_0B5);
    eprintln!("the grove's parts: {:.0} ms", tg.elapsed().as_secs_f64() * 1000.0);
    // with the feature gpu, the graphics card lays it (PHAI_GPU=off: the CPU)
    #[cfg(feature = "gpu")]
    let mut card = grove.on_card();
    #[cfg(feature = "gpu")]
    eprintln!("drawn by {}", if card.is_some() { "the graphics card" } else { "the CPU" });
    for f in 0..frames {
        let t = f as f32 / fps;
        let t0 = std::time::Instant::now();
        let wind = phai_display::bamboo::Wind { t: start + t, strength: 1.0, seed: 0x0B5 };
        #[cfg(feature = "gpu")]
        let wall = card.as_mut().and_then(|c| grove.frame_on(c, wind)).unwrap_or_else(|| grove.frame(wind));
        #[cfg(not(feature = "gpu"))]
        let wall = grove.frame(wind);
        let tw = t0.elapsed().as_secs_f64() * 1000.0;
        let frosted = phai_display::bamboo::frost(&wall, w, h);
        let tf = t0.elapsed().as_secs_f64() * 1000.0 - tw;
        let grove_px = wall;
        look.wallpaper = std::sync::Arc::new(grove_px);
        look.frosted = std::sync::Arc::new(frosted);
        // the curtain until the key; then the card, faded in over a third of a second
        let lift = ((t - key_at) / 0.35).clamp(0.0, 1.0);
        let mut frame = |curtain: bool, c: &mut Canvas| {
            login.curtain = curtain;
            login.password = if t > key_at + 0.6 { "•".repeat(((t - key_at - 0.6) * 3.0).min(6.0) as usize) } else { String::new() };
            let scene = Scene {
        full_screen: false,
                cursor: None,
                windows: vec![],
                tasks: vec![],
                dock_held: None,
                app: "",
                live: false,
                icon_px: phai_display::shell::ICON_DEFAULT,
                springs: None,
                programs: None,
                ctx: None,
                person: "",
                thai: true,
                caps: false,
                when,
                pointer: (-100, -100),
                hover: None,
                volume: None,
                battery: None,
                drives: 0,
                login: Some(&login),
                notice: None,
                update: None,
                power_ask: None,
                secure: None,
                toast: None,
                ghosts: vec![],
                quick: None,
                switcher: None,
                snap_target: None,
                snap_menu: None,
                phai_menu: None,
            };
            draw(c, &mut look, &scene);
            c.px.clone()
        };
        let px = if lift <= 0.0 {
            frame(true, &mut c)
        } else if lift >= 1.0 {
            frame(false, &mut c)
        } else {
            let under = frame(true, &mut c);
            let over = frame(false, &mut c);
            under.iter().zip(&over).map(|(&u, &o)| {
                let m = |sh: u32| ((((u >> sh) & 0xFF) as f32 * (1.0 - lift) + ((o >> sh) & 0xFF) as f32 * lift) as u32) << sh;
                m(16) | m(8) | m(0)
            }).collect()
        };
        let rgba: Vec<u8> = px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        std::fs::write(out.join(format!("{f:04}.png")), phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })).expect("write");
        if f % 20 == 0 {
            eprintln!("frame {f}/{frames}: {:.0} ms (grove {tw:.0}, frost {tf:.0})", t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
}
