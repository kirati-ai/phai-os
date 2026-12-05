//! `phai-splash`: Phai Desktop's boot screen (design C, the owner's choice on 2026-12-05: "สกรีน
//! สีเขียวๆ แล้วมี progress bar ว่าโหลดได้กี่ %", "ด้านล่างก็มีสถานะ บอกว่ากำลังทำอะไรอยู่").
//!
//! Started by phai-init once a graphics card is there (never drawn by PID 1 itself). It draws the
//! bamboo grove frosted and dark, Phai's mark, the liquid bar with its percent and the Thai status
//! (`shell::boot_screen`), at the screen's own pixels and scale, and reads phai-init's lines from
//! `phai_init::SPLASH_FIFO`: `PERMILLE<TAB>WORDS`, `done`, `quit`. phai-display says `quit` when it
//! takes the screen; without it the splash ends by itself 20 s after `done`, and 3 minutes after it
//! began in any case, so a boot that never brings the desktop is never hidden behind it.

#[cfg(target_os = "linux")]
fn main() {
    if let Err(e) = run() {
        eprintln!("phai-splash: {e}");
        std::process::exit(1);
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("phai-splash runs on Linux (see phai-display's --example boot for its picture)");
}

#[cfg(target_os = "linux")]
use phai_init::SPLASH_PID as PID_FILE;

#[cfg(target_os = "linux")]
fn run() -> Result<(), String> {
    use phai_display::canvas::Canvas;
    use phai_splash::{parse, Bar, Msg};
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    let begun = Instant::now();
    // the card's node may come a moment after its driver
    let mut screen = None;
    while screen.is_none() && begun.elapsed() < Duration::from_secs(5) {
        match phai_drm::card::Screen::open("/dev/dri/card0") {
            Ok(s) => screen = Some(s),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let mut screen = screen.ok_or("no screen at /dev/dri/card0")?;
    let (w, h) = (screen.width, screen.height);
    // the same scale phai-display will use: chosen, else from the screen's size
    let chosen = phai_display::shell::Settings::parse(&std::fs::read_to_string("/etc/phai/desktop.conf").unwrap_or_default()).scale;
    let pct = phai_display::shell::start_scale(phai_display::shell::live_cd(), chosen, w as u32, h as u32, screen.size_mm().map(|m| m.0).unwrap_or(0));
    let sc = pct as f32 / 100.0;
    let ground = phai_display::boot_ground(w, h);
    let mut look = phai_display::look_with(sc, ground.clone(), ground.clone());
    let mut canvas = Canvas::scaled(w, h, sc);
    eprintln!("phai-splash: {w}x{h} at {pct} %, ready in {} ms", begun.elapsed().as_millis());
    // `PID W H PERCENT`: phai-display prepares its look for this screen while the splash shows
    let _ = std::fs::write(PID_FILE, format!("{} {w} {h} {pct}\n", std::process::id()));

    // read and written, so it never reads as closed; never waiting
    let mut fifo = std::fs::OpenOptions::new().read(true).write(true).custom_flags(0o4000).open(phai_init::SPLASH_FIFO).ok();
    let mut bar = Bar::default();
    let mut words = String::from("กำลังเริ่มระบบ");
    let mut step = String::new();
    let mut done_at: Option<Instant> = None;
    let mut pending = String::new();
    let mut last = Instant::now();
    loop {
        let mut quit = false;
        if let Some(f) = fifo.as_mut() {
            let mut buf = [0u8; 4096];
            while let Ok(n) = f.read(&mut buf) {
                if n == 0 {
                    break;
                }
                pending.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
        }
        while let Some(i) = pending.find('\n') {
            let line: String = pending.drain(..=i).collect();
            match parse(&line) {
                Some(Msg::Progress(k, t, s)) => {
                    bar.aim(k);
                    if !t.is_empty() {
                        words = t;
                    }
                    step = s;
                }
                Some(Msg::Done) => {
                    bar.aim(1.0);
                    done_at.get_or_insert_with(Instant::now);
                }
                Some(Msg::Quit) => quit = true,
                None => {}
            }
        }
        let dt = last.elapsed().as_secs_f32().min(0.2);
        last = Instant::now();
        bar.step(dt);
        canvas.clip = canvas.logical();
        canvas.copy_from(&ground);
        phai_display::shell::boot_screen(&mut canvas, &mut look, bar.shown, begun.elapsed().as_secs_f32(), &words, &step, 128, true);
        show(&mut screen, &canvas);
        if quit || done_at.is_some_and(|t| t.elapsed() > Duration::from_secs(20)) || begun.elapsed() > Duration::from_secs(180) {
            break;
        }
        std::thread::sleep(Duration::from_millis(33).saturating_sub(last.elapsed()));
    }
    // the screen given to phai-display with the boot screen still on it: it becomes the master
    // and sets its own picture; the card is held open a moment longer, or the kernel would put
    // its text console (tty1's login prompt) back between the two (seen in QEMU)
    if let Err(e) = screen.drop_master() {
        eprintln!("phai-splash: drop master: {e}");
    }
    let _ = std::fs::remove_file(PID_FILE);
    std::thread::sleep(Duration::from_secs(3));
    eprintln!("phai-splash: ended after {:.1} s", begun.elapsed().as_secs_f32());
    Ok(())
}

/// The canvas to the screen, every row.
#[cfg(target_os = "linux")]
fn show(screen: &mut phai_drm::card::Screen, canvas: &phai_display::canvas::Canvas) {
    let (cw, pitch) = (canvas.w, screen.pitch);
    let fb = screen.pixels_mut();
    for y in 0..canvas.h {
        let src = &canvas.px[y * cw..(y + 1) * cw];
        let at = y * pitch;
        for (d, s) in fb[at..at + cw * 4].chunks_exact_mut(4).zip(src) {
            d.copy_from_slice(&s.to_le_bytes());
        }
    }
    let _ = screen.flush_rect(0, 0, canvas.w as u16, canvas.h as u16);
}
