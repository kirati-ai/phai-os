//! How long an X server takes to draw, asked over the protocol itself: `x-bench [:0] [start]` (`start`:
//! only how long the first answer took). The same
//! program against phai-xserver and against Xwayland (docs/results/phai-xserver-2026-12-30.md).
//! Each line: what was asked, how many, how long until the server had done them all.

#[cfg(not(unix))]
fn main() {
    eprintln!("x-bench: runs on Linux, on a desktop");
}

#[cfg(unix)]
fn main() -> std::io::Result<()> {
    bench::run()
}

#[cfg(unix)]
mod bench {
    use std::io::{Error, Read, Result, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Instant;

    struct X {
        s: UnixStream,
        out: Vec<u8>,
        base: u32,
        next: u32,
        root: u32,
        visual: u32,
        fails: u32,
    }

    struct Req(Vec<u8>);
    impl Req {
        fn u8(mut self, v: u8) -> Self {
            self.0.push(v);
            self
        }
        fn u16(mut self, v: u16) -> Self {
            self.0.extend(v.to_le_bytes());
            self
        }
        fn u32(mut self, v: u32) -> Self {
            self.0.extend(v.to_le_bytes());
            self
        }
        fn put(mut self, b: &[u8]) -> Self {
            self.0.extend(b);
            self
        }
    }
    fn r() -> Req {
        Req(vec![])
    }
    fn u32_at(b: &[u8], i: usize) -> u32 {
        u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
    }

    impl X {
        fn id(&mut self) -> u32 {
            self.next += 1;
            self.base + self.next
        }
        fn ask(&mut self, op: u8, one: u8, b: Req) -> Result<()> {
            let mut b = b.0;
            b.resize(b.len().div_ceil(4) * 4, 0);
            self.out.extend([op, one]);
            self.out.extend(((b.len() / 4) as u16 + 1).to_le_bytes());
            self.out.extend(&b);
            if self.out.len() > 1 << 18 { self.flush() } else { Ok(()) }
        }
        fn flush(&mut self) -> Result<()> {
            self.s.write_all(&self.out)?;
            self.out.clear();
            Ok(())
        }
        /// The next reply; events are passed over, errors counted.
        fn reply(&mut self) -> Result<Vec<u8>> {
            self.flush()?;
            loop {
                let mut h = vec![0; 32];
                self.s.read_exact(&mut h)?;
                match h[0] {
                    1 => {
                        let mut more = vec![0; u32_at(&h, 4) as usize * 4];
                        self.s.read_exact(&mut more)?;
                        h.extend(more);
                        return Ok(h);
                    }
                    0 => {
                        self.fails += 1;
                        eprintln!("x-bench: error {} for request {}.{}", h[1], h[10], h[8]);
                    }
                    _ => {}
                }
            }
        }
        /// All that was asked is done.
        fn done(&mut self) -> Result<()> {
            self.ask(43, 0, r())?;
            self.reply().map(|_| ())
        }
        fn time(&mut self, what: &str, n: u32, mut f: impl FnMut(&mut X, u32) -> Result<()>) -> Result<()> {
            let mut all = vec![];
            for _ in 0..3 {
                self.done()?;
                let t = Instant::now();
                for i in 0..n {
                    f(self, i)?;
                }
                self.done()?;
                all.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            all.sort_by(f64::total_cmp);
            println!("{what:<34} {n:>6} times  {:>9.1} ms  {:>9.2} us each", all[1], all[1] * 1000.0 / n as f64);
            Ok(())
        }
    }

    pub fn run() -> Result<()> {
        let d = std::env::args().nth(1).or(std::env::var("DISPLAY").ok()).unwrap_or(":0".into());
        let n = d.trim_start_matches(':').split('.').next().unwrap_or("0").to_string();
        let began = Instant::now();
        let mut s = UnixStream::connect(format!("/tmp/.X11-unix/X{n}"))?;
        s.write_all(&[b'l', 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0])?;
        let mut h = [0; 8];
        s.read_exact(&mut h)?;
        let mut b = vec![0; u16::from_le_bytes([h[6], h[7]]) as usize * 4];
        s.read_exact(&mut b)?;
        if h[0] != 1 {
            return Err(Error::other("the server refused"));
        }
        let at = 32 + (u16::from_le_bytes([b[16], b[17]]) as usize).div_ceil(4) * 4 + b[21] as usize * 8;
        let mut x = X { s, out: vec![], base: u32_at(&b, 4), next: 0, root: u32_at(&b, at), visual: u32_at(&b, at + 32), fails: 0 };
        // where none ran, the desktop starts the server for this very connection
        println!("connected and answered in {:.1} ms", began.elapsed().as_secs_f64() * 1000.0);
        if std::env::args().nth(2).as_deref() == Some("start") {
            return Ok(());
        }
        let vendor = String::from_utf8_lossy(&b[32..32 + b[16] as usize]).to_string();
        println!("x-bench on {d}: {vendor}, release {}", u32_at(&b, 0));

        let (root, visual) = (x.root, x.visual);
        let (win, gc, pix, font) = (x.id(), x.id(), x.id(), x.id());
        x.ask(1, 24, r().u32(win).u32(root).u16(0).u16(0).u16(800).u16(600).u16(0).u16(1).u32(visual).u32(2).u32(0xffffff))?;
        x.ask(45, 0, r().u32(font).u16(5).u16(0).put(b"fixed"))?;
        x.ask(55, 0, r().u32(gc).u32(win).u32(1 << 2 | 1 << 3 | 1 << 14 | 1 << 16).u32(0x204080).u32(0xffffff).u32(font).u32(0))?;
        x.ask(53, 24, r().u32(pix).u32(win).u16(500).u16(500))?;
        x.ask(8, 0, r().u32(win))?;
        x.done()?;
        std::thread::sleep(std::time::Duration::from_millis(500));

        x.time("a question and its answer", 5000, |x, _| x.done())?;
        x.time("rectangle 10 x 10", 50_000, |x, i| x.ask(70, 0, r().u32(win).u32(gc).u16((i % 780) as u16).u16((i % 580) as u16).u16(10).u16(10)))?;
        x.time("rectangle 500 x 500", 1000, |x, i| x.ask(70, 0, r().u32(win).u32(gc).u16((i % 300) as u16).u16((i % 100) as u16).u16(500).u16(500)))?;
        x.time("rectangle 500 x 500 in a pixmap", 1000, |x, _| x.ask(70, 0, r().u32(pix).u32(gc).u16(0).u16(0).u16(500).u16(500)))?;
        x.time("copy pixmap to window 500 x 500", 1000, |x, i| x.ask(62, 0, r().u32(pix).u32(win).u32(gc).u32(0).u16((i % 300) as u16).u16((i % 100) as u16).u16(500).u16(500)))?;
        x.time("scroll the window 700 x 500", 1000, |x, _| x.ask(62, 0, r().u32(win).u32(win).u32(gc).u16(0).u16(13).u16(0).u16(0).u16(700).u16(500)))?;
        let picture: Vec<u8> = (0..256 * 200u32).flat_map(|i| (i * 2654435).to_le_bytes()).collect();
        x.time("picture sent 256 x 200", 500, |x, i| x.ask(72, 2, r().u32(win).u32(gc).u16(256).u16(200).u16((i % 500) as u16).u16((i % 300) as u16).u8(0).u8(24).u16(0).put(&picture)))?;
        let line = [b'x'; 80];
        x.time("line of 80 letters, core font", 10_000, |x, i| x.ask(76, 80, r().u32(win).u32(gc).u16(0).u16((i % 580) as u16 + 13).put(&line)))?;
        x.time("line 500 long, slanted", 20_000, |x, i| x.ask(66, 0, r().u32(win).u32(gc).u16(0).u16((i % 580) as u16).u16(500).u16((i * 7 % 580) as u16)))?;
        x.time("circle filled 100 across", 5000, |x, i| x.ask(71, 0, r().u32(win).u32(gc).u16((i % 700) as u16).u16((i % 500) as u16).u16(100).u16(100).u16(0).u16(360 * 64)))?;
        x.time("small window made, shown, ended", 2000, |x, i| {
            let w = x.id();
            x.ask(1, 24, r().u32(w).u32(win).u16((i % 700) as u16).u16(0).u16(20).u16(20).u16(0).u16(1).u32(visual).u32(2).u32(i))?;
            x.ask(8, 0, r().u32(w))?;
            x.ask(4, 0, r().u32(w))
        })?;

        // RENDER: see-through pictures laid over the window, and letters with smooth edges
        x.ask(98, 0, r().u16(6).u16(0).put(b"RENDER"))?;
        let h = x.reply()?;
        if h[8] == 1 {
            let op = h[9];
            x.ask(op, 0, r().u32(0).u32(11))?;
            x.reply()?;
            x.ask(op, 1, r())?;
            let f = x.reply()?;
            // a format by its depth and where its alpha is
            let find = |depth: u8, alpha: bool| (0..u32_at(&f, 8) as usize).map(|i| &f[32 + i * 28..60 + i * 28]).find(|e| e[5] == depth && (depth != 32 || u32_at(e, 8) == 0x00ff_0010) && (e[22] != 0) == alpha).map(|e| u32_at(e, 0));
            let (Some(argb), Some(rgb), Some(a8)) = (find(32, true), find(24, false), find(8, true)) else { return Err(Error::other("no formats")) };
            let (p32, src, dst, solid, set) = (x.id(), x.id(), x.id(), x.id(), x.id());
            x.ask(53, 32, r().u32(p32).u32(win).u16(500).u16(500))?;
            x.ask(op, 4, r().u32(src).u32(p32).u32(argb).u32(0))?;
            x.ask(op, 4, r().u32(dst).u32(win).u32(rgb).u32(0))?;
            x.ask(op, 26, r().u8(1).u8(0).u16(0).u32(src).u16(0x2000).u16(0).u16(0x4000).u16(0x8000).u16(0).u16(0).u16(500).u16(500))?;
            x.ask(op, 33, r().u32(solid).u16(0).u16(0).u16(0x3000).u16(0xffff))?;
            x.time("see-through picture over 500 x 500", 300, |x, i| x.ask(op, 8, r().u8(3).u8(0).u16(0).u32(src).u32(0).u32(dst).u32(0).u32(0).u16((i % 300) as u16).u16((i % 100) as u16).u16(500).u16(500)))?;
            x.ask(op, 17, r().u32(set).u32(a8))?;
            let mut g = r().u32(set).u32(1).u32(1).u16(8).u16(12).u16(0).u16(10).u16(8).u16(0);
            for i in 0..96u32 {
                g = g.u8((i * 37) as u8);
            }
            x.ask(op, 20, g)?;
            x.time("line of 80 smooth letters", 10_000, |x, i| x.ask(op, 23, r().u8(3).u8(0).u16(0).u32(solid).u32(dst).u32(a8).u32(set).u16(0).u16(0).u8(80).u8(0).u16(0).u16(0).u16((i % 580) as u16 + 12).put(&[1; 80])))?;
        }
        println!("errors: {}", x.fails);
        Ok(())
    }
}
