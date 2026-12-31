//! A test display (desktop/docs/plan.md stage 1): listens at `$XDG_RUNTIME_DIR/wayland-phai`, takes
//! one client, and says what it did: the globals it bound, its toplevel and title, configures
//! acknowledged, and the frames it drew (size, pixels lit, how many differ). Nothing is shown on a
//! screen yet. Linux only.
//!
//!   XDG_RUNTIME_DIR=/tmp/xdg phai-wl-test [FRAMES]      (then a client with WAYLAND_DISPLAY=wayland-phai)

#[cfg(unix)]
fn main() {
    use std::os::unix::net::UnixListener;
    let want: usize = std::env::args().nth(1).and_then(|n| n.parse().ok()).unwrap_or(60);
    let path = phai_wayland::socket::display_path("wayland-phai").expect("XDG_RUNTIME_DIR is not set");
    let _ = std::fs::remove_file(&path);
    let l = UnixListener::bind(&path).expect("bind");
    eprintln!("phai-wl-test: listening at {}", path.display());
    let (s, _) = l.accept().expect("accept");
    let mut c = phai_wayland::server::Client::new(s);
    c.seen.pictures = true;
    let start = std::time::Instant::now();
    loop {
        match c.read() {
            Ok(true) => {
                let _ = c.frame_done();
            }
            Ok(false) => break,
            Err(e) => {
                eprintln!("phai-wl-test: {e}");
                break;
            }
        }
        if c.seen.frames.len() >= want || start.elapsed().as_secs() > 60 {
            break;
        }
    }
    let f = &c.seen.frames;
    let distinct = {
        let mut v: Vec<u64> = f.iter().map(|x| x.2).collect();
        v.sort();
        v.dedup();
        v.len()
    };
    println!("bound      {}", c.seen.bound.join(", "));
    println!("toplevels  {}  title {:?}  configures acked {}", c.seen.toplevels, c.seen.title, c.seen.acked);
    println!("frames     {} in {:.1} s, size {:?}, {} differ, {} pixels lit", f.len(), start.elapsed().as_secs_f64(), f.first().map(|x| (x.0, x.1)), distinct, c.seen.lit);
    if let Some(e) = &c.error {
        println!("error      {e}");
    }
    let _ = std::fs::remove_file(&path);
    std::process::exit(if f.len() >= want.min(30) && c.seen.lit > 0 && c.error.is_none() { 0 } else { 1 });
}

#[cfg(not(unix))]
fn main() {
    eprintln!("phai-wl-test runs on Linux");
}
