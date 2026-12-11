//! `x-try`: a small X11 program for trying Phai's XWayland on a machine with no X programs (the
//! CD has none): it connects to `$DISPLAY`, opens a green window titled in Thai, and after a
//! second a menu-like override-redirect window (orange) over it, then prints what X tells it of
//! its window (moves and sizes phai-display gives) for N seconds (`x-try [SECONDS]`, 20 by default).
//! Its last line says `x-try: done`, or why it could not.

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

    let secs: u64 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(20);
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
