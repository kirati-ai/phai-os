//! Ask the system bus something and print the reply: `ask DEST PATH IFACE MEMBER [ARG...]` (each
//! ARG a string). `ask --save DIR` instead keeps the messages dbus-daemon sends for a few of its
//! own methods (NameAcquired, ListNames, GetId), byte for byte, for the tests in tests/daemon/.

#[cfg(unix)]
fn main() {
    use phai_dbus::{Bus, Message, Value};
    use std::time::{Duration, Instant};
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut bus = Bus::system().unwrap_or_else(|e| {
        eprintln!("ask: {e}");
        std::process::exit(1)
    });
    if args.first().map(String::as_str) == Some("--save") {
        let dir = args.get(1).expect("--save DIR");
        std::fs::create_dir_all(dir).unwrap();
        let d = "org.freedesktop.DBus";
        let mut n = 0;
        for member in ["ListNames", "GetId"] {
            let serial = bus.send(Message::call(d, "/org/freedesktop/DBus", d, member, vec![])).unwrap();
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let raw = bus.next_raw(deadline).unwrap();
                let m = Message::decode(&raw).unwrap();
                n += 1;
                let name = format!("{dir}/{n:02}-{}.bin", m.member.clone().unwrap_or_else(|| member.to_string()));
                std::fs::write(&name, &raw).unwrap();
                println!("{name}: {m:?}");
                if m.reply_serial == Some(serial) {
                    break;
                }
            }
        }
        return;
    }
    if args.len() < 4 {
        eprintln!("usage: ask DEST PATH IFACE MEMBER [ARG...] | ask --save DIR");
        std::process::exit(2);
    }
    let rest = args[4..].iter().map(|a| Value::str(a)).collect();
    match bus.call(&args[0], &args[1], &args[2], &args[3], rest) {
        Ok(v) => println!("{v:#?}"),
        Err(e) => {
            eprintln!("ask: {e}");
            std::process::exit(1)
        }
    }
}

#[cfg(not(unix))]
fn main() {
    eprintln!("ask runs on Linux");
}
