//! `phai-keys`, กุญแจ SSH ไผ่ (the owner, 2026-12-15: "มันต้องมี สร้างคีย์สำหรับ ssh ใช่ไหม"): the
//! person's own SSH key made and copied, and the keys that may log in as them. Its window is a Phai
//! Studio form (keys.phf), run by phai-app. Run as root (phai-display asks for the owner's password
//! first, from จัดการเซิร์ฟเวอร์ and the program panel's กุญแจ SSH ผู้ดูแล): root's keys.
//!
//! `phai-keys --picture OUT.png [--home DIR] [--make] [--scale 2]` draws the window to a PNG (on Windows too).

mod keys;
mod keys_ui;
mod store;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    if let Some(k) = after("--scale").and_then(|s| s.parse::<f32>().ok()) {
        phai_ui::drawn::set_scale(k);
    }
    // --make: the pair made before the window is drawn (to see it made; the button does the same)
    let make = args.iter().any(|a| a == "--make");
    let home = after("--home").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(PathBuf::from)).or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("/root"));
    let login = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")).or_else(|_| std::env::var("USERNAME")).unwrap_or_else(|_| "root".into());
    // root runs it with HOME=/root (phai-display's owner path); its login is root whatever USER says
    let login = if home == PathBuf::from("/root") { "root".to_string() } else { login };
    let host = std::fs::read_to_string("/etc/hostname").map(|h| h.trim().to_string()).ok().filter(|h| !h.is_empty()).unwrap_or_else(|| "phai".into());
    let mut k = keys::Keys::open(home, &login, &host);
    if make {
        k.make_now();
    }
    if let Some(out) = after("--picture") {
        let pic = phai_ui::drawn::picture_scaled(&mut k, None);
        if let Err(e) = phai_ui::drawn::save_png(&pic, std::path::Path::new(&out)) {
            eprintln!("phai-keys: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(unix)]
    if let Err(e) = phai_ui::drawn::run("กุญแจ SSH ไผ่ · Phai SSH Keys", "phai-keys", &mut k) {
        eprintln!("phai-keys: {e}");
        std::process::exit(1);
    }
}
