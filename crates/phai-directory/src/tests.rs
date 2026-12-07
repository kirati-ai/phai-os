use super::*;

fn s(x: &str) -> String {
    x.to_string()
}

fn person(d: &mut Directory, login: &str) {
    d.apply(&Change::AddPerson { login: s(login), display: format!("คุณ {login}"), password: Some(s("$6$salt$hash")) }, 0).unwrap();
}

fn group(d: &mut Directory, name: &str) {
    d.apply(&Change::AddGroup { name: s(name), display: format!("กลุ่ม {name}") }, 0).unwrap();
}

fn put(d: &mut Directory, group: &str, member: &str) -> Result<(), Refused> {
    d.apply(&Change::AddMember { group: s(group), member: s(member) }, 0)
}

fn grant(d: &mut Directory, share: &str, path: &str, who: &str, level: Level) {
    d.apply(&Change::Grant { share: s(share), path: s(path), who: s(who), level }, 0).unwrap();
}

/// An office: somchai is an admin; sales holds somying; staff holds sales.
fn office() -> Directory {
    let mut d = Directory::new();
    for p in ["somchai", "somying", "mana"] {
        person(&mut d, p);
    }
    put(&mut d, ADMINS, "somchai").unwrap();
    group(&mut d, "sales");
    group(&mut d, "staff");
    put(&mut d, "sales", "somying").unwrap();
    put(&mut d, "staff", "sales").unwrap();
    put(&mut d, "staff", "mana").unwrap();
    d.apply(&Change::AddShare { name: s("Documents"), display: s("เอกสาร"), dir: None }, 0).unwrap();
    d
}

#[test]
fn names_and_ids() {
    let mut d = Directory::new();
    for bad in ["", "Somchai", "1abc", "a b", "สมชาย", &"a".repeat(33), "a:b"] {
        assert_eq!(d.apply(&Change::AddPerson { login: s(bad), display: s("x"), password: None }, 0), Err(Refused::BadName(s(bad))));
    }
    assert_eq!(d.apply(&Change::AddPerson { login: s("root"), display: s("x"), password: None }, 0), Err(Refused::Reserved(s("root"))));
    assert_eq!(d.apply(&Change::AddPerson { login: s("a"), display: s(" x"), password: None }, 0), Err(Refused::BadDisplay));
    assert_eq!(d.apply(&Change::AddPerson { login: s("a"), display: s("x\ny"), password: None }, 0), Err(Refused::BadDisplay));
    person(&mut d, "somchai");
    assert_eq!(d.people["somchai"].uid, FIRST_ID + 1);
    assert_eq!(d.apply(&Change::AddGroup { name: s("somchai"), display: s("x") }, 0), Err(Refused::Taken(s("somchai"))), "one namespace");
    group(&mut d, "sales");
    assert_eq!(d.groups["sales"].gid, FIRST_ID + 2);
    // an id is never given twice
    d.apply(&Change::RemoveGroup { name: s("sales") }, 0).unwrap();
    group(&mut d, "sales");
    assert_eq!(d.groups["sales"].gid, FIRST_ID + 3);
    // the machine's own names are refused too
    d.reserve(["postfix", "somchai"]);
    assert_eq!(d.apply(&Change::AddGroup { name: s("postfix"), display: s("x") }, 0), Err(Refused::Reserved(s("postfix"))));
    assert!(d.apply(&Change::SetPerson { login: s("somchai"), display: Some(s("สมชาย ใจดี")), enabled: None, expires: None, must_change: None }, 0).is_ok(), "its own name stays its own");
    // a new person with no password must set one
    d.apply(&Change::AddPerson { login: s("mana"), display: s("มานะ"), password: None }, 0).unwrap();
    assert!(d.people["mana"].must_change);
}

