//! `phai-mixer`: with nothing said, the sound server of the person signed in; else the hand on it.

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    use phai_mixer::control::{Client, Of, State, Want};
    use std::process::ExitCode;
    use std::time::Duration;

    const HELP: &str = "phai-mixer                    the sound server of the person signed in
phai-mixer status [--json]    the outputs, what plays and who listens
phai-mixer volume [N]         the volume of the output in use, in percent
phai-mixer mute [on|off]      whether it is silent; nothing said: the other way
phai-mixer outputs            the outputs' names
phai-mixer output NAME        sound goes there from now on
phai-mixer watch              the state, again after each change";

    fn print(s: &State) {
        let yes = |b: bool, w: &'static str| if b { w } else { "" };
        for o in &s.outputs {
            println!("{} {:20} {:3} %{}{}{}  {}", if o.in_use { '*' } else { ' ' }, o.name, o.volume, yes(o.muted, ", muted"), yes(o.playing, ", playing"), if o.gaps > 0 { format!(", {} gaps", o.gaps) } else { String::new() }, o.words);
        }
        for t in &s.streams {
            println!("  {:5} {} ({}) {} %{}{} -> {}", t.id, t.program, t.words, t.volume, yes(t.muted, ", muted"), yes(t.held, ", held"), t.output);
        }
        for l in &s.listeners {
            println!("  {:5} {} listens to {}: {}", l.id, l.program, l.input, match l.allowed {
                Some(true) => "allowed",
                Some(false) => "refused, hears silence",
                None => "not answered yet, hears silence",
            });
        }
    }

    let mut a = std::env::args();
    let me = a.next().unwrap_or_default();
    let a: Vec<String> = a.collect();
    let w: Vec<&str> = a.iter().map(String::as_str).collect();
    let Some(run) = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|p| p.is_absolute()) else {
        eprintln!("phai-mixer: XDG_RUNTIME_DIR is not set");
        return ExitCode::FAILURE;
    };
    let ask = |w: Want| Client::open(&run, Duration::from_secs(2)).map_err(|e| format!("no sound server answers: {e}")).and_then(|mut c| c.ask(&w)).map(drop);
    let state = || Client::open(&run, Duration::from_secs(2)).map_err(|e| format!("no sound server answers: {e}")).and_then(|mut c| c.state());
    let volume = |s: State| s.volume().ok_or_else(|| "no output".to_string());
    let r: Result<(), String> = if me.rsplit('/').next() == Some("wpctl") {
        // the three words of WirePlumber's own that scripts and window managers' settings use
        let percent = |v: &str| match v.strip_suffix('%') {
            Some(p) => p.parse::<f64>().ok(),
            None => v.parse::<f64>().ok().map(|v| v * 100.0),
        };
        match w[..] {
            ["get-volume", "@DEFAULT_AUDIO_SINK@" | "@DEFAULT_SINK@"] => state().and_then(volume).map(|(p, m)| println!("Volume: {:.2}{}", p as f64 / 100.0, if m { " [MUTED]" } else { "" })),
            ["set-volume", "@DEFAULT_AUDIO_SINK@" | "@DEFAULT_SINK@", v] => state().and_then(volume).and_then(|(now, _)| {
                let to = match v.strip_suffix('+') {
                    Some(u) => percent(u).map(|p| now as f64 + p),
                    None => match v.strip_suffix('-') {
                        Some(d) => percent(d).map(|p| now as f64 - p),
                        None => percent(v),
                    },
                };
                let to = to.filter(|p| p.is_finite()).ok_or("a volume is written 0.40, 40%, 5%+ or 5%-")?;
                ask(Want::Volume { percent: to.round().clamp(0.0, 200.0) as u32, of: Of::InUse })
            }),
            ["set-mute", "@DEFAULT_AUDIO_SINK@" | "@DEFAULT_SINK@", v @ ("0" | "1" | "toggle")] => match v {
                "toggle" => state().and_then(volume).map(|v| !v.1),
                v => Ok(v == "1"),
            }
            .and_then(|on| ask(Want::Mute { on, of: Of::InUse })),
            _ => Err("of wpctl there are get-volume, set-volume and set-mute of @DEFAULT_AUDIO_SINK@ here; see phai-mixer".into()),
        }
    } else {
        match w[..] {
            [] | ["run"] => phai_mixer::run::serve(&run).map_err(|e| e.to_string()),
            ["status"] => state().map(|s| print(&s)),
            ["status", "--json"] => state().map(|s| println!("{}", s.line().trim())),
            ["outputs"] => state().map(|s| s.outputs.iter().for_each(|o| println!("{}{}\t{}", if o.in_use { "* " } else { "  " }, o.name, o.words))),
            ["volume"] => state().and_then(volume).map(|(p, m)| println!("{p}{}", if m { " muted" } else { "" })),
            ["volume", n] => match n.trim_end_matches('%').parse::<u32>().ok().filter(|n| *n <= 200) {
                Some(percent) => ask(Want::Volume { percent, of: Of::InUse }),
                None => Err("a volume is a number from 0 to 200".into()),
            },
            ["mute"] => state().and_then(volume).and_then(|(_, m)| ask(Want::Mute { on: !m, of: Of::InUse })),
            ["mute", v @ ("on" | "off")] => ask(Want::Mute { on: v == "on", of: Of::InUse }),
            ["output", n] => ask(Want::Output(n.into())),
            ["watch"] => Client::open(&run, Duration::from_secs(3600 * 24 * 365)).map_err(|e| format!("no sound server answers: {e}")).and_then(|mut c| {
                print(&State::parse(&c.ask(&Want::Watch)?).ok_or("no state in the answer")?);
                loop {
                    let l = c.next().map_err(|e| e.to_string())?;
                    println!();
                    print(&State::parse(&l).ok_or("no state in the answer")?);
                }
            }),
            _ => {
                println!("{HELP}");
                return if matches!(w[..], ["help" | "--help" | "-h"]) { ExitCode::SUCCESS } else { ExitCode::from(2) };
            }
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-mixer: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("phai-mixer runs on Linux and Phai Kernel");
}
