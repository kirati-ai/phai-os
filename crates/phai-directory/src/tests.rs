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

// ---------------------------------------------------------------- signing in (sign.rs)

fn with_password(d: &mut Directory, login: &str, password: &str) {
    let h = phai_crypto::shacrypt::sha512_crypt(password.as_bytes(), b"saltsalt", None);
    d.apply(&Change::SetPassword { login: s(login), hash: h }, 0).unwrap();
}

#[test]
fn signing_in_on_the_server() {
    use sign::No;
    let mut d = office();
    with_password(&mut d, "somying", "รหัสผ่านยาวๆ");
    let a = d.sign_in("somying", "รหัสผ่านยาวๆ", 10).unwrap();
    assert_eq!((a.login.as_str(), a.uid, a.must_change), ("somying", d.people["somying"].uid, false));
    // every level of nesting: sales, and staff that holds sales
    let mut names: Vec<&str> = a.groups.iter().map(|g| g.0.as_str()).collect();
    names.sort();
    assert_eq!(names, ["sales", "staff"]);
    // wrong password, no such person, no password at all: one answer
    assert_eq!(d.sign_in("somying", "รหัสผ่านยาว", 10), Err(No::Wrong));
    assert_eq!(d.sign_in("nobody", "รหัสผ่านยาวๆ", 10), Err(No::Wrong));
    d.apply(&Change::AddPerson { login: s("new"), display: s("คนใหม่"), password: None }, 0).unwrap();
    assert_eq!(d.sign_in("new", "", 10), Err(No::Wrong));
    // turned off: said only with the right password
    d.apply(&Change::SetPerson { login: s("somying"), display: None, enabled: Some(false), expires: None, must_change: None }, 0).unwrap();
    assert_eq!(d.sign_in("somying", "รหัสผ่านยาวๆ", 10), Err(No::Off));
    assert_eq!(d.sign_in("somying", "x", 10), Err(No::Wrong));
    // expired
    d.apply(&Change::SetPerson { login: s("somying"), display: None, enabled: Some(true), expires: Some(Some(100)), must_change: Some(true) }, 0).unwrap();
    assert!(d.sign_in("somying", "รหัสผ่านยาวๆ", 99).unwrap().must_change);
    assert_eq!(d.sign_in("somying", "รหัสผ่านยาวๆ", 100), Err(No::Off));
    for n in [No::Wrong, No::Off, No::TooFast] {
        assert_eq!(No::from_word(n.word()), Some(n));
    }
}

#[test]
fn an_account_through_json_and_what_is_refused() {
    let mut d = office();
    with_password(&mut d, "somying", "รหัสผ่านยาวๆ");
    let a = d.sign_in("somying", "รหัสผ่านยาวๆ", 0).unwrap();
    let back = sign::Account::from_value(&phai_json::parse(&a.to_value().to_json()).unwrap()).unwrap();
    assert_eq!(back, a);
    let bad = |edit: &dyn Fn(&mut String)| {
        let mut t = a.to_value().to_json();
        edit(&mut t);
        sign::Account::from_value(&phai_json::parse(&t).unwrap())
    };
    assert!(bad(&|t| *t = t.replace("\"somying\"", "\"root:x:0:0\"")).is_err(), "a name with ':'");
    assert!(bad(&|t| *t = t.replace(&format!("\"uid\":{}", a.uid), "\"uid\":0")).is_err(), "uid 0");
    assert!(bad(&|t| *t = t.replace(&format!("\"uid\":{}", a.uid), "\"uid\":1000")).is_err(), "a local uid");
    assert!(bad(&|t| *t = t.replace("\"sales\"", "\"office\"")).is_err(), "the office's own group");
    assert!(bad(&|t| *t = t.replace("กลุ่ม sales", "a\\u0001b")).is_err(), "a control character");
}

