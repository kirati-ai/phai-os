//! `phai-roles`: the management programs of Phai Server's roles (blueprint 7.1 decision 50: "ทุก
//! โปรแกรม มี หน้าต่างและเป็นโปรแกรมจัดการของตัวเอง"). Each role's program is its own window from a
//! Phai Studio form, run by phai-app, named as people know it:
//! - `phai-roles dhcp`: **Phai DHCP** (dhcp.phf), แจกที่อยู่ IP (`phai-dhcp serve`);
//! - `phai-roles dns`: **Phai DNS** (dns.phf), ชื่อเครื่องในออฟฟิศ (`phai-dns serve`);
//! - `phai-roles web`: **Phai Web** (web.phf), เว็บเซิร์ฟเวอร์ (`phai-web serve`, docs/web.md);
//! - `phai-roles sql`: **Phai SQL** (sql.phf), เซิร์ฟเวอร์ฐานข้อมูล (`phai-sql-server`, docs/sql.md);
//! - `phai-roles net`: **Phai Network** (net.phf), the server's network cards, each from DHCP or
//!   fixed (phaid's `net-set`): the LAN card the DHCP role serves on gets its fixed address here.
//!
//! One file for all of them: each alone would carry the same drawing and fonts (3 MB), and the
//! Server has more roles to come (web, database, mail...). จัดการเซิร์ฟเวอร์ and the Server's
//! programs start them as root after the owner's password: they write the roles' settings in
//! /etc/phai.
//!
//! `phai-roles ROLE --picture OUT.png [--scale 2]` draws the window to a PNG (on Windows: an
//! example office).

mod dhcp;
mod dhcp_ui;
mod dns;
mod dns_ui;
mod net;
mod net_ui;
mod sql;
mod sql_ui;
mod web;
mod web_ui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    let role = args.first().map(String::as_str).unwrap_or("");
    let r = match role {
        "dhcp" => {
            #[cfg(unix)]
            let (seen, real) = (dhcp::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (dhcp::Seen::example(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()), false);
            show(&mut dhcp::Dhcp::new(seen, real), "Phai DHCP", "phai-dhcp", after("--picture"), after("--scale"))
        }
        "dns" => {
            #[cfg(unix)]
            let (seen, real) = (dns::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (dns::Seen::example(), false);
            show(&mut dns::Dns::new(seen, real), "Phai DNS", "phai-dns", after("--picture"), after("--scale"))
        }
        "web" => {
            #[cfg(unix)]
            let (seen, real) = (web::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (web::Seen::example(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64 / 86400), false);
            show(&mut web::Web::new(seen, real), "Phai Web", "phai-web", after("--picture"), after("--scale"))
        }
        "sql" => {
            #[cfg(unix)]
            let (seen, real) = (sql::Seen::read(&mut sql::Counts::new()), true);
            #[cfg(not(unix))]
            let (seen, real) = (sql::Seen::example(), false);
            show(&mut sql::Sql::new(seen, real), "Phai SQL", "phai-sql", after("--picture"), after("--scale"))
        }
        "net" => {
            #[cfg(unix)]
            let (seen, real) = (net::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (net::Seen::example(), false);
            show(&mut net::Net::new(seen, real), "Phai Network", "phai-network", after("--picture"), after("--scale"))
        }
        _ => Err("usage: phai-roles dhcp|dns|web|sql|net [--picture OUT.png [--scale 2]]".to_string()),
    };
    if let Err(e) = r {
        eprintln!("phai-roles: {e}");
        std::process::exit(1);
    }
}

/// The window opened (on Phai's screen), or drawn to a picture.
fn show(prog: &mut dyn phai_app::Program, title: &str, app_id: &str, picture: Option<String>, scale: Option<String>) -> Result<(), String> {
    if let Some(out) = picture {
        if let Some(s) = scale.and_then(|s| s.parse::<f32>().ok()) {
            phai_app::set_scale(s);
        }
        let pic = phai_app::picture_scaled(prog, None);
        return phai_app::save_png(&pic, std::path::Path::new(&out)).map_err(|e| format!("{out}: {e}"));
    }
    #[cfg(unix)]
    return phai_app::run(title, app_id, prog).map_err(|e| e.to_string());
    #[cfg(not(unix))]
    {
        let _ = (title, app_id);
        Err("the windows open on Phai Server; --picture draws one here".into())
    }
}
