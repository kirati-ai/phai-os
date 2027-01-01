//! `look FILE X Y W H OUT`: every frame of a film read by Phai's own player's decoder; the place X Y W H of each
//! written to OUT as its time (u32, milliseconds, little endian) and its luma, a byte a sample. To see what a film of
//! the screen really shows, frame by frame.
use std::io::Write;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize| a[i].parse::<usize>().expect("a number");
    let (x, y, w, h) = (n(1), n(2), n(3), n(4));
    let b = std::fs::read(&a[0]).expect("the film");
    let mut out = std::io::BufWriter::new(std::fs::File::create(&a[5]).expect("OUT"));
    let mut d = phai_video::vp9::Decoder::new();
    let (mut i, mut base, mut frames, mut last) = (0usize, 0u64, 0u32, 0u64);
    while i < b.len() {
        let l = b[i].leading_zeros() as usize + 1;
        let id = b[i..i + l].iter().fold(0u32, |v, &x| v << 8 | x as u32);
        i += l;
        let l = b[i].leading_zeros() as usize + 1;
        let size = b[i + 1..i + l].iter().fold(b[i] as u64 & ((1 << (8 - l)) - 1), |v, &x| v << 8 | x as u64) as usize;
        i += l;
        match id {
            0x1853_8067 | 0x1F43_B675 => continue,
            0xE7 => base = b[i..i + size].iter().fold(0, |v, &x| v << 8 | x as u64),
            0xA3 => {
                last = (base as i64 + i16::from_be_bytes([b[i + 1], b[i + 2]]) as i64) as u64;
                for f in d.decode(&b[i + 4..i + size]).expect("a frame") {
                    out.write_all(&(last as u32).to_le_bytes()).unwrap();
                    let wide = f.width as usize;
                    for r in y..y + h {
                        out.write_all(&f.planes[0][r * wide + x..][..w].iter().map(|&s| s as u8).collect::<Vec<_>>()).unwrap();
                    }
                    frames += 1;
                }
            }
            _ => {}
        }
        i += size;
    }
    println!("{frames} frames, {last} ms, {} bytes", b.len());
}