#[test]
fn nested_groups_and_loops() {
    let mut d = office();
    let mut g: Vec<_> = d.groups_of("somying").collect();
    g.sort();
    assert_eq!(g, ["sales", "staff"]);
    assert_eq!(d.people_in("staff"), ["mana", "somying"]);
    assert_eq!(put(&mut d, "sales", "staff"), Err(Refused::Loop { group: s("sales"), member: s("staff") }));
    assert_eq!(put(&mut d, "sales", "sales"), Err(Refused::Loop { group: s("sales"), member: s("sales") }));
    group(&mut d, "a");
    put(&mut d, "a", "staff").unwrap();
    assert!(matches!(put(&mut d, "sales", "a"), Err(Refused::Loop { .. })), "three deep");
    assert_eq!(put(&mut d, "sales", "nobody2"), Err(Refused::NoSuch(s("nobody2"))));
    // taken out: no longer in either
    d.apply(&Change::RemoveMember { group: s("staff"), member: s("sales") }, 0).unwrap();
    assert_eq!(d.groups_of("somying").collect::<Vec<_>>(), ["sales"]);
}

#[test]
fn rights_deny_wins_and_folders_inherit() {
    let mut d = office();
    grant(&mut d, "Documents", "", "staff", Level::Read);
    grant(&mut d, "Documents", "sales", "sales", Level::ReadWrite);
    grant(&mut d, "Documents", "sales/secret", "somying", Level::Deny);
    grant(&mut d, "Documents", "", "somchai", Level::Manage);
    assert_eq!(d.access("somying", "Documents", "", 0), Level::Read);
    assert_eq!(d.access("somying", "Documents", "sales", 0), Level::ReadWrite);
    assert_eq!(d.access("somying", "Documents", "sales/2026", 0), Level::ReadWrite, "a folder below inherits");
    assert_eq!(d.access("somying", "Documents", "sales/secret", 0), Level::None, "deny wins");
    assert_eq!(d.access("somying", "Documents", "sales/secret/x", 0), Level::None);
    assert_eq!(d.access("somying", "Documents", "salesman", 0), Level::Read, "a name that only starts the same is another folder");
    assert_eq!(d.access("mana", "Documents", "sales", 0), Level::Read);
    assert_eq!(d.access("somchai", "Documents", "sales", 0), Level::Manage);
    assert_eq!(d.access("somchai", "Nothing", "", 0), Level::None);
    // everyone, then a group denied: deny wins over everyone
    grant(&mut d, "Documents", "public", EVERYONE, Level::ReadWrite);
    grant(&mut d, "Documents", "public", "sales", Level::Deny);
    assert_eq!(d.access("mana", "Documents", "public", 0), Level::ReadWrite);
    assert_eq!(d.access("somying", "Documents", "public", 0), Level::None);
    // a rule set again replaces; level none removes it
    grant(&mut d, "Documents", "public", "sales", Level::None);
    assert_eq!(d.access("somying", "Documents", "public", 0), Level::ReadWrite);
    // disabled or out of time: nothing
    d.apply(&Change::SetPerson { login: s("mana"), display: None, enabled: Some(false), expires: None, must_change: None }, 0).unwrap();
    assert_eq!(d.access("mana", "Documents", "", 0), Level::None);
    d.apply(&Change::SetPerson { login: s("somying"), display: None, enabled: None, expires: Some(Some(100)), must_change: None }, 0).unwrap();
    assert_eq!(d.access("somying", "Documents", "", 99), Level::Read);
    assert_eq!(d.access("somying", "Documents", "", 100), Level::None);
    for bad in ["/a", "a/", "a//b", "..", "a/../b", "."] {
        assert_eq!(d.apply(&Change::Grant { share: s("Documents"), path: s(bad), who: s("mana"), level: Level::Read }, 0), Err(Refused::BadPath(s(bad))));
    }
}

