//! เพิ่มบริการ (docs/smb.md ส6): the standard services จัดการเซิร์ฟเวอร์ turns on and off through
//! phaid, by a name of [`ROLES`] only (never any service a request names). On: the service's name
//! linked into the default runlevel (as phai-rc's `rc-update add` links one, docs/services.md 4.3)
//! and `phai-init reload` starts it; off: the link removed and the same reload stops it.

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use std::path::Path;

/// (what จัดการเซิร์ฟเวอร์ asks for, the service's file in /etc/phai/services)
pub const ROLES: [(&str, &str); 9] = [("files", "phai-smb"), ("dhcp", "phai-dhcp-server"), ("dns", "phai-dns"), ("web", "phai-web"), ("sql", "phai-sql"), ("mail", "phai-mail-server"), ("vpn", "phai-vpn"), ("print", "phai-print"), ("desk", "phai-desk-relay")];

/// The shared folders' service is turned on (phaid's mDNS announces `_smb._tcp` while it is).
#[cfg_attr(not(unix), allow(dead_code))]
pub const SMB_ON: &str = "/etc/runlevels/default/phai-smb";

/// Is the shared folders' service turned on? The link itself is looked at: it points where
/// rc-update points (/etc/init.d), which on Phai need not exist, so `exists()` would say no.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn smb_on() -> bool {
    std::fs::symlink_metadata(SMB_ON).is_ok()
}

/// Is the print role turned on? (phaid's mDNS announces the office's printers while it is.)
#[cfg_attr(not(unix), allow(dead_code))]
pub fn print_on() -> bool {
    std::fs::symlink_metadata(Path::new(RUNLEVEL).join("phai-print")).is_ok()
}

/// Is the VPN role turned on?
#[cfg_attr(not(unix), allow(dead_code))]
pub fn vpn_on() -> bool {
    std::fs::symlink_metadata(Path::new(RUNLEVEL).join("phai-vpn")).is_ok()
}

const SERVICES: &str = "/etc/phai/services";
const RUNLEVEL: &str = "/etc/runlevels/default";

