//! A film's pictures decoded and turned into a window's pixels, timed (desktop/docs/h264-speed-2026-12-28.md):
//! `film-speed FILM [--frames N] [--at SECONDS] [--threads N] [--size WxH] [--draw-threads N] [--sum]`.
//! Prints the wall time a frame, the time the caller spent decoding and drawing, and on Linux the
//! processor time a frame (on Windows desktop/tools/film-speed.ps1 asks for it from outside).
//! `--sum`: one MD5 over the MD5s of all the frames' samples, and with `--size` of their pixels too (not timed with
//! the rest).

use phai_video::demux::Demuxer;
use std::time::{Duration, Instant};

/// This process's processor time so far, all threads.
fn cpu() -> Option<Duration> {
    let s = std::fs::read_to_string("/proc/self/stat").ok()?;
    let f: Vec<&str> = s.rsplit_once(')')?.1.split_whitespace().collect();
    // utime and stime, in hundredths of a second (Linux's USER_HZ)
    Some(Duration::from_millis(10 * (f.get(11)?.parse::<u64>().ok()? + f.get(12)?.parse::<u64>().ok()?)))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let word = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let num = |flag: &str, or: usize| word(flag).and_then(|v| v.parse().ok()).unwrap_or(or);
    let threads = num("--threads", std::thread::available_parallelism().map_or(2, |n| n.get()));
    let (frames, at) = (num("--frames", 500), num("--at", 0));
    let size = word("--size").and_then(|s| s.split_once('x')).and_then(|(w, h)| Some((w.parse::<usize>().ok()?, h.parse::<usize>().ok()?)));
    let draw_threads = num("--draw-threads", threads);
    let sum = args.iter().any(|a| a == "--sum");
    let mut dm = Demuxer::open(std::io::BufReader::new(std::fs::File::open(&args[0]).expect("the film"))).expect("a film");
    let t = dm.tracks().iter().find(|t| t.kind == phai_video::Kind::Video).expect("a picture track");
    let (id, private) = (t.id, t.private.clone());
    if at > 0 {
        dm.seek(at as u64 * 1_000_000_000, id).expect("the time");
    }
    // read first: the disk is not what is timed
    let packets: Vec<Vec<u8>> = dm.by_ref().flatten().filter(|p| p.track == id).take(frames).map(|p| p.data).collect();
    let bytes: usize = packets.iter().map(Vec::len).sum();
    let mut dec = phai_video::h264::Decoder::new();
    dec.set_threads(threads);
    dec.set_avcc(&private).expect("avcC");
    let (mut px, mut md5s) = (Vec::new(), Vec::new());
    let (mut n, mut draw, mut summing, mut errors) = (0u32, Duration::ZERO, Duration::ZERO, 0);
    let mut shape = (0, 0);
    let mut take = |frames: Vec<phai_video::h264::Frame>| {
        for f in frames {
            n += 1;
            shape = (f.width, f.height);
            if sum {
                let t = Instant::now();
                let b: Vec<u8> = f.planes.iter().flatten().flat_map(|v| v.to_le_bytes()).collect();
                md5s.extend_from_slice(&phai_crypto::md::md5(&b));
                summing += t.elapsed();
            }
            if let Some((w, h)) = size {
                let t = Instant::now();
                px.resize(w * h, 0u32);
                phai_video::picture::draw(&phai_video::picture::Planes::from(&f), &mut px, w, h, w, draw_threads);
                draw += t.elapsed();
                if sum {
                    let t = Instant::now();
                    let b: Vec<u8> = px.iter().flat_map(|v| v.to_le_bytes()).collect();
                    md5s.extend_from_slice(&phai_crypto::md::md5(&b));
                    summing += t.elapsed();
                }
            }
        }
    };
    let (cpu0, start) = (cpu(), Instant::now());
    for p in &packets {
        match dec.decode(p) {
            Ok(f) => take(f),
            Err(_) => errors += 1,
        }
    }
    take(dec.flush());
    let wall = start.elapsed() - summing;
    let ms = |d: Duration| d.as_secs_f64() * 1e3 / n.max(1) as f64;
    print!("{}x{} {n} frames, {} KB a frame, {threads} threads: wall {:.2} ms a frame, of it drawing {:.2}", shape.0, shape.1, bytes / 1024 / n.max(1) as usize, ms(wall), ms(draw));
    if let (Some(a), Some(b)) = (cpu0, cpu()) {
        print!(", processor {:.2} ms a frame", ms(b - a));
    }
    println!("{}", if errors > 0 { format!(", {errors} errors") } else { String::new() });
    if sum {
        println!("sum {}", phai_crypto::md::md5(&md5s).iter().map(|b| format!("{b:02x}")).collect::<String>());
    }
}
