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

/// `phai-splash --down poweroff|reboot|halt`: the shutdown screen (the owner, 2026-12-08:
/// "ฉันไม่ชอบหน้าดำๆ"), the boot screen's look with what is being stopped. Started by phai-init
/// before the services stop: its picture made first (`SPLASH_READY`), then the screen taken as
/// soon as phai-display lets it go (`SPLASH_SHOWN`), then shown until the machine is off.
#[cfg(target_os = "linux")]
fn down(kind: &str) -> Result<(), String> {
    use phai_display::canvas::Canvas;
    use phai_splash::{parse, Bar, Msg};
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};
    extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
    }
    // SAFETY: signal(2), SIGTERM ignored (SIG_IGN): killprocs spares this one, and a stray TERM
    // must not bring the text console back before the machine is off
    unsafe { signal(15, 1) };

    let begun = Instant::now();
    let card = phai_drm::card::find(Duration::ZERO).ok_or("no screen (no /dev/dri/card*)")?;
    let (w, h) = phai_drm::card::open_size(&card).map_err(|e| format!("{card}: {e}"))?;
    let chosen = phai_display::shell::Settings::parse(&std::fs::read_to_string("/etc/phai/desktop.conf").unwrap_or_default()).scale;
    let pct = phai_display::shell::start_scale(phai_display::shell::live_cd(), chosen, w as u32, h as u32, 0);
    let sc = pct as f32 / 100.0;
    let ground = phai_display::boot_ground(w, h);
    let mut look = phai_display::look_with(sc, ground.clone(), ground.clone());
    let mut canvas = Canvas::scaled(w, h, sc);
    let mut words = phai_init::down_words(kind).to_string();
    let mut step = String::new();
    let mut bar = Bar::default();
    let draw = |canvas: &mut Canvas, look: &mut phai_display::shell::Look, k: f32, t: f32, words: &str, step: &str| {
        canvas.clip = canvas.logical();
        canvas.copy_from(&ground);
        phai_display::shell::boot_screen(canvas, look, k, t, words, step, &[], 128, true);
    };
    draw(&mut canvas, &mut look, 0.0, 0.0, &words, &step);
    let _ = std::fs::write(phai_init::SPLASH_READY, "");
    eprintln!("phai-splash --down {kind}: {w}x{h} at {pct} %, ready in {} ms", begun.elapsed().as_millis());
    // the screen as soon as phai-display lets it go, with this picture already in it (no black)
    let first = canvas.px.clone();
    let mut screen = loop {
        match phai_drm::card::Screen::open_with(&card, Some(&first)) {
            Ok(s) => break s,
            Err(_) if begun.elapsed() < Duration::from_secs(15) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(format!("{card}: the screen was not given in 15 s: {e}")),
        }
    };
    let _ = std::fs::write(phai_init::SPLASH_SHOWN, "");
    eprintln!("phai-splash --down: the screen taken after {} ms", begun.elapsed().as_millis());
    let mut fifo = std::fs::OpenOptions::new().read(true).write(true).custom_flags(0o4000).open(phai_init::SPLASH_FIFO).ok();
    let mut pending = String::new();
    let mut last = Instant::now();
    // until the machine is off (reboot(2) ends everything)
    loop {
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
            if let Some(Msg::Progress(k, t, s)) = parse(&line) {
                bar.aim(k);
                if !t.is_empty() {
                    words = t;
                }
                step = s;
            }
        }
        let dt = last.elapsed().as_secs_f32().min(0.2);
        last = Instant::now();
        bar.step(dt);
        draw(&mut canvas, &mut look, bar.shown, begun.elapsed().as_secs_f32(), &words, &step);
        show(&mut screen, &canvas);
        std::thread::sleep(Duration::from_millis(33).saturating_sub(last.elapsed()));
    }
}