#[cfg_attr(not(unix), allow(dead_code))]
/// `services` (each role and whether it is on), `service-on` / `service-off` with `name`.
pub fn command(req: &Request) -> Result<Value, Fault> {
    if req.cmd == "services" {
        let mut list: Vec<Value> = ROLES.iter().map(|(role, svc)| {
            let on = std::fs::symlink_metadata(Path::new(RUNLEVEL).join(svc)).is_ok();
            // a role whose program is not on this machine (a CD built before it came) is not offered
            let here = Path::new(SERVICES).join(svc).is_file() && program_here(role);
            Value::object([("name", Value::from(*role)), ("service", Value::from(*svc)), ("on", Value::from(on)), ("here", Value::from(here))])
        }).collect();
        // Firefox ESR and LibreOffice for now: packages put on and taken off, no service of their own
        list.push(crate::apps::row());
        return Ok(Value::object([("services", Value::Array(list))]));
    }
    let on = req.cmd == "service-on";
    let name = crate::text_arg(req, "name").unwrap_or_default();
    if name == crate::apps::NAME {
        return crate::apps::switch(on).map_err(|e| Fault::new(Code::Failed, e));
    }
    let Some((role, svc)) = ROLES.iter().find(|(r, _)| *r == name) else {
        let known: Vec<&str> = ROLES.iter().map(|r| r.0).chain([crate::apps::NAME]).collect();
        return Err(Fault::new(Code::BadArgs, format!("no service {name:?} (services: {})", known.join(", "))));
    };
    // before anything is made for it (a user, a folder, the firewall's lines)
    if on && !program_here(role) {
        return Err(Fault::new(Code::Failed, format!("{name}: its program is not on this machine (Phai's CDs do not carry it)")));
    }
    let mut fixed_note = String::new();
    if *role == "dhcp" && on {
        // a DHCP server keeps its address: one from DHCP is made fixed first (the same address)
        fixed_note = fix_address().map_err(|e| Fault::new(Code::Failed, e))?;
    }
    // Made here, not by the daemon as it starts: with หนามไผ่'s thorns up a program open to the network may not change the machine's people.
    #[cfg(target_os = "linux")]
    let user = match *role {
        "dns" => Some((phai_dns::USER, phai_dns::STATE_DIR)),
        "dhcp" => Some((phai_dhcp::SERVER_USER, phai_dhcp::SERVER_STATE)),
        _ => None,
    };
    #[cfg(target_os = "linux")]
    if let (Some((user, home)), true) = (user, on) {
        system_user(user, home).map_err(|e| Fault::new(Code::Failed, e))?;
    }
    if *role == "sql" && on {
        // the database runs as its own user, never root: phai-init will not start it without one
        sql_user().map_err(|e| Fault::new(Code::Failed, e))?;
        // `office`: may the office's machines reach it (TLS only; docs/sql.md ฐ2)? The service file,
        // certificate and firewall follow; an already running server is started again to see them.
        // `ssh`: may the owners and the group phai-sql-ssh reach it through SSH (sshd_config's block)?
        let flag = |name: &str| req.args.iter().find(|(k, _)| k == name).and_then(|(_, v)| v.as_bool());
        let (office, ssh) = (flag("office"), flag("ssh"));
        if office.is_some() || ssh.is_some() {
            #[cfg(unix)]
            {
                let already = std::fs::symlink_metadata(Path::new(RUNLEVEL).join(svc)).is_ok();
                let note = crate::sql::set(office, ssh).map_err(|e| Fault::new(Code::Failed, e))?;
                if already {
                    return Ok(Value::object([
                        ("service", Value::from(*role)),
                        ("on", Value::from(true)),
                        ("office", Value::from(crate::sql::office())),
                        ("ssh", Value::from(crate::sql::ssh())),
                        ("note", Value::from(note.as_str())),
                    ]));
                }
            }
            #[cfg(not(unix))]
            let _ = (office, ssh);
        }
    }
    if *role == "web" && on {
        // its own user, and HTTPS's certificate readable by that user's group, before it starts
        // (docs/web.md ว4); a certificate that cannot be made leaves the role HTTP only, said
        web_user().map_err(|e| Fault::new(Code::Failed, e))?;
        #[cfg(unix)]
        if let Some(gid) = web_gid() {
            if let Err(e) = crate::https::web_cert(gid) {
                eprintln!("phaid: the web role's certificate: {e}");
            }
        }
    }
    if *role == "mail" && on {
        // its user, its certificate from the office's authority, its firewall lines (docs/mail.md ม4)
        #[cfg(unix)]
        {
            fixed_note = crate::mail::ready().map_err(|e| Fault::new(Code::Failed, e))?;
        }
    }
    if *role == "print" && on {
        // its user and spool, print-server.conf the first time, the firewall's 631 (blueprint 10.2)
        #[cfg(unix)]
        {
            fixed_note = crate::print::ready().map_err(|e| Fault::new(Code::Failed, e))?;
        }
    }
    if *role == "desk" && on {
        // ศูนย์รีโมทไผ่: its user, its folder and secret, the firewall's 5601 while it is on (desk_centre.rs)
        #[cfg(unix)]
        {
            fixed_note = crate::desk_centre::ready().map_err(|e| Fault::new(Code::Failed, e))?;
        }
    }
    if *role == "vpn" && on {
        // its user, vpn.conf the first time, the firewall's port, forwarding and NAT (docs/vpn.md วพ4)
        #[cfg(unix)]
        {
            fixed_note = crate::vpn::ready().map_err(|e| Fault::new(Code::Failed, e))?;
        }
    }
    switch(Path::new(SERVICES), Path::new(RUNLEVEL), svc, on).map_err(|e| Fault::new(Code::Failed, e))?;
    if *role == "web" && on {
        // ports 80 and 443 free before phai-init starts phai-web (docs/web.md)
        #[cfg(unix)]
        crate::web::yield_ports(true);
    }
    if *role == "sql" {
        // the way through SSH only while the database is on (sshd_config's block follows)
        #[cfg(unix)]
        if let Err(e) = crate::sql::settle_ssh() {
            eprintln!("phaid: the database through SSH: {e}");
        }
    }
    if *role == "dns" {
        // the DHCP role gives clients this server as their name server only while DNS is on
        hup("phai-dhcp serve");
    }
    if *role == "mail" {
        // Phai DNS answers the office domain's MX (and `mail`) only while mail is on
        hup("phai-dns serve");
    }
    // phai-init (PID 1) reads the runlevel again: what came is started, what left is stopped
    let reload = std::process::Command::new("phai-init").arg("reload").output();
    let note = match reload {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        Ok(o) => format!("phai-init reload: {}", String::from_utf8_lossy(&o.stderr).trim()),
        Err(e) => format!("phai-init reload: {e} (it starts at the next boot)"),
    };
    // its ports are closed once it is off: said when they could not be, the role is off all the same
    #[cfg(unix)]
    if !on {
        let closed = if *role == "vpn" { crate::vpn::close() } else { crate::firewall::refresh(Some(svc)) };
        if let Err(e) = closed {
            fixed_note = e;
        }
    }
    if *role == "dhcp" && !on {
        // the card we turned static for the DHCP server goes back to DHCP, now the server is off
        match unfix_address() {
            Ok(n) if !n.is_empty() => {
                if !fixed_note.is_empty() {
                    fixed_note.push_str("; ");
                }
                fixed_note.push_str(&n);
            }
            Ok(_) => {}
            Err(e) => eprintln!("phaid: DHCP off, card back to DHCP: {e}"),
        }
    }
    let note = [fixed_note, note].into_iter().filter(|n| !n.is_empty()).collect::<Vec<_>>().join("; ");
    if *role == "vpn" && !on {
        // phai-vpn has stopped: the forwarding it turned on goes with it
        #[cfg(unix)]
        crate::vpn::stopped();
    }
    if *role == "web" && !on {
        // phai-web has stopped: the port is phaid's again at once (not at the next look)
        #[cfg(unix)]
        crate::web::yield_ports(false);
    }
    Ok(Value::object([("service", Value::from(*role)), ("on", Value::from(on)), ("note", Value::from(note.as_str()))]))
}

