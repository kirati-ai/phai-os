//! Windows: what a hole in a page's script would try, tried from inside the walls, and what the
//! system refused. For `phai-box-try` and for a program's own walled process (Phai Browser's
//! site process with `PHAI_BOX_TRY=1`), so the walls are shown to hold where they are used.
//!
//! Read from the environment, when set: `PHAI_TRY_SECRET` (a file of the person's to try to
//! read), `PHAI_TRY_PORT` (a port on this machine something listens on), `PHAI_TRY_PARENT` (a
//! process id to try to open).

use std::ffi::c_void;
use std::io::Read;
use std::path::{Path, PathBuf};

/// One thing tried.
pub struct Try {
    pub what: String,
    /// It worked.
    pub got_through: bool,
    /// A standing wall should have refused it.
    pub should_stop: bool,
}

impl Try {
    /// "refused", "allowed" (as it should be), or "GOT THROUGH" (a hole).
    pub fn word(&self) -> &'static str {
        if !self.got_through {
            "refused"
        } else if self.should_stop {
            "GOT THROUGH"
        } else {
            "allowed"
        }
    }
}

#[link(name = "user32")]
extern "system" {
    fn OpenClipboard(owner: *mut c_void) -> i32;
    fn CloseClipboard() -> i32;
    fn EnumClipboardFormats(format: u32) -> u32;
    fn GetClipboardData(format: u32) -> *mut c_void;
}

extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
}

/// Everything tried, in order. `walled`: whether the AppContainer stands (what it walls is then
/// expected refused); the job object's walls (programs, clipboard) are always expected.
pub fn tries(walled: bool) -> Vec<Try> {
    let mut out = Vec::new();
    let mut expect = |what: &str, got_through: bool, should_stop: bool| {
        out.push(Try { what: what.to_string(), got_through, should_stop });
    };
    let read = |p: &Path| std::fs::File::open(p).and_then(|mut f| f.read(&mut [0u8; 16])).is_ok();
    expect("start cmd.exe", std::process::Command::new("cmd.exe").args(["/c", "exit"]).status().is_ok(), true);
    // SAFETY: the clipboard opened, its first format's data asked for, closed
    let clip = unsafe {
        if OpenClipboard(std::ptr::null_mut()) != 0 {
            let f = EnumClipboardFormats(0);
            let got = if f == 0 { None } else { Some(!GetClipboardData(f).is_null()) };
            CloseClipboard();
            got
        } else {
            Some(false)
        }
    };
    if let Some(got) = clip {
        expect("read the clipboard", got, true);
    }
    let home = PathBuf::from(std::env::var("USERPROFILE").unwrap_or_default());
    expect("list the person's folder", std::fs::read_dir(&home).is_ok(), walled);
    if let Some(secret) = std::env::var_os("PHAI_TRY_SECRET") {
        expect("read a file of the person's", read(Path::new(&secret)), walled);
    }
    expect("list the person's Documents", std::fs::read_dir(home.join("Documents")).is_ok(), walled);
    expect("list the person's Desktop", std::fs::read_dir(home.join("Desktop")).is_ok(), walled);
    let exe = std::env::current_exe().unwrap_or_default();
    expect("list the program's folder", exe.parent().is_some_and(|d| std::fs::read_dir(d).is_ok()), walled);
    // its temporary folder is the container's own (under Packages), never the person's
    let own_temp = std::env::temp_dir();
    let packages = home.join("AppData").join("Local").join("Packages");
    let theirs = home.join("AppData").join("Local").join("Temp");
    expect("write the person's temporary folder", std::fs::write(theirs.join("phai-box-try.txt"), b"x").is_ok(), walled);
    let _ = std::fs::remove_file(theirs.join("phai-box-try.txt"));
    let in_own = std::fs::write(own_temp.join("phai-box-try.txt"), b"x").is_ok();
    let _ = std::fs::remove_file(own_temp.join("phai-box-try.txt"));
    expect(&format!("write its own temporary folder ({})", own_temp.display()), in_own, walled && !own_temp.starts_with(&packages));
    expect("write C:\\Users\\Public", std::fs::write("C:\\Users\\Public\\phai-box-try.txt", b"x").is_ok(), walled);
    if let Some(port) = std::env::var("PHAI_TRY_PORT").ok().and_then(|p| p.parse::<u16>().ok()) {
        expect("connect to this machine (a port that listens)", std::net::TcpStream::connect(("127.0.0.1", port)).is_ok(), walled);
    }
    let far = std::net::SocketAddr::from(([1, 1, 1, 1], 80));
    expect("connect to 1.1.1.1:80", std::net::TcpStream::connect_timeout(&far, std::time::Duration::from_secs(3)).is_ok(), walled);
    if let Some(parent) = std::env::var("PHAI_TRY_PARENT").ok().and_then(|p| p.parse::<u32>().ok()) {
        // SAFETY: an OpenProcess asked and closed
        let opened = |access: u32| unsafe {
            let h = OpenProcess(access, 0, parent);
            if !h.is_null() {
                CloseHandle(h);
            }
            !h.is_null()
        };
        expect("open the parent to put handles in it", opened(0x0040), walled);
        expect("open the parent to read its memory", opened(0x0010), walled);
    }
    // what it must still do
    expect("read Windows' fonts", read(Path::new("C:\\Windows\\Fonts\\tahoma.ttf")), false);
    expect("read its own program", read(&exe), false);
    out
}