#[cfg(target_os = "linux")]
fn run() -> Result<(), String> {
    use phai_display::canvas::Canvas;
    use phai_splash::{parse, Bar, Msg};
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--down") {
        return down(args.get(2).map(String::as_str).unwrap_or("poweroff"));
    }
    let begun = Instant::now();
    // the card's node may come a moment after its driver
    // a real driver's card, the firmware's (UEFI) after 1 s without one: the boot screen shows
    // early; if the real driver comes later its card replaces the firmware's and this ends
    let mut screen = None;
    while screen.is_none() && begun.elapsed() < Duration::from_secs(6) {
        match phai_drm::card::find(Duration::from_secs(1)).map(|c| phai_drm::card::Screen::open(&c)) {
            Some(Ok(s)) => screen = Some(s),
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let mut screen = screen.ok_or("no screen (no /dev/dri/card*)")?;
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
    // what did not start (amber under the status), and the trouble page when the desktop does
    // not come (the owner: "ถ้าโหลดไม่ผ่าน แล้วทำยังไง?")
    let mut failed: Vec<String> = Vec::new();
    let mut failed_steps: Vec<String> = Vec::new();
    let mut trouble: Option<&str> = None;
    let mut keys: Vec<phai_input::evdev::Device> = Vec::new();
    let (mut ctrl, mut alt) = (false, false);
    let live = phai_display::shell::live_cd();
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
                Some(Msg::Failed(say, s)) => {
                    failed.push(say);
                    failed_steps.push(s);
                }
                None => {}
            }
        }
        let dt = last.elapsed().as_secs_f32().min(0.2);
        last = Instant::now();
        bar.step(dt);
        // the desktop did not come: 20 s after the boot's end, or 3 minutes in all
        if trouble.is_none() && !quit {
            if done_at.is_some_and(|t| t.elapsed() > Duration::from_secs(20)) {
                trouble = Some("เข้าเดสก์ท็อปไม่สำเร็จ");
            } else if done_at.is_none() && begun.elapsed() > Duration::from_secs(180) {
                trouble = Some("เริ่มระบบนานผิดปกติ");
            }
            if trouble.is_some() {
                eprintln!("phai-splash: {} (failed: {failed_steps:?}); the trouble page", trouble.unwrap_or(""));
                // the keyboards, for its keys (closed again before phai-display may need them)
                keys = phai_input::evdev::list().iter().filter_map(|p| phai_input::evdev::Device::open(p).ok()).collect();
            }
        }
        canvas.clip = canvas.logical();
        canvas.copy_from(&ground);
        match trouble {
            Some(title) => phai_display::shell::boot_trouble(&mut canvas, &mut look, title, &failed_steps, live),
            None => phai_display::shell::boot_screen(&mut canvas, &mut look, bar.shown, begun.elapsed().as_secs_f32(), &words, &step, &failed, 128, true),
        }
        show(&mut screen, &canvas);
        if quit {
            break;
        }
        // the trouble page's keys: Enter, R, Ctrl+Alt+F2
        let mut pressed = Vec::new();
        for d in keys.iter_mut() {
            for e in d.events().unwrap_or_default() {
                if e.kind == phai_input::evdev::EV_KEY {
                    match e.code {
                        phai_input::KEY_LEFTCTRL | phai_input::KEY_RIGHTCTRL => ctrl = e.value != 0,
                        phai_input::KEY_LEFTALT | phai_input::KEY_RIGHTALT => alt = e.value != 0,
                        c if e.value == 1 => pressed.push(c),
                        _ => {}
                    }
                }
            }
        }
        for code in pressed {
            match code {
                phai_input::KEY_ENTER => {
                    // the desktop started again; the keyboards let go for it
                    eprintln!("phai-splash: Enter: phai-display started again");
                    keys.clear();
                    let _ = std::process::Command::new("/usr/local/bin/phai-init").args(["restart", "phai-display"]).status();
                    trouble = None;
                    done_at = Some(Instant::now());
                }
                KEY_R => {
                    eprintln!("phai-splash: R: restarting into recovery");
                    if !live {
                        recovery_next();
                    }
                    let _ = std::process::Command::new("reboot").status();
                }
                KEY_F2 if ctrl && alt => {
                    // the text console: the screen given back, tty2 shown
                    eprintln!("phai-splash: Ctrl+Alt+F2: the system's text");
                    keys.clear();
                    let _ = std::fs::remove_file(PID_FILE);
                    let _ = std::process::Command::new("chvt").arg("2").status();
                    return Ok(());
                }
                _ => {}
            }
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

/// The R and F2 keys (Linux input-event-codes.h).
#[cfg(target_os = "linux")]
const KEY_R: u16 = 19;
#[cfg(target_os = "linux")]
const KEY_F2: u16 = 60;

/// The recovery entry started at the next boot, once: through the firmware (UEFI's BootNext) or
/// syslinux's (extlinux --once). False when neither could be set.
#[cfg(target_os = "linux")]
fn recovery_next() -> bool {
    use std::process::Command;
    if std::path::Path::new("/sys/firmware/efi").exists() {
        let list = Command::new("efibootmgr").output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        if let Some(n) = phai_splash::recovery_entry(&list) {
            return Command::new("efibootmgr").args(["-n", &n]).status().is_ok_and(|s| s.success());
        }
        false
    } else {
        // the installed disk's syslinux: its recovery entry is labelled phai (install::extlinux_conf)
        Command::new("extlinux").args(["--once=phai", "/boot"]).status().is_ok_and(|s| s.success())
    }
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
