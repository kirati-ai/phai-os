//! `x-try`: a small X11 program for trying Phai's XWayland on a machine with no X programs (the
//! CD has none): it connects to `$DISPLAY`, opens a green window titled in Thai, and after a
//! second a menu-like override-redirect window (orange) over it, then prints what X tells it of
//! its window (moves and sizes phai-display gives) for N seconds (`x-try [SECONDS]`, 20 by default).
//! Its last line says `x-try: done`, or why it could not.
//!
//! The clipboard between X and Wayland programs (phai-x11's Clip on this side too, Xwayland and
//! phai-display's bridge in the middle):
//!   x-try copy TEXT [SECONDS]  owns CLIPBOARD with TEXT and answers who pastes it (30 s by default)
//!   x-try paste [SECONDS]      prints what is on CLIPBOARD as `x-try: pasted "..."` (5 s to wait)

#[cfg(not(unix))]
fn main() {
    eprintln!("x-try runs on Linux");
}

#[cfg(unix)]
fn main() {
    use phai_x11::proto::{cw, mask};
    use phai_x11::{Conn, Event, Reply, XEvent};
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};

    let args: Vec<String> = std::env::args().skip(1).collect();
    if matches!(args.first().map(|s| s.as_str()), Some("copy" | "paste")) {
        clipboard(&args);
        return;
    }
    let secs: u64 = args.first().and_then(|s| s.parse().ok()).unwrap_or(20);
    let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    let n: u32 = display.trim_start_matches(':').split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let path = format!("/tmp/.X11-unix/X{n}");
    let fail = |why: String| -> ! {
        println!("x-try: {why}");
        std::process::exit(1)
    };
    let stream = UnixStream::connect(&path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let mut c = Conn::setup(stream).unwrap_or_else(|e| fail(format!("setup: {e}")));
    println!("x-try: connected to {} ({}), screen {}x{}", display, c.info().vendor, c.info().width, c.info().height);
    let atom = |c: &mut Conn, name: &str| -> u32 {
        let seq = c.intern_atom(false, name);
        let evs = c.roundtrip(seq).unwrap_or_else(|e| fail(format!("intern {name}: {e}")));
        evs.iter().find_map(|e| match e {
            Event::Reply { seq: s, reply: Reply::Atom(a) } if *s == seq => Some(*a),
            _ => None,
        }).unwrap_or_else(|| fail(format!("no atom for {name}")))
    };
    let (net_name, utf8) = (atom(&mut c, "_NET_WM_NAME"), atom(&mut c, "UTF8_STRING"));
    let (root, depth, visual) = (c.root(), c.info().root_depth, c.info().root_visual);
    let win = c.new_id().unwrap_or_else(|| fail("no ids".into()));
    c.create_window(depth, win, root, 100, 100, 420, 260, 0, 1, visual, &[(cw::BACK_PIXEL, 0x2E7D32), (cw::EVENT_MASK, mask::STRUCTURE_NOTIFY | mask::FOCUS_CHANGE | mask::KEY_PRESS)]);
    c.change_property(win, net_name, utf8, 8, "ทดลอง X11 · X11 try".as_bytes());
    // WM_NAME (STRING, Latin-1) and WM_CLASS: instance and class, each ending in a zero
    c.change_property(win, 39, 31, 8, b"X11 try");
    c.change_property(win, 67, 31, 8, b"x-try\0XTry\0");
    c.map_window(win);
    let _ = c.flush();
    let start = Instant::now();
    let mut menu = None;
    while start.elapsed() < Duration::from_secs(secs) {
        if menu.is_none() && start.elapsed() > Duration::from_secs(1) {
            let m = c.new_id().unwrap_or_else(|| fail("no ids".into()));
            c.create_window(depth, m, root, 160, 180, 180, 96, 0, 1, visual, &[(cw::BACK_PIXEL, 0xEF6C00), (cw::OVERRIDE_REDIRECT, 1)]);
            c.map_window(m);
            menu = Some(m);
            println!("x-try: menu window {m:#x} mapped at 160,180");
        }
        match c.read_events() {
            Ok(evs) => {
                for e in evs {
                    match e {
                        Event::X { ev: XEvent::ConfigureNotify { window, x, y, w, h, .. }, sent, .. } if window == win => println!("x-try: window at {x},{y} {w}x{h}{}", if sent { " (from the window manager)" } else { "" }),
                        Event::X { ev: XEvent::MapNotify { window, .. }, .. } if window == win => println!("x-try: window {win:#x} mapped"),
                        Event::X { ev: XEvent::FocusIn { window, .. }, .. } if window == win => println!("x-try: has the keyboard"),
                        Event::X { ev: XEvent::Other { code: 2, raw }, .. } => println!("x-try: key {} pressed", raw[1]),
                        Event::Error(x) => println!("x-try: X error {x:?}"),
                        _ => {}
                    }
                }
            }
            Err(e) => fail(format!("read: {e}")),
        }
        let _ = c.flush();
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("x-try: done");
}

/// `x-try copy TEXT [SECONDS]` and `x-try paste [SECONDS]`.
#[cfg(unix)]
fn clipboard(args: &[String]) {
    use phai_x11::{Clip, ClipEvent, Conn, Selection};
    use std::os::unix::net::UnixStream;
    use std::time::{Duration, Instant};
    let fail = |why: String| -> ! {
        println!("x-try: {why}");
        std::process::exit(1)
    };
    let display = std::env::var("DISPLAY").unwrap_or_else(|_| ":0".into());
    let n: u32 = display.trim_start_matches(':').split('.').next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let path = format!("/tmp/.X11-unix/X{n}");
    let stream = UnixStream::connect(&path).unwrap_or_else(|e| fail(format!("{path}: {e}")));
    let mut c = Conn::setup(stream).unwrap_or_else(|e| fail(format!("setup: {e}")));
    let root = c.root();
    let mut clip = Clip::with_parent(&mut c, root).unwrap_or_else(|e| fail(format!("clip: {e}")));
    let copy = args[0] == "copy";
    let text = if copy { args.get(1).cloned().unwrap_or_else(|| fail("copy what?".into())) } else { String::new() };
    let secs: u64 = args.get(if copy { 2 } else { 1 }).and_then(|s| s.parse().ok()).unwrap_or(if copy { 30 } else { 5 });
    let mime = "text/plain;charset=utf-8".to_string();
    if copy {
        clip.offer(&mut c, Selection::Clipboard, &[mime.clone(), "UTF8_STRING".into()]);
        println!("x-try: copied {text:?}");
    } else {
        clip.fetch(&mut c, Selection::Clipboard, &mime);
    }
    let _ = c.flush();
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        let mut out = vec![];
        match c.read_events() {
            Ok(evs) => {
                for e in &evs {
                    out.extend(clip.handle(&mut c, e));
                }
            }
            Err(e) => fail(format!("read: {e}")),
        }
        out.extend(clip.tick(&mut c, Instant::now()));
        for e in out {
            match e {
                ClipEvent::Wanted { request_id, mime, .. } => {
                    println!("x-try: asked for {mime}");
                    clip.answer(&mut c, request_id, text.as_bytes().to_vec());
                }
                ClipEvent::Lost { .. } => {
                    println!("x-try: another program copied; done");
                    return;
                }
                ClipEvent::Data { bytes, .. } => {
                    println!("x-try: pasted {:?}", String::from_utf8_lossy(&bytes));
                    return;
                }
                ClipEvent::Failed { .. } => fail(format!("nothing to paste (after {} ms; the owner X knows: {:?})", start.elapsed().as_millis(), clip.x_owner(Selection::Clipboard))),
                _ => {}
            }
        }
        let _ = c.flush();
        std::thread::sleep(Duration::from_millis(20));
    }
    if !copy {
        fail("no answer".into());
    }
    println!("x-try: done");
}
