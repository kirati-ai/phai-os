//! Mail addresses as SMTP carries them (RFC 5321 4.1.2): a path in angle brackets, an optional
//! source route that is read and ignored (4.1.1.3, C.), a local part (a dot-string or a quoted
//! string) and a domain (or an address literal). With SMTPUTF8 (RFC 6531 3.3) both parts may hold
//! UTF-8 beyond ASCII. The limits of 4.5.3.1: local part 64 octets, domain 255, path 256.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    /// As given (a quoted string with its quotes taken off and its escapes undone).
    pub local: String,
    /// As given; [`Mailbox::domain_key`] for comparing.
    pub domain: String,
}

impl Mailbox {
    /// The domain to compare: small ASCII letters, no trailing dot.
    pub fn domain_key(&self) -> String {
        self.domain.trim_end_matches('.').to_ascii_lowercase()
    }

    /// Beyond ASCII anywhere (needs SMTPUTF8).
    pub fn utf8(&self) -> bool {
        !self.local.is_ascii() || !self.domain.is_ascii()
    }

    /// As written in a path again: a local part that is not a dot-string is quoted.
    pub fn text(&self) -> String {
        if dot_string(&self.local) {
            format!("{}@{}", self.local, self.domain)
        } else {
            let q: String = self.local.chars().flat_map(|c| if c == '"' || c == '\\' { vec!['\\', c] } else { vec![c] }).collect();
            format!("\"{q}\"@{}", self.domain)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// Not the grammar (501 5.1.3 / 5.1.7).
    Syntax,
    /// A part longer than RFC 5321 4.5.3.1 allows (501 5.5.4 is used for the path).
    TooLong,
}

const LOCAL_MAX: usize = 64;
const DOMAIN_MAX: usize = 255;
const PATH_MAX: usize = 256;

fn atext(c: char) -> bool {
    c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~".contains(c) || !c.is_ascii() && !c.is_control()
}

fn dot_string(s: &str) -> bool {
    !s.is_empty() && s.split('.').all(|a| !a.is_empty() && a.chars().all(atext))
}

fn domain_ok(d: &str) -> bool {
    if let Some(lit) = d.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
        // address literal (4.1.3): an IPv4 address or "IPv6:" and one
        return match lit.strip_prefix("IPv6:").or_else(|| lit.strip_prefix("ipv6:")) {
            Some(v6) => v6.parse::<std::net::Ipv6Addr>().is_ok(),
            None => lit.parse::<std::net::Ipv4Addr>().is_ok(),
        };
    }
    let d = d.strip_suffix('.').unwrap_or(d);
    !d.is_empty()
        && d.split('.').all(|l| {
            !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-') && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || !c.is_ascii() && c.is_alphanumeric() || !c.is_ascii() && is_mark(c))
        })
}

/// Thai vowels and tone marks above and below (and other combining marks) in a U-label.
fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x0300..=0x036F)
}

/// The mailbox of a path's text, `<...>` included. `Ok(None)` is the null path `<>`, allowed only
/// as a reverse path (the caller decides).
pub fn parse_path(s: &str) -> Result<Option<Mailbox>, Problem> {
    let inner = s.strip_prefix('<').and_then(|x| x.strip_suffix('>')).ok_or(Problem::Syntax)?;
    if s.len() > PATH_MAX {
        return Err(Problem::TooLong);
    }
    if inner.is_empty() {
        return Ok(None);
    }
    // a source route "@a,@b:" is ignored (RFC 5321 4.1.1.3, appendix C)
    let inner = if inner.starts_with('@') { inner.split_once(':').ok_or(Problem::Syntax)?.1 } else { inner };
    parse_mailbox(inner).map(Some)
}

pub fn parse_mailbox(s: &str) -> Result<Mailbox, Problem> {
    let (local, domain) = if let Some(rest) = s.strip_prefix('"') {
        // quoted string: up to the closing quote, \x escapes one character
        let mut local = String::new();
        let mut chars = rest.char_indices();
        let mut end = None;
        while let Some((i, c)) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some((_, e)) if !e.is_control() || e == '\t' => local.push(e),
                    _ => return Err(Problem::Syntax),
                },
                '"' => {
                    end = Some(i);
                    break;
                }
                c if c.is_control() => return Err(Problem::Syntax),
                c => local.push(c),
            }
        }
        let end = end.ok_or(Problem::Syntax)?;
        let after = &rest[end + 1..];
        let domain = after.strip_prefix('@').ok_or(Problem::Syntax)?;
        if end > LOCAL_MAX {
            return Err(Problem::TooLong);
        }
        (local, domain)
    } else {
        let (local, domain) = s.rsplit_once('@').ok_or(Problem::Syntax)?;
        if !dot_string(local) {
            return Err(Problem::Syntax);
        }
        if local.len() > LOCAL_MAX {
            return Err(Problem::TooLong);
        }
        (local.to_string(), domain)
    };
    if domain.len() > DOMAIN_MAX {
        return Err(Problem::TooLong);
    }
    if !domain_ok(domain) {
        return Err(Problem::Syntax);
    }
    Ok(Mailbox { local, domain: domain.to_string() })
}

/// `MAIL FROM:` / `RCPT TO:`'s argument split into the path and its parameters (`KEY` or
/// `KEY=VALUE`, keys in capitals). A space after the colon is accepted, as many clients send one.
/// `KEY` or `KEY=VALUE` parameters, keys in capitals.
pub type Params = Vec<(String, Option<String>)>;

pub fn split_args(arg: &str) -> Result<(&str, Params), Problem> {
    let arg = arg.trim_start();
    if !arg.starts_with('<') {
        return Err(Problem::Syntax);
    }
    // the path ends at the first '>' not inside a quoted string
    let mut quoted = false;
    let mut escaped = false;
    let mut end = None;
    for (i, c) in arg.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => escaped = true,
            '"' => quoted = !quoted,
            '>' if !quoted => {
                end = Some(i);
                break;
            }
            _ => {}
        }
    }
    let end = end.ok_or(Problem::Syntax)?;
    let (path, rest) = arg.split_at(end + 1);
    if !rest.is_empty() && !rest.starts_with(' ') {
        return Err(Problem::Syntax);
    }
    let mut params = Vec::new();
    for p in rest.split(' ').filter(|p| !p.is_empty()) {
        let (k, v) = match p.split_once('=') {
            Some((k, v)) => (k, Some(v.to_string())),
            None => (p, None),
        };
        if k.is_empty() || !k.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(Problem::Syntax);
        }
        params.push((k.to_ascii_uppercase(), v));
    }
    if params.len() > 16 {
        return Err(Problem::Syntax);
    }
    Ok((path, params))
}
