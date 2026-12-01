//! The login screen (`/etc/issue`), drawn by `phai issue` at each boot (`/etc/local.d/phai.start`):
//! the logo, the system's name, this machine's name and address, and from milestone ก5 a QR code
//! of the admin page with this boot's PIN (docs/admin.md 3). Console words are English.

/// What the screen shows.
pub struct Screen {
    pub logo: Vec<String>,
    /// "Phai Server 0.1.0"
    pub name: String,
    /// "Alpine Linux 3.24.0"
    pub base: String,
    pub host: String,
    pub ip: Option<String>,
    pub pin: Option<String>,
    /// Running from the CD: the QR goes to the installer.
    pub on_cd: bool,
    pub rows: usize,
    pub cols: usize,
}

const ESC: &str = "\x1b";

fn width(s: &str) -> usize {
    s.chars().count()
}

fn pad(n: usize) -> String {
    " ".repeat(n)
}

/// getty reads `\` as the start of an escape, so every one is doubled.
fn for_getty(s: &str) -> String {
    s.replace('\\', "\\\\")
}

impl Screen {
    /// The text of `/etc/issue`.
    pub fn issue(&self) -> String {
        let lw = self.logo.iter().map(|l| width(l)).max().unwrap_or(0);
        let centre = |w: usize| pad(self.cols.saturating_sub(w) / 2);
        let mut out = format!("{ESC}[2J{ESC}[H");
        let title = format!("{} - based on {}", self.name, self.base);
        let qr_lines = match (&self.ip, &self.pin) {
            (Some(ip), Some(_)) => phai_qr::encode(self.url(ip).as_bytes(), phai_qr::Level::L).map(|c| c.to_console(2)).ok(),
            _ => None,
        };
        match qr_lines {
            Some(q) if self.rows >= 23 && self.cols >= 76 => {
                let (ip, pin) = (self.ip.as_deref().unwrap_or(""), self.pin.as_deref().unwrap_or(""));
                let text = [
                    format!("{ESC}[1;37m{}{ESC}[0m", self.name),
                    format!("based on {}", self.base),
                    String::new(),
                    format!("Machine   {}", self.host),
                    format!("Address   {ip}"),
                    String::new(),
                    if self.on_cd { "Install from a phone: scan the code,".into() } else { "Admin page: scan the code, or open".into() },
                    format!("{ESC}[1;32m{}{ESC}[0m", self.url(ip)),
                    format!("http://{}.local/phai/", self.host),
                    format!("PIN       {ESC}[1;37m{pin}{ESC}[0m"),
                    String::new(),
                    "Log in as root. Type phai status".into(),
                    "to see this machine.".into(),
                ];
                let qw = q.first().map(|l| width(l)).unwrap_or(0);
                let block = qw + 3 + 40;
                let left = pad(self.cols.saturating_sub(block) / 2);
                let top = self.rows.saturating_sub(self.logo.len() + 1 + q.len() + 2) / 2;
                out += &"\n".repeat(top);
                for l in &self.logo {
                    out += &format!("{}{ESC}[1;32m{}{ESC}[0m\n", centre(lw), for_getty(l));
                }
                out += "\n";
                let skip = q.len().saturating_sub(text.len()) / 2;
                for (i, line) in q.iter().enumerate() {
                    let t = i.checked_sub(skip).and_then(|k| text.get(k)).map(String::as_str).unwrap_or("");
                    out += &format!("{left}{ESC}[1;37m{line}{ESC}[0m   {t}\n");
                }
                out += "\n";
            }
            _ => {
                let hint = "Log in as root. Type phai status to see this machine.";
                let rw = width(hint) + 8;
                let rule = "-".repeat(rw);
                let where_ = format!("Machine  {}    Address  {}", self.host, self.ip.as_deref().unwrap_or("none yet"));
                let top = self.rows.saturating_sub(self.logo.len() + 10) / 2;
                out += &"\n".repeat(top);
                for l in &self.logo {
                    out += &format!("{}{ESC}[1;32m{}{ESC}[0m\n", centre(lw), for_getty(l));
                }
                out += "\n";
                out += &format!("{}{ESC}[32m{rule}{ESC}[0m\n", centre(rw));
                out += &format!("{}{ESC}[1;37m{title}{ESC}[0m\n\n", centre(width(&title)));
                out += &format!("{}{where_}\n\n", centre(width(&where_)));
                out += &format!("{}{hint}\n", centre(width(hint)));
                out += &format!("{}{ESC}[32m{rule}{ESC}[0m\n\n", centre(rw));
            }
        }
        out + &pad(self.cols.saturating_sub(50) / 2)
    }

    /// Where the QR points: the installer on the CD, the admin page on an installed disk.
    pub fn url(&self, ip: &str) -> String {
        if self.on_cd {
            format!("http://{ip}/phai/install")
        } else {
            format!("http://{ip}/phai/")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(ip: Option<&str>, on_cd: bool) -> Screen {
        Screen {
            logo: vec!["  ____  _ \\".into(), " |  _ \\| |".into()],
            name: "Phai Server 0.1.0".into(),
            base: "Alpine Linux 3.24.0".into(),
            host: "phai".into(),
            ip: ip.map(str::to_string),
            pin: Some("042917".into()),
            on_cd,
            rows: 25,
            cols: 80,
        }
    }

    #[test]
    fn with_an_address_the_qr_and_pin() {
        let s = screen(Some("192.168.56.101"), false).issue();
        assert!(s.starts_with("\x1b[2J\x1b[H"));
        assert!(s.contains("PIN       \x1b[1;37m042917"));
        assert!(s.contains("http://192.168.56.101/phai/\x1b[0m"));
        assert!(s.contains("http://phai.local/phai/"));
        assert!(s.contains('█'));
        assert!(s.contains("_ \\\\"), "backslashes doubled for getty");
        assert!(s.lines().count() <= 24, "fits 25 rows with the login prompt: {}", s.lines().count());
        for l in s.lines() {
            let plain: String = l.split('\x1b').enumerate().map(|(i, part)| if i == 0 { part } else { part.split_once('m').map(|x| x.1).unwrap_or("") }).collect();
            assert!(plain.chars().count() <= 80, "{plain}");
        }
        let cd = screen(Some("10.0.2.15"), true).issue();
        assert!(cd.contains("http://10.0.2.15/phai/install") && cd.contains("Install from a phone"));
    }

    #[test]
    fn without_an_address_as_before() {
        let s = screen(None, false).issue();
        assert!(s.contains("Phai Server 0.1.0 - based on Alpine Linux 3.24.0"));
        assert!(s.contains("Address  none yet"));
        assert!(!s.contains('█') && !s.contains("PIN"));
        let mut small = screen(Some("10.0.2.15"), false);
        small.rows = 20;
        assert!(!small.issue().contains('█'), "a screen too small for the code gets the plain one");
    }
}