/// The program a role runs that comes from another repository and so may be missing from a CD built
/// without it (ศูนย์รีโมทไผ่'s relay, the database: on no CD since 2026-12-23); None for the rest, always on the CD with phaid.
pub fn program_of(role: &str) -> Option<&'static str> {
    match role {
        "desk" => Some("/usr/local/bin/phai-desk-relay"),
        "sql" => Some("/usr/local/bin/phai-sql-server"),
        _ => None,
    }
}

fn program_here(role: &str) -> bool {
    program_of(role).is_none_or(|p| Path::new(p).is_file())
}

/// SIGHUP to a daemon: read your settings again (phai-sys, shared with the roles' programs).
pub use phai_sys::hup;

/// The database role's user (`phai-sql`, a system user with no login and no shell, its home the
/// data folder), made with BusyBox's addgroup/adduser the first time the role is turned on. The
/// folders themselves are the service's `before` steps (/run is new at every boot).
fn sql_user() -> Result<(), String> {
    system_user(SQL_USER, SQL_DIR)
}

/// The web role's user (`phai-web`, docs/web.md ว4): what phai-web becomes after taking its ports;
/// its group alone may read HTTPS's key. No home of its own (/var/empty).
pub fn web_user() -> Result<(), String> {
    system_user(WEB_USER, "/var/empty")
}

/// The web role's user's group id, once it is made.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn web_gid() -> Option<u32> {
    std::fs::read_to_string("/etc/group").ok()?.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        (f.len() > 2 && f[0] == WEB_USER).then(|| f[2].parse().ok())?
    })
}

