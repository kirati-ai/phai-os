//! `set-hostname` (docs/ipc.md): the machine's name changed after the install, from จัดการเซิร์ฟเวอร์'s
//! ชื่อเครื่องและเวลา page. /etc/hosts and /etc/hostname are written, the kernel is told, the login
//! screen is drawn again, the roles that hold the name are told, and phaid starts again so its
//! own parts follow: mDNS probes and announces the new name (RFC 6762 8), the admin pages'
//! certificate is made for it (`https::config`, its names checked at each start), phai-link's
//! hello says it, and the database role's TLS files are made from that certificate with Phai SQL
//! started again (`sql::start`).
//!
//! What it bears:
//! - A name that is not one label of a-z 0-9 - (1-63, not starting or ending with -, not all
//!   digits): `bad-args`, before anything (the window checks the same with phai-ipc).
//! - The name it has now: nothing done, `changed: false`.
//! - A name another machine has: refused, nothing written, when a Desktop of the office joined
//!   with it (phai-link), the DHCP role gave it to a machine, the DNS role has it as a host, or a
//!   machine answers for `NAME.local` on the LAN (mDNS, 1.5 s, our own addresses left out).
//! - A file that cannot be written: what was written before it is put back, the name unchanged.
//! - Two asked at once: one at a time.
//! - The roles that use the name: Phai DNS told (SIGHUP: its record for the Server), Phai Web
//!   follows /etc/hostname itself, Phai SQL's certificate made again for the new name (its
//!   connection line `NAME:3306` is read from /etc/hostname), แชร์ไฟล์ started again so SMB says
//!   the new name (`\\NAME`; people with files open there connect again). The answer names those
//!   that are on, so the window can say what the office must change.

#![cfg_attr(not(unix), allow(dead_code))]

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;

/// Refused: the English for logs, the Thai for people (as `net-set` says it).
#[cfg_attr(not(unix), allow(dead_code))]
fn refused(en: &str, th: &str) -> Fault {
    Fault::new(Code::Failed, format!("refused ({en}) | {th}"))
}

/// /etc/hosts with `old` made `new`: every name on a line equal to `old` (any case), or starting
/// with `old.` (`old.localdomain`, `old.office.lan`), takes `new` in its place; comments and every
/// other line kept as they are. When no line names `new` then (a file edited by hand, or a name
/// `old` never had), `new` is put on the `127.0.0.1` line, or a line of its own is added.
pub fn hosts_with(text: &str, old: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len() + new.len() + 16);
    let mut named = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let end = &line[body.len()..];
        let (data, comment) = match body.find('#') {
            Some(i) => (&body[..i], &body[i..]),
            None => (body, ""),
        };
        let mut fields = data.split_whitespace();
        let Some(addr) = fields.next() else {
            out.push_str(line);
            continue;
        };
        let names: Vec<&str> = fields.collect();
        let swap = |n: &str| -> Option<String> {
            if old.is_empty() {
                return None;
            }
            if n.eq_ignore_ascii_case(old) {
                return Some(new.to_string());
            }
            let lower = n.to_ascii_lowercase();
            lower.strip_prefix(&format!("{}.", old.to_ascii_lowercase())).map(|rest| format!("{new}.{rest}"))
        };
        if !names.iter().any(|n| swap(n).is_some()) {
            named |= names.iter().any(|n| n.eq_ignore_ascii_case(new));
            out.push_str(line);
            continue;
        }
        let mut kept: Vec<String> = Vec::new();
        for n in &names {
            let m = swap(n).unwrap_or_else(|| n.to_string());
            if !kept.iter().any(|k| k.eq_ignore_ascii_case(&m)) {
                kept.push(m);
            }
        }
        named = true;
        out.push_str(addr);
        out.push('\t');
        out.push_str(&kept.join(" "));
        if !comment.is_empty() {
            out.push(' ');
            out.push_str(comment);
        }
        out.push_str(end);
    }
    if named {
        return out;
    }
    // no line has it: on 127.0.0.1's, before its other names, or a line of its own
    let mut done = String::with_capacity(out.len() + new.len() + 16);
    let mut put = false;
    for line in out.split_inclusive('\n') {
        let first = line.split_whitespace().next();
        if !put && first == Some("127.0.0.1") && !line.trim_start().starts_with('#') {
            let rest = line.trim_start().strip_prefix("127.0.0.1").unwrap_or("").trim_start();
            if rest.trim().is_empty() {
                done.push_str(&format!("127.0.0.1\t{new}{}", if line.ends_with('\n') { "\n" } else { "" }));
            } else {
                done.push_str(&format!("127.0.0.1\t{new} {rest}"));
            }
            put = true;
        } else {
            done.push_str(line);
        }
    }
    if !put {
        if !done.is_empty() && !done.ends_with('\n') {
            done.push('\n');
        }
        done.push_str(&format!("127.0.0.1\t{new}\n"));
    }
    done
}

