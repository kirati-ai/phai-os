//! `net-set` (docs/ipc.md): one network card set to DHCP or to a fixed address, in
//! /etc/network/interfaces (for every boot: `ifup -a` reads it) and on the card now. Phai Network
//! (`phai-roles net`) asks it; the text work is phai-sys `ifaces`.
//!
//! What it bears:
//! - A card that is not on this machine, a bad address, a gateway outside the card's network, a
//!   network another card has: refused before anything is written (the same check the window
//!   makes, so a window that is older or wrong cannot get past it).
//! - An address another machine already answers for (a printer set by hand): asked on the card
//!   by ARP first (RFC 5227's probe, BusyBox's `arping -D`), refused when one answers.
//! - The card the DHCP role serves set to DHCP: refused, a server that gives addresses keeps its
//!   own fixed (RFC 2131 1.4).
//! - Two asked at once: one at a time.
//! - The file cannot be written: nothing is changed on the card either.

use phai_ipc::{Code, Fault, Request};
use phai_json::Value;
use phai_sys::ifaces::{self, Way};
use std::net::Ipv4Addr;

/// Refused: the English for logs, the Thai for people (as `dir-change` says it).
#[cfg_attr(not(unix), allow(dead_code))]
fn refused(en: &str, th: &str) -> Fault {
    Fault::new(Code::Failed, format!("refused ({en}) | {th}"))
}

/// The request's words as a setting; `bad-args` for words that are not one.
pub fn way_of(way: &str, address: Option<&str>, gateway: Option<&str>, dns: Option<&str>) -> Result<Way, Fault> {
    match way {
        "dhcp" => Ok(Way::Dhcp),
        "fixed" => {
            let Some((address, prefix)) = address.and_then(ifaces::parse_cidr) else {
                return Err(Fault::new(Code::BadArgs, "net-set: fixed needs address A.B.C.D/P"));
            };
            let gateway = match gateway.map(str::trim).filter(|g| !g.is_empty()) {
                None => None,
                Some(g) => Some(g.parse::<Ipv4Addr>().map_err(|_| Fault::new(Code::BadArgs, format!("net-set: gateway {g:?} is not an address")))?),
            };
            let words = dns.unwrap_or("").split([' ', ',']).filter(|d| !d.is_empty());
            let dns = words.take(ifaces::MAX_DNS + 1).map(|d| d.parse::<Ipv4Addr>().map_err(|_| Fault::new(Code::BadArgs, format!("net-set: name server {d:?} is not an address")))).collect::<Result<Vec<_>, _>>()?;
            Ok(Way::Fixed { address, prefix, gateway, dns })
        }
        other => Err(Fault::new(Code::BadArgs, format!("net-set: way is dhcp or fixed, not {other:?}"))),
    }
}

pub fn command(req: &Request) -> Result<Value, Fault> {
    let arg = |k: &str| req.args.iter().find(|(n, _)| n == k).and_then(|(_, v)| v.as_str());
    let card = arg("card").unwrap_or("");
    let way = way_of(arg("way").unwrap_or(""), arg("address"), arg("gateway"), arg("dns"))?;
    if !ifaces::card_name_ok(card) || card == "lo" {
        return Err(Fault::new(Code::BadArgs, format!("net-set: no card {card:?}")));
    }
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    set(card, &way)
}