#[test]
fn a_delete_leaves_nothing_behind() {
    let mut d = office();
    grant(&mut d, "Documents", "", "sales", Level::Read);
    grant(&mut d, "Documents", "x", "somying", Level::ReadWrite);
    assert_eq!(d.uses("sales"), ["member of staff", "read on Documents/"]);
    d.apply(&Change::RemoveGroup { name: s("sales") }, 0).unwrap();
    assert!(d.uses("sales").is_empty());
    assert!(!d.groups["staff"].groups.contains("sales"));
    d.apply(&Change::RemovePerson { login: s("somying") }, 0).unwrap();
    assert!(d.shares["Documents"].rules.is_empty());
    // the next with that name gets none of it
    person(&mut d, "somying");
    assert_eq!(d.access("somying", "Documents", "x", 0), Level::None);
    assert_eq!(d.apply(&Change::RemoveGroup { name: s(ADMINS) }, 0), Err(Refused::Builtin(s(ADMINS))));
}

#[test]
fn the_last_admin_stays() {
    let mut d = office();
    let off = Change::SetPerson { login: s("somchai"), display: None, enabled: Some(false), expires: None, must_change: None };
    assert_eq!(d.apply(&off, 0), Err(Refused::LastAdmin));
    assert_eq!(d.apply(&Change::RemovePerson { login: s("somchai") }, 0), Err(Refused::LastAdmin));
    assert_eq!(d.apply(&Change::RemoveMember { group: s(ADMINS), member: s("somchai") }, 0), Err(Refused::LastAdmin));
    assert_eq!(d.apply(&Change::SetPerson { login: s("somchai"), display: None, enabled: None, expires: Some(Some(10)), must_change: None }, 20), Err(Refused::LastAdmin), "expired is not an admin");
    assert!(d.people["somchai"].enabled, "refused: nothing changed");
    // an admin through a group counts
    put(&mut d, ADMINS, "sales").unwrap();
    d.apply(&off, 0).unwrap();
    assert_eq!(d.admins(0), ["somying"]);
    // a new directory has none, and may be set up from there
    let mut fresh = Directory::new();
    person(&mut fresh, "a");
    assert!(fresh.admins(0).is_empty());
}

#[test]
fn the_file_round_trips_and_refuses_what_is_wrong() {
    let mut d = office();
    grant(&mut d, "Documents", "sales", "sales", Level::ReadWrite);
    d.apply(&Change::SetPerson { login: s("mana"), display: None, enabled: Some(false), expires: Some(Some(1_800_000_000)), must_change: Some(false) }, 0).unwrap();
    let text = d.to_text();
    let back = Directory::parse(&text).unwrap();
    assert_eq!(back.to_text(), text);
    assert_eq!(back.access("somying", "Documents", "sales", 0), Level::ReadWrite);
    assert_eq!(back.people["mana"].expires, Some(1_800_000_000));
    // edited by hand into something a change would refuse
    let twice = text.replacen(&format!("\"uid\":{}", FIRST_ID + 2), &format!("\"uid\":{}", FIRST_ID + 1), 1);
    assert!(matches!(Directory::parse(&twice), Err(Refused::BadFile(_))), "two people with one id");
    let looped = text.replace("\"name\":\"sales\",\"display\":\"กลุ่ม sales\",\"gid\":20004,\"people\":[\"somying\"],\"groups\":[]", "\"name\":\"sales\",\"display\":\"กลุ่ม sales\",\"gid\":20004,\"people\":[\"somying\"],\"groups\":[\"staff\"]");
    assert_ne!(looped, text, "the test changed the file");
    assert!(matches!(Directory::parse(&looped), Err(Refused::Loop { .. })));
    let ghost = text.replace("[\"somying\"]", "[\"ghost\"]");
    assert_eq!(Directory::parse(&ghost).err(), Some(Refused::NoSuch(s("ghost"))));
    assert!(Directory::parse("{}").is_err());
    assert!(Directory::parse("not json").is_err());
    let plain = text.replace("$6$salt$hash", "plain");
    assert!(Directory::parse(&plain).is_err(), "a password is only ever a hash");
}

