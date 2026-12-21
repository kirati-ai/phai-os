//! `phai-roles`: the management programs of Phai Server's roles (blueprint 7.1 decision 50: "ทุก
//! โปรแกรม มี หน้าต่างและเป็นโปรแกรมจัดการของตัวเอง"). Each role's program is its own window from a
//! Phai Studio form, run by phai-app, named as people know it:
//! - `phai-roles dhcp`: **Phai DHCP** (dhcp.phf), แจกที่อยู่ IP (`phai-dhcp serve`);
//! - `phai-roles dns`: **Phai DNS** (dns.phf), ชื่อเครื่องในออฟฟิศ (`phai-dns serve`);
//! - `phai-roles web`: **Phai Web** (web.phf), เว็บเซิร์ฟเวอร์ (`phai-web serve`, docs/web.md);
//! - `phai-roles sql`: **Phai SQL** (sql.phf), เซิร์ฟเวอร์ฐานข้อมูล (`phai-sql-server`, docs/sql.md);
//! - `phai-roles mail`: **Phai Mail** (mail.phf), อีเมลของออฟฟิศ (`phai-mail-server serve`, docs/mail.md);
//! - `phai-roles vpn`: **Phai VPN** (vpn.phf), ทางเข้าออฟฟิศ (`phai-vpn serve`, docs/vpn.md วพ4);
//! - `phai-roles print`: **Phai Print** (print.phf), งานพิมพ์ของออฟฟิศ (`phai-print serve`, blueprint 10.2 พม4);
//! - `phai-roles desk`: **Phai Desk Centre** (desk.phf), ศูนย์รีโมทไผ่: Phai Desk's relay (`phai-desk-relay`);
//! - `phai-roles dir`: **Phai Directory** (phai-admin's people.phf, the page /phai/people's form,
//!   scrolled in its window), the office's people, groups, policies and shared folders' rights;
//! - `phai-roles cron`: **Phai Schedule** (cron.phf), the jobs run at their times (phai-cron);
//! - `phai-roles ssh`: **Phai SSH** (ssh.phf), who may come in by SSH and how (sshd_config);
//! - `phai-roles time`: **Phai Clock** (time.phf), the clock kept by phai-ntp and the servers it asks;
//! - `phai-roles fw`: **Phai Firewall** (fw.phf), the ports open to the network (`phai-fw apply`);
//! - `phai-roles net`: **Phai Network** (net.phf), the server's network cards, each from DHCP or
//!   fixed (phaid's `net-set`): the LAN card the DHCP role serves on gets its fixed address here.
//!
//! One file for all of them: each alone would carry the same drawing and fonts (3 MB), and the
//! Server has more roles to come (web, database, mail...). จัดการเซิร์ฟเวอร์ and the Server's
//! programs start them as root after the owner's password: they write the roles' settings in
//! /etc/phai.
//!
//! `phai-roles ROLE --picture OUT.png [--scale 2]` draws the window to a PNG (on Windows: an
//! example office); Phai SQL's other pages with `--page 2..5`; Phai VPN with a
//! device just added for a person with `--add LOGIN` (its file and QR shown). `phai-roles sql --backup nightly`
//! copies the databases (the night's job, no window).

