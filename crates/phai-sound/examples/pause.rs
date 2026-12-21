//! Whether the sound card itself (ALSA, no PipeWire) holds and goes on without losing what it was
//! given: one second of a 440 Hz tone, held in the middle for a second. For a VM or a real machine;
//! the step is in docs/kernel-real-runs.md, part ก. Ends with 0 when nothing was lost.

fn main() {
    let r = run();
    match &r {
        Ok(()) => println!("pause: ok"),
        Err(why) => println!("pause: FAILED: {why}"),
    }
    std::process::exit(r.is_err() as i32);
}

fn run() -> Result<(), String> {
    use std::time::Duration;
    let mut s = phai_sound::open(phai_sound::Out::Card, 48_000, "pause")?;
    let rate = s.rate() as usize;
    let tone: Vec<f32> = (0..rate).flat_map(|i| [(i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 0.3; 2]).collect();
    println!("{} at {rate} Hz", s.name());
    let (first, second) = tone.split_at(rate);
    s.write(first)?;
    s.pause(true);
    let held = s.delay();
    std::thread::sleep(Duration::from_secs(1));
    let still = s.delay();
    s.pause(false);
    let after = s.delay();
    println!("not yet heard: {held:.3} s when held, {still:.3} s a second later, {after:.3} s going on");
    s.write(second)?;
    std::thread::sleep(Duration::from_secs_f64(s.delay().clamp(0.0, 2.0) + 0.1));
    if held < 0.02 {
        return Err("nothing was left when held: it was thrown away, or this card cannot pause".into());
    }
    if (held - still).abs() > 0.002 {
        return Err("it played on while held".into());
    }
    if after < still - 0.02 {
        return Err("what was held was thrown away when it went on".into());
    }
    Ok(())
}