#[test]
fn as_linux_files() {
    let mut d = office();
    d.apply(&Change::SetPerson { login: s("mana"), display: Some(s("มานะ: ฝ่าย, บัญชี")), enabled: Some(false), expires: Some(Some(86400 * 20000)), must_change: Some(false) }, 0).unwrap();
    let old_passwd = "root:x:0:0:root:/root:/bin/sh\nold:x:20099:100::/home/old:/sbin/nologin\nalice:x:1000:1000::/home/alice:/bin/sh\n";
    let p = linux::passwd(old_passwd, &d);
    assert!(p.starts_with("root:x:0:0:root:/root:/bin/sh\nalice:x:1000:"), "the system's lines kept, in order:\n{p}");
    assert!(!p.contains("old:"), "a directory line no longer in it is gone");
    assert!(p.contains(&format!("mana:x:{}:19999:มานะ  ฝ่าย  บัญชี:/home/mana:/sbin/nologin\n", d.people["mana"].uid)));
    let g = linux::group("wheel:x:10:root\n", &d);
    assert!(g.starts_with("wheel:x:10:root\n"));
    assert!(g.contains("staff:x:20005:mana,somying\n"), "nested members spelled out:\n{g}");
    assert!(g.contains("admins:x:20000:somchai\n"));
    let sh = linux::shadow("root:*:0:0:99999:7:::\nold:$6$x:1:0:99999:7:::\n", old_passwd, &d, 86400 * 100);
    assert!(sh.starts_with("root:*:0:0:99999:7:::\n"));
    assert!(!sh.contains("old:"));
    assert!(sh.contains("mana:!$6$salt$hash:100:0:99999:7::20000:\n"), "{sh}");
    assert!(sh.contains("somchai:$6$salt$hash:100:"));
    assert_eq!(linux::names(old_passwd, "wheel:x:10:root\n"), ["root", "alice", "wheel"]);
}

#[test]
fn a_thousand_people_in_a_hundred_groups() {
    // each change makes every person's groups again: it must stay quick at an office's size
    let mut d = Directory::new();
    let t = std::time::Instant::now();
    for i in 0..1000 {
        d.change(&Change::AddPerson { login: format!("p{i}"), display: format!("คน {i}"), password: None }).unwrap();
    }
    for g in 0..100 {
        d.change(&Change::AddGroup { name: format!("g{g}"), display: format!("กลุ่ม {g}") }).unwrap();
        for i in (g..1000).step_by(10) {
            d.change(&Change::AddMember { group: format!("g{g}"), member: format!("p{i}") }).unwrap();
        }
        if g > 0 {
            d.change(&Change::AddMember { group: format!("g{g}"), member: format!("g{}", g - 1) }).unwrap();
        }
    }
    d.rebuild();
    put(&mut d, ADMINS, "p0").unwrap();
    let one = std::time::Instant::now();
    put(&mut d, "g5", "p1").unwrap();
    let per_change = one.elapsed();
    assert_eq!(d.groups_of("p0").count(), 101, "in g0 and so every gN above it, and admins");
    assert!(per_change.as_millis() < 2000, "one change took {per_change:?}");
    eprintln!("1000 people, 100 nested groups: built in {:?}, one change {per_change:?}", t.elapsed());
}

