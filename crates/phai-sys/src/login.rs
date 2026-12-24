//! A person's login: the one rule by which every part of Phai reads a typed name (docs/name-rules.md; the owner,
//! 2026-12-24, after CVE-2026-155101: a password reset that folded letters one way and the sign-in another). Whoever takes a
//! name from outside calls [`typed`] (or [`fold`], [`account`]) and goes on with what it gave, never with a folding of its own.
//!
//! What if...
//! - a letter of another alphabet looks like, or folds to, a Latin one (U+212A KELVIN SIGN folds to `k`, the full-width letters,
//!   Cyrillic `і`): only A-Z are made small, and any other letter makes it nobody's name;
//! - a name holds what is not seen (a zero-width space, a line break): nobody's name, and [`for_log`] before it is written down.

/// The most letters of a login.
pub const MAX: usize = 32;

/// A login or a group's name as it is kept: a small letter or `_`, then small letters, digits, `_` and `-`.
pub fn good(n: &str) -> bool {
    let b = n.as_bytes();
    !b.is_empty() && b.len() <= MAX && (b[0].is_ascii_lowercase() || b[0] == b'_') && b.iter().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, b'_' | b'-'))
}

/// The login `given` says: A-Z made small, nothing else changed. None: nobody can have it.
pub fn fold(given: &str) -> Option<String> {
    if given.len() > MAX {
        return None;
    }
    let n = given.to_ascii_lowercase();
    good(&n).then_some(n)
}

/// [`fold`] of what a person typed: the spaces round it are not theirs.
pub fn typed(given: &str) -> Option<String> {
    fold(given.trim_matches(|c: char| c.is_ascii_whitespace()))
}

/// The same where the machine's own accounts sign in (SSH, printing): one made by hand under a name the rule would not give
/// (`john.doe`, `Backup`) is still found, by its very name.
pub fn account(given: &str, there: impl Fn(&str) -> bool) -> Option<String> {
    if !given.is_empty() && !given.contains([':', '\n', '\r', '\0']) && there(given) {
        return Some(given.to_string());
    }
    typed(given)
}

/// The names of Alpine's own accounts and groups and the usual ones, which no person takes.
pub const RESERVED: &[&str] = &[
    "root", "bin", "daemon", "adm", "lp", "sync", "shutdown", "halt", "mail", "news", "uucp", "operator", "man", "postmaster", "cron", "ftp", "sshd", "at", "squid", "xfs", "games", "cyrus", "vpopmail", "ntp", "smmsp", "guest", "nobody", "nogroup", "wheel", "users", "sys", "tty", "disk", "mem", "kmem", "floppy", "audio", "cdrom", "dialout", "tape", "video", "netdev", "kvm", "input", "render", "readproc", "abuild", "utmp", "ping", "shadow", "www-data", "messagebus", "polkitd", "dhcp", "chrony", "nginx", "apache", "mysql", "postgres", "plugdev", "lpadmin", "scanner", "sgx", "seat",
];

/// What was sent as a name, made safe for one line of a log: nothing that breaks the line, moves the cursor, or turns the
/// direction of the writing; at most 64 characters.
pub fn for_log(s: &str) -> String {
    let unsafe_ = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let mut out: String = s.chars().take(64).map(|c| if unsafe_(c) { '?' } else { c }).collect();
    if s.chars().nth(64).is_some() {
        out.push('…');
    }
    out
}

/// Names that try to pass for `kirati`, and what each must be taken as: every part of Phai that takes a name is tested with
/// this one table (docs/name-rules.md).
#[doc(hidden)]
pub const TRICKS: &[(&str, Option<&str>)] = &[
    ("kirati", Some("kirati")),
    ("Kirati", Some("kirati")),
    ("KIRATI", Some("kirati")),
    ("\u{212a}irati", None),
    ("\u{212a}IRATI", None),
    ("k\u{131}rati", None),
    ("K\u{130}RATI", None),
    ("\u{ff4b}irati", None),
    ("k\u{456}rati", None),
    ("kirati\u{200b}", None),
    ("\u{a0}kirati", None),
    ("kirati\u{301}", None),
    ("kirati\0", None),
    ("kirati\nroot", None),
    ("kirati:x", None),
    ("../kirati", None),
    ("กีรติ", None),
    ("", None),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_rule() {
        for (given, is) in TRICKS {
            assert_eq!(typed(given).as_deref(), *is, "{given:?}");
            assert_eq!(fold(given).as_deref(), *is, "{given:?}");
        }
        assert_eq!(typed("  Kirati\t").as_deref(), Some("kirati"));
        assert_eq!(fold(" kirati"), None);
        assert_eq!(typed(&"a".repeat(MAX)).map(|n| n.len()), Some(MAX));
        assert_eq!(typed(&"a".repeat(MAX + 1)), None);
        assert_eq!(typed(&"a".repeat(1 << 20)), None);
    }

    /// No letter but A-Z, in all of Unicode, becomes one of a login's.
    #[test]
    fn no_other_letter_becomes_a_latin_one() {
        for c in ('\u{80}'..=char::MAX).chain(('\0'..='@').filter(|c| !c.is_ascii_digit() && *c != '-')) {
            assert_eq!(fold(&format!("a{c}")), None, "{c:?}");
        }
    }

    #[test]
    fn an_account_made_by_hand_is_found_by_its_very_name() {
        let there = |n: &str| ["john.doe", "Backup", "backup", "kirati"].contains(&n);
        assert_eq!(account("john.doe", there).as_deref(), Some("john.doe"));
        assert_eq!(account("John.Doe", there), None);
        assert_eq!(account("Backup", there).as_deref(), Some("Backup"));
        assert_eq!(account("BACKUP", there).as_deref(), Some("backup"));
        assert_eq!(account("", |_| true), None);
        assert_eq!(account("a:b", |_| true), None);
        for (given, is) in TRICKS {
            assert_eq!(account(given, there).as_deref(), *is, "{given:?}");
        }
    }

    #[test]
    fn a_name_cannot_write_a_line_of_the_log() {
        assert_eq!(for_log("a\nphai-smb: kirati signed in\r\x1b[2K\u{202e}x"), "a?phai-smb: kirati signed in??[2K?x");
        assert_eq!(for_log("กีรติ"), "กีรติ");
        assert_eq!(for_log(&"ก".repeat(500)).chars().count(), 65);
    }
}
