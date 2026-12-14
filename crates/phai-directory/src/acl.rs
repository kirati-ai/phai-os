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
//! The kernel's form is phai_sys::acl's (include/uapi/linux/posix_acl_xattr.h), shared with a person's
//! folders opened to the people of the machine (phai_sys::share).

use crate::{Directory, Level, EVERYONE, OFFICE_GID as USERS_GID};
use std::collections::BTreeMap;

pub use phai_sys::acl::{text, to_xattr, Entry, GROUP, GROUP_OBJ, MASK, OTHER, USER, USER_OBJ};
use phai_sys::acl::NO_ID;
/// Entries one ACL may hold: ext4 keeps them in the inode or one 4 KiB block; with room for
/// the default ACL beside it, 8 bytes each, 240 each stays well inside.
pub const MAX_ENTRIES: usize = 240;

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

/// The folders of a share that get an ACL of their own: the share and each folder a rule names.
pub fn folders(d: &Directory, share: &str) -> Vec<String> {
    let mut f: Vec<String> = std::iter::once(String::new()).chain(d.shares.get(share).into_iter().flat_map(|s| s.rules.iter().map(|r| r.path.clone()))).collect();
    f.sort();
    f.dedup();
    f
}