/// Who has `name` already among what this machine knows of its LAN: a Desktop of the office
/// (`office`), a machine the DHCP role named (`dhcp_names`, the `NAME ADDRESS` lines phai-dns
/// reads), a host the DNS role answers for (`dns_hosts`). The Thai and English of the refusal.
pub fn known_owner(name: &str, office: &[String], dhcp_names: &str, dns_hosts: &[(String, std::net::Ipv4Addr)]) -> Option<(String, String)> {
    if office.iter().any(|m| m.eq_ignore_ascii_case(name)) {
        return Some((format!("a Desktop of the office is {name}"), format!("{name} เป็นชื่อของเครื่อง Desktop ในออฟฟิศอยู่แล้ว เลือกชื่ออื่น")));
    }
    if let Some(a) = dhcp_names.lines().find_map(|l| l.split_once(' ').filter(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, a)| a.trim().to_string())) {
        return Some((format!("Phai DHCP gave {name} to {a}"), format!("เครื่อง {a} ได้ชื่อ {name} จากโปรแกรมแจกที่อยู่ไผ่อยู่แล้ว เลือกชื่ออื่น")));
    }
    if let Some((_, a)) = dns_hosts.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some((format!("Phai DNS has {name} as {a}"), format!("ชื่อเครื่องไผ่มีชื่อ {name} เป็นของ {a} อยู่แล้ว เลือกชื่ออื่น หรือลบชื่อนั้นในชื่อเครื่องไผ่ก่อน")));
    }
    None
}

pub fn command(req: &Request) -> Result<Value, Fault> {
    let name = req.args.iter().find(|(n, _)| n == "name").and_then(|(_, v)| v.as_str()).unwrap_or("");
    if !phai_ipc::machine_name_ok(name) {
        return Err(Fault::new(Code::BadArgs, format!("set-hostname: {name:?} is not a name (a-z 0-9 -, 1-63, not starting or ending with -)")));
    }
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    set(name)
}

