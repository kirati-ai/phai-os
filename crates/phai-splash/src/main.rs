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
    let settings = phai_display::shell::Settings::parse(&std::fs::read_to_string("/etc/phai/desktop.conf").unwrap_or_default());
    let chosen = settings.scale;
    let pct = phai_display::shell::start_scale(phai_display::shell::live_cd(), chosen, w as u32, h as u32, 0);
    let sc = pct as f32 / 100.0;
    let ground = phai_display::boot_ground(w, h);
    let mut look = phai_display::look_with(sc, ground.clone(), ground.clone());
    let mut canvas = Canvas::scaled(w, h, sc);
    // in the language the person chose (the installer's page on the CD, or the machine's): phai-init's
    // words over the pipe are Thai, so in English its own are kept (the owner, 2026-12-21)
    let en = phai_splash::english_down(phai_display::shell::live_cd(), settings.language, std::fs::read_to_string(phai_init::INSTALLER_LANGUAGE).ok().as_deref());
    phai_display::boot::speak(en);
    let mut words = phai_init::down_words_in(kind, en).to_string();
    let mut step = String::new();
    let mut bar = Bar::default();
    let draw = |canvas: &mut Canvas, look: &mut phai_display::shell::Look, k: f32, t: f32, words: &str, step: &str| {
        canvas.clip = canvas.logical();
        canvas.copy_from(&ground);
        phai_display::shell::boot_screen(canvas, look, k, t, words, step, &[]);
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
                if !t.is_empty() && !en {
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
    use phai_splash::{failed_words, parse, trouble_title, words as said_in, Bar, Msg};
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--down") {
        return down(args.get(2).map(String::as_str).unwrap_or("poweroff"));
    }
    if args.get(1).map(String::as_str) == Some("--unlock") {
        // the disk's label and size, named for people by phai_display::unlock::disk_line
        let disk = match args.get(3).and_then(|b| b.parse::<u64>().ok()) {
            Some(bytes) if bytes > 0 => phai_display::unlock::disk_line(args.get(2).map(String::as_str).unwrap_or(""), bytes),
            _ => String::new(),
        };
        // `changed`: the TPM holds the key but did not give it (ข6), and the page says why
        return unlock(&disk, args.get(4).map(String::as_str) == Some("changed"));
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
    // the look for a screen: the same scale phai-display will use (chosen, else from the screen's size)
    let dress = |screen: &phai_drm::card::Screen| {
        let (w, h) = (screen.width, screen.height);
        let chosen = phai_display::shell::Settings::parse(&std::fs::read_to_string("/etc/phai/desktop.conf").unwrap_or_default()).scale;
        let pct = phai_display::shell::start_scale(phai_display::shell::live_cd(), chosen, w as u32, h as u32, screen.size_mm().map(|m| m.0).unwrap_or(0));
        let sc = pct as f32 / 100.0;
        let ground = phai_display::boot_ground(w, h);
        let look = phai_display::look_with(sc, ground.clone(), ground.clone());
        (pct, ground, look, Canvas::scaled(w, h, sc))
    };
    // `PID W H PERCENT`: phai-display prepares its look for this screen while the splash shows
    let tell = |screen: &phai_drm::card::Screen, pct| {
        let _ = std::fs::write(PID_FILE, format!("{} {} {} {pct}\n", std::process::id(), screen.width, screen.height));
    };
    let (pct, mut ground, mut look, mut canvas) = dress(&screen);
    let mut pct = pct;
    eprintln!("phai-splash: {}x{} at {pct} %, ready in {} ms", screen.width, screen.height, begun.elapsed().as_millis());
    tell(&screen, pct);
    // the firmware's screen goes when the real driver comes (simpledrm, then i915 at 4.5 s of the owner's
    // Dell, 2026-12-19): what was drawn after went nowhere, and the bar stood at 0 % to the boot's end
    let mut gone = false;

    // read and written, so it never reads as closed; never waiting
    let mut fifo = std::fs::OpenOptions::new().read(true).write(true).custom_flags(0o4000).open(phai_init::SPLASH_FIFO).ok();
    let mut bar = Bar::default();
    // the installer's CD in English while the drivers load (no language chosen yet: the owner,
    // 2026-12-21, "ตรงโหลด driver เอาเป็น ภาษาอังกฤษ"); an installed machine in its person's language
    let en = phai_splash::english(phai_display::shell::live_cd(), phai_display::shell::Settings::parse(&std::fs::read_to_string("/etc/phai/desktop.conf").unwrap_or_default()).language);
    // boot.phf's own words (its .en.phs) and the trouble page's
    phai_display::boot::speak(en);
    let mut words = phai_init::splash_words_in("", en).to_string();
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
                    if let Some(t) = said_in(&t, &s, en) {
                        words = t;
                    }
                    step = s;
                }
                Some(Msg::Step(k, t, s, to, secs)) => {
                    bar.run(k, to, secs);
                    if let Some(t) = said_in(&t, &s, en) {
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
                    failed.push(failed_words(&say, &s, en));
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
                trouble = Some(trouble_title(false, en));
            } else if done_at.is_none() && begun.elapsed() > Duration::from_secs(180) {
                trouble = Some(trouble_title(true, en));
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
            None => phai_display::shell::boot_screen(&mut canvas, &mut look, bar.shown, begun.elapsed().as_secs_f32(), &words, &step, &failed),
        }
        gone |= !show(&mut screen, &canvas);
        // the next card as soon as it is there (looked for at each picture, never waited for): the bar goes on
        // where it was
        if gone {
            if let Some(new) = phai_drm::card::cards().iter().find_map(|c| phai_drm::card::Screen::open(c).ok()) {
                let same = (new.width, new.height) == (screen.width, screen.height);
                screen = new;
                gone = false;
                if !same {
                    (pct, ground, look, canvas) = dress(&screen);
                }
                eprintln!("phai-splash: the screen changed cards: {}x{} at {pct} %, after {:.2} s", screen.width, screen.height, begun.elapsed().as_secs_f32());
                tell(&screen, pct);
                if !quit {
                    continue;
                }
            }
        }
        if quit {
            // the desktop is ready: the bar runs to its end first (FILL_SECS), seen to get there
            let mut full = trouble.is_some();
            while !full {
                let dt = last.elapsed().as_secs_f32().min(0.2);
                last = Instant::now();
                full = bar.fill(dt);
                canvas.clip = canvas.logical();
                canvas.copy_from(&ground);
                phai_display::shell::boot_screen(&mut canvas, &mut look, bar.shown, begun.elapsed().as_secs_f32(), &words, &step, &failed);
                show(&mut screen, &canvas);
                std::thread::sleep(Duration::from_millis(33).saturating_sub(last.elapsed()));
            }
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

/// `phai-splash --unlock LABEL BYTES [changed]`: the disk's lock at boot (docs/disk-encryption.md ข3), started by
/// Phai's initramfs with pipes for stdin and stdout. It draws unlock.phf (phai_display::unlock) on
/// the firmware's screen (simpledrm: no graphics driver is in the initramfs) and reads the
/// keyboards itself (US, Grave for Kedmanee, as the login does). Enter sends the typed password
/// as one line on stdout; the initramfs answers on stdin (`phai_splash::answer`): `ok` ends the
/// page, `wrong`, or `wait N` after several wrong tries. Ends with 1 at once when there is no
/// screen, so the initramfs asks on the text console instead.
///
/// The password is kept in one buffer reserved up front (no copy left behind by its growing),
/// wiped when sent and when the page ends; the form is given only its dots.
#[cfg(target_os = "linux")]
fn unlock(disk: &str, changed: bool) -> Result<(), String> {
    use phai_display::canvas::Canvas;
    use phai_display::unlock::Unlock;
    use phai_input::{Keyboard, Press};
    use phai_splash::{answer, Answer};
    use std::io::{BufRead, Write};
    use std::time::{Duration, Instant};

    const MAX: usize = 1024;
    let begun = Instant::now();
    let card = phai_drm::card::find(Duration::from_secs(2)).ok_or("no screen (no /dev/dri/card*)")?;
    let mut screen = phai_drm::card::Screen::open(&card).map_err(|e| format!("{card}: {e}"))?;
    let (w, h) = (screen.width, screen.height);
    let chosen = phai_display::shell::Settings::parse(&std::fs::read_to_string("/etc/phai/desktop.conf").unwrap_or_default()).scale;
    let pct = phai_display::shell::start_scale(false, chosen, w as u32, h as u32, screen.size_mm().map(|m| m.0).unwrap_or(0));
    let sc = pct as f32 / 100.0;
    let ground = phai_display::boot_ground(w, h);
    let mut look = phai_display::look_with(sc, ground.clone(), ground.clone());
    let mut canvas = Canvas::scaled(w, h, sc);
    eprintln!("phai-splash --unlock: {w}x{h} at {pct} %, ready in {} ms", begun.elapsed().as_millis());

    // the initramfs's answers, read on a thread of their own (stdin blocks)
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(answer(&line)).is_err() {
                break;
            }
        }
    });

    let mut typed = String::with_capacity(MAX * 4);
    let wipe = |t: &mut String| {
        let mut b = std::mem::take(t).into_bytes();
        b.fill(0);
        std::hint::black_box(&b);
        drop(b);
        *t = String::with_capacity(MAX * 4);
    };
    let mut u = Unlock { disk: disk.to_string(), changed, ..Default::default() };
    let mut kb = Keyboard::default();
    let mut keys: Vec<phai_input::evdev::Device> = Vec::new();
    let mut known: Vec<String> = Vec::new();
    let mut scanned = Instant::now() - Duration::from_secs(10);
    let mut wait_until: Option<Instant> = None;
    let mut drawn: Option<Unlock> = None;
    let mut out = std::io::stdout();
    let mut gone: Option<String> = None;
    let result = loop {
        // keyboards come as their drivers find them (USB a moment later): looked for each second
        if scanned.elapsed() >= Duration::from_secs(1) {
            scanned = Instant::now();
            for p in phai_input::evdev::list() {
                if !known.contains(&p) {
                    if let Ok(d) = phai_input::evdev::Device::open(&p) {
                        keys.push(d);
                    }
                    known.push(p);
                }
            }
        }
        let mut end = false;
        loop {
            match rx.try_recv() {
                Ok(Some(Answer::Open)) => end = true,
                Ok(Some(Answer::Prepare)) => {
                    u.prepare = true;
                    u.busy = true;
                }
                Ok(Some(Answer::Wrong)) => {
                    u.busy = false;
                    u.wrong = true;
                }
                Ok(Some(Answer::Wait(n))) => {
                    u.busy = false;
                    u.wrong = true;
                    wait_until = Some(Instant::now() + Duration::from_secs(n as u64));
                }
                Ok(None) => {}
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                // the initramfs closed its end (it asks on the console now, or the disk is open)
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    end = true;
                    break;
                }
            }
        }
        if end {
            break Ok(());
        }
        u.wait = wait_until.map(|t| t.saturating_duration_since(Instant::now()).as_secs_f32().ceil() as u32).unwrap_or(0);
        if u.wait == 0 {
            wait_until = None;
        }
        for d in keys.iter_mut() {
            for e in d.events().unwrap_or_default() {
                if e.kind != phai_input::evdev::EV_KEY || e.value == 2 && !matches!(e.code, phai_input::KEY_BACKSPACE) {
                    continue;
                }
                match kb.key(e.code, e.value != 0) {
                    Some(Press::Char(c)) if !u.busy && typed.chars().count() < MAX && typed.len() + 4 <= typed.capacity() => {
                        typed.push(c);
                        u.wrong = u.wait > 0 && u.wrong;
                    }
                    Some(Press::Switch(g)) => u.thai = g == 1,
                    Some(Press::Key(phai_input::KEY_BACKSPACE)) if !u.busy => {
                        typed.pop();
                    }
                    Some(Press::Key(phai_input::KEY_ESC)) if !u.busy => wipe(&mut typed),
                    Some(Press::Key(phai_input::KEY_ENTER | phai_input::KEY_KPENTER)) if !u.busy && u.wait == 0 && !typed.is_empty() => {
                        let mut line = typed.clone().into_bytes();
                        line.push(b'\n');
                        let sent = out.write_all(&line).and_then(|_| out.flush());
                        line.fill(0);
                        std::hint::black_box(&line);
                        wipe(&mut typed);
                        if let Err(e) = sent {
                            gone = Some(e.to_string());
                        }
                        u.busy = true;
                        u.wrong = false;
                    }
                    _ => {}
                }
            }
        }
        if let Some(e) = gone.take() {
            break Err(format!("the initramfs no longer listens: {e}"));
        }
        u.typed = typed.chars().count();
        // drawn when something changed: the check's Argon2 takes every core, so no frames are
        // spent on a still page
        if drawn.as_ref() != Some(&u) {
            canvas.clip = canvas.logical();
            canvas.copy_from(&ground);
            phai_display::unlock::draw(&mut canvas, &mut look, &u);
            show(&mut screen, &canvas);
            drawn = Some(u.clone());
        }
        std::thread::sleep(Duration::from_millis(if u.busy { 100 } else { 20 }));
    };
    wipe(&mut typed);
    eprintln!("phai-splash --unlock: ended after {:.1} s", begun.elapsed().as_secs_f32());
    result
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
/// False when the card is gone (ENODEV: its driver left it), so another is to be opened.
fn show(screen: &mut phai_drm::card::Screen, canvas: &phai_display::canvas::Canvas) -> bool {
    let (cw, pitch) = (canvas.w, screen.pitch);
    let fb = screen.pixels_mut();
    for y in 0..canvas.h {
        let src = &canvas.px[y * cw..(y + 1) * cw];
        let at = y * pitch;
        for (d, s) in fb[at..at + cw * 4].chunks_exact_mut(4).zip(src) {
            d.copy_from_slice(&s.to_le_bytes());
        }
    }
    screen.flush_rect(0, 0, canvas.w as u16, canvas.h as u16).err().and_then(|e| e.raw_os_error()) != Some(19)
}
