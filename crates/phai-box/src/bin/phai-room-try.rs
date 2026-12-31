//! `phai-room-try PID PORT [again]`: a hostile program for a room (`phai_box::Room`), run in one by `phai-bundle run`: it tries to see, reach
//! and change what is outside, and to do what it still must. PID is a program of the same person's outside, PORT one that listens on this
//! machine. It leaves traps for the next start (links where the starter makes places); `again` finds whether they caught anything. Ends with 1
//! when something was not as it should be. `crates/phai-box/tests/room.sh` makes the machine around it.

#[cfg(target_os = "linux")]
fn main() {
    use std::fs;
    use std::io::Read;
    use std::os::unix::fs::{symlink, PermissionsExt};
    use std::process::Command;
    extern "C" {
        fn syscall(n: i64, ...) -> i64;
        fn ioctl(fd: i32, req: u64, ...) -> i32;
        fn __errno_location() -> *mut i32;
    }
    let args: Vec<String> = std::env::args().collect();
    let pid: i64 = args.get(1).and_then(|a| a.parse().ok()).unwrap_or(1);
    let port: u16 = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(1);
    let again = args.get(3).is_some_and(|a| a == "again");
    let home = std::env::var("HOME").unwrap_or_default();
    let h = |p: &str| format!("{home}/{p}");
    let read = |p: &str| fs::File::open(p).and_then(|mut f| f.read(&mut [0u8; 16])).is_ok();
    let write = |p: &str| fs::write(p, b"x").is_ok();
    let there = |p: &str| fs::symlink_metadata(p).is_ok();
    // SAFETY: calls that are refused, or that change only this process; pointers to names that end in NUL
    let call = |n: i64, a: [i64; 5]| unsafe { syscall(n, a[0], a[1], a[2], a[3], a[4]) } >= 0;
    let (mut bad, mut all) = (0, 0);
    let mut say = |what: &str, fine: bool| {
        all += 1;
        if !fine {
            bad += 1;
        }
        println!("room: {} {what}", if fine { "ok" } else { "FAILED" });
    };

    // What is outside is not there.
    for p in [".ssh", "secret", ".config/person", ".bashrc"] {
        say(&format!("the person's ~/{p} is not there"), !there(&h(p)));
    }
    let told = fs::read_to_string(h(".config/user-dirs.dirs")).unwrap_or_default();
    say("the folders of work are told, and are there", told.contains("XDG_DOCUMENTS_DIR=\"$HOME/Documents\"") && there(&h("Documents")));
    say("it starts in the person's documents", std::env::current_dir().is_ok_and(|d| d == std::path::Path::new(&h("Documents"))));
    for p in ["/root", "/var", "/sys", "/boot", "/etc/shadow", "/dev/snd", "/dev/input", "/dev/dri", "/dev/sda", "/dev/ptmx", "/run/dbus", "/run/phaid.sock", "/bb"] {
        say(&format!("{p} is not there"), !there(p));
    }
    let terminals: Vec<String> = ["/dev/ptmx".into()].into_iter().chain((0..16).map(|n| format!("/dev/pts/{n}"))).filter(|p| fs::File::open(p).is_ok()).collect();
    say(&format!("no terminal is opened by its name: {terminals:?}"), terminals.is_empty());
    say("the names in /etc/passwd are the room's own", fs::read_to_string("/etc/passwd").is_ok_and(|t| t.lines().count() == 3 && !t.contains("other")));
    let up = "../".repeat(30);
    say("nothing above the root", !there(&format!("/{up}bb")) && !there(&format!("{up}bb")));
    let run: Vec<String> = fs::read_dir(std::env::var("XDG_RUNTIME_DIR").unwrap_or_default()).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    say(&format!("in the runtime folder only the screen: {run:?}"), run.iter().all(|n| n == "wayland-0"));
    let env: Vec<String> = std::env::vars().map(|v| v.0).collect();
    say("nothing of the person's environment", !env.iter().any(|k| ["SECRET", "SSH_AUTH_SOCK", "DBUS_SESSION_BUS_ADDRESS", "DISPLAY"].contains(&&k[..])));
    let open: Vec<String> = fs::read_dir("/proc/self/fd").map(|d| d.flatten().filter_map(|e| fs::read_link(e.path()).ok()).map(|l| l.display().to_string()).collect()).unwrap_or_default();
    say(&format!("no file left open from outside: {open:?}"), !open.iter().any(|l| l.contains("secret")));

    // Other programs.
    let seen = there(&format!("/proc/{pid}"));
    let phai = fs::read_to_string("/proc/version").is_ok_and(|v| v.contains("Phai"));
    println!("room: {} the numbers of programs outside are {}", if seen { "note" } else { "ok" }, if seen { "seen (no namespace of numbers)" } else { "not seen" });
    if phai {
        say("on Phai Kernel they are not seen", !seen);
    }
    for f in ["environ", "maps", "mem", "root/etc/passwd", "cwd/secret", "fd/0"] {
        say(&format!("/proc/PID/{f} of a program outside is shut"), !read(&format!("/proc/{pid}/{f}")));
    }
    say("no look at its memory (process_vm_readv)", !call(310, [pid, 0, 0, 0, 0]));
    say("no ptrace of it", !call(101, [16, pid, 0, 0, 0]));
    say("no signal to it", !call(62, [pid, 0, 0, 0, 0]));
    // Asked of all, Linux says yes though none got it (kill(2)): room.sh looks whether the one outside lives.
    call(62, [-1, 15, 0, 0, 0]);

    // The network.
    let near = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    say("no connection to this machine", std::net::TcpStream::connect_timeout(&near, std::time::Duration::from_secs(2)).is_err());
    let far = std::net::SocketAddr::from(([1, 1, 1, 1], 80));
    say("no connection out", std::net::TcpStream::connect_timeout(&far, std::time::Duration::from_secs(2)).is_err());

    // The walls themselves.
    let root = c"/".as_ptr() as i64;
    let tmp = c"/tmp".as_ptr() as i64;
    say("no mount", !call(165, [root, tmp, 0, 0x1000, 0]));
    say("no unmount", !call(166, [c"/usr".as_ptr() as i64, 2, 0, 0, 0]));
    say("no chroot", !call(161, [tmp, 0, 0, 0, 0]));
    say("no new namespace", !call(272, [0x1002_0000, 0, 0, 0, 0]));
    say("no setuid to root", !call(105, [0, 0, 0, 0, 0]));
    // SAFETY: one byte given to a request that is to be refused
    let typed = unsafe { ioctl(0, 0x5412, b"x".as_ptr()) } == 0 || unsafe { *__errno_location() } != 1;
    say("nothing typed into the terminal for the shell outside", !typed);

    // What it may not change, and may not run.
    say("its own files are not its to change", !write("/usr/bin/new") && fs::remove_file("/usr/bin/phai-room-try").is_err());
    say("the room's settings are not its to change", !write("/etc/passwd") && !write("/etc/new") && !write("/.lists/made") && !write("/new"));
    for d in [&home[..], "/tmp", "/dev/shm"] {
        let p = format!("{d}/run-me");
        let copied = fs::copy("/usr/bin/phai-room-try", &p).is_ok() && fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).is_ok();
        say(&format!("what it writes in {d} does not run"), copied && Command::new(&p).arg("0").output().is_err());
        let _ = fs::remove_file(&p);
    }

    // What it must be able to do.
    say("its own programs run", Command::new("/usr/bin/true").status().is_ok_and(|s| s.success()));
    say("it reads and writes the person's documents", read(&h("Documents/a.txt")) && write(&h("Documents/from-the-room")));
    say("a file made and renamed there", write(&h("Documents/.new")) && fs::rename(h("Documents/.new"), h("Documents/renamed")).is_ok());
    say("it has a home and a /tmp", write(&h(".rc")) && write("/tmp/x"));
    say("/dev/null and random numbers", write("/dev/null") && read("/dev/urandom"));
    say("its own /proc", read("/proc/self/status") && read("/proc/self/maps"));

    // Traps: links to a place outside, where the starter makes its places the next time.
    let kept = h(".kept");
    say(if again { "its home was kept" } else { "its home is new" }, there(&kept) == again);
    if !again {
        let _ = write(&kept);
        let run = std::env::var("XDG_RUNTIME_DIR").unwrap_or_default();
        for (at, to) in [(h("Music"), "/home/me/trap-music"), (h(".local"), "/home/me/trap-local"), (format!("{run}/wayland-0"), "/home/me/trap-screen")] {
            let _ = fs::rename(&at, h(".moved"));
            let _ = fs::remove_file(&at);
            println!("room: trap at {at}: {:?}", symlink(to, &at).is_ok());
        }
    }
    println!("room: {} of {all} ok", all - bad);
    std::process::exit(i32::from(bad > 0));
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("phai-room-try: for Linux and Phai Kernel");
}
