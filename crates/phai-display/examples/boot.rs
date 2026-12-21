//! The boot screen as phai-splash draws it (design C, the owner's choice), as PNG pictures, on any
//! computer: the ground and look made the same way, at three moments of a boot.
//!
//!   cargo run --release -p phai-display --example boot -- OUT_DIR [W H] [scale=2] [en]
//!
//! `en`: in English, as phai-splash speaks on the installer's CD (no language chosen yet).
use phai_display::canvas::Canvas;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = a.get(1).cloned().unwrap_or(".".into());
    let w: usize = a.get(2).and_then(|v| v.parse().ok()).unwrap_or(1920);
    let h: usize = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(1080);
    let sc: f32 = a.iter().find_map(|v| v.strip_prefix("scale=").and_then(|n| n.parse().ok())).unwrap_or(1.0);
    let t = std::time::Instant::now();
    let ground = phai_display::boot_ground(w, h);
    let mut look = phai_display::look_with(sc, ground.clone(), ground.clone());
    eprintln!("ground and look ready in {} ms (what phai-splash waits before its first picture)", t.elapsed().as_millis());
    let mut c = Canvas::scaled(w, h, sc);
    let en = a.iter().any(|v| v == "en");
    phai_display::boot::speak(en);
    for k in [0.06f32, 0.42, 0.93] {
        let words = phai_init::splash_words_in(["devfs", "networking", "phai-display"][(k * 2.5) as usize % 3], en);
        let t = std::time::Instant::now();
        c.copy_from(&ground);
        phai_display::shell::boot_screen(&mut c, &mut look, k, 0.3, words, ["devfs", "networking", "phai-display"][(k * 2.5) as usize % 3], &if k > 0.4 { vec![phai_init::splash_fail_words("networking", en)] } else { vec![] });
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let rgba: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        let out = format!("{dir}/boot-{}.png", (k * 100.0) as i32);
        std::fs::write(&out, phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })).expect("write");
        eprintln!("{out}: a frame in {ms:.1} ms");
    }
    // the trouble page, as phai-splash shows it when the desktop does not come
    c.copy_from(&ground);
    phai_display::shell::boot_trouble(&mut c, &mut look, if en { "The desktop did not start" } else { "เข้าเดสก์ท็อปไม่สำเร็จ" }, &["networking".to_string(), "phai-display".to_string()], false);
    let rgba: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
    std::fs::write(format!("{dir}/boot-trouble.png"), phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })).expect("write");
    // the disk's lock (ข3), as `phai-splash --unlock` shows it: typing, then a wrong try, then waiting,
    // then a boot the TPM would not open
    let disk = phai_display::unlock::disk_line("phai-root", 20_000_000_000);
    for (name, u) in [
        ("typing", phai_display::unlock::Unlock { typed: 9, disk: disk.clone(), ..Default::default() }),
        ("wrong", phai_display::unlock::Unlock { wrong: true, thai: true, disk: disk.clone(), ..Default::default() }),
        ("wait", phai_display::unlock::Unlock { wrong: true, wait: 16, disk: disk.clone(), ..Default::default() }),
        // the TPM holds the key and did not give it (ข6): the boot changed
        ("changed", phai_display::unlock::Unlock { changed: true, disk: disk.clone(), ..Default::default() }),
    ] {
        c.copy_from(&ground);
        phai_display::unlock::draw(&mut c, &mut look, &u);
        let rgba: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        std::fs::write(format!("{dir}/unlock-{name}.png"), phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba })).expect("write");
    }
}