#[test]
fn remembered_on_a_desktop() {
    let mut d = office();
    with_password(&mut d, "somying", "รหัสผ่านยาวๆ");
    with_password(&mut d, "mana", "รหัสผ่านของมานะ");
    let somying = d.sign_in("somying", "รหัสผ่านยาวๆ", 0).unwrap();
    let mana = d.sign_in("mana", "รหัสผ่านของมานะ", 0).unwrap();
    let passwd = "root:x:0:0:root:/root:/bin/sh\nrung:x:1000:1000:รุ่ง:/home/rung:/bin/sh\n";
    let group = "root:x:0:root\nwheel:x:10:root,rung\nrung:x:1000:\n";
    let shadow = "root:*:0:0:::::\nrung:$6$a$b:20000:0:99999:7:::\n";
    let (p, g, s1) = sign::remember(passwd, group, shadow, &somying, "$6$x$y", 20425).unwrap();
    assert!(p.starts_with(passwd), "the machine's own lines stay, in their place");
    assert!(p.ends_with(&format!("somying:x:{}:19999:คุณ somying:/home/somying:/bin/sh\n", somying.uid)));
    assert!(g.contains("office:x:19999:somying\n") && g.contains(":somying\n") && g.starts_with(group));
    assert!(s1.ends_with("somying:$6$x$y:20425:0:99999:7:::\n") && s1.starts_with(shadow));
    assert!(sign::is_office(&p, "somying") && !sign::is_office(&p, "rung"));

    // a second person: both stay; staff holds both
    let (p, g, s2) = sign::remember(&p, &g, &s1, &mana, "$6$m$n", 20425).unwrap();
    assert!(p.contains("somying:x:") && p.contains("mana:x:"));
    assert!(g.contains("office:x:19999:somying,mana\n"));
    let staff = g.lines().find(|l| l.starts_with("staff:")).unwrap();
    assert!(staff.ends_with(":somying,mana"), "{staff}");
    assert!(s2.contains("somying:$6$x$y") && s2.contains("mana:$6$m$n"));

    // somying signs in again after leaving sales: out of sales, the empty group gone; a new hash
    let mut d2 = d.clone();
    d2.apply(&Change::RemoveMember { group: s("sales"), member: s("somying") }, 0).unwrap();
    let again = d2.sign_in("somying", "รหัสผ่านยาวๆ", 0).unwrap();
    let (p3, g3, s3) = sign::remember(&p, &g, &s2, &again, "$6$z$z", 20426).unwrap();
    assert!(!g3.contains("sales:"), "{g3}");
    assert!(g3.lines().find(|l| l.starts_with("staff:")).unwrap().ends_with(":mana"), "staff holds sales no more for her");
    assert_eq!(p3.lines().filter(|l| l.starts_with("somying:")).count(), 1);
    assert_eq!(s3.lines().filter(|l| l.starts_with("somying:")).count(), 1);
    assert!(s3.contains("somying:$6$z$z:20426"));

    // turned off: her remembered password is locked, a local person's never is
    let l = sign::lock(&p3, &s3, "somying");
    assert!(l.contains("somying:!$6$z$z:20426"));
    assert_eq!(sign::lock(&p3, &l, "somying"), l, "locked once");
    assert_eq!(sign::lock(&p3, &l, "rung"), l, "a local account is the machine's own");

    // a local account of that name is never taken over
    let local = sign::Account { login: s("rung"), ..somying.clone() };
    assert_eq!(sign::remember(passwd, group, shadow, &local, "$6$x$y", 1), Err(sign::Clash::Name(s("rung"))));
    let wheel = sign::Account { groups: vec![(s("wheel"), 20500, s("ผู้ดูแล"))], ..somying.clone() };
    assert_eq!(sign::remember(passwd, group, shadow, &wheel, "$6$x$y", 1), Err(sign::Clash::Name(s("wheel"))));
}