#[test]
fn changes_as_json() {
    let h = |p: &str| format!("$6$t${}", p.len());
    let c = |j: &str| change_from_value(&phai_json::parse(j).unwrap(), &h);
    assert_eq!(c(r#"{"op":"add-person","login":"mana","display":"มานะ","password":"12345678"}"#), Ok(Change::AddPerson { login: s("mana"), display: s("มานะ"), password: Some(s("$6$t$8")) }));
    assert_eq!(c(r#"{"op":"add-person","login":"mana","display":"มานะ","password":"1234"}"#), Err(s("a password is at least 8 letters")));
    assert_eq!(c(r#"{"op":"add-person","login":"mana","dispaly":"x"}"#), Err(s("add-person takes no \"dispaly\"")));
    assert_eq!(c(r#"{"op":"set-person","login":"mana","expires":null,"enabled":false}"#), Ok(Change::SetPerson { login: s("mana"), display: None, enabled: Some(false), expires: Some(None), must_change: None }));
    assert_eq!(c(r#"{"op":"grant","share":"D","who":"*","level":"read"}"#), Ok(Change::Grant { share: s("D"), path: s(""), who: s("*"), level: Level::Read }));
    assert!(c(r#"{"op":"grant","share":"D","who":"*","level":"all"}"#).is_err());
    assert!(c(r#"{"op":"reboot"}"#).is_err());
    assert!(c(r#"{"login":"x"}"#).is_err());
    // shown: no hashes
    let d = office();
    let v = shown(&d, 0).to_json();
    assert!(!v.contains("$6$"), "{v}");
    assert!(v.contains(r#""has_password":true"#) && v.contains(r#""admins":["somchai"]"#));
}

#[test]
fn rights_as_acls() {
    let mut d = office();
    let (somchai, somying, mana) = (d.people["somchai"].uid, d.people["somying"].uid, d.people["mana"].uid);
    let (sales, staff) = (d.groups["sales"].gid, d.groups["staff"].gid);
    // no rules: only root
    assert_eq!(acl::text(&acl::entries(&d, "Documents", "", 0).unwrap()), "user::rwx,group::---,other::---");
    grant(&mut d, "Documents", "", "staff", Level::Read);
    grant(&mut d, "Documents", "sales", "sales", Level::ReadWrite);
    grant(&mut d, "Documents", "sales", "somying", Level::Deny);
    grant(&mut d, "Documents", "", "somchai", Level::Manage);
    assert_eq!(acl::text(&acl::entries(&d, "Documents", "", 0).unwrap()), format!("user::rwx,user:{somchai}:rwx,group::---,group:{staff}:r-x,mask::rwx,other::---"));
    // in sales: staff reads, sales writes, somying (in both) denied by her own entry
    let e = acl::entries(&d, "Documents", "sales", 0).unwrap();
    assert_eq!(acl::text(&e), format!("user::rwx,user:{somchai}:rwx,user:{somying}:---,group::---,group:{sales}:rwx,group:{staff}:r-x,mask::rwx,other::---"));
    // the kernel's form: version 2, then tag, perm, id, little-endian, sorted
    let x = acl::to_xattr(&e);
    assert_eq!(x.len(), 4 + 8 * e.len());
    assert_eq!(&x[..12], &[2, 0, 0, 0, 1, 0, 7, 0, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(&x[12..20], &[[2u8, 0, 7, 0].as_slice(), &somchai.to_le_bytes()].concat()[..]);
    // a group's deny: its members get their own entries, everyone else keeps the group entry
    grant(&mut d, "Documents", "", EVERYONE, Level::Read);
    grant(&mut d, "Documents", "", "sales", Level::Deny);
    let e = acl::text(&acl::entries(&d, "Documents", "", 0).unwrap());
    assert!(e.contains(&format!("user:{somying}:---")) && e.contains(&format!("group:{OFFICE_GID}:r-x")) && !e.contains(&format!("user:{mana}:")), "{e}");
    // a disabled person: their own entry, whatever their groups give
    d.apply(&Change::SetPerson { login: s("mana"), display: None, enabled: Some(false), expires: None, must_change: None }, 0).unwrap();
    assert!(acl::text(&acl::entries(&d, "Documents", "", 0).unwrap()).contains(&format!("user:{mana}:---")));
    assert_eq!(acl::folders(&d, "Documents"), ["", "sales"]);
    // too many people one by one: refused with what to do instead
    for i in 0..300 {
        person(&mut d, &format!("p{i}"));
        grant(&mut d, "Documents", "", &format!("p{i}"), Level::ReadWrite);
    }
    assert!(acl::entries(&d, "Documents", "", 0).unwrap_err().contains("give rights to groups"));
}