mod cert;
mod dir;
mod cert_ui;
mod desk;
mod desk_ui;
mod dhcp;
mod dhcp_ui;
mod dns;
mod dns_ui;
mod fw;
mod fw_ui;
mod time;
mod time_ui;
mod ssh;
mod ssh_ui;
mod cron;
mod cron_ui;
mod mail;
mod mail_ui;
mod net;
mod net_ui;
mod print;
mod print_ui;
mod sql;
mod sql_data;
mod sql_ui;
mod vpn;
mod vpn_ui;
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
            show(&mut dhcp::Dhcp::new(seen, real), "แจกที่อยู่ไผ่ · Phai DHCP", "phai-dhcp", after("--picture"), after("--scale"))
        }
        "dns" => {
            #[cfg(unix)]
            let (seen, real) = (dns::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (dns::Seen::example(), false);
            show(&mut dns::Dns::new(seen, real), "ชื่อเครื่องไผ่ · Phai DNS", "phai-dns", after("--picture"), after("--scale"))
        }
        "web" => {
            #[cfg(unix)]
            let (seen, real) = (web::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (web::Seen::example(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64 / 86400), false);
            show(&mut web::Web::new(seen, real), "เว็บเซิร์ฟเวอร์ไผ่ · Phai Web", "phai-web", after("--picture"), after("--scale"))
        }
        // the night's copies of the databases (/etc/periodic/daily/phai-sql): no window
        // a sealed copy opened by hand in a rescue (sql_data's head)
        "sql" if args.iter().any(|a| a == "--open-copy") => {
            let i = args.iter().position(|a| a == "--open-copy").unwrap_or(0);
            match (args.get(i + 1), args.get(i + 2)) {
                (Some(f), Some(o)) if !f.starts_with("--") && !o.starts_with("--") => std::process::exit(sql_data::open_copy_command(f, o, args.iter().any(|a| a == "--recovery"))),
                _ => {
                    eprintln!("usage: phai-roles sql --open-copy FILE.phdb.sealed OUT.phdb [--recovery]");
                    std::process::exit(2)
                }
            }
        }
        "sql" if args.iter().any(|a| a == "--backup") => std::process::exit(sql_data::backup_command(after("--backup").as_deref().unwrap_or(""))),
        "sql" => {
            #[cfg(unix)]
            let (seen, real) = (sql::Seen::read(&mut sql::Counts::new()), true);
            #[cfg(not(unix))]
            let (seen, real) = (sql::Seen::example(), false);
            let mut w = sql::Sql::new(seen, real);
            // a picture of another page: --page 1..5
            if let Some(p) = after("--page").and_then(|p| p.parse::<usize>().ok()) {
                w.go(p.saturating_sub(1));
            }
            show(&mut w, "ฐานข้อมูลไผ่ · Phai SQL", "phai-sql", after("--picture"), after("--scale"))
        }
        "mail" => {
            #[cfg(unix)]
            let (seen, real) = (mail::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (mail::Seen::example(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()), false);
            show(&mut mail::Mail::new(seen, real), "จดหมายไผ่ · Phai Mail", "phai-mail-server", after("--picture"), after("--scale"))
        }
        "vpn" => {
            #[cfg(unix)]
            let (seen, real) = (vpn::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (vpn::Seen::example(), false);
            let mut w = vpn::Vpn::new(seen, real);
            // a device added for LOGIN first, as the button does: the picture shows its file and QR
            if let Some(login) = after("--add") {
                w.add_for(&login);
            }
            show(&mut w, "ทางเข้าออฟฟิศ · Phai VPN", "phai-vpn", after("--picture"), after("--scale"))
        }
        "print" => {
            #[cfg(unix)]
            let (seen, real) = (print::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (print::Seen::example(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs()), false);
            let mut w = print::Print::new(seen, real);
            // the buttons with their confirm words (the longest), for a picture
            if args.iter().any(|a| a == "--confirm") {
                w.confirming();
            }
            show(&mut w, "งานพิมพ์ไผ่ · Phai Print", "phai-print", after("--picture"), after("--scale"))
        }
        "desk" => {
            #[cfg(unix)]
            let (seen, real) = (desk::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (desk::Seen::example(), false);
            show(&mut desk::Desk::new(seen, real), "ศูนย์รีโมทไผ่ · Phai Desk Centre", "phai-desk-centre", after("--picture"), after("--scale"))
        }
        "cert" => {
            #[cfg(unix)]
            let (seen, real) = (cert::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (cert::Seen::example(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs() as i64), false);
            let mut w = cert::Cert::new(seen, real);
            if let Some(p) = after("--phase") {
                w.at_phase(&p);
            }
            if args.iter().any(|a| a == "--confirm") {
                w.confirming();
            }
            show(&mut w, "ใบรับรองไผ่ · Phai Certificates", "phai-certificates", after("--picture"), after("--scale"))
        }
        "net" => {
            #[cfg(unix)]
            let (seen, real) = (net::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (net::Seen::example(), false);
            show(&mut net::Net::new(seen, real), "เครือข่ายไผ่ · Phai Network", "phai-network", after("--picture"), after("--scale"))
        }
        "fw" => {
            #[cfg(unix)]
            let (seen, real) = (fw::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (fw::Seen::example(), false);
            let mut w = fw::Fw::new(seen, real);
            // a port being typed, for a picture
            if let Some(p) = after("--typing") {
                w.typing(&p, "โปรแกรมบัญชีของร้าน");
            }
            show(&mut w, "ไฟร์วอลล์ไผ่ · Phai Firewall", "phai-firewall", after("--picture"), after("--scale"))
        }
        "time" => {
            #[cfg(unix)]
            let (seen, real) = (time::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (time::Seen::example(), false);
            let mut w = time::Time::new(seen, real);
            if let Some(s) = after("--typing") {
                w.typing(&s);
            }
            show(&mut w, "นาฬิกาไผ่ · Phai Clock", "phai-clock", after("--picture"), after("--scale"))
        }
        "ssh" => {
            #[cfg(unix)]
            let (seen, real) = (ssh::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (ssh::Seen::example(), false);
            let mut w = ssh::Ssh::new(seen, real);
            show(&mut w, "รีโมทคำสั่งไผ่ · Phai SSH", "phai-ssh", after("--picture"), after("--scale"))
        }
        "cron" => {
            #[cfg(unix)]
            let (seen, real) = (cron::Seen::read(), true);
            #[cfg(not(unix))]
            let (seen, real) = (cron::Seen::example(), false);
            let mut w = cron::Cron::new(seen, real);
            if let Some(c) = after("--typing") {
                w.typing("02:30", &c, "สำรองข้อมูลร้านทุกคืน");
            }
            show(&mut w, "ตั้งเวลาไผ่ · Phai Schedule", "phai-schedule", after("--picture"), after("--scale"))
        }
        "dir" => {
            #[cfg(unix)]
            let mut w = dir::Dir::phaid();
            #[cfg(not(unix))]
            let mut w = dir::Dir::here(dir::example());
            if let Some(y) = after("--scrolled").and_then(|y| y.parse().ok()) {
                w.scroll(y);
            }
            show(&mut w, "ไดเรกทอรีไผ่ · Phai Directory", "phai-directory", after("--picture"), after("--scale"))
        }
        _ => Err("usage: phai-roles dhcp|dns|web|sql|mail|vpn|print|desk|cert|net|fw|time|ssh|cron|dir [--picture OUT.png [--scale 2]]".to_string()),
    };
    if let Err(e) = r {
        eprintln!("phai-roles: {e}");
        std::process::exit(1);
    }
}

/// The window opened (on Phai's screen), or drawn to a picture.
fn show(prog: &mut dyn phai_ui::drawn::Program, title: &str, app_id: &str, picture: Option<String>, scale: Option<String>) -> Result<(), String> {
    if let Some(out) = picture {
        if let Some(s) = scale.and_then(|s| s.parse::<f32>().ok()) {
            phai_ui::drawn::set_scale(s);
        }
        let pic = phai_ui::drawn::picture_scaled(prog, None);
        return phai_ui::drawn::save_png(&pic, std::path::Path::new(&out)).map_err(|e| format!("{out}: {e}"));
    }
    #[cfg(unix)]
    return phai_ui::drawn::run(title, app_id, prog).map_err(|e| e.to_string());
    #[cfg(not(unix))]
    {
        let _ = (title, app_id);
        Err("the windows open on Phai Server; --picture draws one here".into())
    }
}
