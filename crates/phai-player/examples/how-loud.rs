//! How loud a film's sound, or a song, is: `how-loud FILE [--from SECONDS] [--for SECONDS]`, the numbers in dB under full.
//! Each tenth of a second is measured; "speech" is the middle of those that are not near silence. For a film also as the player
//! plays it (two channels, made louder, held under full), at 100 % and at 200 %.

use phai_sound::mix::{self, Louder};
use phai_video::demux::Demuxer;

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-6).log10()
}

/// The highest sample, and the middle and the loudest tenth of the tenths of a second above -60 dB.
fn said(name: &str, s: &[f32], channels: usize, rate: u32) {
    let peak = s.iter().fold(0f32, |m, v| m.max(v.abs()));
    let mut parts: Vec<f32> = s.chunks(rate as usize / 10 * channels).map(|c| db((c.iter().map(|v| v * v).sum::<f32>() / c.len() as f32).sqrt())).filter(|d| *d > -60.0).collect();
    parts.sort_by(f32::total_cmp);
    let at = |k: f32| parts.get((parts.len() as f32 * k) as usize).copied().unwrap_or(-99.0);
    println!("{name:<26} highest {:6.1} dB   middle {:6.1} dB   loud places {:6.1} dB", db(peak), at(0.5), at(0.9));
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let num = |f: &str, or: u64| args.iter().position(|a| a == f).and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(or);
    let (from, long) = (num("--from", 0), num("--for", 300));
    let file = std::fs::File::open(&args[0]).expect("the file");
    let Ok(mut dm) = Demuxer::open(std::io::BufReader::new(file)) else {
        let mut d = phai_audio::stream::Decoder::open(std::fs::read(&args[0]).expect("the song").into()).unwrap_or_else(|e| panic!("{e:?}"));
        let (mut all, channels, rate) = (Vec::new(), d.channels as usize, d.rate);
        while let Some(b) = d.next() {
            all.extend(b.unwrap_or_default());
        }
        return said("the song", &all, channels, rate);
    };
    // the first sound the player can play, as it chooses
    let open = |t: &phai_video::Track| phai_audio::codec::open(&t.codec, &t.private, t.rate, t.channels).ok().map(|d| (t.clone(), d));
    let (t, mut dec) = dm.tracks().iter().filter(|t| t.kind == phai_video::Kind::Audio).find_map(open).expect("a sound that can be played");
    dm.seek(from * 1_000_000_000, t.id).expect("the place");
    let mut all = Vec::new();
    while let Some(Ok(f)) = dm.next() {
        if f.track == t.id {
            if f.pts_ns > (from + long) * 1_000_000_000 {
                break;
            }
            all.extend(dec.decode(&f.data));
        }
    }
    let (n, rate) = (dec.channels as usize, dec.rate);
    println!("{} of {n} channels at {rate}, {} s from {from}", t.codec, all.len() / n / rate as usize);
    if n > 2 {
        for (i, name) in ["front left", "front right", "centre (speech)", "low", "back left", "back right"].iter().enumerate().take(n) {
            said(name, &all.iter().skip(i).step_by(n).copied().collect::<Vec<_>>(), 1, rate);
        }
    }
    let two = mix::stereo(&all, n);
    said("two channels", &two, 2, rate);
    for v in [1.0, mix::MOST] {
        let mut o = two.clone();
        Louder::new(Louder::film(n) * mix::loud(v, false).max(1.0), rate).run(&mut o);
        said(&format!("as played at {:.0} %", v * 100.0), &o, 2, rate);
    }
}
