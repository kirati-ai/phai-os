//! `phai-usb`, ทำ USB ไผ่ · Phai USB: Phai's install stick made with one button (docs/phai-usb.md). Its window is a Phai Studio
//! form (usb.phf); phai-stick finds, writes and reads back.
//!
//! `phai-usb --picture OUT.png [none|two|ask|work|done|bad|about] [--scale 2] [--en]` draws the window as it is then.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod find;
mod job;
mod language;
mod usb;
mod usb_ui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        Some(job::FLAG) => {
            let ok = args.get(2).and_then(|w| job::Job::read(w)).is_some_and(|(j, port, key)| job::second(port, &key, |tell| job::work(&j, tell)).is_ok());
            std::process::exit(i32::from(!ok));
        }
        Some("--picture") => picture(&args),
        _ => {
            language::set_english(!language::thai_here());
            if let Err(e) = phai_ui::drawn::run(usb_ui::FORM.title, "phai-usb", &mut usb::Usb::new(true)) {
                eprintln!("phai-usb: {e}");
                std::process::exit(1);
            }
        }
    }
}

fn picture(args: &[String]) {
    use phai_stick::{image::Edition, Disk, Step};
    use phai_ui::drawn::Program;
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let out = args.get(2).cloned().unwrap_or_else(|| "phai-usb.png".into());
    if let Some(s) = after("--scale").and_then(|s| s.parse().ok()) {
        phai_ui::drawn::set_scale(s);
    }
    language::set_english(args.iter().any(|a| a == "--en"));
    let state = args.get(3).map_or("", String::as_str);
    let stick = |n: u32, name: &str, bytes| Disk { path: n.to_string(), name: name.into(), serial: n.to_string(), bytes, sector: 512, usb: true, removable: true, read_only: false, system: false, volumes: vec![format!("{}:\\", char::from(b'D' + n as u8))] };
    let mut u = usb::Usb::new(false);
    if state != "none" {
        u.hear(find::News::Images(vec![find::Found { path: "a.iso".into(), edition: Edition::Desktop, version: "1.0.1-preview".into(), bytes: 1_602_748_416 }]));
    }
    let mut disks = vec![stick(1, "USB SanDisk 3.2Gen1", 61_965_598_720)];
    match state {
        "none" => disks.clear(),
        "two" => disks.push(stick(2, "Kingston DataTraveler 3.0", 31_000_000_000)),
        _ => {}
    }
    u.hear(find::News::Disks(disks));
    match state {
        "ask" => u.clicked(usb_ui::FORM.get("make").unwrap()),
        "about" => u.clicked(usb_ui::FORM.get("about").unwrap()),
        "work" => u.told(job::Told::Step(Step::Writing, 72, 100)),
        "done" => u.told(job::Told::Done(true)),
        "bad" => u.told(job::Told::Failed(job::thai(&phai_stick::Error::Differs(0)))),
        _ => {}
    }
    let c = phai_ui::drawn::picture_scaled(&mut u, None);
    if let Err(e) = phai_ui::drawn::save_png(&c, std::path::Path::new(&out)) {
        eprintln!("phai-usb: {out}: {e}");
        std::process::exit(1);
    }
}