#[cfg(unix)]
fn set(new: &str) -> Result<Value, Fault> {
    use std::time::Duration;
    const HOSTNAME: &str = "/etc/hostname";
    const HOSTS: &str = "/etc/hosts";
    let old = std::fs::read_to_string(HOSTNAME).unwrap_or_default().trim().to_string();
    if old == new {
        return Ok(Value::object([("name", Value::from(new)), ("old", Value::from(old.as_str())), ("changed", Value::from(false))]));
    }
    // taken? what this machine knows first, then the LAN
    let dns_hosts = phai_dns::Settings::parse(&std::fs::read_to_string("/etc/phai/dns.conf").unwrap_or_default(), "office.lan").map(|s| s.hosts).unwrap_or_default();
    let dhcp_names = std::fs::read_to_string("/run/phai-dhcp-server.names").unwrap_or_default();
    if let Some((en, th)) = known_owner(new, &crate::link::machine_names(), &dhcp_names, &dns_hosts) {
        return Err(refused(&en, &th));
    }
    let mine = phai_discover::net::here().ips();
    match phai_discover::net::who_has(new, Duration::from_millis(1500)) {
        Ok(ips) => {
            if let Some(ip) = ips.iter().find(|ip| !mine.contains(ip)) {
                return Err(refused(&format!("{new}.local answers from {ip}"), &format!("มีเครื่องอื่นในวงแลนชื่อ {new} อยู่แล้ว ({ip}) เลือกชื่ออื่น")));
            }
        }
        Err(e) => eprintln!("phaid: set-hostname: asking the LAN for {new}.local: {e}; not asked"),
    }
    // the files: hosts first, then the name; one that fails puts back the one before it
    let put = |path: &str, text: &str| -> std::io::Result<()> {
        let tmp = format!("{path}.phaid");
        std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, path)).inspect_err(|_| {
            let _ = std::fs::remove_file(&tmp);
        })
    };
    let hosts_before = std::fs::read_to_string(HOSTS).ok();
    let hosts_after = hosts_with(hosts_before.as_deref().unwrap_or("::1\t\tlocalhost\n"), &old, new);
    put(HOSTS, &hosts_after).map_err(|e| refused(&format!("{HOSTS}: {e}"), &format!("เขียน {HOSTS} ไม่ได้: {e}")))?;
    let back = |why: String| {
        if let Some(h) = &hosts_before {
            let _ = put(HOSTS, h);
        }
        why
    };
    if let Err(e) = put(HOSTNAME, &format!("{new}\n")) {
        let why = back(format!("{HOSTNAME}: {e}"));
        return Err(refused(&why, &format!("เขียน {HOSTNAME} ไม่ได้: {e}")));
    }
    // the kernel's name now (what `hostname NAME` does: sethostname(2) through /proc)
    if let Err(e) = std::fs::write("/proc/sys/kernel/hostname", new) {
        let _ = put(HOSTNAME, &format!("{old}\n"));
        let why = back(format!("/proc/sys/kernel/hostname: {e}"));
        return Err(refused(&why, &format!("ตั้งชื่อเครื่องไม่ได้: {e}")));
    }
    eprintln!("phaid: the machine is {new} now (was {old}); /etc/hosts and /etc/hostname written");
    // the roles that hold the name
    let on = |svc: &str| std::fs::symlink_metadata(format!("/etc/runlevels/default/{svc}")).is_ok();
    let (dns, smb, web) = (on("phai-dns"), crate::services::smb_on(), on("phai-web"));
    let sql_office = on("phai-sql") && crate::sql::office();
    if dns {
        crate::services::hup("phai-dns serve");
    }
    // the login screen (/etc/issue) with the new name, as at boot; then the parts that read the
    // name once: แชร์ไฟล์, and phaid itself after the answer has gone
    let mut again = String::from("sleep 1; ");
    if std::path::Path::new("/etc/local.d/phai.start").exists() {
        again.push_str("/bin/sh /etc/local.d/phai.start >/dev/null 2>&1; ");
    }
    if smb {
        again.push_str(&phai_sys::init::restart_command("phai-smb"));
        again.push_str("; ");
    }
    again.push_str(&phai_sys::init::restart_command("phaid"));
    let _ = std::process::Command::new("/bin/sh").args(["-c", &again]).env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin:/usr/local/bin:/usr/local/sbin").spawn();
    eprintln!("phaid: starting again for {new} (mDNS, the certificate, phai-link{})", if smb { ", phai-smb too" } else { "" });
    Ok(Value::object([
        ("name", Value::from(new)),
        ("old", Value::from(old.as_str())),
        ("changed", Value::from(true)),
        ("dns", Value::from(dns)),
        ("files", Value::from(smb)),
        ("web", Value::from(web)),
        ("sql", Value::from(sql_office)),
    ]))
}

