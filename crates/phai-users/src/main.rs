//! `phai-users`, ผู้ใช้: the people of this Phai Desktop, and adding one (blueprint: ตั้งค่า ...
//! ผู้ใช้). Its window is a Phai Studio form (users.phf), run by phai-app. phai-display starts it
//! as root after the owner's password (ask_owner), as it does เทอร์มินัลผู้ดูแล.
//!
//! `phai-users --picture OUT.png [--choose N]` draws the window to a PNG (on Windows too).

mod users;
mod users_ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_else(|_| "tester:x:1000:1000:ไผ่ทดสอบ:/home/tester:/bin/sh\nnoi:x:1001:1001:น้อย:/home/noi:/bin/sh\n".into());
    // a Server's example on Windows: the database through SSH open to noi (its group there)
    let group = std::fs::read_to_string("/etc/group").unwrap_or_else(|_| "wheel:x:10:root,tester\nphai-sql-ssh:x:108:noi\n".into());
    let mut u = users::Users::new(&passwd, &group);
    // --choose N: person N chosen (a picture of the box under the list)
    if let Some(i) = args.iter().position(|a| a == "--choose").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()) {
        u.choose(i);
    }
    if let Some(out) = args.iter().position(|a| a == "--picture").and_then(|i| args.get(i + 1)) {
        let pic = phai_ui::drawn::picture_scaled(&mut u, None);
        if let Err(e) = phai_ui::drawn::save_png(&pic, std::path::Path::new(out)) {
            eprintln!("phai-users: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    #[cfg(unix)]
    if let Err(e) = phai_ui::drawn::run("ผู้ใช้ไผ่ · Phai Users", "phai-users", &mut u) {
        eprintln!("phai-users: {e}");
        std::process::exit(1);
    }
}
