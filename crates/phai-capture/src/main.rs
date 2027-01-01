//! `phai-capture FILE`: the screen's feed on standard input, written as a film in FILE, a new one. Started by phai-display
//! as the person at the machine; nothing of use on its own.

use std::process::ExitCode;

/// No space left, in words phai-display knows by this number.
const FULL: u8 = 3;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(path), None) = (args.next(), args.next()) else {
        eprintln!("phai-capture FILE: the screen's feed on standard input, written as a film");
        return ExitCode::from(2);
    };
    let out = match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("phai-capture: {}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let input = std::io::stdin().lock();
    let t = std::time::Instant::now();
    match phai_capture::film(&mut std::io::BufReader::with_capacity(1 << 16, input), std::io::BufWriter::new(out)) {
        Ok(m) => {
            eprintln!("phai-capture: {} frames, {} ms of screen{}, {} ms at work", m.frames, m.ms, if m.cut { " (cut short)" } else { "" }, t.elapsed().as_millis());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("phai-capture: {e}");
            ExitCode::from(if e.kind() == std::io::ErrorKind::StorageFull { FULL } else { 1 })
        }
    }
}
