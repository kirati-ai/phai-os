//! The rights of a share as POSIX ACLs on its folders (docs/directory.md, "ระบบไฟล์บังคับเองด้วย"),
//! so the file system holds the line even if a program does not.
//!
//! A POSIX ACL has no "deny", and a group's entry cannot be cut back by another group's: Linux
//! (fs/posix_acl.c, posix_acl_permission) looks at the owner, then a named user's entry for the
//! caller (and stops there), then every group entry the caller is in (any that allows, allows),
//! then "other". So each folder gets:
//!
//! - owner root `rwx`, owning group `---`, other `---`;
//! - a group entry for each group an allowing rule names, at the most the rules give it;
//!   everyone ([`crate::EVERYONE`]) is the group `office` ([`crate::OFFICE_GID`]), every
//!   person's own group (the Server's local users are not in it);
//! - a named user entry for each person whose right (deny wins, folders inherit: [`crate::Directory::access`])
//!   is not what their group entries would give: a deny, a person's own rule, a group's deny;
//! - the mask, the union of the named entries.
//!
//! The same list goes in the folder's default ACL, so what is made in it later inherits it.
//! Read is `r-x` (a folder needs x to be entered), read-write and manage are `rwx`.
//!
//! The kernel's form (include/uapi/linux/posix_acl_xattr.h): a u32 version 2, then entries of
//! u16 tag, u16 perm, u32 id, little-endian, in the order of their tags and then ids.

use crate::{Directory, Level, EVERYONE, OFFICE_GID as USERS_GID};
use std::collections::BTreeMap;

pub const USER_OBJ: u16 = 0x01;
pub const USER: u16 = 0x02;
pub const GROUP_OBJ: u16 = 0x04;
pub const GROUP: u16 = 0x08;
pub const MASK: u16 = 0x10;
pub const OTHER: u16 = 0x20;
const NO_ID: u32 = u32::MAX;
/// Entries one ACL may hold: ext4 keeps them in the inode or one 4 KiB block; with room for
/// the default ACL beside it, 8 bytes each, 240 each stays well inside.
pub const MAX_ENTRIES: usize = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub tag: u16,
    pub id: u32,
    pub perm: u16,
}

pub fn perm(l: Level) -> u16 {
    match l {
        Level::None | Level::Deny => 0,
        Level::Read => 5,
        Level::ReadWrite | Level::Manage => 7,
    }
}

/// The ACL of `path` in `share` at `now`, or why it cannot be one.
pub fn entries(d: &Directory, share: &str, path: &str, now: u64) -> Result<Vec<Entry>, String> {
    let s = d.shares.get(share).ok_or_else(|| format!("no share {share}"))?;
    let covers = |a: &str| a.is_empty() || a == path || (path.len() > a.len() && path.starts_with(a) && path.as_bytes()[a.len()] == b'/');
    // each group an allowing rule here names: the most it is given
    let mut groups: BTreeMap<u32, Level> = BTreeMap::new();
    for r in s.rules.iter().filter(|r| covers(&r.path) && r.level != Level::Deny) {
        let gid = if r.who == EVERYONE { Some(USERS_GID) } else { d.groups.get(&r.who).map(|g| g.gid) };
        if let Some(gid) = gid {
            let e = groups.entry(gid).or_insert(Level::None);
            *e = (*e).max(r.level);
        }
    }
    // each person whose own right is not what those entries give them
    let mut users = vec![];
    for p in d.people.values() {
        let mine = if d.active(&p.login, now) { d.access(&p.login, share, path, now) } else { Level::None };
        let theirs = std::iter::once(USERS_GID).chain(d.groups_of(&p.login).filter_map(|g| d.groups.get(g)).map(|g| g.gid));
        let by_groups = theirs.filter_map(|gid| groups.get(&gid)).map(|l| perm(*l)).fold(None, |a: Option<u16>, b| Some(a.unwrap_or(0) | b));
        // no group entry of theirs: Linux goes on to "other", which is ---
        if by_groups.unwrap_or(0) != perm(mine) {
            users.push(Entry { tag: USER, id: p.uid, perm: perm(mine) });
        }
    }
    let mut out = vec![Entry { tag: USER_OBJ, id: NO_ID, perm: 7 }, Entry { tag: GROUP_OBJ, id: NO_ID, perm: 0 }, Entry { tag: OTHER, id: NO_ID, perm: 0 }];
    out.extend(users);
    out.extend(groups.iter().map(|(gid, l)| Entry { tag: GROUP, id: *gid, perm: perm(*l) }));
    if out.len() > 3 {
        let mask = out.iter().filter(|e| e.tag == USER || e.tag == GROUP).fold(0, |m, e| m | e.perm);
        out.push(Entry { tag: MASK, id: NO_ID, perm: mask });
    }
    if out.len() > MAX_ENTRIES {
        return Err(format!("{share}/{path} would need {} ACL entries (at most {MAX_ENTRIES}): give rights to groups rather than to people one by one", out.len()));
    }
    out.sort();
    Ok(out)
}

/// The xattr's bytes (`system.posix_acl_access` / `system.posix_acl_default`).
pub fn to_xattr(entries: &[Entry]) -> Vec<u8> {
    let mut b = 2u32.to_le_bytes().to_vec();
    for e in entries {
        b.extend_from_slice(&e.tag.to_le_bytes());
        b.extend_from_slice(&e.perm.to_le_bytes());
        b.extend_from_slice(&e.id.to_le_bytes());
    }
    b
}

/// As `getfacl` writes it, for the log and the tests.
pub fn text(entries: &[Entry]) -> String {
    let p = |x: u16| format!("{}{}{}", if x & 4 != 0 { 'r' } else { '-' }, if x & 2 != 0 { 'w' } else { '-' }, if x & 1 != 0 { 'x' } else { '-' });
    entries
        .iter()
        .map(|e| match e.tag {
            USER_OBJ => format!("user::{}", p(e.perm)),
            USER => format!("user:{}:{}", e.id, p(e.perm)),
            GROUP_OBJ => format!("group::{}", p(e.perm)),
            GROUP => format!("group:{}:{}", e.id, p(e.perm)),
            MASK => format!("mask::{}", p(e.perm)),
            _ => format!("other::{}", p(e.perm)),
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The folders of a share that get an ACL of their own: the share and each folder a rule names.
pub fn folders(d: &Directory, share: &str) -> Vec<String> {
    let mut f: Vec<String> = std::iter::once(String::new()).chain(d.shares.get(share).into_iter().flat_map(|s| s.rules.iter().map(|r| r.path.clone()))).collect();
    f.sort();
    f.dedup();
    f
}
