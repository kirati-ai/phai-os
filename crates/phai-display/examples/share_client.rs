//! The smallest program on phai-display's remote-help socket (docs/share.md), for รีโมทไผ่'s agent to start
//! from: it connects to `$XDG_RUNTIME_DIR/phai-share`, says hello (control asked), takes ten updates of the
//! screen (acking each), moves the pointer round a small circle in the middle, and says bye.
//!
//! phai-display lets it in only when the person turned ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้ on and the program's file is
//! the agent the system installed (share::AGENTS): to try it, install the built example as
//! `/usr/bin/phai-desk-agent` (root's) and run it as the person logged in.
//!
//! cargo build --offline --release --target x86_64-unknown-linux-musl -p phai-display --example share_client

#[cfg(unix)]
fn main() {
    use phai_display::share::{FromDisplay, ToDisplay, VERSION, XRGB8888};
    use std::io::{Read, Write};
    let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
    let path = format!("{dir}/{}", phai_display::share::LINK);
    let mut s = std::os::unix::net::UnixStream::connect(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    s.write_all(&ToDisplay::Hello { version: VERSION, control: true, fps: 10, who: "share_client".into() }.encode()).unwrap();
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 1 << 16];
    let (mut w, mut h) = (0u32, 0u32);
    let mut updates = 0;
    let mut rects = 0;
    while updates < 10 {
        let n = s.read(&mut chunk).expect("read");
        if n == 0 {
            println!("phai-display closed the connection");
            return;
        }
        buf.extend_from_slice(&chunk[..n]);
        while let Some(m) = FromDisplay::take(&mut buf).expect("a message the wire has") {
            match m {
                FromDisplay::Granted { control, w: sw, h: sh, format } => {
                    assert_eq!(format, XRGB8888);
                    (w, h) = (sw, sh);
                    println!("in: {w} x {h}, control {control}");
                }
                FromDisplay::Denied(why) => {
                    println!("refused: {}", why.word());
                    return;
                }
                FromDisplay::Size { w: sw, h: sh } => (w, h) = (sw, sh),
                FromDisplay::Frame { x, y, w: fw, h: fh, .. } => {
                    rects += 1;
                    println!("  {fw} x {fh} at {x},{y}");
                }
                FromDisplay::FrameEnd => {
                    updates += 1;
                    s.write_all(&ToDisplay::Ack.encode()).unwrap();
                    // the pointer a step round the circle
                    let a = updates as f64 * std::f64::consts::TAU / 10.0;
                    let (x, y) = ((w as f64 / 2.0 + 60.0 * a.cos()) as u32, (h as f64 / 2.0 + 60.0 * a.sin()) as u32);
                    s.write_all(&ToDisplay::Move { x, y }.encode()).unwrap();
                }
                FromDisplay::Ended(why) => {
                    println!("ended: {}", why.word());
                    return;
                }
            }
        }
    }
    s.write_all(&ToDisplay::Bye.encode()).unwrap();
    println!("{updates} updates, {rects} rectangles");
}

#[cfg(not(unix))]
fn main() {
    println!("share_client runs on Phai OS (Linux)");
}
