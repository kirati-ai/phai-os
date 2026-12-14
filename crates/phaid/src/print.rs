//! The print role (blueprint 10.2, พม1): what phaid makes ready before `phai-print serve` starts.
//! Its user `phai-print` and the spool it owns, `/etc/phai/print-server.conf` the first time (with
//! `find = yes`: the printers on the LAN are shared at once), and the firewall's port 631 for the
//! office's own networks. `phai-print serve` starts as root for port 631 and becomes `phai-print`.

pub const USER: &str = "phai-print";
#[cfg_attr(not(unix), allow(dead_code))]
pub const SPOOL: &str = "/var/spool/phai-print";
#[cfg_attr(not(unix), allow(dead_code))]
const CONF: &str = "/etc/phai/print-server.conf";
#[cfg_attr(not(unix), allow(dead_code))]
const FIREWALL: &str = "/etc/phai/firewall.conf";

pub const PORT_LINES: [(u16, &str); 1] = [(631, "lan tcp 631  the office's printers by IPP (phai-print), from the office's own networks only")];

/// print-server.conf as it is first written: every printer found on the network shared.
pub const FIRST_CONF: &str = "# Phai Server's print role (phai-print serve; docs/blueprint.md 10.2). Written by phaid when the role was turned on.
# find = yes: the IPP printers found on the network are shared as they are found at each start.
# A printer of your own: a [queue] with name (a-z, 0-9, -), title and uri (the printer's ipp:// address).
listen = 0.0.0.0:631
spool = /var/spool/phai-print
find = yes
";

#[cfg(unix)]
pub fn ready() -> Result<String, String> {
    let (_, gid) = phai_sys::account::system_user(USER, SPOOL)?;
    let mut notes = Vec::new();
    // ipps's certificate from the office's authority (พม3); without it the role is plain ipp alone
    if let Err(e) = crate::https::print_cert(gid) {
        notes.push(format!("the print certificate: {e}"));
    }
    if !std::path::Path::new(CONF).exists() {
        let tmp = format!("{CONF}.new");
        std::fs::write(&tmp, FIRST_CONF).and_then(|_| std::fs::rename(&tmp, CONF)).map_err(|e| format!("{CONF}: {e}"))?;
        notes.push("print-server.conf written".to_string());
    }
    let fw = std::fs::read_to_string(FIREWALL).unwrap_or_default();
    if let Some(t) = crate::mail::with_lines(&fw, &PORT_LINES) {
        let tmp = format!("{FIREWALL}.new");
        std::fs::write(&tmp, t).and_then(|_| std::fs::rename(&tmp, FIREWALL)).map_err(|e| format!("{FIREWALL}: {e}"))?;
        match std::process::Command::new("phai-fw").arg("apply").output() {
            Ok(o) if o.status.success() => {}
            Ok(o) => notes.push(format!("phai-fw apply: {}", String::from_utf8_lossy(&o.stderr).trim())),
            Err(e) => notes.push(format!("phai-fw apply: {e}")),
        }
    }
    Ok(notes.join("; "))
}

/// What phai-print says it shares, one printer a line
/// (`NAME<TAB>TITLE<TAB>FORMATS<TAB>COLOR<TAB>DUPLEX[<TAB>SIGN-IN]`), written by `phai-print serve`
/// into its spool.
#[cfg_attr(not(unix), allow(dead_code))]
pub const ANNOUNCE: &str = "/var/spool/phai-print/announce";

/// The office's printers as DNS-SD services (RFC 6763; PWG 5100.14 and Bonjour Printing 1.2's TXT):
/// `_ipp._tcp` with the `_print` subtype on 631, named "TITLE @ HOST", at most 32 of them. A printer
/// that asks for a sign-in (พม3) is `_ipps._tcp` alone (RFC 7472), with `air=username,password`.
pub fn services(text: &str, host: &str) -> Vec<phai_discover::Service> {
    let mut out = Vec::new();
    for l in text.lines().take(32) {
        let f: Vec<&str> = l.split('\t').collect();
        let (name, title, pdl, color, duplex, sign_in) = match f[..] {
            [a, b, c, d, e] => (a, b, c, d, e, false),
            [a, b, c, d, e, g, ..] => (a, b, c, d, e, g == "T"),
            _ => continue,
        };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
            continue;
        }
        let title = if title.trim().is_empty() { name } else { title.trim() };
        let instance = instance_name(title, host);
        let tf = |v: &str| if v == "T" { "T" } else { "F" };
        let txt = vec![
            "txtvers=1".to_string(),
            "qtotal=1".into(),
            format!("rp=printers/{name}"),
            format!("ty={title}"),
            format!("product=({title})"),
            format!("pdl={}", pdl.chars().take(200).collect::<String>()),
            format!("Color={}", tf(color)),
            format!("Duplex={}", tf(duplex)),
            "note=".into(),
        ];
        let (kind, txt) = if sign_in {
            let mut txt = txt;
            txt.push("air=username,password".into());
            txt.push("TLS=1.2".into());
            ("_ipps._tcp", txt)
        } else {
            ("_ipp._tcp", txt)
        };
        out.push(phai_discover::Service { kind: kind.into(), port: 631, txt, instance, subtypes: vec!["_print".into()] });
    }
    out
}