#[test]
fn policies_the_strictest_wins() {
    let mut d = Directory::new();
    person(&mut d, "somchai");
    person(&mut d, "mana");
    group(&mut d, "sales");
    group(&mut d, "staff");
    put(&mut d, "staff", "sales").unwrap();
    put(&mut d, "sales", "somchai").unwrap();
    let pol = |v: &str| Policy::from_value(&phai_json::parse(v).unwrap(), true).unwrap();
    let set = |d: &mut Directory, who: &str, p: Policy| d.apply(&Change::SetPolicy { who: s(who), policy: p }, 0);

    // none: passwords of 8, nothing else
    assert!(d.policy_for("somchai").is_empty());
    assert_eq!(d.password_ok("somchai", "12345678"), Ok(()));
    assert_eq!(d.password_ok("somchai", "1234567"), Err(Refused::Short(8)));

    set(&mut d, "*", pol(r#"{"password_min":10,"lock_minutes":30}"#)).unwrap();
    set(&mut d, "staff", pol(r#"{"lock_minutes":10,"deny_programs":["foot"]}"#)).unwrap();
    set(&mut d, "sales", pol(r#"{"password_min":12,"lock_minutes":20,"deny_programs":["firefox"]}"#)).unwrap();
    // somchai: sales and staff (through sales) and everyone
    let p = d.policy_for("somchai");
    assert_eq!((p.password_min, p.lock_minutes), (Some(12), Some(10)));
    assert_eq!(p.deny_programs.iter().map(String::as_str).collect::<Vec<_>>(), vec!["firefox", "foot"]);
    assert!(p.denies("/usr/bin/foot -e top") && p.denies("FOOT") && !p.denies("footnote") && !p.denies(""));
    assert_eq!(d.password_ok("somchai", "สิบเอ็ดตัวอักษ"), Ok(()), "letters, not bytes");
    assert_eq!(d.password_ok("somchai", "12345678901"), Err(Refused::Short(12)));
    // mana: everyone's only; a name not in the directory too
    assert_eq!(d.policy_for("mana"), pol(r#"{"password_min":10,"lock_minutes":30}"#));
    assert_eq!(d.policy_for("nobody").least_password(), 10);
    // the account a Desktop is told carries it, and reads it back
    let a = d.account("somchai").unwrap();
    assert_eq!(sign::Account::from_value(&a.to_value()).unwrap().policy, p);

    // what is refused: out of range, a person, a group not there, a bad program, a typo
    assert!(Policy::from_value(&phai_json::parse(r#"{"password_min":7}"#).unwrap(), true).is_err());
    assert!(Policy::from_value(&phai_json::parse(r#"{"lock_minutes":0}"#).unwrap(), true).is_err());
    assert!(Policy::from_value(&phai_json::parse(r#"{"lock_minutes":1441}"#).unwrap(), true).is_err());
    assert!(Policy::from_value(&phai_json::parse(r#"{"deny_programs":["rm -rf"]}"#).unwrap(), true).is_err());
    assert!(Policy::from_value(&phai_json::parse(r#"{"lock_minute":5}"#).unwrap(), true).is_err());
    let many: Vec<String> = (0..257).map(|i| format!("\"p{i}\"")).collect();
    assert!(Policy::from_value(&phai_json::parse(&format!("{{\"deny_programs\":[{}]}}", many.join(","))).unwrap(), true).is_err());
    // not strict (a Desktop reading a newer Server): an unknown setting passed over, known ones still checked
    assert_eq!(Policy::from_value(&phai_json::parse(r#"{"lock_minutes":5,"printers":["x"]}"#).unwrap(), false).unwrap().lock_minutes, Some(5));
    assert!(Policy::from_value(&phai_json::parse(r#"{"lock_minutes":0,"printers":[]}"#).unwrap(), false).is_err());
    assert!(matches!(set(&mut d, "somchai", pol(r#"{"lock_minutes":5}"#)), Err(Refused::BadPolicy(_))));
    assert_eq!(set(&mut d, "ghosts", pol(r#"{"lock_minutes":5}"#)), Err(Refused::NoSuch(s("ghosts"))));

    // the file keeps them, in order, and refuses a bad one
    let back = Directory::parse(&d.to_text()).unwrap();
    assert_eq!(back.policies, d.policies);
    assert_eq!(back.policy_for("somchai"), p);
    let broken = d.to_text().replace("\"lock_minutes\":10", "\"lock_minutes\":0");
    assert!(matches!(Directory::parse(&broken), Err(Refused::BadFile(_))), "{broken}");

    // an empty policy removes it; a group deleted takes its policy with it
    set(&mut d, "*", Policy::default()).unwrap();
    assert!(!d.policies.contains_key("*"));
    assert!(d.uses("sales").iter().any(|u| u.starts_with("policy")));
    d.apply(&Change::RemoveGroup { name: s("sales") }, 0).unwrap();
    assert!(!d.policies.contains_key("sales"));
    assert_eq!(d.policy_for("somchai").password_min, None);

    // as JSON from the pages and phai dir
    let c = change_from_value(&phai_json::parse(r#"{"op":"set-policy","who":"staff","lock_minutes":15}"#).unwrap(), &|p| p.into()).unwrap();
    assert_eq!(c, Change::SetPolicy { who: s("staff"), policy: Policy { lock_minutes: Some(15), ..Policy::default() } });
    assert!(c.describe().contains("lock after 15 min"));
    assert!(change_from_value(&phai_json::parse(r#"{"op":"set-policy","who":"staff","lock":15}"#).unwrap(), &|p| p.into()).is_err());
}

/// The audit of 2026-12-10, HIGH-04: a share is never the system's folders, inside them, or above
/// them (/var holds /var/backups); people's folders, /srv and a drive under /media are shared.
#[test]
fn a_share_is_never_over_the_systems_folders() {
    let mut d = Directory::new();
    for bad in ["/etc", "/etc/phai", "/root", "/var", "/var/lib", "/var/backups/phai", "/var/lib/phai", "/usr", "/boot", "/run/phai"] {
        let r = d.apply(&Change::AddShare { name: s("Sys"), display: s("ระบบ"), dir: Some(s(bad)) }, 0);
        assert_eq!(r, Err(Refused::SystemFolder(s(bad))), "{bad}");
        assert!(Refused::SystemFolder(s(bad)).thai().contains("โฟลเดอร์ของระบบ"));
    }
    for (i, good) in ["/srv/share/งาน", "/home/rung/Documents", "/media/usb", "/srv", "/var/www", "/opt/office", "/etcetera"].iter().enumerate() {
        let r = d.apply(&Change::AddShare { name: format!("Ok{i}"), display: s("ใช้ได้"), dir: Some(s(good)) }, 0);
        assert!(r.is_ok(), "{good}: {r:?}");
    }
}
