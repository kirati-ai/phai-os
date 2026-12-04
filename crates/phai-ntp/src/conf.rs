//! `/etc/phai/ntp.conf`: which servers to ask and whether to answer the office.
//!
//! ```text
//! # Phai's clock (phai-ntp)
//! pool pool.ntp.org      # a name: up to four of its addresses are asked
//! server 192.168.1.1     # one server
//! find on                # also ask the Phai Servers found on the LAN (mDNS, _phai._tcp)
//! serve on               # answer the office's machines on UDP port 123
//! local-stratum 10       # with no server reachable, still serve this machine's own clock
//! ```

/// What the file says.
#[derive(Debug, Clone, PartialEq)]
pub struct Conf {
    /// Names or addresses, each with how many of its addresses to use (1 for `server`, 4 for `pool`).
    pub servers: Vec<(String, usize)>,
    pub find: bool,
    pub serve: bool,
    /// None: never serve without a server of our own.
    pub local_stratum: Option<u8>,
}

impl Default for Conf {
    /// Phai Server's: the public pool when there is internet, and always an answer for the office.
    fn default() -> Conf {
        Conf { servers: vec![("pool.ntp.org".into(), 4)], find: false, serve: true, local_stratum: Some(10) }
    }
}

pub const PATH: &str = "/etc/phai/ntp.conf";

fn on(word: &str) -> Option<bool> {
    match word {
        "on" | "yes" | "true" | "1" => Some(true),
        "off" | "no" | "false" | "0" => Some(false),
        _ => None,
    }
}

/// Reads the text of the file. Unknown lines are errors with their line number, so a typing slip
/// is seen, not silently ignored.
pub fn parse(text: &str) -> Result<Conf, String> {
    let mut c = Conf { servers: Vec::new(), find: false, serve: false, local_stratum: None };
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut w = line.split_whitespace();
        let key = w.next().unwrap_or("");
        let val = w.next();
        let bad = || format!("line {}: {line}", n + 1);
        match (key, val) {
            ("server", Some(v)) => c.servers.push((v.to_string(), 1)),
            ("pool", Some(v)) => c.servers.push((v.to_string(), 4)),
            ("find", Some(v)) => c.find = on(v).ok_or_else(bad)?,
            ("serve", Some(v)) => c.serve = on(v).ok_or_else(bad)?,
            ("local-stratum", Some("off")) => c.local_stratum = None,
            ("local-stratum", Some(v)) => {
                let s: u8 = v.parse().map_err(|_| bad())?;
                if !(1..16).contains(&s) {
                    return Err(bad());
                }
                c.local_stratum = Some(s);
            }
            _ => return Err(bad()),
        }
    }
    Ok(c)
}