#[cfg(not(unix))]
fn set(_: &str) -> Result<Value, Fault> {
    Err(Fault::new(Code::Failed, "set-hostname runs on Linux"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The installer's file, Alpine's, and one edited by hand: the old name goes wherever it was,
    /// with its domain forms; comments and other lines stay.
    #[test]
    fn hosts_follow_the_name() {
        let installed = "127.0.0.1\toffice localhost\n::1\t\tlocalhost\n";
        assert_eq!(hosts_with(installed, "office", "office-2"), "127.0.0.1\toffice-2 localhost\n::1\t\tlocalhost\n");
        let alpine = "127.0.0.1\tOffice office.localdomain localhost localhost.localdomain\n::1\t\tlocalhost localhost.localdomain\n";
        assert_eq!(hosts_with(alpine, "office", "srv"), "127.0.0.1\tsrv srv.localdomain localhost localhost.localdomain\n::1\t\tlocalhost localhost.localdomain\n");
        let by_hand = "# the printer\n192.168.1.9 printer # by hand\n192.168.1.1 office office.lan # this machine\n127.0.0.1 localhost";
        assert_eq!(hosts_with(by_hand, "office", "srv"), "# the printer\n192.168.1.9 printer # by hand\n192.168.1.1\tsrv srv.lan # this machine\n127.0.0.1 localhost");
        // "officer" is not "office"; a name already on the line is not doubled
        assert_eq!(hosts_with("127.0.0.1 officer office srv\n", "office", "srv"), "127.0.0.1\tofficer srv\n");
    }

    /// The old name nowhere (or none): the new one goes on 127.0.0.1's line, or a line of its own.
    #[test]
    fn hosts_without_the_old_name() {
        assert_eq!(hosts_with("127.0.0.1\tlocalhost\n::1\tlocalhost\n", "office", "srv"), "127.0.0.1\tsrv localhost\n::1\tlocalhost\n");
        assert_eq!(hosts_with("::1\tlocalhost\n", "", "srv"), "::1\tlocalhost\n127.0.0.1\tsrv\n");
        assert_eq!(hosts_with("", "", "srv"), "127.0.0.1\tsrv\n");
        assert_eq!(hosts_with("127.0.0.1\n::1 localhost\n", "", "srv"), "127.0.0.1\tsrv\n::1 localhost\n");
        assert_eq!(hosts_with("::1 localhost", "x", "srv"), "::1 localhost\n127.0.0.1\tsrv\n");
        // there already (a second run, or written by hand): left as it is
        assert_eq!(hosts_with("127.0.0.1 srv localhost\n", "office", "srv"), "127.0.0.1 srv localhost\n");
    }

    /// A name another machine of the office has is refused, whoever named it.
    #[test]
    fn names_taken_in_the_office() {
        let office = vec!["desk-1".to_string(), "Acct".to_string()];
        let dhcp = "printer 192.168.50.20\nlaptop-9 192.168.50.31\n";
        let dns = vec![("nas".to_string(), std::net::Ipv4Addr::new(192, 168, 50, 5))];
        assert!(known_owner("acct", &office, dhcp, &dns).unwrap().1.contains("Desktop"));
        assert!(known_owner("laptop-9", &office, dhcp, &dns).unwrap().1.contains("192.168.50.31"));
        assert!(known_owner("nas", &office, dhcp, &dns).unwrap().0.contains("Phai DNS"));
        assert_eq!(known_owner("srv", &office, dhcp, &dns), None);
        assert_eq!(known_owner("srv", &[], "", &[]), None);
    }

    /// Bad names never reach the files.
    #[test]
    fn bad_names_are_bad_args() {
        for bad in ["", "Office", "-x", "x.local", "a b", "1234"] {
            let req = Request { id: 1, cmd: "set-hostname".into(), args: vec![("name".into(), Value::from(bad))] };
            assert_eq!(command(&req).unwrap_err().code, Code::BadArgs, "{bad:?}");
        }
    }
}
