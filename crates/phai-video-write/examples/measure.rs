//! How long a screen takes to write, and how large it is: `measure W H GROUND.bgrx [PW PH WINDOW.bgrx] [OUT.webm]`.
//! The ground is a picture of the desktop; a window opens over it and closes, 40 steps, ten times, as Phai's desktop does.
use phai_video_write::vp9::Encoder;
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| a[i].parse::<usize>().unwrap();
    let (w, h) = (n(0), n(1));
    let ground = std::fs::read(&a[2]).unwrap();
    let (pw, ph, win) = (n(3), n(4), std::fs::read(&a[5]).unwrap());
    let threads = std::env::var("THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(8);
    let mut e = Encoder::new(w as u32, h as u32).unwrap();
    e.set_threads(threads);
    if let Some(q) = std::env::var("Q").ok().and_then(|v| v.parse().ok()) {
        e.set_quality(q);
    }
    let mut film = a.get(6).map(|p| phai_video_write::webm::WebmWriter::new(std::fs::File::create(p).unwrap(), w as u32, h as u32, None).unwrap());
    let (mut put, mut code, mut most, mut bytes) = (0.0f64, 0.0f64, 0.0f64, 0usize);
    let mut near = 99.0f64;
    let t = Instant::now();
    e.put(0, 0, w, h, &ground);
    let (b, _) = e.packet(true);
    println!("first frame {:.1} ms, {} bytes", t.elapsed().as_secs_f64() * 1000.0, b.len());
    if let Some(f) = &mut film {
        f.write_video(0, true, &b).unwrap();
    }
    let steps = 20;
    let mut frames = 0u32;
    for round in 0..10 {
        for s in (1..=steps).chain((0..steps).rev()) {
            let k = s as f32 / steps as f32;
            let size = 0.9 + 0.1 * k;
            let (ww, wh) = ((pw as f32 * size) as usize, (ph as f32 * size) as usize);
            let (x0, y0) = ((w - ww) / 2, (h - wh) / 2);
            // the part redrawn: where the whole window is
            let (px, py) = ((w - pw) / 2, (h - ph) / 2);
            let mut part: Vec<u8> = (py..py + ph).flat_map(|y| ground[(y * w + px) * 4..][..pw * 4].iter().copied()).collect();
            for y in 0..wh {
                for x in 0..ww {
                    let from = ((y as f32 / size) as usize * pw + (x as f32 / size) as usize) * 4;
                    let to = ((y0 - py + y) * pw + x0 - px + x) * 4;
                    for c in 0..3 {
                        part[to + c] = (part[to + c] as f32 * (1.0 - k) + win[from + c] as f32 * k) as u8;
                    }
                }
            }
            let t = Instant::now();
            e.put(px, py, pw, ph, &part);
            let a = t.elapsed().as_secs_f64() * 1000.0;
            let (b, _) = e.packet(false);
            let c = t.elapsed().as_secs_f64() * 1000.0;
            put += a;
            code += c - a;
            most = most.max(c);
            bytes += b.len();
            frames += 1;
            if round == 0 {
                let (p, q) = (e.plane(0), e.source(0));
                let d: f64 = p.iter().zip(&q).map(|(&a, &b)| (a as f64 - b as f64).powi(2)).sum::<f64>() / p.len() as f64;
                near = near.min(10.0 * (65025.0 / d.max(1e-9)).log10());
            }
            if let Some(f) = &mut film {
                f.write_video(frames as u64 * 1000 / 60, false, &b).unwrap();
            }
        }
    }
    if let Some(f) = film {
        f.finish().unwrap();
    }
    let n = frames as f64;
    println!("{w}x{h}, {threads} threads: taken {:.2} ms, coded {:.2} ms, most {most:.1} ms; {:.0} KB a frame, {:.1} MB a second at 60; worst {near:.1} dB", put / n, code / n, bytes as f64 / n / 1024.0, bytes as f64 / n * 60.0 / 1048576.0);
}
