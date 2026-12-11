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