/// "TITLE @ HOST" in at most 63 bytes (RFC 6763 4.1.1): the title is cut, never the host, and never
/// inside a Thai letter (no mark left without its consonant, no leading vowel left without one).
pub fn instance_name(title: &str, host: &str) -> String {
    let suffix = format!(" @ {host}");
    let room = 63usize.saturating_sub(suffix.len());
    let mut t = String::new();
    for c in title.chars() {
        if t.len() + c.len_utf8() > room {
            // a mark above or below, or a leading vowel, belongs with the consonant that was cut
            while t.ends_with(|c: char| matches!(c, '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}' | '\u{0E40}'..='\u{0E44}')) {
                t.pop();
            }
            // and the consonant itself, if a mark of it was cut off
            if title[t.len()..].starts_with(|c: char| matches!(c, '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}')) {
                t.pop();
            }
            break;
        }
        t.push(c);
    }
    format!("{}{suffix}", t.trim_end())
}

/// The printers to announce now: phai-print's own list, read each time it is asked.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn announced(host: &str) -> Vec<phai_discover::Service> {
    services(&std::fs::read_to_string(ANNOUNCE).unwrap_or_default(), host)
}

#[cfg(test)]
mod tests {
    #[test]
    fn printers_as_dns_sd() {
        let text = "office\tเครื่องพิมพ์ชั้น 2\timage/pwg-raster,application/pdf\tT\tF\nBad Name\tx\t\tF\tF\nshort\n";
        let s = super::services(text, "phai-server");
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].instance, super::instance_name("เครื่องพิมพ์ชั้น 2", "phai-server"));
        assert!(s[0].instance.ends_with(" @ phai-server") && s[0].instance.len() <= 63);
        assert_eq!((s[0].kind.as_str(), s[0].port, s[0].subtypes.clone()), ("_ipp._tcp", 631, vec!["_print".to_string()]));
        assert!(s[0].txt.contains(&"rp=printers/office".to_string()) && s[0].txt.contains(&"pdl=image/pwg-raster,application/pdf".to_string()) && s[0].txt.contains(&"Color=T".to_string()));
        // a printer asking for a sign-in: ipps alone, saying it wants a name and a password
        let s = super::services("office\tชั้น 2\timage/pwg-raster\tF\tT\tT\n", "phai-server");
        assert_eq!((s[0].kind.as_str(), s[0].port), ("_ipps._tcp", 631));
        assert!(s[0].txt.contains(&"air=username,password".to_string()) && s[0].txt.contains(&"Duplex=T".to_string()));
        let s = super::services("office\tชั้น 2\timage/pwg-raster\tF\tT\tF\n", "phai-server");
        assert_eq!(s[0].kind, "_ipp._tcp");
        let long = super::services(&format!("a\t{}\t\tF\tF\n", "ก".repeat(40)), "phai");
        assert!(long[0].instance.len() <= 63 && long[0].instance.starts_with('ก') && long[0].instance.ends_with(" @ phai"));
        // never cut inside a Thai letter: the title kept is the start of the whole one, the next
        // character is not a mark of its last letter, and it does not end in a leading vowel
        let mark = |c: char| matches!(c, '\u{0E31}' | '\u{0E34}'..='\u{0E3A}' | '\u{0E47}'..='\u{0E4E}');
        for n in 0..30 {
            let title = format!("{}เครื่องพิมพ์ชั้นสอง", "x".repeat(n));
            let i = super::instance_name(&title, "phai-server");
            assert!(i.len() <= 63 && i.ends_with(" @ phai-server"), "{i}");
            let t = i.trim_end_matches(" @ phai-server");
            assert!(title.starts_with(t), "{t}");
            assert!(!title[t.len()..].starts_with(mark), "{t}");
            assert!(!t.ends_with(|c: char| matches!(c, '\u{0E40}'..='\u{0E44}')), "{t}");
        }
    }

    use super::*;

    #[test]
    fn the_role_s_files() {
        let cd = include_str!("../../../server/iso/overlay/etc/phai/firewall.conf");
        assert_eq!(crate::mail::with_lines(cd, &PORT_LINES), None, "the CD's firewall has 631 already");
        let old = "tcp 22   SSH\n";
        let new = crate::mail::with_lines(old, &PORT_LINES).unwrap();
        let rules = phai_fw::conf::parse(&new).unwrap();
        assert_eq!(rules.iter().filter(|r| r.port == 631).map(|r| r.lan_only).collect::<Vec<_>>(), [true]);
        let c = phai_print::server::Config::parse(FIRST_CONF).unwrap();
        assert!(c.find && c.queues.is_empty() && c.listen == "0.0.0.0:631");
        let svc = include_str!("../../../server/iso/overlay/etc/phai/services/phai-print");
        assert!(svc.contains("run = /usr/local/bin/phai-print serve"));
        let _ = USER;
    }
}
