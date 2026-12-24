//! Who has a mail box, read from the machine's own files (docs/mail.md, "ใครมีกล่องเมล"): the
//! directory's people are passwd's lines with ids 20000-59999, its groups (already flattened by
//! phai-directory: every member at any depth) are group's lines with ids 19999-59999 (`office`,
//! 19999, is everyone). shadow says who is closed (`!`) or expired. Pure: text in.

use std::collections::BTreeMap;

/// The directory's ids (phai-directory: OFFICE_GID 19999, people and groups from 20000 to LAST_ID).
pub const OFFICE_GID: u32 = 19999;
pub const FIRST_ID: u32 = 20000;
pub const LAST_ID: u32 = 59999;

/// Where postmaster@ and abuse@ go when the office has no admins (RFC 5321 4.5.1 needs it).
pub const POSTMASTER_BOX: &str = "postmaster";

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Book {
    /// login (small letters) → may receive
    pub people: BTreeMap<String, bool>,
    /// group name (small letters) → members (logins)
    pub groups: BTreeMap<String, Vec<String>>,
    /// The office's domains, small letters, the machine's own first.
    pub domains: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Lookup {
    /// The boxes it goes to (logins, or [`POSTMASTER_BOX`]).
    Boxes(Vec<String>),
    /// Not one of the office's domains (a relay: refused on port 25).
    NotOurs,
    /// No such address.
    NoSuch,
    /// The account is closed or expired, or the group has no one who may receive.
    Closed,
}

fn id_of(line: &str) -> Option<u32> {
    line.split(':').nth(2)?.parse().ok()
}

impl Book {
    /// `today` is days since 1970-01-01 (shadow's own count). `shadow` None: it could not be
    /// read, and everyone is taken as open (the files say who exists; mail is not lost).
    pub fn read(passwd: &str, group: &str, shadow: Option<&str>, domains: &[String], today: u64) -> Book {
        let mut b = Book { domains: domains.iter().map(|d| d.trim_end_matches('.').to_ascii_lowercase()).collect(), ..Book::default() };
        for l in passwd.lines() {
            let Some(id) = id_of(l) else { continue };
            if !(FIRST_ID..=LAST_ID).contains(&id) {
                continue;
            }
            let login = l.split(':').next().unwrap_or("").to_ascii_lowercase();
            if login.is_empty() {
                continue;
            }
            let open = match shadow.map(|s| phai_ssh::auth::shadow_entry(s, &login)) {
                None => true,
                Some(None) => false,
                Some(Some(e)) => !phai_ssh::auth::locked(&e.hash) && !e.expired(today),
            };
            b.people.insert(login, open);
        }
        for l in group.lines() {
            let Some(id) = id_of(l) else { continue };
            if !(OFFICE_GID..=LAST_ID).contains(&id) {
                continue;
            }
            let f: Vec<&str> = l.split(':').collect();
            let members = f.get(3).map(|m| m.split(',').map(|x| x.trim().to_ascii_lowercase()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
            b.groups.insert(f[0].to_ascii_lowercase(), members);
        }
        b
    }

    /// Whose box `name`, as typed at a sign-in, opens: a login, or their address at one of the office's domains. None: nobody's,
    /// or someone who may not sign in.
    pub fn login(&self, name: &str) -> Option<String> {
        let name = name.trim_matches(|c: char| c.is_ascii_whitespace());
        let local = match name.rsplit_once('@') {
            Some((l, d)) if self.ours(&d.trim_end_matches('.').to_ascii_lowercase()) => l,
            _ => name,
        };
        phai_sys::login::fold(local).filter(|l| self.people.get(l) == Some(&true))
    }

    pub fn ours(&self, domain_key: &str) -> bool {
        self.domains.iter().any(|d| d == domain_key)
    }

    /// Where `local@domain` goes. A person's name wins over a group's; postmaster@ and abuse@ go
    /// to the office's admins (the group `admins`), or to [`POSTMASTER_BOX`] when it has none.
    pub fn lookup(&self, local: &str, domain_key: &str) -> Lookup {
        if !self.ours(domain_key) {
            return Lookup::NotOurs;
        }
        let Some(local) = phai_sys::login::fold(local) else { return Lookup::NoSuch };
        if let Some(open) = self.people.get(&local) {
            return if *open { Lookup::Boxes(vec![local]) } else { Lookup::Closed };
        }
        if local == "postmaster" || local == "abuse" {
            let admins = self.open_members("admins");
            return Lookup::Boxes(if admins.is_empty() { vec![POSTMASTER_BOX.to_string()] } else { admins });
        }
        if self.groups.contains_key(&local) {
            let m = self.open_members(&local);
            return if m.is_empty() { Lookup::Closed } else { Lookup::Boxes(m) };
        }
        Lookup::NoSuch
    }

    fn open_members(&self, group: &str) -> Vec<String> {
        let mut out: Vec<String> = self.groups.get(group).map(|m| m.iter().filter(|p| self.people.get(*p) == Some(&true)).cloned().collect()).unwrap_or_default();
        out.sort();
        out.dedup();
        out
    }
}