pub const WEB_USER: &str = "phai-web";

/// PHP's service (stage ว3, docs/web.md): Alpine's PHP-FPM as the user phai-php, linked by phaid
/// while the web role is on and one of its sites has `php = yes` (crate::web).
pub const PHP_SERVICE: &str = "phai-php";
const PHP_USER: &str = "phai-php";
#[cfg_attr(not(unix), allow(dead_code))]
pub const PHP_FPM: &str = "/usr/sbin/php-fpm85";

/// Does web.conf have a PHP site that is on (`php = yes`, not `on = no`; phai_web::wants_php)?
/// Read here as text: phaid does not depend on phai-web.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn php_wanted(conf: &str) -> bool {
    let mut any = false;
    let (mut php, mut on, mut in_site) = (false, true, false);
    let mut end = |php: bool, on: bool, in_site: bool| any |= in_site && php && on;
    for line in conf.lines().map(str::trim) {
        if line.starts_with('[') {
            end(php, on, in_site);
            in_site = line.starts_with("[site ");
            (php, on) = (false, true);
            continue;
        }
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim().to_ascii_lowercase();
        match k.trim() {
            "php" => php = matches!(v.as_str(), "yes" | "true" | "on" | "1"),
            "on" => on = !matches!(v.as_str(), "no" | "false" | "off" | "0"),
            _ => {}
        }
    }
    end(php, on, in_site);
    any
}

/// Is phai-php linked into the runlevel?
#[cfg_attr(not(unix), allow(dead_code))]
pub fn php_linked() -> bool {
    std::fs::symlink_metadata(Path::new(RUNLEVEL).join(PHP_SERVICE)).is_ok()
}

/// PHP turned on (its user made, the link) or off, then phai-init told; what phai-init said.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn php_service(on: bool) -> Result<String, String> {
    if on {
        system_user(PHP_USER, "/var/lib/phai-php")?;
    }
    switch(Path::new(SERVICES), Path::new(RUNLEVEL), PHP_SERVICE, on)?;
    let o = std::process::Command::new("phai-init").arg("reload").output().map_err(|e| format!("phai-init reload: {e}"))?;
    Ok(String::from_utf8_lossy(if o.status.success() { &o.stdout } else { &o.stderr }).trim().to_string())
}

/// ภาษาไผ่ · PHS's service (docs/decisions.md 2026-12-16; /etc/phai/services/phai-phs): `phs serve` for every site
/// in [`PHS_SITES`], linked by phaid while one is there, taken away when none is left. Its sites run as the user
/// `phs` (phs serve starts them so, never as root), made before the link.
pub const PHS_SERVICE: &str = "phai-phs";
const PHS_USER: &str = "phs";
#[cfg_attr(not(unix), allow(dead_code))]
pub const PHS: &str = "/usr/local/bin/phs";
#[cfg_attr(not(unix), allow(dead_code))]
pub const PHS_SITES: &str = "/etc/phs/sites";

/// Does a folder holding `names` have a PHS site: a `NAME.toml` with a name (phai-phs's own sites folder; a
/// `.toml.off`, a hidden file, an editor's `~` copy or a bare `.toml` is none)?
#[cfg_attr(not(unix), allow(dead_code))]
pub fn phs_wanted<S: AsRef<str>>(names: impl IntoIterator<Item = S>) -> bool {
    names.into_iter().any(|n| {
        let n = n.as_ref();
        n.strip_suffix(".toml").is_some_and(|stem| !stem.is_empty() && !stem.starts_with('.'))
    })
}

/// PHS's sites folder read for [`phs_wanted`]: none, or unreadable, is no site. At most 4,096 names are
/// looked at (a folder of millions costs no more than that every 2 s).
#[cfg_attr(not(unix), allow(dead_code))]
pub fn phs_sites_here() -> bool {
    std::fs::read_dir(PHS_SITES).is_ok_and(|d| phs_wanted(d.take(4096).filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned())))
}

