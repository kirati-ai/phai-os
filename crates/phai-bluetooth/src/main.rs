//! `phai-bluetooth`: Bluetooth from the console (English, as Phai's console text is; the settings
//! page is what people use).
//!
//!   phai-bluetooth list                      the adapters: address, name, on or off, version,
//!                                            settings, rfkill
//!   phai-bluetooth power on|off
//!   phai-bluetooth scan [SECONDS]            look for devices (10 s), each one as it is found,
//!                                            then all of them
//!   phai-bluetooth devices                   the paired and connected devices
//!   phai-bluetooth pair ADDR [TYPE]          pair (TYPE bredr, le-public or le-random for a device
//!                                            not seen yet; else it is looked for first); questions
//!                                            are answered on standard input
//!   phai-bluetooth forget ADDR               unpair and delete its keys
//!   phai-bluetooth disconnect ADDR
//!   phai-bluetooth name NEW                  the name other devices see
//!   phai-bluetooth discoverable on|off [SECONDS]
//!   phai-bluetooth connectable on|off
//!   phai-bluetooth bondable on|off
//!   phai-bluetooth watch                     every event until stopped
//!   phai-bluetooth serve [--socket PATH]     the owner of Bluetooth: adapters and keys put back,
//!                                            paired keyboards and mice kept connected, the
//!                                            control socket (/run/phai-bluetooth.sock) answered
//!   phai-bluetooth ctl REQUEST...            one request to the running owner, its answer
//!                                            printed (with `watch on`, its events until stopped)
//!
//! While `serve` runs, the other commands neither load keys nor set the adapters up (the owner
//! did); `ctl` is the way to pair and forget then, so the owner hears of it first.
//!
//! `--adapter hciN` (or `-a N`) picks an adapter; the first powered one otherwise.

use std::process::ExitCode;

#[cfg(unix)]
const USAGE: &str = "usage: phai-bluetooth [--adapter hciN] list | power on|off | scan [SECONDS] | devices | pair ADDR [bredr|le-public|le-random] | forget ADDR | disconnect ADDR | name NEW | discoverable on|off [SECONDS] | connectable on|off | bondable on|off | watch | serve [--socket PATH] | ctl REQUEST...";

