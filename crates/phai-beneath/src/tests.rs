use super::*;
use std::path::Path;

fn fresh(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("phai-beneath-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("share").join("Docs")).unwrap();
    std::fs::write(d.join("share").join("Docs").join("รายงาน.txt"), "ไผ่").unwrap();
    std::fs::write(d.join("secret.txt"), "outside").unwrap();
    d
}

#[test]
fn paths_are_plain_and_relative() {
    assert!(plain(Path::new("a/b/c")).is_ok());
    assert_eq!(plain(Path::new("./a/./b")).unwrap().len(), 2);
    assert!(plain(Path::new("")).unwrap().is_empty());
    for bad in ["../x", "a/../../x", "a/..", "/etc/passwd"] {
        assert_eq!(plain(Path::new(bad)).unwrap_err().raw_os_error(), Some(22), "{bad}");
    }
    assert_eq!(split(Path::new("a/b")).unwrap(), (PathBuf::from("a"), OsString::from("b")));
    assert_eq!(split(Path::new("b")).unwrap(), (PathBuf::from("."), OsString::from("b")));
    assert!(split(Path::new(".")).is_err(), "the share itself has no folder above it");
    assert_eq!(split_or_self(Path::new("")).unwrap(), (PathBuf::from("."), OsString::from(".")));
    assert_eq!(relative(Path::new("/srv/a"), Path::new("/srv/a/b/c")), Some(Path::new("b/c")));
    assert_eq!(relative(Path::new("/srv/a"), Path::new("/srv/ab")), None);
}

#[test]
fn files_and_folders_beneath_the_share() {
    let d = fresh("ops");
    let root = d.join("share");
    let mut s = String::new();
    std::io::Read::read_to_string(&mut open(&root, Path::new("Docs/รายงาน.txt"), How::READ).unwrap(), &mut s).unwrap();
    assert_eq!(s, "ไผ่");
    assert!(stat(&root, Path::new("Docs")).unwrap().is_dir());
    assert!(stat(&root, Path::new("")).unwrap().is_dir(), "the share itself");

    mkdir(&root, Path::new("Docs/ปี 2569"), 0o755).unwrap();
    std::io::Write::write_all(&mut open(&root, Path::new("Docs/ปี 2569/a.txt"), How::create_new(0o644)).unwrap(), b"12345").unwrap();
    assert_eq!(open(&root, Path::new("Docs/ปี 2569/a.txt"), How::create_new(0o644)).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    open(&root, Path::new("Docs/ปี 2569/a.txt"), How { truncate: true, ..How::WRITE }).unwrap();
    assert_eq!(stat(&root, Path::new("Docs/ปี 2569/a.txt")).unwrap().len(), 0);

    // each entry's name, type and attributes, read while the listing lives (musl's std asks
    // them by the entry's /proc path); the share itself listed as ""
    let mut seen: Vec<(String, bool, u64)> = list(&root, Path::new("Docs")).unwrap().flatten().map(|e| {
        let m = e.metadata().unwrap();
        assert_eq!(e.file_type().unwrap().is_dir(), m.is_dir());
        (e.file_name().into_string().unwrap(), m.is_dir(), if m.is_dir() { 0 } else { m.len() })
    }).collect();
    seen.sort();
    assert_eq!(seen, [("ปี 2569".to_string(), true, 0), ("รายงาน.txt".to_string(), false, 9)]);
    assert_eq!(list(&root, Path::new("")).unwrap().flatten().map(|e| e.metadata().unwrap().is_dir()).collect::<Vec<_>>(), [true]);

    rename(&root, Path::new("Docs/ปี 2569/a.txt"), Path::new("b.txt")).unwrap();
    assert!(stat(&root, Path::new("b.txt")).unwrap().is_file());
    set_times(&root, Path::new("b.txt"), None, Some((1_765_000_000, 0))).unwrap();
    let m = stat(&root, Path::new("b.txt")).unwrap().modified().unwrap();
    assert_eq!(m.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs(), 1_765_000_000);
    assert!(may(&root, Path::new("b.txt"), R_OK));
    assert!(may_delete(&root, Path::new("b.txt")));
    assert!(!may_delete(&root, Path::new("")), "the share itself is never taken away");

    remove(&root, Path::new("b.txt"), false).unwrap();
    remove(&root, Path::new("Docs/ปี 2569"), true).unwrap();
    assert_eq!(stat(&root, Path::new("b.txt")).unwrap_err().kind(), io::ErrorKind::NotFound);
    for bad in ["../secret.txt", "Docs/../../secret.txt"] {
        assert!(open(&root, Path::new(bad), How::READ).is_err(), "{bad}");
        assert!(remove(&root, Path::new(bad), false).is_err(), "{bad}");
    }
    assert!(remove(&root, Path::new(""), true).is_err() && rename(&root, Path::new(""), Path::new("x")).is_err());
    assert!(d.join("secret.txt").exists());
    let _ = std::fs::remove_dir_all(&d);
}

/// The kernel refuses every way out by a link: at the end, on the way, to a folder, to a file,
/// one made between a check and the open (the race this crate is for), and a magic link.
#[cfg(target_os = "linux")]
#[test]
fn no_link_leads_out() {
    use std::os::unix::fs::symlink;
    let d = fresh("links");
    let root = d.join("share");
    symlink(d.join("secret.txt"), root.join("to-file")).unwrap();
    symlink(&d, root.join("to-dir")).unwrap();
    symlink("Docs", root.join("inside")).unwrap(); // even a link that stays inside: links are never followed
    let loop_ = |r: io::Result<File>| r.unwrap_err().raw_os_error();
    assert_eq!(loop_(open(&root, Path::new("to-file"), How::READ)), Some(40)); // ELOOP
    assert_eq!(loop_(open(&root, Path::new("to-dir/secret.txt"), How::READ)), Some(40));
    assert_eq!(loop_(open(&root, Path::new("inside/รายงาน.txt"), How::READ)), Some(40));
    assert!(stat(&root, Path::new("to-file")).is_err());
    assert!(list(&root, Path::new("to-dir")).is_err());
    assert!(set_times(&root, Path::new("to-dir/secret.txt"), None, Some((0, 0))).is_err());
    assert!(mkdir(&root, Path::new("to-dir/made"), 0o755).is_err() && !d.join("made").exists());
    assert!(rename(&root, Path::new("Docs/รายงาน.txt"), Path::new("to-dir/taken.txt")).is_err() && !d.join("taken.txt").exists());
    assert!(remove(&root, Path::new("to-dir/secret.txt"), false).is_err());
    assert!(!may(&root, Path::new("to-dir/secret.txt"), R_OK));
    // removing the link itself is fine: unlinkat takes the name away, it never follows it
    remove(&root, Path::new("to-file"), false).unwrap();
    assert!(d.join("secret.txt").exists());
    // a magic link: /proc's are links too
    assert!(open(Path::new("/proc/self"), Path::new("root/etc/passwd"), How::READ).is_err());
    // the folder swapped for a link after it was looked at: the open still refuses
    std::fs::rename(root.join("Docs"), root.join("Docs-real")).unwrap();
    symlink(&d, root.join("Docs")).unwrap();
    assert_eq!(loop_(open(&root, Path::new("Docs/secret.txt"), How::READ)), Some(40));
    let _ = std::fs::remove_dir_all(&d);
}

/// Thousands of opens leave no descriptor behind (the share's folder is let go each time).
#[cfg(target_os = "linux")]
#[test]
fn no_descriptor_is_kept() {
    let d = fresh("fds");
    let root = d.join("share");
    let count = || std::fs::read_dir("/proc/self/fd").unwrap().count();
    let before = count();
    for i in 0..5000 {
        let _ = stat(&root, Path::new("Docs/รายงาน.txt"));
        let _ = list(&root, Path::new("Docs")).map(|r| r.count());
        let _ = may(&root, Path::new("Docs"), X_OK);
        let _ = set_times(&root, Path::new("Docs"), Some((i, 0)), None);
    }
    // other tests run beside this one in threads: a few may be open of theirs, never thousands
    assert!(count() < before + 50, "{} descriptors before, {} after", before, count());
    let _ = std::fs::remove_dir_all(&d);
}

/// PHAI-BENEATH-01: elsewhere than Linux a junction (made by anyone, no rights needed) leads
/// nowhere either: on the way, at the end, for every call; one put in after a look is seen by
/// the look after the open.
#[cfg(windows)]
#[test]
fn no_junction_leads_out() {
    let d = fresh("junctions");
    let root = d.join("share");
    let junction = |at: &Path, to: &Path| {
        let ok = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(at).arg(to).stdout(std::process::Stdio::null()).status().unwrap().success();
        assert!(ok, "mklink /J {}", at.display());
    };
    junction(&root.join("to-dir"), &d);
    junction(&root.join("inside"), &root.join("Docs"));
    let elsewhere = |r: io::Result<File>| r.unwrap_err().raw_os_error();
    assert_eq!(elsewhere(open(&root, Path::new("to-dir/secret.txt"), How::READ)), Some(40));
    assert_eq!(elsewhere(open(&root, Path::new("inside/รายงาน.txt"), How::READ)), Some(40), "even one that stays inside");
    assert!(open(&root, Path::new("to-dir/new.txt"), How::create_new(0o644)).is_err() && !d.join("new.txt").exists());
    assert!(stat(&root, Path::new("to-dir")).is_err() && stat(&root, Path::new("to-dir/secret.txt")).is_err());
    assert!(list(&root, Path::new("to-dir")).is_err());
    assert!(mkdir(&root, Path::new("to-dir/made"), 0o755).is_err() && !d.join("made").exists());
    assert!(rename(&root, Path::new("Docs/รายงาน.txt"), Path::new("to-dir/taken.txt")).is_err() && !d.join("taken.txt").exists());
    assert!(remove(&root, Path::new("to-dir/secret.txt"), false).is_err());
    assert!(set_times(&root, Path::new("to-dir/secret.txt"), None, Some((0, 0))).is_err());
    assert!(!may(&root, Path::new("to-dir/secret.txt"), R_OK));
    assert!(d.join("secret.txt").exists());
    // the junction itself may be taken away (not what it points to)
    remove(&root, Path::new("to-dir"), true).unwrap();
    assert!(d.join("secret.txt").exists() && !root.join("to-dir").exists());
    // the folder swapped for a junction after it was looked at: the open still refuses
    std::fs::rename(root.join("Docs"), root.join("Docs-real")).unwrap();
    junction(&root.join("Docs"), &d);
    assert_eq!(elsewhere(open(&root, Path::new("Docs/secret.txt"), How::READ)), Some(40));
    // what is beneath and no link still opens
    assert!(open(&root, Path::new("Docs-real/รายงาน.txt"), How::READ).is_ok());
    let _ = std::fs::remove_dir_all(&d);
}

/// The gap PHAI-BENEATH-01 left: a folder on the way swapped for a junction between the look
/// and the open, and back after. Each call is made with the swap done at that very moment
/// (`between`): the folder is opened by the system (the junction followed, as a part on the way
/// is), its real path from the handle is outside the share, so it is refused with EXDEV and
/// nothing outside is read, made, emptied, moved or taken away.
#[cfg(windows)]
#[test]
fn a_junction_swapped_in_between_is_seen() {
    let d = std::env::temp_dir().join(format!("phai-beneath-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    let root = d.join("share");
    std::fs::create_dir_all(root.join("A").join("B")).unwrap();
    std::fs::write(root.join("A").join("B").join("in.txt"), "inside").unwrap();
    std::fs::create_dir_all(d.join("evil").join("B")).unwrap();
    std::fs::write(d.join("evil").join("B").join("in.txt"), "outside").unwrap();
    let junction = |at: &Path, to: &Path| {
        let ok = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(at).arg(to).stdout(std::process::Stdio::null()).status().unwrap().success();
        assert!(ok, "mklink /J {}", at.display());
    };
    let (a, real, evil) = (root.join("A"), root.join("A-real"), d.join("evil"));
    // the next look-then-open finds A swapped for a junction to evil, as an attacker would do it
    let swap_next = || {
        let (a, real, evil) = (a.clone(), real.clone(), evil.clone());
        BETWEEN.with(|b| {
            b.borrow_mut().push_back(Box::new(move || {
                std::fs::rename(&a, &real).unwrap();
                junction(&a, &evil);
            }))
        });
    };
    // and swapped back after
    let back = || {
        BETWEEN.with(|b| b.borrow_mut().clear());
        if std::fs::symlink_metadata(&a).is_ok_and(|m| m.file_type().is_symlink()) {
            std::fs::remove_dir(&a).unwrap();
            std::fs::rename(&real, &a).unwrap();
        }
    };
    let exdev = |r: io::Result<()>| {
        let e = r.unwrap_err();
        assert_eq!(e.raw_os_error(), Some(18), "{e}");
    };

    swap_next();
    exdev(open(&root, Path::new("A/B/in.txt"), How::READ).map(drop));
    back();
    swap_next();
    exdev(open(&root, Path::new("A/B/in.txt"), How { truncate: true, ..How::WRITE }).map(drop));
    back();
    swap_next();
    exdev(open(&root, Path::new("A/B/new.txt"), How::create_new(0o644)).map(drop));
    back();
    swap_next();
    exdev(stat(&root, Path::new("A/B/in.txt")).map(drop));
    back();
    swap_next();
    exdev(list(&root, Path::new("A/B")).map(drop));
    back();
    swap_next();
    exdev(mkdir(&root, Path::new("A/B/made"), 0o755));
    back();
    swap_next();
    exdev(remove(&root, Path::new("A/B/in.txt"), false));
    back();
    swap_next();
    exdev(rename(&root, Path::new("A/B/in.txt"), Path::new("taken.txt")));
    back();
    swap_next();
    exdev(set_times(&root, Path::new("A/B/in.txt"), None, Some((0, 0))));
    back();
    swap_next();
    assert!(!may(&root, Path::new("A/B/in.txt"), R_OK));
    back();
    let outside: Vec<_> = std::fs::read_dir(evil.join("B")).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(outside, [std::ffi::OsString::from("in.txt")], "nothing made or moved outside");
    assert_eq!(std::fs::read_to_string(evil.join("B").join("in.txt")).unwrap(), "outside", "nothing emptied outside");
    assert!(std::fs::metadata(evil.join("B").join("in.txt")).unwrap().modified().unwrap() > std::time::UNIX_EPOCH);

    // once the folder is held, the swap itself is refused by Windows: the folder and the
    // folders above it cannot be renamed while the handle lives, and the call goes on inside
    let tried = std::rc::Rc::new(std::cell::Cell::new(None));
    {
        let (a, real, tried) = (a.clone(), real.clone(), tried.clone());
        BETWEEN.with(|b| {
            let mut b = b.borrow_mut();
            b.push_back(Box::new(|| {})); // the look done, A/B not yet opened
            b.push_back(Box::new(move || tried.set(Some(std::fs::rename(&a, &real).is_ok())))); // A/B held
        });
    }
    let mut s = String::new();
    std::io::Read::read_to_string(&mut open(&root, Path::new("A/B/in.txt"), How::READ).unwrap(), &mut s).unwrap();
    back();
    assert_eq!((s.as_str(), tried.get()), ("inside", Some(false)), "a held folder's parent was renamed");
    assert!(a.join("B").join("in.txt").exists());
    // and what is beneath still works as before
    mkdir(&root, Path::new("A/B/made"), 0o755).unwrap();
    rename(&root, Path::new("A/B/made"), Path::new("A/made2")).unwrap();
    remove(&root, Path::new("A/made2"), true).unwrap();
    let _ = std::fs::remove_dir_all(&d);
}

/// The real path is compared part by part and without case: a share's sibling with a longer
/// name is not inside it, the `\\?\` form is the same as the plain one.
#[cfg(windows)]
#[test]
fn inside_is_part_by_part() {
    use win::inside;
    assert!(inside(Path::new(r"\\?\C:\Srv\Share"), Path::new(r"C:\srv\share\a.txt")));
    assert!(inside(Path::new(r"\\?\C:\Srv\Share"), Path::new(r"\\?\c:\SRV\SHARE")));
    assert!(!inside(Path::new(r"\\?\C:\Srv\Share"), Path::new(r"\\?\C:\Srv\Share2\a.txt")));
    assert!(!inside(Path::new(r"\\?\C:\Srv\Share"), Path::new(r"\\?\D:\Srv\Share\a.txt")));
    assert!(!inside(Path::new(r"\\?\C:\Srv\Share"), Path::new(r"\\?\C:\Srv")));
    assert!(inside(Path::new(r"\\?\UNC\host\s\dir"), Path::new(r"\\host\S\dir\x")));
    assert!(inside(Path::new(r"\\?\C:\"), Path::new(r"\\?\C:\anything")));
}

/// A hard link is a second name no path shows: one inside the share to a file outside (as to
/// /etc/shadow), and one inside to a file inside, are both refused (EMLINK) for every open, for
/// stat, may and set_times; nothing outside is read, emptied or touched. Taking the inside name
/// away, or moving it, is still allowed (only that name goes), and a file with one name again
/// opens as before.
#[test]
fn a_hard_link_is_refused() {
    let d = fresh("hardlinks");
    let root = d.join("share");
    let secret = d.join("secret.txt");
    let then = std::fs::metadata(&secret).unwrap().modified().unwrap();
    std::fs::hard_link(&secret, root.join("Docs").join("shadow.txt")).unwrap();
    std::fs::hard_link(root.join("Docs").join("รายงาน.txt"), root.join("second.txt")).unwrap();
    let emlink = |r: io::Result<()>, what: &str| assert_eq!(r.unwrap_err().raw_os_error(), Some(31), "{what}");
    for name in ["Docs/shadow.txt", "Docs/รายงาน.txt", "second.txt"] {
        let rel = Path::new(name);
        emlink(open(&root, rel, How::READ).map(drop), name);
        emlink(open(&root, rel, How::WRITE).map(drop), name);
        emlink(open(&root, rel, How::READ_WRITE).map(drop), name);
        emlink(open(&root, rel, How { truncate: true, ..How::WRITE }).map(drop), name);
        emlink(open(&root, rel, How::PATH).map(drop), name);
        emlink(stat(&root, rel).map(drop), name);
        emlink(set_times(&root, rel, None, Some((0, 0))), name);
        assert!(!may(&root, rel, R_OK), "{name}");
    }
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside", "nothing emptied outside");
    assert_eq!(std::fs::metadata(&secret).unwrap().modified().unwrap(), then, "no time changed outside");
    assert_eq!(std::fs::read_to_string(root.join("Docs").join("รายงาน.txt")).unwrap(), "ไผ่");
    // the folder holding them is still listed, its own attributes asked as before
    assert!(stat(&root, Path::new("Docs")).unwrap().is_dir() && list(&root, Path::new("Docs")).is_ok());
    // the inside names may be moved and taken away; the files they named stay
    rename(&root, Path::new("Docs/shadow.txt"), Path::new("moved.txt")).unwrap();
    remove(&root, Path::new("moved.txt"), false).unwrap();
    remove(&root, Path::new("second.txt"), false).unwrap();
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "outside");
    // one name again: opens, is emptied and its times set as before
    let mut s = String::new();
    std::io::Read::read_to_string(&mut open(&root, Path::new("Docs/รายงาน.txt"), How::READ).unwrap(), &mut s).unwrap();
    assert_eq!(s, "ไผ่");
    assert!(stat(&root, Path::new("Docs/รายงาน.txt")).unwrap().is_file() && may(&root, Path::new("Docs/รายงาน.txt"), R_OK));
    set_times(&root, Path::new("Docs/รายงาน.txt"), None, Some((1_765_000_000, 0))).unwrap();
    open(&root, Path::new("Docs/รายงาน.txt"), How { truncate: true, ..How::WRITE }).unwrap();
    assert_eq!(stat(&root, Path::new("Docs/รายงาน.txt")).unwrap().len(), 0);
    let _ = std::fs::remove_dir_all(&d);
}