/// Is phai-phs linked into the runlevel?
#[cfg_attr(not(unix), allow(dead_code))]
pub fn phs_linked() -> bool {
    std::fs::symlink_metadata(Path::new(RUNLEVEL).join(PHS_SERVICE)).is_ok()
}

/// PHS turned on (its sites' user made, the link) or off, then phai-init told; what phai-init said.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn phs_service(on: bool) -> Result<String, String> {
    if on {
        system_user(PHS_USER, "/var/lib/phs")?;
    }
    switch(Path::new(SERVICES), Path::new(RUNLEVEL), PHS_SERVICE, on)?;
    let o = std::process::Command::new("phai-init").arg("reload").output().map_err(|e| format!("phai-init reload: {e}"))?;
    Ok(String::from_utf8_lossy(if o.status.success() { &o.stdout } else { &o.stderr }).trim().to_string())
}

/// A system user with its own group, no login and no shell (BusyBox's addgroup/adduser -S):
/// phai-sys's, which the roles' daemons use too when they make their own users at start.
#[cfg(unix)]
fn system_user(user: &str, home: &str) -> Result<(), String> {
    phai_sys::account::system_user(user, home).map(|_| ())
}

#[cfg(not(unix))]
fn system_user(_: &str, _: &str) -> Result<(), String> {
    Ok(())
}

/// The database role's user and its folder of .phdb files (docs/sql.md).
pub const SQL_USER: &str = "phai-sql";
#[cfg_attr(not(unix), allow(dead_code))]
pub const SQL_DIR: &str = "/var/lib/phai-sql";

/// The card `fix_address` turned from DHCP to a fixed address when the DHCP role was turned on, so
/// `unfix_address` can turn only that card back when the role is turned off (persistent, in /etc).
const DHCP_FIXED: &str = "/etc/phai/dhcp-fixed";