#[cfg(unix)]
fn set(card: &str, way: &Way) -> Result<Value, Fault> {
    use std::process::Command;
    const FILE: &str = "/etc/network/interfaces";
    let Some(wireless) = ifaces::cards().iter().find(|c| c.name == card).map(|c| c.wireless) else {
        return Err(refused(&format!("no card {card}"), &format!("ไม่มีการ์ด {card} ในเครื่องนี้")));
    };
    let here = phai_discover::net::here();
    let others: Vec<(String, Ipv4Addr, u8)> = here.v4.iter().filter(|v| v.3 != card && !v.0.is_loopback()).map(|v| (v.3.clone(), v.0, v.2)).collect();
    ifaces::check(card, way, &others).map_err(|th| refused("bad setting", &th))?;
    if *way == Way::Dhcp && serves_dhcp(card) {
        return Err(refused(&format!("the DHCP role serves on {card}"), &format!("โปรแกรมแจกที่อยู่ไผ่แจกที่อยู่ทางการ์ด {card} การ์ดนี้ต้องมีที่อยู่คงที่ (ปิดแจกที่อยู่ไผ่ หรือเลือกการ์ดอื่นให้แจกที่อยู่ไผ่ก่อน)")));
    }
    let run = |args: &[&str]| -> Result<(), String> {
        let o = Command::new(args[0]).args(&args[1..]).output().map_err(|e| format!("{}: {e}", args[0]))?;
        if o.status.success() {
            Ok(())
        } else {
            Err(format!("{}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()))
        }
    };
    let mut notes: Vec<String> = Vec::new();
    // someone else's address? asked on the card before it is taken (it must be up to ask)
    if let Way::Fixed { address, .. } = way {
        let has_it = here.v4.iter().any(|v| v.3 == card && v.0 == *address);
        if !has_it {
            let _ = run(&["ip", "link", "set", card, "up"]);
            let a = address.to_string();
            match Command::new("arping").args(["-D", "-q", "-c", "2", "-w", "3", "-I", card, &a]).status() {
                Ok(s) if s.code() == Some(1) && ifaces::cards().iter().any(|c| c.name == card && c.link == Some(true)) => {
                    return Err(refused(&format!("{a} answers on {card}"), &format!("มีเครื่องอื่นใช้ {a} อยู่แล้วในเครือข่ายนี้ เลือกที่อยู่อื่น")));
                }
                Ok(_) => {}
                Err(e) => notes.push(format!("arping: {e}, not asked")),
            }
        }
    }
    // the file first: if it cannot be written, the card is left as it was
    let before = std::fs::read_to_string(FILE).unwrap_or_else(|_| "auto lo\niface lo inet loopback\n".into());
    let after = ifaces::set(&before, card, way, wireless);
    if after != before {
        // a disc's system, whose cards are started without the file, has not even the folder
        if let Some(folder) = std::path::Path::new(FILE).parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let w = std::fs::write(format!("{FILE}.phai-old"), &before).and_then(|_| std::fs::write(format!("{FILE}.phaid"), &after)).and_then(|_| std::fs::rename(format!("{FILE}.phaid"), FILE));
        w.map_err(|e| refused(&format!("{FILE}: {e}"), &format!("เขียน {FILE} ไม่ได้: {e}")))?;
    }
    // then the card now, as `ifup` would at boot
    let mut steps: Vec<Result<(), String>> = Vec::new();
    if phai_dhcp::client_running(card) {
        steps.push(run(&["phai-dhcp", "stop", card]));
    }
    steps.push(run(&["ip", "-4", "addr", "flush", "dev", card]));
    steps.push(run(&["ip", "link", "set", card, "up"]));
    let _ = std::fs::remove_file(ifaces::fixed_note(card));
    let address = match way {
        // phai-dhcp puts a Wi-Fi card's setting on, as phai-wifi's watcher has it do at every start: its way out
        // counts after a cable's
        Way::Fixed { address, prefix, .. } if wireless => {
            steps.push(run(&["phai-dhcp", "start", card]));
            format!("{address}/{prefix}")
        }
        Way::Fixed { address, prefix, gateway, .. } => {
            steps.push(run(&["ip", "addr", "add", &format!("{address}/{prefix}"), "broadcast", "+", "dev", card]));
            if let Some(g) = gateway {
                steps.push(run(&["ip", "route", "replace", "default", "via", &g.to_string(), "dev", card]));
            }
            steps.push(phai_dhcp::net::resolv_again().map_err(|e| format!("resolv.conf: {e}")));
            format!("{address}/{prefix}")
        }
        Way::Dhcp => {
            steps.push(run(&["phai-dhcp", "start", card]));
            phai_discover::net::here().v4.iter().find(|v| v.3 == card).map(|v| format!("{}/{}", v.0, v.2)).unwrap_or_default()
        }
    };
    notes.extend(steps.into_iter().filter_map(Result::err));
    // the roles look at the addresses again now (not at their next minute)
    phai_sys::hup("phai-dhcp serve");
    phai_sys::hup("phai-dns serve");
    let way_word = if *way == Way::Dhcp { "dhcp" } else { "fixed" };
    Ok(Value::object([("card", Value::from(card)), ("way", Value::from(way_word)), ("address", Value::from(address.as_str())), ("note", Value::from(notes.join("; ").as_str()))]))
}

#[cfg(not(unix))]
fn set(_card: &str, _way: &Way) -> Result<Value, Fault> {
    Err(Fault::new(Code::Failed, "net-set: only on Linux"))
}

/// Put `card` back on DHCP, undoing a fix the DHCP role made when it was turned on: the same path a
/// person choosing DHCP takes (`ifaces::set` to `inet dhcp`, then a fresh lease). The caller turns
/// the DHCP role off first, so `set`'s guard against setting DHCP on a card the role serves lets it
/// through.
#[cfg(unix)]
pub(crate) fn to_dhcp(card: &str) -> Result<(), Fault> {
    set(card, &Way::Dhcp).map(|_| ())
}

/// The DHCP role is on and gives addresses on `card` (its settings' card, else the one with the
/// default route, as the role takes it).
#[cfg(unix)]
fn serves_dhcp(card: &str) -> bool {
    if std::fs::symlink_metadata("/etc/runlevels/default/phai-dhcp-server").is_err() {
        return false;
    }
    let named = std::fs::read_to_string("/etc/phai/dhcp.conf").ok().and_then(|t| phai_dhcp::server::interface_of(&t));
    let route = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    named.or_else(|| phai_dhcp::server::default_route(&route).map(|d| d.0)).as_deref() == Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_request_s_words() {
        assert_eq!(way_of("dhcp", None, None, None).unwrap(), Way::Dhcp);
        assert_eq!(way_of("fixed", Some("192.168.50.1/24"), Some(""), None).unwrap(), Way::Fixed { address: Ipv4Addr::new(192, 168, 50, 1), prefix: 24, gateway: None, dns: vec![] });
        assert_eq!(way_of("fixed", Some("192.168.50.1/24"), Some("192.168.50.254"), Some("192.168.50.254, 9.9.9.9")).unwrap(), Way::Fixed { address: Ipv4Addr::new(192, 168, 50, 1), prefix: 24, gateway: Some(Ipv4Addr::new(192, 168, 50, 254)), dns: vec![Ipv4Addr::new(192, 168, 50, 254), Ipv4Addr::new(9, 9, 9, 9)] });
        assert_eq!(way_of("fixed", Some("192.168.50.1/24"), None, Some("router")).unwrap_err().code, Code::BadArgs);
        for (w, a, g) in [("fixed", None, None), ("fixed", Some("192.168.50.1"), None), ("fixed", Some("192.168.50.1/24"), Some("router")), ("static", Some("192.168.50.1/24"), None), ("", None, None)] {
            assert_eq!(way_of(w, a, g, None).unwrap_err().code, Code::BadArgs, "{w} {a:?} {g:?}");
        }
    }

    #[test]
    fn a_card_name_that_is_not_one_is_refused_before_anything() {
        let req = |card: &str| phai_ipc::parse_request(&phai_ipc::request_with(1, "net-set", vec![("card".into(), Value::from(card)), ("way".into(), Value::from("dhcp"))])).unwrap();
        for card in ["lo", "eth0; reboot", "", "../etc"] {
            assert_eq!(command(&req(card)).unwrap_err().code, Code::BadArgs, "{card:?}");
        }
    }
}
