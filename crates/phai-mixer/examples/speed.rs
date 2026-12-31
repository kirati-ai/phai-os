//! What a minute of a program's sound costs this machine's processor, by the rate it comes in: `cargo run --release --example speed`.
use phai_mixer::play::{Buffer, Play, DEFAULT};
use phai_mixer::sample::Spec;

fn main() {
    for rate in [48_000, 44_100, 96_000, 8_000] {
        let spec = Spec::new(5, 2, rate, &[1, 2]).unwrap();
        let b = Buffer { most: DEFAULT, target: DEFAULT, before: 0, least: DEFAULT };
        let b = Buffer::settle(&spec, b, false, 45);
        let mut p = Play::new(spec, b, false, vec![0x10000; 2], false);
        let sound: Vec<u8> = (0..rate * 2).flat_map(|i| ((i as f32 * 0.01).sin() * 0.3).to_le_bytes()).collect();
        let mut out = vec![[0.0f32; 2]; 480];
        let begun = std::time::Instant::now();
        let mut at = 0;
        for _ in 0..6000 {
            let want = (p.buffer.target as usize).saturating_sub(p.holds()) / 8 * 8;
            let mut left = want;
            while left > 0 {
                let n = left.min(sound.len() - at);
                p.give(&sound[at..at + n], usize::MAX);
                at = (at + n) % sound.len();
                left -= n;
            }
            out.fill([0.0; 2]);
            p.mix(&mut out, 48_000);
        }
        let t = begun.elapsed().as_secs_f64();
        println!("{rate} Hz: {:.1} ms for a minute of sound, {:.3} % of one processor", t * 1e3, t / 60.0 * 100.0);
    }
}
