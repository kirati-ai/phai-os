//! `phai-wifi`: Wi-Fi from the console (English, as Phai's console text is; แผงควบคุม > เครือข่าย
//! is the page people use).
//!
//!   phai-wifi status        each device: its state and network
//!   phai-wifi list          the networks in range, strongest first
//!   phai-wifi scan          look again, then list
//!   phai-wifi join NAME     join; the password, when one is needed, is read from the first line
//!                           of standard input (never an argument: ps shows those)
//!   phai-wifi leave         leave the network
//!   phai-wifi forget NAME   forget a network's password
//!   phai-wifi on | off      the device on or off
//!   phai-wifi watch         the phai-wifi service: phai-dhcp on every Wi-Fi interface and every
//!                           cabled card /etc/network/interfaces does not name (the Desktop's;
//!                           on the Server radios only), one plugged in later too; iwd started again when it lost one (lib's Watch, cabled)

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-wifi: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
fn run(_: &[String]) -> Result<(), String> {
    Err("phai-wifi runs on Linux".into())
}

/// `phai-wifi watch`: runs until stopped (supervise-daemon), one look every 2 s.
#[cfg(unix)]
fn watch() -> Result<(), String> {
    use phai_wifi::kernel::{Auto, Do, Door};
    use phai_wifi::{cabled, wireless_ifaces, Act, Watch, Wifi};
    let mut auto = Auto::default();
    let started = std::time::Instant::now();
    let mut w = Watch::default();
    let server = phai_sys::edition(std::fs::read_to_string("/etc/phai-release").ok().as_deref()) == "server";
    let mut bus: Option<Wifi> = None;
    let running = |i: &str| {
        std::fs::read_to_string(format!("/run/phai-dhcp.{i}.pid")).ok().and_then(|p| p.trim().parse::<u32>().ok()).is_some_and(|p| std::path::Path::new(&format!("/proc/{p}")).exists())
    };
    loop {
        let sys = wireless_ifaces();
        let file = phai_sys::ifaces::read(&std::fs::read_to_string("/etc/network/interfaces").unwrap_or_default());
        // on the Server a card /etc/network/interfaces does not name is the person in charge's to set
        // (จัดการเซิร์ฟเวอร์ไผ่ > เครือข่าย), as before Wi-Fi came to it: only the radios are watched there
        let wired = if server { Vec::new() } else { cabled(&phai_sys::ifaces::cards(), &file, |n| std::path::Path::new(&format!("/sys/class/net/{n}/master")).exists()) };
        if bus.is_none() {
            bus = Wifi::open().ok();
        }
        let iwd: Option<Vec<String>> = match bus.as_mut().map(|b| b.look()) {
            Some(Ok((st, _))) => Some(st.into_iter().map(|s| s.iface).collect()),
            // the bus or iwd gone: open again next time
            _ => {
                bus = None;
                None
            }
        };
        let number = |i: &String| Some((i.clone(), std::fs::read_to_string(format!("/sys/class/net/{i}/ifindex")).ok()?.trim().parse().ok()?));
        w.numbers(sys.iter().chain(&wired).filter_map(number).collect());
        // a Wi-Fi card with a fixed address has no client to run: its setting must be on it
        let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
        let settled = |i: &str| match file.iter().find(|s| s.card == i).and_then(|s| s.way.as_ref()) {
            Some(way @ phai_sys::ifaces::Way::Fixed { .. }) => {
                let index = number(&i.to_string()).map_or(0, |n| n.1);
                phai_sys::ifaces::in_place(way, i, index, &std::fs::read_to_string(phai_sys::ifaces::fixed_note(i)).unwrap_or_default(), &routes)
            }
            _ => running(i),
        };
        for a in w.look(&sys, &wired, iwd.as_deref(), settled, started.elapsed().as_secs()) {
            match a {
                Act::Dhcp(i) => {
                    println!("phai-wifi: phai-dhcp on {i}");
                    // in the background: it waits for the link, and the network may come later
                    let _ = std::process::Command::new("/usr/local/bin/phai-dhcp").args(["start", &i]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
                }
                Act::RestartIwd => {
                    let has = iwd.as_deref().unwrap_or_default();
                    let lost: Vec<&String> = sys.iter().filter(|i| !has.contains(i)).collect();
                    println!("phai-wifi: iwd {} {lost:?}; starting iwd again", if iwd.is_some() { "lost" } else { "is not running, with" });
                    let _ = std::process::Command::new("/usr/local/bin/phai-rc").args(["run", "/etc/init.d/iwd", "restart"]).stdout(std::process::Stdio::null()).status();
                    bus = None;
                }
            }
        }
        // Phai Kernel's own: a remembered network joined once the machine is on (iwd does so itself)
        if Door::there() {
            if Door::was_turned_on() {
                auto.again();
            }
            match Door::state().map(|s| auto.look(&s, Door::known, started.elapsed().as_secs())) {
                Ok(Do::Scan) => _ = Door::order(b"scan\n"),
                Ok(Do::Join(name)) => {
                    println!("phai-wifi: joining a remembered network");
                    // joining takes seconds: the cables are watched meanwhile
                    std::thread::spawn(move || {
                        if let Err(e) = Door::join(&name, "psk", None) {
                            println!("phai-wifi: not joined: {e}");
                        }
                    });
                }
                _ => {}
            }
        }
        // the children phai-dhcp start leaves behind are reaped (it forks its own daemon)
        while reap() {}
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
}

#[cfg(unix)]
fn reap() -> bool {
    extern "C" {
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
    }
    let mut st = 0;
    // SAFETY: waitpid(2) on any child, WNOHANG (1); `st` is a valid int.
    unsafe { waitpid(-1, &mut st, 1) > 0 }
}

#[cfg(unix)]
fn run(args: &[String]) -> Result<(), String> {
    use phai_wifi::{Net, Station, Wifi};
    if args.first().map(String::as_str) == Some("watch") {
        return watch();
    }
    let mut w = Wifi::open().map_err(|e| e.to_string())?;
    let (st, nets) = w.look().map_err(|e| e.to_string())?;
    let first = || st.first().cloned().ok_or_else(|| "no Wi-Fi device".to_string());
    let find = |name: &str| -> Result<Net, String> { nets.iter().find(|n| n.name == name).cloned().ok_or_else(|| format!("{name}: not in range (phai-wifi scan)")) };
    let list = |nets: &[Net]| {
        for n in nets {
            println!("{} {:>4} {:<6} {}{}", if n.connected { "*" } else { " " }, n.dbm.map(|d| d.to_string()).unwrap_or_default(), n.kind, n.name, if n.known.is_some() { "  (known)" } else { "" });
        }
    };
    let status = |st: &[Station]| {
        for s in st {
            let on = st.iter().find(|x| x.path == s.path).and_then(|x| x.connected.clone()).and_then(|p| nets.iter().find(|n| n.path == p)).map(|n| format!(" {}", n.name)).unwrap_or_default();
            println!("{}: {}{}{}", s.iface, s.state, on, if s.scanning { " (scanning)" } else { "" });
        }
    };
    match args.first().map(String::as_str) {
        Some("status") | None => {
            if st.is_empty() {
                println!("no Wi-Fi device");
            }
            status(&st);
        }
        Some("list") => list(&nets),
        Some("scan") => {
            let s = first()?;
            w.scan(&s).map_err(|e| e.to_string())?;
            // a scan takes a few seconds; its end is Scanning going false
            for _ in 0..100 {
                std::thread::sleep(std::time::Duration::from_millis(100));
                let (st2, _) = w.look().map_err(|e| e.to_string())?;
                if st2.iter().all(|x| !x.scanning) {
                    break;
                }
            }
            let (_, nets) = w.look().map_err(|e| e.to_string())?;
            list(&nets);
        }
        Some("join") => {
            let n = find(args.get(1).ok_or("join NAME")?)?;
            let pass = if n.kind == "psk" {
                let mut line = String::new();
                std::io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
                let p = line.trim_end_matches(['\r', '\n']).to_string();
                (!p.is_empty()).then_some(p)
            } else {
                None
            };
            w.join(&n, pass.as_deref()).map_err(|e| e.to_string())?;
            println!("joined {}", n.name);
        }
        Some("leave") => w.leave(&first()?).map_err(|e| e.to_string())?,
        Some("forget") => w.forget(&find(args.get(1).ok_or("forget NAME")?)?).map_err(|e| e.to_string())?,
        Some(on @ ("on" | "off")) => w.power(&first()?, on == "on").map_err(|e| e.to_string())?,
        Some(x) => return Err(format!("{x}? usage: phai-wifi status | list | scan | join NAME | leave | forget NAME | on | off | watch")),
    }
    Ok(())
}
