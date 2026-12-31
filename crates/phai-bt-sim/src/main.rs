//! `phai-bt-sim`: a Bluetooth controller behind Linux's /dev/vhci, with a pretend classic
//! keyboard and LE mouse, driven by a scenario (English, as console text is).
//!
//!   phai-bt-sim run NAME|FILE|- [--verbose]   the scenario built in (keyboard, keyboard-passkey,
//!                                             mouse), from a file, or from standard input
//!   phai-bt-sim list                          the scenarios built in
//!   phai-bt-sim tone HZ SECONDS               a tone played through the person's PipeWire (run as the person)
//!   phai-bt-sim show NAME                     one of them, as text
//!
//! Needs root, `modprobe hci_vhci hidp uhid`, and phai-bluetooth beside it (or PHAI_BLUETOOTH).

use std::process::ExitCode;

const USAGE: &str = "usage: phai-bt-sim run NAME|FILE|- [--verbose] | list | show NAME | tone HZ SECONDS";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match go(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-bt-sim: {e}");
            ExitCode::FAILURE
        }
    }
}

fn built_in(name: &str) -> Option<&'static str> {
    phai_bt_sim::script::BUILT_IN.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
}

fn go(args: Vec<String>) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("list") => {
            for (n, t) in phai_bt_sim::script::BUILT_IN {
                let first = t.lines().next().unwrap_or("").trim_start_matches("# ");
                println!("{n:18} {first}");
            }
            Ok(())
        }
        Some("show") => {
            let n = args.get(1).ok_or(USAGE)?;
            print!("{}", built_in(n).ok_or(format!("{n}: no such scenario"))?);
            Ok(())
        }
        Some("run") => run(&args[1..]),
        Some("tone") => {
            let n = |i: usize| args.get(i).and_then(|a| a.parse::<f64>().ok()).filter(|v| (0.1..=20_000.0).contains(v)).ok_or(USAGE);
            tone(n(1)?, n(2)?)
        }
        _ => Err(USAGE.into()),
    }
}

/// A tone at half of full, both sides the same.
fn tone(hz: f64, secs: f64) -> Result<(), String> {
    use phai_sound::Sink;
    let mut p = phai_sound::pulse::Pulse::open(48_000, "phai-bt-sim")?;
    let rate = f64::from(p.rate());
    let mut n = 0u64;
    while (n as f64) < rate * secs {
        let block: Vec<f32> = (0..480u64).flat_map(|i| [((n + i) as f64 / rate * hz * std::f64::consts::TAU).sin() as f32 * 0.5; 2]).collect();
        n += 480;
        p.write(&block)?;
    }
    p.finish(std::time::Duration::from_secs(3));
    Ok(())
}

#[cfg(not(unix))]
fn run(_: &[String]) -> Result<(), String> {
    Err("phai-bt-sim runs on Linux (it needs /dev/vhci)".into())
}

#[cfg(unix)]
fn run(args: &[String]) -> Result<(), String> {
    use phai_bt_sim::run::{Runner, Sim};
    use phai_bt_sim::script;
    use std::io::Read;

    let verbose = args.iter().any(|a| a == "--verbose" || a == "-v");
    let what = args.iter().find(|a| !a.starts_with('-') || *a == "-").ok_or(USAGE)?;
    let text = if what == "-" {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).map_err(|e| e.to_string())?;
        s
    } else if let Some(t) = built_in(what) {
        t.to_string()
    } else {
        std::fs::read_to_string(what).map_err(|e| format!("{what}: {e}"))?
    };
    let sim = Sim::start(verbose)?;
    let mut r = Runner::new(sim);
    let steps = script::parse(&text, r.vars())?;
    let mut failed = None;
    for (line, step) in &steps {
        println!("== {line}: {step:?}");
        if let Err(e) = r.step(step) {
            failed = Some(format!("line {line}: {e}"));
            break;
        }
    }
    // let the last packets go out before the controller is taken away
    std::thread::sleep(std::time::Duration::from_millis(300));
    r.finish();
    match failed {
        Some(e) => Err(format!("FAILED at {e}")),
        None => {
            println!("PASSED: {} steps", steps.len());
            Ok(())
        }
    }
}
