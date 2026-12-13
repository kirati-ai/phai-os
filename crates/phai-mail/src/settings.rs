//! `/etc/phai/mail.conf` (docs/mail.md): `domain = a.example b.example`, `hostname = mail.a.example`,
//! `max-size = 25` (MiB), `send-out = no` (yes: mail to other domains is queued and sent, ม3),
//! `send-via = HOST[:PORT]` (through the internet provider's server instead of each domain's MX).
//! `#` starts a comment. Wrong lines are all reported, with their numbers.

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The office's domains, small letters; the first is the machine's own.
    pub domains: Vec<String>,
    /// The name said in 220, EHLO and Received:.
    pub hostname: String,
    /// Bytes a message may have.
    pub max_size: u64,
    /// Mail to other domains is taken and sent (off: an office that keeps to itself).
    pub send_out: bool,
    /// Every outgoing message through this server (host, port) rather than by MX.
    pub send_via: Option<(String, u16)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Wrong {
    pub line: usize,
    pub message: String,
}

pub const DEFAULT_MIB: u64 = 25;
pub const MAX_MIB: u64 = 100;

fn name_ok(d: &str) -> bool {
    d.len() <= 253 && !d.is_empty() && d.split('.').all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

impl Settings {
    /// `fallback_domain`: Phai DNS's domain (or home.arpa); `machine`: the machine's own name.
    pub fn parse(text: &str, fallback_domain: &str, machine: &str) -> Result<Settings, Vec<Wrong>> {
        let mut domains: Vec<String> = Vec::new();
        let mut hostname = None;
        let mut max_mib = DEFAULT_MIB;
        let mut send_out = false;
        let mut send_via = None;
        let mut wrong = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let n = i + 1;
            let Some((k, v)) = line.split_once('=') else {
                wrong.push(Wrong { line: n, message: format!("not `name = value`: {line}") });
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "domain" => {
                    for d in v.split_whitespace() {
                        let d = d.trim_end_matches('.').to_ascii_lowercase();
                        if !name_ok(&d) {
                            wrong.push(Wrong { line: n, message: format!("not a domain (letters, digits, '-', '.'; Thai names as xn--): {d}") });
                        } else if !domains.contains(&d) {
                            domains.push(d);
                        }
                    }
                }
                "hostname" => {
                    let h = v.trim_end_matches('.').to_ascii_lowercase();
                    if name_ok(&h) {
                        hostname = Some(h);
                    } else {
                        wrong.push(Wrong { line: n, message: format!("not a host name: {v}") });
                    }
                }
                "max-size" => match v.parse::<u64>() {
                    Ok(m) if (1..=MAX_MIB).contains(&m) => max_mib = m,
                    _ => wrong.push(Wrong { line: n, message: format!("max-size is MiB from 1 to {MAX_MIB}: {v}") }),
                },
                "send-out" => match v {
                    "yes" => send_out = true,
                    "no" => send_out = false,
                    _ => wrong.push(Wrong { line: n, message: format!("send-out is yes or no: {v}") }),
                },
                "send-via" => {
                    let (h, port) = match v.rsplit_once(':') {
                        Some((h, p)) => (h, p.parse::<u16>().ok().filter(|p| *p > 0)),
                        None => (v, Some(25)),
                    };
                    let h = h.trim_end_matches('.').to_ascii_lowercase();
                    match port {
                        Some(p) if name_ok(&h) => send_via = Some((h, p)),
                        _ => wrong.push(Wrong { line: n, message: format!("send-via is HOST or HOST:PORT: {v}") }),
                    }
                }
                _ => wrong.push(Wrong { line: n, message: format!("unknown setting: {k}") }),
            }
        }
        if !wrong.is_empty() {
            return Err(wrong);
        }
        if domains.is_empty() {
            domains.push(fallback_domain.trim_end_matches('.').to_ascii_lowercase());
        }
        let hostname = hostname.unwrap_or_else(|| {
            let m = machine.trim().to_ascii_lowercase();
            if m.is_empty() || !name_ok(&m) {
                domains[0].clone()
            } else if m.contains('.') {
                m
            } else {
                format!("{m}.{}", domains[0])
            }
        });
        Ok(Settings { domains, hostname, max_size: max_mib << 20, send_out, send_via })
    }
}
