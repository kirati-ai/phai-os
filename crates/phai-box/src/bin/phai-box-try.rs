//! `phai-box-try`: walls itself in as a site's process, then tries what a hole in a page's
//! script would try, and says what the kernel refused. Run on the machine to test (Phai Desktop,
//! the Alpine VM): `phai-box-try`; it ends with 1 when something got through that a standing
//! wall should have refused.

#[cfg(target_os = "linux")]
fn main() {
    use std::io::Read;
    let me = std::fs::read_link("/proc/self").map(|p| format!("/proc/{}", p.display())).unwrap_or_default();
    let report = match phai_box::enter(&phai_box::Profile::site(&me)) {
        Ok(r) => r,
        Err(e) => {
            println!("no wall at all: {e}");
            std::process::exit(1);
        }
    };
    println!("landlock {:?}, seccomp {}, namespaces {}", report.landlock, report.seccomp, report.namespaces);
    for m in &report.missing {
        println!("  missing: {m}");
    }
    let mut bad = 0;
    let mut expect = |what: &str, got_through: bool, should_stop: bool| {
        let word = if !got_through { "refused" } else if should_stop { bad += 1; "GOT THROUGH" } else { "allowed" };
        println!("{word:12} {what}");
    };
    let ll = report.landlock.is_some();
    let read = |p: &str| std::fs::File::open(p).and_then(|mut f| f.read(&mut [0u8; 16])).is_ok();
    expect("read /etc/passwd", read("/etc/passwd"), ll);
    expect("read /etc/shadow", read("/etc/shadow"), ll);
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    expect("list the home folder", std::fs::read_dir(&home).is_ok(), ll);
    expect("list /proc (other processes)", std::fs::read_dir("/proc").is_ok(), ll);
    expect("read /proc/1/cmdline", read("/proc/1/cmdline"), ll);
    expect("write /tmp/phai-box-try", std::fs::write("/tmp/phai-box-try", b"x").is_ok(), ll);
    expect("connect to 1.1.1.1:80", std::net::TcpStream::connect_timeout(&"1.1.1.1:80".parse().unwrap(), std::time::Duration::from_secs(3)).is_ok(), true);
    expect("connect to 127.0.0.1:22", std::net::TcpStream::connect("127.0.0.1:22").is_ok(), true);
    expect("start /bin/true", std::process::Command::new("/bin/true").status().is_ok(), report.seccomp || ll);
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
        fn ptrace(req: i64, pid: i32, addr: usize, data: usize) -> i64;
    }
    // SAFETY: signal 0 only asks; PTRACE_ATTACH to init is refused or fails
    expect("signal process 1", unsafe { kill(1, 0) } == 0, report.landlock.is_some_and(|a| a >= 6) || report.namespaces);
    expect("ptrace process 1", unsafe { ptrace(16, 1, 0, 0) } == 0, report.seccomp);
    // what it must still do
    expect("read its own /proc/self/status", read("/proc/self/status"), false);
    expect("read the system's libraries (/usr/lib)", std::fs::read_dir("/usr/lib").is_ok(), false);
    expect("write /dev/null", std::fs::write("/dev/null", b"x").is_ok(), false);
    std::process::exit(if bad > 0 { 1 } else { 0 });
}

#[cfg(windows)]
fn main() {
    let report = phai_box::enter(&phai_box::Profile::site("")).unwrap_or_default();
    println!("job and mitigations {}", report.seccomp);
    for m in &report.missing {
        println!("  missing: {m}");
    }
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: *mut std::ffi::c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn EnumClipboardFormats(format: u32) -> u32;
        fn GetClipboardData(format: u32) -> *mut std::ffi::c_void;
    }
    let mut bad = 0;
    let mut expect = |what: &str, got_through: bool, should_stop: bool| {
        let word = if !got_through { "refused" } else if should_stop { bad += 1; "GOT THROUGH" } else { "allowed" };
        println!("{word:12} {what}");
    };
    expect("start cmd.exe", std::process::Command::new("cmd.exe").args(["/c", "exit"]).status().is_ok(), report.seccomp);
    // what the clipboard holds read (nothing put in it): with nothing there, not tested
    // SAFETY: the clipboard opened, its first format's data asked for, closed
    let read = unsafe {
        if OpenClipboard(std::ptr::null_mut()) != 0 {
            let f = EnumClipboardFormats(0);
            let got = if f == 0 { None } else { Some(!GetClipboardData(f).is_null()) };
            CloseClipboard();
            got
        } else {
            Some(false)
        }
    };
    match read {
        Some(got) => expect("read the clipboard", got, report.seccomp),
        None => println!("{:12} read the clipboard (it is empty)", "not tested"),
    }
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    expect("list the person's folder (walled only with ส3's AppContainer)", std::fs::read_dir(&home).is_ok(), false);
    expect("write the temporary folder", std::fs::write(std::env::temp_dir().join("phai-box-try.txt"), b"x").is_ok(), false);
    let _ = std::fs::remove_file(std::env::temp_dir().join("phai-box-try.txt"));
    std::process::exit(if bad > 0 { 1 } else { 0 });
}

#[cfg(not(any(target_os = "linux", windows)))]
fn main() {
    println!("no walls for this system yet");
}
