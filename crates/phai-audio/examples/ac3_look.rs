//! Reads a raw .ac3 file and says how it went: `ac3_look FILE`.
use phai_audio::ac3::{check_crc, Decoder};

fn main() {
    let data = std::fs::read(std::env::args().nth(1).expect("ac3_look FILE")).unwrap();
    let mut dec = Decoder::new(false);
    let (mut at, mut frames, mut said, mut crc) = (0, 0u64, 0u64, 0u64);
    let (mut seam, mut inside, mut last) = ((0.0f64, 0u64), (0.0f64, 0u64), [0.0f32; 2]);
    while let Some(n) = data.get(at..).and_then(Decoder::frame_size).filter(|n| at + n <= data.len()) {
        let f = &data[at..at + n];
        crc += u64::from(!check_crc(f));
        let pcm = dec.decode_frame(f).unwrap();
        if dec.damaged != said && said < 10 {
            println!("frame {frames} at {at}: CRC {}", check_crc(f));
        }
        let whole = dec.damaged == said;
        said = dec.damaged;
        for (i, v) in pcm.chunks(dec.channels as usize).map(|c| c[0]).enumerate() {
            let bend = f64::from((v - 2.0 * last[1] + last[0]).abs());
            last = [last[1], v];
            if whole && i >= 256 {
                let at = if i % 256 < 2 { &mut seam } else { &mut inside };
                *at = (at.0 + bend, at.1 + 1);
            }
        }
        (at, frames) = (at + n, frames + 1);
    }
    let ratio = seam.0 / seam.1.max(1) as f64 / (inside.0 / inside.1.max(1) as f64);
    println!("{frames} frames, {} channels, damaged {} (CRC {crc}), {} bytes left; bend at the seams / elsewhere {ratio:.3}", dec.channels, dec.damaged, data.len() - at);
}