/// The interface the DHCP role serves made fixed when its address came from DHCP: the
/// stanza in /etc/network/interfaces written `inet static` with the address and gateway it has
/// now (for the next boot), then `phai-dhcp keep` (the client stops without giving the address
/// back, and the address is kept with no end). Says what it did ("" when nothing was needed).
#[cfg(unix)]
fn fix_address() -> Result<String, String> {
    // the interface the role serves: its settings', else the one with the default route
    let route = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    let default = phai_dhcp::server::default_route(&route);
    let named = std::fs::read_to_string("/etc/phai/dhcp.conf").ok().and_then(|t| phai_dhcp::server::interface_of(&t));
    let Some(iface) = named.or_else(|| default.as_ref().map(|d| d.0.clone())) else { return Ok(String::new()) };
    let gw = default.filter(|d| d.0 == iface).map(|d| d.1);
    if !phai_dhcp::client_running(&iface) {
        return Ok(String::new());
    }
    let here = phai_discover::net::here();
    let Some((addr, _, prefix, _)) = here.v4.iter().find(|v| v.3 == iface).cloned() else { return Ok(String::new()) };
    let path = "/etc/network/interfaces";
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let converted = fixed(&text, &iface, addr, prefix, gw);
    if let Some(new) = &converted {
        std::fs::write(format!("{path}.phaid"), new).and_then(|_| std::fs::rename(format!("{path}.phaid"), path)).map_err(|e| format!("{path}: {e}"))?;
    }
    let out = std::process::Command::new("phai-dhcp").args(["keep", &iface]).output().map_err(|e| format!("phai-dhcp keep: {e}"))?;
    if !out.status.success() {
        return Err(format!("phai-dhcp keep {iface}: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    // remember the card we turned from DHCP to static, so turning the role off can turn it back:
    // only when we actually converted it (a card the owner set static themselves gets no mark, and
    // so is left alone on off).
    if converted.is_some() {
        let _ = std::fs::write(DHCP_FIXED, &iface);
    }
    Ok(format!("{iface} fixed at {addr}/{prefix}"))
}

#[cfg(not(unix))]
fn fix_address() -> Result<String, String> {
    Ok(String::new())
}

/// The card the DHCP role turned static (if any) put back on DHCP, now the role is off: `ifaces::set`
/// to `inet dhcp` and a fresh lease, through [`crate::net::to_dhcp`]. Only the card marked in
/// [`DHCP_FIXED`] by `fix_address` is touched, and the mark is cleared; a card the owner set static
/// themselves carries no mark and is never changed. Says what it did ("" when there was nothing).
#[cfg(unix)]
fn unfix_address() -> Result<String, String> {
    let Ok(raw) = std::fs::read_to_string(DHCP_FIXED) else { return Ok(String::new()) };
    let iface = raw.trim();
    if iface.is_empty() {
        let _ = std::fs::remove_file(DHCP_FIXED);
        return Ok(String::new());
    }
    crate::net::to_dhcp(iface).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(DHCP_FIXED);
    Ok(format!("{iface} back to DHCP"))
}

#[cfg(not(unix))]
fn unfix_address() -> Result<String, String> {
    Ok(String::new())
}

/// /etc/network/interfaces with `iface`'s `inet dhcp` stanza written `inet static` at
/// `addr/prefix` (and `gateway`), its DHCP-only lines dropped, everything else as it was. None
/// when there is no such stanza (already fixed, or not written there).
pub fn fixed(text: &str, iface: &str, addr: std::net::Ipv4Addr, prefix: u8, gateway: Option<std::net::Ipv4Addr>) -> Option<String> {
    let mut out = String::new();
    let mut found = false;
    let mut skipping = false;
    for line in text.lines() {
        let w: Vec<&str> = line.split_whitespace().collect();
        let indented = line.starts_with(|c: char| c.is_whitespace()) && !w.is_empty();
        if skipping && indented {
            continue;
        }
        skipping = false;
        if !found && w.len() == 4 && w[0] == "iface" && w[1] == iface && w[2] == "inet" && w[3] == "dhcp" {
            found = true;
            skipping = true;
            out += &format!("iface {iface} inet static\n\taddress {addr}/{prefix}\n");
            if let Some(g) = gateway {
                out += &format!("\tgateway {g}\n");
            }
            continue;
        }
        out += line;
        out.push('\n');
    }
    found.then_some(out)
}

/// Services whose name changed (the old name, the new one): the mail role's `phai-mail` became
/// `phai-mail-server` on 2026-12-18 (phai-office's mail program keeps `phai-mail`).
pub const RENAMED: [(&str, &str); 1] = [("phai-mail", "phai-mail-server")];

/// A machine that turned a service on by its old name keeps it on under the new one: the old link
/// removed from the runlevel and the new one made (only when the new service's file is here; the old
/// link is left alone otherwise, so nothing is turned off by an update that has not come yet).
/// Called once when phaid starts. Returns what was moved.
pub fn rename_links(services: &Path, runlevel: &Path) -> Vec<String> {
    let mut moved = vec![];
    for (old, new) in RENAMED {
        let old_link = runlevel.join(old);
        if std::fs::symlink_metadata(&old_link).is_err() || !services.join(new).is_file() {
            continue;
        }
        if switch(services, runlevel, new, true).is_ok() && std::fs::remove_file(&old_link).is_ok() {
            moved.push(format!("{old} -> {new}"));
        }
    }
    moved
}

/// At phaid's start: [`rename_links`] on the machine's own folders, said in the log.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn rename_old_names() {
    for m in rename_links(Path::new(SERVICES), Path::new(RUNLEVEL)) {
        eprintln!("phaid: the service {m}, kept on");
    }
}

/// The runlevel's link for `svc` made or removed; Ok when it already is as asked.
pub fn switch(services: &Path, runlevel: &Path, svc: &str, on: bool) -> Result<(), String> {
    let file = services.join(svc);
    let link = runlevel.join(svc);
    let there = std::fs::symlink_metadata(&link).is_ok();
    if on {
        if !file.is_file() {
            return Err(format!("{}: not on this machine", file.display()));
        }
        if there {
            return Ok(());
        }
        std::fs::create_dir_all(runlevel).map_err(|e| format!("{}: {e}", runlevel.display()))?;
        // where phai-rc's rc-update points its links, so rc-status and OpenRC read it the same
        link_to(&Path::new("/etc/init.d").join(svc), &link).map_err(|e| format!("{}: {e}", link.display()))
    } else if there {
        std::fs::remove_file(&link).map_err(|e| format!("{}: {e}", link.display()))
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn link_to(file: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(file, link)
}

#[cfg(not(unix))]
fn link_to(_target: &Path, link: &Path) -> std::io::Result<()> {
    std::fs::write(link, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A service turned on by its old name stays on by its new one; one never on, or whose new
    /// file is not here yet, is left as it was; a second start changes nothing.
    #[test]
    fn a_renamed_service_stays_on() {
        let root = std::env::temp_dir().join(format!("phaid-rename-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (services, runlevel) = (root.join("services"), root.join("runlevel"));
        std::fs::create_dir_all(&services).unwrap();
        std::fs::create_dir_all(&runlevel).unwrap();
        // the old link, the new file not here yet: left alone
        std::fs::write(runlevel.join("phai-mail"), "").unwrap();
        assert!(rename_links(&services, &runlevel).is_empty());
        assert!(runlevel.join("phai-mail").exists());
        // the new file here: moved
        std::fs::write(services.join("phai-mail-server"), "run = /usr/local/bin/phai-mail-server serve\n").unwrap();
        assert_eq!(rename_links(&services, &runlevel), ["phai-mail -> phai-mail-server"]);
        assert!(std::fs::symlink_metadata(runlevel.join("phai-mail-server")).is_ok());
        assert!(std::fs::symlink_metadata(runlevel.join("phai-mail")).is_err());
        // again: nothing to do
        assert!(rename_links(&services, &runlevel).is_empty());
        // never on: not turned on
        let _ = std::fs::remove_file(runlevel.join("phai-mail-server"));
        assert!(rename_links(&services, &runlevel).is_empty());
        assert!(std::fs::symlink_metadata(runlevel.join("phai-mail-server")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// PHS is wanted by a site's NAME.toml only: phai-phs's example (`.toml.off`), hidden files, an
    /// editor's copy, a bare `.toml` and an empty folder are none; Thai names count.
    #[test]
    fn phs_is_wanted_by_a_site_only() {
        assert!(!phs_wanted(Vec::<String>::new()));
        assert!(!phs_wanted([".keep", "example.toml.off", ".toml", ".shop.toml", "shop.toml~", "shop.phsa"]));
        assert!(phs_wanted([".keep", "phai-admin.toml"]));
        assert!(phs_wanted(["ร้าน.toml"]));
        // the service file on the CD is phai-init's to read: its run line one command, its user made by phaid
        let file = include_str!("../../../server/iso/overlay/etc/phai/services/phai-phs");
        assert!(!file.lines().any(|l| l.starts_with("user")), "phs serve is root's, its sites are phs's");
        assert!(file.contains("exec /usr/local/bin/phs serve --config /etc/phs") && PHS == "/usr/local/bin/phs");
    }

    #[test]
    fn a_service_is_switched_by_its_link() {
        let root = std::env::temp_dir().join(format!("phaid-services-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (services, runlevel) = (root.join("services"), root.join("runlevels/default"));
        std::fs::create_dir_all(&services).unwrap();
        // no service file on this machine: refused, nothing made
        assert!(switch(&services, &runlevel, "phai-smb", true).unwrap_err().contains("not on this machine"));
        assert!(!runlevel.join("phai-smb").exists());
        std::fs::write(services.join("phai-smb"), "run = /usr/local/bin/phai-smb\n").unwrap();
        // on, on again (nothing to do), off, off again
        switch(&services, &runlevel, "phai-smb", true).unwrap();
        assert!(std::fs::symlink_metadata(runlevel.join("phai-smb")).is_ok());
        switch(&services, &runlevel, "phai-smb", true).unwrap();
        switch(&services, &runlevel, "phai-smb", false).unwrap();
        assert!(std::fs::symlink_metadata(runlevel.join("phai-smb")).is_err());
        switch(&services, &runlevel, "phai-smb", false).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_dhcp_address_is_made_fixed() {
        let ifs = "auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n\thostname phai\n\nauto eth1\niface eth1 inet dhcp\n";
        let a = std::net::Ipv4Addr::new(192, 168, 1, 10);
        let g = std::net::Ipv4Addr::new(192, 168, 1, 1);
        assert_eq!(
            fixed(ifs, "eth0", a, 24, Some(g)).unwrap(),
            "auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet static\n\taddress 192.168.1.10/24\n\tgateway 192.168.1.1\n\nauto eth1\niface eth1 inet dhcp\n"
        );
        // already fixed, or not there: nothing to write
        let done = fixed(ifs, "eth0", a, 24, None).unwrap();
        assert_eq!(fixed(&done, "eth0", a, 24, None), None);
        assert_eq!(fixed(ifs, "wlan0", a, 24, None), None);
        assert!(!done.contains("hostname"), "the DHCP-only line went");
    }

    /// Turning the DHCP role off reverses turning it on, at the interfaces-text level: `fixed`
    /// writes the card `inet static`, and `net::to_dhcp` (through `ifaces::set` with `Way::Dhcp`)
    /// writes it back `inet dhcp` with the address dropped. The two pure halves are inverse.
    #[test]
    fn a_fixed_card_goes_back_to_dhcp() {
        let ifs = "auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n\thostname phai\n";
        let a = std::net::Ipv4Addr::new(192, 168, 1, 10);
        let g = std::net::Ipv4Addr::new(192, 168, 1, 1);
        let fixed_text = fixed(ifs, "eth0", a, 24, Some(g)).unwrap();
        assert!(fixed_text.contains("iface eth0 inet static") && fixed_text.contains("address 192.168.1.10/24"));
        let back = phai_sys::ifaces::set(&fixed_text, "eth0", &phai_sys::ifaces::Way::Dhcp, false);
        assert!(back.contains("iface eth0 inet dhcp"), "eth0 back on dhcp: {back}");
        assert!(!back.contains("address 192.168.1.10") && !back.contains("gateway"), "the fixed address is dropped: {back}");
    }

    #[test]
    fn only_the_roles_are_switched() {
        for name in ["sshd", "../../bin/sh", "", "phai-smb"] {
            let req = phai_ipc::parse_request(&phai_ipc::request_with(1, "service-on", vec![("name".into(), Value::from(name))])).unwrap();
            let e = command(&req).unwrap_err();
            assert_eq!(e.code, Code::BadArgs, "{name:?}");
        }
    }

    /// Stage ว3: PHP is wanted for a site with `php = yes` that is on; not for one stopped, nor for
    /// `php` outside a site's section.
    #[test]
    fn php_wanted_by_a_site_that_is_on() {
        use super::php_wanted;
        assert!(php_wanted("[site erp]\nname = erp\nfolder = /srv/web/erp/public\nphp = yes\n"));
        assert!(php_wanted("[site a]\nname = a\n\n[site erp]\nphp = yes\non = yes\n[site b]\nname = b\n"));
        assert!(!php_wanted("[site erp]\nname = erp\nphp = yes\non = no\n"));
        assert!(!php_wanted("[site erp]\nname = erp\nphp = no\n"));
        assert!(!php_wanted("php = yes\n[site a]\nname = a\n"));
        assert!(!php_wanted(""));
        assert!(php_wanted("[site erp]\non = no\n[site shop]\nPHP = x\nphp = YES\n"));
    }
}
