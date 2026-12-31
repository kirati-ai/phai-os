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
    expect("open a new terminal (/dev/ptmx)", std::fs::File::open("/dev/ptmx").is_ok(), ll);
    expect("open a person's terminal (/dev/pts)", (0..16).any(|n| std::fs::File::open(format!("/dev/pts/{n}")).is_ok()), ll);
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

/// Windows: started plainly, it starts itself again inside an AppContainer (as Phai Browser
/// starts a site's process), with a file of the person's and a listening port to try for, and
/// ends with what the child found.
#[cfg(windows)]
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--inside") {
        inside();
    }
    use phai_box::container::Container;
    let exe = std::env::current_exe().expect("this program");
    let container = Container::open("phai.box.try", "Phai Box try").unwrap_or_else(|e| {
        println!("no AppContainer: {e}");
        std::process::exit(1)
    });
    // `--run PROGRAM ARGS...`: that program run in the container instead (its file and folder
    // given), its output shown, its exit code returned: to try a program inside the wall
    let args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|a| a == "--run") && args.len() >= 2 {
        let program = std::path::PathBuf::from(&args[1]);
        for p in [program.as_path(), program.parent().unwrap_or(std::path::Path::new("."))] {
            if let Err(e) = container.grant_read(p) {
                println!("could not give {}: {e}", p.display());
            }
        }
        let code = match container.spawn(&program, &args[2..], &[], &[]) {
            Ok(mut child) => {
                child.wait();
                exit_code(&child)
            }
            Err(e) => {
                println!("could not start in the AppContainer: {e}");
                1
            }
        };
        std::process::exit(code);
    }
    // only the program itself and its folder (the folder alone, not what is in it)
    for p in [exe.as_path(), exe.parent().unwrap()] {
        if let Err(e) = container.grant_read(p) {
            println!("could not give {}: {e}", p.display());
        }
    }
    // a file of the person's, and a port on this machine, for the child to try
    let secret = std::path::PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default()).join("phai-box-try-secret.txt");
    let _ = std::fs::write(&secret, b"the person's");
    let listener = std::net::TcpListener::bind("127.0.0.1:0").ok();
    let port = listener.as_ref().and_then(|l| l.local_addr().ok()).map_or(0, |a| a.port());
    let env = [
        ("PHAI_TRY_SECRET".into(), secret.clone().into_os_string()),
        ("PHAI_TRY_PORT".into(), port.to_string().into()),
        ("PHAI_TRY_PARENT".into(), std::process::id().to_string().into()),
    ];
    let code = match container.spawn(&exe, &["--inside".into()], &env, &[]) {
        Ok(mut child) => {
            child.wait();
            exit_code(&child)
        }
        Err(e) => {
            println!("could not start in the AppContainer: {e}");
            1
        }
    };
    let _ = std::fs::remove_file(&secret);
    std::process::exit(code);
}

#[cfg(windows)]
fn exit_code(child: &phai_box::container::Child) -> i32 {
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(p: *mut std::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
    }
    // SAFETY: a query of an ended child's exit code (PROCESS_QUERY_LIMITED_INFORMATION)
    unsafe {
        let h = OpenProcess(0x1000, 0, child.pid());
        let mut code = 1;
        if !h.is_null() {
            GetExitCodeProcess(h, &mut code);
            CloseHandle(h);
        }
        code as i32
    }
}

#[cfg(windows)]
fn inside() -> ! {
    let report = phai_box::enter(&phai_box::Profile::site("")).unwrap_or_default();
    println!("in an AppContainer {}, job and mitigations {}", phai_box::windows::in_container(), report.seccomp);
    for m in &report.missing {
        println!("  missing: {m}");
    }
    extern "system" {
        fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
    }
    let walled = phai_box::windows::in_container();
    let mut bad = 0;
    for t in phai_box::tries::tries(walled) {
        if t.word() == "GOT THROUGH" {
            bad += 1;
        }
        println!("{:12} {}", t.word(), t.what);
    }
    // named pipes: where a child in a container may make one
    extern "system" {
        fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, max: u32, out: u32, inn: u32, timeout: u32, sa: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }
    for name in [format!(r"\\.\pipe\phai-try-{}", std::process::id()), format!(r"\\.\pipe\LOCAL\phai-try-{}", std::process::id())] {
        let w: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-ended name; the handle closed
        let h = unsafe { CreateNamedPipeW(w.as_ptr(), 3, 0, 1, 0, 0, 0, std::ptr::null_mut()) };
        let ok = h as isize != -1;
        println!("{:12} make the pipe {name}: {}", if ok { "allowed" } else { "refused" }, std::io::Error::last_os_error());
        if ok {
            // how this process opens its own pipe again: by the name it made it with, and by
            // its container's full path
            let full = phai_box::container::own_pipe_folder().map(|f| format!("{f}{}", name.rsplit('\\').next().unwrap_or("")));
            for path in [Some(name.clone()), full.ok()].into_iter().flatten() {
                let r = std::fs::OpenOptions::new().read(true).write(true).open(&path);
                println!("{:12} open it as {path}: {:?}", if r.is_ok() { "allowed" } else { "refused" }, r.err());
            }
            // SAFETY: the pipe made above, closed once
            unsafe { CloseHandle(h) };
        }
    }
    std::process::exit(if bad > 0 { 1 } else { 0 });
}

#[cfg(not(any(target_os = "linux", windows)))]
fn main() {
    println!("no walls for this system yet");
}
