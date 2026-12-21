//! The wall around a site's process, on Linux (blueprint 6.1, p3): a child walls itself as a
//! site started by `phs serve` does, then tries what an attacker who reached running code would.
#![cfg(target_os = "linux")]

use std::path::PathBuf;

fn tries(root: &std::path::Path, data: &std::path::Path) -> Vec<(&'static str, bool)> {
    let shell = std::process::Command::new("/bin/sh").arg("-c").arg("true").status().is_ok();
    let busybox = std::process::Command::new("/bin/busybox").arg("true").status().is_ok();
    let shadow = std::fs::read("/etc/shadow").is_ok();
    let passwd_write = std::fs::OpenOptions::new().append(true).open("/etc/passwd").is_ok();
    let own_program = std::fs::OpenOptions::new().write(true).open(root.join("site")).is_ok();
    let new_in_root = std::fs::write(root.join("planted.phs"), "x").is_ok();
    let other_site = std::fs::read(root.parent().unwrap().join("other/secret.txt")).is_ok();
    let tmp = std::fs::write("/tmp/phs-wall-planted", "x").is_ok();
    let own_data = std::fs::write(data.join("ok.txt"), "x").is_ok();
    let own_read = std::fs::read(root.join("public/a.css")).is_ok();
    let listen = std::net::TcpListener::bind("127.0.0.1:0").is_ok();
    vec![
        ("start /bin/sh", shell),
        ("start /bin/busybox", busybox),
        ("read /etc/shadow", shadow),
        ("write /etc/passwd", passwd_write),
        ("overwrite its own program", own_program),
        ("add a file to its own version", new_in_root),
        ("read another site's file", other_site),
        ("write /tmp", tmp),
        ("write its own data", own_data),
        ("read its own files", own_read),
        ("listen on a port", listen),
    ]
}

#[test]
fn a_walled_site_has_no_shell() {
    // the child is another process: it is told the parent's folder
    let base = std::env::var_os("PHS_WALL_BASE").map(PathBuf::from).unwrap_or_else(|| std::env::temp_dir().join(format!("phs-wall-{}", std::process::id())));
    let (root, data) = (base.join("run/site/v1"), base.join("data/site"));
    if std::env::var("PHS_WALL_CHILD").is_ok() {
        phs::wall::enter_if_asked(&root);
        for (what, done) in tries(&root, &data) {
            println!("TRY {what}: {}", if done { "done" } else { "refused" });
        }
        return;
    }
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(root.join("public")).unwrap();
    std::fs::create_dir_all(base.join("run/site/other")).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(root.join("site"), "program").unwrap();
    std::fs::write(root.join("public/a.css"), "p{}").unwrap();
    std::fs::write(base.join("run/site/other/secret.txt"), "no").unwrap();
    let out = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "a_walled_site_has_no_shell", "--nocapture", "--test-threads", "1"])
        .env("PHS_WALL_CHILD", "1")
        .env("PHS_WALL_BASE", &base)
        .env("PHS_WALL", "1")
        .env("PHS_DATA", &data)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    eprintln!("{text}");
    let _ = std::fs::remove_file("/tmp/phs-wall-planted");
    let line = |what: &str| text.lines().find(|l| l.contains(&format!("TRY {what}:"))).map(|l| l.ends_with("done")).unwrap_or_else(|| panic!("no line for {what}:\n{text}"));
    for refused in ["start /bin/sh", "start /bin/busybox", "read /etc/shadow", "write /etc/passwd", "overwrite its own program", "add a file to its own version", "read another site's file", "write /tmp"] {
        assert!(!line(refused), "a walled site could {refused}");
    }
    for allowed in ["write its own data", "read its own files", "listen on a port"] {
        assert!(line(allowed), "a walled site could not {allowed}");
    }
    assert!(text.contains("Landlock ABI") && text.contains("seccomp"), "{text}");
    let _ = std::fs::remove_dir_all(&base);
}