/// Output piped into a program that stops reading (`phai-bluetooth list | grep -q hci0`) ends the
/// command quietly, as every Unix command does, instead of Rust's "failed printing to stdout"
/// panic (seen on the VM, 2026-12-11). Not for `serve`: the service writes to its clients' and
/// L2CAP sockets, and one that hangs up must never end it.
#[cfg(unix)]
fn default_sigpipe() {
    extern "C" {
        fn signal(sig: i32, handler: usize) -> usize;
    }
    // SAFETY: SIGPIPE (13) back to SIG_DFL (0) before anything else runs; no handler is installed.
    unsafe {
        signal(13, 0);
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(unix)]
    if !args.iter().any(|a| a == "serve") {
        default_sigpipe();
    }
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-bluetooth: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn run(_: Vec<String>) -> Result<(), String> {
    Err("phai-bluetooth runs on Linux".into())
}

#[cfg(unix)]
fn run(mut args: Vec<String>) -> Result<(), String> {
    use phai_bluetooth::{Address, AddressType, Bluetooth, Discoverable, Error, Event, Options};
    use std::time::{Duration, Instant};

    let mut pick: Option<u16> = None;
    if let Some(i) = args.iter().position(|a| a == "--adapter" || a == "-a") {
        let v = args.get(i + 1).ok_or(USAGE)?;
        pick = Some(v.strip_prefix("hci").unwrap_or(v).parse().map_err(|_| format!("{v}: not an adapter (hci0, hci1...)"))?);
        args.drain(i..i + 2);
    }
    let say = |e: Error| e.to_string();
    let sock = match args.iter().position(|a| a == "--socket") {
        Some(i) => {
            let p = args.get(i + 1).ok_or(USAGE)?.clone();
            args.drain(i..i + 2);
            p
        }
        None => phai_bluetooth::serve::SOCKET.to_string(),
    };
    let sock = std::path::Path::new(&sock);
    let cmd = args.first().map(String::as_str).unwrap_or("list");
    if matches!(cmd, "help" | "--help" | "-h") {
        println!("{USAGE}");
        return Ok(());
    }
    if cmd == "serve" {
        return phai_bluetooth::serve::serve(sock, phai_bluetooth::daemon::Daemon::options());
    }
    if cmd == "ctl" {
        return ctl(sock, &args[1..].join(" "));
    }
    // the owner runs: it loaded the keys and set the adapters up; this command only looks and asks
    let opts = if phai_bluetooth::serve::running(sock) { Options { load_keys: false, bring_up: false, restore: false, ..Options::default() } } else { Options::default() };
    let mut bt = Bluetooth::open_with(opts).map_err(say)?;
    let arg = |n: usize| args.get(n).map(String::as_str);
    let on_off = |v: Option<&str>| match v {
        Some("on") => Ok(true),
        Some("off") => Ok(false),
        _ => Err(USAGE.to_string()),
    };
    let addr = |v: Option<&str>| -> Result<Address, String> {
        let v = v.ok_or(USAGE)?;
        Address::parse(v).ok_or(format!("{v}: not an address (AA:BB:CC:DD:EE:FF)"))
    };

    if cmd == "list" {
        let adapters = bt.adapters();
        if adapters.is_empty() {
            println!("no Bluetooth adapter");
            for s in bt.switches() {
                println!(
                    "rfkill {} ({}): {}",
                    s.id,
                    s.name,
                    if s.hard {
                        "blocked by a switch on the machine"
                    } else if s.soft {
                        "blocked by software"
                    } else {
                        "not blocked"
                    }
                );
            }
        }
        if let Some((v, r)) = bt.mgmt_version() {
            println!("mgmt {v}.{r}");
        }
        for a in adapters {
            println!(
                "{}  {}  \"{}\"  {}  Bluetooth {}  manufacturer {}  class 0x{:06x}{}",
                a.hci(),
                a.address,
                a.name,
                if a.powered() { "on" } else { "off" },
                a.version_name(),
                a.manufacturer,
                a.class,
                if a.scanning { "  scanning" } else { "" }
            );
            println!("      settings: {}", a.settings.names().join(" "));
            println!("      supports: {}", a.supported.names().join(" "));
            println!("      rfkill: {}", bt.blocked(a.index).english());
        }
        return Ok(());
    }

    let index = match pick {
        Some(i) if bt.adapter(i).is_some() => i,
        Some(i) => return Err(say(Error::NoAdapter(i))),
        None => bt.default_adapter().ok_or_else(|| say(Error::NoAdapter(phai_bluetooth::mgmt::INDEX_NONE)))?,
    };

    let line = |d: &phai_bluetooth::Device| {
        let mut state = vec![];
        if d.connected {
            state.push("connected");
        }
        if d.paired {
            state.push(if d.saved { "paired" } else { "paired (not kept)" });
        }
        if d.pairing {
            state.push("pairing");
        }
        format!(
            "{} {}  {:>4}  {:<9}  {:<15}  {:<18}  {}",
            if d.connected { "*" } else { " " },
            d.address,
            d.rssi.map(|r| r.to_string()).unwrap_or_default(),
            d.address_type().word(),
            d.kind.english(),
            state.join(", "),
            d.label()
        )
    };
    let print_devices = |bt: &Bluetooth| {
        let v = bt.devices(index);
        if v.is_empty() {
            println!("no devices");
        }
        for d in v {
            println!("{}", line(d));
        }
    };
    // events that are news on their own, as the console says them
    let tell = |bt: &Bluetooth, e: &Event| -> Option<String> {
        let name = |a: &Address| bt.device(index, *a).map(|d| d.label()).unwrap_or_else(|| a.to_string());
        Some(match e {
            Event::Failed(_, act, st) => format!("{} failed: {st} ({})", act.english(), st.thai()),
            Event::PairFailed(_, a, st) => format!("pairing {} failed: {st} ({})", name(a), st.thai()),
            Event::Paired(_, a) => format!("paired {}", name(a)),
            Event::Connected(_, a) => format!("connected {}", name(a)),
            Event::Disconnected(_, a, r) => format!("disconnected {}: {}", name(a), r.english()),
            Event::ConnectFailed(_, a, st) => format!("connecting {} failed: {st}", name(a)),
            Event::Forgotten(_, a) => format!("forgot {}", name(a)),
            Event::KeysNotSaved(_, a, why) => format!("{}'s keys not saved: {why}", name(a)),
            Event::AdapterRemoved(i) => format!("hci{i} removed"),
            Event::ControllerError(i, c) => format!("hci{i}: controller error 0x{c:02x}"),
            _ => return None,
        })
    };
    let run_until = |bt: &mut Bluetooth, max: Duration, mut f: Box<dyn FnMut(&mut Bluetooth, &Event) -> Result<bool, String> + '_>| -> Result<(), String> {
        let until = Instant::now() + max;
        while Instant::now() < until {
            for e in bt.wait(until.saturating_duration_since(Instant::now())).map_err(say)? {
                if let Some(s) = tell(bt, &e) {
                    println!("{s}");
                }
                if let Event::AdapterRemoved(i) = e {
                    if i == index {
                        return Err("the adapter was removed".into());
                    }
                }
                if f(bt, &e)? {
                    return Ok(());
                }
            }
        }
        Ok(())
    };
    // waits for the kernel's answers to what was just asked
    let settle = |bt: &mut Bluetooth| {
        let mut failed = None;
        let _ = run_until(
            bt,
            Duration::from_millis(1500),
            Box::new(|_, e| {
                if let Event::Failed(_, _, st) = e {
                    failed = Some(*st);
                }
                Ok(false)
            }),
        );
        failed.map_or(Ok(()), |st| Err(format!("{st}")))
    };

    match cmd {
        "power" => {
            bt.power(index, on_off(arg(1))?).map_err(say)?;
            settle(&mut bt)?;
            println!("hci{index}: {}", if bt.adapter(index).is_some_and(|a| a.powered()) { "on" } else { "off" });
        }
        "scan" => {
            let secs: u64 = arg(1).map(|s| s.parse().map_err(|_| USAGE.to_string())).transpose()?.unwrap_or(10);
            bt.scan(index, true).map_err(say)?;
            run_until(
                &mut bt,
                Duration::from_secs(secs),
                Box::new(|bt, e| {
                    if let Event::DeviceFound(_, a) = e {
                        if let Some(d) = bt.device(index, *a) {
                            println!("found {}", line(d));
                        }
                    }
                    Ok(false)
                }),
            )?;
            bt.scan(index, false).map_err(say)?;
            let _ = bt.wait(Duration::from_millis(300));
            println!();
            print_devices(&bt);
        }
        "devices" => print_devices(&bt),
        "pair" => {
            let a = addr(arg(1))?;
            match arg(2) {
                Some(t) => {
                    let t = AddressType::from_word(t).ok_or(USAGE)?;
                    bt.pair_as(index, a, t).map_err(say)?;
                }
                None => {
                    if bt.device(index, a).is_none() || bt.device(index, a).is_some_and(|d| d.last_seen == 0 && !d.paired) {
                        println!("looking for {a}...");
                        bt.scan(index, true).map_err(say)?;
                        run_until(&mut bt, Duration::from_secs(20), Box::new(|bt, _| Ok(bt.device(index, a).is_some_and(|d| d.last_seen > 0))))?;
                        bt.scan(index, false).map_err(say)?;
                    }
                    bt.pair(index, a).map_err(say)?;
                }
            }
            println!("pairing with {}...", bt.device(index, a).map(|d| d.label()).unwrap_or(a.to_string()));
            let mut result = Err(format!("{a}: no answer"));
            run_until(
                &mut bt,
                Duration::from_secs(150),
                Box::new(|bt, e| {
                    match e {
                        Event::Request(_, r) => {
                            let name = bt.device(index, r.address()).map(|d| d.label()).unwrap_or(r.address().to_string());
                            println!("{}", r.english(&name));
                            let ra = r.address();
                            let answer = || {
                                let mut s = String::new();
                                std::io::stdin().read_line(&mut s).map(|_| s.trim().to_string()).unwrap_or_default()
                            };
                            match r {
                                phai_bluetooth::Request::Confirm { .. } => {
                                    print!("yes or no: ");
                                    let _ = std::io::Write::flush(&mut std::io::stdout());
                                    let yes = matches!(answer().to_lowercase().as_str(), "y" | "yes");
                                    bt.confirm(index, ra, yes).map_err(say)?;
                                }
                                phai_bluetooth::Request::Passkey { .. } => {
                                    print!("passkey: ");
                                    let _ = std::io::Write::flush(&mut std::io::stdout());
                                    let k = answer().parse::<u32>().ok();
                                    bt.passkey(index, ra, k).map_err(say)?;
                                }
                                phai_bluetooth::Request::Pin { .. } => {
                                    print!("PIN: ");
                                    let _ = std::io::Write::flush(&mut std::io::stdout());
                                    let p = answer();
                                    bt.pin(index, ra, (!p.is_empty()).then_some(p.as_str())).map_err(say)?;
                                }
                                phai_bluetooth::Request::ShowPasskey { .. } => {}
                            }
                        }
                        Event::Paired(_, x) if *x == a || bt.device(index, a).is_none() => {
                            result = Ok(());
                            return Ok(true);
                        }
                        Event::PairFailed(_, x, st) if *x == a => {
                            result = Err(format!("{st}"));
                            return Ok(true);
                        }
                        _ => {}
                    }
                    Ok(false)
                }),
            )?;
            result?;
        }
        "forget" => {
            bt.forget(index, addr(arg(1))?).map_err(say)?;
            settle(&mut bt)?;
        }
        "disconnect" => {
            bt.disconnect(index, addr(arg(1))?).map_err(say)?;
            settle(&mut bt)?;
        }
        "name" => {
            let name = args[1..].join(" ");
            bt.set_name(index, &name).map_err(say)?;
            settle(&mut bt)?;
            println!("hci{index}: \"{}\"", bt.adapter(index).map(|a| a.name.clone()).unwrap_or_default());
        }
        "discoverable" => {
            let on = on_off(arg(1))?;
            let secs: u16 = arg(2).map(|s| s.parse().map_err(|_| USAGE.to_string())).transpose()?.unwrap_or(0);
            let mode = if !on { Discoverable::Off } else { Discoverable::General };
            bt.set_discoverable(index, mode, secs).map_err(say)?;
            settle(&mut bt)?;
        }
        "connectable" => {
            bt.set_connectable(index, on_off(arg(1))?).map_err(say)?;
            settle(&mut bt)?;
        }
        "bondable" => {
            bt.set_bondable(index, on_off(arg(1))?).map_err(say)?;
            settle(&mut bt)?;
        }
        "watch" => loop {
            for e in bt.wait(Duration::from_secs(3600)).map_err(say)? {
                match tell(&bt, &e) {
                    Some(s) => println!("{s}"),
                    None => println!("{e:?}"),
                }
            }
        },
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// One request to the running owner; its answer printed until `ok` or `error` (with `watch on`,
/// the events that follow, until stopped). Exits non-zero on `error`.
#[cfg(unix)]
fn ctl(sock: &std::path::Path, line: &str) -> Result<(), String> {
    use std::io::{BufRead, BufReader, Write};
    if line.trim().is_empty() || line.contains('\n') {
        return Err("ctl: one request, e.g. phai-bluetooth ctl devices".into());
    }
    let mut s = std::os::unix::net::UnixStream::connect(sock).map_err(|e| format!("{}: {e} (is phai-bluetooth serve running?)", sock.display()))?;
    s.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())?;
    let watching = line.split_whitespace().collect::<Vec<_>>() == ["watch", "on"];
    let mut done = false;
    for l in BufReader::new(s).lines() {
        let l = l.map_err(|e| e.to_string())?;
        println!("{l}");
        if l.starts_with("error ") && !done {
            return Err("the request was refused".into());
        }
        if l == "ok" {
            done = true;
            if !watching {
                return Ok(());
            }
        }
    }
    Ok(())
}
