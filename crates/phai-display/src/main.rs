//! `phai-display`: Phai's display server on Linux (desktop/docs/plan.md stages 2, 3, 6). It takes
//! the screen through DRM/KMS, listens for Wayland programs at `$XDG_RUNTIME_DIR/wayland-0`, reads
//! keyboards and mice from /dev/input, and draws the desktop: the bamboo grove, glass windows that
//! move, close, maximize, minimize and grow, the taskbar, the start menu that searches in Thai, and
//! Thai time. Run as root on a text console (it needs the DRM master and the input devices).
//!
//!   phai-display [--card /dev/dri/cardN] [--run PROGRAM]... [--seconds N]

#[cfg(not(unix))]
fn main() {
    eprintln!("phai-display runs on Linux");
}

#[cfg(unix)]
fn main() {
    desk::run();
}

#[cfg(unix)]
mod desk {
    use phai_display::account::{self, Account};
    use phai_display::canvas::{Canvas, Rect};
    use phai_display::switcher;
    use phai_display::shell::{self, Ctl, Look, Part, Scene, Set, Settings, Setup, Sudo, SudoCtl, WinView, BOTTOM, menubar_h, SETUP_H, SETUP_W, SHOWCASE_H, SHOWCASE_W, SUDO_H, SUDO_W, title_h};
    use phai_input::evdev::{self, Device, Kind, ABS_X, ABS_Y, EV_ABS, EV_KEY, EV_REL, EV_SYN, REL_WHEEL, REL_X, REL_Y};
    use phai_input::{Keyboard, Press};
    use phai_wayland::server::{Ask, Client, Screen as WlScreen};
    use std::collections::HashMap;
    use std::os::unix::io::{AsRawFd, RawFd};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::process::Child;
    use std::time::{Duration, Instant};

    #[repr(C)]
    struct PollFd {
        fd: i32,
        events: i16,
        revents: i16,
    }
    extern "C" {
        fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
        fn accept(fd: i32, addr: *mut u8, len: *mut u32) -> i32;
        fn close(fd: i32) -> i32;
    }

    /// Alpine's X server for Wayland (temporary, decision 38).
    /// Not a program: what `run_root` takes as a restart that stops at the machine's own setup.
    const REBOOT_TO_BIOS: &str = "reboot-to-bios";
    const XWAYLAND: &str = "/usr/bin/Xwayland";

    type Key = (u64, u32);

    struct Win {
        /// The program it is of (its command), known while it lives: asked when it is gone (shell::stays).
        cmd: Option<String>,
        client: u64,
        toplevel: u32,
        surface: u32,
        x: i32,
        y: i32,
        minimized: bool,
        /// Where it was before it was maximized.
        saved: Option<Rect>,
        /// The program asked for full screen (a film, a presentation): the whole screen, no frame,
        /// no menu bar or dock while it is in front, and the screen kept on (power.rs's keep_full).
        full: bool,
        /// It was maximized when it went full screen: maximized again when it comes back.
        full_max: bool,
        placed: bool,
        /// Where it was drawn last, its shadow too.
        last: Rect,
        /// When it opened (a count), so the dock keeps programs in the order they were opened.
        born: u64,
        /// Its picture when it went down to the dock, to come back up with.
        shot: Option<(Vec<u32>, usize, usize)>,
        /// It has just opened: it comes out of its dock tile on its first frame.
        appearing: bool,
        /// Hidden while its picture comes out of the dock.
        hidden_until: Option<Instant>,
        /// Snapped into a zone (shell::Zone), and where it was before (its content), to go back to.
        snap: Option<(shell::Zone, Rect)>,
        /// The zone it was in when it was maximized or went full screen: it goes back there.
        zone: Option<(shell::Zone, Rect)>,
    }

    /// An X window as phai-display knows it (ด8, XWayland): what the window manager told of it, and
    /// the Phai window or menu it is shown as.
    #[derive(Default)]
    struct XWin {
        override_redirect: bool,
        mapped: bool,
        surface: Option<u32>,
        /// Where X has it (the root's units, the screen's). Its size is X's own: what the program asked, or what it was
        /// last told here; its picture may still be of the size before.
        geo: (i32, i32, i32, i32),
        title: String,
        class: String,
        transient: Option<u32>,
        /// The made-up toplevel (a window) or popup (a menu) id it is shown with, once mapped and
        /// with its surface.
        shown: Option<u32>,
        /// The place last told to X (to tell only changes).
        told: Option<(i32, i32, i32, i32)>,
        /// The state last told to it: over the whole screen, maximized, minimized.
        state: Option<(bool, bool, bool)>,
    }

    /// Xwayland running: its process, its Wayland client, the window manager's connection (made
    /// on a thread until it answers), the X windows.
    struct XRun {
        child: Child,
        client: u64,
        fd: RawFd,
        wm: Option<(phai_x11::Conn, phai_x11::Wm)>,
        ready: Option<std::sync::mpsc::Receiver<Result<XReady, String>>>,
        windows: HashMap<u32, XWin>,
        next_id: u32,
        focused: Option<u32>,
        /// Its clients counted (X-Resource): the question waiting, when last asked, the last count,
        /// and since when only the window manager has been left.
        count_seq: Option<u64>,
        counted: Instant,
        clients: usize,
        idle_since: Option<Instant>,
        /// The clipboard between X and Wayland programs (phai-x11's Clip), once the window manager
        /// is ready; Wayland readers waiting for an X owner's data (by fetch); a Wayland source's
        /// bytes read on threads for X requests, coming back here.
        clip: Option<phai_x11::Clip>,
        fetch_to: HashMap<u64, std::fs::File>,
        answers: (std::sync::mpsc::Sender<ClipAnswer>, std::sync::mpsc::Receiver<ClipAnswer>),
    }

    /// What the window manager's thread gives back: the connection, the window manager, and the
    /// clipboard bridge (made there, so the clipboard is X's as early as can be).
    type XReady = (phai_x11::Conn, phai_x11::Wm, Option<phai_x11::Clip>, Vec<phai_x11::WmEvent>, Vec<phai_x11::ClipEvent>);

    /// A Wayland source's bytes for an X request (None: refused).
    type ClipAnswer = (u64, Option<Vec<u8>>);

    /// The clipboard's owner when an X program holds it (no Wayland client has this key).
    const X_CLIP: u64 = u64::MAX;
    /// The clipboard's owner when the desktop itself copied words (`Desk::own_clip`).
    const OWN_CLIP: u64 = u64::MAX - 1;
    const OWN_MIMES: [&str; 3] = ["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

    /// The most a clipboard's contents may be when they cross between X and Wayland (phai-x11's
    /// own limit for a fetch); and how long a program has to write them.
    const CLIP_MOST: usize = 64 << 20;
    const CLIP_WAIT: Duration = Duration::from_secs(30);

    /// The window manager and the clipboard bridge made on Xwayland's `-wm` connection, the
    /// server grabbed meanwhile (GrabServer): no X program's request is done before the window
    /// manager runs and the clipboard is X's, so a program that pastes as soon as it starts
    /// (and so started Xwayland) finds what a Wayland program copied. The grab is let go after
    /// at most 2 s whatever happens; what came meanwhile is handed on to be told.
    fn x_setup(wm: UnixStream, offered: Option<Vec<String>>) -> Result<XReady, String> {
        let t0 = Instant::now();
        let mut c = phai_x11::Conn::setup(wm).map_err(|e| e.to_string())?;
        c.grab_server(true);
        let _ = c.flush();
        eprintln!("phai-display: X window manager connected in {} ms, the server grabbed", t0.elapsed().as_millis());
        let r = (|| {
            let mut w = phai_x11::Wm::new(&mut c).map_err(|e| e.to_string())?;
            let (mut wm_evs, mut clip_evs) = (vec![], vec![]);
            let clip = match phai_x11::Clip::new(&mut c, &w) {
                Ok(mut clip) => {
                    if let Some(m) = &offered {
                        clip.offer(&mut c, phai_x11::Selection::Clipboard, m);
                    }
                    let until = Instant::now() + Duration::from_secs(2);
                    // the bridge's atoms in, then a round trip: its SetSelectionOwner is done
                    let mut sync = None;
                    while Instant::now() < until {
                        let _ = c.flush();
                        let evs = c.read_events().map_err(|e| e.to_string())?;
                        let mut synced = false;
                        for e in &evs {
                            if let (Some(s), phai_x11::Event::Reply { seq, .. }) = (sync, e) {
                                synced |= *seq == s;
                            }
                            wm_evs.extend(w.handle(&mut c, e));
                            clip_evs.extend(clip.handle(&mut c, e));
                        }
                        if synced {
                            break;
                        }
                        if clip.ready() && sync.is_none() {
                            sync = Some(c.get_input_focus());
                        }
                        if evs.is_empty() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                    }
                    Some(clip)
                }
                Err(e) => {
                    eprintln!("phai-display: no clipboard with X programs: {e}");
                    None
                }
            };
            Ok((w, clip, wm_evs, clip_evs))
        })();
        c.grab_server(false);
        let _ = c.flush();
        eprintln!("phai-display: X window manager and clipboard ready in {} ms (clipboard {})", t0.elapsed().as_millis(), if offered.is_some() { "offered" } else { "empty" });
        r.map(|(w, clip, wm_evs, clip_evs)| (c, w, clip, wm_evs, clip_evs))
    }

    /// A Wayland program's clipboard bytes read to their end: at most CLIP_MOST, within CLIP_WAIT
    /// (a program that never closes its end is given up on); None when nothing could be read.
    fn read_bounded(r: std::io::PipeReader) -> Option<Vec<u8>> {
        use std::io::Read;
        use std::os::fd::AsFd;
        // non-blocking, so the time limit holds
        let fd = r.as_fd();
        let _ = rustix_nonblock(fd.as_raw_fd());
        let mut r = r;
        let (mut out, mut buf, start) = (Vec::new(), vec![0u8; 64 * 1024], Instant::now());
        loop {
            match r.read(&mut buf) {
                Ok(0) => return Some(out),
                Ok(n) => {
                    if out.len() + n > CLIP_MOST {
                        return None;
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::Interrupted => {
                    if start.elapsed() > CLIP_WAIT {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => return None,
            }
        }
    }

    /// O_NONBLOCK on a descriptor (fcntl F_GETFL 3, F_SETFL 4; O_NONBLOCK 0o4000 on Linux).
    fn rustix_nonblock(fd: RawFd) -> i32 {
        extern "C" {
            fn fcntl(fd: i32, cmd: i32, ...) -> i32;
        }
        // SAFETY: fcntl(2) on a descriptor the caller owns
        unsafe {
            let fl = fcntl(fd, 3);
            if fl < 0 {
                return fl;
            }
            fcntl(fd, 4, fl | 0o4000)
        }
    }

    fn born() -> u64 {
        static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    enum Drag {
        Move { key: Key, dx: i32, dy: i32 },
        /// `edges`: xdg_toplevel's resize_edge (top 1, bottom 2, left 4, right 8).
        Resize { key: Key, edges: u32, x0: i32, y0: i32, w0: i32, h0: i32, last: Instant },
    }

    /// The side of a window that stays where it is while its top or left edge is dragged: the program
    /// answers a new size in its own time, and the window is put back against `right` or `bottom` each
    /// time it does. Kept a moment after the button is let go, for the last answer.
    struct Held {
        key: Key,
        edges: u32,
        right: i32,
        bottom: i32,
        until: Option<Instant>,
    }

    /// ถอนโปรแกรม in a menu; none for a program of the system (the owner, 2026-12-29: "ต้องทำให้ remove ได้หมดทุกโปรแกรม ไม่มีข้อจำกัดใดๆ ยกเว้น
    /// system โปรแกรม").
    fn uninstall_row(cmd: &str, name: &str) -> Option<(String, &'static str, bool, CtxAct)> {
        phai_display::removing::may_go(cmd).then(|| (phai_display::removing::WORDS.into(), "delete", true, CtxAct::Uninstall(cmd.into(), name.into())))
    }

    /// What a row of the right-click menu does; windows by their key, programs by their command.
    #[derive(Clone)]
    enum CtxAct {
        /// บังคับปิดโปรแกรม: the window's program ended (SIGKILL), Phai's own window closed.
        Kill(Key),
        Open(String),
        Uninstall(String, String),
        Install,
        Show(Key),
        Minimize(Key),
        Maximize(Key),
        Close(Key),
        Programs,
        Control(usize),
        Screenshot,
        Record,
        Lock,
        /// ปักไว้ที่ dock (true) or เอาออกจาก dock, a program by its command.
        Pin(String, bool),
    }

    /// What แผงควบคุม > ออฟฟิศ asks phaid, on a thread of its own: look for Servers, join one
    /// (its name as shown), leave the office (its name).
    enum OfficeJob {
        Find,
        Join(String),
        Leave(String),
    }

    /// What แผงควบคุม > เข้ารหัสดิสก์ asks phaid (docs/ipc.md `disk-*`), on a thread of its own.
    enum DiskJob {
        State,
        Key(phai_display::control_panel::DiskFor),
        Kept(phai_display::control_panel::DiskFor),
        Save,
        Go(phai_display::control_panel::DiskFor),
        Cancel,
    }

    /// What แผงควบคุม > เครื่องพิมพ์'s threads answer (phai-print over IPP, each within phai-http's
    /// 10 s): the printers on the LAN; what a printer said of itself and its jobs; a printer added
    /// by its address and what it said; the test page sent (its job); a job cancelled.
    enum PrintAns {
        Found(Result<Vec<phai_print::printers::Printer>, String>),
        Said(String, Result<phai_print::printers::Status, String>, Result<Vec<phai_print::printers::Job>, String>),
        Added(phai_print::printers::Printer, Result<phai_print::printers::Status, String>),
        Printed(String, Result<i32, String>),
        Canceled(String, i32, Result<(), String>),
    }

    /// What a printer says of itself (Get-Printer-Attributes).
    fn print_status(uri: &str) -> Result<phai_print::printers::Status, String> {
        let m = phai_print::send(uri, &phai_print::printers::status_request(uri, 1))?;
        if !m.ok() {
            return Err(format!("status 0x{:04x}", m.code));
        }
        Ok(phai_print::printers::Status::from(&m))
    }

    /// What the Wi-Fi thread is asked to do (iwd over D-Bus, phai-wifi); each ends by looking again.
    enum WifiJob {
        Look,
        Scan,
        Power(bool),
        Join(phai_wifi::Net, Option<String>),
        Leave,
        Forget(phai_wifi::Net),
    }

    /// The Wi-Fi thread's answer: what it says of the job (a look says nothing), what is there now.
    struct WifiAnswer {
        look: bool,
        note: String,
        seen: Result<(Vec<phai_wifi::Station>, Vec<phai_wifi::Net>), String>,
    }

    /// A Wi-Fi job, on its own thread (joining takes seconds; iwd that hangs never stops the screen).
    /// Wi-Fi's words in the language the desktop speaks.
    fn spoken(words: String) -> String {
        if phai_surface::words::language() == "en" { phai_wifi::english(&words) } else { words }
    }

    /// Thai or English, as the desktop speaks.
    fn either(th: String, en: String) -> String {
        if phai_surface::words::language() == "en" { en } else { th }
    }

    fn wifi_job(job: WifiJob) -> WifiAnswer {
        use phai_wifi::Wifi;
        let error_words = |e: &phai_wifi::Error| spoken(phai_wifi::error_words(e));
        let look = matches!(job, WifiJob::Look);
        let mut w = match Wifi::open() {
            Ok(w) => w,
            Err(e) => return WifiAnswer { look, note: String::new(), seen: Err(error_words(&e)) },
        };
        let first = |w: &mut Wifi| w.look().ok().and_then(|(st, _)| st.into_iter().next());
        let said = |r: Result<(), phai_wifi::Error>| r.err().map(|e| error_words(&e)).unwrap_or_default();
        let note = match job {
            WifiJob::Look => String::new(),
            WifiJob::Scan => match first(&mut w) {
                Some(s) => {
                    let n = said(w.scan(&s));
                    // the scan's end: Scanning false again (a few seconds)
                    for _ in 0..60 {
                        std::thread::sleep(Duration::from_millis(100));
                        if first(&mut w).is_none_or(|s| !s.scanning) {
                            break;
                        }
                    }
                    n
                }
                None => String::new(),
            },
            WifiJob::Power(on) => match first(&mut w) {
                Some(s) => said(w.power(&s, on)),
                None => String::new(),
            },
            WifiJob::Join(n, pass) => match w.join(&n, pass.as_deref()) {
                Ok(()) => {
                    // the address: Phai's DHCP client on the device's interface (already running
                    // from the phai-wifi service, it is left as it is)
                    if let Some(s) = w.look().ok().and_then(|(st, _)| st.into_iter().find(|s| s.path == n.device)) {
                        let _ = std::process::Command::new("/usr/local/bin/phai-dhcp").args(["start", &s.iface]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
                    }
                    either(format!("เชื่อมต่อกับ {} แล้ว", n.name), format!("Connected to {}", n.name))
                }
                Err(e) => format!("{}: {}", n.name, error_words(&e)),
            },
            WifiJob::Leave => match first(&mut w) {
                Some(s) => said(w.leave(&s)),
                None => String::new(),
            },
            WifiJob::Forget(n) => match w.forget(&n) {
                Ok(()) => format!("ลืม {} แล้ว", n.name),
                Err(e) => error_words(&e),
            },
        };
        WifiAnswer { look, note, seen: w.look().map_err(|e| error_words(&e)) }
    }

    /// The right-click menu: where it was opened, its rows (words, icon, can be chosen, what it does).
    struct Ctx {
        at: (i32, i32),
        rows: Vec<(String, &'static str, bool, CtxAct)>,
    }

    /// Where a click lands.
    /// How ปิดเครื่องตอนนี้ไหม was answered.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    enum Answer {
        /// The act's own button (or Enter, or the count run out).
        Go,
        /// บังคับปิด: at once, the programs not waited for.
        Force,
        /// ยกเลิก, Escape, a press off the card.
        Cancel,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Hit {
        /// A place of the program panel, and where it is.
        Menu(phai_surface::launcher::Item, Rect),
        /// The notice of steps that did not start: 0 its details, 1 close, 2 the card itself.
        Notice(u8),
        /// มีรุ่นใหม่'s card: 0 ดูและติดตั้ง, 1 ไว้ทีหลัง, 2 the card.
        Update(u8),
        /// ปิดเครื่องตอนนี้ไหม (power_ask.phf): 0 the act, 1 cancel, 2 the card itself, 3 off the card, 4 บังคับปิด.
        PowerAsk(u8),
        /// The security page (Ctrl+Alt+Delete): it alone takes a press while open.
        Secure,
        MenuPanel,
        Start,
        DockApp(usize),
        DockWin(usize),
        /// An open window's tab on the menu bar, as an index into `listed()`.
        Tab(usize),
        DeskIcon(usize),
        Dock,
        Lang,
        Sound,
        Drive,
        /// The bell on the top bar (bell.rs).
        Bell,
        Bar,
        Win(usize, Part),
        Desktop,
    }

    /// The desktop's own windows: client 0, toplevel 1 (about) and 2 (the installer).
    const ABOUT: u64 = 0;
    const ABOUT_WIN: u32 = 1;
    const SETUP_WIN: u32 = 2;
    // 3 was the settings window ตั้งค่า (drawn in shell.rs's code): แผงควบคุม (control_panel.phf) took its place
    /// The owner's password before something runs as root.
    const SUDO_WIN: u32 = 4;
    /// จัดการเซิร์ฟเวอร์ (Phai Server).
    const SERVER_WIN: u32 = 5;
    /// แผงควบคุม (control_panel.phf), opened by ตั้งค่า.
    const CONTROL_WIN: u32 = 6;
    /// เกี่ยวกับเครื่องนี้ (about.phf), from ไผ่'s menu and the settings.
    const MACHINE_WIN: u32 = 7;
    /// The L key (Linux input-event-codes.h), for Win+L.
    const KEY_L: u16 = 38;
    /// The A key, for Win+A.
    const KEY_A: u16 = 30;
    /// The N key, for Win+N.
    const KEY_N: u16 = 49;
    /// The I key, for Win+I.
    const KEY_I: u16 = 23;
    /// E, D, S and R, for Win+E (ไฟล์ไผ่), Win+D (the desktop), Win+S and Win+R (find a program),
    /// Win+Shift+S (a picture of the screen).
    const KEY_E: u16 = 18;
    const KEY_D: u16 = 32;
    const KEY_S: u16 = 31;
    const KEY_R: u16 = 19;
    /// Q, F and P: what a notebook's search and second screen keys send with Win.
    const KEY_Q: u16 = 16;
    const KEY_F: u16 = 33;
    const KEY_P: u16 = 25;
    /// Where the settings window keeps what a person chose.
    const SETTINGS_FILE: &str = "/etc/phai/desktop.conf";
    /// What the bell keeps (bell.rs), in the person's home.
    const BELL_FILE: &str = ".local/state/phai/notices";
    /// A pipe a program put where a file should be does not hold the desktop up (asm-generic/fcntl.h).
    const O_NONBLOCK: i32 = 0o4000;
    /// The sound servers' nice, as RTKit gives them elsewhere.
    const SOUND_NICE: i32 = -11;
    /// Where the windows of the person of this uid were (places.rs); the display's own folder, root's alone to write.
    const PLACES: &str = "/var/lib/phai-display/windows-";
    /// The software centre at its update page.
    const UPDATES: &str = "phai-center updates";

    /// The installer's steps (phai-install's console English) in Thai.
    fn thai_step(s: &str) -> String {
        // the table is phai-install's, beside its steps (a step without its Thai fails there)
        phai_install::install::thai(s).unwrap_or(s).to_string()
    }

    /// Disks the installer may take: whole disks of 2 GB or more, none of whose parts is in use.
    fn disks() -> Vec<(String, String)> {
        let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
        let mut v = Vec::new();
        let mut names: Vec<String> = std::fs::read_dir("/sys/block").map(|d| d.flatten().filter_map(|e| e.file_name().into_string().ok()).collect()).unwrap_or_default();
        names.sort();
        for n in names {
            let ok = ["sd", "vd", "hd", "xvd", "nvme", "mmcblk"].iter().any(|p| n.starts_with(p)) && !n.contains("boot") && !n.contains("rpmb");
            if !ok {
                continue;
            }
            let read = |f: &str| std::fs::read_to_string(format!("/sys/block/{n}/{f}")).unwrap_or_default().trim().to_string();
            let bytes = read("size").parse::<u64>().unwrap_or(0) * 512;
            // Phai Kernel gives no file to a disk that can be pulled out; elsewhere the install stick is known by what is on it.
            // It is no choice: pressed by mistake, it would erase what the installer itself runs from.
            if bytes < 2 * 1024 * 1024 * 1024 || !std::path::Path::new(&format!("/dev/{n}")).exists() || mounts.lines().any(|l| l.split(' ').next().is_some_and(|s| phai_sys::medium::on_disk(s, &n))) || phai_sys::medium::install_stick(&n) {
                continue;
            }
            let model = read("device/model");
            let gb = bytes as f64 / 1e9;
            let size = if gb >= 100.0 { format!("{gb:.0} GB") } else { format!("{gb:.1} GB") };
            let mut label = if model.is_empty() { format!("/dev/{n} · {size}") } else { format!("/dev/{n} · {size} · {model}") };
            // any other that can be unplugged may be chosen, and says what it is
            if phai_sys::medium::removable(&n) {
                label.push_str(" · USB");
            }
            v.push((format!("/dev/{n}"), label));
        }
        v
    }

    struct Desk {
        screen: phai_drm::card::Screen,
        canvas: Canvas,
        look: Look,
        /// The other cores' painters for a large redraw (shell::draw_bands), made at the first one.
        painters: Vec<(Look, Canvas)>,
        /// The last large redraw: a second without another, and the painters' canvases are given back (shell::rest).
        large_at: Option<Instant>,
        /// The boot screen's last picture and when phai-display began: its first frames fade from
        /// it, 0.4 s (the owner: the boot screen then the desktop, no black between).
        fade_in: Option<(Vec<u32>, Instant)>,
        /// The login page's wind; being made in a thread; too slow on this machine (still until restart).
        breeze: Option<Breeze>,
        breeze_rx: Option<std::sync::mpsc::Receiver<(phai_display::bamboo::Moving, Option<phai_display::bamboo::Card>)>>,
        breeze_off: bool,
        /// What the last frame drawn took to draw and show, ms.
        last_draw_ms: f32,
        clients: HashMap<u64, Client>,
        next_client: u64,
        /// XWayland: the X display's sockets waiting (None: none could be made, or Xwayland is not
        /// installed); Xwayland while it runs; when it was started lately (a crash loop stops).
        x_sockets: Option<phai_display::xwayland::Sockets>,
        x_run: Option<XRun>,
        x_starts: Vec<Instant>,
        wins: Vec<Win>,
        focus: Option<Key>,
        kb: Keyboard,
        devices: Vec<Device>,
        ptr: (f64, f64),
        drawn_ptr: (i32, i32),
        drag: Option<Drag>,
        held: Option<Held>,
        /// The program panel, open: its form's state (programs.phf).
        menu: Option<phai_surface::Live>,
        toast: Option<(String, Instant)>,
        /// The steps that did not start at this boot (phai-init's list), until the card is closed.
        notice: Option<Vec<String>>,
        /// มีรุ่นใหม่ (update_card.rs): what the last look found, whether its card shows, the look
        /// running, and when the next one is.
        update: Option<phai_display::update_card::News>,
        update_shown: bool,
        update_rx: Option<std::sync::mpsc::Receiver<Option<String>>>,
        update_clock: phai_display::update_card::Clock,
        /// ปิดเครื่องตอนนี้ไหม, asked (power_ask.rs), and the count last drawn.
        power_ask: Option<phai_display::power_ask::Ask>,
        /// The shutdown sound, playing (main_goodbye.rs).
        goodbye: Option<Goodbye>,
        /// The security page, Ctrl+Alt+Delete (secure.phf), and the window that had the keyboard.
        secure: Option<phai_display::secure::Page>,
        focus_before_secure: Option<Key>,
        power_ask_drawn: Option<u64>,
        pointer_in: Option<(u64, u32)>,
        full: bool,
        damage: phai_display::wide::Damage,
        /// What of `damage` is a change of one program's picture and nothing else: the window, where, and whether it is solid there
        /// ([`shell::inside`]); `mixed`: something else changed too.
        inner: Vec<(Key, Rect, bool)>,
        mixed: [bool; 2],
        /// Where each surface was last drawn and which part of it: a commit there changes only its own pixels.
        laid: HashMap<(u64, u32), (Key, Rect, Rect)>,
        last_click: (Instant, i32, i32),
        children: Vec<Child>,
        /// To the person's side of the keys for what plays (media_key), once one was pressed.
        media_line: Option<std::process::ChildStdin>,
        runtime: String,
        keymap: (RawFd, u32),
        machine: phai_display::about::Machine,
        frames: u64,
        draw_ms: f64,
        /// Of those frames, the ones that were one program's picture alone, and their time.
        alone: (u64, f64),
        /// This second's start and its frames; the most frames in one second since the last
        /// statistics (frames a second, against the screen's refresh).
        second: (Instant, u32),
        busiest: u32,
        /// Flips that came late in a row (three: one buffer).
        late_flips: u32,
        last_draw: Instant,
        /// When the programs' frame callbacks were last answered, with a drawing or without one.
        last_told: Instant,
        /// The same for minimized windows (once a second).
        last_told_hidden: Instant,
        /// Where the left button went down, while it is held.
        pressed_at: Option<(i32, i32)>,
        /// Whether the screen's flips keep the refresh's time.
        pace: shell::Pace,
        minute: u32,
        /// The second the login page's clock shows.
        clock_second: u32,
        quit: bool,
        setup: Setup,
        /// The clipboard: the client that set it, its source, the MIME types.
        selection: Option<(u64, u32, Vec<String>)>,
        /// What the desktop itself copied (OWN_CLIP).
        own_clip: std::sync::Arc<str>,
        /// Running from the CD or a USB stick.
        live: bool,
        /// From the CD, trying Phai before installing (desktop/docs/blueprint.md: "เลือก ลองใช้ หรือ
        /// ติดตั้ง"): the whole desktop shows. Not trying, the installer is alone on the bamboo (the
        /// owner, 2026-12-03: "ตอนติดตั้ง ไม่ควรจะมี icon อะไรพวกนี้").
        trying: bool,
        settings: Settings,
        /// The install running: its lines as they come, and the program.
        setup_run: Option<(std::sync::mpsc::Receiver<String>, Child)>,
        /// The person programs run as (None: root, as before there were accounts).
        person: Option<Account>,
        /// จับภาพจอ asked from the menu: when to take it.
        shot_due: Option<Instant>,
        /// บันทึกจอไผ่ (main_record.rs): the film of the screen being made.
        record: Film,
        /// The water-drop springs and when they were last moved.
        springs: phai_display::spring::Springs,
        springs_at: Instant,
        /// What was under the pointer, and where what still swells is.
        hover: phai_display::hover::Hover,
        /// What an icon under the resting pointer says.
        tip: phai_display::tips::Tip,
        /// Where each program's window was when closed (places.rs), whose they are, and the windows open now that are to be
        /// remembered: their program and size.
        places: phai_display::places::Places,
        places_of: Option<u32>,
        kept: HashMap<Key, (String, (i32, i32))>,
        /// The button a program was last opened from, and when: its first window pours out of it.
        launched_from: Option<(Rect, Instant)>,
        /// The toast the springs last dropped in.
        toast_seen: Option<String>,
        started_at: Instant,
        /// Windows on their way out: their picture (and size), where they were, where they go (a
        /// dock tile when minimized), when they started.
        ghosts: Vec<Ghost>,
        /// One of Phai's own windows on its way to another size: which, and its size now.
        own_size: Option<(u32, (i32, i32))>,
        /// The part of a window to draw, while its picture is taken on its way.
        extent: Option<(Key, (i32, i32))>,
        /// The window that changed its size last, and how long its last picture took, ms.
        answered: Option<(Key, f32)>,
        /// The dock hiding for a maximized window on this screen, and when it last moved on.
        dock_hide: phai_display::dock::AutoHide,
        /// The top bar's own: it comes back at the top edge.
        bar_hide: phai_display::dock::AutoHide,
        dock_at: Instant,
        /// While windows fade: the screen as drawn without them, and the part of the screen they
        /// cover this frame. A frame where nothing else changed is this picture copied back
        /// under them and they drawn over it: no glass, shadow or window is drawn again.
        backdrop: Option<Vec<u32>>,
        ghost_damage: phai_display::wide::Damage,
        /// Phai's cursors (assets/cursors) at 32 px, by name; the turning ones in frames.
        cursors: HashMap<&'static str, Vec<phai_display::cursor::Cursor>>,
        /// Since a program was started from Phai, until its first window shows (at most 30 s):
        /// the pointer turns (the owner: "คลิก icon เปิดโปรแกรม ก็ wait ด้วย ทุกเหตุการณ์").
        busy: Option<Instant>,
        /// The cursor last drawn (its name and frame, or a program's picture) and where.
        drawn_cursor: String,
        drawn_cursor_rect: Rect,
        /// The kernel's word that the screen changed (a VM's window resized, a monitor plugged in).
        hotplug: Option<phai_drm::card::Hotplug>,
        /// แผงควบคุม: its form's Live (what was typed and chosen stays) and what it shows.
        cp: phai_surface::Live,
        cp_view: phai_display::control_panel::View,
        /// The right-click menu, when open.
        ctx: Option<Ctx>,
        /// The password window: what it asks, the command to run as root once it is right, how
        /// many tries were wrong, and no try before this moment (each wrong one waits longer).
        sudo: Sudo,
        sudo_then: Vec<String>,
        /// The machine's new name to give phaid (`set-hostname`) once the password is right, in
        /// place of a command (จัดการเซิร์ฟเวอร์'s ชื่อเครื่องและเวลา).
        sudo_host: Option<String>,
        /// A program (what starts it, its name) to be taken off once the password is right, those being taken off (the first now), and its answer.
        sudo_remove: Option<(String, String)>,
        removing: std::collections::VecDeque<(String, String)>,
        removing_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
        /// แผงควบคุม's big thing to do once the password is right (the disk's encryption; confirm.rs).
        sudo_cp: Option<phai_display::control_panel::Cp>,
        /// The session's `phai-ask` socket (ask_socket), once a person is logged in.
        asks: Option<UnixListener>,
        /// ให้คนอื่นเข้ามาช่วยเครื่องนี้ (main_share.rs, docs/share.md): its socket, the one session, the switch.
        share: ShareHub,
        /// The program whose request the password window is asking for, answered on its own
        /// connection (shell::ASK_NO when it is not done, ASK_YES when it runs).
        sudo_asker: Option<UnixStream>,
        /// Requests run as root, answered ASK_DONE or ASK_FAILED when each ends (by its pid).
        ask_jobs: Vec<(u32, UnixStream)>,
        sudo_fails: u32,
        sudo_after: Instant,
        /// Whose password was right on the login page, waiting for their phone's code (Step::Code), and the wrong codes so far.
        asked: Option<(Account, u8)>,
        /// The office's answer to the login page, coming (office_ask).
        sign_rx: Option<std::sync::mpsc::Receiver<(&'static str, String, Result<phai_json::Value, String>)>>,
        /// The office's policy for the person in the session (empty for a local account): the
        /// screen locked after `lock_minutes` with no input, the programs it denies not opened.
        policy: phai_directory::Policy,
        /// The last key, mouse or touch, for the policy's lock.
        last_input: Instant,
        /// พลังงานและแบตเตอรี่ (power.rs): its decisions, read from /etc/phai/power.conf at the
        /// first tick (the lid known by then); the battery last read and when; another screen
        /// plugged in; the clocks that notice a sleep; the backlight before dimming and before the
        /// battery saver; a sleep's answer coming.
        power: phai_display::power::Engine,
        power_ready: bool,
        power_battery: Option<phai_display::power::Reading>,
        power_read: Instant,
        power_tick_at: Instant,
        external: bool,
        /// A second screen on the card, with the same picture or more of the desktop (main_second.rs, main_wide.rs).
        twin: SecondHub,
        /// Where the second screen is, in units, while the desktop goes on over it (main_wide.rs).
        span: Option<Rect>,
        /// A film on the card's own plane (main_film.rs).
        film: FilmHub,
        power_clock: (Instant, std::time::SystemTime),
        backlight_dim: Option<f32>,
        backlight_saver: Option<f32>,
        suspend_rx: Option<std::sync::mpsc::Receiver<(&'static str, std::io::Result<()>)>>,
        /// The login page or the lock screen while Some; the person's session starts at the first
        /// right password of the boot.
        login: Option<shell::Login>,
        /// จัดการเซิร์ฟเวอร์'s page and data; the reading thread's answer and when it was asked.
        server: shell::ServerView,
        server_rx: Option<std::sync::mpsc::Receiver<phai_display::server::ServerData>>,
        server_asked: Instant,
        perf_at: Instant,
        perf_read: Instant,
        perf_said: Instant,
        /// ประสิทธิภาพ's graphs: when they are next drawn, and when they last were; None while nobody sees them.
        perf_due: Option<(Instant, Instant)>,
        backup_rx: Option<std::sync::mpsc::Receiver<String>>,
        session_started: bool,
        focus_before_lock: Option<Key>,
        /// The sound output's volume (wpctl), asked now and then.
        volume: Option<(u8, bool)>,
        volume_asked: Instant,
        /// Sound keys pressed before the sound of this session was there: done when it is (sound.rs).
        sound_keys: phai_display::sound::Early,
        volume_rx: Option<std::sync::mpsc::Receiver<Option<(u8, bool)>>>,
        /// A sound key pressed while the last was still at work.
        sound_next: Option<phai_display::sound::Want>,
        /// Wi-Fi (แผงควบคุม > เครือข่าย): what iwd said last, the thread asking it, what it said of the
        /// last thing done, when it was asked.
        wifi_seen: Option<Result<(Vec<phai_wifi::Station>, Vec<phai_wifi::Net>), String>>,
        wifi_rx: Option<std::sync::mpsc::Receiver<WifiAnswer>>,
        /// A server's address being put on its card from the installer.
        address_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
        /// What was asked while something else was being done: next.
        wifi_next: Option<WifiJob>,
        wifi_note: String,
        /// What the thread does changes something (not only a look).
        wifi_doing: bool,
        wifi_noted: Instant,
        /// ออฟฟิศ (แผงควบคุม): the Servers found last (address, name, second line), the thread asking
        /// phaid, what is being done or was just done, ออกจากออฟฟิศ pressed once (a second press leaves).
        office_servers: Vec<(String, String, String)>,
        office_rx: Option<std::sync::mpsc::Receiver<(OfficeJob, Result<phai_json::Value, String>)>>,
        /// เข้ารหัสดิสก์: what the page shows, phaid's answer on its way, when it was last asked.
        disk: phai_display::control_panel::Disk,
        disk_rx: Option<std::sync::mpsc::Receiver<(DiskJob, Result<phai_json::Value, String>)>>,
        /// การเข้าดูแลเครื่องทาง SSH (ssh_page.rs: its state and its one job running).
        ssh: phai_display::ssh_page::Ssh,
        /// ให้ช่างเข้าดูแล (main_door.rs, helper_ask.rs): the door as last heard, and who it was asked for.
        door: phai_display::helper_ask::Door,
        door_who: Option<String>,
        /// The event now in `input` is a remote helper's (share_inject), not the machine's own mouse or keyboard.
        from_afar: bool,
        disk_asked: Instant,
        /// เครื่องพิมพ์: the machine's printers (/etc/phai/printers.conf); what the chosen one said
        /// and its jobs; what is being done, in words; the threads' channel; what is on its way
        /// (each once: "find", "ask URI", "add", "test URI", "cancel ID"); when it was last asked.
        printers: phai_print::printers::Printers,
        printer_status: Option<(String, Result<phai_print::printers::Status, String>)>,
        printer_jobs: Vec<phai_print::printers::Job>,
        print_note: String,
        /// บลูทูธ: the link to phai-bluetooth's owner (started with the session), what it says,
        /// the question waiting, what is being done in words, and whether this page asked it to
        /// look for devices (to stop when the page closes).
        bt: Option<phai_display::bt::Link>,
        bt_up: Option<Result<(), String>>,
        bt_adapters: Vec<phai_bluetooth::client::AdapterLine>,
        bt_devices: Vec<phai_bluetooth::client::DeviceLine>,
        bt_ask: Option<(u16, phai_bluetooth::Address, phai_bluetooth::client::Ask)>,
        bt_note: String,
        bt_scanning: Option<u16>,
        /// Since when: it ends by itself (`BT_LOOK`).
        bt_since: Option<Instant>,
        print_ch: (std::sync::mpsc::Sender<PrintAns>, std::sync::mpsc::Receiver<PrintAns>),
        print_busy: std::collections::HashSet<String>,
        print_asked: Instant,
        office_note: String,
        office_sure: bool,
        wifi_asked: Instant,
        battery: Option<phai_sys::Battery>,
        /// การตั้งค่าด่วน (crate::quick): open; the machine's backlight, airplane mode and battery
        /// saving as last read; a bar being dragged (0 brightness, 1 sound); the night light.
        quick_open: bool,
        /// ระฆังแจ้งเตือน (crate::bell): what the machine told this person, and its panel; the disk nearly full; how many days the
        /// server's backups have stopped; when these two are looked at next.
        bell: phai_display::bell::Bell,
        bell_full: phai_display::bell::Full,
        /// Whose notices are in it (their uid); None: nobody's have been read since the start.
        bell_of: Option<u32>,
        bell_backups: Option<i64>,
        bell_look: Instant,
        /// Alt+Tab open: each window's picture, title, icon and key, and the one chosen.
        switcher: Option<(Vec<(Option<phai_surface::Picture>, String, &'static str, Key)>, usize)>,
        /// The switcher opened by Win+Tab: it stays until a card is chosen (Enter, a click) or Esc,
        /// as Windows' Task View, rather than going when a key is let go.
        switcher_stays: bool,
        /// Snap: where the window being dragged would go. Only a drag puts a window in a zone, + always fills the screen: a menu that
        /// opened by itself over a resting pointer took the next click, the close button's too (the owner, 2026-12-28).
        snap_hint: Option<shell::Zone>,
        /// Full screen (true) or maximized (false) asked for by windows that have no picture yet: done when they are placed.
        early: HashMap<Key, bool>,
        /// That is on the second screen.
        snap_there: bool,
        /// The Phai menu open (topbar.phf's menu `start`, phai_display::phai_menu).
        phai_menu: Option<phai_surface::menu::Menu>,
        /// The Win key pressed with no other key yet (let go, it opens the program panel).
        meta_alone: bool,
        /// Win+D: the windows it put down, to be brought back by Win+D again (as Windows' Show desktop).
        desktop_shown: Vec<Key>,
        recent: Vec<String>,
        quick_hw: (Option<f32>, Option<bool>, Option<bool>),
        /// Airplane mode turned on where the kernel has no switch over the radios: what was on before (Wi-Fi, Bluetooth).
        airplane_kept: Option<(bool, bool)>,
        /// The keyboard's key for it was pressed: done once the Wi-Fi has said how it is.
        airplane_asked: bool,
        quick_drag: Option<u8>,
        /// A dock tile held: which, its program's command (None: a program that is not one of the
        /// list, which does not move), where it was pressed, and whether it is being moved (a click
        /// opens its program when let go; moved, the dock's new order is kept).
        dock_held: Option<(phai_display::dock::Tile, Option<String>, (i32, i32), bool)>,
        /// When a button of the mouse last went down.
        down_since: Instant,
        /// How the mouse is used, said in the log: a trial's stick alone asks for it (`mouse::Watch`).
        mouse: Option<phai_display::mouse::Watch>,
        /// แผงควบคุม's slider being dragged, and the window's content then.
        cp_held: Option<(&'static str, Rect)>,
        night: bool,
        /// Drives Phai mounted for the person: device, where, what they call it.
        drives: Vec<(String, String, String)>,
        /// Partitions already looked at (mounted, or left alone), until they are unplugged.
        /// each partition looked at, with its file's inode: a card put in another's place has the same name
        drives_seen: Vec<(String, u64)>,
        /// Those a program of ours reads (Phai Kernel).
        sticks: Vec<phai_display::drives::Stick>,
    }

    struct Ghost {
        pic: Vec<u32>,
        w: usize,
        h: usize,
        from: Rect,
        to: Option<Rect>,
        start: Instant,
        /// Coming out of the dock (the genie played backwards).
        out: bool,
        /// Moving from `from` to its new place `to` (maximize, restore, full screen), the window
        /// hidden under it until it ends.
        morph: bool,
        /// Whose move it is (a morph's), the size it is asked to take, and the size it had when asked.
        whose: Option<(Key, (i32, i32), (i32, i32))>,
        /// Since when it melts into the window's new picture (a morph that arrived).
        melt: Option<Instant>,
        /// A morph's: its picture grows with it (a film), and its frame is Phai's.
        stretch: bool,
        framed: bool,
        /// A morph's, its program told one size after another on the way.
        steps: Option<Steps>,
    }

    /// A window that changes its size in steps: the program lays itself out at each, as when its edge is pulled (the owner,
    /// 2027-01-01: "หน้าต่างมันต้องยืดเอง ไม่ใช่ขยายให้ใหญ่แล้ววาดใหม่ทับนะ").
    struct Steps {
        /// What it is told at the end: xdg_toplevel's states.
        states: Vec<u32>,
        /// The size it was told last, when, and whether that was its last.
        told: Option<((i32, i32), Instant)>,
        last: bool,
        /// How long its last picture took, ms.
        late: f32,
        /// The size of its picture shown now.
        shown: (i32, i32),
        /// What it shows is a surface within its own (Firefox's page), which may take its new size some pictures after it.
        inner: bool,
    }

    impl Ghost {
        /// How long it lasts: every window's move is shell::WINDOW_MS, the same for every window the
        /// screen shows (Phai's own, Wayland's, X's; the owner, 2026-12-21: "มันต้องเป็นทุก windows สิ",
        /// "เอาสักครึ่งวิ"); none with motion off.
        fn ms(&self) -> u128 {
            let a = if self.morph {
                shell::Anim::Morph
            } else if self.to.is_some() {
                shell::Anim::Genie
            } else {
                shell::Anim::Fade
            };
            shell::anim_ms(a) as u128
        }
        /// The step to draw: 0 the window, 1 gone into the tile.
        fn step(&self) -> f32 {
            if let Some(m) = self.melt {
                return 1.0 + (m.elapsed().as_millis() as f32 / shell::MELT_MS as f32).min(1.0);
            }
            let p = (self.start.elapsed().as_millis() as f32 / self.ms() as f32).min(1.0);
            if self.out {
                1.0 - p
            } else {
                p
            }
        }
        /// What [`shell::draw_ghosts`] draws.
        fn view(&self) -> shell::Ghost<'_> {
            (&self.pic[..], self.w, self.h, self.from, self.to, self.step(), self.morph.then_some(shell::Moved { stretch: self.stretch, framed: self.framed }))
        }
        /// Fading: only where the window stands, little to draw again; the genie: all the way to
        /// its tile.
        fn area(&self) -> Rect {
            self.to.map(|t| self.from.union(&t)).unwrap_or(self.from).grow(28)
        }
    }

    // How long a window fades or pours: shell::WINDOW_MS, half a second, for every move (the owner,
    // 2026-12-21: "ให้ไหลเร็วกว่านี้ เอาสักครึ่งวิ"; the fade was 400 ms from 2026-12-05, the genie 1 s from 2026-12-19).

    extern "C" {
        fn setgroups(n: usize, list: *const u32) -> i32;
        fn setgid(gid: u32) -> i32;
        fn setuid(uid: u32) -> i32;
        fn kill(pid: i32, sig: i32) -> i32;
        fn umask(mask: u32) -> u32;
        fn setpriority(which: i32, who: u32, nice: i32) -> i32;
    }

    /// The group of the people who sign in at the screen (docs/people-files.md 5, phai_sys::share):
    /// made the first time (a system group, as `addgroup -S`), its id.
    fn people_group() -> Option<u32> {
        let read = || phai_sys::share::gid_of(&std::fs::read_to_string("/etc/group").unwrap_or_default());
        if let Some(g) = read() {
            return Some(g);
        }
        let _users = phai_sys::account::alone();
        if let Some(g) = read() {
            return Some(g);
        }
        match std::process::Command::new("addgroup").args(["-S", phai_sys::share::GROUP]).status() {
            Ok(s) if s.success() => {}
            other => eprintln!("phai-display: addgroup {}: {other:?}", phai_sys::share::GROUP),
        }
        read()
    }

    /// The person of this desktop: the one the installer named, or on the live CD its own "phai"
    /// (made now, with no password).
    fn person(live: bool) -> Option<Account> {
        let read = |name: &str| {
            let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
            let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
            account::find(&passwd, &group, name)
        };
        let named = std::fs::read_to_string(account::DESKTOP_USER).unwrap_or_default().trim().to_string();
        if !named.is_empty() {
            return read(&named);
        }
        if !live {
            return None;
        }
        if read(account::LIVE_USER).is_none() {
            let _users = phai_sys::account::alone();
            let ok = std::process::Command::new("adduser").args(["-D", "-g", account::LIVE_FULL_NAME, "-s", "/bin/sh", account::LIVE_USER]).status().is_ok_and(|s| s.success());
            if !ok {
                eprintln!("phai-display: could not make the live CD's person");
                return None;
            }
            for g in ["audio", "video", "netdev", "cdrom"] {
                let _ = std::process::Command::new("addgroup").args([account::LIVE_USER, g]).status();
            }
        }
        let _ = std::fs::write(account::DESKTOP_USER, format!("{}\n", account::LIVE_USER));
        read(account::LIVE_USER)
    }

    /// The login page for `people`, with someone else typed by name (of the office, when this
    /// machine joined one);
    /// its curtain down (the time over the grove) until a key or a press lifts it.
    fn login_page(people: Vec<(String, String)>, first: &str) -> shell::Login {
        let mut l = shell::Login::of(people, first);
        l.curtain = true;
        // ผู้ใช้อื่น on every machine (the owner, 2026-12-13), คนอื่นในออฟฟิศ on an office's
        let office = std::fs::read_to_string(account::OFFICE_FILE).ok().and_then(|t| account::office_name(&t));
        l.with_other(office.as_deref())
    }

    /// The wind in the login page's grove (the owner, 2026-12-10: "ต้นไผ่แต่ละต้น เอนไปมา พร้อมด้วย
    /// แสงฟองอากาศ", "แสงข้างหลังให้เคลื่อนที่", "ไม่ต้องเป็น loop นะ ให้เป็น random"): the grove in
    /// parts (bamboo::Grove), put together again for each frame and frosted for the card's glass.
    struct Breeze {
        grove: phai_display::bamboo::Moving,
        /// Its parts on the graphics card, which then lays each frame (the owner, 2026-12-11: on
        /// both editions); None: the CPU's bands (no card, PHAI_GPU=off, or it failed).
        card: Option<phai_display::bamboo::Card>,
        /// This page's own wind: another login page, another.
        seed: u32,
        born: Instant,
        due: Instant,
        /// The last frames' cost (the grove and its frost), ms: only the last few are kept.
        costs: Vec<f32>,
        /// The log told it is slower than the wind's pace here (said again only when it changes).
        slow_said: bool,
        /// The frost on the glass is this grove's (else made whole first), and the band of it made again next.
        frosted: bool,
        band: usize,
        /// The frame before the last, whose memory the next one takes: a new screen's worth each time was the kernel's work and the
        /// caches' for nothing.
        spare: Vec<u32>,
        /// The whole page was drawn with it: from then on only what moves is.
        drawn: bool,
        /// The still wallpaper and its frost, put back when the wind stops.
        still: (std::sync::Arc<Vec<u32>>, std::sync::Arc<Vec<u32>>),
    }

    /// A frame of the wind each 33 ms at most (30 a second: the wind is slow; the screen's refresh
    /// is not needed). The grove moves all the time the login page shows (the owner, 2026-12-10:
    /// "มันควรจะไหวตลอดเลย"): a slow machine takes fewer frames, never none.
    const BREEZE_FRAME: Duration = Duration::from_millis(33);
    /// On battery, a frame each 50 ms at most (the owner, 2026-12-28, at the Dell: "จะได้ดูลื่นไหล"; 100 before the frames cost less).
    const BREEZE_BATTERY: Duration = Duration::from_millis(50);
    /// The processor's frost: what is no large glass (the keys at the corner, the people's names) is made again a band of the screen each
    /// frame, so many bands in all; the large glass each frame.
    const FROST_BANDS: usize = 16;
    /// How long Bluetooth's page looks for devices by itself; its button looks again.
    const BT_LOOK: Duration = Duration::from_secs(180);
    /// The card goes down again after this long with nothing typed.
    const CURTAIN_AFTER: Duration = Duration::from_secs(60);

    /// The people the login page offers: everyone who can log in here and has a password
    /// (account::people), as (login name, the name people read).
    fn login_people() -> Vec<(String, String)> {
        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
        let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
        let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
        account::people(&passwd, &group).into_iter().filter(|a| account::shadow_hash(&shadow, &a.name).is_some()).map(|a| (a.name, a.full_name)).collect()
    }

    /// A Windows program marked executable runs through `phai` (binfmt_misc, MZ), as a double-click
    /// opens one; registered once a boot, where the kernel has binfmt_misc and phai-win is here
    /// (on no CD since 2026-12-23): without it the kernel's own answer, "Exec format error", is the true one.
    fn windows_programs() {
        let dir = "/proc/sys/fs/binfmt_misc";
        if !std::path::Path::new(&format!("{dir}/register")).exists() {
            let _ = std::process::Command::new("mount").args(["-t", "binfmt_misc", "binfmt_misc", dir]).status();
        }
        if std::path::Path::new(&format!("{dir}/phai-exe")).exists() || !["/usr/local/bin/phai", "/usr/local/bin/phai-win"].iter().all(|p| std::path::Path::new(p).exists()) {
            return;
        }
        // Documentation/admin-guide/binfmt-misc.rst: :name:type:offset:magic:mask:interpreter:flags
        match std::fs::write(format!("{dir}/register"), ":phai-exe:M::MZ::/usr/local/bin/phai:") {
            Ok(()) => eprintln!("phai-display: Windows programs (MZ) run through phai"),
            Err(e) => eprintln!("phai-display: binfmt_misc: {e}"),
        }
    }

    /// The disk Phai is installed on (a partition whose ext4 label is phai-root), if any.
    /// The installer: the CD's own, or the one on the way.
    fn installer() -> &'static str {
        if std::path::Path::new("/usr/local/bin/phai-install").exists() { "/usr/local/bin/phai-install" } else { "phai-install" }
    }

    /// Whether the installer can put a new system on `disk` and keep its people and files. One that does not know the question says no.
    fn can_keep(disk: &str) -> bool {
        let said = std::process::Command::new(installer()).args(["look", disk]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        said.is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"kept "))
    }

    fn installed_disk() -> Option<String> {
        use phai_display::drives;
        let parts = drives::partitions(&std::fs::read_to_string("/proc/partitions").unwrap_or_default());
        parts.into_iter().find_map(|p| {
            let mut head = vec![0u8; 2048];
            std::fs::File::open(format!("/dev/{p}")).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).ok()?;
            let (fs, label) = drives::identify(&head)?;
            (fs == drives::Fs::Ext && label == phai_install::install::ROOT_LABEL).then(|| format!("/dev/{}", drives::disk_of(&p)))
        })
    }

    // ให้คนอื่นเข้ามาช่วยเครื่องนี้: the socket and the desktop's side (docs/share.md)
    include!("main_share.rs");
    include!("main_record.rs");
    include!("main_door.rs");
    include!("main_goodbye.rs");
    include!("main_second.rs");
    include!("main_wide.rs");
    include!("main_film.rs");

    /// The person's runtime directory with the Wayland socket in it (a link to phai-display's,
    /// which they may now use and no one else but root).
    /// The session's `phai-ask`: programs of the person logged in ask for something to run as root
    /// after the owner's password (shell::OwnerAsk). The socket is theirs alone (0600) and linked
    /// from their own runtime folder, as the screen's socket is.
    fn ask_socket(a: &Account, runtime: &str) -> Option<UnixListener> {
        use std::os::unix::fs::{chown, PermissionsExt};
        let path = format!("{runtime}/ask");
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).map_err(|e| eprintln!("phai-display: {path}: {e}")).ok()?;
        l.set_nonblocking(true).ok()?;
        let _ = chown(&path, Some(a.uid), Some(a.gid));
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        let link = format!("{}/phai-ask", a.runtime());
        let _ = std::fs::remove_file(&link);
        let _ = std::os::unix::fs::symlink(&path, &link);
        Some(l)
    }

    /// An answer to a program that asked on phai-ask (a line; one that went away is not waited for).
    fn tell(s: &mut UnixStream, word: &str) {
        use std::io::Write;
        match s.write_all(format!("{word}\n").as_bytes()) {
            Ok(()) => eprintln!("phai-display: answered the program that asked: {word}"),
            Err(e) => eprintln!("phai-display: the program that asked is gone ({word}: {e})"),
        }
    }

    /// Where on a screen `n` wide (or high) an absolute pointer's `v` is, its axis going over `r`.
    fn on_axis(v: i32, r: (i32, i32), n: f64) -> f64 {
        ((v as f64 - r.0 as f64) / (r.1 as f64 - r.0 as f64).max(1.0) * (n - 1.0)).clamp(0.0, n - 1.0)
    }

    /// The uid of the program at the other end of a Unix socket (SO_PEERCRED).
    fn peer_uid(s: &std::os::unix::net::UnixStream) -> Option<u32> {
        use std::os::unix::io::AsRawFd;
        extern "C" {
            fn getsockopt(fd: i32, level: i32, name: i32, val: *mut u8, len: *mut u32) -> i32;
        }
        // struct ucred: pid, uid, gid (i32, u32, u32); SOL_SOCKET 1, SO_PEERCRED 17
        let mut cred = [0u32; 3];
        let mut len = 12u32;
        // SAFETY: `cred` is 12 bytes and `len` says so; the kernel writes at most that.
        let r = unsafe { getsockopt(s.as_raw_fd(), 1, 17, cred.as_mut_ptr() as *mut u8, &mut len) };
        (r == 0 && len == 12).then_some(cred[1])
    }

    fn prepare_runtime(a: &Account, runtime: &str, sock: &str) {
        use std::os::unix::fs::{chown, PermissionsExt};
        let _ = std::fs::set_permissions(runtime, std::fs::Permissions::from_mode(0o711));
        let _ = chown(sock, Some(a.uid), Some(a.gid));
        let _ = std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o600));
        let rt = a.runtime();
        let _ = std::fs::create_dir_all("/run/user");
        let _ = std::fs::create_dir_all(&rt);
        let _ = chown(&rt, Some(a.uid), Some(a.gid));
        let _ = std::fs::set_permissions(&rt, std::fs::Permissions::from_mode(0o700));
        let link = format!("{rt}/wayland-0");
        let _ = std::fs::remove_file(&link);
        if let Err(e) = std::os::unix::fs::symlink(sock, &link) {
            eprintln!("phai-display: {link}: {e}");
        }
    }

    /// Whether phai-splash spoke English (phai_splash::english: the installer's CD, or English chosen).
    fn phai_splash_english() -> bool {
        shell::live_cd() || Settings::parse(&std::fs::read_to_string(SETTINGS_FILE).unwrap_or_default()).language == 1
    }

    /// The boot screen as phai-splash last drew it (bar full), for the fade from it.
    fn boot_picture(w: usize, h: usize, pct: u16) -> Vec<u32> {
        let sc = pct as f32 / 100.0;
        let ground = phai_display::boot_ground(w, h);
        let mut look = phai_display::look_with(sc, ground.clone(), ground.clone());
        let mut c = Canvas::scaled(w, h, sc);
        c.copy_from(&ground);
        // in phai-splash's language (English on the installer's CD), so the fade from it is seamless;
        // the program's own language is set after
        let en = phai_splash_english();
        phai_display::boot::speak(en);
        shell::boot_screen(&mut c, &mut look, 1.0, 0.0, phai_init::splash_words_in("phai-display", en), "phai-display", &[]);
        c.px
    }

    /// phai-splash asked to go (`quit` through its pipe), waited for until it has let the screen
    /// go (its pid file gone), at most 2 s.
    fn quit_splash(pid: u32) {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).custom_flags(0o4000).open(phai_init::SPLASH_FIFO) {
            let _ = f.write_all(b"quit\n");
        }
        let t = Instant::now();
        while std::path::Path::new(phai_init::SPLASH_PID).exists() && std::path::Path::new(&format!("/proc/{pid}")).exists() && t.elapsed() < std::time::Duration::from_secs(2) {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // its file closed, the screen is free
        std::thread::sleep(std::time::Duration::from_millis(30));
        eprintln!("phai-display: the boot screen went in {} ms", t.elapsed().as_millis());
    }

    /// The machine going down (the owner, 2026-12-08: "ฉันไม่ชอบหน้าดำๆ"): phai-init has started the
    /// shutdown screen (`phai-splash --down`) and made `phai_init::SPLASH_DOWN` before it stops the
    /// services. Told to stop then, phai-display lets the screen go (DROP_MASTER) and keeps its card
    /// open until the splash shows (`SPLASH_SHOWN`, at most 2 s): closed first, the kernel would
    /// show its text console between the two. Any other SIGTERM ends it as before.
    mod going_down {
        use std::sync::atomic::{AtomicI32, Ordering};

        static CARD: AtomicI32 = AtomicI32::new(-1);
        /// phai_init::SPLASH_DOWN and SPLASH_SHOWN, NUL-terminated for access(2) in the handler.
        const DOWN: &[u8] = b"/run/phai-init/down\0";
        const SHOWN: &[u8] = b"/run/phai-init/splash.shown\0";
        /// The paths checked against phai-init's when this is built.
        const fn same(a: &[u8], b: &str) -> bool {
            let b = b.as_bytes();
            if a.len() != b.len() + 1 || a[b.len()] != 0 {
                return false;
            }
            let mut i = 0;
            while i < b.len() {
                if a[i] != b[i] {
                    return false;
                }
                i += 1;
            }
            true
        }
        const _: () = assert!(same(DOWN, phai_init::SPLASH_DOWN) && same(SHOWN, phai_init::SPLASH_SHOWN));
        /// DRM_IOCTL_DROP_MASTER: _IO('d', 0x1f).
        const DROP_MASTER: u64 = 0x641f;

        extern "C" {
            fn signal(sig: i32, handler: usize) -> usize;
            fn access(path: *const u8, mode: i32) -> i32;
            fn ioctl(fd: i32, req: u64, ...) -> i32;
            fn nanosleep(req: *const [i64; 2], rem: *mut [i64; 2]) -> i32;
            fn _exit(code: i32) -> !;
        }

        /// Only async-signal-safe calls (signal-safety(7)): access, ioctl, nanosleep, _exit.
        extern "C" fn on_term(_sig: i32) {
            let fd = CARD.load(Ordering::Relaxed);
            // SAFETY: NUL-terminated paths; a descriptor this program opened; a 20 ms wait.
            unsafe {
                if fd >= 0 && access(DOWN.as_ptr(), 0) == 0 {
                    ioctl(fd, DROP_MASTER);
                    let wait = [0i64, 20_000_000];
                    for _ in 0..100 {
                        if access(SHOWN.as_ptr(), 0) == 0 {
                            break;
                        }
                        nanosleep(&wait, std::ptr::null_mut());
                    }
                }
                _exit(0)
            }
        }

        pub fn arm(card: i32) {
            CARD.store(card, Ordering::Relaxed);
            // SAFETY: signal(2) with SIGTERM and a handler of the right type.
            unsafe { signal(15, on_term as extern "C" fn(i32) as usize) };
        }
    }

    /// The clock moved to the phone's time as the page `s` found it (setup_second.rs), and the machine's own clock with it; then the page's
    /// code, right by that time, is taken. Nobody is asked to press for it: the owner's new PC had "รหัสถูก แต่นาฬิกาเครื่องนี้คลาด", which read as
    /// a code refused (2026-12-31). The button is there when the clock could not be set.
    fn clock_right(s: &mut shell::Setup) {
        let Some(d) = s.second.drift else { return };
        s.note = match phai_ntp::clock::step(d as f64) {
            Ok(()) => {
                eprintln!("phai-display: the clock was moved by {d} s, by two codes of the phone");
                s.second.clock_right();
                // Phai Kernel writes it itself; Linux by hwclock, in the way phai-init read it: local time where Windows is on the disk
                let kept = "[ -e /dev/rtc0 ] || [ -e /dev/rtc ] || exit 0; if [ \"$(cat /run/phai-clock 2>/dev/null)\" = local ]; then hwclock -l -w; else hwclock -u -w; fi";
                match std::process::Command::new("sh").args(["-c", kept]).status() {
                    Ok(r) if r.success() => {}
                    r => eprintln!("phai-display: hwclock -w: {r:?}"),
                }
                // the code that showed it is right now: on to the next page with it
                phai_display::setup::go(s, Ctl::Next);
                return;
            }
            Err(e) => {
                eprintln!("phai-display: the clock: {e}");
                s.say("แก้นาฬิกาไม่สำเร็จ", "The clock could not be set").into()
            }
        };
    }

    /// Wrong codes of the second key before the password is asked again.
    const CODE_TRIES: u8 = 5;

    fn now_unix() -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }

    /// Phai's own windows whose layout stretches with the window (แผงควบคุม: a Studio form with
    /// anchors; จัดการเซิร์ฟเวอร์): maximized, they fill as every maximized window does.
    fn stretches(toplevel: u32) -> bool {
        matches!(toplevel, CONTROL_WIN | SERVER_WIN)
    }

    /// The name a window of Phai's own is remembered by; none for a question or the installer, which come in the middle.
    fn own_name(client: u64, toplevel: u32) -> Option<&'static str> {
        match toplevel {
            _ if client != ABOUT => None,
            CONTROL_WIN => Some("phai-display settings"),
            SERVER_WIN => Some("phai-display server-manager"),
            MACHINE_WIN => Some("phai-display about"),
            _ => None,
        }
    }

    pub fn run() {
        let args: Vec<String> = std::env::args().collect();
        // the person's side of the keys for what plays: no screen, no root
        if args.get(1).is_some_and(|a| a == phai_display::media_keys::SIDE) {
            if let Some(path) = phai_dbus::media::session() {
                phai_display::media_keys::side(std::io::stdin().lock(), &path);
            }
            return;
        }
        let mut card = String::new();
        let mut run = Vec::new();
        let mut seconds = 0u64;
        let mut i = 1;
        while i < args.len() {
            match args[i].as_str() {
                "--card" => card = args.get(i + 1).cloned().unwrap_or(card),
                "--run" => run.push(args.get(i + 1).cloned().unwrap_or_default()),
                "--seconds" => seconds = args.get(i + 1).and_then(|v| v.parse().ok()).unwrap_or(0),
                other => {
                    eprintln!("phai-display: unknown option {other}");
                    std::process::exit(2);
                }
            }
            i += 2;
        }
        // the screen: a real graphics driver's card, the firmware's (UEFI) only when no real one comes
        // in 3 s (phai_drm::card_order: with UEFI the real one is card1, not card0)
        if card.is_empty() {
            card = match phai_drm::card::find(Duration::from_secs(3)) {
                Some(c) => c,
                None => {
                    eprintln!("phai-display: no screen (no /dev/dri/card*)");
                    std::process::exit(1);
                }
            };
        }
        let t0 = Instant::now();
        // the boot screen (phai-splash) still showing: the look made for its screen first, while it
        // shows, then it is asked to go and the screen taken, so there is no black between
        let splash = std::fs::read_to_string(phai_init::SPLASH_PID).ok().and_then(|t| phai_init::parse_splash_pid(&t));
        let early = splash.map(|(_, w, h, pct)| (w, h, pct, phai_display::look_scaled(w, h, pct as f32 / 100.0), boot_picture(w, h, pct)));
        if let Some((pid, ..)) = splash {
            quit_splash(pid);
        }
        // the boot screen's last picture already in the buffer when the mode is set: no black
        let mut screen = match phai_drm::card::Screen::open_with(&card, early.as_ref().map(|e| &e.4[..])) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("phai-display: {card}: {e}");
                std::process::exit(1);
            }
        };
        let (w, h) = (screen.width, screen.height);
        eprintln!("phai-display: screen {w}x{h} ({}) on {card}", String::from_utf8_lossy(&screen.mode.name).trim_end_matches('\0'));
        // told to stop while the machine goes down: the screen given to the shutdown screen
        going_down::arm(screen.fd());
        // two buffers, each picture shown at the screen's refresh: never changed while the screen
        // reads it (no tearing; the owner, 2026-12-07: "หน้าจอมี buffer ไหม"); PHAI_ONE_BUFFER=1 for one
        if std::env::var_os("PHAI_ONE_BUFFER").is_none() {
            match screen.flip_on() {
                Ok(()) => eprintln!("phai-display: two buffers, flipped at the screen's refresh"),
                Err(e) => eprintln!("phai-display: one buffer ({e})"),
            }
        }
        // how large everything is drawn: as chosen in แผงควบคุม, else from the screen's own size
        // (desktop/docs/scaling.md; the owner: "font ต่างๆ ชัดเจนที่สุด")
        let chosen = Settings::parse(&std::fs::read_to_string(SETTINGS_FILE).unwrap_or_default()).scale;
        // the text size chosen (แผงควบคุม > หน้าตา), before anything is drawn
        shell::set_text_px(Settings::parse(&std::fs::read_to_string(SETTINGS_FILE).unwrap_or_default()).text_px);
        // the dock hiding for maximized windows and motion, as chosen, before any window is told its size
        {
            let conf = Settings::parse(&std::fs::read_to_string(SETTINGS_FILE).unwrap_or_default());
            shell::set_dock_hides(conf.dock_hide);
            shell::set_motion(conf.motion);
        }
        // the language people read (`language = en`): every form from Phai Studio in it (its .en.phs)
        phai_surface::words::set_language(if Settings::parse(&std::fs::read_to_string(SETTINGS_FILE).unwrap_or_default()).language == 1 { "en" } else { "" });
        let pct = shell::start_scale(shell::live_cd(), chosen, w as u32, h as u32, screen.size_mm().map(|m| m.0).unwrap_or(0));
        let sc = pct as f32 / 100.0;
        eprintln!("phai-display: drawn at {pct} %");
        // the machine's look (แผงควบคุม › ปรับแต่ง; /etc/phai/look) for the login page: the wallpaper
        // below is made in it; phai-splash's (Phai's own grove) taken only when it is the same
        phai_display::personalize::for_machine();
        let _ = phai_display::personalize::poll();
        let own_look = phai_display::personalize::look() == phai_surface::look::Look::default();
        let (look, from_splash) = match early {
            Some((ew, eh, ep, l, pic)) if (ew, eh, ep) == (w, h, pct) && own_look => (l, Some(pic)),
            _ => (phai_display::look_scaled(w, h, sc), None),
        };
        eprintln!("phai-display: wallpaper and fonts ready in {} ms", t0.elapsed().as_millis());
        let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/phai-display".into());
        let _ = std::fs::create_dir_all(&runtime);
        let _ = std::fs::set_permissions(&runtime, std::os::unix::fs::PermissionsExt::from_mode(0o700));
        let sock = format!("{runtime}/wayland-0");
        let _ = std::fs::remove_file(&sock);
        let listener = UnixListener::bind(&sock).expect("the Wayland socket");
        listener.set_nonblocking(true).expect("non-blocking");
        let km = phai_input::xkb::keymap(&phai_input::KEDMANEE);
        let kfd = phai_wayland::server::memory_file("phai-keymap", km.as_bytes()).expect("the keymap file");
        let mut d = Desk {
            film: FilmHub::for_screen(&screen),
            screen,
            canvas: Canvas::scaled(w, h, sc),
            look,
            clients: HashMap::new(),
            next_client: 1,
            x_sockets: None,
            x_run: None,
            x_starts: vec![],
            wins: vec![],
            focus: None,
            kb: Keyboard::default(),
            devices: vec![],
            ptr: (w as f64 / 2.0, h as f64 / 2.0),
            drawn_ptr: (w as i32 / 2, h as i32 / 2),
            drag: None,
            held: None,
            menu: None,
            toast: None,
            pointer_in: None,
            full: true,
            damage: Default::default(),
            inner: vec![],
            mixed: [false; 2],
            laid: HashMap::new(),
            last_click: (Instant::now() - Duration::from_secs(5), 0, 0),
            children: vec![],
            media_line: None,
            runtime,
            keymap: (kfd, km.len() as u32),
            machine: Default::default(),
            frames: 0,
            draw_ms: 0.0,
            alone: (0, 0.0),
            second: (Instant::now(), 0),
            busiest: 0,
            late_flips: 0,
            last_draw: Instant::now() - Duration::from_secs(1),
            last_told: Instant::now(),
            last_told_hidden: Instant::now(),
            pressed_at: None,
            pace: shell::Pace::default(),
            minute: 99,
            clock_second: 99,
            quit: false,
            setup: Setup::default(),
            selection: None,
            own_clip: "".into(),
            live: false,
            trying: false,
            settings: Settings::parse(&std::fs::read_to_string(SETTINGS_FILE).unwrap_or_default()),
            setup_run: None,
            person: None,
            shot_due: None,
            record: Film::default(),
            ghosts: vec![],
            own_size: None,
            extent: None,
            answered: None,
            dock_hide: phai_display::dock::AutoHide::default(),
            bar_hide: phai_display::dock::AutoHide::default(),
            dock_at: Instant::now(),
            backdrop: None,
            painters: Vec::new(),
            large_at: None,
            breeze: None,
            breeze_rx: None,
            breeze_off: false,
            last_draw_ms: 0.0,
            notice: None,
            update: None,
            update_shown: false,
            update_rx: None,
            update_clock: Default::default(),
            power_ask: None,
            goodbye: None,
            secure: None,
            focus_before_secure: None,
            power_ask_drawn: None,
            fade_in: from_splash.map(|p| (p, Instant::now())),
            ghost_damage: Default::default(),
            cursors: phai_display::cursor::all((32.0 * sc).round() as usize).into_iter().collect(),
            busy: None,
            drawn_cursor: String::new(),
            drawn_cursor_rect: Rect::default(),
            // the control panel's look: its form's sheet over Phai OS's own (Phai Studio)
            cp: phai_surface::Live { css: phai_display::control_panel_ui::sheet(), ..phai_surface::Live::default() },
            cp_view: Default::default(),
            ctx: None,
            hotplug: phai_drm::card::Hotplug::open().map_err(|e| eprintln!("phai-display: no hotplug messages: {e}")).ok(),
            springs: Default::default(),
            springs_at: Instant::now(),
            hover: Default::default(),
            tip: Default::default(),
            places: Default::default(),
            places_of: None,
            kept: HashMap::new(),
            launched_from: None,
            toast_seen: None,
            started_at: Instant::now(),
            sudo: Sudo::default(),
            sudo_then: Vec::new(),
            sudo_host: None,
            sudo_remove: None,
            removing: Default::default(),
            removing_rx: None,
            sudo_cp: None,
            asks: None,
            share: ShareHub::default(),
            sudo_asker: None,
            ask_jobs: Vec::new(),
            sudo_fails: 0,
            sudo_after: Instant::now(),
            asked: None,
            sign_rx: None,
            policy: phai_directory::Policy::default(),
            last_input: Instant::now(),
            power: phai_display::power::Engine::new(phai_display::power::Settings::default(), phai_display::power::Caps::default()),
            power_ready: false,
            power_battery: None,
            power_read: Instant::now(),
            power_tick_at: Instant::now(),
            external: false,
            twin: SecondHub::default(),
            span: None,
            power_clock: (Instant::now(), std::time::SystemTime::now()),
            backlight_dim: None,
            backlight_saver: None,
            suspend_rx: None,
            login: None,
            server: shell::ServerView::default(),
            server_rx: None,
            server_asked: Instant::now() - Duration::from_secs(60),
            perf_at: Instant::now(),
            perf_read: Instant::now(),
            perf_said: Instant::now(),
            perf_due: None,
            backup_rx: None,
            session_started: false,
            focus_before_lock: None,
            volume: None,
            volume_asked: Instant::now(),
            sound_keys: Default::default(),
            volume_rx: None,
            sound_next: None,
            wifi_seen: None,
            wifi_rx: None,
            address_rx: None,
            wifi_next: None,
            wifi_note: String::new(),
            wifi_doing: false,
            wifi_noted: Instant::now(),
            office_servers: vec![],
            office_rx: None,
            disk: Default::default(),
            disk_rx: None,
            door: Default::default(),
            door_who: None,
            from_afar: false,
            ssh: Default::default(),
            disk_asked: Instant::now(),
            printers: phai_print::printers::Printers::parse(&std::fs::read_to_string(phai_print::printers::FILE).unwrap_or_default()),
            printer_status: None,
            printer_jobs: vec![],
            print_note: String::new(),
            bt: None,
            bt_up: None,
            bt_adapters: vec![],
            bt_devices: vec![],
            bt_ask: None,
            bt_note: String::new(),
            bt_scanning: None,
            bt_since: None,
            print_ch: std::sync::mpsc::channel(),
            print_busy: Default::default(),
            print_asked: Instant::now(),
            office_note: String::new(),
            office_sure: false,
            wifi_asked: Instant::now(),
            battery: phai_sys::read_battery(),
            quick_open: false,
            bell: Default::default(),
            bell_full: Default::default(),
            bell_of: None,
            bell_backups: None,
            bell_look: Instant::now(),
            switcher: None,
            switcher_stays: false,
            snap_hint: None,
            early: HashMap::new(),
            snap_there: false,
            phai_menu: None,
            meta_alone: false,
            desktop_shown: Vec::new(),
            recent: vec![],
            quick_hw: (None, None, None),
            airplane_kept: None,
            airplane_asked: false,
            quick_drag: None,
            dock_held: None,
            down_since: Instant::now(),
            mouse: phai_display::mouse::Watch::asked(),
            cp_held: None,
            night: false,
            drives: vec![],
            drives_seen: vec![],
            sticks: vec![],
        };
        d.scan_devices();
        // the live CD of the Desktop opens its installer by itself
        // from a CD or a USB stick (phai_sys::medium: a stick is /media/sda, 2026-12-06)
        let live = shell::live_cd();
        d.live = live;
        shell::set_live(live);
        // what did not start at this boot, said on the desktop with a way to the details
        let failed: Vec<String> = std::fs::read_to_string(phai_init::FAILED).unwrap_or_default().lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
        if !live && !failed.is_empty() {
            eprintln!("phai-display: did not start at this boot: {failed:?}");
            d.notice = Some(failed);
        }
        // Phai Server's desktop (decision 42): its own programs and จัดการเซิร์ฟเวอร์
        shell::set_server(std::fs::read_to_string("/etc/phai-release").is_ok_and(|r| r.contains("VARIANT_ID=server")));
        d.person = person(live);
        windows_programs();
        match &d.person {
            Some(a) => {
                prepare_runtime(a, &d.runtime, &sock);
                d.asks = ask_socket(a, &d.runtime);
                eprintln!("phai-display: programs run as {} ({})", a.name, a.uid);
                // a person with a password logs in first (blueprint: "รีบูต login แล้ว..."); the live
                // CD's person has none
                let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
                // an office person always logs in: their remembered copy may be locked
                if !live && (account::shadow_hash(&shadow, &a.name).is_some() || account::is_office(a)) {
                    let mut people = login_people();
                    if !people.iter().any(|p| p.0 == a.name) {
                        people.insert(0, (a.name.clone(), a.full_name.clone()));
                    }
                    d.login = Some(login_page(people, &a.name));
                    eprintln!("phai-display: the login page");
                } else {
                    // signed in with no password on an installed machine: the sign-in sound; never on
                    // the CD, whose installer is no sign-in (the owner, 2026-12-13: "ยังไม่ได้ login เลยได้ยินเสียงแล้ว?")
                    let chime = if live { None } else { d.sign_in_sound() };
                    d.start_session(chime);
                    d.session_started = true;
                    // on the live CD the installer comes first
                    if shell::server() && !live {
                        d.open_server_manager();
                    }
                }
            }
            None => {
                eprintln!("phai-display: no person named in {}: programs run as root", account::DESKTOP_USER);
                if shell::server() && !live {
                    d.open_server_manager();
                }
            }
        }
        if d.settings.thai_layout == 1 {
            d.apply_layout(1);
        }
        // the dock's programs as pinned (after set_server: the edition's list is known)
        shell::set_pins(d.settings.dock.clone());
        // and the installed programs after its line, in the order they were left (2026-12-14)
        shell::set_kept(d.settings.installed.clone());
        // the size as the card lists it (QEMU's width is shown a multiple of 8: phai_drm::width_in_eights)
        d.settings.now = d.screen.listed;
        // the screen size chosen in ตั้งค่า (a VM's window, or a screen that shows more)
        if let Some((sw, sh)) = d.settings.screen.filter(|&s| s != d.screen.listed) {
            if let Err(e) = d.set_screen(sw, sh) {
                eprintln!("phai-display: the chosen screen {sw}x{sh}: {e}");
            }
        }
        // the refresh chosen (or 60 with the battery saver on): the screen opened at its highest
        d.apply_refresh();
        if live && std::fs::read_to_string("/etc/phai-release").is_ok_and(|r| r.contains("VARIANT_ID=desktop") || r.contains("VARIANT_ID=server")) {
            d.open_setup();
        }
        // programs asked for on the command line start after the login (launch waits on it)
        for p in run {
            d.launch(&p);
        }
        let started = Instant::now();
        let mut last_scan = Instant::now();
        let mut last_stats = Instant::now();
        while !d.quit {
            if seconds > 0 && started.elapsed().as_secs() >= seconds {
                break;
            }
            // what to wait on: the socket, every client, every device
            let mut fds = vec![PollFd { fd: listener.as_raw_fd(), events: 1, revents: 0 }];
            let ckeys: Vec<u64> = d.clients.keys().copied().collect();
            for k in &ckeys {
                fds.push(PollFd { fd: d.clients[k].fd(), events: 1, revents: 0 });
            }
            for dev in &d.devices {
                fds.push(PollFd { fd: dev.fd(), events: 1, revents: 0 });
            }
            // a frame for each of the screen's refreshes (90 on a 90 Hz screen), only when something
            // changed. Flipping: the next frame the moment the last flip is done (the kernel's event on
            // the card's file), so frames go with the refresh, never a refresh late. One buffer: by
            // the clock, counted from the last frame's start
            if let Some(a) = &d.asks {
                fds.push(PollFd { fd: a.as_raw_fd(), events: 1, revents: 0 });
            }
            for (fd, events) in d.share_fds() {
                fds.push(PollFd { fd, events, revents: 0 });
            }
            // XWayland: its sockets while it does not run (an X program knocking starts it), the
            // window manager's connection while it does
            let x_base = fds.len();
            let x_fds: Vec<RawFd> = match (&d.x_run, &d.x_sockets) {
                (Some(x), _) if x.wm.is_some() => vec![x.fd],
                (None, Some(s)) => phai_display::xwayland::knocked(s),
                _ => vec![],
            };
            for fd in &x_fds {
                fds.push(PollFd { fd: *fd, events: 1, revents: 0 });
            }
            let flips = d.screen.flipping();
            if flips || d.twin.on.is_some() {
                fds.push(PollFd { fd: d.screen.fd(), events: 1, revents: 0 });
            }
            let dark = d.screen.is_dark();
            let wants = !dark && (d.full || !d.damage.here.is_empty());
            let now = Instant::now();
            let wind = (d.breeze.is_some() || d.breeze_rx.is_some()).then(|| d.breeze.as_ref().map_or(Duration::from_millis(20), |b| b.due.saturating_duration_since(now)));
            // ประสิทธิภาพ's graphs: woken for their next frame, and for the reading itself
            let flow = d.perf_due.map(|(due, _)| due.saturating_duration_since(now).min(Duration::from_secs(1).saturating_sub(d.perf_at.elapsed())));
            let timeout = shell::rest_ms(&shell::Rest {
                dark,
                wants,
                goodbye: d.goodbye.as_ref().is_some_and(|g| g.then.is_some()),
                wind: wind.into_iter().chain(flow).chain(d.record_wait()).min(),
                flips,
                flip_pending: flips && d.screen.flip_pending(),
                by_clock: d.pace.by_clock(),
                interval: shell::frame_interval(d.screen.mode.vrefresh),
                since_draw: d.last_draw.elapsed(),
            });
            // a program waiting to draw its next frame while nothing on the screen changes
            let timeout = match d.frames_due_in() {
                Some(t) if !wants => timeout.min(t.as_micros().div_ceil(1000) as i32),
                _ => timeout,
            };
            let timeout = d.wide_timeout(timeout);
            let timeout = d.share_timeout(timeout);
            // SAFETY: `fds` is a live array of `fds.len()` pollfd records.
            unsafe { poll(fds.as_mut_ptr(), fds.len() as u64, timeout) };
            if fds[0].revents != 0 {
                while let Ok((s, _)) = listener.accept() {
                    let scr = d.wl_screen();
                    let id = d.next_client;
                    d.next_client += 1;
                    let mut c = Client::with(s, scr, Some(d.keymap));
                    d.opening(&mut c);
                    d.clients.insert(id, c);
                    eprintln!("phai-display: client {id} came");
                }
            }
            if fds.get(x_base..x_base + x_fds.len()).is_some_and(|f| f.iter().any(|p| p.revents != 0)) {
                if d.x_run.is_some() {
                    d.x_read();
                } else {
                    d.x_start();
                }
            }
            d.x_tick();
            for (n, k) in ckeys.iter().enumerate() {
                if fds[1 + n].revents == 0 {
                    continue;
                }
                let alive = d.clients.get_mut(k).map(|c| c.read()).unwrap_or(Ok(false));
                if !matches!(alive, Ok(true)) {
                    let err = d.clients.get(k).and_then(|c| c.error.clone());
                    eprintln!("phai-display: client {k} left{}", err.map(|e| format!(" ({e})")).unwrap_or_default());
                    let was = d.clients.remove(k).and_then(|mut c| c.program.take());
                    d.client_gone(*k);
                    d.gather(was);
                }
            }
            let base = 1 + ckeys.len();
            let mut gone = vec![];
            let mut read = Vec::with_capacity(d.devices.len());
            for n in 0..d.devices.len() {
                let there = fds.get(base + n).is_some_and(|f| f.revents != 0);
                read.push(if there { d.devices[n].timed() } else { Ok(vec![]) }.unwrap_or_else(|_| {
                    gone.push(n);
                    vec![]
                }));
            }
            // a press and the keys typed after it, in the order the person did them (phai_input::evdev::in_order)
            for (n, e) in evdev::in_order(read) {
                let Some(dev) = d.devices.get_mut(n) else { continue };
                let kind = dev.kind;
                if let evdev::Kind::Touchpad { .. } = kind {
                    // a touchpad: what its fingers mean (phai_input::touchpad)
                    let acts = dev.pad.event(e.kind, e.code, e.value, started.elapsed().as_millis() as u64);
                    if !acts.is_empty() {
                        d.pad(acts);
                    }
                } else {
                    d.input(kind, e);
                }
            }
            for n in gone.into_iter().rev() {
                eprintln!("phai-display: {} gone", d.devices[n].name);
                d.devices.remove(n);
            }
            d.owner_asks();
            d.share_tick();
            d.record_tick();
            d.door_tick();
            d.sync_windows();
            d.sound_answer();
            d.update_look();
            d.wifi_tick();
            d.office_tick();
            d.disk_tick();
            if d.ssh.tick(d.cp.english()) {
                d.cp_fill();
                d.full = true;
            }
            d.print_tick();
            d.bt_tick();
            d.bounce();
            d.tip_tick();
            d.animate();
            d.dock_tick();
            d.cursor_tick();
            d.hold_side();
            d.follow_screen();
            d.server_tick();
            d.tick();
            // flipping: a frame as soon as the last flip is done; one buffer: by the clock (half a
            // millisecond early is in time: poll's waits are whole milliseconds)
            let due = if d.screen.flipping() {
                let done = d.screen.wait_flip(0);
                if done {
                    d.late_flips = 0;
                } else if d.last_draw.elapsed() >= shell::frame_interval(d.screen.mode.vrefresh) * 4 {
                    // a flip four refreshes late (a VM's hidden window answers once a second, a slow
                    // driver): three in a row, one buffer from then on, so drawing never waits on it
                    d.late_flips += 1;
                    d.last_draw = Instant::now();
                    if d.late_flips >= 3 {
                        eprintln!("phai-display: the screen's flips came late three times; one buffer from now on");
                        d.screen.flip_off();
                        d.full = true;
                    }
                }
                // a virtual screen's flip is done at once: the clock keeps the refresh's time (shell::Pace)
                (done || !d.screen.flipping()) && (!d.pace.by_clock() || d.last_draw.elapsed() + Duration::from_micros(500) >= shell::frame_interval(d.screen.mode.vrefresh))
            } else {
                d.last_draw.elapsed() + std::time::Duration::from_micros(500) >= shell::frame_interval(d.screen.mode.vrefresh)
            };
            if (d.full || !d.damage.here.is_empty() || !d.ghost_damage.here.is_empty()) && due {
                d.render();
            }
            // nothing to draw: the programs waiting are answered all the same (a drawing answers them itself)
            // (a dark screen draws nothing, however much waits to be drawn)
            let drawing = !d.screen.is_dark() && (d.full || !d.damage.here.is_empty() || !d.ghost_damage.here.is_empty());
            if !drawing && d.frames_due_in().is_some_and(|t| t.is_zero()) {
                d.tell_frames();
            }
            d.second_tick();
            d.wide_frames();
            d.share_send();
            // frames a second: the busiest second of each ten
            if d.second.0.elapsed().as_secs() >= 1 {
                d.busiest = d.busiest.max(d.second.1);
                d.second = (Instant::now(), 0);
            }
            if last_scan.elapsed().as_secs() >= 2 {
                d.scan_devices();
                let jobs = &mut d.ask_jobs;
                let mut moved = None;
                d.children.retain_mut(|c| match c.try_wait() {
                    Ok(Some(st)) => {
                        // a request run as root has ended: the program that asked is told how
                        if let Some(i) = jobs.iter().position(|(pid, _)| *pid == c.id()) {
                            let (_, mut s) = jobs.swap_remove(i);
                            tell(&mut s, if st.success() { shell::ASK_DONE } else { shell::ASK_FAILED });
                        }
                        // only `gather` is given a pipe: files it brought to the documents
                        if let Some(o) = c.stdout.take() {
                            let mut said = Vec::new();
                            let _ = std::io::Read::read_to_end(&mut std::io::Read::take(o, 16 << 10), &mut said);
                            moved = phai_display::installed::moved(&String::from_utf8_lossy(&said)).or(moved.take());
                        }
                        false
                    }
                    _ => true,
                });
                // one whose program went away asks nothing more (kept no longer than its job)
                jobs.retain(|(pid, _)| d.children.iter().any(|c| c.id() == *pid));
                last_scan = Instant::now();
                // a file's name is not for the lock screen
                if let Some(t) = moved.filter(|_| d.login.is_none()) {
                    d.toast(t);
                }
                // the login page's Wi-Fi key: only where there is Wi-Fi (its card may come a moment after the start)
                if let Some(l) = d.login.as_mut() {
                    let here = !phai_wifi::wireless_ifaces().is_empty();
                    if l.wifi_here != here {
                        l.wifi_here = here;
                        if !here {
                            l.wifi = None;
                        }
                        d.full = true;
                    }
                }
                // drives plugged in or pulled out (not on the live CD: the installer needs its disks)
                if d.person.is_some() && !d.live {
                    d.scan_drives();
                }
                // the battery, every 2 s (a few small files under /sys)
                let b = phai_sys::read_battery();
                if b != d.battery {
                    d.battery = b;
                    d.full = true;
                }
                // the sound's volume, now and then (its session starts a few seconds after us)
                if d.person.is_some() && std::path::Path::new("/usr/bin/wpctl").exists() && d.volume_asked.elapsed().as_secs() >= if d.volume.is_none() && d.sound_keys.waiting(Instant::now()) { 1 } else { 10 } {
                    d.sound(Default::default());
                }
            }
            if last_stats.elapsed().as_secs() >= 10 && d.frames > 0 {
                let second = d.second_said();
                eprintln!("phai-display: {} frames, {:.1} ms each to draw ({} of a picture alone, {:.1} ms), at most {} a second (the screen {} Hz), {} clients, {} windows{second}", d.frames, d.draw_ms / d.frames as f64, d.alone.0, d.alone.1 / d.alone.0.max(1) as f64, d.busiest, d.screen.mode.vrefresh, d.clients.len(), d.wins.len());
                d.busiest = 0;
                last_stats = Instant::now();
            }
        }
        let _ = std::fs::remove_file(&sock);
        for c in d.children.iter_mut() {
            let _ = c.kill();
        }
        eprintln!("phai-display: done after {} frames", d.frames);
    }

    impl Desk {
        /// The screen's width in logical units (the shell's), not pixels.
        fn w(&self) -> i32 {
            self.canvas.logical().w
        }
        fn h(&self) -> i32 {
            self.canvas.logical().h
        }

        fn scan_devices(&mut self) {
            for p in evdev::list() {
                if self.devices.iter().any(|d| d.path == p) {
                    continue;
                }
                if let Ok(dev) = Device::open(&p) {
                    if dev.kind != Kind::Other {
                        eprintln!("phai-display: {} ({:?}) at {p}", dev.name, dev.kind);
                        if let (Some((x, y)), Kind::Absolute { x: rx, y: ry }) = (dev.at(), dev.kind) {
                            self.ptr = (on_axis(x, rx, self.w() as f64), on_axis(y, ry, self.h() as f64));
                        }
                        self.devices.push(dev);
                    }
                }
            }
        }

        /// The screen locked: windows hidden, nothing reaches them until the password.
        fn lock(&mut self) {
            self.lock_as(true);
        }

        /// Locked by itself when idle: an account with no password is left as it is, without words
        /// (nobody asked, and nobody is there to read them).
        fn lock_quietly(&mut self) {
            self.lock_as(false);
        }

        fn lock_as(&mut self, asked: bool) {
            if self.login.is_some() || self.live {
                return;
            }
            // the password typed again for the big things is asked again after the lock (confirm.rs)
            phai_display::confirm::forget();
            let Some(a) = &self.person else { return };
            let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
            if account::shadow_hash(&shadow, &a.name).is_none() && !account::is_office(a) {
                if asked {
                    self.toast("บัญชีนี้ไม่มีรหัสผ่าน จึงล็อกไม่ได้".into());
                }
                return;
            }
            // the one who locked it, and someone else typed by name (the owner, 2026-12-13: "น่าจะมี
            // login ที่ไม่ใช่ ผู้ใช้คนนี้ ด้วย ใส่ชื่อ และ password อื่น"): their programs end if they log in
            let office = std::fs::read_to_string(account::OFFICE_FILE).ok().and_then(|t| account::office_name(&t));
            let mut l = shell::Login::of(vec![(a.name.clone(), a.full_name.clone())], &a.name).with_other(office.as_deref());
            l.locked = true;
            l.curtain = true;
            self.login = Some(l);
            self.menu = None;
            // the program in front lets go of the keyboard
            let keep = self.focus;
            self.set_focus(None);
            self.focus_before_lock = keep;
            eprintln!("phai-display: locked");
            self.full = true;
        }

        /// ออกจากระบบ: every program of the person ends (asked, then made to after 3 s), and the
        /// login page comes back with everyone on it, so another person can log in.
        fn logout(&mut self) {
            if self.login.is_some() || self.live {
                return;
            }
            let Some(a) = self.person.clone() else { return };
            self.end_session(&a);
            self.policy = phai_directory::Policy::default();
            let mut people = login_people();
            if !people.iter().any(|p| p.0 == a.name) {
                people.insert(0, (a.name.clone(), a.full_name.clone()));
            }
            // what was found for this person goes with them
            (self.update, self.update_shown, self.update_rx) = (None, false, None);
            self.login = Some(login_page(people, &a.name));
            // the login page in the machine's look again
            phai_display::personalize::for_machine();
            eprintln!("phai-display: {} logged out", a.name);
            self.full = true;
        }

        /// The person `a`'s session ends: every program of theirs (asked, then made to after 3 s), the
        /// office's shares let go; for ออกจากระบบ, and for another person logging in on the lock screen.
        fn end_session(&mut self, a: &Account) {
            phai_display::confirm::forget();
            let mine = || -> Vec<i32> {
                std::fs::read_dir("/proc")
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|e| {
                        let pid = e.file_name().to_string_lossy().parse::<i32>().ok()?;
                        let st = std::fs::read_to_string(e.path().join("status")).ok()?;
                        let (_, u) = account::proc_status(&st)?;
                        // one that has ended and waits to be reaped (a zombie) is not running
                        let ended = st.lines().any(|l| l.starts_with("State:") && l.contains('Z'));
                        (u == a.uid && !ended).then_some(pid)
                    })
                    .collect()
            };
            for pid in mine() {
                // SAFETY: kill(2), SIGTERM, on a program of the person logging out
                unsafe { kill(pid, 15) };
            }
            let t0 = Instant::now();
            while !mine().is_empty() && t0.elapsed() < Duration::from_secs(3) {
                std::thread::sleep(Duration::from_millis(50));
            }
            for pid in mine() {
                // SAFETY: kill(2), SIGKILL, on what did not end when asked
                unsafe { kill(pid, 9) };
            }
            // the office's shares let go and the Server told (docs/link.md, ฉ2), after the
            // person's programs ended; in a thread: a Server that is away is not waited for here
            let login = a.name.clone();
            std::thread::spawn(move || {
                if let Err(e) = phai_ipc::call_with("office-sign-out", vec![("login".to_string(), phai_json::Value::from(login.as_str()))], Some(Duration::from_secs(20))) {
                    eprintln!("phai-display: office-sign-out of {login}: {e}");
                }
            });
            // the ones phai-display started are reaped by its loop, as always (their handles stay)
            self.session_started = false;
            self.menu = None;
            self.set_focus(None);
            self.focus_before_lock = None;
            eprintln!("phai-display: the session of {} ended", a.name);
        }

        /// Typing on the login page: Thai or English (Grave switches), Enter checks.
        fn login_key(&mut self, press: Option<Press>) {
            let (sw, sh) = (self.w(), self.h());
            let Some(l) = self.login.as_mut() else { return };
            // the curtain: any key lifts it, and is only that (a space pressed to wake the screen
            // is not the password's first letter), as Windows' lock screen
            if l.curtain {
                l.curtain = false;
                self.full = true;
                return;
            }
            if l.busy {
                return;
            }
            // the second key's pages open: they take every key
            if let Some(p) = l.phone.as_mut() {
                let r = phai_display::login::phone_place(sw, sh);
                let ctl = phai_display::setup::key(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, r, p, press, self.kb.shift, self.kb.ctrl);
                self.full = true;
                if let Some(c) = ctl {
                    self.phone_click(c);
                }
                return;
            }
            // the Wi-Fi card open: what is typed is its password, the arrows choose
            if let Some(c) = l.wifi.as_mut() {
                match press {
                    Some(Press::Char(k)) => c.type_char(k),
                    Some(Press::Key(phai_input::KEY_BACKSPACE)) => c.back(),
                    Some(Press::Key(k @ (phai_input::KEY_UP | phai_input::KEY_DOWN))) => c.step(k == phai_input::KEY_DOWN, sw, sh),
                    Some(Press::Key(phai_input::KEY_ENTER)) if c.can_join() => self.login_wifi_do(phai_display::login_wifi::Press::Join),
                    Some(Press::Key(phai_input::KEY_ESC)) => self.login_wifi_do(phai_display::login_wifi::Press::Close),
                    _ => {}
                }
                self.full = true;
                return;
            }
            match press {
                // Esc with the power menu open: the menu closes, and is only that
                Some(Press::Key(phai_input::KEY_ESC)) if l.power_menu.is_some() => {
                    l.power_menu = None;
                }
                // เปลี่ยนรหัสผ่าน: Escape puts it away, back to the desktop as it was
                Some(Press::Key(phai_input::KEY_ESC)) if l.changing => {
                    self.change_password_cancel();
                    return;
                }
                Some(Press::Char(c)) if !c.is_control() => {
                    l.type_char(c);
                }
                Some(Press::Key(phai_input::KEY_BACKSPACE)) => l.back(),
                Some(Press::Key(phai_input::KEY_ESC)) if l.step == shell::Step::Code => {
                    l.note.clear();
                    l.code_left();
                    self.asked = None;
                }
                // Esc: what was typed forgotten; with nothing typed, the curtain down again
                // someone typed by name: Escape goes back to typing the name
                Some(Press::Key(phai_input::KEY_ESC)) if l.other() && l.step == shell::Step::Password => {
                    let i = l.chosen;
                    l.choose(i);
                }
                Some(Press::Key(phai_input::KEY_ESC)) => {
                    if l.password.is_empty() && l.typed.is_empty() && l.step == shell::Step::Password {
                        l.curtain = true;
                        l.show = false;
                    }
                    l.password.clear();
                    l.typed.clear();
                }
                // ← → choose who logs in (the password has no caret to move)
                Some(Press::Key(k @ (phai_input::KEY_LEFT | phai_input::KEY_RIGHT))) if l.choosing() => {
                    let n = l.people.len();
                    let i = if k == phai_input::KEY_LEFT { (l.chosen + n - 1) % n } else { (l.chosen + 1) % n };
                    l.choose(i);
                }
                Some(Press::Key(phai_input::KEY_ENTER)) => self.login_try(),
                _ => {}
            }
            self.full = true;
        }

        fn login_try(&mut self) {
            use shell::Step;
            let Some(l) = self.login.as_mut() else { return };
            if l.busy {
                return;
            }
            match l.step {
                Step::Name => {
                    l.name_done();
                    self.full = true;
                    return;
                }
                // เปลี่ยนรหัสผ่าน of an account of this machine: written here, as phai-users writes it
                Step::New | Step::Again if l.changing && l.office.is_none() => {
                    if let Some(new) = l.new_done() {
                        let login = l.people.first().map(|p| p.0.clone()).unwrap_or_default();
                        l.old.clear();
                        if self.set_local_password(&login, &new) {
                            eprintln!("phai-display: {login} changed their password");
                            if let Some(a) = self.person.clone() {
                                self.login_done(a);
                            }
                            self.toast("เปลี่ยนรหัสผ่านแล้ว".into());
                        } else if let Some(l) = self.login.as_mut() {
                            l.step = shell::Step::Password;
                            l.note = "เปลี่ยนรหัสผ่านไม่ได้ ลองใหม่อีกครั้ง".into();
                        }
                    }
                    self.full = true;
                    return;
                }
                Step::New | Step::Again => {
                    if let Some(new) = l.new_done() {
                        let (login, old) = (l.typed.clone(), std::mem::take(&mut l.old));
                        l.busy = true;
                        l.note = format!("กำลังตั้งรหัสผ่านใหม่ที่เซิร์ฟเวอร์ {}…", l.office.clone().unwrap_or_default());
                        self.office_ask(login, vec![("old", old), ("new", new)], "office-password");
                    }
                    self.full = true;
                    return;
                }
                Step::Code => return self.login_code(),
                Step::Password => {}
            }
            // an office person (one typed, or one remembered here): the Server is asked, through
            // phaid, in a thread (it may take seconds; the screen never waits)
            let office_login = match l.people.get(l.chosen) {
                Some(p) if l.choosing() || l.people.len() == 1 => {
                    if p.0 == shell::OTHER {
                        // a name typed: this machine's account of that name first; the office's only
                        // when this machine joined one
                        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
                        let local = account::find(&passwd, "", &l.typed).is_some_and(|a| !account::is_office(&a));
                        (!local && l.office.is_some()).then(|| l.typed.clone())
                    } else {
                        let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
                        let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
                        account::find(&passwd, &group, &p.0).filter(account::is_office).map(|a| a.name)
                    }
                }
                _ => self.person.as_ref().filter(|a| account::is_office(a)).map(|a| a.name.clone()),
            };
            if let Some(login) = office_login.filter(|n| !n.is_empty()) {
                if Instant::now() < self.sudo_after {
                    l.note = "รอสักครู่ แล้วลองใหม่".into();
                    return;
                }
                let password = std::mem::take(&mut l.password);
                l.typed = login.clone();
                l.old = password.clone();
                l.busy = true;
                l.note = format!("กำลังตรวจรหัสผ่านกับเซิร์ฟเวอร์ {}…", l.office.clone().unwrap_or_default());
                self.office_ask(login, vec![("password", password)], "office-sign-in");
                self.full = true;
                return;
            }
            // the one chosen on the page; the person of the locked session on the lock screen
            let chosen = self.login.as_ref().filter(|l| l.choosing()).and_then(|l| l.chosen_name()).map(str::to_string);
            let other = self.login.as_ref().is_some_and(|l| l.other());
            // a name typed: a person's account (not the system's own, below 1000); one that is not
            // there is told as a wrong name or password, as a wrong password is (no one learns
            // which names exist)
            let a = match chosen {
                Some(name) => {
                    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
                    let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
                    account::find(&passwd, &group, &name).filter(|a| !other || a.uid >= 1000)
                }
                None if other => None,
                None => match self.person.clone() {
                    Some(a) => Some(a),
                    None => return,
                },
            };
            if Instant::now() < self.sudo_after {
                if let Some(l) = self.login.as_mut() {
                    l.note = "รอสักครู่ แล้วลองใหม่".into();
                }
                return;
            }
            let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
            let typed = self.login.as_mut().map(|l| std::mem::take(&mut l.password)).unwrap_or_default();
            let ok = a.as_ref().is_some_and(|a| account::shadow_hash(&shadow, &a.name).is_some_and(|h| phai_crypto::shacrypt::verify(typed.as_bytes(), h)));
            // เปลี่ยนรหัสผ่าน: the old one was right, now the new one
            if ok && self.login.as_ref().is_some_and(|l| l.changing) {
                self.sudo_fails = 0;
                if let Some(l) = self.login.as_mut() {
                    l.must_change(typed);
                }
                self.full = true;
                return;
            }
            let Some(a) = a.filter(|_| ok) else {
                self.sudo_fails += 1;
                self.sudo_after = Instant::now() + Duration::from_secs(u64::from(self.sudo_fails.min(30)));
                if let Some(l) = self.login.as_mut() {
                    l.note = if other { "ชื่อหรือรหัสผ่านไม่ถูกต้อง" } else { "รหัสผ่านไม่ถูกต้อง" }.into();
                }
                eprintln!("phai-display: a wrong password at the login ({} in a row)", self.sudo_fails);
                return;
            };
            self.login_done(a);
        }

        /// phaid asked `cmd` for `login` (office-sign-in, office-password), in a thread; the
        /// answer is taken by [`Self::login_tick`].
        fn office_ask(&mut self, login: String, args: Vec<(&'static str, String)>, cmd: &'static str) {
            let (tx, rx) = std::sync::mpsc::channel();
            self.sign_rx = Some(rx);
            std::thread::spawn(move || {
                let mut a = vec![("login".to_string(), phai_json::Value::from(login.as_str()))];
                a.extend(args.into_iter().map(|(k, v)| (k.to_string(), phai_json::Value::from(v.as_str()))));
                // the Server's address, then the network: at most about 30 s in all
                let r = phai_ipc::call_with(cmd, a, Some(Duration::from_secs(40)));
                let _ = tx.send((cmd, login, r.map_err(|e| e.to_string())));
            });
        }

        /// The Server's answer to the login page.
        fn login_tick(&mut self) {
            let Some(rx) = &self.sign_rx else { return };
            let (cmd, login, r) = match rx.try_recv() {
                Ok(x) => x,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.sign_rx = None;
                    return;
                }
            };
            self.sign_rx = None;
            self.full = true;
            let Some(l) = self.login.as_mut() else { return };
            l.busy = false;
            let v = match r {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("phai-display: {cmd}: {e}");
                    l.old.clear();
                    l.note = "ตรวจกับเซิร์ฟเวอร์ไม่ได้ เพราะตัวดูแลระบบของเครื่องไม่ตอบ ลองใหม่อีกครั้ง".into();
                    return;
                }
            };
            let ok = v.get("ok").and_then(|x| x.as_bool()) == Some(true);
            if !ok {
                let why = v.get("why").and_then(|x| x.as_str()).unwrap_or("");
                l.note = v.get("thai").and_then(|x| x.as_str()).unwrap_or("เข้าใช้ไม่ได้").to_string();
                l.old.clear();
                if cmd == "office-password" {
                    // the old one no longer works, or the Server is away: start again from the password
                    l.step = shell::Step::Password;
                }
                if why == "wrong" {
                    self.sudo_fails += 1;
                    self.sudo_after = Instant::now() + Duration::from_secs(u64::from(self.sudo_fails.min(30)));
                }
                eprintln!("phai-display: {cmd} of {login}: {why}");
                return;
            }
            let changed = l.changing && cmd == "office-password";
            if cmd == "office-sign-in" && (l.changing || v.get("must_change").and_then(|x| x.as_bool()) == Some(true)) {
                let old = std::mem::take(&mut l.old);
                l.must_change(old);
                return;
            }
            l.old.clear();
            // the office's policy, from the Server or as kept for when it is away; one this
            // Desktop cannot read is none (phaid read it already)
            let policy = v.get("policy").and_then(|p| phai_directory::Policy::from_value(p, false).ok()).unwrap_or_default();
            let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
            let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
            match account::find(&passwd, &group, &login) {
                Some(a) => {
                    if !policy.is_empty() {
                        eprintln!("phai-display: the office's policy for {login}: {}", policy.describe());
                    }
                    self.policy = policy;
                    self.last_input = Instant::now();
                    if v.get("online").and_then(|x| x.as_bool()) == Some(false) {
                        eprintln!("phai-display: {login} signed in from the remembered copy (the Server is away)");
                    }
                    self.login_done(a);
                    if changed {
                        self.toast("เปลี่ยนรหัสผ่านแล้ว".into());
                    }
                }
                None => l.note = "เครื่องนี้หาบัญชีที่เซิร์ฟเวอร์ตอบมาไม่พบ".into(),
            }
        }

        /// The password was right: the person's session. On a server whose /etc/phai/login.conf says `code = on` the phone's code comes first. An admin who
        /// has none (installed from a phone or with no one watching, or before 2026-12-31) sets it up here, and only then gets in.
        fn login_done(&mut self, a: Account) {
            let changing = self.login.as_ref().is_some_and(|l| l.changing);
            if shell::server() && !self.live && !changing {
                let has = phai_second::Place::here().has(&a.name);
                if has && !account::login_asks_code(&std::fs::read_to_string("/etc/phai/login.conf").unwrap_or_default()) {
                    self.login_in(a);
                    return;
                }
                if has {
                    if let Some(l) = self.login.as_mut() {
                        eprintln!("phai-display: the password of {} was right; their second key is asked", a.name);
                        l.must_code();
                        // digits and English letters come next: a password in Thai left the keyboard in Thai
                        self.kb.group = 0;
                        self.asked = Some((a, 0));
                        self.full = true;
                        return;
                    }
                }
                let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
                if account::is_owner(&group, &a.name) {
                    if let Some(l) = self.login.as_mut() {
                        let machine = std::fs::read_to_string("/etc/hostname").unwrap_or_default();
                        let p = phai_display::setup::alone(&a.name, machine.trim(), u8::from(phai_surface::words::language() == "en"));
                        l.password.clear();
                        if p.page != 11 {
                            eprintln!("phai-display: the second key of {} could not be made: {}", a.name, p.note);
                            l.note = p.note;
                            return;
                        }
                        eprintln!("phai-display: {} has no second key yet: it is set up before they get in", a.name);
                        l.phone = Some(Box::new(p));
                        self.kb.group = 0;
                        self.asked = Some((a, 0));
                        self.full = true;
                        return;
                    }
                }
            }
            self.login_in(a);
        }

        /// What was pressed on the second key's pages of the login page: the pages go on, and after the last what was set up is
        /// kept and the person let in; back from the first, the password again.
        fn phone_click(&mut self, ctl: Ctl) {
            self.full = true;
            let Some(p) = self.login.as_mut().and_then(|l| l.phone.as_mut()) else { return };
            match ctl {
                Ctl::Next if p.page == 11 && p.second.drift.is_some() => clock_right(p),
                Ctl::Next | Ctl::Back => {
                    phai_display::setup::go(p, ctl);
                    if p.page == 11 {
                        clock_right(p);
                    }
                }
                _ => return,
            }
            let page = p.page;
            if matches!(page, 11 | 12) {
                return;
            }
            let p = self.login.as_mut().and_then(|l| l.phone.take());
            let (Some(p), Some((a, _))) = (p, self.asked.take()) else { return };
            if page != 0 || !p.second.done() {
                return;
            }
            let mut salt = [0u8; 16];
            let kept = phai_sys::random::fill(&mut salt).map_err(|e| e.to_string()).and_then(|_| {
                let here = phai_second::Place::here();
                let spares = phai_second::spare::Spares::of(&p.second.codes, salt).ok_or("no memory for the recovery codes")?;
                here.keep_spares(&a.name, Some(&spares))?;
                here.keep_phone(&a.name, Some((&p.second.secret, p.second.used.unwrap_or(0))))
            });
            match kept {
                Ok(()) => {
                    eprintln!("phai-display: the second key of {} is set up", a.name);
                    self.login_in(a);
                }
                Err(e) => {
                    eprintln!("phai-display: the second key of {} could not be kept: {e}", a.name);
                    if let Some(l) = self.login.as_mut() {
                        l.note = p.say("บันทึกไม่สำเร็จ ดูรายละเอียดได้ใน /var/log", "It could not be saved: see /var/log").into();
                    }
                }
            }
        }

        /// The code typed after the password: right, the person is let in; five wrong, the password again.
        fn login_code(&mut self) {
            self.full = true;
            let en = phai_surface::words::language() == "en";
            let wait = Instant::now() < self.sudo_after;
            let Some(l) = self.login.as_mut() else { return };
            let Some((a, wrong)) = self.asked.clone() else { return l.code_left() };
            if l.code.trim().is_empty() {
                return;
            }
            if wait {
                l.note = if en { "Wait a moment, then try again" } else { "รอสักครู่ แล้วลองใหม่" }.into();
                return;
            }
            let typed = std::mem::take(&mut l.code);
            match phai_second::Place::here().check(&a.name, &typed, now_unix().max(0) as u64) {
                Ok(phai_second::Was::Phone) => {
                    self.asked = None;
                    self.login_in(a);
                }
                Ok(phai_second::Was::Spare(left)) => {
                    eprintln!("phai-display: {} signed in with a recovery code ({left} left)", a.name);
                    self.asked = None;
                    self.login_in(a);
                    self.toast(if en { format!("{left} recovery codes left. Set up a new phone on the admin page") } else { format!("เหลือรหัสกู้คืน {left} ชุด ตั้งมือถือใหม่ได้ที่หน้าแอดมิน") });
                }
                Ok(phai_second::Was::Wait(s)) => l.note = if en { format!("Too many wrong. Wait {s} seconds, or use a recovery code") } else { phai_second::wait_words(s) },
                Ok(phai_second::Was::Wrong) => {
                    self.sudo_fails += 1;
                    self.sudo_after = Instant::now() + Duration::from_secs(u64::from(self.sudo_fails.min(30)));
                    eprintln!("phai-display: a wrong code of {} at the login ({} in a row)", a.name, wrong + 1);
                    l.note = if en { "Not right, or used already. Wait for the next number" } else { "รหัสไม่ตรง หรือใช้ไปแล้ว รอเลขใหม่แล้วลองอีกครั้ง" }.into();
                    if wrong + 1 >= CODE_TRIES {
                        l.code_left();
                        self.asked = None;
                    } else {
                        self.asked = Some((a, wrong + 1));
                    }
                }
                Err(e) => {
                    eprintln!("phai-display: the second key of {} could not be kept: {e}", a.name);
                    l.note = if en { "The code could not be saved, so nobody is let in" } else { "บันทึกรหัสที่ใช้แล้วไม่ได้ จึงยังไม่ให้เข้า" }.into();
                }
            }
        }

        /// Everything asked was right: the person's session.
        fn login_in(&mut self, a: Account) {
            self.sudo_fails = 0;
            // another person than the one who locked the screen: the locked one's programs end
            // first (the card said so), as ออกจากระบบ ends them
            if let Some(old) = self.person.clone().filter(|p| p.uid != a.uid && self.session_started) {
                self.end_session(&old);
            }
            // a local account works under no office policy (an office person's was set above)
            if !(phai_directory::FIRST_ID..=phai_directory::LAST_ID).contains(&a.uid) {
                self.policy = phai_directory::Policy::default();
            }
            self.login = None;
            self.calm();
            // another person than the last: their runtime folder and the screen's socket are
            // theirs now, and they are the one the next start offers first
            if self.person.as_ref().map(|p| p.uid) != Some(a.uid) {
                let sock = format!("{}/wayland-0", self.runtime);
                prepare_runtime(&a, &self.runtime, &sock);
                self.asks = ask_socket(&a, &self.runtime);
                let _ = std::fs::write(account::DESKTOP_USER, format!("{}\n", a.name));
                eprintln!("phai-display: programs run as {} ({})", a.name, a.uid);
                self.person = Some(a);
                self.media_line = None;
            }
            self.bell_person();
            self.bell.open = false;
            // their look (logged out, the machine's showed)
            phai_display::personalize::for_person();
            eprintln!("phai-display: logged in");
            if !self.session_started {
                self.session_started = true;
                // the sign-in sound with the press itself (the owner, 2026-12-28: "อยากได้ยินพร้อมกับกดปุ่ม login"), straight to the
                // card; the session's PipeWire waits until it ends
                let chime = self.sign_in_sound();
                self.start_session(chime);
                // as Windows Server opens Server Manager at login
                if shell::server() {
                    self.open_server_manager();
                }
            }
            // no sound at unlock or lock: only at sign-in (the owner, 2026-12-13: "เอาแค่ login เข้า ไม่แสดงพร่ำเพรื่อ")
            let back = self.focus_before_lock.take();
            if let Some(k) = back.filter(|k| self.index(*k).is_some()) {
                self.set_focus(Some(k));
            } else {
                let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
                self.set_focus(top);
            }
            self.full = true;
        }

        /// จัดการเซิร์ฟเวอร์'s window, and a fresh reading of the machine.
        fn open_server_manager(&mut self) {
            if !self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, SERVER_WIN)) {
                // it opens on ประสิทธิภาพ (the owner, 2026-12-31: "เปิด server manger ขึ้นมาเอาประสิทธิภาพแสดงก่อน")
                self.server.page = phai_display::server_manager::FIRST_PAGE;
                self.server.note.clear();
                self.server.confirm = None;
                let (x, y) = (((self.w() - shell::SERVER_W) / 2).max(8), ((self.h() - shell::SERVER_H + menubar_h()) / 2).max(menubar_h() + title_h() + 8));
                self.wins.push(Win { client: ABOUT, toplevel: SERVER_WIN, surface: 0, x, y, minimized: false, saved: None, full: false, full_max: false, placed: true, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
                self.own_place(self.wins.len() - 1);
            }
            self.server_asked = Instant::now() - Duration::from_secs(60);
            self.server_tick();
            self.set_focus(Some((ABOUT, SERVER_WIN)));
            self.full = true;
        }

        /// While จัดการเซิร์ฟเวอร์ is open: the machine read again every 5 s, in a thread (phaid or a
        /// command that hangs never stops the screen), and the answers taken when they come.
        fn server_tick(&mut self) {
            self.remove_tick();
            if let Some(rx) = &self.server_rx {
                if let Ok(d) = rx.try_recv() {
                    self.server.data = d;
                    self.server.read = true;
                    self.server.bios = phai_install::efi::setup_offered();
                    self.server_rx = None;
                    self.full = true;
                }
            }
            if let Some(rx) = &self.backup_rx {
                if let Ok(note) = rx.try_recv() {
                    // ตั้งค่าไผ่'s หน้าแรก asked for the new name: it says how it went too
                    if self.cp_view.machine_note.starts_with("กำลังเปลี่ยนชื่อ") {
                        self.cp_view.machine_note = note.clone();
                        self.cp_fill();
                    }
                    self.server.note = note;
                    self.backup_rx = None;
                    self.server_asked = Instant::now() - Duration::from_secs(60);
                    self.full = true;
                }
            }
            let open = self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, SERVER_WIN));
            // ประสิทธิภาพ: a reading a second while the window is open (a few small files in /proc)
            if open && self.perf_at.elapsed() >= Duration::from_secs(1) {
                // by the clock's own seconds, so the graphs' flow does not wait for a late reading; the rates by the
                // time there really was between two
                let (secs, late) = (self.perf_read.elapsed().as_secs_f64(), self.perf_at.elapsed() - Duration::from_secs(1));
                self.perf_read = Instant::now();
                self.perf_at = self.perf_read - if late < Duration::from_millis(500) { late } else { Duration::ZERO };
                self.server.reading(phai_display::server::read_raw(), secs);
                // the cards' words; the graphs flow on their own (perf_flow)
                match self.perf_seen() {
                    Some(r) => {
                        self.damage = self.damage.union(&r);
                        // the graphs moved on in the same drawing
                        if let Some(d) = &mut self.perf_due {
                            d.0 = Instant::now();
                        }
                    }
                    None => self.perf_due = None,
                }
            }
            self.perf_flow();
            if open && self.server_rx.is_none() && self.server_asked.elapsed() >= Duration::from_secs(5) {
                self.server_asked = Instant::now();
                let (tx, rx) = std::sync::mpsc::channel();
                self.server_rx = Some(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(phai_display::server::gather());
                });
            }
        }

        /// ประสิทธิภาพ's place on the screen while it is seen: its window there, not minimized nor wholly behind
        /// others, nobody asked for the password, the screen on.
        fn perf_seen(&self) -> Option<Rect> {
            if self.server.page != 1 || !self.server.read || self.login.is_some() || self.screen.is_dark() || self.unseen(false).contains(&(ABOUT, SERVER_WIN)) {
                return None;
            }
            let w = self.wins.iter().find(|w| (w.client, w.toplevel) == (ABOUT, SERVER_WIN) && !w.minimized)?;
            self.content(w).map(|(r, _)| r)
        }

        /// ประสิทธิภาพ's graphs moved on between two readings, only they drawn again; with motion off they move as a
        /// reading comes.
        fn perf_flow(&mut self) {
            let Some(r) = self.perf_seen() else {
                self.perf_due = None;
                return;
            };
            let now = Instant::now();
            if self.perf_due.is_some_and(|(due, _)| now < due) {
                return;
            }
            let passed = self.perf_due.map_or(0.0, |(_, last)| now.saturating_duration_since(last).as_secs_f32());
            let graphs = phai_display::server_manager::graphs(shell::to_surface(r));
            let wide = graphs.iter().map(|g| g.w).max().unwrap_or(0) as f32 * self.canvas.scale;
            // another program's window wholly over it: as a reading comes, no more (what shows through glass is kept true)
            let under = self.wins.iter().rev().take_while(|w| (w.client, w.toplevel) != (ABOUT, SERVER_WIN)).any(|w| w.client != ABOUT && !w.minimized && self.content(w).is_some_and(|(o, _)| o.intersect(&r) == r));
            if shell::motion() && !under {
                self.server.flow(self.perf_at.elapsed().as_secs_f32(), passed);
                self.perf_due = Some((now + phai_display::server_manager::flow_every(wide), now));
            } else {
                self.server.flow(1.0, 1.0);
                self.perf_due = Some((now + Duration::from_secs(1), now));
            }
            for g in graphs {
                self.damage = self.damage.union(&Rect::new(g.x, g.y, g.w, g.h));
            }
            if self.perf_said.elapsed() >= phai_display::server_manager::FIGURES_EVERY {
                self.perf_said = now;
                for g in phai_display::server_manager::figures(shell::to_surface(r)) {
                    self.damage = self.damage.union(&Rect::new(g.x, g.y, g.w, g.h));
                }
            }
        }

        /// A question to phaid for จัดการเซิร์ฟเวอร์ on a thread (one at a time, as a backup is): `doing`
        /// shown meanwhile, `said` makes the words of its answer; the page read again after.
        fn server_job(&mut self, doing: &str, cmd: &'static str, args: Vec<(String, phai_json::Value)>, said: impl FnOnce(&phai_json::Value) -> String + Send + 'static) {
            if self.backup_rx.is_some() {
                self.server.note = "กำลังทำอยู่ รอสักครู่".into();
                return;
            }
            self.server.note = doing.into();
            let (tx, rx) = std::sync::mpsc::channel();
            self.backup_rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(match phai_ipc::call_with(cmd, args, Some(Duration::from_secs(20))) {
                    Ok(v) => said(&v),
                    Err(e) => format!("ทำไม่สำเร็จ: {}", phai_sys::words::said(&e.to_string())),
                });
            });
        }

        fn server_click(&mut self, k: shell::SrvCtl) {
            use shell::SrvCtl;
            match k {
                SrvCtl::Page(i) => {
                    self.server.page = i;
                    self.server.note.clear();
                    self.server.confirm = None;
                }
                SrvCtl::PinNew => self.server_job("กำลังสร้าง PIN…", "office-pin", vec![("new".into(), phai_json::Value::from(true))], |_| "PIN ใหม่พร้อมแล้ว บอก PIN นี้กับคนที่เครื่องที่จะเข้าร่วม".into()),
                SrvCtl::PinCancel => self.server_job("กำลังปิดรับเครื่องใหม่…", "office-pin", vec![("cancel".into(), phai_json::Value::from(true))], |_| "ปิดรับเครื่องใหม่แล้ว PIN เดิมใช้ไม่ได้อีก".into()),
                SrvCtl::Remove(i) => {
                    let Some(name) = self.server.data.office.as_ref().and_then(|o| o.machines.get(i)).map(|m| m.0.clone()) else { return };
                    if self.server.confirm.as_deref() != Some(name.as_str()) {
                        // pressed once: asked again, the button now says so
                        self.server.note = format!("กดปุ่มลบที่ {name} อีกครั้ง เพื่อเอาออกจากออฟฟิศ เครื่องนั้นต้องเข้าร่วมใหม่ด้วย PIN");
                        self.server.confirm = Some(name);
                    } else {
                        self.server.confirm = None;
                        let said = name.clone();
                        self.server_job(&format!("กำลังเอา {name} ออก…"), "office-remove", vec![("name".into(), phai_json::Value::from(name.as_str()))], move |v| {
                            if v.get("removed").and_then(|x| x.as_bool()) == Some(true) { format!("เอา {said} ออกจากออฟฟิศแล้ว") } else { format!("{said} ไม่ได้อยู่ในออฟฟิศแล้ว") }
                        });
                    }
                }
                SrvCtl::Role(i) => {
                    let (role, name) = (shell::SERVER_ROLES[i].0, shell::SERVER_ROLE_NAMES[i]);
                    match self.server.data.roles.get(i).copied().flatten() {
                        // phaid cannot turn it on yet
                        None => self.server.note = format!("{role}: กำลังทำ จะเปิดใช้ได้ในรุ่นถัดไป"),
                        Some(false) => {
                            self.server.confirm = None;
                            let doing = if shell::role_is_programs(name) { "กำลังเริ่มติดตั้ง…".to_string() } else { format!("กำลังเปิด {role}…") };
                            self.server_job(&doing, "service-on", vec![("name".into(), phai_json::Value::from(name))], move |_| shell::role_on_words(name, role));
                        }
                        // on: pressed once asks again (people may have files open), twice turns it off
                        Some(true) if self.server.confirm.as_deref() != Some(name) => {
                            self.server.note = shell::role_off_ask(name, role);
                            self.server.confirm = Some(name.to_string());
                        }
                        Some(true) => {
                            self.server.confirm = None;
                            self.server_job(&format!("กำลังปิด {role}…"), "service-off", vec![("name".into(), phai_json::Value::from(name))], move |_| if shell::role_is_programs(name) { "กำลังถอนโปรแกรม รอสักครู่".into() } else { format!("ปิด {role} แล้ว") });
                        }
                    }
                }
                SrvCtl::BackupNow => {
                    if self.backup_rx.is_none() {
                        self.server.note = "กำลังสำรองข้อมูล…".into();
                        let (tx, rx) = std::sync::mpsc::channel();
                        self.backup_rx = Some(rx);
                        std::thread::spawn(move || {
                            let r = phai_ipc::call_with("backup", vec![], Some(Duration::from_secs(600)));
                            let _ = tx.send(match r {
                                Ok(v) => format!("สำรองเสร็จแล้ว: {}", v.get("file").and_then(|f| f.as_str()).unwrap_or("")),
                                Err(e) => format!("สำรองไม่สำเร็จ: {}", phai_sys::words::said(&e.to_string())),
                            });
                        });
                    }
                }
                SrvCtl::Restart => self.ask_owner("การเริ่มเครื่องใหม่", "reboot"),
                SrvCtl::Shutdown => self.ask_owner("การปิดเครื่อง", "poweroff"),
                SrvCtl::Bios => self.ask_owner("การเริ่มใหม่เข้า BIOS", REBOOT_TO_BIOS),
                SrvCtl::Open(cmd) => self.launch(cmd),
                SrvCtl::Rename => match phai_display::server_manager::rename_asked(&self.server) {
                    Err(why) => self.server.note = why,
                    Ok(name) => {
                        self.server.name_focus = false;
                        self.server.note = format!("ใส่รหัสผ่านเพื่อเปลี่ยนชื่อเครื่องเป็น {name}");
                        self.rename_asked(name);
                    }
                },
            }
            self.full = true;
        }

        /// The machine renamed (จัดการเซิร์ฟเวอร์'s ชื่อเครื่องและเวลา, ตั้งค่าไผ่'s หน้าแรก): a setting, everyday work, so
        /// an owner signed in is not asked again (docs/security.md 4 ข้อ 10); someone else is asked an owner's
        /// password; the live CD has none (nobody has one there): straight to phaid.
        fn rename_asked(&mut self, name: String) {
            let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
            match self.person.clone().filter(|_| !self.live) {
                None => self.rename_now(name),
                Some(a) if account::is_owner(&group, &a.name) => self.rename_now(name),
                Some(a) => {
                    self.refuse_asker();
                    self.sudo = Sudo { who: a.full_name.clone(), what: format!("เปลี่ยนชื่อเครื่องเป็น {name}"), act: true, only: true, ..Sudo::default() };
                    self.sudo_then = Vec::new();
                    self.sudo_host = Some(name);
                    if !self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, SUDO_WIN)) {
                        let (x, y) = ((self.w() - SUDO_W) / 2, (self.h() - SUDO_H + menubar_h()) / 2);
                        self.wins.push(Win { client: ABOUT, toplevel: SUDO_WIN, surface: 0, x, y, minimized: false, saved: None, full: false, full_max: false, placed: true, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
                    }
                    self.set_focus(Some((ABOUT, SUDO_WIN)));
                }
            }
            self.full = true;
        }

        /// phaid renames the machine (set-hostname), the page saying what it is doing; phaid
        /// starts again after its answer, so the page is read again a few seconds later.
        fn rename_now(&mut self, name: String) {
            self.cp_view.machine_note = format!("กำลังเปลี่ยนชื่อเครื่องเป็น {name}…");
            self.server_job(&format!("กำลังเปลี่ยนชื่อเครื่องเป็น {name} (ถามในวงแลนก่อนว่ามีเครื่องอื่นใช้ชื่อนี้ไหม)…"), "set-hostname", vec![("name".into(), phai_json::Value::from(name.as_str()))], |v| phai_display::server_manager::renamed_words(v));
            if self.server.note.starts_with("กำลังเปลี่ยนชื่อ") {
                self.server.name_edit = Default::default();
            }
            self.full = true;
        }

        /// จับภาพจอ: the screen as it is, a PNG in the person's รูปภาพ folder (theirs, not root's),
        /// a toast to say where.
        fn screenshot(&mut self) {
            self.picture_of(self.whole_of(self.beyond(self.ptr.0 as i32)));
        }

        /// The same of the part `r` of it (a window), at the screen's own pixels.
        fn picture_of(&mut self, r: Rect) {
            // the screen it is on
            let (c, r) = self.canvas_of(r);
            let (rgba, w, h) = phai_display::about::cut(&c.px, c.w, c.h, r, c.scale);
            let png = phai_image::png::encode(&phai_icon::draw::Image { width: w, height: h, rgba });
            let home = std::path::PathBuf::from(self.person.as_ref().map_or("/root", |a| a.home.as_str()));
            let pictures = phai_sys::home::folder(&home, "XDG_PICTURES_DIR");
            let dir = if self.person.is_some() && pictures.is_dir() { pictures } else { home };
            let name = shell::shot_name(now_unix());
            let path = dir.join(&name);
            match self.keep_for_person(&path, &png) {
                Ok(()) => self.toast(format!("บันทึกภาพหน้าจอแล้ว: {name}")),
                Err(e) => self.toast(format!("บันทึกภาพหน้าจอไม่ได้: {}", phai_sys::words::said(&e.to_string()))),
            }
        }

        fn launch(&mut self, cmd: &str) {
            // installing from the CD: nothing opens but the installer (the owner, 2026-12-21: "คือจะทำอะไรไม่ได้เลย");
            // ลองใช้ก่อน turns this off before the desktop's programs are offered
            if self.bare() {
                eprintln!("phai-display: {cmd}: not while installing");
                return;
            }
            // the office's policy: a program it denies is not opened (the desktop's own actions are not programs)
            let installed = phai_display::installed::find(cmd);
            let file = installed.as_ref().map_or(cmd, |p| p.file());
            if (self.policy.denies(cmd) || self.policy.denies(file)) && !matches!(cmd, "programs" | "services" | "lock" | "logout" | "screenshot" | "record" | "about") {
                eprintln!("phai-display: {cmd}: denied by the office's policy");
                self.toast("ออฟฟิศไม่ได้เปิดให้ใช้โปรแกรมนี้ ติดต่อผู้ดูแลออฟฟิศ".into());
                return;
            }
            // รายการล่าสุด: programs, newest first, each once (not the desktop's own actions)
            if !matches!(cmd, "programs" | "services" | "lock" | "logout" | "screenshot" | "record" | "setup" | "admin-terminal") {
                self.recent.retain(|c| c != cmd);
                self.recent.insert(0, cmd.to_string());
                self.recent.truncate(8);
            }
            if cmd == "screenshot" {
                // after the menu has gone from the screen
                self.shot_due = Some(Instant::now() + Duration::from_millis(400));
                return;
            }
            if cmd == "record" {
                if self.record.on.is_some() {
                    self.record_toggle();
                } else {
                    self.record.due = Some(Instant::now() + Duration::from_millis(600));
                }
                return;
            }
            if cmd == "server-manager" {
                self.open_server_manager();
                return;
            }
            if cmd == "lock" {
                self.lock();
                return;
            }
            // ไผ่ in the dock: the program panel, as the bamboo mark on the menu bar opens it
            if matches!(cmd, "programs" | "services") {
                self.toggle_panel(cmd == "services");
                return;
            }
            if cmd == "logout" {
                self.logout();
                return;
            }
            if cmd == "users" {
                // ผู้ใช้: adding a person changes /etc/passwd, so it runs as root, after the owner
                self.ask_owner("ผู้ใช้", "phai-users");
                return;
            }
            if cmd == "phai-security-window" {
                // หนามไผ่: the book is root's to read, for it says what everyone here opened
                // and whose phone is asked before a thorn is changed
                let who = self.person.as_ref().map_or(String::new(), |p| format!(" --login {}", p.name));
                self.ask_owner(if self.english() { "Phai Security" } else { "หนามไผ่" }, &format!("{cmd}{who}"));
                return;
            }
            // a Server role's own program writes its settings in /etc/phai and tells its daemon
            if let Some(app) = shell::SERVER_APPS.iter().find(|a| a.cmd == cmd && cmd.starts_with("phai-roles ")) {
                self.ask_owner(app.name(), cmd);
                return;
            }
            if self.login.is_some() {
                return;
            }
            if cmd == "settings" {
                self.open_settings();
                return;
            }
            if cmd.starts_with("wine") {
                // Phai's default: Windows programs draw on Phai's screen (Wine's Wayland driver),
                // and no download prompts for Mono or Gecko
                let graphics = if self.settings.wine_wayland { "wayland" } else { "x11" };
                // `phai wine-prepare` (crates/phai/src/exe.rs): the driver, and Wine's menus in Thai
                // (its font substitutes to Sarabun, once in each prefix); LANG stays th_TH.UTF-8
                let script = format!("phai wine-prepare {graphics} >/dev/null 2>&1; exec {cmd}");
                match self.command("sh").args(["-c", &script]).env("WINEDLLOVERRIDES", "mscoree,mshtml=").env("WINEDEBUG", "-all").spawn() {
                    Ok(c) => {
                        self.children.push(c);
                        self.busy = Some(Instant::now());
                    }
                    Err(e) => eprintln!("phai-display: {cmd}: {e}"),
                }
                self.toast("กำลังเปิดโปรแกรม Windows…".into());
                return;
            }
            if cmd == "setup" {
                // the CD's alone: an installed machine is never one press from erasing a disk
                if shell::on_this_machine(cmd, shell::live()) {
                    self.open_setup();
                }
                return;
            }
            if cmd == "admin-terminal" {
                let mut argv = shell::admin_terminal();
                shell::terminal_font(&mut argv, shell::text_k());
                self.ask_owner_argv("เทอร์มินัลผู้ดูแล", argv, None);
                return;
            }
            // root's SSH keys: กุญแจ SSH ไผ่ as root, after the owner's password
            if cmd == "admin-keys" {
                self.ask_owner("กุญแจ SSH ผู้ดูแล", "phai-keys");
                return;
            }
            if cmd == "about" {
                self.open_about();
                return;
            }
            // a program installed starts as its desktop entry says
            let mut argv: Vec<String> = installed.map(|p| p.argv).unwrap_or_else(|| cmd.split_whitespace().map(String::from).collect());
            shell::terminal_font(&mut argv, shell::text_k());
            let Some((prog, args)) = argv.split_first() else { return };
            match self.command(prog).args(args).spawn() {
                Ok(c) => {
                    eprintln!("phai-display: started {cmd} ({})", c.id());
                    self.children.push(c);
                    self.busy = Some(Instant::now());
                }
                Err(e) => {
                    eprintln!("phai-display: {cmd}: {e}");
                    if self.live && e.kind() == std::io::ErrorKind::NotFound {
                        // the big programs are on the CD but not in its RAM
                        self.toast("โปรแกรมนี้ใช้ได้หลังติดตั้งลงเครื่อง".into());
                    } else {
                        self.toast(format!("เปิด {prog} ไม่ได้"));
                    }
                }
            }
        }

        /// A program of another family, `id` its entry's name, has gone and no more of it is here: what was saved in its own home, where nobody
        /// looks, is brought to the person's documents (phai-universal's `rescue`).
        fn gather(&mut self, id: Option<String>) {
            let of = |id: &str| id.strip_prefix("phai-universal.").and_then(|r| r.rsplit_once('.')).map(|r| r.0.to_owned());
            let Some(name) = id.as_deref().and_then(of) else { return };
            if self.clients.values().any(|c| c.program.as_deref().and_then(of).as_ref() == Some(&name)) {
                return;
            }
            match self.command("phai-universal").args(["gather", &name]).stdout(std::process::Stdio::piped()).spawn() {
                Ok(c) => self.children.push(c),
                Err(e) => eprintln!("phai-display: phai-universal gather {name}: {e}"),
            }
        }

        /// A program as the person starts it: as them (their groups, then their gid and uid, so it
        /// cannot become root again), in their home, in Phai's look, on Phai's screen.
        fn command(&self, prog: &str) -> std::process::Command {
            self.command_as(prog, false)
        }

        /// As `command`, or as root when `root` (only after the owner's password, `ask_owner`).
        fn command_as(&self, prog: &str, root: bool) -> std::process::Command {
            use std::os::unix::process::CommandExt;
            let mut c = std::process::Command::new(prog);
            // every program in the person's look (gtk_look.rs), Thai fonts, on Phai's own screen (etc/xdg/gtk-*/,
            // ~/.config from etc/skel, etc/fonts/conf.d/60-phai.conf on the CD)
            phai_display::gtk_look::write();
            let (gtk, adw) = phai_display::gtk_look::theme();
            let look = [("GTK_THEME", gtk), ("ADW_DEBUG_COLOR_SCHEME", adw), ("MOZ_ENABLE_WAYLAND", "1"), ("QT_QPA_PLATFORM", "wayland"), ("SAL_USE_VCLPLUGIN", "gtk3"), ("GDK_BACKEND", "wayland"), ("LANG", "th_TH.UTF-8"), ("WAYLAND_DISPLAY", "wayland-0")];
            c.envs(look).env_remove("DISPLAY");
            // X programs reach Phai through Xwayland, started when the first one connects
            if let Some(s) = &self.x_sockets {
                c.env("DISPLAY", format!(":{}", s.display));
            }
            // the text size: GTK's text alone (GDK_DPI_SCALE), Phai Studio's programs (PHAI_TEXT_PX)
            c.env("GDK_DPI_SCALE", format!("{:.3}", shell::text_k())).env("PHAI_TEXT_PX", shell::text_px().to_string());
            match self.person.as_ref().filter(|_| !root) {
                Some(a) => {
                    c.envs(a.env()).current_dir(&a.home);
                    let (uid, gid, groups) = (a.uid, a.gid, a.groups.clone());
                    // SAFETY: between fork and exec only these four calls run, each async-signal-safe
                    unsafe {
                        c.pre_exec(move || {
                            if setgroups(groups.len(), groups.as_ptr()) != 0 || setgid(gid) != 0 || setuid(uid) != 0 {
                                return Err(std::io::Error::last_os_error());
                            }
                            // what the person makes is theirs alone unless a folder says otherwise (a
                            // default ACL, which the umask does not cut: what they opened to the people
                            // of the machine, ส่วนกลาง); nothing new left open to "other" by a program
                            umask(0o077);
                            Ok(())
                        });
                    }
                }
                None => {
                    c.env("HOME", "/root").env("XDG_CONFIG_HOME", "/root/.config").env("PHAI_LOOK", phai_display::personalize::SHARED).env("XDG_RUNTIME_DIR", &self.runtime).env("USER", "root").env("LOGNAME", "root").current_dir("/root");
                }
            }
            c
        }

        /// The person's session: their own message bus (D-Bus) and sound (PipeWire, WirePlumber,
        /// the PulseAudio side for older programs), each only where it is installed.
        /// `chime`: the program playing the sign-in sound to the card itself, waited for by the session's PipeWire.
        fn start_session(&mut self, chime: Option<u32>) {
            // the person's own look (their ~/.config/phai/look), the wallpaper made in it at the next tick
            phai_display::personalize::for_person();
            // XWayland's sockets, waited on (Xwayland itself starts when an X program connects)
            if self.x_sockets.is_none() && std::path::Path::new(XWAYLAND).exists() {
                match phai_display::xwayland::bind() {
                    Ok(s) => {
                        eprintln!("phai-display: X programs on :{} (Xwayland starts when one connects)", s.display);
                        self.x_sockets = Some(s);
                    }
                    Err(e) => eprintln!("phai-display: no X display: {e}"),
                }
            }
            // บลูทูธ: the link to its owner, kept for the session (a device asking to pair opens the page)
            if self.bt.is_none() {
                self.bt = Some(phai_display::bt::start(phai_display::bt::SOCKET));
            }
            // the cards' own mixers: on, at 0 dB (they start muted; no udev, no alsa-utils here)
            // (not again while the sign-in sound plays: it set them)
            for l in if chime.is_some() { phai_display::mixer::init_once() } else { phai_display::mixer::init_cards() } {
                eprintln!("phai-display: sound: {l}");
            }
            // the sound cards for PipeWire, as they are at this start
            match phai_display::sound::pipewire_cards(&std::fs::read_to_string("/proc/asound/pcm").unwrap_or_default()) {
                Some(conf) => {
                    let p = std::path::Path::new(phai_display::sound::CARDS_CONF);
                    let _ = std::fs::create_dir_all(p.parent().unwrap_or(p));
                    if let Err(e) = std::fs::write(p, conf) {
                        eprintln!("phai-display: {}: {e}", p.display());
                    }
                }
                None => {
                    let _ = std::fs::remove_file(phai_display::sound::CARDS_CONF);
                }
            }
            // the people of the machine (ฟ3): their group, this person in it for the session, ส่วนกลาง
            let people = people_group();
            if let (Some(g), Some(a)) = (people, self.person.as_mut()) {
                if !a.groups.contains(&g) {
                    a.groups.push(g);
                }
                if let Err(e) = phai_sys::share::make_common(g) {
                    eprintln!("phai-display: {}: {e}", phai_sys::share::COMMON);
                }
            }
            let Some(a) = &self.person else { return };
            // the person's home theirs alone, with its seven folders (docs/people-files.md, ฟ1)
            match phai_sys::home::make(std::path::Path::new(&a.home), a.uid, a.gid) {
                Ok(m) if m != phai_sys::home::Made::default() => eprintln!("phai-display: {}'s home: private {}, folders made {:?}, user-dirs.dirs written {}", a.name, m.private, m.folders, m.dirs_file),
                Ok(_) => {}
                Err(e) => eprintln!("phai-display: {}'s home: {e}", a.name),
            }
            // what they opened to the people settled, as them (the first time สาธารณะ opened to look at)
            if people.is_some() {
                if let Err(e) = self.command("phai-files").arg("--people-login").spawn() {
                    eprintln!("phai-display: phai-files --people-login: {e}");
                }
            }
            // a session left from an earlier phai-display (restarted by its supervisor) holds the
            // sockets; two PipeWires at once hung every wpctl (2026-12-03): stop the old one first
            const SESSION: [&str; 4] = ["dbus-daemon", "pipewire", "wireplumber", "pipewire-pulse"];
            let uid = a.uid;
            let left = || -> Vec<i32> {
                std::fs::read_dir("/proc")
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter_map(|e| {
                        let pid = e.file_name().to_string_lossy().parse::<i32>().ok()?;
                        let (name, u) = account::proc_status(&std::fs::read_to_string(e.path().join("status")).ok()?)?;
                        (u == uid && SESSION.contains(&name.as_str())).then_some(pid)
                    })
                    .collect()
            };
            let old = left();
            if !old.is_empty() {
                for &pid in &old {
                    // SAFETY: kill(2), SIGTERM, on a program of the person's own earlier session
                    unsafe { kill(pid, 15) };
                }
                // their sockets and lock files free only when they have exited: wait for that
                let t0 = Instant::now();
                while !left().is_empty() && t0.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                for pid in left() {
                    // SAFETY: as above, SIGKILL for one that did not stop
                    unsafe { kill(pid, 9) };
                }
                eprintln!("phai-display: stopped {} programs of an earlier session in {} ms", old.len(), t0.elapsed().as_millis());
            }
            phai_display::sound::clear_sockets(std::path::Path::new(&a.runtime()));
            let bus = format!("--address=unix:path={}/bus", a.runtime());
            let parts: [(&str, Vec<&str>); 4] = [
                ("/usr/bin/dbus-daemon", vec!["--session", &bus, "--nofork", "--nopidfile"]),
                ("/usr/bin/pipewire", vec![]),
                ("/usr/bin/wireplumber", vec![]),
                ("/usr/bin/pipewire-pulse", vec![]),
            ];
            for (n, (prog, args)) in parts.into_iter().enumerate() {
                if !std::path::Path::new(prog).exists() {
                    continue;
                }
                // each after the one before has opened its socket (sound::session_line)
                let script = phai_display::sound::session_line(n, prog, &args, &a.runtime(), chime);
                match self.command("sh").args(["-c", &script]).spawn() {
                    Ok(c) => {
                        eprintln!("phai-display: session: {prog} ({})", c.id());
                        // the two that carry the sound go before other programs, or it breaks up while the machine is busy
                        // (the Dell, 2026-12-28); no RTKit here to ask for it. The shell keeps it when it becomes the program
                        // SAFETY: setpriority(2) on our own child, not yet waited for.
                        if prog.starts_with("/usr/bin/pipewire") && unsafe { setpriority(0, c.id(), SOUND_NICE) } != 0 {
                            eprintln!("phai-display: {prog} goes with the rest: {}", std::io::Error::last_os_error());
                        }
                        self.children.push(c);
                    }
                    Err(e) => eprintln!("phai-display: session: {prog}: {e}"),
                }
            }
            // their sound to a Bluetooth speaker while one is connected; it finds PipeWire and the Bluetooth service itself
            // and ends with this program
            const BLUETOOTH_SOUND: &str = "/usr/bin/phai-sound";
            if let Some(sound) = [BLUETOOTH_SOUND, "/usr/local/bin/phai-sound"].into_iter().find(|p| std::path::Path::new(p).is_file()) {
                match self.command(sound).arg("bluetooth").stdin(std::process::Stdio::null()).spawn() {
                    Ok(c) => {
                        eprintln!("phai-display: session: {sound} bluetooth ({})", c.id());
                        // SAFETY: setpriority(2) on our own child, not yet waited for: it is part of the sound's way.
                        unsafe { setpriority(0, c.id(), SOUND_NICE) };
                        self.children.push(c);
                    }
                    Err(e) => eprintln!("phai-display: session: {sound}: {e}"),
                }
            }
            // รีโมทไผ่'s agent, as the person (phai-desk a997fbd): this machine's ID and password beside Connect; it
            // shares the screen only while the person has ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้ on, and is ended with the
            // person's other programs at sign-out. Only the exact file share.rs lets in (root's /usr/bin)
            if let Some(agent) = phai_display::share::agent_at_sign_in(self.live, |p| std::path::Path::new(p).is_file()) {
                match self.command(agent).stdin(std::process::Stdio::null()).spawn() {
                    Ok(c) => {
                        eprintln!("phai-display: session: {agent} ({})", c.id());
                        self.children.push(c);
                    }
                    Err(e) => eprintln!("phai-display: session: {agent}: {e}"),
                }
            }
        }

        /// A key for what plays, to the person's side of it (media_keys.rs), started at the first one and again when it is gone (a
        /// new person, or it died).
        fn media_key(&mut self, code: u8) {
            use std::io::Write;
            for again in [false, true] {
                if self.media_line.is_none() {
                    let Ok(me) = std::env::current_exe() else { return };
                    match self.command(&me.to_string_lossy()).arg(phai_display::media_keys::SIDE).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn() {
                        Ok(mut c) => {
                            self.media_line = c.stdin.take();
                            self.children.push(c);
                        }
                        Err(e) => return eprintln!("phai-display: the keys for what plays: {e}"),
                    }
                }
                if self.media_line.as_mut().is_some_and(|l| l.write_all(&[code]).is_ok()) {
                    return;
                }
                self.media_line = None;
                if again {
                    eprintln!("phai-display: the keys for what plays: their program ends at once");
                }
            }
        }

        /// Something that runs as root: the owner's password first, in Phai's own window. With no
        /// person (an older disk) or on the live CD, where nobody has a password, it runs at once.
        fn ask_owner(&mut self, what: &str, cmd: &str) {
            let mut argv: Vec<String> = cmd.split_whitespace().map(String::from).collect();
            shell::terminal_font(&mut argv, shell::text_k());
            self.ask_owner_argv(what, argv, None);
        }

        /// The program the password window was asking for told it is not done (cancelled, the
        /// window closed, or another request in its place).
        fn refuse_asker(&mut self) {
            if let Some(mut s) = self.sudo_asker.take() {
                tell(&mut s, shell::ASK_NO);
            }
        }

        /// The same with the program and its arguments apart (a path may hold spaces).
        fn ask_owner_argv(&mut self, what: &str, argv: Vec<String>, asker: Option<UnixStream>) {
            self.refuse_asker();
            self.sudo_asker = asker;
            let Some(a) = self.person.clone().filter(|_| !self.live) else {
                self.run_root(&argv);
                return;
            };
            // one rule on both editions (docs/security.md 4 ข้อ 10): an owner's everyday work asks nothing;
            // a big thing asks the password once, then 15 minutes for this session
            let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
            if account::is_owner(&group, &a.name) && (!phai_display::confirm::big(&argv, &shell::admin_terminal().first().cloned().unwrap_or_default()) || phai_display::confirm::fresh(&a.name)) {
                eprintln!("phai-display: {} as root for the owner {} (no password asked: {})", argv.join(" "), a.name, if phai_display::confirm::fresh(&a.name) { "typed within 15 minutes" } else { "everyday work" });
                self.run_root(&argv);
                return;
            }
            self.sudo_open(&a, what);
            self.sudo_then = argv;
        }

        /// The password window opened for `a`, asking for `what`.
        fn sudo_open(&mut self, a: &Account, what: &str) {
            self.sudo = Sudo { who: a.full_name.clone(), what: what.into(), ..Sudo::default() };
            self.sudo_then = Vec::new();
            self.sudo_host = None;
            self.sudo_remove = None;
            self.sudo_cp = None;
            if !self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, SUDO_WIN)) {
                let (x, y) = ((self.w() - SUDO_W) / 2, (self.h() - SUDO_H + menubar_h()) / 2);
                self.wins.push(Win { client: ABOUT, toplevel: SUDO_WIN, surface: 0, x, y, minimized: false, saved: None, full: false, full_max: false, placed: true, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
            }
            self.set_focus(Some((ABOUT, SUDO_WIN)));
            self.full = true;
        }

        fn run_root(&mut self, argv: &[String]) {
            let asker = self.sudo_asker.take();
            let Some(prog) = argv.first() else { return };
            if prog == REBOOT_TO_BIOS {
                // asked of the firmware first: when it says no, nothing restarts and the person is told
                match phai_install::efi::setup_next() {
                    Ok(()) => self.run_root(&["reboot".into()]),
                    Err(e) => {
                        eprintln!("phai-display: into the BIOS: {e}");
                        self.toast("เครื่องนี้สั่งเข้า BIOS ไม่ได้ ให้กดปุ่มตอนเปิดเครื่องแทน".into());
                    }
                }
                return;
            }
            let cmd = argv.join(" ");
            if matches!(prog.as_str(), "poweroff" | "reboot") {
                self.goodbye_wait();
            }
            match self.command_as(prog, true).args(&argv[1..]).spawn() {
                Ok(c) => {
                    eprintln!("phai-display: started {cmd} as root ({})", c.id());
                    if let Some(mut s) = asker {
                        tell(&mut s, shell::ASK_YES);
                        self.ask_jobs.push((c.id(), s));
                    }
                    self.children.push(c);
                }
                Err(e) => {
                    eprintln!("phai-display: {cmd}: {e}");
                    if let Some(mut s) = asker {
                        tell(&mut s, shell::ASK_FAILED);
                    }
                    self.toast(format!("เปิด {prog} ไม่ได้"));
                }
            }
        }

        /// Checks the password against /etc/shadow (SHA-512 crypt); the person must be in wheel.
        fn sudo_try(&mut self) {
            if Instant::now() < self.sudo_after {
                self.sudo.note = "รอสักครู่ แล้วลองใหม่".into();
                return;
            }
            let Some(a) = self.person.clone() else { return };
            if self.sudo.coding && self.sudo.password.trim().is_empty() {
                return;
            }
            let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
            let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
            let en = phai_surface::words::language() == "en";
            let typed = std::mem::take(&mut self.sudo.password);
            if self.sudo.coding {
                match phai_second::Place::here().check(&a.name, &typed, now_unix().max(0) as u64) {
                    Ok(phai_second::Was::Wait(s)) => {
                        self.sudo.note = if en { format!("Too many wrong. Wait {s} seconds, or use a recovery code") } else { phai_second::wait_words(s) };
                        return;
                    }
                    Ok(phai_second::Was::Wrong) => {
                        self.sudo_fails += 1;
                        self.sudo_after = Instant::now() + Duration::from_secs(u64::from(self.sudo_fails.min(30)));
                        self.sudo.note = if en { "Not right, or used already. Wait for the next number" } else { "รหัสไม่ตรง หรือใช้ไปแล้ว รอเลขใหม่แล้วลองอีกครั้ง" }.into();
                        // as on the login page: five wrong, the password again
                        self.sudo.coding = self.sudo_fails % u32::from(CODE_TRIES) != 0;
                        eprintln!("phai-display: a wrong code of the owner ({} in a row)", self.sudo_fails);
                        return;
                    }
                    Ok(was) => {
                        if let phai_second::Was::Spare(left) = was {
                            eprintln!("phai-display: {} used a recovery code ({left} left)", a.name);
                            self.toast(if en { format!("{left} recovery codes left") } else { format!("เหลือรหัสกู้คืน {left} ชุด") });
                        }
                    }
                    Err(e) => {
                        eprintln!("phai-display: the second key of {} could not be kept: {e}", a.name);
                        self.sudo.note = if en { "The code could not be saved" } else { "บันทึกรหัสที่ใช้แล้วไม่ได้" }.into();
                        return;
                    }
                }
            } else if !account::shadow_hash(&shadow, &a.name).is_some_and(|h| phai_crypto::shacrypt::verify(typed.as_bytes(), h)) {
                self.sudo_fails += 1;
                self.sudo_after = Instant::now() + Duration::from_secs(u64::from(self.sudo_fails.min(30)));
                self.sudo.note = "รหัสผ่านไม่ถูกต้อง".into();
                eprintln!("phai-display: a wrong owner's password ({} in a row)", self.sudo_fails);
                return;
            }
            if !account::is_owner(&group, &a.name) {
                self.sudo.note = format!("{} ไม่ได้เป็นเจ้าของเครื่อง (กลุ่ม wheel)", a.name);
                return;
            }
            // both editions: a big thing takes the phone too, for one who set it up
            if !self.sudo.coding && phai_second::Place::here().has(&a.name) {
                (self.sudo.coding, self.sudo.show) = (true, false);
                self.kb.group = 0;
                self.full = true;
                return;
            }
            // only now: the password alone, typed again, does not make the next wrong code quick
            self.sudo_fails = 0;
            phai_display::confirm::remember(&a.name);
            if let Some(k) = self.sudo_cp.take() {
                self.sudo_close();
                eprintln!("phai-display: the owner's password was right: {k:?}");
                self.cp_do(k);
                return;
            }
            let host = self.sudo_host.take();
            let program = self.sudo_remove.take();
            // the program that asked is answered by run_root, not refused as the window closes
            let asker = self.sudo_asker.take();
            self.sudo_close();
            self.sudo_asker = asker;
            if let Some(name) = host {
                eprintln!("phai-display: the owner's password was right: set-hostname {name}");
                self.rename_now(name);
                return;
            }
            if let Some((cmd, name)) = program {
                eprintln!("phai-display: the owner's password was right: {cmd} taken off");
                self.remove_now(cmd, name);
                return;
            }
            let argv = std::mem::take(&mut self.sudo_then);
            eprintln!("phai-display: the owner's password was right: {} as root", argv.join(" "));
            self.run_root(&argv);
        }

        /// A big thing of แผงควบคุม (`k`) may go on now: the password typed in this session's last 15 minutes;
        /// else the password window asks for it and does `k` once it is right.
        fn big_ok(&mut self, what: &str, k: phai_display::control_panel::Cp) -> bool {
            let Some(a) = self.person.clone().filter(|_| !self.live) else { return true };
            if phai_display::confirm::fresh(&a.name) {
                return true;
            }
            self.sudo_open(&a, what);
            self.sudo_cp = Some(k);
            false
        }

        fn sudo_close(&mut self) {
            self.refuse_asker();
            self.sudo_cp = None;
            self.sudo_remove = None;
            self.sudo.password = String::new();
            // the password window put away before a new name was given: หน้าแรก no longer waits
            if self.sudo_host.take().is_some() && self.cp_view.machine_note.starts_with("ใส่รหัสผ่าน") {
                self.cp_view.machine_note.clear();
                phai_display::control_panel::refresh(&mut self.cp, &self.cp_view);
            }
            self.sudo.note.clear();
            if let Some(i) = self.wins.iter().position(|w| (w.client, w.toplevel) == (ABOUT, SUDO_WIN)) {
                self.wins.remove(i);
                let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
                self.focus = None;
                self.set_focus(top);
            }
            self.full = true;
        }

        fn sudo_key(&mut self, press: Option<Press>) {
            match press {
                Some(Press::Char(c)) if !c.is_control() && self.sudo.password.chars().count() < 128 => {
                    self.sudo.password.push(c);
                    self.sudo.note.clear();
                }
                Some(Press::Key(phai_input::KEY_BACKSPACE)) => {
                    let stops = phai_font::shape::caret_stops(&self.sudo.password);
                    let cut = stops.iter().rev().nth(1).copied().unwrap_or(0);
                    self.sudo.password.truncate(cut);
                }
                Some(Press::Key(phai_input::KEY_ENTER)) => self.sudo_try(),
                Some(Press::Key(phai_input::KEY_ESC)) => {
                    self.sudo_close();
                    return;
                }
                _ => {}
            }
            self.full = true;
        }

        /// แผงควบคุม (the owner, 2026-12-05: "control panel ... เหมือนๆ กับ windows"): ตั้งค่า opens it.
        fn open_settings(&mut self) {
            self.cp_fill();
            if !self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN)) {
                let (x, y) = (((self.w() - shell::CONTROL_W) / 2).max(0), ((self.h() - shell::CONTROL_H + menubar_h()) / 2).max(menubar_h() + title_h()));
                self.wins.push(Win { client: ABOUT, toplevel: CONTROL_WIN, surface: 0, x, y, minimized: false, saved: None, full: false, full_max: false, placed: true, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
                self.own_place(self.wins.len() - 1);
            }
            self.set_focus(Some((ABOUT, CONTROL_WIN)));
            self.full = true;
        }

        /// What แผงควบคุม shows, read again: the machine, the network, the time, the programs.
        fn cp_fill(&mut self) {
            use phai_display::control_panel::View;
            // installed meanwhile: no longer new
            if self.update.as_ref().is_some_and(|n| n.version == shell::version()) {
                (self.update, self.update_shown) = (None, false);
            }
            let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default().trim().to_string();
            let page = self.cp_view.page;
            let person = self.person.as_ref().map(|a| a.full_name.clone()).unwrap_or_default();
            let vendor = read("/sys/class/dmi/id/sys_vendor");
            let product = read("/sys/class/dmi/id/product_name");
            // the addresses (busybox's ip): "2: eth0    inet 10.0.2.15/24 ..."
            let ip = std::process::Command::new("ip").args(["-4", "-o", "addr"]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let addrs: Vec<(String, String)> = ip.lines().filter_map(|l| {
                let f: Vec<&str> = l.split_whitespace().collect();
                let i = f.iter().position(|w| *w == "inet")?;
                let dev = f.get(1)?.to_string();
                let addr = f.get(i + 1)?.to_string();
                (dev != "lo").then_some((dev, addr))
            }).collect();
            let net = addrs.first().map(|(d, a)| format!("{d} · {}", a.split('/').next().unwrap_or(a))).unwrap_or_else(|| "ไม่ได้ต่อเครือข่าย".into());
            let when = shell::when(now_unix());
            let mut lines = vec![];
            match page {
                2 => {
                    // Wi-Fi first: what was just done, else the device's state and network
                    lines.push(if !self.wifi_note.is_empty() {
                        format!("Wi-Fi: {}", self.wifi_note)
                    } else {
                        match &self.wifi_seen {
                            None => "Wi-Fi: กำลังดู…".into(),
                            Some(Err(_)) if phai_wifi::wireless_ifaces().is_empty() => "เครื่องนี้ไม่มี Wi-Fi".into(),
                            Some(Err(e)) => format!("Wi-Fi: {}", phai_sys::words::said(&e.to_string())),
                            Some(Ok((st, nets))) => match st.first() {
                                None => "เครื่องนี้ไม่มี Wi-Fi".into(),
                                Some(s) => match s.connected.as_ref().and_then(|p| nets.iter().find(|n| &n.path == p)) {
                                    Some(n) if s.state == "connected" => format!("Wi-Fi: เชื่อมต่อกับ {} แล้ว", n.name),
                                    Some(n) => format!("Wi-Fi: {} {}", phai_wifi::state_words(&s.state), n.name),
                                    None => format!("Wi-Fi: {}", phai_wifi::state_words(&s.state)),
                                },
                            },
                        }
                    });
                    // (no more than fit beside the button ตั้ง IP: a machine of many cards sees them all in เครือข่ายไผ่)
                    let mut here: Vec<String> = addrs.iter().take(2).map(|(d, a)| format!("{d} {a}")).collect();
                    if addrs.len() > 2 {
                        here.push(format!("อีก {}", addrs.len() - 2));
                    }
                    lines.push(if here.is_empty() { "ไม่ได้ต่อเครือข่าย".into() } else { format!("ที่อยู่: {}", here.join(" · ")) });
                    let mut more = vec![];
                    let gw = read("/proc/net/route").lines().skip(1).find_map(|l| {
                        let f: Vec<&str> = l.split_whitespace().collect();
                        (f.get(1) == Some(&"00000000")).then(|| u32::from_str_radix(f.get(2)?, 16).ok()).flatten()
                    });
                    if let Some(g) = gw {
                        let b = g.to_le_bytes();
                        more.push(format!("เราเตอร์: {}.{}.{}.{}", b[0], b[1], b[2], b[3]));
                    }
                    let dns: Vec<String> = read("/etc/resolv.conf").lines().filter_map(|l| l.strip_prefix("nameserver ").map(|s| s.trim().to_string())).collect();
                    if !dns.is_empty() {
                        more.push(format!("DNS: {}", dns.join(", ")));
                    }
                    // never an empty row beside its picture (seen on the Dell, 2026-12-26)
                    lines.push(if more.is_empty() { "เราเตอร์: ยังไม่มี".into() } else { more.join(" · ") });
                }
                5 => {
                    let people: Vec<String> = login_people().into_iter().map(|(_, full)| full).collect();
                    lines.push(format!("ผู้ใช้ของเครื่อง: {}", people.join(", ")));
                    lines.push("เพิ่มคน เปลี่ยนรหัสผ่าน ต้องใส่รหัสของเจ้าของเครื่องก่อน".into());
                }
                6 => {
                    lines.push(format!("วัน{} {} {} {}  {:02}:{:02}", shell::DAYS[when.weekday], when.day, shell::MONTHS[when.month], when.year_be(), when.hour, when.minute));
                    lines.push("เวลาประเทศไทย (UTC+7) ปีพุทธศักราช".into());
                }
                7 => {
                    lines = vec![String::new(), String::new(), String::new(), "ปิดเมื่อโปรแกรม Windows ตัวไหนวาดผิด จะวาดผ่าน X11 แทน".into()];
                }
                phai_display::control_panel::DISK => lines = phai_display::control_panel::disk_lines(&self.disk),
                9 => match std::fs::read_to_string(account::OFFICE_FILE).ok().and_then(|t| account::office_of(&t)) {
                    Some((server, mine, at)) => {
                        lines.push(format!("เครื่องนี้อยู่ในออฟฟิศ {server}"));
                        lines.push(format!("ชื่อในออฟฟิศ {mine}{}", at.map(|a| format!(" · เซิร์ฟเวอร์ที่ {}", a.trim_end_matches(":7419"))).unwrap_or_default()));
                    }
                    None => {
                        lines.push("เครื่องนี้ยังไม่ได้อยู่ในออฟฟิศใด".into());
                        lines.push("เมื่อเข้าร่วมแล้ว คนในออฟฟิศเข้าระบบเครื่องนี้ด้วยบัญชีของออฟฟิศได้".into());
                    }
                },
                8 => {
                    lines.push(phai_sys::thai_first(&format!("Phai {} {}", if shell::server() { "Server" } else { "Desktop" }, shell::version_shown())));
                    lines.push(match &self.update {
                        Some(n) => format!("มีรุ่นใหม่ {} ดูว่ามีอะไรใหม่แล้วติดตั้งได้ในศูนย์โปรแกรม", n.version),
                        None => "มีรุ่นใหม่เมื่อไรจะแจ้ง ติดตั้งหรือไม่ เลือกเองได้".into(),
                    });
                }
                _ => {}
            }
            // each program's version, maker, day and size, as Windows' Installed apps shows them
            // (the owner showed it); read only while the programs page shows
            let packages = if page == 4 { phai_sys::packages::parse_installed(&std::fs::read_to_string("/lib/apk/db/installed").unwrap_or_default()) } else { vec![] };
            let home = self.person.as_ref().map(|a| a.home.clone()).unwrap_or_else(|| "/root".into());
            let programs = shell::apps()
                .iter()
                .filter(|a| !matches!(a.cmd, "logout" | "lock" | "setup" | "about"))
                .map(|a| {
                    let mut size = None;
                    let more = if page != 4 {
                        String::new()
                    } else if let Some(id) = a.cmd.strip_prefix("phai-win run ") {
                        // installed when its menu file was written
                        let day = std::fs::metadata(format!("{home}/.local/share/phai-win/apps/{id}.app")).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
                        shell::program_line("โปรแกรม Windows", "", "", day)
                    } else if let Some(p) = phai_display::installed::find(a.cmd).filter(|p| !p.family.is_empty()) {
                        size = Some(p.size);
                        shell::program_line("", &p.version, &p.maker, Some(p.when as i64))
                    } else {
                        let installed = phai_display::installed::find(a.cmd);
                        let first = installed.as_ref().map_or(a.cmd.split_whitespace().next().unwrap_or(""), |p| p.argv[0].as_str());
                        let path = ["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin"].iter().map(|d| if first.starts_with('/') { first.to_string() } else { format!("{d}/{first}") }).find(|p| std::path::Path::new(p).exists());
                        let installed_by_person = installed.is_some();
                        let meta = path.as_ref().and_then(|p| std::fs::metadata(p).ok());
                        let installed = meta.as_ref().and_then(|m| m.created().or_else(|_| m.modified()).ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64);
                        // one of Phai's: all its files, a package's: all of it (below), another's: not known
                        let own = phai_sys::own::removable(a.cmd);
                        size = own.map(phai_display::removing::size).or_else(|| meta.as_ref().filter(|_| !installed_by_person).map(|m| m.len()));
                        match path.as_deref().and_then(|p| phai_sys::packages::owner(&packages, p)) {
                            Some(k) => {
                                size = Some(k.size);
                                shell::program_line("", k.upstream_version(), &k.maker(), installed.or(Some(k.built)))
                            }
                            // Phai's own: in /usr/local/bin from the CD, or a window of phai-display itself
                            None if installed_by_person => shell::program_line("", "", "", installed),
                            None if path.as_deref().is_none_or(|p| p.starts_with("/usr/local/bin/")) => shell::program_line("", &shell::version(), "ไผ่", installed),
                            None => shell::program_line("", "", "", installed),
                        }
                    };
                    let size = size.filter(|&n| n > 0).map(shell::size_words).unwrap_or_default();
                    let going = self.removing.iter().any(|r| r.0 == a.cmd);
                    let more = if going { "กำลังถอน…".to_string() } else { more };
                    let removable = !going && phai_display::removing::may_go(a.cmd);
                    phai_display::control_panel::ProgramRow { id: a.cmd.into(), name: a.name().into(), more, size, icon: a.icon.into(), removable }
                })
                .collect();
            self.cp_view = View {
                page,
                server: shell::server(),
                renaming: self.cp_view.renaming,
                machine_note: self.cp_view.machine_note.clone(),
                person,
                machine: read("/etc/hostname"),
                model: [vendor, product].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "),
                net,
                update: match &self.update {
                    Some(n) => format!("{} {}", if phai_surface::words::language() == "en" { "New version" } else { "มีรุ่นใหม่" }, n.version),
                    None => phai_sys::thai_first(&format!("Phai {} {}", if shell::server() { "Server" } else { "Desktop" }, shell::version_shown())),
                },
                lines,
                // the screen's own pixels, not what is left of them at 125 %
                size: self.screen.listed,
                best: self.screen.modes().ok().and_then(|m| phai_drm::pick_mode(&m)).map(|m| (m.hdisplay, m.vdisplay)),
                auto: self.settings.screen.is_none(),
                pour: self.settings.genie,
                layout: self.settings.thai_layout,
                wine_wayland: self.settings.wine_wayland,
                dock_hide: self.settings.dock_hide,
                update_look: self.settings.update_look,
                volume: self.volume,
                chimes: self.chimes_on(),
                startup_sound: self.own_sound_on("startup"),
                shutdown_sound: self.own_sound_on("shutdown"),
                bios: phai_install::efi::setup_offered(),
                scale: (self.canvas.scale * 100.0).round() as u16,
                scale_chosen: self.settings.scale.is_some(),
                modes: self.screen.modes().map(|m| phai_drm::sizes(&m)).unwrap_or_default(),
                rates: self.screen.modes().map(|m| phai_drm::rates(&m, self.screen.listed.0, self.screen.listed.1)).unwrap_or_default(),
                hz: self.screen.mode.vrefresh,
                hz_chosen: self.settings.refresh,
                programs,
                wifi_on: match &self.wifi_seen {
                    Some(Ok((st, _))) => st.first().map(|s| s.powered),
                    _ => None,
                },
                wifi: match &self.wifi_seen {
                    Some(Ok((_, nets))) => nets
                        .iter()
                        .map(|n| {
                            let icon = if n.connected { "ok" } else if n.kind == "open" { "network" } else { "key" };
                            (n.path.clone(), n.name.clone(), phai_wifi::net_words(n), icon.to_string())
                        })
                        .collect(),
                    _ => vec![],
                },
                office: std::fs::read_to_string(account::OFFICE_FILE).ok().and_then(|t| account::office_name(&t)),
                servers: self.office_servers.clone(),
                office_note: self.office_note.clone(),
                office_may: self.office_may(),
                disk: self.disk.clone(),
                ssh: phai_display::ssh_page::Shown {
                    door: phai_display::helper_ask::Page { shown: self.door.shown.clone(), address: self.door.address.clone(), note: self.door.note.clone(), busy: self.door.busy },
                    ..self.ssh.shown.clone()
                },
                printers: self.printers.clone(),
                printer_status: self.printer_status.clone(),
                jobs: self.printer_jobs.clone(),
                print_note: self.print_note.clone(),
                bt: self.bt_up.clone(),
                bt_adapters: self.bt_adapters.clone(),
                bt_devices: self.bt_devices.clone(),
                bt_ask: self.bt_ask.clone(),
                bt_note: self.bt_note.clone(),
                power: self.power.set.clone(),
                power_caps: self.power.caps.clone(),
                lock_most: self.policy.lock_minutes,
                battery: self.power_battery,
                saver: self.power.saver_on(),
            };
            phai_display::control_panel::refresh(&mut self.cp, &self.cp_view);
        }

        /// A click on แผงควบคุม at (x, y): a list's row, a box to type in, or a button.
        fn cp_click(&mut self, r: Rect, x: i32, y: i32) {
            let area = shell::to_surface(r);
            let form = &phai_display::control_panel_ui::FORM;
            self.full = true;
            // a slider pressed: held until the button is let go (moved() drags it)
            if let Some(id) = phai_display::control_panel::slider_at(area, &self.cp, x, y) {
                self.cp_held = Some((id, r));
            }
            if let Some((c, _)) = form.click_list(area, &mut self.cp, x, y) {
                // a program's "…": the same menu as its right click
                if c.id == "apps" {
                    if self.cp.menu.take().is_some() {
                        let l = self.cp.lists.get("apps");
                        let rows: Vec<_> = l.and_then(|l| l.rows.get(l.chosen?)).and_then(|row| uninstall_row(&row.id, &row.words)).into_iter().collect();
                        self.ctx = (!rows.is_empty()).then_some(Ctx { at: (x, y), rows });
                    }
                    return;
                }
                if c.id == "printers" {
                    self.cp_do(phai_display::control_panel::Cp::PrinterChosen);
                    return;
                }
                if c.id == "bt_devices" {
                    self.cp_fill();
                    return;
                }
                // a job chosen: its cancel button shows at once
                if c.id == "jobs" {
                    self.cp_fill();
                    return;
                }
                if c.id == "wifi" && self.wifi_chosen().is_some_and(|n| n.kind == "psk" && n.known.is_none() && !n.connected) {
                    self.cp.focus = Some("wifi_pass".into());
                }
                return;
            }
            if form.click_text(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, area, &mut self.cp, x, y) {
                return;
            }
            self.cp.focus = None;
            if let Some(k) = phai_display::control_panel::click(area, &mut self.cp, x, y) {
                self.cp_do(k);
            }
        }

        /// A key for แผงควบคุม's box with the keyboard: true when it took it. The search box goes
        /// to the page it finds.
        fn cp_key(&mut self, k: phai_surface::EditKey) -> bool {
            if self.focus != Some((ABOUT, CONTROL_WIN)) || self.cp.focus.is_none() {
                return false;
            }
            let Some((r, _)) = self.wins.iter().find(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN)).and_then(|w| self.content(w)) else { return false };
            // the PIN's box: 6 digits, typed with any layout (the number row by its place)
            let k = match k {
                phai_surface::EditKey::Enter if self.cp.focus.as_deref() == Some("office_pin") => {
                    self.cp_do(phai_display::control_panel::Cp::OfficeJoin);
                    return true;
                }
                phai_surface::EditKey::Char(c) if self.cp.focus.as_deref() == Some("office_pin") => {
                    let n = self.cp.edits.get("office_pin").map(|e| e.text.chars().count()).unwrap_or(0);
                    match phai_input::digit_of(c) {
                        Some(d) if n < 6 => phai_surface::EditKey::Char(d),
                        _ => return true,
                    }
                }
                k => k,
            };
            if k == phai_surface::EditKey::Enter && self.cp.focus.as_deref() == Some("wifi_pass") {
                self.cp_do(phai_display::control_panel::Cp::WifiJoin);
                return true;
            }
            // a combo with the keyboard: a new choice calls its method
            if let Some((c, _)) = phai_display::control_panel_ui::FORM.combo_key(&mut self.cp, k) {
                let mut a = phai_display::control_panel::Asked::default();
                phai_display::control_panel_ui::clicked(&mut a, c);
                if let Some(cp) = a.0 {
                    self.cp_do(cp);
                }
                self.full = true;
                return true;
            }
            let took = phai_display::control_panel_ui::FORM.type_key(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, shell::to_surface(r), &mut self.cp, k);
            if self.cp.focus.as_deref() == Some("search") {
                let q = self.cp.edits.get("search").map(|e| e.text.clone()).unwrap_or_default();
                if let Some(p) = phai_display::control_panel::search(&q, shell::server()) {
                    if p != self.cp_view.page {
                        self.page_open(p);
                        self.cp_fill();
                    }
                }
            }
            if self.cp.focus.as_deref() == Some("apps_find") {
                // the list follows each letter, from its top
                if let Some(l) = self.cp.lists.get_mut("apps") {
                    l.top = 0;
                }
                phai_display::control_panel::refresh(&mut self.cp, &self.cp_view);
            }
            self.full = true;
            took
        }

        /// ถอนโปรแกรม pressed: taken off at once, nothing asked but an owner's password of someone who is not one (a Windows program and one in
        /// the person's own folder are theirs: never asked). A program with a window open is not taken off under what is being written in it.
        fn uninstall(&mut self, cmd: &str, name: &str) {
            use phai_display::removing;
            if self.removing.iter().any(|r| r.0 == cmd) {
                return;
            }
            let open = |i: usize| matches!(self.owner_of(i), shell::Owner::App(a) if shell::apps().get(a).is_some_and(|a| a.cmd == cmd));
            if (0..self.wins.len()).any(open) {
                self.toast(format!("ปิด {name} ก่อน แล้วกดถอนอีกครั้ง"));
                return;
            }
            let group = std::fs::read_to_string("/etc/group").unwrap_or_default();
            let theirs = cmd.starts_with("phai-win run ") || self.person.as_ref().is_some_and(|a| removing::own_entry(std::path::Path::new(&a.home), cmd).is_some());
            match self.person.clone().filter(|_| !self.live && !theirs) {
                Some(a) if !account::is_owner(&group, &a.name) => {
                    self.sudo_open(&a, &format!("ถอน {name} ออกจากเครื่อง"));
                    self.sudo_remove = Some((cmd.into(), name.into()));
                }
                _ => self.remove_now(cmd.into(), name.into()),
            }
        }

        /// The program waits its turn: they go one at a time, behind, the page saying so on its row.
        fn remove_now(&mut self, cmd: String, name: String) {
            self.removing.push_back((cmd, name));
            self.remove_tick();
            self.cp_fill();
            self.full = true;
        }

        /// The removal going on: its end told, the next one begun.
        fn remove_tick(&mut self) {
            use phai_display::removing;
            if let Some(rx) = &self.removing_rx {
                let said = match rx.try_recv() {
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Ok(said) => said,
                    Err(_) => Err("ลองอีกครั้ง".into()),
                };
                self.removing_rx = None;
                if let Some((cmd, name)) = self.removing.pop_front() {
                    eprintln!("phai-display: {cmd} taken off: {said:?}");
                    self.toast(match said {
                        Ok(()) => format!("ถอน {name} แล้ว"),
                        Err(e) => format!("ถอน {name} ไม่ได้: {e}"),
                    });
                }
                shell::look_again();
                self.cp_fill();
                self.full = true;
            }
            let Some((cmd, _)) = self.removing.front().cloned() else { return };
            let home = std::path::PathBuf::from(self.person.as_ref().map_or("/root", |a| a.home.as_str()));
            // what is to be deleted in the person's home is deleted as that person, never as root
            let mut delete = self.command("rm");
            delete.args(["-rf", "--"]).stdin(std::process::Stdio::null());
            let (mut windows, mut families) = (self.command("phai-win"), self.command("phai-universal"));
            let (tx, rx) = std::sync::mpsc::channel();
            self.removing_rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(removing::work(&cmd, &home, windows.stdin(std::process::Stdio::null()), families.stdin(std::process::Stdio::null()), &mut delete));
            });
        }

        /// The right button on แผงควบคุม > โปรแกรมที่ติดตั้ง: the row under the pointer chosen, and its one thing to do (the owner,
        /// 2026-12-29: "คลิกขวามี uninstall อย่างเดียวเลย"). None anywhere else in that window.
        fn cp_ctx_rows(&mut self, hit: &Hit, x: i32, y: i32) -> Vec<(String, &'static str, bool, CtxAct)> {
            let Hit::Win(i, Part::Content) = *hit else { return vec![] };
            let w = &self.wins[i];
            if (w.client, w.toplevel) != (ABOUT, CONTROL_WIN) || self.cp.hidden.contains("apps") {
                return vec![];
            }
            let Some((r, _)) = self.content(w) else { return vec![] };
            let area = shell::to_surface(r);
            let Some(k) = phai_display::control_panel_ui::FORM.list_row_at(area, &self.cp, "apps", x, y) else { return vec![] };
            let Some(l) = self.cp.lists.get_mut("apps") else { return vec![] };
            l.chosen = Some(k);
            l.rows.get(k).and_then(|row| uninstall_row(&row.id, &row.words)).into_iter().collect()
        }

        /// The right-click menu's rows for what is under the pointer; none for a program's own
        /// content (its right button is its own).
        fn ctx_rows(&self, hit: &Hit) -> Vec<(String, &'static str, bool, CtxAct)> {
            let pin_row = |i: usize| -> (String, &'static str, bool, CtxAct) {
                let cmd = shell::apps()[i].cmd.to_string();
                // a main program, or one after the line (opened once, or installed)
                if shell::pinned().contains(&i) || shell::is_kept(i) {
                    ("เอาออกจาก dock".into(), "pin", true, CtxAct::Pin(cmd, false))
                } else {
                    ("ปักไว้ที่ dock".into(), "pin", true, CtxAct::Pin(cmd, true))
                }
            };
            let app_rows = |i: usize| -> Vec<(String, &'static str, bool, CtxAct)> {
                let a = &shell::apps()[i];
                let mut v = vec![("เปิด".to_string(), "forward", true, CtxAct::Open(a.cmd.into()))];
                if let Some(k) = (0..self.wins.len()).find(|&j| self.owner_of(j) == shell::Owner::App(i)).map(|j| (self.wins[j].client, self.wins[j].toplevel)) {
                    v.push(("ปิดหน้าต่าง".into(), "close", true, CtxAct::Close(k)));
                }
                // ไผ่ (the program panel) is always on the dock (the owner: "start menu unpin ไม่ได้")
                if a.cmd != "programs" {
                    v.push(pin_row(i));
                }
                if !matches!(a.cmd, "programs" | "settings" | "lock" | "logout") {
                    v.extend(uninstall_row(a.cmd, a.name()));
                }
                v.push(("ติดตั้งโปรแกรม…".into(), "install", true, CtxAct::Install));
                v
            };
            let win_rows = |key: Key| -> Vec<(String, &'static str, bool, CtxAct)> {
                let maxed = self.index(key).is_some_and(|i| self.wins[i].saved.is_some());
                vec![
                    ("สลับไปหน้าต่างนี้".into(), "window", true, CtxAct::Show(key)),
                    ("ย่อ".into(), "back", true, CtxAct::Minimize(key)),
                    (if maxed { "คืนขนาด" } else { "ขยายเต็มจอ" }.into(), "add", true, CtxAct::Maximize(key)),
                    ("ปิด".into(), "close", true, CtxAct::Close(key)),
                ]
            };
            match *hit {
                Hit::Menu(phai_surface::launcher::Item::App(i), _) => self.menu.as_ref().and_then(|l| phai_display::programs::app_of(l, i)).map(app_rows).unwrap_or_default(),
                // the dock's tile k is the k-th pinned program
                Hit::DockApp(k) => shell::pinned().get(k).map(|&i| app_rows(i)).unwrap_or_default(),
                Hit::DockWin(k) => {
                    let owners: Vec<shell::Owner> = self.listed().into_iter().map(|i| self.owner_of(i)).collect();
                    let Some(o) = shell::extras(&owners).get(k).cloned() else { return vec![] };
                    let mut v = match (0..self.wins.len()).find(|&j| self.owner_of(j) == o) {
                        Some(j) => win_rows((self.wins[j].client, self.wins[j].toplevel)),
                        None => vec![],
                    };
                    // a program of the list, open but not pinned: it may be pinned from its tile
                    if let shell::Owner::App(i) = o {
                        v.insert(1, pin_row(i));
                    }
                    v
                }
                Hit::Tab(k) => match self.listed().get(k) {
                    Some(&j) => win_rows((self.wins[j].client, self.wins[j].toplevel)),
                    None => vec![],
                },
                Hit::Win(i, Part::Title | Part::Close | Part::Maximize | Part::Minimize) => win_rows((self.wins[i].client, self.wins[i].toplevel)),
                // the desktop, as Windows' has (the owner showed it): what Phai can do there
                Hit::Desktop => vec![
                    ("แผงโปรแกรม".into(), "menu", true, CtxAct::Programs),
                    ("เปิดเทอร์มินัลที่นี่".into(), "forward", true, CtxAct::Open("foot".into())),
                    ("ตั้งค่าการแสดงผล".into(), "window", true, CtxAct::Control(1)),
                    ("ปรับแต่งหน้าตา".into(), "settings", true, CtxAct::Control(3)),
                    ("จับภาพหน้าจอ".into(), "backup", true, CtxAct::Screenshot),
                    (if self.record.on.as_ref().is_some_and(|r| r.on()) { "หยุดอัดจอ" } else { "อัดจอเป็นวิดีโอ" }.into(), "video", true, CtxAct::Record),
                    ("ล็อกหน้าจอ".into(), "key", true, CtxAct::Lock),
                ],
                _ => vec![],
            }
        }

        /// What a chosen row of the right-click menu does.
        fn ctx_act(&mut self, act: CtxAct) {
            self.full = true;
            match act {
                CtxAct::Open(cmd) => {
                    self.menu = None;
                    self.launch(&cmd);
                }
                CtxAct::Install => {
                    self.menu = None;
                    self.launch("phai-center");
                }
                CtxAct::Uninstall(cmd, name) => self.uninstall(&cmd, &name),
                CtxAct::Pin(cmd, pin) => {
                    if !pin {
                        shell::unkeep(&cmd);
                    }
                    let pins = shell::pins_with(&cmd, pin);
                    shell::set_pins(Some(pins));
                    self.keep_dock();
                }
                CtxAct::Show(k) => {
                    if let Some(i) = self.index(k) {
                        self.wins[i].minimized = false;
                    }
                    self.raise(k);
                    self.set_focus(Some(k));
                }
                CtxAct::Minimize(k) => {
                    if let Some(i) = self.index(k) {
                        self.minimize(i);
                    }
                }
                CtxAct::Maximize(k) => {
                    if let Some(i) = self.index(k) {
                        self.toggle_max(i);
                    }
                }
                CtxAct::Close(k) => {
                    if let Some(i) = self.index(k) {
                        self.close(i);
                    }
                }
                CtxAct::Programs => self.toggle_menu(),
                CtxAct::Control(page) => {
                    self.page_open(page);
                    self.open_settings();
                }
                CtxAct::Screenshot => self.launch("screenshot"),
                CtxAct::Record => self.launch("record"),
                CtxAct::Lock => self.lock(),
                CtxAct::Kill(k) => self.force_quit(k),
            }
        }

        /// A page of ตั้งค่าไผ่ opened, by whatever way (its row, the search, a menu, the status icons): what
        /// it shows is asked at once.
        fn page_open(&mut self, p: usize) {
            self.cp_view.page = p;
            self.office_sure = false;
            if p == 2 {
                self.wifi_note.clear();
                self.wifi_ask(WifiJob::Scan);
            }
            // เครื่องพิมพ์: none yet, the LAN looked at at once; the chosen one asked now
            if p == 11 {
                self.print_note.clear();
                if self.printers.list.is_empty() {
                    self.print_find();
                }
                self.print_asked = Instant::now() - Duration::from_secs(60);
            }
            // บลูทูธ: devices looked for while the page is open
            if p == 12 {
                self.bt_look();
            }
            // เข้ารหัสดิสก์: where the disk stands, asked at once (and again while it works)
            // การเข้าดูแลเครื่องทาง SSH: its state asked at once
            if p == phai_display::control_panel::SSH {
                let may = self.office_may();
                self.ssh.open(may && !self.live, &mut self.cp);
                self.door.note.clear();
                self.door.look();
            }
            if p == phai_display::control_panel::DISK {
                self.disk.step = Default::default();
                self.disk.note.clear();
                self.disk.may = self.office_may();
                self.disk_key(None);
                self.disk_job(DiskJob::State, vec![]);
            }
            // ออฟฟิศ in no office: the Servers looked for at once
            if p == 9 && self.office_rx.is_none() && self.office_may() {
                self.office_note.clear();
                if !std::path::Path::new(account::OFFICE_FILE).exists() {
                    self.office_job(OfficeJob::Find, vec![]);
                }
            }
        }

        /// What a button of แผงควบคุม asked for.
        fn cp_do(&mut self, k: phai_display::control_panel::Cp) {
            use phai_display::control_panel::Cp;
            match k {
                Cp::Page(p) => self.page_open(p),
                Cp::About => self.open_machine(),
                Cp::WifiPower => {
                    let on = self.cp_view.wifi_on != Some(true);
                    if on {
                        self.airplane_kept = None;
                    }
                    self.wifi_ask(WifiJob::Power(on));
                }
                Cp::WifiScan => self.wifi_ask(WifiJob::Scan),
                Cp::WifiLeave => self.wifi_ask(WifiJob::Leave),
                Cp::WifiJoin => {
                    let Some(n) = self.wifi_chosen() else {
                        self.toast("เลือกเครือข่ายในรายการก่อน".into());
                        return;
                    };
                    let pass = self.cp.edits.get("wifi_pass").map(|e| e.text.clone()).filter(|p| !p.is_empty());
                    if n.kind == "8021x" || n.kind == "wep" {
                        self.toast(format!("{}: {}", n.name, phai_wifi::kind_words(&n.kind)));
                        return;
                    }
                    if n.kind == "psk" && n.known.is_none() && pass.is_none() {
                        self.toast("ใส่รหัสผ่าน Wi-Fi ก่อน".into());
                        self.cp.focus = Some("wifi_pass".into());
                        self.full = true;
                        return;
                    }
                    // the password is not kept on the screen
                    self.cp.edits.remove("wifi_pass");
                    self.cp.focus = None;
                    self.wifi_ask(WifiJob::Join(n, pass));
                }
                Cp::OfficeFind => self.office_job(OfficeJob::Find, vec![]),
                Cp::PrintFind => self.print_find(),
                Cp::BtPower => {
                    let on = self.cp.checked.contains("bt_power");
                    match self.bt_adapters.iter().find(|a| a.power).or(self.bt_adapters.first()).map(|a| a.index) {
                        Some(i) => {
                            self.bt_note = (if on { "กำลังเปิดบลูทูธ..." } else { "กำลังปิดบลูทูธ..." }).into();
                            self.bt_send(format!("power {} hci{i}", if on { "on" } else { "off" }));
                            if !on {
                                self.bt_scanning = None;
                            }
                        }
                        None => self.bt_note = "เครื่องนี้ไม่มีตัวรับส่งบลูทูธ".into(),
                    }
                    self.cp_fill();
                }
                Cp::BtScan => {
                    if let Some(a) = self.bt_adapters.iter().find(|a| a.power).cloned() {
                        let on = !a.scan;
                        self.bt_send(format!("scan {} hci{}", if on { "on" } else { "off" }, a.index));
                        self.bt_scanning = on.then_some(a.index);
                        self.bt_note.clear();
                    }
                }
                Cp::BtChosen => self.cp_fill(),
                Cp::BtPair | Cp::BtConnect | Cp::BtDisconnect | Cp::BtForget => {
                    let Some((i, a)) = phai_display::control_panel::chosen_bt(&self.cp) else { return };
                    let name = self.bt_name(i, a);
                    let (verb, words) = match k {
                        Cp::BtPair => ("pair", format!("กำลังจับคู่กับ {name}... ให้อุปกรณ์อยู่ในโหมดพร้อมจับคู่")),
                        Cp::BtConnect => ("connect", format!("กำลังเชื่อมต่อ {name}...")),
                        Cp::BtDisconnect => ("disconnect", format!("กำลังตัดการเชื่อมต่อ {name}...")),
                        _ => ("forget", format!("กำลังเลิกจับคู่ {name}...")),
                    };
                    self.bt_note = words;
                    self.bt_send(format!("{verb} {a} hci{i}"));
                    self.cp_fill();
                }
                Cp::AskYes | Cp::AskNo => {
                    use phai_bluetooth::client::Ask;
                    let Some((i, a, ask)) = self.bt_ask.clone() else { return };
                    let yes = k == Cp::AskYes;
                    let typed = self.cp.edits.get("ask_code").map(|e| e.text.trim().to_string()).unwrap_or_default();
                    let line = match (&ask, yes) {
                        (Ask::JustWorks | Ask::Confirm(_), _) => format!("confirm {a} {}", if yes { "yes" } else { "no" }),
                        (Ask::Passkey, true) => match typed.parse::<u32>() {
                            Ok(n) if n <= 999_999 && typed.chars().all(|c| c.is_ascii_digit()) => format!("passkey {a} {n}"),
                            _ => {
                                self.toast("พิมพ์ตัวเลขที่แสดงบนอุปกรณ์ (ไม่เกิน 6 หลัก)".into());
                                self.cp.focus = Some("ask_code".into());
                                return;
                            }
                        },
                        (Ask::Pin { secure }, true) => {
                            let ok = if *secure { typed.len() == 16 && typed.chars().all(|c| c.is_ascii_digit()) } else { (1..=16).contains(&typed.len()) && typed.chars().all(|c| c.is_ascii_graphic()) };
                            if !ok {
                                self.toast((if *secure { "PIN ต้องเป็นตัวเลข 16 หลัก" } else { "PIN ยาว 1 ถึง 16 ตัว (มักเป็น 0000 หรือ 1234)" }).into());
                                self.cp.focus = Some("ask_code".into());
                                return;
                            }
                            format!("pin {a} {typed}")
                        }
                        (Ask::Passkey, false) => format!("passkey {a} no"),
                        (Ask::Pin { .. }, false) => format!("pin {a} no"),
                        // a number to type on the device: cancelling ends the connection
                        (Ask::Show { .. }, _) => format!("disconnect {a} hci{i}"),
                    };
                    self.bt_send(line);
                    self.bt_ask = None;
                    self.cp.edits.remove("ask_code");
                    if !yes {
                        self.bt_note = "ยกเลิกการจับคู่แล้ว".into();
                    }
                    self.cp_fill();
                }
                Cp::PrintAdd => {
                    let typed = self.cp.edits.get("print_addr").map(|e| e.text.clone()).unwrap_or_default();
                    match phai_print::printers::address_from(&typed) {
                        Some(uri) => self.print_add(uri),
                        None if typed.trim().is_empty() => {
                            self.toast("พิมพ์ที่อยู่ของเครื่องพิมพ์ก่อน เช่น 192.168.1.40".into());
                            self.cp.focus = Some("print_addr".into());
                        }
                        None => self.toast(phai_display::control_panel::print_address_trouble(&typed)),
                    }
                }
                Cp::PrinterChosen => {
                    if let Some(u) = phai_display::control_panel::chosen_printer(&self.cp) {
                        if self.printer_status.as_ref().is_none_or(|(x, _)| *x != u) {
                            self.printer_status = None;
                            self.printer_jobs.clear();
                        }
                        self.print_ask(u);
                    }
                    self.cp_fill();
                }
                Cp::PrintDefault => {
                    if let Some(u) = phai_display::control_panel::chosen_printer(&self.cp) {
                        self.printers.default = Some(u);
                        self.print_save();
                        self.cp_fill();
                    }
                }
                Cp::PrintTest => {
                    if let Some(u) = phai_display::control_panel::chosen_printer(&self.cp) {
                        self.print_test(u);
                    }
                }
                Cp::PrintRemove => {
                    if let Some(u) = phai_display::control_panel::chosen_printer(&self.cp) {
                        let name = self.printers.find(&u).map(|p| p.name.clone()).unwrap_or_default();
                        self.printers.remove(&u);
                        self.print_save();
                        self.printer_status = None;
                        self.printer_jobs.clear();
                        self.print_note = format!("เอา {name} ออกแล้ว (ค้นหาใหม่จะพบอีกถ้ามันอยู่ในเครือข่าย)");
                        if let Some(l) = self.cp.lists.get_mut("printers") {
                            l.chosen = None;
                        }
                        self.cp_fill();
                    }
                }
                Cp::PrintPrefs => {
                    if let Some(u) = phai_display::control_panel::chosen_printer(&self.cp) {
                        let st = self.printer_status.as_ref().filter(|(x, _)| *x == u).and_then(|(_, s)| s.as_ref().ok());
                        if let Some(old) = self.printers.find(&u).cloned() {
                            let new = phai_display::control_panel::print_prefs_from(&self.cp, st, &old);
                            if let Some(p) = self.printers.find_mut(&u) {
                                *p = new;
                            }
                            self.print_save();
                        }
                        self.cp_fill();
                    }
                }
                Cp::JobCancel => {
                    let uri = phai_display::control_panel::chosen_printer(&self.cp);
                    if let (Some(uri), Some(id)) = (uri, phai_display::control_panel::chosen_job(&self.cp, &self.cp_view)) {
                        if self.print_busy.insert(format!("cancel {id}")) {
                            let tx = self.print_ch.0.clone();
                            std::thread::spawn(move || {
                                let r = phai_print::send(&uri, &phai_print::printers::cancel_request(&uri, 5, id)).and_then(|m| if m.ok() { Ok(()) } else { Err(format!("status 0x{:04x}", m.code)) });
                                let _ = tx.send(PrintAns::Canceled(uri, id, r));
                            });
                        }
                    }
                }
                Cp::OfficeJoin => {
                    let typed = self.cp.edits.get("office_addr").map(|e| e.text.trim().to_string()).filter(|t| !t.is_empty());
                    let chosen = self.cp.chosen("servers").map(|r| (r.id.clone(), r.words.clone()));
                    let Some((address, name)) = typed.map(|t| (t.clone(), t)).or(chosen) else {
                        self.toast("เลือกเซิร์ฟเวอร์ในรายการ หรือพิมพ์ที่อยู่ของมัน".into());
                        return;
                    };
                    let pin: String = self.cp.edits.get("office_pin").map(|e| e.text.chars().filter_map(phai_input::digit_of).collect()).unwrap_or_default();
                    if pin.len() != 6 {
                        self.toast("ใส่ PIN 6 หลักที่ขึ้นใน จัดการเซิร์ฟเวอร์ไผ่ > ออฟฟิศ".into());
                        self.cp.focus = Some("office_pin".into());
                        self.full = true;
                        return;
                    }
                    // the PIN is not kept on the screen
                    self.cp.edits.remove("office_pin");
                    self.cp.focus = None;
                    self.office_job(OfficeJob::Join(name), vec![("address".into(), phai_json::Value::from(address.as_str())), ("pin".into(), phai_json::Value::from(pin.as_str()))]);
                }
                Cp::OfficeLeave => {
                    let name = std::fs::read_to_string(account::OFFICE_FILE).ok().and_then(|t| account::office_name(&t)).unwrap_or_default();
                    if !self.office_sure {
                        self.office_sure = true;
                        self.office_note = "กด ออกจากออฟฟิศ อีกครั้งเพื่อยืนยัน: คนในออฟฟิศจะเข้าระบบเครื่องนี้ไม่ได้ (ไฟล์ของพวกเขายังอยู่)".into();
                    } else {
                        self.office_sure = false;
                        self.office_job(OfficeJob::Leave(name), vec![]);
                    }
                }
                // the disk's encryption, on or off: a big thing, the owner's password once in 15 minutes
                Cp::DiskOn | Cp::DiskGo if !self.big_ok("การเข้ารหัสดิสก์", k) => {}
                Cp::DiskOn => self.disk_job(DiskJob::Key(phai_display::control_panel::DiskFor::Encrypt), vec![]),
                Cp::DiskNewKey => self.disk_job(DiskJob::Key(phai_display::control_panel::DiskFor::NewKey), vec![]),
                Cp::DiskBackupKey => self.disk_job(DiskJob::Key(phai_display::control_panel::DiskFor::Backups), vec![]),
                Cp::DiskOff => {
                    self.disk.step = phai_display::control_panel::DiskStep::Password(phai_display::control_panel::DiskFor::Decrypt);
                    self.disk.note = "ใส่รหัสผ่านของดิสก์ แล้วกด ปิดการเข้ารหัส ข้อมูลจะถอดกลับระหว่างที่ใช้เครื่องต่อได้".into();
                    self.cp.focus = Some("disk_pass".into());
                }
                Cp::Door(a) => self.door_act(a),
                Cp::Ssh(a) => {
                    let login = self.person.as_ref().map(|p| p.name.clone()).unwrap_or_default();
                    self.ssh.act(a, &mut self.cp, &login);
                    self.cp_fill();
                    self.full = true;
                }
                Cp::DiskCancel => self.disk_job(DiskJob::Cancel, vec![]),
                Cp::DiskUsb => self.disk_job(DiskJob::Save, vec![]),
                Cp::DiskKept => {
                    if let phai_display::control_panel::DiskStep::Key(f) = self.disk.step {
                        self.disk_job(DiskJob::Kept(f), vec![]);
                    }
                }
                Cp::DiskBack => {
                    self.disk.step = Default::default();
                    self.disk.note.clear();
                    self.disk_key(None);
                    self.disk_forget_passwords();
                }
                Cp::DiskGo => {
                    use phai_display::control_panel::{DiskFor, DiskStep};
                    let DiskStep::Password(f) = self.disk.step else { return };
                    let pass = self.cp.edits.get("disk_pass").map(|e| e.text.clone()).unwrap_or_default();
                    let again = self.cp.edits.get("disk_pass2").map(|e| e.text.clone()).unwrap_or_default();
                    let why = if pass.is_empty() {
                        Some("ใส่รหัสผ่าน")
                    } else if f == DiskFor::Encrypt && pass.chars().count() < 8 {
                        Some("รหัสผ่านของดิสก์ต้องยาวอย่างน้อย 8 ตัว")
                    } else if f == DiskFor::Encrypt && pass != again {
                        Some("รหัสผ่านสองช่องไม่ตรงกัน")
                    } else if pass.contains('\n') {
                        Some("รหัสผ่านต้องเป็นบรรทัดเดียว")
                    } else {
                        None
                    };
                    if let Some(w) = why {
                        self.disk.note = w.into();
                        self.cp.focus = Some("disk_pass".into());
                    } else {
                        // the password is not kept on the screen
                        self.disk_forget_passwords();
                        self.disk_job(DiskJob::Go(f), vec![("password".into(), phai_json::Value::from(pass.as_str()))]);
                    }
                }
                Cp::WifiForget => match self.wifi_chosen() {
                    Some(n) if n.known.is_some() => self.wifi_ask(WifiJob::Forget(n)),
                    Some(n) => self.toast(format!("{} ยังไม่ได้จำไว้", n.name)),
                    None => self.toast("เลือกเครือข่ายในรายการก่อน".into()),
                },
                Cp::Size(w, h) => self.settings_click(Set::Screen(w, h)),
                Cp::SizeAuto => {
                    self.settings.screen = None;
                    self.save_settings();
                    self.follow_preferred();
                }
                // ปรับแต่ง's are carried out inside control_panel::click (personalize.rs)
                Cp::Nothing | Cp::Look(_) => {}
                // ‹ ระบบ: the page's group
                Cp::Back => {
                    let up = phai_display::control_panel::parent(self.cp_view.page, shell::server());
                    self.cp_do(Cp::Page(up));
                }
                // หน้าแรก's เปลี่ยนชื่อ: the box for the name opened (the keyboard in it) or put away
                Cp::MachineRename => {
                    self.cp_view.renaming = !self.cp_view.renaming;
                    self.cp_view.machine_note.clear();
                    if self.cp_view.renaming {
                        self.cp.edits.remove("machine_newname");
                        self.cp.focus = Some("machine_newname".into());
                    }
                }
                Cp::MachineRenameOk => {
                    let name = self.cp.edits.get("machine_newname").map(|e| e.text.trim().to_ascii_lowercase()).unwrap_or_default();
                    match phai_display::server_manager::name_problem(&name, &self.cp_view.machine) {
                        Some(why) => self.cp_view.machine_note = why,
                        None => {
                            self.cp_view.renaming = false;
                            self.cp_view.machine_note = format!("ใส่รหัสผ่านเพื่อเปลี่ยนชื่อเครื่องเป็น {name}");
                            self.rename_asked(name);
                        }
                    }
                }
                Cp::ScreenChanged => match self.cp.chosen_index("screen") {
                    Some(0) | None => self.cp_do(Cp::SizeAuto),
                    Some(i) => {
                        if let Some(&(w, h)) = self.cp_view.modes.get(i - 1) {
                            self.settings_click(Set::Screen(w, h));
                        }
                    }
                },
                Cp::RefreshChanged => {
                    let rates = self.cp_view.rates.clone();
                    self.settings.refresh = self.cp.chosen_index("refresh").filter(|&i| i > 0).and_then(|i| rates.get(i - 1).copied());
                    self.save_settings();
                    self.apply_refresh();
                    self.cp_fill();
                }
                Cp::ScaleChanged => {
                    let p = self.cp.chosen_index("text_scale").filter(|&i| i > 0).and_then(|i| shell::scale_choices().get(i - 1).copied());
                    self.cp_do(Cp::Scale(p));
                }
                Cp::Scale(p) => {
                    self.settings.scale = p;
                    self.save_settings();
                    self.set_scale(p.unwrap_or_else(|| self.auto_scale()));
                }
                Cp::TextSize => {
                    let v = self.cp.value.get("text_size").copied().unwrap_or(0.0);
                    let (lo, hi) = (*shell::TEXT_SIZES.start(), *shell::TEXT_SIZES.end());
                    self.set_text_size(lo + (v * (hi - lo) as f32).round() as i32);
                }
                Cp::Volume => {
                    let v = self.cp.value.get("volume").copied().unwrap_or(0.0);
                    self.quick_bar(1, v);
                }
                Cp::Pour(g) => self.settings_click(Set::Windows(g)),
                Cp::WinAnim => {
                    let g = self.cp.chosen_index("win_anim") == Some(1);
                    self.settings_click(Set::Windows(g));
                }
                Cp::LayoutChanged => {
                    let l = self.cp.chosen_index("kb_layout").unwrap_or(0) as u8;
                    self.settings_click(Set::Layout(l));
                }
                Cp::Layout(l) => self.settings_click(Set::Layout(l)),
                Cp::WineWayland => self.settings_click(Set::WineWayland),
                Cp::DockHide => self.settings_click(Set::DockHide),
                Cp::UpdateLook => self.settings_click(Set::UpdateLook),
                Cp::Update => self.launch(UPDATES),
                Cp::Defaults => self.settings_click(Set::Defaults),
                // พลังงานและแบตเตอรี่: the page read, kept in /etc/phai/power.conf (the machine's,
                // as Windows' power options are), taken at once
                Cp::PowerChanged | Cp::PowerDefaults => {
                    let set = if k == Cp::PowerDefaults { phai_display::power::Settings::for_edition(shell::server()) } else { phai_display::control_panel::power_from(&self.cp, &self.power.caps, self.policy.lock_minutes, &self.power.set) };
                    if let Err(e) = std::fs::create_dir_all("/etc/phai").and_then(|_| std::fs::write(phai_display::power::SETTINGS_FILE, set.to_text())) {
                        eprintln!("phai-display: {}: {e}", phai_display::power::SETTINGS_FILE);
                        self.toast(format!("บันทึกการตั้งค่าพลังงานไม่ได้ ({e})"));
                    }
                    self.power.set_settings(set);
                    let now = self.power_now();
                    let d = self.power.tick(&now, self.english());
                    self.power_do(d);
                    self.cp_fill();
                }
                Cp::SaverNow => {
                    let on = !self.power.saver_on();
                    let mut d = self.power.saver_switch(on);
                    let now = self.power_now();
                    d.extend(self.power.tick(&now, self.english()));
                    self.power_do(d);
                    self.cp_fill();
                }
                Cp::Mute => {
                    if let Some(now) = self.volume {
                        self.sound(phai_display::sound::toggle_mute(now));
                    }
                }
                Cp::Chimes => {
                    // the person's own switch, kept by phai-sound in their home (written as them, so
                    // the file is theirs); turned on, the unlock sound plays once, to hear it
                    let on = !self.chimes_on();
                    let arg = if on { "on" } else { "off" };
                    match self.command("/usr/local/bin/phai-sound").arg(arg).stdout(std::process::Stdio::null()).status() {
                        Ok(s) if s.success() => {}
                        Ok(s) => eprintln!("phai-display: phai-sound {arg}: {s}"),
                        Err(e) => eprintln!("phai-display: phai-sound {arg}: {e}"),
                    }
                    // no sample sound: the sign-in is the only time it plays (the owner, 2026-12-13:
                    // "เอาแค่ตอน login ได้เท่านั้น จบเลย")
                    self.cp_fill();
                }
                Cp::StartupSound | Cp::ShutdownSound => {
                    // each its own switch, kept by phai-sound in the person's home (written as them)
                    let which = if k == Cp::StartupSound { "startup" } else { "shutdown" };
                    let arg = if self.own_sound_on(which) { "off" } else { "on" };
                    match self.command("/usr/local/bin/phai-sound").args([which, arg]).stdout(std::process::Stdio::null()).status() {
                        Ok(s) if s.success() => {}
                        Ok(s) => eprintln!("phai-display: phai-sound {which} {arg}: {s}"),
                        Err(e) => eprintln!("phai-display: phai-sound {which} {arg}: {e}"),
                    }
                    self.cp_fill();
                }
                Cp::Users => self.ask_owner("ผู้ใช้", "phai-users"),
                Cp::Keys => self.launch("phai-keys"),
                Cp::Fonts => self.launch("phai-font-manager"),
                Cp::Network => self.launch("phai-roles net"),
                Cp::Restart => self.ask_owner("การเริ่มเครื่องใหม่", "reboot"),
                Cp::Bios => self.ask_owner("การเริ่มใหม่เข้า BIOS", REBOOT_TO_BIOS),
                Cp::Shutdown => self.ask_power(phai_display::power_ask::Act::Shutdown),
                Cp::Logout => {
                    self.logout();
                    return;
                }
            }
            self.cp_fill();
            self.full = true;
        }

        /// The Wi-Fi network chosen in เครือข่าย's list.
        fn wifi_chosen(&self) -> Option<phai_wifi::Net> {
            let id = self.cp.chosen("wifi")?.id.clone();
            match &self.wifi_seen {
                Some(Ok((_, nets))) => nets.iter().find(|n| n.path == id).cloned(),
                _ => None,
            }
        }

        /// A Wi-Fi job on its thread, one at a time (a look asked meanwhile waits for the next tick).
        fn wifi_ask(&mut self, job: WifiJob) {
            if self.wifi_rx.is_some() {
                // the last one asked is done as soon as this one ends (a look every few seconds was in the way of เชื่อมต่อ)
                if !matches!(job, WifiJob::Look) {
                    self.wifi_note = either("กำลังทำอยู่ รอสักครู่".into(), "Working on it, one moment".into());
                    self.wifi_next = Some(job);
                    self.wifi_show();
                }
                return;
            }
            // what it is doing, in words, while it does it
            match &job {
                WifiJob::Join(n, _) => self.wifi_note = either(format!("กำลังเชื่อมต่อกับ {}…", n.name), format!("Connecting to {}…", n.name)),
                WifiJob::Scan => self.wifi_note = either("กำลังค้นหาเครือข่าย…".into(), "Looking for networks…".into()),
                WifiJob::Power(true) => self.wifi_note = either("กำลังเปิด Wi-Fi…".into(), "Turning Wi-Fi on…".into()),
                WifiJob::Power(false) => self.wifi_note = either("กำลังปิด Wi-Fi…".into(), "Turning Wi-Fi off…".into()),
                WifiJob::Leave => self.wifi_note = either("กำลังตัดการเชื่อมต่อ…".into(), "Disconnecting…".into()),
                _ => {}
            }
            self.wifi_doing = !matches!(job, WifiJob::Look);
            self.wifi_asked = Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            self.wifi_rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(wifi_job(job));
            });
            self.wifi_noted = Instant::now();
            if !self.wifi_note.is_empty() {
                self.wifi_show();
            }
        }

        /// What is known of Wi-Fi put where it shows: the installer, แผงควบคุม, or the login page's card.
        fn wifi_show(&mut self) {
            if self.setup_net() {
                self.setup_net_fill();
            } else if self.login.as_ref().is_some_and(|l| l.wifi.is_some()) {
                self.login_wifi_fill();
            } else {
                self.cp_fill();
            }
            self.full = true;
        }

        /// The installer is open on its network page, or a server's of its address after it.
        fn setup_net(&self) -> bool {
            matches!(self.setup.page, 9 | 10) && self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, SETUP_WIN))
        }

        fn setup_net_fill(&mut self) {
            let (on, nets, mut note) = self.wifi_state();
            if matches!(self.wifi_seen, Some(Err(_))) && phai_wifi::wireless_ifaces().is_empty() {
                note = self.setup.say("เครื่องนี้ไม่มี Wi-Fi ที่ใช้ได้", "This computer has no Wi-Fi that can be used").into();
            }
            // a real card with a cable's socket; down, it is as no cable
            let cable = phai_sys::ifaces::cards().iter().filter(|c| c.device && !c.wireless).map(|c| c.link == Some(true)).reduce(|a, b| a || b);
            let busy = self.wifi_doing || self.wifi_next.is_some();
            if shell::server() {
                // before `net_seen`, which goes on by itself once a network is joined
                let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
                let ip = std::process::Command::new("ip").args(["-4", "-o", "addr"]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
                let seen = phai_display::setup::on_card(&phai_sys::ifaces::cards(), &read("/proc/net/route"), &ip, &read("/etc/resolv.conf"));
                phai_display::setup::address_seen(&mut self.setup, seen);
            }
            phai_display::setup::net_seen(&mut self.setup, cable, on, nets, note, busy);
        }

        /// ถัดไป on a server's address: phaid sets the card (it asks whether another machine has the address), and the
        /// installed system gets the same setting (/etc/network/interfaces).
        fn setup_address(&mut self) {
            self.full = true;
            let Some(asked) = phai_display::setup::address_asked(&mut self.setup) else { return };
            self.setup.address.busy = true;
            self.setup.note.clear();
            let (tx, rx) = std::sync::mpsc::channel();
            self.address_rx = Some(rx);
            std::thread::spawn(move || {
                let args = asked.into_iter().map(|(k, v)| (k.to_string(), phai_json::Value::from(v.as_str()))).collect();
                let _ = tx.send(phai_ipc::call_with("net-set", args, Some(Duration::from_secs(60))).map(|_| ()).map_err(|e| e.to_string()));
            });
        }

        /// A Wi-Fi network joined with the password typed for it, if it asks one.
        fn wifi_join(&mut self, id: Option<String>, pass: Option<String>) {
            let net = match &self.wifi_seen {
                Some(Ok((_, nets))) => nets.iter().find(|n| Some(&n.path) == id.as_ref()).cloned(),
                _ => None,
            };
            match net {
                Some(n) if matches!(n.kind.as_str(), "open" | "psk") => self.wifi_ask(WifiJob::Join(n, pass)),
                // a kind this card cannot join: said
                Some(n) => {
                    self.wifi_note = format!("{}: {}", n.name, spoken(phai_wifi::kind_words(&n.kind).into()));
                    self.wifi_noted = Instant::now();
                    self.wifi_show();
                }
                None => {}
            }
        }

        /// Wi-Fi as a page that lists it needs it: on or off, its networks, what is said under them.
        fn wifi_state(&self) -> (Option<bool>, Vec<phai_display::login_wifi::Net>, String) {
            let (on, nets) = match &self.wifi_seen {
                Some(Ok((st, nets))) => (st.first().map(|s| s.powered), nets.as_slice()),
                _ => (None, &[][..]),
            };
            let nets = nets
                .iter()
                .map(|n| phai_display::login_wifi::Net { id: n.path.clone(), name: n.name.clone(), words: spoken(phai_wifi::net_words(n)), locked: n.kind != "open", known: n.known.is_some(), connected: n.connected })
                .collect();
            // what went wrong, or that it is being looked for: never an empty card without a word
            let note = match &self.wifi_seen {
                _ if !self.wifi_note.is_empty() => self.wifi_note.clone(),
                None => either("กำลังค้นหาเครือข่าย…".into(), "Looking for networks…".into()),
                Some(Err(e)) => e.clone(),
                Some(Ok(_)) if on == Some(false) => either("Wi-Fi ปิดอยู่".into(), "Wi-Fi is off".into()),
                _ => String::new(),
            };
            (on, nets, note)
        }

        fn login_wifi_fill(&mut self) {
            let (on, nets, note) = self.wifi_state();
            let busy = self.wifi_doing || self.wifi_next.is_some();
            if let Some(c) = self.login.as_mut().and_then(|l| l.wifi.as_mut()) {
                c.fill(on, nets, note, busy);
            }
        }

        /// The login page's Wi-Fi card: what a press or a key chose, done.
        fn login_wifi_do(&mut self, p: phai_display::login_wifi::Press) {
            use phai_display::login_wifi::Press as P;
            self.full = true;
            let Some(l) = self.login.as_mut() else { return };
            let Some(c) = l.wifi.as_mut() else { return };
            match p {
                P::Net(i) => c.choose(i),
                P::Eye => c.show = !c.show,
                P::Close => l.wifi = None,
                P::Card => {}
                P::Scan => self.wifi_ask(WifiJob::Scan),
                P::PowerOn => self.wifi_ask(WifiJob::Power(true)),
                P::Join => {
                    let pass = c.asks().then(|| c.pass.clone());
                    let id = c.chosen.clone();
                    c.forget_typed();
                    self.wifi_join(id, pass);
                }
            }
        }

        /// The Wi-Fi thread's answer when it has come; while เครือข่าย shows, iwd asked again every
        /// 4 s (a network found, the address come).
        /// การตั้งค่าด่วน as it is now.
        fn quick_view(&self) -> phai_display::quick::Quick {
            let wifi = match &self.wifi_seen {
                Some(Ok((st, nets))) => st.first().map(|s| (s.powered && s.state != "off", s.connected.as_ref().and_then(|p| nets.iter().find(|n| &n.path == p)).map(|n| n.name.clone()).unwrap_or_default())),
                _ => None,
            };
            let battery = self.battery.map(|b| format!("{}%{}", b.percent, if b.charging { " · กำลังชาร์จ" } else if b.plugged { " · เสียบสายอยู่" } else { "" })).unwrap_or_default();
            // the first adapter that is on (else the first), and what is connected through it
            let bluetooth = self.bt_adapters.iter().find(|a| a.power).or(self.bt_adapters.first()).filter(|_| matches!(self.bt_up, Some(Ok(())))).map(|a| {
                    let with: Vec<&str> = self.bt_devices.iter().filter(|d| d.index == a.index && d.connected).map(|d| d.label.as_str()).collect();
                    let line = match with.len() {
                        0 => String::new(),
                        1 => with[0].to_string(),
                        n => format!("{} อุปกรณ์", n),
                    };
                    (a.power && a.rfkill == "no", line)
                });
            let airplane = self.quick_hw.1.or_else(|| phai_display::quick::airplane_by_hand(self.airplane_kept, wifi.as_ref().map(|w| w.0), bluetooth.as_ref().map(|b| b.0)));
            phai_display::quick::Quick {
                wifi,
                bluetooth,
                night: self.night,
                airplane,
                saver: self.quick_hw.2,
                thai: self.kb.group == 1,
                layout: if self.settings.thai_layout == 1 { "ปัตตะโชติ" } else { "เกษมณี" }.into(),
                brightness: self.quick_hw.0,
                volume: self.volume,
                battery,
            }
        }

        /// The machine's switches read again (the backlight, the radios, the CPUs' preference).
        fn quick_read(&mut self) {
            #[cfg(target_os = "linux")]
            {
                use phai_display::quick::machine;
                self.quick_hw = (machine::backlight(), machine::airplane(), (self.power.caps.battery || self.power.caps.modes.any()).then(|| self.power.saver_on()));
            }
        }

        fn quick_toggle(&mut self) {
            self.quick_open = !self.quick_open;
            if self.quick_open {
                self.bell.open = false;
                self.menu = None;
                self.ctx = None;
                self.quick_read();
                self.wifi_ask(WifiJob::Look);
                self.sound(Default::default());
            }
            self.full = true;
        }

        /// A press inside การตั้งค่าด่วน.
        fn quick_press(&mut self, p: phai_display::quick::Press) {
            use phai_display::quick::{Press, Tile};
            match p {
                Press::Switch(Tile::Wifi) => {
                    if let Some((on, _)) = self.quick_view().wifi {
                        if !on {
                            self.airplane_kept = None;
                        }
                        self.wifi_ask(WifiJob::Power(!on));
                    }
                }
                Press::Switch(Tile::Night) => {
                    self.night = !self.night;
                }
                Press::Switch(Tile::Airplane) => {
                    let q = self.quick_view();
                    if let Some(on) = q.airplane {
                        if self.quick_hw.1.is_some() {
                            #[cfg(target_os = "linux")]
                            phai_display::quick::machine::set_airplane(!on);
                        } else {
                            // no switch over them all: each radio's own; off again, only those that were on come back
                            let there = (q.wifi.as_ref().is_some_and(|w| w.0), q.bluetooth.as_ref().is_some_and(|b| b.0));
                            let turn = self.airplane_kept.take().unwrap_or(there);
                            if !on {
                                self.airplane_kept = Some(there);
                            }
                            if turn.0 {
                                self.wifi_ask(WifiJob::Power(on));
                            }
                            if let Some(i) = self.bt_adapters.iter().find(|a| a.power).or(self.bt_adapters.first()).map(|a| a.index).filter(|_| turn.1) {
                                self.bt_send(format!("power {} hci{i}", if on { "on" } else { "off" }));
                            }
                        }
                        self.toast(if on { "ปิดโหมดเครื่องบินแล้ว" } else { "เปิดโหมดเครื่องบินแล้ว: ปิดวิทยุทุกตัว" }.into());
                    }
                }
                // the battery saver: power.rs's switch by hand (the CPUs, the backlight, 60 Hz)
                Press::Switch(Tile::Saver) => {
                    let on = !self.power.saver_on();
                    let mut d = self.power.saver_switch(on);
                    let now = self.power_now();
                    d.extend(self.power.tick(&now, self.english()));
                    self.power_do(d);
                }
                Press::Switch(Tile::Lang) => self.switch_language(),
                // the same as แผงควบคุม > บลูทูธ's switch, on the adapter it shows
                Press::Switch(Tile::Bluetooth) => {
                    if let Some(a) = self.bt_adapters.iter().find(|a| a.power).or(self.bt_adapters.first()).filter(|_| matches!(self.bt_up, Some(Ok(())))) {
                        let (i, on) = (a.index, !a.power);
                        self.bt_send(format!("power {} hci{i}", if on { "on" } else { "off" }));
                        if !on {
                            self.bt_scanning = None;
                        } else {
                            self.airplane_kept = None;
                        }
                    }
                }
                Press::More(Tile::Bluetooth) => {
                    self.quick_open = false;
                    self.cp_view.page = 12;
                    self.open_settings();
                    self.bt_look();
                }
                Press::More(Tile::Wifi) => {
                    self.quick_open = false;
                    self.page_open(2);
                    self.open_settings();
                }
                Press::More(Tile::Lang) => {
                    self.quick_open = false;
                    self.cp_view.page = 6;
                    self.open_settings();
                }
                Press::More(_) => {}
                Press::Brightness(v) => {
                    self.quick_drag = Some(0);
                    self.quick_bar(0, v);
                }
                Press::Sound(v) => {
                    self.quick_drag = Some(1);
                    self.quick_bar(1, v);
                }
                Press::Settings => {
                    self.quick_open = false;
                    self.open_settings();
                }
                Press::Power => {
                    self.quick_open = false;
                    self.ask_power(phai_display::power_ask::Act::Shutdown);
                }
                Press::Panel => {}
            }
            self.quick_read();
            self.full = true;
        }

        /// A bar set to `v` (0..1): 0 the backlight, 1 the sound.
        fn quick_bar(&mut self, which: u8, v: f32) {
            if which == 0 {
                #[cfg(target_os = "linux")]
                phai_display::quick::machine::set_backlight(v);
                if self.quick_hw.0.is_some() {
                    self.quick_hw.0 = Some(v.max(0.05));
                }
            } else if let Some(now) = self.volume {
                let pct = (v * 100.0).round() as u8;
                // moved within the same percent: nothing to ask
                if now != (pct, false) {
                    self.sound(phai_display::sound::set(pct, now));
                }
            }
            self.full = true;
        }

        /// A question to phaid for ออฟฟิศ, on its thread, one at a time; the page says meanwhile
        /// what is being done.
        fn office_job(&mut self, job: OfficeJob, args: Vec<(String, phai_json::Value)>) {
            if self.office_rx.is_some() {
                self.toast("กำลังทำอยู่ รอสักครู่".into());
                return;
            }
            let (cmd, wait) = match &job {
                OfficeJob::Find => ("office-find", 10),
                OfficeJob::Join(_) => ("office-join", 40),
                OfficeJob::Leave(_) => ("office-leave", 40),
            };
            self.office_note = phai_display::control_panel::office_doing(match &job {
                OfficeJob::Find => None,
                OfficeJob::Join(n) => Some((true, n.as_str())),
                OfficeJob::Leave(n) => Some((false, n.as_str())),
            });
            let (tx, rx) = std::sync::mpsc::channel();
            self.office_rx = Some(rx);
            std::thread::spawn(move || {
                let r = phai_ipc::call_with(cmd, args, Some(Duration::from_secs(wait))).map_err(|e| e.to_string());
                let _ = tx.send((job, r));
            });
            self.cp_fill();
            self.full = true;
        }

        /// A question to phaid for เข้ารหัสดิสก์, one at a time; the buttons wait for it.
        fn disk_job(&mut self, job: DiskJob, args: Vec<(String, phai_json::Value)>) {
            use phai_display::control_panel::DiskFor;
            if self.disk_rx.is_some() {
                if !matches!(job, DiskJob::State) {
                    self.toast("กำลังทำอยู่ รอสักครู่".into());
                }
                return;
            }
            let (cmd, wait, doing) = match &job {
                DiskJob::State => ("disk-state", 10, ""),
                DiskJob::Key(_) => ("disk-recovery-key", 20, "กำลังทำกุญแจกู้คืน"),
                DiskJob::Kept(_) => ("disk-recovery-kept", 10, ""),
                DiskJob::Save => ("disk-recovery-save", 30, "กำลังบันทึกกุญแจลง USB"),
                // the start writes the header and the boot files (a minute on a slow disk)
                DiskJob::Go(DiskFor::Encrypt) => ("disk-encrypt", 300, "กำลังเตรียมการเข้ารหัส อย่าปิดเครื่อง"),
                DiskJob::Go(DiskFor::Decrypt) => ("disk-decrypt", 150, "กำลังตรวจรหัสผ่านและเริ่มถอดการเข้ารหัส"),
                DiskJob::Go(DiskFor::NewKey) => ("disk-recovery-new", 120, "กำลังเปลี่ยนกุญแจกู้คืน"),
                // every backup in /var/backups/phai re-wrapped for it (a few ms each)
                DiskJob::Go(DiskFor::Backups) => ("backup-recovery-set", 120, "กำลังตั้งกุญแจกู้คืนให้ไฟล์สำรอง"),
                DiskJob::Cancel => ("disk-cancel", 60, "กำลังยกเลิก"),
            };
            if !doing.is_empty() {
                self.disk.note = doing.into();
                self.disk.busy = true;
            }
            self.disk_asked = Instant::now();
            let (tx, rx) = std::sync::mpsc::channel();
            self.disk_rx = Some(rx);
            std::thread::spawn(move || {
                let r = phai_ipc::call_with(cmd, args, Some(Duration::from_secs(wait))).map_err(|e| e.to_string());
                let _ = tx.send((job, r));
            });
            self.cp_fill();
            self.full = true;
        }

        /// The password boxes emptied.
        fn disk_forget_passwords(&mut self) {
            for id in ["disk_pass", "disk_pass2"] {
                self.cp.edits.remove(id);
            }
            self.cp.focus = None;
        }

        /// The recovery key shown (its digits and its QR, drawn at whole pixels for this scale), or
        /// taken off the page.
        fn disk_key(&mut self, key: Option<String>) {
            match key {
                Some(k) => {
                    if let Ok(code) = phai_qr::encode(k.as_bytes(), phai_qr::Level::M) {
                        let (side, px) = code.to_rgba(4);
                        // the picture is 164 points: whole pixels a module at the scale drawn now
                        let k_px = ((164 * u32::from(self.cp_view.scale.max(100)) / 100) as usize / side).max(1);
                        let n = side * k_px;
                        let mut rgba = vec![0u8; n * n * 4];
                        for y in 0..n {
                            for x in 0..n {
                                let i = ((y / k_px) * side + x / k_px) * 4;
                                rgba[(y * n + x) * 4..(y * n + x) * 4 + 4].copy_from_slice(&px[i..i + 4]);
                            }
                        }
                        self.cp.set_image("disk_qr", n, n, rgba);
                    }
                    self.disk.key = k;
                }
                None => {
                    self.cp.clear_image("disk_qr");
                    // the key's text written over before it goes
                    let n = self.disk.key.len();
                    self.disk.key.clear();
                    self.disk.key.extend(std::iter::repeat_n(' ', n));
                    self.disk.key.clear();
                }
            }
        }

        /// phaid's answer to เข้ารหัสดิสก์, in words people read; the state asked again every 2 s
        /// while the page shows and the disk is being worked on.
        fn disk_tick(&mut self) {
            use phai_display::control_panel::{DiskFor, DiskStep, DISK};
            let Some(rx) = &self.disk_rx else {
                let working = matches!(self.disk.state.as_str(), "working" | "");
                if self.cp_view.page == DISK && self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN)) && working && self.disk_asked.elapsed() > Duration::from_secs(2) {
                    self.disk_job(DiskJob::State, vec![]);
                }
                return;
            };
            let (job, r) = match rx.try_recv() {
                Ok(x) => x,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.disk_rx = None;
                    self.disk.busy = false;
                    return;
                }
            };
            self.disk_rx = None;
            self.disk.busy = false;
            let thai = |e: &str| e.split_once(" | ").map(|(_, th)| th.to_string()).unwrap_or_else(|| "ติดต่อ phaid ไม่ได้ ลองอีกครั้ง".into());
            match (job, r) {
                (DiskJob::State, Ok(v)) => phai_display::control_panel::disk_state(&mut self.disk, &v),
                (DiskJob::Key(f), Ok(v)) => {
                    let k = v.get("key").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    self.disk_key(Some(k));
                    self.disk.step = DiskStep::Key(f);
                    self.disk.note.clear();
                }
                (DiskJob::Save, Ok(v)) => {
                    let file = v.get("file").and_then(|x| x.as_str()).unwrap_or("");
                    self.disk.note = phai_display::control_panel::saved_note(file);
                }
                (DiskJob::Kept(DiskFor::Backups), Ok(_)) => {
                    // no password: the disk is not touched
                    self.disk_job(DiskJob::Go(DiskFor::Backups), vec![]);
                    return;
                }
                (DiskJob::Kept(f), Ok(_)) => {
                    self.disk.step = DiskStep::Password(f);
                    self.disk.note = match f {
                        DiskFor::Encrypt => "ตั้งรหัสผ่านของดิสก์ (อย่างน้อย 8 ตัว) ที่จะขอทุกครั้งที่เปิดเครื่อง".into(),
                        _ => "ใส่รหัสผ่านของดิสก์ที่ใช้ตอนเปิดเครื่อง".into(),
                    };
                    self.cp.focus = Some("disk_pass".into());
                }
                (DiskJob::Go(f), Ok(v)) => {
                    self.disk_key(None);
                    self.disk.step = DiskStep::Start;
                    let n = v.get("rewrapped").and_then(|x| x.as_u64()).unwrap_or(0);
                    self.disk.note = match f {
                        DiskFor::Backups if n > 0 => format!("ตั้งกุญแจกู้คืนแล้ว ไฟล์สำรอง {n} ไฟล์เปิดด้วยกุญแจนี้ได้"),
                        DiskFor::Backups => "ตั้งกุญแจกู้คืนแล้ว ไฟล์สำรองต่อจากนี้เปิดด้วยกุญแจนี้ได้".into(),
                        DiskFor::Encrypt => "พร้อมแล้ว กด เริ่มเครื่องใหม่ ตอนเปิดเครื่องใส่รหัสผ่านที่ตั้งไว้ แล้วการเข้ารหัสจะทำระหว่างที่ใช้เครื่อง".into(),
                        DiskFor::Decrypt => "เริ่มถอดการเข้ารหัสแล้ว ใช้เครื่องต่อได้".into(),
                        DiskFor::NewKey => "เปลี่ยนกุญแจกู้คืนแล้ว กุญแจเก่าเปิดดิสก์ไม่ได้อีก".into(),
                    };
                    self.disk_job(DiskJob::State, vec![]);
                }
                (DiskJob::Cancel, Ok(_)) => {
                    self.disk.note = "ยกเลิกแล้ว ดิสก์ยังไม่เข้ารหัส".into();
                    self.disk_job(DiskJob::State, vec![]);
                }
                (DiskJob::State, Err(e)) => eprintln!("phai-display: disk-state: {e}"),
                (j, Err(e)) => {
                    eprintln!("phai-display: disk: {}", e.split(" | ").next().unwrap_or(&e));
                    self.disk.note = thai(&e);
                    // a refused password: asked again; any other: back to the start
                    if !matches!(j, DiskJob::Go(_)) || !e.contains("password") {
                        if !matches!(j, DiskJob::Save) {
                            self.disk.step = DiskStep::Start;
                            self.disk_key(None);
                        }
                    }
                }
            }
            self.cp_fill();
            self.full = true;
        }

        /// Whether the person may join or leave an office: the machine's owners only (group wheel,
        /// as for every change to the machine), never an office person; with no one signed in (a
        /// live CD's installer) the machine is the person's.
        fn office_may(&self) -> bool {
            match &self.person {
                None => true,
                Some(a) => !account::is_office(a) && account::is_owner(&std::fs::read_to_string("/etc/group").unwrap_or_default(), &a.name),
            }
        }

        /// Xwayland started for an X program knocking on the display's sockets: its Wayland end
        /// becomes a client, its window manager's connection is set up on a thread (it answers only
        /// once Xwayland has its Wayland globals, which this loop gives).
        fn x_start(&mut self) {
            let Some(s) = &self.x_sockets else { return };
            if !phai_display::xwayland::may_start(&self.x_starts, Instant::now()) {
                // a crash loop: the knock is turned away (the program sees no display) until a minute has passed
                for fd in phai_display::xwayland::knocked(s) {
                    // SAFETY: accept(2) on our own listening socket; the connection is closed at once
                    let c = unsafe { accept(fd, std::ptr::null_mut(), std::ptr::null_mut()) };
                    if c >= 0 {
                        unsafe { close(c) };
                    }
                }
                return;
            }
            self.x_starts.retain(|t| t.elapsed() < Duration::from_secs(60));
            self.x_starts.push(Instant::now());
            let cmd = self.command_as(XWAYLAND, false);
            let st = match phai_display::xwayland::start(s, cmd) {
                Ok(st) => st,
                Err(e) => {
                    eprintln!("phai-display: {XWAYLAND}: {e}; X programs get no display");
                    self.x_sockets = None;
                    return;
                }
            };
            eprintln!("phai-display: Xwayland started ({}) on :{}", st.child.id(), s.display);
            let scr = self.wl_screen();
            let id = self.next_client;
            self.next_client += 1;
            let mut c = Client::with(st.wayland, scr, Some(self.keymap));
            self.opening(&mut c);
            self.clients.insert(id, c);
            let fd = st.wm.as_raw_fd();
            let (tx, rx) = std::sync::mpsc::channel();
            let wm = st.wm;
            // the setup waits for Xwayland, which answers once this loop has answered it as a
            // Wayland program: so on a thread (phai-x11 makes the socket non-blocking after it)
            // what a Wayland program has on the clipboard, offered to X from the start: an X program
            // that pastes as soon as it runs (and so starts Xwayland) finds it there, but for
            // the moments the window manager takes to start
            let offered = self.selection.as_ref().map(|s| s.2.clone());
            let init = st.init;
            std::thread::spawn(move || {
                // an initialization client of Xwayland's (-initfd) while the window manager and
                // the clipboard start: X programs wait until it leaves
                let held = init.and_then(|(l, a)| {
                    let s = UnixStream::connect_addr(&a).ok();
                    drop(l);
                    s.and_then(|s| phai_x11::Conn::setup(s).ok())
                });
                let r = x_setup(wm, offered);
                drop(held);
                let _ = tx.send(r);
            });
            self.x_run = Some(XRun { child: st.child, client: id, fd, wm: None, ready: Some(rx), windows: HashMap::new(), next_id: 0, focused: None, count_seq: None, counted: Instant::now(), clients: 1, idle_since: None, clip: None, fetch_to: HashMap::new(), answers: std::sync::mpsc::channel() });
        }

        /// Xwayland gone: its windows with it, its process reaped, the sockets waited on again.
        fn x_stop(&mut self, why: &str) {
            let Some(mut x) = self.x_run.take() else { return };
            if self.selection.as_ref().is_some_and(|s| s.0 == X_CLIP) {
                self.selection = None;
                self.offer_clipboard();
            }
            eprintln!("phai-display: Xwayland ended ({why})");
            let _ = x.child.kill();
            let _ = x.child.wait();
            if self.clients.remove(&x.client).is_some() {
                self.client_gone(x.client);
            }
        }

        /// The window manager's connection read: X's events turned into Phai's windows and menus.
        fn x_read(&mut self) {
            let Some(x) = self.x_run.as_mut() else { return };
            let Some((conn, wm)) = x.wm.as_mut() else { return };
            let evs = match conn.read_events() {
                Ok(e) => e,
                Err(e) => {
                    let why = format!("the window manager's connection: {e:?}");
                    self.x_stop(&why);
                    return;
                }
            };
            let mut out = vec![];
            let mut clips = vec![];
            for e in &evs {
                // the clients counted: phai-display's own question, not the window manager's
                if let phai_x11::Event::Reply { seq, reply: phai_x11::Reply::Clients { bases } } = e {
                    if Some(*seq) == x.count_seq {
                        x.count_seq = None;
                        x.clients = phai_display::xwayland::programs(bases, conn.info().resource_id_base);
                        if x.clients > 0 {
                            x.idle_since = None;
                        } else if x.idle_since.is_none() {
                            x.idle_since = Some(Instant::now());
                        }
                        continue;
                    }
                }
                out.extend(wm.handle(conn, e));
                if let Some(c) = x.clip.as_mut() {
                    clips.extend(c.handle(conn, e));
                }
            }
            if !evs.is_empty() {
                wm.client_list(conn);
            }
            let _ = conn.flush();
            for e in out {
                self.x_event(e);
            }
            for e in clips {
                self.x_clip(e);
            }
        }

        /// One thing the window manager said of an X window.
        fn x_event(&mut self, e: phai_x11::WmEvent) {
            use phai_x11::WmEvent as E;
            let Some(k) = self.x_run.as_ref().map(|x| x.client) else { return };
            // the log: a window's life (not its moves, titles or hints)
            if matches!(e, E::New { .. } | E::Surface { .. } | E::Map { .. } | E::Unmap { .. } | E::Destroy { .. }) {
                eprintln!("phai-display: X {e:?}");
            }
            macro_rules! xw {
                ($w:expr) => {
                    self.x_run.as_mut().and_then(|x| x.windows.get_mut(&$w))
                };
            }
            match e {
                E::New { window, override_redirect, x: wx, y, w, h } => {
                    let Some(x) = self.x_run.as_mut() else { return };
                    // a bounded count: a program making windows without end is not followed past it
                    if x.windows.len() < 4096 {
                        x.windows.insert(window, XWin { override_redirect, geo: (wx as i32, y as i32, w as i32, h as i32), ..Default::default() });
                    }
                }
                E::Surface { window, surface } => {
                    if let Some(w) = xw!(window) {
                        w.surface = Some(surface);
                    }
                    self.x_show(window);
                }
                E::Map { window } => {
                    if let Some(w) = xw!(window) {
                        w.mapped = true;
                    }
                    self.x_show(window);
                }
                E::Unmap { window } => {
                    if let Some(w) = xw!(window) {
                        w.mapped = false;
                    }
                    self.x_hide(window);
                }
                E::Destroy { window } => {
                    self.x_hide(window);
                    if let Some(x) = self.x_run.as_mut() {
                        x.windows.remove(&window);
                        if x.focused == Some(window) {
                            x.focused = None;
                        }
                    }
                }
                E::Configure { window, x: wx, y, w, h } => {
                    let shown = xw!(window).filter(|w| !w.override_redirect).and_then(|w| w.shown);
                    let large = shown.and_then(|t| self.index((k, t))).is_some_and(|i| self.wins[i].full || self.wins[i].saved.is_some());
                    let Some(xw) = xw!(window) else { return };
                    // one that fills the screen asked a size of its own before it was told: told where it is again
                    if large && xw.told.is_some() {
                        xw.told = None;
                        return;
                    }
                    xw.geo = (wx as i32, y as i32, w as i32, h as i32);
                    // a menu moved: its popup follows
                    if xw.override_redirect && xw.shown.is_some() {
                        self.x_hide(window);
                        self.x_show(window);
                    }
                }
                // a menu that became one after it was made (Tk's)
                E::OverrideRedirect { window, on } => {
                    self.x_hide(window);
                    if let Some(xw) = xw!(window) {
                        xw.override_redirect = on;
                    }
                    self.x_show(window);
                }
                E::Title { window, title } => {
                    let Some(xw) = xw!(window) else { return };
                    xw.title = title.clone();
                    let shown = xw.shown;
                    if let (Some(t), Some(c)) = (shown, self.clients.get_mut(&k)) {
                        if let Some(win) = c.windows.iter_mut().find(|w| w.toplevel == t) {
                            win.title = title;
                            c.changed = true;
                        }
                    }
                }
                E::Class { window, class, .. } => {
                    let Some(xw) = xw!(window) else { return };
                    xw.class = class.clone();
                    let shown = xw.shown;
                    if let (Some(t), Some(c)) = (shown, self.clients.get_mut(&k)) {
                        if let Some(win) = c.windows.iter_mut().find(|w| w.toplevel == t) {
                            win.app_id = class;
                        }
                    }
                }
                E::Transient { window, parent } => {
                    if let Some(xw) = xw!(window) {
                        xw.transient = parent;
                        let shown = xw.shown;
                        let over = self.x_run.as_ref().and_then(|x| x.windows.get(&parent?)?.shown).unwrap_or(0);
                        if let Some(win) = self.clients.get_mut(&k).and_then(|c| c.windows.iter_mut().find(|w| Some(w.toplevel) == shown)) {
                            (win.child, win.parent) = (parent.is_some(), over);
                        }
                    }
                }
                E::Fullscreen { window, on } => self.x_ask(window, Ask::Fullscreen(on)),
                E::Maximize { window, on } => self.x_ask(window, Ask::Maximize(on)),
                E::Minimize { window } => self.x_ask(window, Ask::Minimize),
                E::MoveResize { window, edge } => {
                    // _NET_WM_MOVERESIZE's edges (EWMH: 0 top-left, clockwise to 7 left; 8 move) as xdg's
                    let a = match edge {
                        None | Some(8) => Ask::Move,
                        Some(e) => Ask::Resize([5, 1, 9, 8, 10, 2, 6, 4].get(e as usize).copied().unwrap_or(10)),
                    };
                    self.x_ask(window, a);
                }
                E::Activate { window } => {
                    let shown = xw!(window).and_then(|w| w.shown);
                    if let Some(t) = shown {
                        if let Some(i) = self.index((k, t)) {
                            self.wins[i].minimized = false;
                        }
                        self.set_focus(Some((k, t)));
                    }
                }
                _ => {}
            }
            self.full = true;
        }

        /// A request of an X window carried out as a Wayland window's.
        fn x_ask(&mut self, window: u32, a: Ask) {
            let Some(x) = &self.x_run else { return };
            let Some(t) = x.windows.get(&window).and_then(|w| w.shown) else { return };
            let k = x.client;
            if let Some(c) = self.clients.get_mut(&k) {
                c.asks.push((t, a));
            }
        }

        /// An X window shown once it is mapped and has its surface: a window with Phai's frame, or a
        /// menu (override-redirect) over the X window it belongs to.
        fn x_show(&mut self, window: u32) {
            let Some(x) = self.x_run.as_mut() else { return };
            let k = x.client;
            let Some(xw) = x.windows.get(&window) else { return };
            let (Some(surface), true, None) = (xw.surface, xw.mapped, xw.shown) else { return };
            let id = phai_wayland::server::MADE_UP + x.next_id;
            x.next_id = (x.next_id + 1) % 0x0FFF_FFFF;
            if !xw.override_redirect {
                let win = phai_wayland::server::Window { toplevel: id, surface, title: xw.title.clone(), app_id: xw.class.clone(), geometry: None, framed: true, child: xw.transient.is_some(), parent: xw.transient.and_then(|t| x.windows.get(&t)?.shown).unwrap_or(0), ..Default::default() };
                if let Some(c) = self.clients.get_mut(&k) {
                    c.windows.push(win);
                    c.changed = true;
                }
                if let Some(xw) = x.windows.get_mut(&window) {
                    xw.shown = Some(id);
                }
                return;
            }
            // a menu: over the X window it is for (its transient, else the one with the keyboard,
            // else the last shown), placed where X has it relative to where that window is
            let (gx, gy, gw, gh) = xw.geo;
            let owner = xw.transient.filter(|t| x.windows.get(t).is_some_and(|w| w.shown.is_some() && !w.override_redirect)).or(x.focused).or_else(|| x.windows.iter().filter(|(_, w)| w.shown.is_some() && !w.override_redirect).map(|(k, _)| *k).max());
            let Some(parent) = owner.and_then(|o| x.windows.get(&o)) else { return };
            let (Some(psurf), Some(pgeo)) = (parent.surface, parent.told.or(Some(parent.geo))) else { return };
            let pop = phai_wayland::server::PopupView { popup: id, surface, parent: psurf, x: gx - pgeo.0, y: gy - pgeo.1, w: gw, h: gh, geometry: None, grab: false };
            if let Some(c) = self.clients.get_mut(&k) {
                c.popups.push(pop);
            }
            if let Some(xw) = x.windows.get_mut(&window) {
                xw.shown = Some(id);
            }
        }

        /// An X window no longer shown (unmapped or gone).
        fn x_hide(&mut self, window: u32) {
            let Some(x) = self.x_run.as_mut() else { return };
            let k = x.client;
            let Some(id) = x.windows.get_mut(&window).and_then(|w| w.shown.take()) else { return };
            if let Some(w) = x.windows.get_mut(&window) {
                (w.told, w.state) = (None, None);
            }
            if let Some(c) = self.clients.get_mut(&k) {
                c.windows.retain(|w| w.toplevel != id);
                c.popups.retain(|p| p.popup != id);
                c.changed = true;
            }
        }

        /// Each loop: the window manager's thread answered; X told where its windows are shown (a
        /// menu is placed by the program from where X has its window); the keyboard's window told;
        /// what phai-display asked of X windows (a size, a close) carried out.
        fn x_tick(&mut self) {
            let Some(x) = self.x_run.as_mut() else { return };
            let mut ready = false;
            let mut early = (vec![], vec![]);
            if let Some(rx) = &x.ready {
                match rx.try_recv() {
                    Ok(Ok((c, w, clip, wm_evs, clip_evs))) => {
                        eprintln!("phai-display: Xwayland's window manager ready");
                        x.clip = clip;
                        x.wm = Some((c, w));
                        early = (wm_evs, clip_evs);
                        x.ready = None;
                        ready = true;
                    }
                    Ok(Err(e)) => {
                        let why = format!("the window manager could not start: {e}");
                        self.x_stop(&why);
                        return;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.x_stop("the window manager's thread ended");
                        return;
                    }
                }
            }
            if ready {
                // what came while the window manager started, told now
                for e in early.0 {
                    self.x_event(e);
                }
                for e in early.1 {
                    self.x_clip(e);
                }
                // what a Wayland program put on the clipboard since, offered to X too
                self.x_offer();
            }
            let Some(x) = self.x_run.as_mut() else { return };
            if let Ok(Some(st)) = x.child.try_wait() {
                let why = format!("Xwayland exited ({st})");
                self.x_stop(&why);
                return;
            }
            let Some(x) = self.x_run.as_ref() else { return };
            if x.wm.is_none() {
                return;
            }
            // no X program for a while: Xwayland ended (it costs memory); the sockets wait again
            if phai_display::xwayland::idle_enough(x.clients, x.idle_since, Instant::now()) {
                self.x_stop("no X program left");
                return;
            }
            let k = x.client;
            let asked: Vec<phai_wayland::server::MadeUp> = self.clients.get_mut(&k).map(|c| std::mem::take(&mut c.made_up)).unwrap_or_default();
            // where each shown X window is now, and its size asked
            let mut place: Vec<(u32, (i32, i32, i32, i32))> = vec![];
            let mut close: Vec<u32> = vec![];
            let mut state: Vec<(u32, (bool, bool, bool))> = vec![];
            for (&xid, xw) in &x.windows {
                let Some(t) = xw.shown.filter(|_| !xw.override_redirect) else { continue };
                let Some(i) = self.index((k, t)) else { continue };
                let w = &self.wins[i];
                let is = (w.full, if w.full { w.full_max } else { w.saved.is_some() }, w.minimized);
                if w.placed && xw.state != Some(is) {
                    state.push((xid, is));
                }
                let Some((r, _)) = self.content(&self.wins[i]) else { continue };
                // the size X has, never its picture's: a program still drawing the size it was told would be put back
                // to the one before, and grow by itself at the next change of the window in front (seen 2026-12-30)
                let mut want = (r.x, r.y, xw.geo.2, xw.geo.3);
                for a in &asked {
                    match a {
                        phai_wayland::server::MadeUp::Configure(id, w, h, _) if *id == t && *w > 0 && *h > 0 => want = (r.x, r.y, *w, *h),
                        phai_wayland::server::MadeUp::Close(id) if *id == t => close.push(xid),
                        _ => {}
                    }
                }
                if xw.told != Some(want) {
                    place.push((xid, want));
                }
            }
            let focus = self.focus.and_then(|(fk, ft)| (fk == k).then(|| x.windows.iter().find(|(_, w)| w.shown == Some(ft)).map(|(id, _)| *id)).flatten());
            let Some(x) = self.x_run.as_mut() else { return };
            let Some((conn, wm)) = x.wm.as_mut() else { return };
            // the state before the size: a program told only the size asks for its own back (GTK 3, 2026-12-30)
            for (xid, is) in state {
                wm.set_state(conn, xid, is.0, is.1, is.2);
                if let Some(w) = x.windows.get_mut(&xid) {
                    w.state = Some(is);
                }
            }
            for (xid, (px, py, pw, ph)) in place {
                wm.configure(conn, xid, px.clamp(-32768, 32767) as i16, py.clamp(-32768, 32767) as i16, pw.clamp(1, 32767) as u16, ph.clamp(1, 32767) as u16);
                if let Some(w) = x.windows.get_mut(&xid) {
                    w.told = Some((px, py, pw, ph));
                    (w.geo.2, w.geo.3) = (pw, ph);
                }
            }
            for xid in close {
                wm.close(conn, xid);
            }
            // the clipboard's own timers, and a Wayland source's bytes that came for an X request
            let mut clips = vec![];
            if let Some(c) = x.clip.as_mut() {
                clips.extend(c.tick(conn, Instant::now()));
                while let Ok((id, bytes)) = x.answers.1.try_recv() {
                    match bytes {
                        Some(b) => c.answer(conn, id, b),
                        None => c.refuse(conn, id),
                    };
                }
            }
            if x.count_seq.is_none() && x.counted.elapsed() >= phai_display::xwayland::COUNT_EVERY {
                if let Some(op) = wm.xres_opcode() {
                    x.count_seq = Some(conn.xres_query_clients(op));
                    x.counted = Instant::now();
                }
            }
            if focus != x.focused {
                wm.focus(conn, focus);
                if let Some(f) = focus {
                    wm.raise(conn, f);
                }
                x.focused = focus;
            }
            let _ = conn.flush();
            for e in clips {
                self.x_clip(e);
            }
        }

        /// What the Wayland side has on the clipboard offered to X programs (or the X side's
        /// cleared when nothing is): called when a Wayland program sets or clears it, and when
        /// Xwayland's window manager becomes ready.
        fn x_offer(&mut self) {
            let wayland = self.selection.as_ref().filter(|s| s.0 != X_CLIP).map(|s| s.2.clone());
            let x_owns = self.selection.as_ref().is_some_and(|s| s.0 == X_CLIP);
            let Some(x) = self.x_run.as_mut() else { return };
            let (Some((conn, _)), Some(c)) = (x.wm.as_mut(), x.clip.as_mut()) else { return };
            match wayland {
                Some(m) => c.offer(conn, phai_x11::Selection::Clipboard, &m),
                // an X program's own clipboard stays its own
                None if !x_owns => c.clear(conn, phai_x11::Selection::Clipboard),
                None => {}
            }
            let _ = conn.flush();
        }

        /// What the clipboard bridge said.
        fn x_clip(&mut self, e: phai_x11::ClipEvent) {
            use phai_x11::ClipEvent as C;
            match &e {
                C::Data { fetch_id, bytes } => eprintln!("phai-display: X clipboard: fetch {fetch_id}: {} bytes", bytes.len()),
                other => eprintln!("phai-display: X clipboard: {other:?}"),
            }
            match e {
                // an X program pastes what a Wayland program copied: its source writes into a pipe,
                // read on a thread (never the display's own), the bytes answered from x_tick
                C::Wanted { request_id, selection, mime } => {
                    let Some(x) = self.x_run.as_ref() else { return };
                    let tx = x.answers.0.clone();
                    let source = self.selection.clone().filter(|s| s.0 != X_CLIP && selection == phai_x11::Selection::Clipboard);
                    let Some((owner, src, _)) = source else {
                        let _ = tx.send((request_id, None));
                        return;
                    };
                    if owner == OWN_CLIP {
                        let _ = tx.send((request_id, Some(self.own_clip.as_bytes().to_vec())));
                        return;
                    }
                    let Ok((reader, writer)) = std::io::pipe() else {
                        let _ = tx.send((request_id, None));
                        return;
                    };
                    if let Some(oc) = self.clients.get_mut(&owner) {
                        let _ = oc.source_send(src, &mime, writer.as_raw_fd());
                    }
                    drop(writer);
                    std::thread::spawn(move || {
                        let _ = tx.send((request_id, read_bounded(reader)));
                    });
                }
                // an X program copied: Wayland programs are offered what it has
                C::XOwns { selection: phai_x11::Selection::Clipboard, mime_types } => {
                    if let Some((old, src, _)) = self.selection.take() {
                        if let Some(oc) = self.clients.get_mut(&old) {
                            let _ = oc.source_cancelled(src);
                        }
                    }
                    self.selection = Some((X_CLIP, 0, mime_types.into_iter().take(64).collect()));
                    self.offer_clipboard();
                }
                C::XCleared { selection: phai_x11::Selection::Clipboard } => {
                    if self.selection.as_ref().is_some_and(|s| s.0 == X_CLIP) {
                        self.selection = None;
                        self.offer_clipboard();
                    }
                }
                // an X owner's bytes for a Wayland program that pastes: written on a thread (a
                // program slow to read never holds the display)
                C::Data { fetch_id, bytes } => {
                    if let Some(f) = self.x_run.as_mut().and_then(|x| x.fetch_to.remove(&fetch_id)) {
                        std::thread::spawn(move || {
                            use std::io::Write;
                            let mut f = f;
                            let _ = f.write_all(&bytes);
                        });
                    }
                }
                C::Failed { fetch_id } => {
                    if let Some(x) = self.x_run.as_mut() {
                        x.fetch_to.remove(&fetch_id);
                    }
                }
                _ => {}
            }
        }

        /// A request to Bluetooth's owner (answered in bt_tick).
        fn bt_send(&mut self, line: String) {
            match &self.bt {
                Some(l) => {
                    let _ = l.tx.send(line);
                }
                None => self.bt_note = "บริการบลูทูธยังไม่เริ่ม".into(),
            }
        }

        /// A device's name as the page shows it.
        /// บลูทูธ's page opened: devices looked for while it shows (stopped when it closes).
        fn bt_look(&mut self) {
            self.bt_note.clear();
            if let Some(i) = self.bt_adapters.iter().find(|a| a.power).map(|a| a.index).filter(|_| self.bt_scanning.is_none()) {
                self.bt_send(format!("scan on hci{i}"));
                self.bt_scanning = Some(i);
            }
        }

        fn bt_name(&self, i: u16, a: phai_bluetooth::Address) -> String {
            self.bt_devices.iter().find(|d| d.index == i && d.address == a).map(|d| d.label_th()).unwrap_or_else(|| a.to_string())
        }

        /// What Bluetooth's owner said taken in; the page opened for a device asking to pair; the
        /// look for devices stopped when the page is no longer open.
        fn bt_tick(&mut self) {
            use phai_bluetooth::client::EventLine as E;
            use phai_display::bt::Msg;
            let Some(link) = &self.bt else { return };
            let msgs: Vec<Msg> = link.rx.try_iter().take(500).collect();
            let open = self.cp_view.page == 12 && self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN));
            // A page left open would have the radio look for hours (the Dell, 2026-12-29: 4,988 times), and Wi-Fi shares it.
            let long = self.bt_scanning.is_some() && self.bt_since.get_or_insert_with(Instant::now).elapsed() >= BT_LOOK;
            if !open || long {
                if let Some(i) = self.bt_scanning.take() {
                    self.bt_send(format!("scan off hci{i}"));
                }
            }
            if self.bt_scanning.is_none() {
                self.bt_since = None;
            }
            if msgs.is_empty() {
                return;
            }
            let status = |s: u8| match s {
                0x05 => "อุปกรณ์ไม่ยอมรับ (รหัสหรือเลขไม่ตรง)".to_string(),
                0x04 => "อุปกรณ์ไม่ตอบ (อยู่ไกลไป หรือไม่ได้อยู่ในโหมดจับคู่)".to_string(),
                0x0b => "อุปกรณ์นี้จับคู่อยู่แล้ว".to_string(),
                0x08 => "อุปกรณ์ไม่ตอบทันเวลา".to_string(),
                0x0a => "บลูทูธยุ่งอยู่ ลองใหม่อีกครั้ง".to_string(),
                0x0f => "บลูทูธปิดอยู่".to_string(),
                0x11 => "ยกเลิกแล้ว".to_string(),
                0x12 | 0x14 => "บลูทูธถูกปิดด้วยสวิตช์หรือโหมดเครื่องบิน".to_string(),
                s => format!("รหัส 0x{s:02x}"),
            };
            for m in msgs {
                match m {
                    Msg::Up(r) => {
                        if r.is_ok() {
                            self.bt_note.clear();
                        } else {
                            self.bt_adapters.clear();
                            self.bt_devices.clear();
                            self.bt_ask = None;
                        }
                        self.bt_up = Some(r);
                    }
                    Msg::Lists(a, d) => {
                        // the page was opened before the adapter was known: look now
                        if open && self.bt_scanning.is_none() && self.bt_adapters.is_empty() {
                            if let Some(x) = a.iter().find(|x| x.power) {
                                let i = x.index;
                                self.bt_send(format!("scan on hci{i}"));
                                self.bt_scanning = Some(i);
                            }
                        }
                        self.bt_adapters = a;
                        self.bt_devices = d;
                    }
                    Msg::Event(e) => match e {
                        E::Request(i, a, ask) => {
                            self.bt_ask = Some((i, a, ask));
                            self.bt_note.clear();
                            // a device asking: the page shows the question
                            if !open {
                                self.cp_view.page = 12;
                                self.open_settings();
                            }
                        }
                        E::RequestClosed(_, a) => {
                            if self.bt_ask.as_ref().is_some_and(|q| q.1 == a) {
                                self.bt_ask = None;
                            }
                        }
                        E::Paired(i, a) => {
                            self.bt_ask = None;
                            self.bt_note = format!("จับคู่กับ {} แล้ว", self.bt_name(i, a));
                        }
                        E::PairFailed(i, a, s) => {
                            self.bt_ask = None;
                            self.bt_note = format!("จับคู่กับ {} ไม่สำเร็จ: {}", self.bt_name(i, a), status(s));
                        }
                        E::ConnectFailed(i, a, s) => self.bt_note = format!("เชื่อมต่อ {} ไม่ได้: {}", self.bt_name(i, a), status(s)),
                        E::Failed(_, what, s) => self.bt_note = format!("{} ไม่สำเร็จ: {}", phai_display::control_panel::bt_action_th(&what), status(s)),
                        E::KeysNotSaved(i, a, why) => self.toast(format!("จับคู่กับ {} แล้ว แต่บันทึกกุญแจไม่ได้ ({why}) เปิดเครื่องใหม่จะต้องจับคู่อีกครั้ง", self.bt_name(i, a))),
                        E::InputFailed(i, a, why) => self.bt_note = format!("{} ใช้งานไม่ได้: {why}", self.bt_name(i, a)),
                        E::PairingLost(i, a) => self.bt_note = format!("{} ลืมการจับคู่แล้ว เลิกจับคู่แล้วจับคู่ใหม่", self.bt_name(i, a)),
                        _ => {}
                    },
                    Msg::Answer(req, Err((code, words))) => {
                        // the look for devices refused is said once, not each time the page opens
                        let what = phai_display::control_panel::bt_action_th(req.split(' ').next().unwrap_or(""));
                        self.bt_note = format!("{what} ไม่สำเร็จ: {}", phai_bluetooth::client::error_thai(&code, &words));
                        if req.starts_with("scan on") {
                            self.bt_scanning = None;
                        }
                    }
                    Msg::Answer(req, Ok(())) => {
                        let verb = req.split(' ').next().unwrap_or("");
                        match verb {
                            "power" => self.bt_note.clear(),
                            "forget" => self.bt_note = "เลิกจับคู่แล้ว".into(),
                            "disconnect" if self.bt_ask.is_none() => self.bt_note = "ตัดการเชื่อมต่อแล้ว".into(),
                            "connect" => self.bt_note = "กำลังเชื่อมต่อ... (อุปกรณ์ต้องเปิดอยู่ใกล้ๆ)".into(),
                            _ => {}
                        }
                    }
                }
            }
            if self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN)) && self.cp_view.page == 12 {
                self.cp_fill();
                self.full = true;
            }
        }

        /// The printers kept for the next start.
        fn print_save(&mut self) {
            let f = phai_print::printers::FILE;
            if let Err(e) = std::fs::create_dir_all("/etc/phai").and_then(|_| std::fs::write(f, self.printers.to_text())) {
                eprintln!("phai-display: {f}: {e}");
                self.toast(format!("บันทึกรายการเครื่องพิมพ์ไม่ได้ ({e})"));
            }
        }

        /// The printers on the LAN looked for (DNS-SD, 3 s), on a thread.
        fn print_find(&mut self) {
            if !self.print_busy.insert("find".into()) {
                return;
            }
            self.print_note = "กำลังค้นหาเครื่องพิมพ์ในเครือข่าย...".into();
            let tx = self.print_ch.0.clone();
            std::thread::spawn(move || {
                let r = phai_print::printers::find(Duration::from_secs(3)).map_err(|e| e.to_string());
                let _ = tx.send(PrintAns::Found(r));
            });
        }

        /// What a printer says of itself, and its jobs, asked on a thread (one at a time each).
        fn print_ask(&mut self, uri: String) {
            self.print_asked = Instant::now();
            if !self.print_busy.insert(format!("ask {uri}")) {
                return;
            }
            let tx = self.print_ch.0.clone();
            std::thread::spawn(move || {
                let s = print_status(&uri);
                let j = if s.is_ok() {
                    phai_print::send(&uri, &phai_print::printers::jobs_request(&uri, 2)).and_then(|m| if m.ok() { Ok(phai_print::printers::jobs_from(&m)) } else { Err(format!("status 0x{:04x}", m.code)) })
                } else {
                    Ok(vec![])
                };
                let _ = tx.send(PrintAns::Said(uri, s, j));
            });
        }

        /// A printer added by its address: asked first, so only one that answers is added.
        fn print_add(&mut self, uri: String) {
            if !self.print_busy.insert("add".into()) {
                return;
            }
            self.print_note = format!("กำลังถามเครื่องพิมพ์ที่ {uri}...");
            self.cp_fill();
            let tx = self.print_ch.0.clone();
            std::thread::spawn(move || {
                let s = print_status(&uri);
                let mut p = phai_print::printers::Printer::new(&uri, &uri);
                p.by_hand = true;
                let _ = tx.send(PrintAns::Added(p, s));
            });
        }

        /// The Thai test page printed on a printer with its choices: asked first (what it takes,
        /// its resolution), drawn on its paper, sent as PWG Raster.
        fn print_test(&mut self, uri: String) {
            let Some(p) = self.printers.find(&uri).cloned() else { return };
            if !self.print_busy.insert(format!("test {uri}")) {
                return;
            }
            self.print_note = format!("กำลังส่งหน้าทดสอบไปที่ {}...", p.name);
            self.cp_fill();
            let tx = self.print_ch.0.clone();
            std::thread::spawn(move || {
                let r = print_status(&uri).and_then(|st| {
                    if !st.raster {
                        return Err("เครื่องนี้ไม่รับ PWG Raster (แบบที่ไผ่ส่ง) จึงยังพิมพ์ไม่ได้".to_string());
                    }
                    let fonts: Vec<phai_font::Font> = [phai_display::NOTO, phai_display::PLEX].iter().filter_map(|b| phai_font::Font::parse(b.to_vec()).ok()).collect();
                    let refs: Vec<&phai_font::Font> = fonts.iter().collect();
                    // its paper when it takes it and its size is known; else A4
                    let paper = Some(p.paper.clone()).filter(|x| st.media.is_empty() || st.media.contains(x)).filter(|x| phai_print::printers::paper_size(x).is_some()).unwrap_or_else(|| phai_print::printers::A4.to_string());
                    let size = phai_print::printers::paper_size(&paper).unwrap_or((2100, 2970));
                    let page = phai_print::test_page_on(st.dpi(), &p.name, &refs, size);
                    let doc = phai_print::raster::document(&[page], &paper);
                    let mut chosen = p.clone();
                    chosen.paper = paper;
                    let m = phai_print::send(&uri, &phai_print::printers::print_request(&uri, 3, "หน้าทดสอบของไผ่", &chosen, &st, doc))?;
                    if !m.ok() {
                        return Err(format!("เครื่องไม่รับงาน (status 0x{:04x})", m.code));
                    }
                    Ok(m.attr("job-id").and_then(|a| a.int()).unwrap_or(0))
                });
                let _ = tx.send(PrintAns::Printed(uri, r));
            });
        }

        /// The printing threads' answers taken in; the open page's printer asked again every 5 s
        /// (its state, ink and jobs change while it prints).
        fn print_tick(&mut self) {
            let mut changed = false;
            let mut pick = None;
            while let Ok(a) = self.print_ch.1.try_recv() {
                changed = true;
                let why = |e: &str| phai_display::control_panel::print_error(e);
                match a {
                    PrintAns::Found(r) => {
                        self.print_busy.remove("find");
                        self.print_note = match r {
                            Ok(list) => {
                                let n = list.len();
                                let new = list.iter().filter(|p| self.printers.find(&p.uri).is_none()).count();
                                for p in list {
                                    self.printers.add(p);
                                }
                                if new > 0 {
                                    self.print_save();
                                }
                                match (n, new) {
                                    (0, _) => "ไม่พบเครื่องพิมพ์ในเครือข่ายนี้ ถ้ามันอยู่อีกเครือข่าย พิมพ์ที่อยู่ของมันแล้วกด เพิ่มตามที่อยู่".into(),
                                    (n, 0) => format!("พบเครื่องพิมพ์ {n} เครื่อง ทุกเครื่องอยู่ในรายการแล้ว"),
                                    (n, new) => format!("พบเครื่องพิมพ์ {n} เครื่อง เพิ่มเข้ารายการ {new} เครื่อง"),
                                }
                            }
                            Err(e) => format!("ค้นหาในเครือข่ายไม่ได้ ({e})"),
                        };
                    }
                    PrintAns::Said(uri, s, j) => {
                        self.print_busy.remove(&format!("ask {uri}"));
                        if let (Ok(st), Some(p)) = (&s, self.printers.find_mut(&uri)) {
                            if p.location.is_empty() && !st.location.is_empty() {
                                p.location = st.location.clone();
                            }
                        }
                        if phai_display::control_panel::chosen_printer(&self.cp).as_deref() == Some(uri.as_str()) {
                            self.printer_jobs = j.unwrap_or_default();
                            self.printer_status = Some((uri, s.map_err(|e| why(&e))));
                        }
                    }
                    PrintAns::Added(mut p, r) => {
                        self.print_busy.remove("add");
                        match r {
                            Ok(st) => {
                                if !st.model.is_empty() {
                                    p.name = st.model.clone();
                                }
                                p.location = st.location.clone();
                                // its own paper when it does not take A4
                                if !st.media.is_empty() && !st.media.iter().any(|m| m == phai_print::printers::A4) && !st.media_default.is_empty() {
                                    p.paper = st.media_default.clone();
                                }
                                if self.printers.add(p.clone()) {
                                    self.print_save();
                                    self.print_note = format!("เพิ่ม {} แล้ว", p.name);
                                    self.cp.edits.remove("print_addr");
                                    self.printer_status = Some((p.uri.clone(), Ok(st)));
                                    pick = Some(p.uri);
                                } else {
                                    self.print_note = format!("รายการเต็มแล้ว ({} เครื่อง) เอาเครื่องที่ไม่ใช้ออกก่อน", phai_print::printers::MOST);
                                }
                            }
                            Err(e) => self.print_note = format!("ไม่มีเครื่องพิมพ์ตอบที่ {}: {}", p.uri, why(&e)),
                        }
                    }
                    PrintAns::Printed(uri, r) => {
                        self.print_busy.remove(&format!("test {uri}"));
                        let name = self.printers.find(&uri).map(|p| p.name.clone()).unwrap_or(uri.clone());
                        self.print_note = match r {
                            Ok(id) => format!("ส่งหน้าทดสอบไปที่ {name} แล้ว (งาน #{id})"),
                            Err(e) => format!("พิมพ์หน้าทดสอบที่ {name} ไม่ได้: {}", why(&e)),
                        };
                        self.print_asked = Instant::now() - Duration::from_secs(60);
                    }
                    PrintAns::Canceled(uri, id, r) => {
                        self.print_busy.remove(&format!("cancel {id}"));
                        self.print_note = match r {
                            Ok(()) => format!("ยกเลิกงาน #{id} แล้ว"),
                            Err(e) => format!("ยกเลิกงาน #{id} ไม่ได้: {}", why(&e)),
                        };
                        let _ = uri;
                        self.print_asked = Instant::now() - Duration::from_secs(60);
                    }
                }
            }
            let open = self.cp_view.page == 11 && self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN));
            if open && self.print_asked.elapsed() >= Duration::from_secs(5) {
                match phai_display::control_panel::chosen_printer(&self.cp) {
                    Some(u) => self.print_ask(u),
                    None => self.print_asked = Instant::now(),
                }
            }
            if changed {
                self.cp_fill();
                if let Some(u) = pick {
                    if let Some(l) = self.cp.lists.get_mut("printers") {
                        l.chosen = l.rows.iter().position(|r| r.id == u);
                    }
                    self.cp_fill();
                }
                self.full = true;
            }
        }

        /// phaid's answer to ออฟฟิศ, in words people read.
        fn office_tick(&mut self) {
            let Some(rx) = &self.office_rx else { return };
            let (job, r) = match rx.try_recv() {
                Ok(x) => x,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.office_rx = None;
                    return;
                }
            };
            self.office_rx = None;
            let text = |v: &phai_json::Value, k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            self.office_note = match (&job, r) {
                (OfficeJob::Find, Ok(v)) => {
                    self.office_servers = phai_display::control_panel::servers_found(&v);
                    match self.office_servers.len() {
                        0 => "ไม่พบเซิร์ฟเวอร์ในเครือข่ายนี้ ถ้าเซิร์ฟเวอร์อยู่อีกเครือข่าย พิมพ์ที่อยู่ของมันแทน".into(),
                        n => format!("พบเซิร์ฟเวอร์ {n} เครื่อง เลือกเครื่องหนึ่ง แล้วใส่ PIN ที่ขึ้นใน จัดการเซิร์ฟเวอร์ไผ่ > ออฟฟิศ"),
                    }
                }
                (OfficeJob::Join(_), Ok(v)) => {
                    self.cp.edits.remove("office_addr");
                    let gone = text(&v, "replaced");
                    eprintln!("phai-display: joined the office of {}", text(&v, "server"));
                    format!("เข้าร่วมออฟฟิศ {} แล้ว{} คนในออฟฟิศเข้าระบบเครื่องนี้ได้ที่ คนอื่นในออฟฟิศ บนหน้าเข้าระบบ", text(&v, "server"), if gone.is_empty() { String::new() } else { format!(" (ออกจาก {gone} แล้ว)") })
                }
                (OfficeJob::Leave(_), Ok(v)) => {
                    eprintln!("phai-display: left the office of {}", text(&v, "server"));
                    let told = v.get("told").and_then(|x| x.as_bool()) == Some(true);
                    format!("ออกจากออฟฟิศ {} แล้ว{}", text(&v, "server"), if told { "" } else { " · ติดต่อเซิร์ฟเวอร์ไม่ได้ ให้ผู้ดูแลเอาเครื่องนี้ออกที่ จัดการเซิร์ฟเวอร์ไผ่ > ออฟฟิศ" })
                }
                (_, Err(e)) => {
                    eprintln!("phai-display: office: {e}");
                    phai_display::control_panel::office_error(&e)
                }
            };
            if matches!(job, OfficeJob::Leave(_)) {
                self.office_servers.clear();
            }
            self.cp_fill();
            self.full = true;
        }

        fn wifi_tick(&mut self) {
            let open = (self.cp_view.page == 2 && self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN))) || self.quick_open || self.login.as_ref().is_some_and(|l| l.wifi.is_some()) || self.setup_net();
            if let Some(rx) = &self.wifi_rx {
                match rx.try_recv() {
                    Ok(a) => {
                        self.wifi_rx = None;
                        self.wifi_doing = false;
                        if !a.look {
                            self.wifi_note = a.note;
                            self.wifi_noted = Instant::now();
                        } else if self.wifi_noted.elapsed() >= Duration::from_secs(10) {
                            // what was done is said for a while, then the state speaks again
                            self.wifi_note.clear();
                        }
                        self.wifi_seen = Some(a.seen);
                        if let Some(job) = self.wifi_next.take() {
                            self.wifi_ask(job);
                        }
                        if std::mem::take(&mut self.airplane_asked) {
                            self.quick_press(phai_display::quick::Press::Switch(phai_display::quick::Tile::Airplane));
                        }
                        if open {
                            self.wifi_show();
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => (self.wifi_rx, self.wifi_doing) = (None, false),
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
            }
            if let Some(rx) = &self.address_rx {
                let answer = match rx.try_recv() {
                    Ok(a) => Some(a),
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => Some(Err(self.setup.say("ตั้งที่อยู่ไม่สำเร็จ ลองอีกครั้ง", "The address could not be set: try again").into())),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                };
                if let Some(a) = answer {
                    self.address_rx = None;
                    phai_display::setup::address_answered(&mut self.setup, a);
                    self.full = true;
                }
            }
            if open && self.wifi_rx.is_none() && self.wifi_asked.elapsed() >= Duration::from_secs(4) {
                self.wifi_ask(WifiJob::Look);
            }
        }

        /// Writes a file in the person's home, its folder made when missing, with their rights and
        /// never root's (account::as_person); as root only when there is no person.
        fn keep_for_person(&self, f: &std::path::Path, bytes: &[u8]) -> std::io::Result<()> {
            let write = || {
                if let Some(d) = f.parent() {
                    std::fs::create_dir_all(d)?;
                }
                use std::os::unix::fs::OpenOptionsExt;
                let mut out = std::fs::OpenOptions::new().write(true).create(true).truncate(true).custom_flags(O_NONBLOCK).open(f)?;
                if !out.metadata()?.is_file() {
                    return Err(std::io::Error::other("not a file"));
                }
                std::io::Write::write_all(&mut out, bytes)
            };
            match &self.person {
                Some(a) => account::as_person(a, write),
                None => write(),
            }
        }

        /// The Thai layout: the desktop's own typing and every program's keymap.
        fn apply_layout(&mut self, l: u8) {
            let layout = if l == 1 { &phai_input::PATTACHOTE } else { &phai_input::KEDMANEE };
            self.kb.thai = layout;
            let km = phai_input::xkb::keymap(layout);
            if let Ok(fd) = phai_wayland::server::memory_file("phai-keymap", km.as_bytes()) {
                self.keymap = (fd, km.len() as u32);
                for c in self.clients.values_mut() {
                    let _ = c.new_keymap(fd, km.len() as u32);
                }
            }
        }

        /// The cursor to show now: its key (name and frame, or a program's picture) and picture.
        fn cursor_now(&self) -> (String, Option<phai_display::cursor::Cursor>) {
            use phai_display::cursor::Cursor;
            let named = |n: &str| -> (String, Option<Cursor>) {
                let Some(frames) = self.cursors.get(n) else { return (String::new(), None) };
                let f = if frames.len() > 1 { (self.started_at.elapsed().as_millis() / 80) as usize % frames.len() } else { 0 };
                (format!("{n}{f}"), frames.get(f).cloned())
            };
            let busy = self.busy.is_some_and(|t| t.elapsed() < Duration::from_secs(30));
            let idle = if busy { "progress" } else { "default" };
            match self.drag {
                Some(Drag::Move { .. }) => return named("grabbing"),
                Some(Drag::Resize { edges, .. }) => return named(shell::edge_cursor(edges)),
                _ => {}
            }
            let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
            if let Some(l) = self.login.as_ref() {
                return named(if phai_display::login::field(self.w(), self.h(), l).contains(x, y) { "text" } else { idle });
            }
            match self.hit(x, y) {
                Hit::Win(_, Part::Edge(e)) => named(shell::edge_cursor(e)),
                Hit::Win(i, Part::Content) => {
                    let w = &self.wins[i];
                    if w.client != ABOUT {
                        // a shape by its name (cursor-shape-v1), drawn as Phai draws it
                        if let Some(n) = self.clients.get(&w.client).and_then(|c| c.cursor_shape) {
                            return named(if n == "default" { idle } else { n });
                        }
                        // the program's own, if it asked (wl_pointer.set_cursor)
                        match self.clients.get(&w.client).and_then(|c| c.cursor.map(|k| (c, k))) {
                            Some((_, None)) => return ("hidden".into(), Some(Cursor { px: vec![], w: 0, h: 0, hot: (0, 0) })),
                            Some((c, Some((s, hx, hy)))) => {
                                if let Some(p) = c.pictures.get(&s) {
                                    let sum = p.px.iter().step_by(7).fold(0u32, |a, v| a.wrapping_mul(31).wrapping_add(*v));
                                    return (format!("{}:{s}:{}x{}:{sum}", w.client, p.w, p.h), Some(Cursor { px: p.px.clone(), w: p.w, h: p.h, hot: (hx, hy) }));
                                }
                            }
                            None => {}
                        }
                        return named(idle);
                    }
                    // a text field of Phai's own windows
                    let text = self.content(w).is_some_and(|(r, _)| match w.toplevel {
                        SUDO_WIN => phai_display::sudo::controls(r).iter().any(|(b, k)| *k == SudoCtl::Field && b.contains(x, y)),
                        SETUP_WIN => phai_display::setup::controls(r, &self.setup).iter().any(|(b, k)| matches!(k, Ctl::Field(_)) && b.contains(x, y)),
                        // a Studio form: its boxes to type in (edit, textarea, password)
                        SERVER_WIN => phai_display::server_manager_ui::FORM
                            .hit(shell::to_surface(r), &phai_display::server_manager::live(&self.server), x, y)
                            .is_some_and(|c| matches!(c.class, "edit" | "textarea" | "password")),
                        _ => false,
                    });
                    named(if text { "text" } else { idle })
                }
                _ => named(idle),
            }
        }

        /// The side opposite the edge dragged stays in its place ([`Held`]).
        fn hold_side(&mut self) {
            let Some(h) = &self.held else { return };
            let (key, edges, right, bottom, until) = (h.key, h.edges, h.right, h.bottom, h.until);
            let over = until.is_some_and(|t| Instant::now() >= t);
            let Some(i) = self.index(key).filter(|_| !over) else {
                self.held = None;
                return;
            };
            if until.is_none() && !matches!(self.drag, Some(Drag::Resize { .. })) {
                if let Some(h) = self.held.as_mut() {
                    h.until = Some(Instant::now() + Duration::from_millis(500));
                }
            }
            let Some((r, _)) = self.content(&self.wins[i]) else { return };
            let (dx, dy) = (if edges & 4 != 0 { right - r.right() } else { 0 }, if edges & 1 != 0 { bottom - r.bottom() } else { 0 });
            if (dx, dy) != (0, 0) {
                self.wins[i].x += dx;
                self.wins[i].y += dy;
                self.full = true;
            }
        }

        /// When the cursor's picture changed (another shape, a turning frame, a program's own), the
        /// place it was and the place it is are drawn again; busy ends when it has lasted 30 s.
        fn cursor_tick(&mut self) {
            if self.busy.is_some_and(|t| t.elapsed() >= Duration::from_secs(30)) {
                self.busy = None;
            }
            let (key, cur) = self.cursor_now();
            if key != self.drawn_cursor {
                let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
                let mut r = self.drawn_cursor_rect.union(&shell::pointer_rect(x, y));
                if let Some(c) = &cur {
                    r = r.union(&shell::cursor_rect(c, x, y));
                }
                self.damage = self.damage.union(&r);
            }
        }

        /// The program panel opened (from its start: no search, no category, at the top) or closed.
        fn toggle_menu(&mut self) {
            self.toggle_panel(false);
        }

        /// As [`Self::toggle_menu`]; `services`: the Server's other panel, บริการเซิร์ฟเวอร์.
        fn toggle_panel(&mut self, services: bool) {
            let person = self.person.as_ref().map(|a| a.full_name.clone()).unwrap_or_default();
            // the other panel open: this one in its place
            self.menu = match &self.menu {
                Some(l) if phai_display::programs::is_services(l) == services => None,
                _ if services => Some(phai_display::programs::live_services(&person)),
                _ => Some(phai_display::programs::live(&person)),
            };
            self.full = true;
        }

        /// A screen changed (the kernel's hotplug): when no size was chosen, the screen's own.
        fn follow_screen(&mut self) {
            let told = self.hotplug.as_mut().is_some_and(|h| h.happened());
            if told && self.settings.screen.is_none() {
                self.follow_preferred();
            }
            self.second_look(told);
        }

        /// The screen's preferred mode (a VM's window size with virtio-gpu, a monitor's own), if it
        /// is not the size shown now.
        fn follow_preferred(&mut self) {
            let Some(m) = self.screen.modes().ok().and_then(|m| phai_drm::pick_mode(&m)) else { return };
            // as the screen shows it (QEMU's width made a multiple of 8): else set again at every hotplug
            let shown = self.screen.shown(m);
            if (shown.hdisplay as usize, shown.vdisplay as usize) != (self.screen.width, self.screen.height) {
                if let Err(e) = self.set_screen(m.hdisplay, m.vdisplay) {
                    eprintln!("phai-display: the screen's own size {}x{}: {e}", m.hdisplay, m.vdisplay);
                }
                if self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN)) {
                    self.cp_fill();
                }
            }
        }

        /// Requests on the session's phai-ask: each read (a line, waited for at most 300 ms), from the
        /// person logged in only, checked (shell::OwnerAsk), then the owner's password asked.
        fn owner_asks(&mut self) {
            let mut got = vec![];
            if let Some(l) = &self.asks {
                while let Ok((s, _)) = l.accept() {
                    let me = self.person.as_ref().map(|p| p.uid);
                    if peer_uid(&s).is_none_or(|u| Some(u) != me && u != 0) {
                        eprintln!("phai-display: a request from someone else, refused");
                        continue;
                    }
                    let _ = s.set_nonblocking(false);
                    let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
                    let _ = s.set_write_timeout(Some(Duration::from_millis(300)));
                    // one line (the program keeps the connection open for the answer: no end to wait for)
                    let mut line = String::new();
                    let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(std::io::Read::take(&s, 8192)), &mut line);
                    got.push((line, s));
                }
            }
            for (line, mut s) in got {
                // ศูนย์โปรแกรม's เปิด: as pressed in the program panel (the policy, the password where one is asked)
                if let Some(cmd) = shell::open_asked(&line, shell::server()) {
                    eprintln!("phai-display: asked to open {cmd}");
                    if self.login.is_none() {
                        tell(&mut s, shell::ASK_YES);
                        self.launch(cmd);
                    } else {
                        tell(&mut s, shell::ASK_NO);
                    }
                    continue;
                }
                if shell::restart_asked(&line) {
                    let may = self.login.is_none() && !self.live;
                    tell(&mut s, if may { shell::ASK_YES } else { shell::ASK_NO });
                    // a question already up stays as it is: a program cannot change it under the hand
                    if may && self.power_ask.is_none() {
                        self.ask_power(phai_display::power_ask::Act::Restart);
                    }
                    continue;
                }
                match shell::OwnerAsk::parse(&line) {
                    Some(ask) => {
                        let (what, argv) = ask.plan();
                        eprintln!("phai-display: asked: {}", argv.join(" "));
                        self.ask_owner_argv(&what, argv, Some(s));
                        self.sudo.act = true;
                        self.sudo.only = ask.only();
                    }
                    None => {
                        eprintln!("phai-display: a request not known, refused");
                        tell(&mut s, shell::ASK_NO);
                    }
                }
            }
        }

        /// The refresh wanted: the one chosen in แผงควบคุม, else 60 while the battery saver is on,
        /// else the screen's highest (None).
        fn wanted_hz(&self) -> Option<u32> {
            let saving = self.power.saver_on();
            self.settings.refresh.or(saving.then_some(60))
        }

        /// The screen at the refresh wanted, its size kept (a choice in แผงควบคุม, the battery saver
        /// turned on or off); nothing when it is so already.
        fn apply_refresh(&mut self) {
            // the size as the card lists it (QEMU's is shown narrower: phai_drm::width_in_eights)
            let (w, h) = self.screen.listed;
            let Some(m) = self.screen.modes().ok().and_then(|m| phai_drm::find_mode_at(&m, w, h, self.wanted_hz())) else { return };
            if m.vrefresh != self.screen.mode.vrefresh {
                match self.set_screen(w, h) {
                    Ok(()) => eprintln!("phai-display: the screen at {} Hz", self.screen.mode.vrefresh),
                    Err(e) => eprintln!("phai-display: {w}x{h} at {} Hz: {e}", m.vrefresh),
                }
            }
        }

        /// The settings written to /etc/phai/desktop.conf.
        fn save_settings(&self) {
            let _ = std::fs::create_dir_all("/etc/phai");
            if let Err(e) = std::fs::write(SETTINGS_FILE, self.settings.to_text()) {
                eprintln!("phai-display: {SETTINGS_FILE}: {e}");
            }
        }

        /// The screen as clients learn it (wl_output).
        fn wl_screen(&self) -> WlScreen {
            let (mw, mh) = self.screen.size_mm().ok().filter(|m| m.0 > 0).unwrap_or((340, 210));
            WlScreen { width: self.w(), height: self.h(), mm_width: mw as i32, mm_height: mh as i32, refresh_mhz: (self.screen.mode.vrefresh.max(1) * 1000) as i32, scale: (self.canvas.scale.ceil() as i32).max(1), fraction: (self.canvas.scale * 120.0).round() as u32 }
        }

        /// The screen made `w` x `h` while everything runs: the mode set, the canvas and the
        /// wallpaper made again at that size, windows kept on the screen (maximized ones fill it
        /// again), every client told (the owner, 2026-12-05: "ทำให้ phai-display ตามขนาดจอเลย").
        fn set_screen(&mut self, w: u16, h: u16) -> Result<(), String> {
            let modes = self.screen.modes().map_err(|e| e.to_string())?;
            let mode = phai_drm::find_mode_at(&modes, w, h, self.wanted_hz()).ok_or_else(|| format!("no {w}x{h} among {:?}", phai_drm::sizes(&modes)))?;
            self.film.off();
            self.screen.set_mode(mode).map_err(|e| e.to_string())?;
            let (w, h) = (self.screen.width, self.screen.height);
            let (ow, oh) = (self.w().max(1), self.h().max(1));
            let t = Instant::now();
            self.canvas = Canvas::scaled(w, h, self.canvas.scale);
            let (wall, frost) = phai_display::wallpaper(w, h);
            // a wind of the old size let go first (it would put the old still grove back)
            self.breeze = None;
            self.breeze_rx = None;
            (self.look.wallpaper, self.look.frosted) = (wall.into(), frost.into());
            self.settings.now = self.screen.listed;
            self.relayout(ow, oh);
            eprintln!("phai-display: screen {w}x{h} ({}), made again in {} ms", String::from_utf8_lossy(&mode.name).trim_end_matches('\0'), t.elapsed().as_millis());
            // a scale not chosen (ตามจอ, or installing) follows the screen's new size: the
            // installer at 800x600 stayed at 100 % when QEMU's window grew to 2880 wide
            // the installer's scale only while the installer is alone (ลองใช้ก่อน: the desktop's own)
            let pct = shell::start_scale(self.bare(), self.settings.scale, w as u32, h as u32, self.screen.size_mm().map(|m| m.0).unwrap_or(0));
            if pct != (self.canvas.scale * 100.0).round() as u16 {
                self.set_scale(pct);
            }
            Ok(())
        }

        /// The scale this screen gets when none is chosen (shell::auto_scale).
        fn auto_scale(&self) -> u16 {
            shell::auto_scale(self.screen.width as u32, self.screen.height as u32, self.screen.size_mm().map(|m| m.0).unwrap_or(0))
        }

        /// Everything drawn at `pct` % (desktop/docs/scaling.md): the canvas, icons, cursors and
        /// program icons made again at that size, windows kept where they were in proportion.
        fn set_scale(&mut self, pct: u16) {
            let (ow, oh) = (self.w().max(1), self.h().max(1));
            let sc = pct as f32 / 100.0;
            self.canvas = Canvas::scaled(self.canvas.w, self.canvas.h, sc);
            self.look.scale = sc;
            self.look.icons = phai_display::icons_at(sc);
            self.look.apps.clear();
            self.cursors = phai_display::cursor::all((32.0 * sc).round() as usize).into_iter().collect();
            self.painters.clear();
            self.relayout(ow, oh);
            eprintln!("phai-display: drawn at {pct} %, the screen {}x{} units", self.w(), self.h());
        }

        /// After the screen's size in units changed from `ow` x `oh`: windows kept on it,
        /// maximized ones filling it, every client told.
        fn relayout(&mut self, ow: i32, oh: i32) {
            self.backdrop = None;
            self.drop_moves();
            let (sw, sh) = (self.w(), self.h());
            // those on the second screen go on from the first one's new edge
            let there = self.wide_relayout();
            // the pointer stays where it stood on the glass (its place is in units: a new scale made it jump)
            self.ptr = ((self.ptr.0 * sw as f64 / ow as f64).clamp(0.0, (sw - 1).max(0) as f64), (self.ptr.1 * sh as f64 / oh as f64).clamp(0.0, (sh - 1).max(0) as f64));
            for i in 0..self.wins.len() {
                if there.contains(&i) {
                    continue;
                }
                let key = (self.wins[i].client, self.wins[i].toplevel);
                if self.wins[i].full {
                    // full screen: the whole new screen
                    (self.wins[i].x, self.wins[i].y) = (0, 0);
                    let large = self.wins[i].full_max;
                    if let Some(c) = self.clients.get_mut(&key.0) {
                        let _ = c.configure(key.1, sw, sh, if large { &[1, 2, 4] } else { &[2, 4] });
                    }
                } else if self.wins[i].saved.is_some() {
                    // maximized: fill the new screen
                    let m = shell::maximized(sw, sh);
                    self.wins[i].x = m.x;
                    self.wins[i].y = m.y;
                    if let Some(c) = self.clients.get_mut(&key.0) {
                        let _ = c.configure(key.1, m.w, m.h, &[1, 4]);
                    }
                } else if let Some((z, _)) = self.wins[i].snap {
                    // in a zone: the same zone of the new screen
                    let r = shell::zone_rect(sw, sh, z);
                    self.wins[i].x = r.x;
                    self.wins[i].y = r.y;
                    if let Some(c) = self.clients.get_mut(&key.0) {
                        let _ = c.configure(key.1, r.w, r.h, &[4]);
                    }
                } else {
                    // where it was on the screen, in proportion (a window in the middle stays in
                    // the middle), its title bar where it can be taken
                    let (cw, ch) = self.content(&self.wins[i]).map(|(r, _)| (r.w, r.h)).unwrap_or((0, 0));
                    let (cx, cy) = (self.wins[i].x + cw / 2, self.wins[i].y + ch / 2);
                    self.wins[i].x = cx * sw / ow - cw / 2;
                    self.wins[i].y = cy * sh / oh - ch / 2;
                    self.wins[i].x = self.wins[i].x.clamp(0, (sw - 120).max(0));
                    self.wins[i].y = self.wins[i].y.clamp(menubar_h() + title_h(), (sh - BOTTOM - 40).max(menubar_h() + title_h()));
                }
            }
            let scr = self.wl_screen();
            for c in self.clients.values_mut() {
                let _ = c.screen_changed(scr);
            }
            self.full = true;
            self.damage = phai_display::wide::Damage::none(self.span.map(|s| s.x));
        }

        fn settings_click(&mut self, k: Set) {
            if k == Set::Users {
                self.ask_owner("ผู้ใช้", "phai-users");
                return;
            }
            match k {
                Set::Layout(l) => {
                    self.settings.thai_layout = l;
                    self.apply_layout(l);
                    self.toast(format!("ภาษาไทยแบบ{}", if l == 1 { "ปัตตะโชติ" } else { "เกษมณี" }));
                }
                Set::WineWayland => self.settings.wine_wayland = !self.settings.wine_wayland,
                Set::DockHide => self.settings.dock_hide = !self.settings.dock_hide,
                Set::UpdateLook => self.settings.update_look = !self.settings.update_look,
                Set::Windows(g) => self.settings.genie = g,
                Set::Screen(w, h) => match self.set_screen(w, h) {
                    Ok(()) => {
                        self.settings.screen = Some((w, h));
                        self.toast(format!("ขนาดจอ {w}×{h}"));
                    }
                    Err(e) => {
                        eprintln!("phai-display: screen {w}x{h}: {e}");
                        self.toast(format!("จอนี้ไม่มีขนาด {w}×{h}"));
                    }
                },
                Set::Users => {}
                Set::Defaults => {
                    let machine = std::mem::take(&mut self.settings.machine);
                    let had = self.settings.screen.is_some();
                    self.settings = Settings { machine, now: self.settings.now, ..Settings::default() };
                    self.apply_layout(0);
                    // the screen's own best size again
                    if had {
                        if let Some(m) = self.screen.modes().ok().and_then(|m| phai_drm::pick_mode(&m)) {
                            let _ = self.set_screen(m.hdisplay, m.vdisplay);
                        }
                    }
                    self.toast("คืนค่าเริ่มต้นแล้ว".into());
                }
            }
            // the dock's hiding and motion as chosen (Defaults too); maximized windows told their new place
            shell::set_motion(self.settings.motion);
            if shell::dock_hides() != self.settings.dock_hide {
                shell::set_dock_hides(self.settings.dock_hide);
                self.remaximize();
            }
            let _ = std::fs::create_dir_all("/etc/phai");
            if let Err(e) = std::fs::write(SETTINGS_FILE, self.settings.to_text()) {
                eprintln!("phai-display: {SETTINGS_FILE}: {e}");
            }
            self.full = true;
        }

        fn open_setup(&mut self) {
            if self.setup.page != 1 {
                // ลองใช้ก่อน while the desktop is not shown yet (from the CD, not trying); the language and keyboard as
                // the CD has them now; the order of the pages is setup.rs's
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
                let offset = |tz: &str| std::fs::read(format!("/usr/share/zoneinfo/{tz}")).ok().and_then(|b| phai_sys::tz::offset_at(&b, now));
                self.setup = Setup {
                    disks: disks(),
                    try_first: self.bare(),
                    machine: if shell::server() { "phai-server" } else { "phai-desktop" }.into(),
                    page: 6,
                    field: 0,
                    lang: self.settings.language,
                    thai_layout: self.settings.thai_layout,
                    zone_offsets: shell::ZONES.iter().map(|z| offset(z.0)).collect(),
                    now,
                    ..Setup::default()
                };
                if self.setup.disks.len() == 1 {
                    self.setup.chosen = Some(0);
                }
                // the CD left in after installing: Phai already on a disk (its root's label,
                // read from the partition's own superblock), said after the language is chosen
                let kept = self.setup.disks.iter().find(|d| can_keep(&d.0)).map(|d| d.0.clone());
                self.setup.can_keep = kept.is_some();
                self.setup.installed_on = kept.or_else(installed_disk);
            }
            if !self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, SETUP_WIN)) {
                let (x, y) = ((self.w() - SETUP_W) / 2, (self.h() - SETUP_H + menubar_h()) / 2);
                self.wins.push(Win { client: ABOUT, toplevel: SETUP_WIN, surface: 0, x, y, minimized: false, saved: None, full: false, full_max: false, placed: true, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
            }
            self.set_focus(Some((ABOUT, SETUP_WIN)));
            self.full = true;
        }

        /// The language chosen on the installer's first page spoken by the whole screen at once, not only
        /// by the installer (the owner, 2026-12-21: after English is chosen, everything seen is English): the
        /// menu bar's words and clock, ปิดเครื่อง's questions; on the CD also the restart's screen after
        /// ยกเลิกการติดตั้ง (phai-splash --down reads phai_init::INSTALLER_LANGUAGE). Written to the system when
        /// it is installed, as before.
        fn speak_installer(&mut self) {
            self.settings.language = self.setup.lang.min(1);
            phai_surface::words::set_language(if self.settings.language == 1 { "en" } else { "" });
            if self.live {
                let said = if self.settings.language == 1 { "en\n" } else { "th\n" };
                if let Err(e) = std::fs::write(phai_init::INSTALLER_LANGUAGE, said) {
                    eprintln!("phai-display: {}: {e}", phai_init::INSTALLER_LANGUAGE);
                }
            }
            self.full = true;
        }

        /// A click on the installer's control.
        fn setup_click(&mut self, ctl: Ctl) {
            if ctl == Ctl::Eye {
                self.setup.show = !self.setup.show;
                self.full = true;
                return;
            }
            match ctl {
                Ctl::Eye => {}
                // the pages' order and what moves between them (setup.rs `go`)
                Ctl::Next if self.setup.page == 10 => self.setup_address(),
                Ctl::Next if self.setup.page == 11 && self.setup.second.drift.is_some() => self.setup_clock(),
                Ctl::Disk(_) | Ctl::Next | Ctl::Auto(_) | Ctl::Back | Ctl::Skip | Ctl::Edit(_) | Ctl::Lang(_) | Ctl::Zones | Ctl::Zone(_) | Ctl::UseZone | Ctl::Net(_) | Ctl::Reinstall => {
                    let was = self.setup.page;
                    phai_display::setup::go(&mut self.setup, ctl);
                    if self.setup.page == 11 {
                        clock_right(&mut self.setup);
                    }
                    // digits and English letters are asked there: a name typed in Thai left the keyboard in Thai
                    if self.setup.page != was && matches!(self.setup.page, 11 | 12) {
                        self.kb.group = 0;
                    }
                    if matches!(ctl, Ctl::Lang(_)) {
                        self.speak_installer();
                    }
                    // the network's page come to: what is around looked for at once
                    if self.setup_net() && !matches!(ctl, Ctl::Net(_)) {
                        self.wifi_note.clear();
                        self.setup_net_fill();
                        self.wifi_ask(WifiJob::Look);
                    }
                }
                Ctl::Scan => self.wifi_ask(WifiJob::Scan),
                Ctl::PowerOn => self.wifi_ask(WifiJob::Power(true)),
                Ctl::Join => {
                    let c = &mut self.setup.wifi;
                    if self.setup.page != 9 || !c.can_join() {
                        return;
                    }
                    let (id, pass) = (c.chosen.clone(), c.asks().then(|| c.pass.clone()));
                    c.forget_typed();
                    self.setup.net_going = true;
                    self.wifi_join(id, pass);
                }
                Ctl::Layout(l) => {
                    // at once, as in ตั้งค่า: what is typed from here on is in this layout
                    self.setup.thai_layout = l.min(1);
                    self.settings.thai_layout = l.min(1);
                    self.apply_layout(l.min(1));
                }
                Ctl::Try => {
                    // trying first: the installer is locked while installing, so `close` refused it before
                    // (ลองใช้ก่อน left it on the screen over the desktop)
                    self.start_trying();
                    if let Some(i) = self.wins.iter().position(|w| (w.client, w.toplevel) == (ABOUT, SETUP_WIN)) {
                        self.close(i);
                    }
                }
                Ctl::Field(i) if self.setup.page == 4 => self.setup.field = i,
                Ctl::Field(i) if self.setup.page == 10 => self.setup.address.field = i - shell::ADDRESS_FIELD,
                Ctl::Field(_) => {}
                Ctl::Again => {
                    // after a failed install all that was chosen is still there, but the password, of which only
                    // the hash was kept: typed again, then the disk's page
                    let was = std::mem::take(&mut self.setup);
                    self.open_setup();
                    let new = &mut self.setup;
                    (new.lang, new.zone, new.thai_layout, new.wifi, new.cable, new.address) = (was.lang, was.zone, was.thai_layout, was.wifi, was.cable, was.address);
                    new.second = was.second;
                    if was.login.is_empty() {
                        new.page = if new.installed_on.is_some() { 5 } else { 9 };
                    } else {
                        (new.full_name, new.login, new.machine) = (was.full_name, was.login, was.machine);
                        (new.own_login, new.own_machine, new.summing, new.page, new.field) = (true, true, true, 4, 2);
                    }
                }
                Ctl::Restart => {
                    // the CD out first, so the machine starts from its disk and not the installer
                    // again (found on the Server VM, 2026-12-03)
                    let _ = std::process::Command::new("sh").args(["-c", &format!("sync; umount -l '{}' 2>/dev/null; eject /dev/sr0 2>/dev/null || eject /dev/cdrom 2>/dev/null; reboot", phai_sys::medium::medium().unwrap_or_else(|| phai_sys::medium::CD.into()))]).spawn();
                }
                Ctl::Keep => {
                    let (true, 5, Some(disk)) = (self.setup.can_keep, self.setup.page, self.setup.installed_on.clone()) else { return };
                    self.start_install(&disk, &format!("# written by the installer window (phai-display)\ndisk = {disk}\nkeep = yes\n"));
                }
                Ctl::Start => {
                    let (Some((disk, _)), 0) = (self.setup.chosen.and_then(|i| self.setup.disks.get(i)).cloned(), self.setup.page) else { return };
                    // the person's page let nothing wrong by; looked at once more before the disk is erased
                    if let Some((field, why)) = self.setup.person_problem().or(self.setup.machine_problem().map(|w| (shell::MACHINE_FIELD, w))) {
                        (self.setup.page, self.setup.field, self.setup.summing, self.setup.note) = (4, field, true, why.into());
                        self.full = true;
                        return;
                    }
                    // a server is not installed without its second key, whatever way led here
                    if shell::server() && !self.setup.second.done() {
                        (self.setup.page, self.setup.field, self.setup.summing) = (4, 0, true);
                        self.setup.note = self.setup.say("ต้องตั้งรหัสจากมือถือก่อน", "Set up the code from your phone first").into();
                        self.full = true;
                        return;
                    }
                    // only the password's hash is written down (SHA-512 crypt, a random salt)
                    // the kernel's random bytes, never a salt of zeros (the audit's CRITICAL-01)
                    let mut rnd = [0u8; 16];
                    let mut spare = [0u8; 16];
                    if let Err(e) = phai_sys::random::fill(&mut rnd).and_then(|_| phai_sys::random::fill(&mut spare)) {
                        self.setup.note = format!("อ่านค่าสุ่มของเครื่องไม่ได้ ({e})");
                        self.full = true;
                        return;
                    }
                    let second = match self.setup.second.answers(spare) {
                        Ok(lines) => lines,
                        Err(e) => {
                            eprintln!("phai-display: {e}");
                            self.setup.note = self.setup.say("หน่วยความจำไม่พอทำรหัสกู้คืน", "Not enough memory for the recovery codes").into();
                            self.full = true;
                            return;
                        }
                    };
                    let salt = phai_crypto::shacrypt::salt(&rnd);
                    let hash = phai_crypto::shacrypt::sha512_crypt(self.setup.password.as_bytes(), salt.as_bytes(), None);
                    self.setup.forget_password();
                    let answers = format!(
                        "# written by the installer window (phai-display)\ndisk = {disk}\nerase = yes\nhostname = {}\ntimezone = {}\nuser = {}\nfull_name = {}\npassword = {hash}\n{second}",
                        self.setup.machine,
                        shell::ZONES[self.setup.zone.min(shell::ZONES.len() - 1)].0,
                        self.setup.login,
                        self.setup.full_name.trim()
                    );
                    // the language and keyboard chosen go with the system: phai-install copies /etc/phai
                    self.settings.language = self.setup.lang;
                    phai_surface::words::set_language(if self.settings.language == 1 { "en" } else { "" });
                    self.settings.thai_layout = self.setup.thai_layout;
                    if let Err(e) = std::fs::write(SETTINGS_FILE, self.settings.to_text()) {
                        eprintln!("phai-display: {SETTINGS_FILE}: {e}");
                    }
                    self.start_install(&disk, &answers);
                }
            }
            self.full = true;
        }

        /// แก้นาฬิกา on the phone's page: the clock moved to the phone's time, and the machine's own clock with it, so the
        /// next start has it too.
        fn setup_clock(&mut self) {
            clock_right(&mut self.setup);
            self.full = true;
        }

        /// The installer started on `disk` with its answers, and its page shown.
        fn start_install(&mut self, disk: &str, answers: &str) {
            self.full = true;
            let path = "/tmp/phai-answers";
            let written = {
                use std::io::Write;
                use std::os::unix::fs::OpenOptionsExt;
                let _ = std::fs::remove_file(path);
                std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).and_then(|mut f| f.write_all(answers.as_bytes()))
            };
            if let Err(e) = written {
                self.setup.page = 3;
                self.setup.error = vec![format!("{path}: {}", phai_sys::words::said(&e.to_string()))];
                return;
            }
            let prog = installer();
            match std::process::Command::new(prog).args(["disk", path]).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn() {
                Ok(mut child) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    for out in [child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
                        let tx = tx.clone();
                        std::thread::spawn(move || {
                            use std::io::BufRead;
                            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                                let _ = tx.send(line);
                            }
                        });
                    }
                    eprintln!("phai-display: installing to {disk}");
                    self.setup.page = 1;
                    self.setup.step = self.setup.say("เริ่มติดตั้ง", "Starting").into();
                    self.setup.done = 0;
                    self.setup.total = 0;
                    self.setup.share = None;
                    // a second try (after a failed one) starts with no part and nothing doing
                    (self.setup.part, self.setup.part_name, self.setup.doing) = ((0, 0), String::new(), None);
                    self.setup.error.clear();
                    self.setup_run = Some((rx, child));
                }
                Err(e) => {
                    self.setup.page = 3;
                    self.setup.error = vec![format!("{prog}: {}", phai_sys::words::said(&e.to_string()))];
                }
            }
        }

        /// A key on the installer's pages (`setup::key`), and what it pressed done.
        fn person_key(&mut self, press: Option<Press>) {
            let Some((r, _)) = self.wins.iter().find(|w| (w.client, w.toplevel) == (ABOUT, SETUP_WIN)).and_then(|w| self.content(w)) else { return };
            let ctl = phai_display::setup::key(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, r, &mut self.setup, press, self.kb.shift, self.kb.ctrl);
            if let Some(c) = ctl {
                self.setup_click(c);
            }
            self.full = true;
        }

        /// The install's progress, read from phai-install's lines.
        fn setup_progress(&mut self) {
            let Some((rx, child)) = self.setup_run.as_mut() else { return };
            let mut changed = false;
            while let Ok(line) = rx.try_recv() {
                eprintln!("phai-install: {line}");
                changed = true;
                if let Some(share) = line.strip_prefix("[%] ") {
                    // the whole install's share by time; never back (a late or odd line)
                    if let Ok(v) = share.trim().parse::<f32>() {
                        if v.is_finite() {
                            self.setup.share = Some(v.clamp(0.0, 1.0).max(self.setup.share.unwrap_or(0.0)));
                        }
                    }
                } else if let Some(rest) = line.strip_prefix("[part] ") {
                    // the part, "p/P NAME"; a new part ends what the last one was doing
                    if let Some((nums, name)) = rest.split_once(' ') {
                        if let Some((p, of)) = nums.split_once('/').and_then(|(p, of)| Some((p.parse::<usize>().ok()?, of.parse::<usize>().ok()?))) {
                            if p >= 1 && p <= of {
                                self.setup.part = (p, of);
                                self.setup.part_name = name.trim().to_string();
                                self.setup.doing = None;
                            }
                        }
                    }
                } else if let Some((own, rest)) = line.strip_prefix("[pkg] ").map(|r| (false, r)).or_else(|| line.strip_prefix("[own] ").map(|r| (true, r))) {
                    // "n/N NAME" a package ([own]: one of Phai's programs), "- NAME" its work after them all
                    if let Some((nums, name)) = rest.split_once(' ') {
                        let name: String = name.trim().chars().take(64).collect();
                        if nums == "-" {
                            self.setup.doing = Some((0, 0, name));
                        } else if let Some((n, of)) = nums.split_once('/').and_then(|(n, of)| Some((n.parse::<u32>().ok()?, of.parse::<u32>().ok()?))) {
                            if n >= 1 && n <= of {
                                self.setup.doing = Some((n, of, name));
                                self.setup.doing_own = own;
                            }
                        }
                    }
                } else if let Some(rest) = line.strip_prefix('[') {
                    if let Some((nums, name)) = rest.split_once("] ") {
                        if let Some((k, n)) = nums.split_once('/') {
                            self.setup.done = k.parse().unwrap_or(0);
                            self.setup.total = n.parse().unwrap_or(0);
                            self.setup.step = if self.setup.lang == 1 { name.to_string() } else { thai_step(name) };
                        }
                    }
                } else if !line.starts_with("  ") {
                    self.setup.error.push(line);
                }
            }
            if let Ok(Some(status)) = child.try_wait() {
                // the last lines may still be in the channel
                while let Ok(line) = rx.try_recv() {
                    self.setup.error.push(line);
                }
                self.setup.page = if status.success() { 2 } else { 3 };
                self.setup.doing = None;
                if status.success() {
                    self.setup.done = self.setup.total;
                    self.setup.share = Some(1.0);
                }
                eprintln!("phai-display: the install ended: {status}");
                self.setup_run = None;
                changed = true;
            }
            if changed {
                self.full = true;
            }
        }

        fn open_about(&mut self) {
            if !self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, ABOUT_WIN)) {
                let (x, y) = ((self.w() - SHOWCASE_W) / 2, (self.h() - SHOWCASE_H + menubar_h()) / 2);
                self.wins.push(Win { client: ABOUT, toplevel: 1, surface: 0, x, y, minimized: false, saved: None, full: false, full_max: false, placed: true, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
            }
            self.set_focus(Some((ABOUT, 1)));
            self.full = true;
        }

        /// What เกี่ยวกับเครื่องนี้ says now.
        fn read_machine(&self) -> phai_display::about::Machine {
            phai_display::about::Machine::read(shell::server(), self.live, (self.screen.width, self.screen.height, self.screen.mode.vrefresh), self.english())
        }

        /// เกี่ยวกับเครื่องนี้: opened, or brought to the front.
        fn open_machine(&mut self) {
            use phai_display::about::{H, W};
            self.machine = self.read_machine();
            let key = (ABOUT, MACHINE_WIN);
            if let Some(i) = self.index(key) {
                self.wins[i].minimized = false;
            } else {
                let (x, y) = ((self.w() - W) / 2, ((self.h() - H + menubar_h()) / 2).max(menubar_h() + title_h()));
                self.wins.push(Win { client: ABOUT, toplevel: MACHINE_WIN, surface: 0, x, y, minimized: false, saved: None, full: false, full_max: false, placed: true, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
                self.own_place(self.wins.len() - 1);
            }
            self.raise(key);
            self.set_focus(Some(key));
            self.full = true;
        }

        /// A button of เกี่ยวกับเครื่องนี้, the window's inside at `r`.
        fn machine_click(&mut self, k: phai_display::about::Button, r: Rect) {
            use phai_display::about::Button as B;
            match k {
                B::Copy => {
                    let words = phai_display::about::words(&self.machine);
                    self.copy_words(&words);
                    self.toast(if self.english() { "Copied: paste it anywhere".into() } else { "คัดลอกแล้ว วางที่ไหนก็ได้".to_string() });
                }
                B::Picture => self.picture_of(shell::frame(r)),
            }
        }

        /// Words the desktop itself puts on the clipboard, for every program.
        fn copy_words(&mut self, words: &str) {
            if let Some((old, src, _)) = self.selection.take() {
                if let Some(oc) = self.clients.get_mut(&old) {
                    let _ = oc.source_cancelled(src);
                }
            }
            self.own_clip = words.into();
            self.selection = Some((OWN_CLIP, 0, OWN_MIMES.map(String::from).to_vec()));
            self.offer_clipboard();
            self.x_offer();
        }

        /// Something the machine itself has to tell: kept in the bell, and `up` said over the work too, unless ห้ามรบกวน is on.
        /// (What answers a press of the person's own is a toast alone.)
        fn tell(&mut self, kind: phai_display::bell::Kind, title: &str, line: &str, up: Option<String>) {
            self.bell.tell(now_unix(), kind, title, line);
            self.bell_keep();
            if let Some(t) = up.filter(|_| !self.bell.quiet) {
                self.toast(t);
            }
            self.full = true;
        }

        /// What was told is over: its notice goes.
        fn bell_over(&mut self, kind: phai_display::bell::Kind) {
            if self.bell.over(&kind) {
                self.bell_keep();
                self.full = true;
            }
        }

        /// The person's notices written down; not on the CD, whose person is nobody.
        fn bell_keep(&self) {
            // told at the login page, before their file is read: written with it (`bell_read`), never over it
            let Some(a) = self.person.as_ref().filter(|a| !self.live && self.bell_of == Some(a.uid)) else { return };
            let f = std::path::PathBuf::from(format!("{}/{}", a.home, BELL_FILE));
            if let Err(e) = self.keep_for_person(&f, self.bell.text().as_bytes()) {
                eprintln!("phai-display: {}: {e}", f.display());
            }
        }

        /// The bell is the person's who is signed in: by the login page (the last one's name is known before they sign in), or by none.
        fn bell_person(&mut self) {
            if self.login.is_none() && self.person.as_ref().is_some_and(|a| self.bell_of != Some(a.uid)) {
                self.bell_read();
            }
        }

        /// The notices of the person who has just signed in, with what was told since the machine's start, and none of the last one's.
        fn bell_read(&mut self) {
            use std::os::unix::fs::OpenOptionsExt;
            let was = std::mem::take(&mut self.bell);
            let early = if self.bell_of.is_none() { was.notices } else { vec![] };
            self.bell_of = self.person.as_ref().map(|a| a.uid);
            self.bell_backups = None;
            self.bell_full = Default::default();
            self.bell_look = Instant::now() + Duration::from_secs(20);
            let Some(a) = self.person.as_ref().filter(|_| !self.live) else {
                self.bell.notices = early;
                return;
            };
            let f = format!("{}/{}", a.home, BELL_FILE);
            // theirs to change: a pipe in its place must not hold the desktop up, nor a file without end fill it
            let text = account::as_person(a, || {
                let f = std::fs::OpenOptions::new().read(true).custom_flags(O_NONBLOCK).open(&f)?;
                if !f.metadata()?.is_file() {
                    return Err(std::io::Error::other("not a file"));
                }
                let mut b = Vec::new();
                std::io::Read::read_to_end(&mut std::io::Read::take(f, phai_display::bell::FILE_MOST), &mut b)?;
                Ok(String::from_utf8_lossy(&b).into_owned())
            });
            match text {
                Ok(t) => {
                    self.bell = phai_display::bell::Bell::parse(&t, now_unix());
                    eprintln!("phai-display: {} notices kept from before", self.bell.notices.len());
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => eprintln!("phai-display: {f}: {e}"),
            }
            if !early.is_empty() {
                for n in early.into_iter().rev() {
                    self.bell.tell(n.at, n.kind, &n.title, &n.line);
                }
                self.bell_keep();
            }
        }

        fn bell_toggle(&mut self) {
            if self.bell.open {
                self.bell.open = false;
            } else {
                self.menu = None;
                self.ctx = None;
                self.phai_menu = None;
                self.quick_open = false;
                self.update_shown = false;
                if self.bell.show() {
                    self.bell_keep();
                }
            }
            self.full = true;
        }

        /// A press inside the bell's panel.
        fn bell_press(&mut self, p: phai_display::bell::Press) {
            use phai_display::bell::{Kind as K, Press};
            match p {
                Press::Panel => return,
                Press::Clear => self.bell.clear(),
                Press::Quiet => self.bell.quiet = !self.bell.quiet,
                Press::Go(i) => {
                    self.bell.open = false;
                    match self.bell.notices.get(i).map(|n| n.kind.clone()) {
                        Some(K::Update(_)) => self.update_answer(true),
                        Some(K::Backup) => {
                            self.open_server_manager();
                            if let Some(i) = phai_display::server_manager::PAGES.iter().position(|p| *p == "backup") {
                                self.server_click(shell::SrvCtl::Page(i));
                            }
                        }
                        _ => {}
                    }
                }
                Press::Later(_) => {
                    self.update_answer(false);
                    self.bell.no_update();
                }
            }
            self.bell_keep();
            self.full = true;
        }

        /// มีรุ่นใหม่ answered, on its card or in the bell: seen in the software centre, or put off for a week.
        fn update_answer(&mut self, see: bool) {
            self.update_shown = false;
            self.full = true;
            if see {
                self.launch(UPDATES);
            } else if let Some(v) = self.update.as_ref().map(|n| n.version.clone()) {
                self.bell_over(phai_display::bell::Kind::Update(String::new()));
                // kept in the person's home by a program of theirs: no card for it for a week
                match self.command("phai-update").args(["later", &v]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() {
                    Ok(mut c) => drop(std::thread::spawn(move || c.wait())),
                    Err(e) => eprintln!("phai-display: phai-update later: {e}"),
                }
            }
        }

        /// The disk and the server's backups looked at, every five minutes while someone is signed in.
        fn bell_tick(&mut self) {
            use phai_display::bell::Kind as K;
            self.bell_person();
            if self.live || self.person.is_none() || self.login.is_some() || Instant::now() < self.bell_look {
                return;
            }
            self.bell_look = Instant::now() + Duration::from_secs(300);
            let en = self.english();
            if let Some((all, free)) = phai_sys::space(std::path::Path::new("/")) {
                match self.bell_full.look((all, free)) {
                    Some(true) => {
                        let left = if free < 1_000_000_000 { format!("{} MB", free / 1_000_000) } else { format!("{:.1} GB", free as f64 / 1e9) };
                        let (t, l) = if en { ("The disk is nearly full".to_string(), format!("{left} left: remove what is not needed")) } else { ("พื้นที่ใกล้เต็ม".to_string(), format!("เหลือ {left} ลบไฟล์ที่ไม่ใช้ออกบ้าง")) };
                        self.tell(K::DiskFull, &t, &l, Some(format!("{t}: {l}")));
                    }
                    Some(false) => self.bell_over(K::DiskFull),
                    None => {}
                }
            }
            if shell::server() {
                let newest = std::fs::read_dir("/var/backups/phai")
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| phai_display::server::backup_listed(&e.file_name().to_string_lossy()))
                    .filter_map(|e| e.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs() as i64))
                    .max();
                let days = phai_display::bell::backups_stopped(newest, now_unix());
                match (days, self.bell_backups) {
                    (Some(d), None) => {
                        let (t, l) = if en { ("Backups have stopped".to_string(), format!("The newest one is {d} days old")) } else { ("ไม่ได้สำรองข้อมูล".to_string(), format!("ไฟล์สำรองล่าสุดเก่า {d} วันแล้ว")) };
                        self.tell(K::Backup, &t, &l, Some(format!("{t} {l}")));
                    }
                    (None, Some(_)) => self.bell_over(K::Backup),
                    _ => {}
                }
                self.bell_backups = days;
            }
        }

        fn toast(&mut self, t: String) {
            self.toast = Some((t, Instant::now()));
            self.full = true;
        }

        /// The window's content on the screen and its picture's part, if it has a picture.
        fn content(&self, w: &Win) -> Option<(Rect, Rect)> {
            let (r, src) = self.whole_content(w)?;
            match self.extent.filter(|e| e.0 == (w.client, w.toplevel)) {
                Some((_, (ew, eh))) => Some((Rect::new(r.x, r.y, r.w.min(ew), r.h.min(eh)), Rect::new(src.x, src.y, src.w.min(ew), src.h.min(eh)))),
                None => Some((r, src)),
            }
        }

        /// The same, with the part of it its program has not drawn yet ([`Desk::inner_size`]).
        fn whole_content(&self, w: &Win) -> Option<(Rect, Rect)> {
            // the installer from the CD while installing: the whole screen under the menu bar, no frame (the
            // owner, 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close หน้าต่างออก"); its page in the middle (setup.rs)
            if w.client == ABOUT && w.toplevel == SETUP_WIN && self.bare() {
                return Some((shell::installing_area(self.w(), self.h()), Rect::default()));
            }
            if w.client == ABOUT {
                let (cw, ch) = match w.toplevel {
                    SETUP_WIN => (SETUP_W, SETUP_H),
                    SUDO_WIN => (SUDO_W, SUDO_H),
                    SERVER_WIN => (shell::SERVER_W, shell::SERVER_H),
                    CONTROL_WIN => (shell::CONTROL_W, shell::CONTROL_H),
                    MACHINE_WIN => (phai_display::about::W, phai_display::about::H),
                    _ => (SHOWCASE_W, SHOWCASE_H),
                };
                // maximized, a window whose layout stretches fills what every maximized window fills
                let (cw, ch) = if w.saved.is_some() && stretches(w.toplevel) {
                    let m = self.max_of(self.beyond(w.x));
                    (m.w, m.h)
                } else {
                    (cw, ch)
                };
                let (cw, ch) = self.own_size.filter(|o| o.0 == w.toplevel && stretches(w.toplevel)).map_or((cw, ch), |o| o.1);
                return Some((Rect::new(w.x, w.y, cw, ch), Rect::default()));
            }
            let c = self.clients.get(&w.client)?;
            let pic = c.pictures.get(&w.surface)?;
            let geo = c.windows.iter().find(|x| x.toplevel == w.toplevel).and_then(|x| x.geometry);
            // in units: a buffer drawn at 2x is half its pixels (desktop/docs/scaling.md step 3)
            let (uw, uh) = pic.units();
            let src = match geo {
                Some((gx, gy, gw, gh)) if gw > 0 && gh > 0 => Rect::new(gx, gy, gw, gh).intersect(&Rect::new(0, 0, uw as i32, uh as i32)),
                _ => Rect::new(0, 0, uw as i32, uh as i32),
            };
            if src.is_empty() {
                return None;
            }
            Some((Rect::new(w.x, w.y, src.w, src.h), src))
        }

        /// The surfaces over a window, in drawing order: subsurfaces, then popups (menus). Each:
        /// (surface, its origin on the screen, its size, a popup).
        fn layers(&self, w: &Win) -> Vec<(u32, i32, i32, usize, usize, bool)> {
            let mut out = Vec::new();
            let (Some(c), Some((r, src))) = (self.clients.get(&w.client), self.content(w)) else { return out };
            // a surface's origin on the screen, by surface id
            let mut origin: Vec<(u32, i32, i32)> = vec![(w.surface, r.x - src.x, r.y - src.y)];
            for _ in 0..3 {
                for v in &c.subsurfaces {
                    if origin.iter().any(|o| o.0 == v.surface) {
                        continue;
                    }
                    if let Some(&(_, px, py)) = origin.iter().find(|o| o.0 == v.parent) {
                        if !c.pictures.contains_key(&v.parent) {
                            continue;
                        }
                        origin.push((v.surface, px + v.x, py + v.y));
                        if let Some(pic) = c.pictures.get(&v.surface) {
                            let (uw, uh) = pic.units();
                            out.push((v.surface, px + v.x, py + v.y, uw, uh, false));
                        }
                    }
                }
                for p in &c.popups {
                    if origin.iter().any(|o| o.0 == p.surface) {
                        continue;
                    }
                    if let Some(&(_, px, py)) = origin.iter().find(|o| o.0 == p.parent) {
                        if !c.pictures.contains_key(&p.surface) {
                            continue;
                        }
                        // relative to the parent's window geometry; the popup's own geometry offset
                        let pg = if p.parent == w.surface { (src.x, src.y) } else { c.popups.iter().find(|q| q.surface == p.parent).and_then(|q| q.geometry).map(|g| (g.0, g.1)).unwrap_or((0, 0)) };
                        let og = p.geometry.map(|g| (g.0, g.1)).unwrap_or((0, 0));
                        let (sx, sy) = (px + pg.0 + p.x - og.0, py + pg.1 + p.y - og.1);
                        origin.push((p.surface, sx, sy));
                        if let Some(pic) = c.pictures.get(&p.surface) {
                            let (uw, uh) = pic.units();
                            out.push((p.surface, sx, sy, uw, uh, true));
                        }
                    }
                }
            }
            out
        }

        /// The program's surface under (x, y), popups first: (client, surface, x, y in it).
        fn surface_at(&self, x: i32, y: i32) -> Option<(u64, u32, f64, f64)> {
            // a pixel of a picture is the program's only where something is drawn (not clear)
            let solid = |c: u64, s: u32, sx: i32, sy: i32| -> bool {
                let Some(cl) = self.clients.get(&c) else { return false };
                let (lx, ly) = (x - sx, y - sy);
                phai_wayland::server::takes_input(cl.input.get(&s), lx, ly)
                    && cl.pictures.get(&s).is_some_and(|p| {
                        // the buffer's pixel under the unit (lx, ly)
                        let (uw, uh) = p.units();
                        let (bx, by) = (lx * p.w as i32 / uw.max(1) as i32, ly * p.h as i32 / uh.max(1) as i32);
                        bx >= 0 && by >= 0 && (bx as usize) < p.w && (by as usize) < p.h && p.px[by as usize * p.w + bx as usize] >> 24 != 0
                    })
            };
            let shown = self.shown();
            for &i in shown.iter().rev() {
                let w = &self.wins[i];
                if w.client == ABOUT {
                    continue;
                }
                // a popup with its subsurfaces: the topmost surface of it that takes input here
                let layers = self.layers(w);
                for (k, &(s, sx, sy, pw, ph, popup)) in layers.iter().enumerate().rev() {
                    if !popup || !Rect::new(sx, sy, pw as i32, ph as i32).contains(x, y) {
                        continue;
                    }
                    let subs: Vec<u32> = self.clients.get(&w.client).map(|cl| cl.subsurfaces.iter().filter(|v| v.parent == s).map(|v| v.surface).collect()).unwrap_or_default();
                    for &(t, tx, ty, _, _, _) in layers[k..].iter().rev() {
                        if subs.contains(&t) && solid(w.client, t, tx, ty) {
                            return Some((w.client, t, (x - tx) as f64, (y - ty) as f64));
                        }
                    }
                    let inside = self.clients.get(&w.client).is_some_and(|cl| phai_wayland::server::takes_input(cl.input.get(&s), x - sx, y - sy));
                    if inside {
                        return Some((w.client, s, (x - sx) as f64, (y - sy) as f64));
                    }
                }
            }
            match self.hit(x, y) {
                Hit::Win(i, Part::Content) if self.wins[i].client != ABOUT => {
                    let w = &self.wins[i];
                    for &(s, sx, sy, pw, ph, _) in self.layers(w).iter().rev() {
                        if Rect::new(sx, sy, pw as i32, ph as i32).contains(x, y) && solid(w.client, s, sx, sy) {
                            return Some((w.client, s, (x - sx) as f64, (y - sy) as f64));
                        }
                    }
                    self.content(w).map(|(r, src)| (w.client, w.surface, (x - r.x + src.x) as f64, (y - r.y + src.y) as f64))
                    // (the window's own surface takes what its subsurfaces leave)
                }
                _ => None,
            }
        }

        /// Whether Phai draws this window's frame (its own windows always; a program's when it asked).
        fn framed(&self, w: &Win) -> bool {
            // full screen: the program's picture alone, edge to edge
            if w.full {
                return false;
            }
            w.client == ABOUT || self.clients.get(&w.client).and_then(|c| c.windows.iter().find(|x| x.toplevel == w.toplevel)).is_some_and(|x| x.framed)
        }

        fn index(&self, key: Key) -> Option<usize> {
            self.wins.iter().position(|w| (w.client, w.toplevel) == key)
        }

        fn sync_windows(&mut self) {
            let mut changed = false;
            let keys: Vec<u64> = self.clients.keys().copied().collect();
            for k in keys {
                let tops: Vec<(u32, u32)> = self.clients[&k].windows.iter().map(|w| (w.toplevel, w.surface)).collect();
                for (t, s) in &tops {
                    if self.index((k, *t)).is_none() {
                        self.wins.push(Win { client: k, toplevel: *t, surface: *s, x: 0, y: 0, minimized: false, saved: None, full: false, full_max: false, placed: false, last: Rect::default(), born: born(), shot: None, appearing: true, hidden_until: None, snap: None, zone: None, cmd: None });
                        // a program's window: what was started is here, the pointer stops turning
                        self.busy = None;
                    }
                }
                let before = self.wins.len();
                for i in 0..self.wins.len() {
                    if self.wins[i].client == k && self.wins[i].cmd.is_none() && self.wins[i].placed {
                        if let shell::Owner::App(a) = self.owner_of(i) {
                            self.wins[i].cmd = Some(shell::apps()[a].cmd.to_string());
                        }
                    }
                }
                for i in 0..self.wins.len() {
                    if self.wins[i].client == k && !tops.iter().any(|(t, _)| *t == self.wins[i].toplevel) {
                        self.remember_place(i);
                    }
                }
                // a window its program closed shrinks away, as on a Mac
                let going: Vec<usize> = (0..self.wins.len()).filter(|&i| self.wins[i].client == k && !tops.iter().any(|(t, _)| *t == self.wins[i].toplevel)).collect();
                for i in going {
                    let tile = self.dock_tile(i).filter(|_| self.settings.genie);
                    self.ghost(i, tile);
                }
                self.wins.retain(|w| w.client != k || tops.iter().any(|(t, _)| *t == w.toplevel));
                self.early.retain(|e, _| e.0 != k || tops.iter().any(|(t, _)| *t == e.1));
                changed |= before != self.wins.len();
                // place a window when its first picture comes
                for i in 0..self.wins.len() {
                    if self.wins[i].client == k && !self.wins[i].placed {
                        if let Some((r, _)) = self.content(&self.wins[i]) {
                            let n = self.wins.iter().filter(|w| w.placed).count() as i32 % 6;
                            let top = menubar_h() + title_h() + 8;
                            let x = ((self.w() - r.w) / 2 + (n - 2) * 28).clamp(8, (self.w() - r.w - 8).max(8));
                            let y = ((self.h() - BOTTOM - r.h + menubar_h()) / 2 + (n - 2) * 24).clamp(top, (self.h() - BOTTOM - r.h - 8).max(top));
                            // a dialog: over the middle of the window it belongs to
                            let of = self.over(i).and_then(|p| self.index(p)).filter(|&p| self.wins[p].placed && !self.wins[p].minimized && !self.there(p));
                            let (x, y) = of.and_then(|p| self.content(&self.wins[p])).map_or((x, y), |(o, _)| {
                                let (left, down) = (self.w() - r.w - 8, self.h() - BOTTOM - r.h - 8);
                                ((o.x + (o.w - r.w) / 2).clamp(8, left.max(8)), (o.y + (o.h - r.h) / 2).clamp(top, down.max(top)))
                            });
                            let key = (k, self.wins[i].toplevel);
                            self.wins[i].x = x;
                            self.wins[i].y = y;
                            self.wins[i].placed = true;
                            // larger than the room it has (a program sized for a bigger screen): asked
                            // to fit, so no part opens off the screen (the owner, 2026-12-05: windows
                            // "เล็กและเหมาะสม")
                            let (room_w, room_h) = shell::window_room(self.w(), self.h());
                            if k != ABOUT && (r.w > room_w || r.h > room_h) {
                                self.wins[i].x = ((self.w() - r.w) / 2).max(8);
                                self.wins[i].y = top;
                                if let Some(c) = self.clients.get_mut(&k) {
                                    let _ = c.configure(key.1, r.w.min(room_w), r.h.min(room_h), &[4]);
                                }
                            }
                            self.open_place(i, r);
                            // a program's next window opens on the screen of the one it was opened from
                            let from = self.focus.filter(|f| f.0 == k).and_then(|f| self.index(f));
                            if from.is_some_and(|f| self.there(f)) {
                                self.carry(i, self.max_of(false), self.max_of(true), true);
                            }
                            self.set_focus(Some(self.asked_by(key)));
                            let i = self.index(key).unwrap_or(i);
                            match self.early.remove(&key) {
                                Some(true) => self.set_full(i, true),
                                Some(false) if self.wins[i].saved.is_none() => {
                                    // back from it: at the size kept for it, not the whole screen's its first picture has (LibreOffice)
                                    let (m, room) = (self.max_of(self.there(i)), shell::work_area(self.w(), self.h()));
                                    let own = self.kept.get(&key).map(|e| Rect::new(self.wins[i].x, self.wins[i].y, e.1 .0, e.1 .1)).filter(|o| o.w < m.w || o.h < m.h);
                                    let filled = r.w >= m.w && r.h >= room.h;
                                    self.toggle_max(i);
                                    if let Some(w) = self.wins.get_mut(i).filter(|w| filled && w.saved.is_some()) {
                                        w.saved = Some(own.unwrap_or(phai_display::places::middle(room)));
                                    }
                                }
                                _ => {}
                            }
                            changed = true;
                        }
                    }
                }
                // the size of those to be remembered, while their pictures are here
                for w in self.wins.iter().filter(|w| w.client == k && w.placed && w.saved.is_none() && !w.full && w.snap.is_none()) {
                    if self.kept.contains_key(&(k, w.toplevel)) {
                        if let (Some((r, _)), Some(e)) = (self.content(w), self.kept.get(&(k, w.toplevel))) {
                            if e.1 != (r.w, r.h) {
                                let e = (e.0.clone(), (r.w, r.h));
                                self.kept.insert((k, w.toplevel), e);
                            }
                        }
                    }
                }
                let asks: Vec<(u32, Ask)> = self.clients.get_mut(&k).map(|c| std::mem::take(&mut c.asks)).unwrap_or_default();
                for (t, a) in asks {
                    self.ask((k, t), a);
                }
                let fresh: Vec<u32> = self.clients.get_mut(&k).map(|c| std::mem::take(&mut c.committed)).unwrap_or_default();
                for s in fresh {
                    // on its way to another size, its picture is taken by `step_size`: the screen without it has not changed
                    if self.wins.iter().any(|w| w.client == k && w.surface == s && self.ghosts.iter().any(|g| g.steps.is_some() && g.melt.is_none() && g.whose.is_some_and(|(o, ..)| o == (w.client, w.toplevel)))) {
                        continue;
                    }
                    if self.film_came(k, s) || self.changed_inside(k, s) {
                        continue;
                    }
                    match self.wins.iter().position(|w| w.client == k && w.surface == s).filter(|_| self.span.is_some()) {
                        Some(i) => self.mixed[self.there(i) as usize] = true,
                        None => self.mixed = [true; 2],
                    }
                    if let Some(i) = self.wins.iter().position(|w| w.client == k && w.surface == s && w.placed && !w.minimized) {
                        if let Some((r, _)) = self.content(&self.wins[i]) {
                            self.damage = self.damage.union(&shell::outline(r, self.framed(&self.wins[i])).grow(32)).union(&self.wins[i].last);
                        }
                    } else {
                        // a menu or subsurface: it may lie outside its window's frame
                        self.full = true;
                    }
                }
                self.clipboard(k);
                if let Some(c) = self.clients.get_mut(&k) {
                    if c.changed {
                        c.changed = false;
                        changed = true;
                    }
                }
            }
            if self.focus.is_some_and(|f| self.index(f).is_none()) {
                let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
                self.set_focus(top);
            }
            if changed {
                self.order(None);
                self.full = true;
            }
        }

        /// Where each surface of the open windows stands now: its window, its place on the screen, the part of it shown.
        fn places(&self) -> HashMap<(u64, u32), (Key, Rect, Rect)> {
            let mut out = HashMap::new();
            for w in self.wins.iter().filter(|w| w.placed && !w.minimized && w.client != ABOUT) {
                if let Some((r, src)) = self.content(w) {
                    out.insert((w.client, w.surface), ((w.client, w.toplevel), r, src));
                    for (s, x, y, uw, uh, _) in self.layers(w) {
                        out.insert((w.client, s), ((w.client, w.toplevel), Rect::new(x, y, uw as i32, uh as i32), Rect::new(0, 0, uw as i32, uh as i32)));
                    }
                }
            }
            out
        }

        /// A commit of program `k`'s surface `s` whose changed rows are known and which stands where it was drawn: only those rows are
        /// drawn again. False: the caller draws all of it.
        fn changed_inside(&mut self, k: u64, s: u32) -> bool {
            let Some(parts) = self.clients.get_mut(&k).and_then(|c| c.parts.remove(&s)) else { return false };
            let Some(&(win, r, src)) = self.laid.get(&(k, s)) else { return false };
            let here = self.wins.iter().find(|w| (w.client, w.toplevel) == win && w.placed && !w.minimized).and_then(|w| {
                if w.surface == s {
                    self.content(w)
                } else {
                    self.layers(w).iter().find(|l| l.0 == s).map(|l| (Rect::new(l.1, l.2, l.3 as i32, l.4 as i32), Rect::new(0, 0, l.3 as i32, l.4 as i32)))
                }
            });
            if here != Some((r, src)) {
                return false;
            }
            let Some(p) = self.clients.get(&k).and_then(|c| c.pictures.get(&s)) else { return false };
            let (_, uh) = p.units();
            // a buffer's row is a row of the screen: else a row at the edge is drawn from its neighbours too
            let exact = uh == p.h && self.canvas.scale == 1.0;
            let ky = uh as f32 / p.h.max(1) as f32;
            for part in parts {
                let (a, b) = ((part.y as f32 * ky).floor() as i32, ((part.y + part.h) as f32 * ky).ceil() as i32);
                let (a, b) = if exact { (a, b) } else { (a - 1, b + 1) };
                let on = Rect::new(r.x, r.y - src.y + a, r.w, b - a).intersect(&r);
                if !on.is_empty() {
                    self.damage = self.damage.union(&on);
                    self.inner.push((win, on, if exact { part.solid } else { !p.see_through }));
                }
            }
            true
        }

        /// The clipboard between programs: who set it, who reads it (wl_data_device).
        fn clipboard(&mut self, k: u64) {
            let Some(c) = self.clients.get_mut(&k) else { return };
            let set = c.new_selection.take();
            let gone = std::mem::take(&mut c.sources_gone);
            let reads = std::mem::take(&mut c.receives);
            if let Some(sel) = set {
                if let Some((old, src, _)) = self.selection.take() {
                    if let Some(oc) = self.clients.get_mut(&old) {
                        if Some(src) != sel.as_ref().map(|s| s.0) || old != k {
                            let _ = oc.source_cancelled(src);
                        }
                    }
                }
                self.selection = sel.map(|(src, m)| (k, src, m));
                self.offer_clipboard();
                self.x_offer();
            }
            if self.selection.as_ref().is_some_and(|s| s.0 == k && gone.contains(&s.1)) {
                self.selection = None;
                self.offer_clipboard();
                self.x_offer();
            }
            for (mime, fd) in reads {
                match self.selection.clone() {
                    // an X program has it: fetched through Xwayland (the fd is taken)
                    Some((X_CLIP, _, _)) if self.x_run.as_ref().is_some_and(|x| x.clip.is_some()) => {
                        self.x_fetch(&mime, fd);
                        continue;
                    }
                    // the desktop's own words: written on a thread (a program slow to read never holds the display)
                    Some((OWN_CLIP, _, mimes)) if mimes.contains(&mime) => {
                        use std::os::fd::FromRawFd;
                        // SAFETY: `fd` came to the display with the client's request and is given to us to own
                        let mut file = unsafe { std::fs::File::from_raw_fd(fd) };
                        let words = self.own_clip.clone();
                        std::thread::spawn(move || {
                            use std::io::Write;
                            let _ = file.write_all(words.as_bytes());
                        });
                        continue;
                    }
                    Some((owner, src, _)) => {
                        if let Some(oc) = self.clients.get_mut(&owner) {
                            let _ = oc.source_send(src, &mime, fd);
                        }
                    }
                    None => {}
                }
                phai_wayland::socket::close_fd(fd);
            }
        }

        /// A Wayland program pastes what an X program copied: the bytes fetched from X, written into
        /// `fd` when they come (x_clip's Data); `fd` is taken.
        fn x_fetch(&mut self, mime: &str, fd: RawFd) {
            eprintln!("phai-display: X clipboard: a Wayland program pastes {mime}");
            use std::os::fd::FromRawFd;
            // SAFETY: `fd` came to the display with the client's request and is given to us to own
            let file = unsafe { std::fs::File::from_raw_fd(fd) };
            let Some(x) = self.x_run.as_mut() else { return };
            let (Some((conn, _)), Some(c)) = (x.wm.as_mut(), x.clip.as_mut()) else { return };
            let id = c.fetch(conn, phai_x11::Selection::Clipboard, mime);
            let _ = conn.flush();
            // a bounded table: phai-x11 fails what it cannot keep, and Failed takes it out
            if x.fetch_to.len() < 256 {
                x.fetch_to.insert(id, file);
            }
        }

        /// The program in front learns what is on the clipboard.
        fn offer_clipboard(&mut self) {
            let Some((k, _)) = self.focus else { return };
            let mimes = self.selection.as_ref().map(|s| s.2.clone());
            if let Some(c) = self.clients.get_mut(&k) {
                let _ = c.offer_selection(mimes.as_deref());
            }
        }

        /// Where the person's windows were, read once they are in; told to every program there is.
        fn places_ready(&mut self) {
            let who = self.person.as_ref().map(|p| p.uid);
            if self.places_of != who {
                self.places_of = who;
                self.places = who.and_then(|u| std::fs::read_to_string(format!("{PLACES}{u}")).ok()).map(|t| phai_display::places::Places::parse(&t)).unwrap_or_default();
            }
        }

        /// A program that comes is told how its first window opens.
        fn opening(&mut self, c: &mut Client) {
            self.places_ready();
            // PHAI_FILMS_DRAWN: for trials, films given as they are where no plane is, drawn by the processor
            c.films = self.film.plane.is_some() || std::env::var_os("PHAI_FILMS_DRAWN").is_some();
            // a program's dialogs come by connections of their own (phai-ui: a thread each): the start window of สตูดิโอไผ่
            // filled the screen as a main window does (the owner, 2026-12-29: "หน้าปูเข้ามาก็เต็มหน้าเลย")
            if let Some(pid) = c.pid() {
                let mut its = Vec::new();
                let _ = std::fs::File::open(format!("/proc/{pid}/environ")).and_then(|f| std::io::Read::read_to_end(&mut std::io::Read::take(f, 64 << 10), &mut its));
                c.program = phai_display::installed::of_environment(&its);
                c.open_already = self.clients.values().filter(|o| o.pid() == Some(pid)).flat_map(|o| o.windows.iter().map(|w| w.app_id.clone())).filter(|a| !a.is_empty()).collect();
            }
            if !self.bare() && self.login.is_none() {
                let m = shell::maximized(self.w(), self.h());
                c.open_large = Some((m.w, m.h));
                c.open_sizes = std::sync::Arc::new(self.places.sizes((m.w, shell::work_area(self.w(), self.h()).h)));
            }
        }

        /// Window `i`, its first picture just come with its content at `r`: put where its program's was when closed, or
        /// filling the screen when it never was.
        fn open_place(&mut self, i: usize, r: Rect) {
            let key = (self.wins[i].client, self.wins[i].toplevel);
            let app = self.clients.get(&key.0).and_then(|c| c.windows.iter().find(|w| w.toplevel == key.1)).map(|w| w.app_id.clone()).unwrap_or_default();
            let Some((_, _, large)) = self.clients.get(&key.0).and_then(|c| c.opens(key.1)) else { return };
            let room = shell::work_area(self.w(), self.h());
            let was = self.places.get(&app);
            let (to, states) = if large {
                let m = shell::maximized(self.w(), self.h());
                let own = Rect::new(self.wins[i].x, self.wins[i].y, r.w, r.h);
                let back = was.map(|p| p.at).unwrap_or(if (r.w, r.h) == (m.w, m.h) { phai_display::places::middle(room) } else { own });
                self.wins[i].saved = Some(phai_display::places::fitted(back, room));
                (m, &[1u32, 4][..])
            } else {
                let Some(p) = was else {
                    // a tool the first time: at its own size where it was just put, and remembered from here on
                    self.kept.insert(key, (app, (r.w, r.h)));
                    return;
                };
                (phai_display::places::fitted(p.at, room), &[4u32][..])
            };
            (self.wins[i].x, self.wins[i].y) = (to.x, to.y);
            if (r.w, r.h) != (to.w, to.h) {
                if let Some(c) = self.clients.get_mut(&key.0) {
                    let _ = c.configure(key.1, to.w, to.h, states);
                }
            }
            self.kept.insert(key, (app, (to.w, to.h)));
        }

        /// One of Phai's own windows comes, the last of the list: where it stood when it was closed, filling the screen if it did
        /// (the owner, 2027-01-01: "state ของหน้าต่าง เมื่อปิดไปแล้ว ต้องอยู่ state นั้นเสมอ"). Its size is its own.
        fn own_place(&mut self, i: usize) {
            self.places_ready();
            let Some(p) = own_name(self.wins[i].client, self.wins[i].toplevel).and_then(|n| self.places.get(n)) else { return };
            let Some((r, _)) = self.content(&self.wins[i]) else { return };
            let at = phai_display::places::fitted(Rect::new(p.at.x, p.at.y, r.w, r.h), shell::work_area(self.w(), self.h()));
            (self.wins[i].x, self.wins[i].y) = (at.x, at.y);
            if p.large && stretches(self.wins[i].toplevel) {
                let m = self.max_of(false);
                self.wins[i].saved = Some(Rect::new(at.x, at.y, r.w, r.h));
                (self.wins[i].x, self.wins[i].y) = (m.x, m.y);
            }
        }

        /// Window `i` closes: its place kept for the next time.
        fn remember_place(&mut self, i: usize) {
            // closed by the person, not by the session's end: its tile stays on the dock
            if self.login.is_none() && (self.session_started || self.live) {
                if let Some(cmd) = &self.wins[i].cmd {
                    shell::stays(cmd);
                }
            }
            let w = &self.wins[i];
            let own = own_name(w.client, w.toplevel).and_then(|n| self.content(w).map(|(r, _)| (n.to_string(), (r.w, r.h))));
            let Some((app, size)) = own.or_else(|| self.kept.remove(&(w.client, w.toplevel))) else { return };
            // closed on the way: where it was going
            let size = self.meant((w.client, w.toplevel)).unwrap_or(size);
            // a film over the whole screen: as it was before
            let at = w.saved.or(w.snap.as_ref().map(|s| s.1)).unwrap_or(Rect::new(w.x, w.y, size.0, size.1));
            // kept for the first screen: the second may not be there the next time
            let at = if self.there(i) { phai_display::wide::over(at, self.max_of(true), shell::work_area(self.w(), self.h())) } else { at };
            let place = phai_display::places::Place { large: w.saved.is_some(), at };
            let full = w.full;
            if full || self.places_of.is_none() || !self.places.closed(&app, place) {
                return;
            }
            // those running already (all of X's programs are one) hear of it too
            let m = shell::maximized(self.w(), self.h());
            let sizes = std::sync::Arc::new(self.places.sizes((m.w, shell::work_area(self.w(), self.h()).h)));
            for c in self.clients.values_mut() {
                c.open_sizes = sizes.clone();
            }
            let (Some(uid), text) = (self.places_of, self.places.text()) else { return };
            let to = format!("{PLACES}{uid}");
            let new = format!("{to}.new");
            let wrote = std::fs::create_dir_all("/var/lib/phai-display")
                .and_then(|()| std::fs::write(&new, text))
                .and_then(|()| std::fs::set_permissions(&new, std::os::unix::fs::PermissionsExt::from_mode(0o600)))
                .and_then(|()| std::fs::rename(&new, &to));
            if let Err(e) = wrote {
                eprintln!("phai-display: where the windows were is not kept: {e}");
            }
        }

        fn client_gone(&mut self, k: u64) {
            for i in 0..self.wins.len() {
                if self.wins[i].client == k {
                    self.remember_place(i);
                }
            }
            if self.x_run.as_ref().is_some_and(|x| x.client == k) {
                self.x_stop("its Wayland connection closed");
            }
            if self.selection.as_ref().is_some_and(|s| s.0 == k) {
                self.selection = None;
            }
            let going: Vec<usize> = (0..self.wins.len()).filter(|&i| self.wins[i].client == k).collect();
            for i in going {
                let tile = self.dock_tile(i).filter(|_| self.settings.genie);
                self.ghost(i, tile);
            }
            self.wins.retain(|w| w.client != k);
            self.early.retain(|e, _| e.0 != k);
            if self.pointer_in.is_some_and(|p| p.0 == k) {
                self.pointer_in = None;
            }
            if let Some(Drag::Move { key, .. } | Drag::Resize { key, .. }) = &self.drag {
                if key.0 == k {
                    self.drag = None;
                }
            }
            self.full = true;
        }

        fn ask(&mut self, key: Key, a: Ask) {
            // before its first picture there is nothing to grow yet: kept till it is placed
            if !self.index(key).is_some_and(|i| self.wins[i].placed) {
                match a {
                    Ask::Fullscreen(true) => drop(self.early.insert(key, true)),
                    Ask::Maximize(true) => drop(self.early.entry(key).or_insert(false)),
                    Ask::Fullscreen(false) if self.early.get(&key) == Some(&true) => drop(self.early.remove(&key)),
                    Ask::Maximize(false) if self.early.get(&key) == Some(&false) => drop(self.early.remove(&key)),
                    _ => {}
                }
            }
            let Some(i) = self.index(key) else { return };
            match a {
                Ask::Move => {
                    // held where it was pressed: the pointer has gone on while the program was asking
                    let now = (self.ptr.0 as i32, self.ptr.1 as i32);
                    let inside = |p: &(i32, i32)| self.content(&self.wins[i]).is_some_and(|(r, _)| r.contains(p.0, p.1));
                    let (x, y) = self.pressed_at.filter(inside).unwrap_or(now);
                    self.drag = Some(Drag::Move { key, dx: x - self.wins[i].x, dy: y - self.wins[i].y });
                }
                Ask::Resize(edges) => {
                    if let Some((r, _)) = self.content(&self.wins[i]).filter(|_| edges != 0) {
                        self.held = Some(Held { key, edges, right: r.right(), bottom: r.bottom(), until: None });
                        let (x0, y0) = self.pressed_at.unwrap_or((self.ptr.0 as i32, self.ptr.1 as i32));
                        self.drag = Some(Drag::Resize { key, edges, x0, y0, w0: r.w, h0: r.h, last: Instant::now() });
                    }
                }
                Ask::Maximize(on) => {
                    if on != self.wins[i].saved.is_some() {
                        self.toggle_max(i);
                    }
                }
                Ask::Minimize => self.minimize(i),
                Ask::Fullscreen(on) => self.set_full(i, on),
            }
        }

        /// What window `i` is told when the keyboard comes to it or goes ([`shell::told`]).
        fn told(&self, i: usize, active: bool) -> (i32, i32, Vec<u32>) {
            let w = &self.wins[i];
            let snapped = w.snap.as_ref().and_then(|_| self.content(w)).map(|(r, _)| (r.w, r.h));
            if self.there(i) && (w.full || w.saved.is_some()) {
                let r = if w.full { self.whole_of(true) } else { self.max_of(true) };
                let mut states = vec![if w.full { 2 } else { 1 }];
                states.extend(active.then_some(4));
                return (r.w, r.h, states);
            }
            shell::told((self.w(), self.h()), w.full, w.saved.is_some(), snapped, active)
        }

        fn set_focus(&mut self, key: Option<Key>) {
            if self.focus == key {
                if let Some(k) = key {
                    self.raise(k);
                }
                return;
            }
            if let Some(old) = self.focus {
                let told = self.index(old).map(|i| self.told(i, false)).unwrap_or_default();
                if let (Some(i), Some(c)) = (self.index(old), self.clients.get_mut(&old.0)) {
                    let s = self.wins[i].surface;
                    let _ = c.keyboard_leave(s);
                    let _ = c.configure(old.1, told.0, told.1, &told.2);
                }
            }
            self.focus = key;
            if let Some(k) = key {
                self.raise(k);
                if let Some(i) = self.index(k) {
                    let s = self.wins[i].surface;
                    let (cw, ch, states) = self.told(i, true);
                    let (dep, locked) = self.kb.masks();
                    let group = self.kb.group;
                    let mimes = self.selection.as_ref().map(|x| x.2.clone());
                    if let Some(c) = self.clients.get_mut(&k.0) {
                        let _ = c.offer_selection(mimes.as_deref());
                        let _ = c.keyboard_enter(s);
                        let _ = c.modifiers(dep, 0, locked, group);
                        let _ = c.configure(k.1, cw, ch, &states);
                    }
                }
            }
            self.full = true;
        }

        fn raise(&mut self, key: Key) {
            if self.index(key).is_some() {
                self.order(Some(key));
                self.full = true;
            }
        }

        /// The window `i` belongs to, when it says one.
        fn over(&self, i: usize) -> Option<Key> {
            let w = &self.wins[i];
            let v = self.clients.get(&w.client)?.windows.iter().find(|v| v.toplevel == w.toplevel)?;
            (v.parent != 0).then_some((w.client, v.parent))
        }

        /// Windows in their order, dialogs over what they belong to, `up` with its family in front.
        fn order(&mut self, up: Option<Key>) {
            let said: Vec<_> = (0..self.wins.len()).map(|i| ((self.wins[i].client, self.wins[i].toplevel), self.over(i))).collect();
            let to = phai_display::order::order(&said, up);
            if to.iter().enumerate().any(|(i, &t)| i != t) {
                let mut old: Vec<_> = std::mem::take(&mut self.wins).into_iter().map(Some).collect();
                self.wins = to.into_iter().filter_map(|i| old[i].take()).collect();
            }
        }

        /// The dialog in front of a window that has just opened, or the window itself: a question that came before its program is the one answered.
        fn asked_by(&self, key: Key) -> Key {
            let mut at = key;
            for i in 0..self.wins.len() {
                let w = &self.wins[i];
                if w.placed && !w.minimized && self.over(i) == Some(at) {
                    at = (w.client, w.toplevel);
                }
            }
            at
        }

        /// A window's picture from the screen, flying from where it is to `to` (its dock tile) or
        /// shrinking away when `to` is None.
        fn ghost(&mut self, i: usize, to: Option<Rect>) {
            if self.login.is_some() || self.wins[i].minimized || !self.wins[i].placed || shell::anim_ms(shell::Anim::Fade) == 0 {
                return;
            }
            // a program's window whose picture went before the window itself (a null buffer, then the
            // toplevel gone, as Firefox does): where it was drawn last, still on the screen
            let from = match self.content(&self.wins[i]) {
                Some((r, _)) => shell::outline(r, self.framed(&self.wins[i])),
                // `last` has its shadow's room about it (32 a side)
                None if self.wins[i].last.w > 64 && self.wins[i].last.h > 64 => self.wins[i].last.grow(-32),
                None => return,
            };
            self.film_to_canvas();
            // the pointer stands on the button just pressed, its words beside it: neither in the picture that flies away
            if self.ghosts.is_empty() && self.content(&self.wins[i]).is_some() && !self.drawn_cursor_rect.intersect(&from).is_empty() {
                self.damage = self.damage.union(&self.drawn_cursor_rect);
                if let Some((_, near)) = self.tip.now() {
                    self.damage = self.damage.union(&shell::tip_area(near, self.whole_of(self.beyond(near.x))));
                }
                self.draw_without_pointer();
                self.full = true;
            }
            let (pic, w, h, from) = self.snap_round(from);
            if w == 0 || h == 0 {
                return;
            }
            self.wins[i].shot = Some((pic.clone(), w, h));
            self.ghosts.push(Ghost { pic, w, h, from, to, start: Instant::now(), out: false, morph: false, whose: None, melt: None, stretch: false, framed: false, steps: None });
        }

        /// A window's picture as it stands now, before it changes place and size (maximize, restore,
        /// full screen), for [`morph`]; None when nothing is to move.
        fn shot_now(&mut self, i: usize) -> Option<(Vec<u32>, usize, usize, Rect)> {
            if self.login.is_some() || self.wins[i].minimized || !self.wins[i].placed || shell::anim_ms(shell::Anim::Morph) == 0 {
                return None;
            }
            let (r, _) = self.content(&self.wins[i])?;
            let from = shell::outline(r, self.framed(&self.wins[i]));
            self.film_to_canvas();
            // the pointer taken out of the picture (while something else moves, it stays: those are drawn over all)
            if self.ghosts.is_empty() && !self.drawn_cursor_rect.intersect(&from).is_empty() {
                self.damage = self.damage.union(&self.drawn_cursor_rect);
                self.draw_without_pointer();
                self.full = true;
            }
            let (pic, w, h, from) = self.snap_round(from);
            if w == 0 || h == 0 {
                return None;
            }
            Some((pic, w, h, from))
        }

        /// The picture `shot` (shot_now, before the change) moves to the window's new place `to` (its
        /// content), the compositor's own move for every window alike: the program's window stays
        /// hidden under it until it ends, then its new picture shows at its new size.
        ///
        /// The program is told its size here, with `states`: all at once, or one size after another on the way ([`Steps`]).
        fn morph(&mut self, i: usize, shot: Option<(Vec<u32>, usize, usize, Rect)>, to: Rect, states: &[u32]) {
            let key = (self.wins[i].client, self.wins[i].toplevel);
            let wanted = (to.w, to.h);
            let stretch = self.clients.get(&key.0).and_then(|c| c.windows.iter().find(|w| w.toplevel == key.1)).is_some_and(|w| shell::grows(&w.app_id));
            let Some((pic, w, h, from)) = shot else {
                self.ghosts.retain(|g| g.whose.is_none_or(|(k, ..)| k != key));
                self.tell_size(key, wanted, states);
                return;
            };
            let framed = self.framed(&self.wins[i]);
            let to = shell::outline(to, framed);
            let was = self.content(&self.wins[i]).map_or(wanted, |(r, _)| (r.w, r.h));
            // asked again before the last move ended: this one takes its place, from where that one is now
            let before = self.ghosts.iter().position(|g| g.whose.is_some_and(|(k, ..)| k == key)).map(|k| self.ghosts.remove(k));
            let before_inner = before.as_ref().and_then(|g| g.steps.as_ref()).is_some_and(|s| s.inner);
            let (pic, w, h, from) = match before {
                Some(g) if g.to.is_some() => {
                    let now = g.to.map_or(g.from, |t| shell::morph_rect(g.from, t, g.step()));
                    (g.pic, g.w, g.h, now)
                }
                _ => (pic, w, h, from),
            };
            let inner = before_inner || self.inner_size(i).zip(self.whole_content(&self.wins[i])).is_some_and(|(e, (r, _))| e == (r.w, r.h));
            // as slow as it was the last time; before that, as a browser is
            let late = self.answered.filter(|a| a.0 == key).map_or(80.0, |a| a.1);
            let steps = (!stretch).then(|| Steps { states: states.to_vec(), told: None, last: false, late, shown: was, inner });
            if stretch {
                self.tell_size(key, wanted, states);
            }
            let g = Ghost { pic, w, h, from, to: Some(to), start: Instant::now(), out: false, morph: true, whose: Some((key, wanted, was)), melt: None, stretch, framed, steps };
            // `animate` shows it once it has its new size; this is for a move that is dropped on the way
            self.wins[i].hidden_until = Some(g.start + Duration::from_millis(g.ms() as u64 + shell::MORPH_WAIT_MS + 50));
            self.ghosts.push(g);
        }

        /// A program's window told its size and states; one of Phai's own on its way is of that size from now.
        fn tell_size(&mut self, key: Key, size: (i32, i32), states: &[u32]) {
            if key.0 == ABOUT {
                self.own_size = states.contains(&3).then_some((key.1, size));
            } else if let Some(c) = self.clients.get_mut(&key.0) {
                let _ = c.configure(key.1, size.0, size.1, states);
            }
        }

        /// The size a window is on its way to: what it has now is only one of those between.
        fn meant(&self, key: Key) -> Option<(i32, i32)> {
            self.ghosts.iter().filter(|g| g.steps.is_some() && g.melt.is_none()).filter_map(|g| g.whose).find(|w| w.0 == key).map(|w| w.1)
        }

        /// Every move ended where it is, each program told the size it was going to.
        fn drop_moves(&mut self) {
            for g in std::mem::take(&mut self.ghosts) {
                if let (Some((key, wanted, _)), Some(s)) = (g.whose, g.steps.filter(|s| !s.last)) {
                    self.tell_size(key, wanted, &s.states);
                }
            }
            self.own_size = None;
        }

        /// How much of window `i` the surface within its own has drawn. None: it has none, or one that is larger than the window now.
        /// Firefox puts up a buffer of the new size with its page drawn as it was and the rest clear, and fills it a picture or two
        /// later: the wallpaper was seen through it between them (2027-01-01).
        fn inner_size(&self, i: usize) -> Option<(i32, i32)> {
            let w = &self.wins[i];
            let (r, _) = self.whole_content(w)?;
            let l = self.layers(w).into_iter().filter(|l| !l.5 && (l.1 - r.x).abs() <= 3 && (l.2 - r.y).abs() <= 3).max_by_key(|l| l.3 * l.4)?;
            let (uw, uh) = (l.3 as i32, l.4 as i32);
            if uw > r.w + 3 || uh > r.h + 3 {
                return None;
            }
            let p = self.clients.get(&w.client)?.pictures.get(&l.0)?;
            let (pw, ph) = phai_display::canvas::solid_part((&p.px, p.w, p.h));
            let (dw, dh) = ((pw * l.3 / p.w.max(1)) as i32, (ph * l.4 / p.h.max(1)) as i32);
            Some((if dw >= r.w - 3 { r.w } else { dw }, if dh >= r.h - 3 { r.h } else { dh }))
        }

        /// The size of what a window has drawn: the one before, while its two surfaces are of different sizes. None: no such
        /// window, or nothing drawn.
        fn size_now(&self, key: Key, s: &Steps) -> Option<(i32, i32)> {
            let i = self.index(key)?;
            let (r, _) = self.whole_content(&self.wins[i])?;
            Some(if s.inner { self.inner_size(i).filter(|e| e.0 > 0 && e.1 > 0).unwrap_or(s.shown) } else { (r.w, r.h) })
        }

        /// The step of a window that changes its size on the way: its newest picture taken, its next size told.
        fn step_size(&mut self, k: usize) {
            let Some((key, wanted, _)) = self.ghosts[k].whose else { return };
            let Some(i) = self.index(key) else { return };
            let g = &self.ghosts[k];
            let Some(s) = g.steps.as_ref() else { return };
            let (now, inner) = (self.size_now(key, s), s.inner);
            let (told, shown, last, mut late) = (s.told, s.shown, s.last, s.late);
            let fresh = now.filter(|n| *n != shown);
            if let Some(size) = fresh {
                if let Some((_, at)) = told {
                    late = (at.elapsed().as_millis() as f32).min(250.0);
                    self.answered = Some((key, late));
                }
                // only what is drawn of it, with its frame around that
                self.extent = inner.then_some((key, size));
                let pic = self.shot_there(i);
                self.extent = None;
                let g = &mut self.ghosts[k];
                if let Some((p, w, h)) = pic {
                    (g.pic, g.w, g.h) = (p, w, h);
                }
                if let Some(s) = g.steps.as_mut() {
                    (s.shown, s.late) = (size, late);
                }
            }
            if last {
                return;
            }
            // answered (a terminal takes whole letters, so any new size is an answer), or not for a good while
            if told.is_some_and(|(_, at)| fresh.is_none() && at.elapsed().as_millis() < 120) {
                return;
            }
            let g = &self.ghosts[k];
            let title = if g.framed { title_h() } else { 0 };
            let Some(to) = g.to else { return };
            let next = shell::next_size(g.from, to, g.start.elapsed().as_millis() as f32, late, g.ms() as f32).map(|(w, h)| (w, (h - title).max(1)));
            let Some(s) = self.ghosts[k].steps.as_mut() else { return };
            let mut states = s.states.clone();
            if next.is_some() {
                // being sized (xdg_toplevel's resizing): a program draws at once then, and keeps nothing of it
                states.push(3);
            }
            (s.told, s.last) = (Some((next.unwrap_or(wanted), Instant::now())), next.is_none());
            self.tell_size(key, next.unwrap_or(wanted), &states);
        }

        /// Window `i`'s picture at its new place, which is not shown yet: drawn with nothing moving over it, and the screen's own
        /// pixels put back as they were. None where not all of it is on the screen.
        fn shot_there(&mut self, i: usize) -> Option<(Vec<u32>, usize, usize)> {
            let (r, _) = self.content(&self.wins[i])?;
            let framed = self.framed(&self.wins[i]);
            let stood = (self.wins[i].x, self.wins[i].y);
            let top = if framed { title_h() } else { 0 };
            // on the whole of the screen, wherever it stands: larger than where it goes, a part of it would be past the edge
            let r = Rect::new(r.x.min(self.w() - r.w).max(0), r.y.min(self.h() - r.h).max(top), r.w, r.h);
            let place = shell::outline(r, framed);
            if self.there(i) || place.intersect(&self.canvas.logical()) != place {
                return None;
            }
            (self.wins[i].x, self.wins[i].y) = (r.x, r.y);
            let again = self.full || !self.damage.here.is_empty() || !self.inner.is_empty();
            let (hidden, ghosts, kept) = (self.wins[i].hidden_until.take(), std::mem::take(&mut self.ghosts), self.backdrop.take());
            self.full = true;
            self.draw_without_pointer();
            let (pic, w, h, _) = self.snap_round(place);
            (self.wins[i].hidden_until, self.ghosts) = (hidden, ghosts);
            (self.wins[i].x, self.wins[i].y) = stood;
            match kept.filter(|k| !again && k.len() == self.canvas.px.len()) {
                // the screen without what moves; the whole of it is put up again, the pointer too
                Some(k) => {
                    self.canvas.px.copy_from_slice(&k);
                    self.backdrop = Some(k);
                    self.ghost_damage = self.ghost_damage.union(&self.canvas.logical());
                }
                None => self.full = true,
            }
            (w > 0 && h > 0).then_some((pic, w, h))
        }

        /// A window comes up out of its dock tile (opening, or back from the dock): its picture
        /// pours out, and the window shows when it has.
        fn come_out(&mut self, i: usize) {
            // a window opened from a button pours out of that button (the owner: "ออกมาจากปุ่มที่
            // คลิก"); otherwise from its dock tile
            let clicked = self.launched_from.take().filter(|(_, t)| t.elapsed() < Duration::from_secs(20)).map(|(r, _)| r);
            let to = if self.settings.genie {
                let Some(t) = clicked.or_else(|| self.dock_tile(i)) else { return };
                Some(t)
            } else {
                None
            };
            let Some((pic, w, h)) = self.wins[i].shot.clone() else { return };
            let Some((r, _)) = self.content(&self.wins[i]) else { return };
            let o = shell::outline(r, self.framed(&self.wins[i]));
            // where the window itself will stand, in the screen's units: the picture's pixels are more of them at 125 %
            let from = o.intersect(&self.whole_of(self.there(i)));
            if from.is_empty() {
                return;
            }
            let g = Ghost { pic, w, h, from, to, start: Instant::now(), out: true, morph: false, whose: None, melt: None, stretch: false, framed: false, steps: None };
            self.wins[i].hidden_until = Some(g.start + Duration::from_millis(g.ms() as u64));
            self.ghosts.push(g);
        }

        /// The dock tile a window would fly into: its program's tile, or its own among the others.
        fn dock_tile(&self, i: usize) -> Option<Rect> {
            let owners: Vec<shell::Owner> = self.listed().iter().map(|&j| self.owner_of(j)).collect();
            let tile = match self.owner_of(i) {
                shell::Owner::App(a) if shell::pinned().contains(&a) => shell::pinned().iter().position(|&p| p == a).map(phai_display::dock::Tile::App),
                o => shell::extras(&owners).iter().position(|x| *x == o).map(phai_display::dock::Tile::Win),
            }?;
            phai_display::dock::place(&self.dock(), self.w(), self.h(), tile)
        }

        /// The desktop form's state with the right-click menu open (desktop.phf), if it is.
        fn ctx_live(&self) -> Option<phai_surface::Live> {
            let c = self.ctx.as_ref()?;
            let rows: Vec<(String, &'static str, bool)> = c.rows.iter().map(|(t, i, on, _)| (t.clone(), *i, *on)).collect();
            Some(phai_display::desktop::live(&rows, (c.at.0 - self.ctx_from().0, c.at.1)))
        }

        /// The dock's state (dock.phf): the pinned programs, then the others with windows open.
        fn dock(&self) -> phai_surface::Live {
            let held = match &self.dock_held {
                Some((_, Some(cmd), _, true)) => Some((cmd.as_str(), self.ptr.0 as i32, self.ptr.1 as i32)),
                _ => None,
            };
            self.dock_with(held)
        }

        fn dock_with(&self, held: Option<(&str, i32, i32)>) -> phai_surface::Live {
            let listed = self.listed();
            let titles: Vec<String> = listed.iter().map(|&i| self.title_of(i)).collect();
            let tasks: Vec<shell::Task> = listed
                .iter()
                .zip(&titles)
                .map(|(&i, t)| shell::Task { title: t, active: self.focus == Some((self.wins[i].client, self.wins[i].toplevel)), owner: self.owner_of(i), minimized: self.wins[i].minimized })
                .collect();
            phai_display::dock::live(&tasks, held)
        }

        /// The water drops: what is under the pointer swells, the rest springs back; while any
        /// moves, the dock, the desktop icons and the window lights are drawn again.
        fn bounce(&mut self) {
            let dt = self.springs_at.elapsed().as_secs_f32().min(0.05);
            self.springs_at = Instant::now();
            // what is under the pointer, and the place that is drawn again while it swells (hover.rs)
            let (w, h) = (self.w(), self.h());
            let screen = Rect::new(0, 0, w, h);
            let (on, area): (Vec<String>, Rect) = if self.login.is_some() {
                (vec![], screen)
            } else if let Some(l) = self.ctx_live() {
                // the right-click menu (desktop.phf) is over everything: only its rows light
                let (dx, w, h) = self.ctx_from();
                (phai_display::desktop::hover_keys(&l, w, h, self.ptr.0 as i32 - dx, self.ptr.1 as i32), phai_display::desktop::paper(&l, w, h).map_or(screen, |r| Rect::new(r.x + dx, r.y, r.w, r.h).grow(4)))
            } else if self.quick_open && phai_display::quick::panel(self.w(), menubar_h()).contains(self.ptr.0 as i32, self.ptr.1 as i32) {
                // การตั้งค่าด่วน (quick.phf): its switch, arrow or round key under the pointer lights
                (phai_display::quick::hover_keys(&self.quick_view(), w, menubar_h(), self.ptr.0 as i32, self.ptr.1 as i32), phai_display::quick::panel(w, menubar_h()).grow(4))
            } else if self.bell.open && self.bell.area(self.w(), self.h(), now_unix()).contains(self.ptr.0 as i32, self.ptr.1 as i32) {
                // ระฆังแจ้งเตือน (bell.phf): its button or its notice's under the pointer lights
                let now = now_unix();
                (self.bell.hover_keys(w, h, now, self.ptr.0 as i32, self.ptr.1 as i32), self.bell.area(w, h, now).grow(4))
            } else if let Some(m) = &self.phai_menu {
                // the Phai menu (topbar.phf's menu `start`) is over the desktop: only its rows light
                (phai_display::phai_menu::hover_keys(m, w, self.ptr.0 as i32, self.ptr.1 as i32), phai_display::phai_menu::covers(m, w))
            } else if let Some(l) = &self.menu {
                let area = phai_display::programs::area(l, w, h);
                (phai_display::programs_ui::FORM.hover_keys(shell::to_surface(area), l, self.ptr.0 as i32, self.ptr.1 as i32), area.grow(12))
            } else {
                match self.hit(self.ptr.0 as i32, self.ptr.1 as i32) {
                    // the top bar's titles and tabs light as the form lights them
                    Hit::Start | Hit::Lang | Hit::Sound | Hit::Drive | Hit::Bell | Hit::Tab(_) | Hit::Bar => {
                        let area = shell::to_surface(phai_display::topbar::area(self.w()));
                        (phai_display::topbar_ui::FORM.hover_keys(area, &self.bar(), self.ptr.0 as i32, self.ptr.1 as i32), Rect::new(0, 0, w, menubar_h() + 60))
                    }
                    // the dock's tiles swell as the form swells them
                    Hit::DockApp(_) | Hit::DockWin(_) => {
                        let area = shell::to_surface(phai_display::dock::area(self.w(), self.h()));
                        (phai_display::dock_ui::FORM.hover_keys(area, &self.dock(), self.ptr.0 as i32, self.ptr.1 as i32), Rect::new(0, h - BOTTOM - 200, w, BOTTOM + 200))
                    }
                    // the desktop's icons (desktop.phf) swell as the form swells them
                    Hit::DeskIcon(_) => (phai_display::desktop::icon_hover_keys(&phai_display::desktop::icons(self.live, self.settings.icon_px), w, h, self.ptr.0 as i32, self.ptr.1 as i32), Rect::new(0, menubar_h(), 140, h - menubar_h())),
                    // the notice's buttons (notice.phf) light as the form lights them
                    Hit::Notice(_) => (phai_display::notice::hover_keys(w, self.ptr.0 as i32, self.ptr.1 as i32), phai_display::notice::area(w).grow(24)),
                    Hit::Update(_) => (self.update_card().map(|n| phai_display::update_card::hover_keys(w, self.notice.is_some(), n, self.ptr.0 as i32, self.ptr.1 as i32)).unwrap_or_default(), phai_display::update_card::area(w, self.notice.is_some()).grow(24)),
                    Hit::PowerAsk(_) => (self.power_ask.as_ref().map(|a| phai_display::power_ask::hover_keys(w, h, a, self.ptr.0 as i32, self.ptr.1 as i32)).unwrap_or_default(), screen),
                    Hit::Secure => (self.secure.as_ref().map(|p| phai_display::secure::hover_keys(w, h, p, self.ptr.0 as i32, self.ptr.1 as i32)).unwrap_or_default(), screen),
                    Hit::Win(i, Part::Close) => (vec![format!("light{}.0", self.shown().iter().position(|&s| s == i).unwrap_or(i))], self.content(&self.wins[i]).map_or(screen, |(r, _)| Rect::new(r.right() - 80, r.y - title_h(), 80, title_h()))),
                    Hit::Win(i, Part::Maximize) => (vec![format!("light{}.1", self.shown().iter().position(|&s| s == i).unwrap_or(i))], self.content(&self.wins[i]).map_or(screen, |(r, _)| Rect::new(r.right() - 80, r.y - title_h(), 80, title_h()))),
                    Hit::Win(i, Part::Minimize) => (vec![format!("light{}.2", self.shown().iter().position(|&s| s == i).unwrap_or(i))], self.content(&self.wins[i]).map_or(screen, |(r, _)| Rect::new(r.right() - 80, r.y - title_h(), 80, title_h()))),
                    Hit::Win(i, Part::Content) if self.wins[i].client == ABOUT => {
                        // a button or a row of Phai's own windows
                        let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
                        let mut keys: Vec<String> = Vec::new();
                        // the installer's buttons (setup_*.phf) light as its page's form lights them
                        if let (Some((r, _)), SETUP_WIN) = (self.content(&self.wins[i]), self.wins[i].toplevel) {
                            keys.extend(phai_display::setup::hover_keys(r, &self.setup, x, y));
                        }
                        // the password window's buttons (sudo.phf) light as the form lights them
                        if let (Some((r, _)), SUDO_WIN) = (self.content(&self.wins[i]), self.wins[i].toplevel) {
                            keys.extend(phai_display::sudo::hover_keys(r, &self.sudo, x, y));
                        }
                        if let (Some((r, _)), MACHINE_WIN) = (self.content(&self.wins[i]), self.wins[i].toplevel) {
                            keys.extend(phai_display::about::hover_keys(r, &self.machine, x, y));
                        }
                        if let (Some((r, _)), SERVER_WIN) = (self.content(&self.wins[i]), self.wins[i].toplevel) {
                            keys.extend(phai_display::server_manager_ui::FORM.hover_keys(shell::to_surface(r), &phai_display::server_manager::live(&self.server), x, y));
                        }
                        (keys, self.content(&self.wins[i]).map_or(screen, |(r, _)| r.grow(8)))
                    }
                    _ => (vec![], screen),
                }
            };
            // the server manager's pill follows the page; a toast drops in when it appears
            phai_display::server_manager_ui::FORM.aim(&phai_display::server_manager::live(&self.server), &mut self.springs);
            match &self.toast {
                Some((t, _)) if self.toast_seen.as_deref() != Some(t.as_str()) => {
                    self.toast_seen = Some(t.clone());
                    self.springs.set("@toast", 0.0);
                    self.springs.aim("@toast", 1.0);
                }
                None => self.toast_seen = None,
                _ => {}
            }
            if let Some(r) = self.hover.step(&mut self.springs, on, area, dt, screen) {
                self.damage = self.damage.union(&r);
            }
        }

        /// The words of an icon the pointer rests on (tips.rs): the top bar's titles, a window's lights.
        fn tip_tick(&mut self) {
            let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
            let busy = self.login.is_some() || self.menu.is_some() || self.ctx.is_some() || self.phai_menu.is_some() || self.quick_open || self.bell.open || self.switcher.is_some() || self.drag.is_some() || self.power_ask.is_some() || self.secure.is_some();
            let on = if busy {
                None
            } else {
                match self.hit(x, y) {
                    Hit::Start | Hit::Lang | Hit::Sound | Hit::Drive | Hit::Bell => phai_display::topbar::hit(&self.bar(), self.w(), x, y),
                    Hit::Win(i, p @ (Part::Close | Part::Maximize | Part::Minimize)) => self.content(&self.wins[i]).map(|(r, _)| match p {
                        Part::Close => ("close".to_string(), shell::button(r, 0)),
                        Part::Maximize if self.wins[i].saved.is_some() => ("restore".to_string(), shell::button(r, 1)),
                        Part::Maximize => ("maximize".to_string(), shell::button(r, 1)),
                        _ => ("minimize".to_string(), shell::button(r, 2)),
                    }),
                    _ => None,
                }
            };
            let on = on.and_then(|(name, r)| Some((phai_display::tips::words(&name, self.english())?, r)));
            let was = self.tip.now();
            if self.tip.step(on, self.pressed_at.is_some(), Instant::now()) {
                if let Some((_, near)) = was.or(self.tip.now()) {
                    self.damage = self.damage.union(&shell::tip_area(near, self.whole_of(self.beyond(near.x))));
                }
            }
        }

        /// The dock hides while the window in front is maximized or full screen, and comes back at
        /// the screen's bottom edge, while something is carried there, with the program panel or the
        /// switcher (dock::AutoHide; the owner, 2026-12-21: "ถ้าเปิด window maximized ให้ซ่อน dock ด้านล่าง").
        fn dock_tick(&mut self) {
            let ms = (self.dock_at.elapsed().as_millis() as u64).min(100);
            self.dock_at = Instant::now();
            let (h, y) = (self.h(), self.ptr.1 as i32);
            // of the windows on this screen: the bar and the dock are its alone
            let front = match self.span {
                None => self.focus.and_then(|k| self.index(k)).filter(|&i| !self.wins[i].minimized && self.wins[i].placed),
                Some(_) => (0..self.wins.len()).rev().find(|&i| !self.wins[i].minimized && self.wins[i].placed && !self.there(i)),
            };
            let y = if self.beyond(self.ptr.0 as i32) { h / 2 } else { y };
            // a dialog of a maximized program is in front of it, not in its place
            let large = |i: usize| self.wins[i].saved.is_some() || self.wins[i].full;
            let dialog = |i: usize| {
                let w = &self.wins[i];
                let child = self.clients.get(&w.client).is_some_and(|c| c.windows.iter().any(|v| v.toplevel == w.toplevel && v.child));
                child && (0..self.wins.len()).any(|j| self.wins[j].client == w.client && !self.wins[j].minimized && large(j))
            };
            let maximized = self.login.is_none() && front.is_some_and(|i| large(i) || dialog(i));
            let full = self.full_front();
            let top = phai_display::dock::area(self.w(), h).y - 8;
            let seen = phai_display::dock::Seen {
                maximized,
                at_edge: y >= h - phai_display::dock::EDGE_BAND,
                on_dock: self.dock_hide.hidden < 1.0 && y >= top,
                dragging: (self.drag.is_some() || self.dock_held.is_some()) && y >= h - shell::BOTTOM,
                asked: self.menu.is_some() || self.switcher.is_some(),
            };
            if self.dock_hide.step(ms, self.settings.dock_hide, seen, shell::anim_ms(shell::Anim::DockSlide)) {
                phai_display::dock::set_dropped(self.dock_hide.offset());
                self.full = true;
            }
            // the top bar the same way, at the top edge; a film over the whole screen has none to bring, and the corner of
            // the window's lights calls none: they would slide away from under the pointer that came to press them
            let lights = front.is_some_and(|i| self.wins[i].saved.is_some()) && shell::by_lights(self.w(), self.ptr.0 as i32);
            let seen = phai_display::dock::Seen {
                maximized,
                at_edge: !full && !lights && y < phai_display::dock::EDGE_BAND,
                on_dock: !full && self.bar_hide.hidden < 1.0 && y < menubar_h() + 8,
                dragging: false,
                asked: !full && (self.menu.is_some() || self.phai_menu.is_some() || self.quick_open || self.bell.open || self.switcher.is_some()),
            };
            if self.bar_hide.step(ms, self.settings.dock_hide, seen, shell::anim_ms(shell::Anim::DockSlide)) {
                phai_display::topbar::set_up(self.bar_hide.offset_of(menubar_h()));
                self.full = true;
            }
            if self.settings.dock_hide {
                let at = phai_display::topbar::pushed(shell::maximized(self.w(), h).y, phai_display::topbar::up());
                let split = self.span.map_or(i32::MAX, |s| s.x);
                for w in self.wins.iter_mut().filter(|w| w.saved.is_some() && !w.full && w.y != at && w.x < split) {
                    w.y = at;
                    self.full = true;
                }
            }
        }

        /// The maximized windows told their place again (the dock's setting changed it).
        fn remaximize(&mut self) {
            let m = shell::maximized(self.w(), self.h());
            for i in 0..self.wins.len() {
                if self.wins[i].saved.is_none() || self.wins[i].full || self.there(i) {
                    continue;
                }
                (self.wins[i].x, self.wins[i].y) = (m.x, m.y);
                let key = (self.wins[i].client, self.wins[i].toplevel);
                let (cw, ch, states) = self.told(i, self.focus == Some(key));
                if let Some(c) = self.clients.get_mut(&key.0) {
                    let _ = c.configure(key.1, cw, ch, &states);
                }
            }
            self.full = true;
        }

        /// Moves the animations on: the parts of the screen they cover are drawn again; finished
        /// ones go.
        fn animate(&mut self) {
            if self.ghosts.is_empty() {
                (self.backdrop, self.own_size) = (None, None);
                return;
            }
            let mut area = self.ghost_damage;
            for g in &self.ghosts {
                area = area.union(&g.area());
            }
            // a move that arrived melts into the window once the program has drawn it at its new size, never into its old
            // picture (the owner, 2026-12-28: "ภาพมันจะ refresh แล้ว set ใหม่ กระพริบแป๊บนึง")
            for k in 0..self.ghosts.len() {
                let g = &self.ghosts[k];
                let Some((key, wanted, was)) = g.whose.filter(|_| g.melt.is_none()) else { continue };
                let mut now = None;
                let (wanted, was) = match g.steps {
                    Some(_) => {
                        self.step_size(k);
                        area = area.union(&self.ghost_damage.here);
                        // there when it has the last size it was told, or whole letters near it
                        now = self.ghosts[k].steps.as_ref().and_then(|s| self.size_now(key, s));
                        let near = now.is_none_or(|n| (n.0 - wanted.0).abs() <= 32 && (n.1 - wanted.1).abs() <= 48);
                        let last = self.ghosts[k].steps.as_ref().is_some_and(|s| s.last && s.told.is_none_or(|(_, at)| at.elapsed().as_millis() >= 30 || s.shown == wanted));
                        if near && last { (wanted, (0, 0)) } else { ((-1, -1), now.unwrap_or((0, 0))) }
                    }
                    None => (wanted, was),
                };
                let g = &self.ghosts[k];
                let Some(over) = g.start.elapsed().as_millis().checked_sub(g.ms()) else { continue };
                let i = self.index(key);
                let now = now.or_else(|| i.and_then(|i| self.content(&self.wins[i])).map(|(r, _)| (r.w, r.h)));
                if shell::morph_arrived(now, was, wanted, over as u64) {
                    self.ghosts[k].melt = Some(Instant::now());
                    if let Some(i) = i {
                        self.wins[i].hidden_until = None;
                    }
                    self.own_size = None;
                    self.full = true;
                }
            }
            let before = self.ghosts.len();
            self.ghosts.retain(|g| match (g.whose, g.melt) {
                (Some(_), None) => true,
                (_, Some(m)) => m.elapsed().as_millis() < u128::from(shell::MELT_MS),
                _ => g.start.elapsed().as_millis() < g.ms() + 20,
            });
            if self.ghosts.len() != before {
                // a window that came out shows now
                self.full = true;
            }
            if self.ghosts.is_empty() {
                self.backdrop = None;
            }
            self.ghost_damage = area;
        }

        /// Win+D: every window put down, the desktop in view; again, those same windows back as they
        /// were (unless one was opened or brought up since: then only putting down, as Windows does).
        fn show_desktop(&mut self) {
            let up: Vec<Key> = self.wins.iter().filter(|w| !w.minimized && w.placed && !(w.client == ABOUT && matches!(w.toplevel, SUDO_WIN))).map(|w| (w.client, w.toplevel)).collect();
            if up.is_empty() && !self.desktop_shown.is_empty() {
                for key in std::mem::take(&mut self.desktop_shown) {
                    if let Some(i) = self.index(key) {
                        self.wins[i].minimized = false;
                        self.raise(key);
                        self.set_focus(Some(key));
                    }
                }
            } else {
                for key in &up {
                    if let Some(i) = self.index(*key) {
                        self.wins[i].minimized = true;
                    }
                }
                self.desktop_shown = up;
                self.set_focus(None);
            }
            self.full = true;
        }

        fn minimize(&mut self, i: usize) {
            if self.locked(i) {
                return;
            }
            // it fades where it stands, or pours into its dock tile when the genie is chosen
            let tile = self.dock_tile(i).filter(|_| self.settings.genie);
            self.ghost(i, tile);
            self.wins[i].minimized = true;
            let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
            self.set_focus(top);
            self.full = true;
        }

        /// Full screen (xdg_toplevel set_fullscreen, X's _NET_WM_STATE_FULLSCREEN): the window at
        /// (0, 0) the screen's size, unframed, told it is full screen (xdg state 2), in front; the menu
        /// bar and the dock neither drawn nor pressed while it is the front window. Back: where it
        /// was, or maximized again when it was. Asked twice the same way: nothing.
        fn set_full(&mut self, i: usize, on: bool) {
            if self.wins[i].full == on {
                return;
            }
            let key = (self.wins[i].client, self.wins[i].toplevel);
            // Phai's own windows of a fixed size stay as they are, as for maximize
            if key.0 == ABOUT && !stretches(key.1) {
                return;
            }
            let shot = self.shot_now(i);
            let there = self.there(i);
            let whole = self.whole_of(there);
            if on {
                let Some((r, _)) = self.content(&self.wins[i]) else { return };
                self.wins[i].full_max = self.wins[i].saved.is_some();
                if self.wins[i].saved.is_none() {
                    self.wins[i].zone = self.wins[i].snap.take();
                    self.wins[i].saved = Some(self.wins[i].zone.map(|(_, b)| b).unwrap_or(r));
                }
                self.wins[i].full = true;
                (self.wins[i].x, self.wins[i].y) = (whole.x, whole.y);
                let (sw, sh) = (whole.w, whole.h);
                // a maximized one is told it still is: it asks for nothing else as it comes back
                let large = self.wins[i].full_max;
                self.morph(i, shot, Rect::new(whole.x, whole.y, sw, sh), if large { &[1, 2, 4] } else { &[2, 4] });
                self.wins[i].minimized = false;
                self.raise(key);
                self.set_focus(Some(key));
            } else {
                self.wins[i].full = false;
                let (cw, ch, states) = if self.wins[i].full_max {
                    let m = self.max_of(there);
                    (self.wins[i].x, self.wins[i].y) = (m.x, m.y);
                    (m.w, m.h, vec![1u32, 4])
                } else {
                    let s = self.back_to(i).unwrap_or_else(|| self.max_of(there));
                    (self.wins[i].x, self.wins[i].y) = (s.x, s.y);
                    (s.w, s.h, vec![4u32])
                };
                self.wins[i].full_max = false;
                let to = Rect::new(self.wins[i].x, self.wins[i].y, cw, ch);
                self.morph(i, shot, to, &states);
            }
            self.backdrop = None;
            self.full = true;
        }

        /// The window in front is full screen (the menu bar and the dock stand aside for it).
        fn full_front(&self) -> bool {
            (0..self.wins.len()).rev().find(|&i| !self.wins[i].minimized && self.wins[i].placed && !self.there(i)).is_some_and(|i| self.wins[i].full)
        }

        /// Where window `i` goes back to from maximized or full screen: the zone it was in, or its own place (the owner,
        /// 2026-12-28: "อยากให้คืน state เก่า").
        fn back_to(&mut self, i: usize) -> Option<Rect> {
            let there = self.there(i);
            let win = &mut self.wins[i];
            let own = win.saved.take()?;
            win.snap = win.zone.take();
            let zone = win.snap.map(|(z, _)| z);
            Some(zone.map_or(own, |z| self.zone_of(there, z)))
        }

        fn toggle_max(&mut self, i: usize) {
            if self.locked(i) {
                return;
            }
            let key = (self.wins[i].client, self.wins[i].toplevel);
            // full screen: back from it first (maximize while full screen is the way out of it)
            if self.wins[i].full {
                self.set_full(i, false);
                return;
            }
            // Phai's own windows of a fixed size (the installer, the password box) stay as they are
            if key.0 == ABOUT && !stretches(key.1) {
                return;
            }
            // nor does a dialog, which says it has one size
            if self.clients.get(&key.0).is_some_and(|c| c.one_size(key.1)) {
                return;
            }
            let Some((r, _)) = self.content(&self.wins[i]) else { return };
            // pressed again on the way: its own size is where it was going, not the one it has just now
            let r = self.meant(key).map_or(r, |(w, h)| Rect::new(self.wins[i].x, self.wins[i].y, w, h));
            let shot = self.shot_now(i);
            let there = self.there(i);
            let (cw, ch, states) = match self.back_to(i) {
                Some(s) => {
                    self.wins[i].x = s.x;
                    self.wins[i].y = s.y;
                    (s.w, s.h, vec![4u32])
                }
                None => {
                    self.wins[i].zone = self.wins[i].snap.take();
                    self.wins[i].saved = Some(self.wins[i].zone.map(|(_, b)| b).unwrap_or(r));
                    let m = self.max_of(there);
                    self.wins[i].x = m.x;
                    self.wins[i].y = m.y;
                    (m.w, m.h, vec![1u32, 4])
                }
            };
            let to = Rect::new(self.wins[i].x, self.wins[i].y, cw, ch);
            self.morph(i, shot, to, &states);
            self.full = true;
        }

        /// The installer from the CD (installing, not trying Phai): closed, made small or large by
        /// nothing, Alt+F4 included; left only by its own ยกเลิกการติดตั้ง or ลองใช้ก่อน (the owner,
        /// 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close หน้าต่างออก").
        fn locked(&self, i: usize) -> bool {
            self.bare() && self.wins.get(i).is_some_and(|w| (w.client, w.toplevel) == (ABOUT, SETUP_WIN))
        }

        fn close(&mut self, i: usize) {
            if self.locked(i) {
                return;
            }
            let w = &self.wins[i];
            if w.client == ABOUT {
                if w.toplevel == SETUP_WIN && self.setup.page == 1 {
                    // not while it installs
                    return;
                }
                if w.toplevel == SUDO_WIN {
                    self.sudo_close();
                    return;
                }
                self.remember_place(i);
                let tile = self.dock_tile(i).filter(|_| self.settings.genie);
                self.ghost(i, tile);
                self.wins.remove(i);
                let top = self.wins.iter().rev().find(|w| !w.minimized && w.placed).map(|w| (w.client, w.toplevel));
                self.focus = None;
                self.set_focus(top);
            } else if let Some(c) = self.clients.get_mut(&w.client) {
                let _ = c.close(w.toplevel);
            }
            self.full = true;
        }

        /// The windows drawn, bottom to top, as indexes into `wins`.
        fn shown(&self) -> Vec<usize> {
            let now = Instant::now();
            (0..self.wins.len()).filter(|&i| !self.wins[i].minimized && self.wins[i].placed && self.wins[i].hidden_until.is_none_or(|t| t <= now) && self.content(&self.wins[i]).is_some()).collect()
        }

        /// The windows the dock knows, as indexes into `wins`, in the order they were opened.
        fn listed(&self) -> Vec<usize> {
            let mut v: Vec<usize> = (0..self.wins.len()).filter(|&i| self.wins[i].placed).collect();
            v.sort_by_key(|&i| self.wins[i].born);
            v
        }

        /// Whose window `wins[i]` is, for the dock.
        /// A window's title: Phai's own by name, a program's as it set it (else its app id).
        fn title_of(&self, i: usize) -> String {
            let w = &self.wins[i];
            if w.client == ABOUT {
                return match w.toplevel {
                    SETUP_WIN => if shell::server() { self.setup.say("ติดตั้งเซิร์ฟเวอร์ไผ่", "Install Phai Server") } else { self.setup.say("ติดตั้งเดสก์ท็อปไผ่", "Install Phai Desktop") },
                    // Phai's own programs by their whole name, as every program's window: ตั้งค่าไผ่ · Phai Settings
                    CONTROL_WIN | SERVER_WIN => {
                        let cmd = if w.toplevel == CONTROL_WIN { "settings" } else { "server-manager" };
                        return shell::app_index(cmd).map(|j| shell::apps()[j].full()).unwrap_or_else(|| cmd.to_string());
                    }
                    SUDO_WIN => "ยืนยันเจ้าของเครื่อง",
                    MACHINE_WIN => phai_display::about::title(),
                    _ => phai_display::showcase::title(),
                }
                .to_string();
            }
            let win = self.clients.get(&w.client).and_then(|c| c.windows.iter().find(|x| x.toplevel == w.toplevel));
            match win {
                Some(x) if !x.title.is_empty() => x.title.clone(),
                // a dialog that says no name: its program's, never the name its windows are known by
                Some(x) if !x.app_id.is_empty() => match self.owner_of(i) {
                    shell::Owner::App(a) => shell::apps()[a].full(),
                    _ => x.app_id.clone(),
                },
                _ => "โปรแกรม".into(),
            }
        }

        /// The text size changed (แผงควบคุม > หน้าตา): every word Phai draws and what holds them
        /// grow at once; the menu bar's new height moves the windows; it is kept in desktop.conf,
        /// and programs opened from now on get it (GDK_DPI_SCALE, the terminal's font,
        /// PHAI_TEXT_PX for Phai Studio's programs).
        fn set_text_size(&mut self, px: i32) {
            if px == shell::text_px() {
                return;
            }
            shell::set_text_px(px);
            self.settings.text_px = shell::text_px();
            self.save_settings();
            let (w, h) = (self.w(), self.h());
            self.relayout(w, h);
            self.cp_fill();
            self.toast(format!("ขนาดตัวอักษร {} px · โปรแกรมที่เปิดใหม่จะใช้ขนาดนี้", shell::text_px()));
            self.full = true;
        }

        /// The Phai menu opened: the programs opened lately by their Thai names, the person's name.
        fn open_phai_menu(&self) -> phai_surface::menu::Menu {
            let names: Vec<String> = self.recent.iter().map(|c| shell::app_index(c).map(|i| shell::apps()[i].name().to_string()).unwrap_or_else(|| c.clone())).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let person = self.person.as_ref().map(|a| a.full_name.clone()).unwrap_or_default();
            phai_display::phai_menu::open(self.w(), self.h(), &person, &names)
        }

        /// What the Phai menu's row does.
        fn phai_item(&mut self, it: phai_display::phai_menu::PhaiItem) {
            use phai_display::phai_menu::PhaiItem as P;
            self.phai_menu = None;
            match it {
                P::About => self.open_machine(),
                P::Settings => self.open_settings(),
                P::Center => self.launch("phai-center"),
                P::Recent => {}
                P::ForceQuit => self.force_quit_list(phai_display::phai_menu::corner(self.w())),
                P::Sleep => {
                    let state = self.power.caps.sleep.unwrap_or("mem");
                    self.suspend(state);
                }
                P::Restart => self.ask_power(phai_display::power_ask::Act::Restart),
                P::Shutdown => self.ask_power(phai_display::power_ask::Act::Shutdown),
                P::Lock => self.lock(),
                P::Logout => self.logout(),
            }
            self.full = true;
        }

        /// บังคับปิดโปรแกรม (Ctrl+Alt+Esc, or the Phai menu): the open windows, a click ends one.
        fn force_quit_list(&mut self, at: (i32, i32)) {
            let mut rows = vec![];
            for i in self.listed() {
                let key = (self.wins[i].client, self.wins[i].toplevel);
                rows.push((format!("บังคับปิด {}", self.title_of(i)), "close", true, CtxAct::Kill(key)));
            }
            if rows.is_empty() {
                self.toast("ไม่มีโปรแกรมเปิดอยู่".into());
                return;
            }
            self.menu = None;
            self.quick_open = false;
            self.bell.open = false;
            self.ctx = Some(Ctx { at, rows });
            self.full = true;
        }

        /// A program ended at once (SIGKILL), every window of it going; Phai's own window closed.
        fn force_quit(&mut self, k: Key) {
            if k.0 == ABOUT {
                if let Some(i) = self.index(k) {
                    self.close(i);
                }
                return;
            }
            extern "C" {
                fn kill(pid: i32, sig: i32) -> i32;
            }
            match self.clients.get(&k.0).and_then(|c| c.pid()) {
                Some(pid) if pid != std::process::id() as i32 => {
                    // SAFETY: kill(2) on the program's own process, by its socket's credentials.
                    unsafe { kill(pid, 9) };
                    self.toast("ปิดโปรแกรมแล้ว".into());
                }
                _ => self.toast("ปิดโปรแกรมนี้ไม่ได้".into()),
            }
        }

        /// Alt+Tab: the windows, the one in front first, then the others down the pile, the
        /// minimized last; each one's picture (a program's buffer, Phai's own from the screen),
        /// its title and its program's icon.
        fn switcher_open(&mut self, back: bool) {
            let shown = self.shown();
            let mut order: Vec<usize> = shown.iter().rev().copied().collect();
            for i in self.listed() {
                if !order.contains(&i) {
                    order.push(i);
                }
            }
            if order.is_empty() {
                return;
            }
            let mut cards = vec![];
            let scale = self.canvas.scale;
            for &i in &order {
                let w = &self.wins[i];
                // made small once, for its card (switcher.rs): not the window's whole picture
                let pic = if w.client == ABOUT {
                    match self.content(w) {
                        Some((r, _)) if shown.contains(&i) => {
                            let (px, pw, ph, _) = self.snap_of(shell::outline(r, true), 0.0);
                            switcher::picture(&px, pw, ph, scale)
                        }
                        _ => None,
                    }
                } else {
                    self.clients.get(&w.client).and_then(|c| c.pictures.get(&w.surface)).and_then(|p| switcher::picture(&p.px, p.w, p.h, scale))
                };
                let icon = match self.owner_of(i) {
                    shell::Owner::App(a) => shell::apps()[a].icon,
                    shell::Owner::Other(id) => match shell::own_icon(&id) {
                        "" => "window",
                        own => own,
                    },
                };
                cards.push((pic, self.title_of(i), icon, (w.client, w.toplevel)));
            }
            let n = cards.len();
            let chosen = if n == 1 { 0 } else if back { n - 1 } else { 1 };
            self.switcher = Some((cards, chosen));
            self.switcher_stays = false;
            self.menu = None;
            self.ctx = None;
            self.quick_open = false;
            self.bell.open = false;
            self.full = true;
        }

        /// Whether a window can be put in a zone: a program's (but a dialog, of one size), or Phai's own that stretch.
        fn snappable(&self, i: usize) -> bool {
            let w = &self.wins[i];
            if w.client == ABOUT { stretches(w.toplevel) } else { !self.clients.get(&w.client).is_some_and(|c| c.one_size(w.toplevel)) }
        }

        /// A window put in a zone; the whole area is maximizing.
        fn snap_to(&mut self, i: usize, z: shell::Zone) {
            if !self.snappable(i) {
                return;
            }
            if z == (0, 0, 12, 12) {
                if self.wins[i].saved.is_none() {
                    self.toggle_max(i);
                }
                return;
            }
            let Some((now, _)) = self.content(&self.wins[i]) else { return };
            let now = self.meant((self.wins[i].client, self.wins[i].toplevel)).map_or(now, |(w, h)| Rect::new(self.wins[i].x, self.wins[i].y, w, h));
            let there = self.there(i);
            let shot = self.shot_now(i);
            // its own size, not the whole screen's it may have now
            let own = self.wins[i].saved;
            if own.is_some() {
                let _ = self.back_to(i);
            }
            let before = self.wins[i].snap.map(|s| s.1).or(own).unwrap_or(now);
            let r = self.zone_of(there, z);
            let key = (self.wins[i].client, self.wins[i].toplevel);
            self.wins[i].snap = Some((z, before));
            self.wins[i].x = r.x;
            self.wins[i].y = r.y;
            // one of Phai's own keeps its own size there
            self.morph(i, shot.filter(|_| key.0 != ABOUT), r, &[4]);
            self.raise(key);
            self.set_focus(Some(key));
            self.full = true;
        }

        /// Out of its zone, at the size it had, where `x` (the pointer) holds its title bar.
        fn unsnap(&mut self, i: usize) -> Option<(i32, i32)> {
            let (_, before) = self.wins[i].snap.take()?;
            self.full = true;
            Some((before.w, before.h))
        }

        /// Win+arrows: left and right halves, up the whole area, down back (or down to the dock).
        fn snap_key(&mut self, code: u16) {
            let Some(i) = self.focus.and_then(|f| self.index(f)) else { return };
            let z = self.wins[i].snap.map(|s| s.0);
            let maxed = self.wins[i].saved.is_some();
            match code {
                phai_input::KEY_LEFT => self.snap_to(i, if z == Some((6, 0, 6, 12)) { (0, 0, 12, 12) } else { (0, 0, 6, 12) }),
                phai_input::KEY_RIGHT => self.snap_to(i, if z == Some((0, 0, 6, 12)) { (0, 0, 12, 12) } else { (6, 0, 6, 12) }),
                phai_input::KEY_UP => self.snap_to(i, (0, 0, 12, 12)),
                _ => {
                    if maxed {
                        self.toggle_max(i);
                    } else if let Some((_, before)) = self.wins[i].snap {
                        // back where it was before it was put in the zone
                        let shot = self.shot_now(i);
                        self.unsnap(i);
                        self.wins[i].x = before.x;
                        self.wins[i].y = before.y;
                        let own = self.wins[i].client == ABOUT;
                        self.morph(i, shot.filter(|_| !own), before, &[4]);
                    } else {
                        self.minimize(i);
                    }
                }
            }
        }

        /// Alt let go: the window chosen comes forward (from the dock if it was minimized).
        fn switcher_done(&mut self) {
            if let Some((cards, chosen)) = self.switcher.take() {
                if let Some(k) = cards.get(chosen).map(|c| c.3) {
                    if let Some(i) = self.index(k) {
                        self.wins[i].minimized = false;
                    }
                    self.raise(k);
                    self.set_focus(Some(k));
                }
                self.full = true;
            }
        }

        fn owner_of(&self, i: usize) -> shell::Owner {
            let w = &self.wins[i];
            if w.client == ABOUT {
                let cmd = match w.toplevel {
                    SETUP_WIN => "setup",
                    CONTROL_WIN => "settings",
                    // a window of its own name, no program of the dock's
                    MACHINE_WIN => "phai-machine",
                    // the program the password is for (Phai DHCP, ผู้ใช้), else the admin terminal
                    SUDO_WIN if self.sudo_host.is_some() => "server-manager",
                    SUDO_WIN if self.sudo_remove.is_some() => "settings",
                    SUDO_WIN => {
                        // the program that will run (phai-font-manager --for-all FILE is ฟอนต์'s)
                        let asked = self.sudo_then.first().map(String::as_str).unwrap_or("");
                        let asked = if asked == "phai-users" { "users" } else { asked };
                        if let Some(i) = shell::app_index(&asked) {
                            return shell::Owner::App(i);
                        }
                        "admin-terminal"
                    }
                    SERVER_WIN => "server-manager",
                    _ => "about",
                };
                return shell::app_index(cmd).map(shell::Owner::App).unwrap_or(shell::Owner::Other(cmd.into()));
            }
            let win = self.clients.get(&w.client).and_then(|c| c.windows.iter().find(|x| x.toplevel == w.toplevel));
            win.map(|x| shell::owner(&x.app_id, &x.title)).unwrap_or(shell::Owner::Other(String::new()))
        }

        /// A click on a program in the dock that has windows open: the newest comes to the front;
        /// when one of them is in front already, the next one does, or, when it has only the one,
        /// it goes down to the dock. False when it has no window (so it is started).
        fn activate(&mut self, owner: &shell::Owner) -> bool {
            let mut mine: Vec<usize> = (0..self.wins.len()).filter(|&i| self.wins[i].placed && self.owner_of(i) == *owner).collect();
            if mine.is_empty() {
                return false;
            }
            mine.sort_by_key(|&i| self.wins[i].born);
            let key = |d: &Self, i: usize| (d.wins[i].client, d.wins[i].toplevel);
            let front = mine.iter().position(|&i| self.focus == Some(key(self, i)));
            let pick = match front {
                Some(p) if mine.len() == 1 => {
                    self.minimize(mine[p]);
                    None
                }
                Some(p) => Some(mine[(p + 1) % mine.len()]),
                None => mine.iter().copied().filter(|&i| !self.wins[i].minimized).last().or(mine.last().copied()),
            };
            if let Some(i) = pick {
                let was_down = self.wins[i].minimized;
                self.wins[i].minimized = false;
                if was_down {
                    self.launched_from = None;
                    self.come_out(i);
                }
                let k = key(self, i);
                self.set_focus(Some(k));
            }
            self.full = true;
            true
        }

        /// The installer alone on the screen: from the CD and not trying Phai.
        fn bare(&self) -> bool {
            self.live && !self.trying
        }

        /// The top bar's form state as it stands (topbar.phf): what a click or the pointer meets
        /// there. The tabs' words do not move anything, so they are left out.
        fn bar(&self) -> phai_surface::Live {
            let tabs = (0..self.listed().len()).map(|k| phai_surface::menu::BarTab { name: format!("tab{k}"), ..Default::default() }).collect();
            phai_display::topbar::live(&phai_display::topbar::Status {
                tabs,
                installing: self.bare(),
                programs_open: self.menu.is_some(),
                thai: self.kb.group == 1,
                caps: self.kb.caps,
                clock: phai_display::topbar::clock(&shell::when(now_unix())),
                volume: self.volume,
                battery: self.battery,
                drives: self.drives.len(),
                unread: self.bell.unread(),
                bell_open: self.bell.open,
            })
        }

        /// What on the top bar is at (x, y), if the bar is there.
        fn bar_hit(&self, x: i32, y: i32) -> Option<Hit> {
            if y < 0 || y >= menubar_h() - phai_display::topbar::up() {
                return None;
            }
            let hit = phai_display::topbar::hit(&self.bar(), self.w(), x, y);
            Some(match hit.as_ref().map(|(n, _)| n.as_str()) {
                Some("start") => Hit::Start,
                Some("lang") => Hit::Lang,
                // the battery and the sound both open การตั้งค่าด่วน; the wheel over either changes the volume
                Some("sound" | "battery") => Hit::Sound,
                Some("drive") => Hit::Drive,
                Some("bell") => Hit::Bell,
                Some(n) => phai_display::topbar::tab_of(n).map_or(Hit::Bar, Hit::Tab),
                None => Hit::Bar,
            })
        }

        /// Trying Phai from the CD: the installer goes, the desktop comes (ลองใช้ก่อน, or the
        /// installer closed).
        fn start_trying(&mut self) {
            self.trying = true;
            self.setup.try_first = false;
            // the desktop at its own scale, not the installer's (largest that leaves 800 x 600):
            // trying from a stick on a 2032 x 1422 screen had been 225 %, 903 x 632 units, and
            // ไฟล์ ran off the screen (the owner, 2026-12-07: "การปรับสมดุลหน้าจอมีปัญหาหรือป่าว")
            let pct = shell::start_scale(false, self.settings.scale, self.screen.width as u32, self.screen.height as u32, self.screen.size_mm().map(|m| m.0).unwrap_or(0));
            if pct != (self.canvas.scale * 100.0).round() as u16 {
                self.set_scale(pct);
            }
            self.full = true;
        }

        /// Whether window `i` may be made larger or smaller by its edges: not while it fills the screen, nor Phai's own of
        /// one size, nor a program's that says it has only one.
        fn sizable(&self, i: usize) -> bool {
            let w = &self.wins[i];
            w.client != ABOUT && w.saved.is_none() && !w.full && !self.clients.get(&w.client).is_some_and(|c| c.one_size(w.toplevel))
        }

        /// The window at (x, y), and which part of it.
        fn window_hit(&self, x: i32, y: i32) -> Option<Hit> {
            self.shown().iter().rev().find_map(|&i| {
                let (r, _) = self.content(&self.wins[i])?;
                shell::part_of(r, self.framed(&self.wins[i]), self.sizable(i), x, y).map(|p| Hit::Win(i, p))
            })
        }

        fn hit(&self, x: i32, y: i32) -> Hit {
            // installing from the CD: only the windows (the installer) and the language button
            if self.bare() {
                if let Some(Hit::Lang) = self.bar_hit(x, y) {
                    return Hit::Lang;
                }
                for &i in self.shown().iter().rev() {
                    if let Some((r, _)) = self.content(&self.wins[i]) {
                        if let Some(p) = shell::part_of(r, self.framed(&self.wins[i]), false, x, y) {
                            // the installer is locked: its page alone (no lights, title or grip)
                            if self.locked(i) {
                                return shell::locked_part(p).map_or(Hit::Desktop, |p| Hit::Win(i, p));
                            }
                            return Hit::Win(i, p);
                        }
                    }
                }
                return Hit::Desktop;
            }
            // the security page: over everything, nothing under it reached
            if self.secure.is_some() && self.login.is_none() {
                return Hit::Secure;
            }
            // ปิดเครื่องตอนนี้ไหม: over everything, it alone takes a press until answered; while the
            // programs close, only its own card (the programs' windows answer their questions)
            if let Some(a) = self.power_ask.as_ref().filter(|_| self.login.is_none()) {
                use phai_display::power_ask::Press;
                match phai_display::power_ask::hit(self.w(), self.h(), a, x, y) {
                    Press::Off if a.closing => {}
                    p => {
                        return Hit::PowerAsk(match p {
                            Press::Go => 0,
                            Press::Cancel => 1,
                            Press::Card => 2,
                            Press::Off => 3,
                            Press::Force => 4,
                        })
                    }
                }
            }
            // the second screen: windows and the desktop alone
            if self.beyond(x) {
                return self.window_hit(x, y).unwrap_or(Hit::Desktop);
            }
            if let Some(l) = &self.menu {
                match phai_display::programs::hit(l, self.w(), self.h(), x, y) {
                    Some(Some((it, r))) => return Hit::Menu(it, r),
                    Some(None) => return Hit::MenuPanel,
                    None => {}
                }
            }
            if self.notice.is_some() && self.login.is_none() {
                use phai_display::notice::Press;
                match phai_display::notice::hit(self.w(), x, y) {
                    Some(Press::Details) => return Hit::Notice(0),
                    Some(Press::Close) => return Hit::Notice(1),
                    Some(Press::Card) => return Hit::Notice(2),
                    None => {}
                }
            }
            if let Some(n) = self.update_card() {
                use phai_display::update_card::Press;
                match phai_display::update_card::hit(self.w(), self.notice.is_some(), n, x, y) {
                    Some(Press::See) => return Hit::Update(0),
                    Some(Press::Later) => return Hit::Update(1),
                    Some(Press::Card) => return Hit::Update(2),
                    None => {}
                }
            }
            // a full-screen window in front: no menu bar or dock to press, the window takes it all
            let full = self.full_front();
            if let Some(h) = self.bar_hit(x, y).filter(|_| !full) {
                return h;
            }
            let dock = self.dock();
            match phai_display::dock::hit(&dock, self.w(), self.h(), x, y).filter(|_| !full) {
                Some(phai_display::dock::Tile::App(k)) => return Hit::DockApp(k),
                Some(phai_display::dock::Tile::Win(k)) => return Hit::DockWin(k),
                None if !full && phai_display::dock::bar(&dock, self.w(), self.h()).contains(x, y) => return Hit::Dock,
                None => {}
            }
            if let Some(h) = self.window_hit(x, y) {
                return h;
            }
            // the desktop's icons (desktop.phf; hidden while shell::DESK_ICONS_SHOWN says so)
            let icons = phai_display::desktop::icons(self.live, self.settings.icon_px);
            if let Some(i) = phai_display::desktop::icon_at(&icons, self.w(), self.h(), x, y) {
                return Hit::DeskIcon(i);
            }
            Hit::Desktop
        }

        fn input(&mut self, kind: Kind, e: evdev::Event) {
            // a helper connected: Win+Esc and the bar's หยุด are the person's, first
            if self.share_input(&e) || self.door_input(&e) || self.record_input(&e) {
                return;
            }
            // the lid and the power keys are the power settings' (power.rs), not input
            if let Some(closed) = evdev::lid_event(&e) {
                eprintln!("phai-display: the lid {}", if closed { "closed" } else { "opened" });
                let now = self.power_now();
                let d = self.power.lid(closed, &now, self.english());
                self.power_do(d);
                return;
            }
            if e.kind == EV_KEY && [evdev::KEY_POWER, evdev::KEY_SLEEP, evdev::KEY_SUSPEND].contains(&e.code) {
                if let Some(k) = evdev::power_press(&e) {
                    let now = self.power_now();
                    let d = if k == evdev::KEY_POWER { self.power.button(&now, self.english()) } else { self.power.sleep_key(&now, self.english()) };
                    self.power_do(d);
                }
                return;
            }
            if kind == Kind::Lid || kind == Kind::PowerKeys {
                return;
            }
            self.touched();
            // a laptop's keys for the light: on the login page and the lock too, or a screen left dark stays so
            if e.kind == EV_KEY && [phai_input::events::KEY_BRIGHTNESSDOWN, phai_input::events::KEY_BRIGHTNESSUP].contains(&e.code) {
                #[cfg(target_os = "linux")]
                if let Some(v) = phai_display::quick::machine::backlight().and_then(|now| phai_display::quick::light_key(e.code, e.value, now)) {
                    self.quick_hw.0 = Some(v);
                    self.quick_bar(0, v);
                }
                return;
            }
            // every radio off, or those that were on again: what there is asked first, as it may never have been
            if e.kind == EV_KEY && e.code == phai_input::events::KEY_RFKILL {
                if e.value == 1 && self.login.is_none() && self.person.is_some() {
                    self.airplane_asked = true;
                    self.wifi_ask(WifiJob::Look);
                }
                return;
            }
            // what plays, whatever window is in front and on the lock screen too; not the window's as well, or a browser plays and stops at once
            if e.kind == EV_KEY && phai_display::media_keys::of(e.code).is_some() {
                if e.value == 1 && self.person.is_some() {
                    self.media_key(e.code as u8);
                }
                return;
            }
            if kind == Kind::HotKeys {
                if e.kind == EV_KEY && e.value == 1 && e.code == phai_input::events::KEY_SWITCHVIDEOMODE && self.login.is_none() {
                    self.second_key();
                }
                return;
            }
            // the keyboard's own sound keys, whatever window is in front and on the lock screen too; nobody signed in has no sound yet
            if e.kind == EV_KEY && phai_display::sound::is_key(e.code) {
                match self.volume.filter(|_| self.person.is_some()) {
                    Some(now) => {
                        if let Some(ask) = phai_display::sound::key(e.code, e.value, now) {
                            self.sound(ask);
                        }
                    }
                    None if self.person.is_some() && std::path::Path::new("/usr/bin/wpctl").exists() => {
                        self.sound_keys.keep(e.code, e.value, Instant::now());
                        if self.volume_rx.is_none() {
                            self.sound(Default::default());
                        }
                    }
                    None => {}
                }
                return;
            }
            let (w, h) = (self.w() as f64, self.h() as f64);
            match (e.kind, kind) {
                (EV_REL, _) => match e.code {
                    // the mouse moves as far on the glass at every scale
                    REL_X => self.point_by(e.value as f64, 0.0),
                    REL_Y => self.point_by(0.0, e.value as f64),
                    REL_WHEEL => self.wheel(-(e.value as f64) * 15.0),
                    _ => {}
                },
                (EV_ABS, Kind::Absolute { x, y }) => {
                    match e.code {
                        ABS_X => self.ptr.0 = on_axis(e.value, x, w),
                        ABS_Y => self.ptr.1 = on_axis(e.value, y, h),
                        _ => {}
                    }
                }
                (EV_SYN, Kind::Mouse | Kind::Absolute { .. }) => self.moved(),
                (EV_KEY, _) if e.code >= 0x110 && e.code < 0x118 => {
                    if e.value != 2 {
                        self.button(e.code, e.value == 1);
                    }
                }
                (EV_KEY, _) => self.key(e.code, e.value),
                _ => {}
            }
        }

        /// What a touchpad's fingers meant: the pointer moved (as far on the glass at every scale),
        /// a button, the wheel.
        fn pad(&mut self, acts: Vec<phai_input::touchpad::Act>) {
            self.touched();
            use phai_input::touchpad::Act;
            for a in acts {
                match a {
                    Act::Move(dx, dy) => {
                        self.point_by(dx, dy);
                        self.moved();
                    }
                    // by the mouse's own path: ให้ช่างเข้าดูแล's card and the helper's bar take a press first (on the
                    // owner's laptop, 2026-12-23, a touchpad's went through them to the window below)
                    Act::Button(b, down) => self.input(Kind::Mouse, evdev::Event { kind: EV_KEY, code: b, value: i32::from(down) }),
                    Act::Scroll(n) => self.wheel(n * 15.0),
                }
            }
        }

        /// The dock's tile k clicked: its program comes forward, or opens.
        fn dock_open(&mut self, k: usize) {
            // tile k is the k-th pinned program
            if let Some(&i) = shell::pinned().get(k) {
                self.launched_from = phai_display::dock::place(&self.dock(), self.w(), self.h(), phai_display::dock::Tile::App(k)).map(|r| (r, Instant::now()));
                if !self.activate(&shell::Owner::App(i)) {
                    self.launch(shell::apps()[i].cmd);
                }
            }
        }

        /// Tile k after the dock's line clicked: its windows come forward, or (an installed program
        /// with none open) it opens.
        fn dock_win_open(&mut self, k: usize) {
            let owners: Vec<shell::Owner> = self.listed().into_iter().map(|i| self.owner_of(i)).collect();
            let Some(o) = shell::extras(&owners).get(k).cloned() else { return };
            if !self.activate(&o) {
                if let shell::Owner::App(i) = o {
                    self.launched_from = phai_display::dock::place(&self.dock(), self.w(), self.h(), phai_display::dock::Tile::Win(k)).map(|r| (r, Instant::now()));
                    self.launch(shell::apps()[i].cmd);
                }
            }
        }

        /// The carried tile of program `cmd` let go at `x`: before the dock's line a main program at
        /// its place, after it among those after the line, where it stays.
        fn dock_drop(&mut self, cmd: &str, x: i32) {
            let owners: Vec<shell::Owner> = self.listed().into_iter().map(|i| self.owner_of(i)).collect();
            let (pins, kept) = (shell::pinned(), shell::kept());
            let open = shell::after_line(&owners, &pins, &kept).1;
            // where, on the dock as it stood (the tile still in its place)
            let Some((before, at)) = phai_display::dock::drop_at(&self.dock_at_rest(), self.w(), self.h(), x, cmd, open) else { return };
            let cmds = |v: &[usize]| v.iter().map(|&i| shell::apps()[i].cmd.to_string()).collect::<Vec<_>>();
            let (p, k) = shell::dropped(&cmds(&pins), &shell::kept_cmds(), cmd, before, if before { at } else { shell::kept_place(at) });
            eprintln!("dock: {cmd} let go at x {x}: {} {at}; main {p:?}, after the line {k:?}", if before { "before the line" } else { "after it" });
            shell::set_pins(Some(p));
            shell::set_kept(k);
            self.keep_dock();
        }

        /// The dock's state with nothing carried.
        fn dock_at_rest(&self) -> phai_surface::Live {
            self.dock_with(None)
        }

        /// The dock as it is now written to desktop.conf, so the machine started again shows it the
        /// same (the owner, 2026-12-14: "เปิดเครื่องมาใหม่ ต้องได้แบบก่อนปิดทุกครั้ง").
        fn keep_dock(&mut self) {
            self.settings.dock = Some(shell::pinned().iter().map(|&i| shell::apps()[i].cmd.to_string()).collect());
            self.settings.installed = shell::kept_cmds();
            self.save_settings();
        }

        fn moved(&mut self) {
            let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
            if let Some(m) = self.mouse.as_mut() {
                m.moved((x, y));
            }
            if (x, y) != self.drawn_ptr {
                // where it was and where it is, the cursor drawn last as large as it was
                let r = self.drawn_cursor_rect;
                let moved = Rect::new(r.x + x - self.drawn_ptr.0, r.y + y - self.drawn_ptr.1, r.w, r.h);
                self.damage = self.damage.union(&shell::pointer_rect(self.drawn_ptr.0, self.drawn_ptr.1)).union(&shell::pointer_rect(x, y)).union(&r).union(&moved);
            }
            if self.login.is_some() {
                // the pointer moves on the login page, and no window under it hears of it
                return;
            }
            // the lock screen's power menu: the row under the pointer lit
            let (sw, sh) = (self.w(), self.h());
            if let Some(l) = self.login.as_mut().filter(|l| l.power_menu.is_some()) {
                if phai_display::login::menu_point(sw, sh, l, x, y) {
                    self.full = true;
                }
            }
            // the Phai menu: รายการล่าสุด's side menu opens and closes as the pointer comes and goes
            let w = self.w();
            if let Some(m) = self.phai_menu.as_mut() {
                phai_display::phai_menu::point(m, w, x, y);
                self.full = true;
            }
            // แผงควบคุม's slider held and dragged
            if let Some((id, r)) = self.cp_held {
                if let Some(k) = phai_display::control_panel::drag(shell::to_surface(r), &mut self.cp, x, y, id) {
                    self.cp_do(k);
                }
                self.full = true;
                return;
            }
            // a dock tile held and dragged (`dock::carried`): it moves, the others making room (ไผ่ stays)
            // carried along the dock (the owner, 2026-12-14: "เหมือน freeze ตอนหยิบ ให้เห็น ว่าหยิบออกมา แล้ววาง"):
            // the dock stands still, the tile's icon follows the pointer, and where it goes is decided when let go
            if let Some((tile, Some(cmd), from, moving)) = self.dock_held.clone() {
                let moving = moving || (cmd != "programs" && phai_display::dock::carried(x - from.0, y - from.1, self.down_since.elapsed().as_millis() as u64));
                if moving {
                    self.dock_held = Some((tile, Some(cmd), from, true));
                    self.full = true;
                    return;
                }
            }
            // a bar of การตั้งค่าด่วน held and dragged
            if let Some(which) = self.quick_drag {
                self.quick_bar(which, phai_display::quick::slide(self.w(), menubar_h(), which, x));
                return;
            }
            match self.drag {
                Some(Drag::Move { key, mut dx, dy }) => {
                    if let Some(i) = self.index(key) {
                        // what it looked like, and the size it goes back to
                        let mut pulled = None;
                        let stood = (self.wins[i].x, self.wins[i].y);
                        // out of the whole screen: a finger that slips a little as it presses is no drag
                        if self.wins[i].saved.is_some() && !self.wins[i].full {
                            if self.pressed_at.is_some_and(|p| (p.0 - x).abs().max((p.1 - y).abs()) < 8) {
                                return;
                            }
                            let shot = self.shot_now(i);
                            if let Some(own) = self.wins[i].saved.take() {
                                self.wins[i].zone = None;
                                pulled = Some((shot, (own.w, own.h)));
                                // the title bar under the pointer, as far along it as it was
                                dx = (dx * own.w / self.whole_of(self.beyond(self.pressed_at.map_or(x, |p| p.0))).w.max(1)).min(own.w - 60).max(40);
                                self.drag = Some(Drag::Move { key, dx, dy });
                            }
                        }
                        // out of its zone: back to its own size, the title bar under the pointer
                        let shot = if self.wins[i].snap.is_some() { self.shot_now(i) } else { None };
                        if let Some((w, h)) = self.unsnap(i) {
                            pulled = Some((shot, (w, h)));
                            dx = dx.min(w - 60).max(40);
                            self.drag = Some(Drag::Move { key, dx, dy });
                        }
                        self.wins[i].x = x - dx;
                        // under the menu bar, where there is one
                        let there = self.beyond(x);
                        self.wins[i].y = (y - dy).max(if there { title_h() } else { menubar_h() + title_h() });
                        self.wins[i].saved = None;
                        // it shrinks in the hand, as it does by its button, never large until its program has answered (the
                        // owner, 2027-01-01: "มันขยายหน้าต่างแว้บๆ"); while it does, it goes where the hand goes
                        let moved = (self.wins[i].x - stood.0, self.wins[i].y - stood.1);
                        match pulled {
                            Some((shot, (w, h))) => self.morph(i, shot, Rect::new(self.wins[i].x, self.wins[i].y, w, h), &[4]),
                            None => {
                                for g in self.ghosts.iter_mut().filter(|g| g.whose.is_some_and(|(k, ..)| k == key)) {
                                    (g.from.x, g.from.y) = (g.from.x + moved.0, g.from.y + moved.1);
                                    g.to = g.to.map(|t| Rect::new(t.x + moved.0, t.y + moved.1, t.w, t.h));
                                }
                            }
                        }
                        // at an edge: where it would go, shown
                        let edge = || match self.span {
                            Some(s) => phai_display::wide::edge_zone(x, y, (self.w(), self.h()), s),
                            None => shell::edge_zone(x, y, self.w(), self.h()),
                        };
                        let hint = if self.snappable(i) { edge() } else { None };
                        (self.snap_hint, self.snap_there) = (hint, there);
                        self.full = true;
                    }
                    return;
                }
                Some(Drag::Resize { key, edges, x0, y0, w0, h0, last }) => {
                    if last.elapsed().as_millis() >= 40 {
                        // the title never goes under the menu bar
                        let top = self.max_of(self.index(key).is_some_and(|i| self.there(i))).y;
                        let up = self.held.as_ref().filter(|h| h.key == key && edges & 1 != 0).map_or(i32::MIN, |h| (top - (h.bottom - h0)).min(0));
                        let (nw, nh) = shell::pulled(edges, (w0, h0), (x - x0, (y - y0).max(up)));
                        if let Some(c) = self.clients.get_mut(&key.0) {
                            let _ = c.configure(key.1, nw, nh, &[3, 4]);
                        }
                        self.drag = Some(Drag::Resize { key, edges, x0, y0, w0, h0, last: Instant::now() });
                    }
                    return;
                }
                None => {}
            }
            // the program under the pointer hears where it is
            let target = self.surface_at(x, y);
            match (self.pointer_in, target) {
                (Some(p), Some((c, s, lx, ly))) if p == (c, s) && self.clients.get(&c).is_some_and(|cl| cl.pointer_is_on(s)) => {
                    if let Some(cl) = self.clients.get_mut(&c) {
                        let _ = cl.pointer_motion(lx, ly);
                    }
                }
                (old, t) => {
                    if let Some((c, s)) = old {
                        if let Some(cl) = self.clients.get_mut(&c) {
                            let _ = cl.pointer_leave(s);
                        }
                    }
                    self.pointer_in = None;
                    if let Some((c, s, lx, ly)) = t {
                        if std::env::var_os("PHAI_DEBUG_INPUT").is_some() {
                            let kind = if self.wins.iter().any(|w| w.client == c && w.surface == s) { "window" } else { "sub/popup" };
                            let subs: Vec<String> = self.clients.get(&c).map(|cl| cl.subsurfaces.iter().map(|v| format!("{}<-{}@{},{}", v.surface, v.parent, v.x, v.y)).collect()).unwrap_or_default();
                            let geo: Vec<String> = self.clients.get(&c).map(|cl| cl.windows.iter().map(|w| format!("{}:{:?}", w.surface, w.geometry)).collect()).unwrap_or_default();
                            let pics: Vec<String> = self.clients.get(&c).map(|cl| cl.pictures.iter().map(|(k, p)| format!("{k}={}x{}", p.w, p.h)).collect()).unwrap_or_default();
                            eprintln!("input: enter client {c} surface {s} ({kind}) at {lx},{ly}; screen {x},{y}; subs {subs:?}; geometry {geo:?}; pictures {pics:?}");
                        }
                        if let Some(cl) = self.clients.get_mut(&c) {
                            let _ = cl.pointer_enter(s, lx, ly);
                            self.pointer_in = Some((c, s));
                        }
                    }
                }
            }
            // hovering over a window's buttons shows their signs
            let lively = |h: Hit| matches!(h, Hit::Win(_, Part::Close | Part::Maximize | Part::Minimize) | Hit::DockApp(_) | Hit::DockWin(_) | Hit::DeskIcon(_));
            if lively(self.hit(x, y)) || lively(self.hit(self.drawn_ptr.0, self.drawn_ptr.1)) {
                self.full = true;
            }
        }

        /// Asks `wpctl` (as the person, in their session) to do `args`, then reads the volume again.
        /// In a thread of its own: the screen never waits on the sound. A wpctl that hangs (PipeWire
        /// starting or stopping) froze the whole desktop when it was asked here (2026-12-03); each
        /// one now has 2 s, then it is killed. One question at a time; what is asked meanwhile waits
        /// for the next, the newest word only (a bar dragged lost its last place here and went back: 2026-12-28).
        fn sound(&mut self, ask: phai_display::sound::Want) {
            self.volume_asked = Instant::now();
            let shown = self.volume.map(|now| ask.shown(now));
            if shown != self.volume {
                self.volume = shown;
                self.full = true;
            }
            if self.volume_rx.is_some() {
                if ask != Default::default() {
                    self.sound_next = Some(self.sound_next.unwrap_or_default().then(ask));
                }
                return;
            }
            let sets: Vec<_> = ask
                .runs()
                .into_iter()
                .map(|args| {
                    let mut c = self.command("wpctl");
                    c.args(&args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
                    c
                })
                .collect();
            let mut get = self.command("wpctl");
            get.args(phai_display::sound::get_volume()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null());
            let (tx, rx) = std::sync::mpsc::channel();
            self.volume_rx = Some(rx);
            std::thread::spawn(move || {
                // waits at most 2 s for one wpctl, and gives back what it wrote
                let run = |mut c: std::process::Command| -> Option<String> {
                    let mut child = c.spawn().ok()?;
                    let t0 = Instant::now();
                    loop {
                        match child.try_wait() {
                            Ok(Some(_)) => break,
                            Ok(None) if t0.elapsed() < Duration::from_secs(2) => std::thread::sleep(Duration::from_millis(20)),
                            _ => {
                                let _ = child.kill();
                                let _ = child.wait();
                                return None;
                            }
                        }
                    }
                    let mut out = String::new();
                    if let Some(mut o) = child.stdout.take() {
                        let _ = std::io::Read::read_to_string(&mut o, &mut out);
                    }
                    Some(out)
                };
                for c in sets {
                    run(c);
                }
                let v = run(get).and_then(|o| phai_display::sound::parse_volume(&o));
                let _ = tx.send(v);
            });
        }

        /// The sign-in sound (phai-sound's), begun now and played to the card itself at the volume the person left: the program playing
        /// it, which respects their switches (ตั้งค่า > เสียง) itself. Nothing on a CD without phai-sound.
        fn sign_in_sound(&mut self) -> Option<u32> {
            const SOUND: &str = "/usr/local/bin/phai-sound";
            if self.person.is_none() || !std::path::Path::new(SOUND).exists() {
                return None;
            }
            // what an ended session left would look like a PipeWire that runs
            if let Some(a) = &self.person {
                phai_display::sound::clear_sockets(std::path::Path::new(&a.runtime()));
            }
            for l in phai_display::mixer::init_cards() {
                eprintln!("phai-display: sound: {l}");
            }
            let mut c = self.command(SOUND);
            c.args(["play", "login", "--card"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
            match c.spawn() {
                Ok(mut child) => {
                    let pid = child.id();
                    // SAFETY: setpriority(2) on our own child, not yet waited for: it plays while the whole session starts.
                    unsafe { setpriority(0, pid, SOUND_NICE) };
                    drop(std::thread::spawn(move || child.wait()));
                    Some(pid)
                }
                Err(e) => {
                    eprintln!("phai-display: phai-sound play login: {e}");
                    None
                }
            }
        }

        /// Whether the startup or shutdown sound (`which`) is on: its own switch, phai-sound's
        /// `~/.config/phai/sounds-WHICH` ("off" while off; on by default).
        fn own_sound_on(&self, which: &str) -> bool {
            self.person.as_ref().is_none_or(|a| std::fs::read_to_string(format!("{}/.config/phai/sounds-{which}", a.home)).map(|t| t.trim() != "off").unwrap_or(true))
        }

        /// Whether the person's system sounds are on: phai-sound's switch in their home
        /// (`~/.config/phai/sounds` holding "off" while they are off).
        fn chimes_on(&self) -> bool {
            self.person.as_ref().is_none_or(|a| std::fs::read_to_string(format!("{}/.config/phai/sounds", a.home)).map(|t| t.trim() != "off").unwrap_or(true))
        }

        /// The machine looks for a new version of Phai OS now and then (the owner, 2026-12-19), by
        /// `phai-update` run as the person, on a thread: this program, root's, asks the network nothing
        /// itself. Only for an owner of the machine, who can install it, and while the switch is on.
        fn update_look(&mut self) {
            if let Some(rx) = &self.update_rx {
                match rx.try_recv() {
                    Ok(Some(said)) => {
                        self.update_rx = None;
                        let found = phai_display::update_card::parse(&said);
                        // a card once for each version while the person is here; ไว้ทีหลัง: none
                        if let Some(n) = found.as_ref().filter(|n| !n.later && self.update.as_ref().map(|o| &o.version) != Some(&n.version)) {
                            eprintln!("phai-display: a new version, {}", n.version);
                            self.update_shown = true;
                        }
                        self.update_shown &= found.is_some();
                        match &found {
                            // once: cleared away by the person, it does not come back at the next look
                            Some(n) if !n.later && !self.bell.told(&n.version) && self.update.as_ref().map(|o| &o.version) != Some(&n.version) => {
                                let title = if self.english() { format!("New version {}", n.version) } else { format!("มีรุ่นใหม่ {}", n.version) };
                                self.tell(phai_display::bell::Kind::Update(n.version.clone()), &title, &n.titles.join(" · "), None);
                            }
                            // put off, or installed since: nothing to press there any more
                            Some(n) if n.later => self.bell_over(phai_display::bell::Kind::Update(String::new())),
                            None => self.bell_over(phai_display::bell::Kind::Update(String::new())),
                            _ => {}
                        }
                        // ห้ามรบกวน: the bell alone says it
                        self.update_shown &= !self.bell.quiet;
                        self.update = found;
                        self.cp_fill();
                        self.full = true;
                    }
                    Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        self.update_rx = None;
                        self.update_clock.failed(Instant::now());
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                return;
            }
            let may = !self.live && self.login.is_none() && self.settings.update_look && self.person.is_some();
            if !self.update_clock.due(Instant::now(), may, now_unix() as u64 ^ std::process::id() as u64) || !self.office_may() {
                return;
            }
            let mut c = self.command("phai-update");
            let lang = phai_surface::words::language();
            c.args(["look", "--brief", if lang.is_empty() { "th" } else { &lang }]).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null());
            let (tx, rx) = std::sync::mpsc::channel();
            self.update_rx = Some(rx);
            // phai-update's own waits end by themselves (10 s an address, 30 s a read)
            std::thread::spawn(move || {
                let said = c.output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).into_owned());
                let _ = tx.send(said);
            });
        }

        /// The new version's card, while it shows: not over the login page, nor a full-screen window.
        fn update_card(&self) -> Option<&phai_display::update_card::News> {
            self.update.as_ref().filter(|_| self.update_shown && self.login.is_none() && !self.full_front())
        }

        /// The sound thread's answer, when it has come.
        fn sound_answer(&mut self) {
            let Some(rx) = &self.volume_rx else { return };
            match rx.try_recv() {
                Ok(v) => {
                    self.volume_rx = None;
                    // something newer was asked: what this one read is old, and showing it would pull the bar back
                    if let Some(ask) = self.sound_next.take() {
                        self.sound(ask);
                    } else if v != self.volume {
                        self.volume = v;
                        self.full = true;
                    }
                    if self.volume.is_some() && self.person.is_some() {
                        for (code, value) in self.sound_keys.take(Instant::now()) {
                            if let Some(ask) = self.volume.and_then(|now| phai_display::sound::key(code, value, now)) {
                                self.sound(ask);
                            }
                        }
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.volume_rx = None;
                    if let Some(ask) = self.sound_next.take() {
                        self.sound(ask);
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }

        /// New partitions on a disk the system does not run from: told by their first sectors
        /// (drives.rs), mounted for the person under /media/NAME/LABEL, and shown in the file
        /// manager. A partition that is gone is let go.
        fn scan_drives(&mut self) {
            use phai_display::drives;
            let Some(a) = self.person.clone() else { return };
            let parts: Vec<(String, u64)> = drives::partitions(&std::fs::read_to_string("/proc/partitions").unwrap_or_default())
                .into_iter()
                .map(|p| {
                    let made = std::fs::metadata(format!("/dev/{p}")).map_or(0, |m| std::os::unix::fs::MetadataExt::ino(&m));
                    (p, made)
                })
                .collect();
            let mounts = std::fs::read_to_string("/proc/mounts").unwrap_or_default();
            // pulled out without "ถอด" (another may be in its place already, between two looks): let go of the mount, so
            // nothing points at a missing disk
            let still = |dev: &str| parts.iter().any(|p| dev.strip_prefix("/dev/") == Some(&p.0) && self.drives_seen.contains(p));
            let gone: Vec<(String, String, String)> = self.drives.iter().filter(|d| !still(&d.0)).cloned().collect();
            for (dev, at, name) in gone {
                let _ = std::process::Command::new("umount").args(["-l", &at]).status();
                let _ = std::fs::remove_dir(&at);
                self.drives.retain(|d| d.0 != dev);
                if let Some(k) = self.sticks.iter().position(|s| s.dev == dev) {
                    // its program ends by itself, now that its folder is gone
                    let mut s = self.sticks.remove(k);
                    std::thread::spawn(move || s.put_away(std::time::Duration::from_secs(600)));
                }
                let t = format!("ดึง {name} ออกแล้ว ครั้งหน้ากดปุ่มถอดบนแถบก่อนนะ");
                self.tell(phai_display::bell::Kind::DriveTrouble, &format!("ดึง {name} ออกก่อนกดถอด"), "ไฟล์ที่กำลังเขียนอยู่อาจไม่ครบ", Some(t));
                eprintln!("phai-display: {dev} pulled out while mounted at {at}");
            }
            self.drives_seen.retain(|p| parts.contains(p));
            for mut s in std::mem::take(&mut self.sticks) {
                match s.ready() {
                    Some(true) => {
                        eprintln!("phai-display: {} shown at {} by phai-stickfs", s.dev, s.at);
                        self.drive_ready(s.dev.clone(), s.at.clone(), s.name.clone());
                    }
                    Some(false) => {
                        eprintln!("phai-display: {} could not be read", s.dev);
                        let _ = std::process::Command::new("umount").args(["-l", &s.at]).status();
                        let _ = std::fs::remove_dir(&s.at);
                        let t = format!("เปิด {} ไม่ได้", s.name);
                        self.tell(phai_display::bell::Kind::DriveTrouble, &t, "ไดรฟ์อาจเสีย หรือเป็นแบบที่ระบบนี้ยังอ่านไม่ได้", Some(t.clone()));
                    }
                    None => {}
                }
                match (s.over(), s.leaving) {
                    (None, _) => self.sticks.push(s),
                    (Some(true), true) => self.toast(format!("ถอด {} ได้อย่างปลอดภัยแล้ว", s.name)),
                    // it ended by itself, or could not write its last: its folder answers nothing any more
                    (Some(well), leaving) => {
                        eprintln!("phai-display: {}: phai-stickfs ended ({})", s.dev, if well { "unmounted by somebody else" } else { "with an error" });
                        if !well && (leaving || self.drives.iter().any(|d| d.0 == s.dev)) {
                            let t = format!("{} มีปัญหา ไฟล์ล่าสุดอาจบันทึกไม่ครบ", s.name);
                            self.tell(phai_display::bell::Kind::DriveTrouble, &format!("{} มีปัญหา", s.name), "ไฟล์ล่าสุดอาจบันทึกไม่ครบ", Some(t));
                        }
                        self.drives.retain(|d| d.0 != s.dev);
                        let _ = std::process::Command::new("umount").args(["-l", &s.at]).status();
                        let _ = std::fs::remove_dir(&s.at);
                    }
                }
            }
            let system = drives::system_disks(&mounts, &std::fs::read_to_string("/proc/swaps").unwrap_or_default(), phai_sys::medium::medium().as_deref());
            for part in parts {
                if self.drives_seen.contains(&part) || system.contains(&drives::disk_of(&part.0)) {
                    continue;
                }
                self.drives_seen.push(part.clone());
                let p = part.0;
                let dev = format!("/dev/{p}");
                if let Some(at) = drives::mounted_at(&mounts, &dev) {
                    if !drives::by_stickfs(&mounts, &dev) {
                        continue;
                    }
                    // left by the desktop before this one: the program that shows it ends with its desktop, and its folder answers
                    // nothing then. Still writing its last: looked at again, never opened by two at once.
                    if drives::stickfs_runs(&dev) {
                        self.drives_seen.pop();
                        continue;
                    }
                    eprintln!("phai-display: {dev}: the program that showed it at {at} is gone; shown again");
                    let _ = std::process::Command::new("umount").args(["-l", &at]).status();
                    let _ = std::fs::remove_dir(&at);
                }
                let mut head = vec![0u8; 2048];
                let ok = std::fs::File::open(&dev).and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head)).is_ok();
                let Some((fs, label)) = ok.then(|| drives::identify(&head)).flatten() else { continue };
                let label = if fs == drives::Fs::ExFat {
                    let mut e = vec![0u8; 2048];
                    let read = drives::exfat_root(&head).and_then(|at| {
                        let mut f = std::fs::File::open(&dev).ok()?;
                        std::io::Seek::seek(&mut f, std::io::SeekFrom::Start(at)).ok()?;
                        std::io::Read::read_exact(&mut f, &mut e).ok()
                    });
                    read.map_or(String::new(), |()| drives::exfat_label(&e))
                } else {
                    label
                };
                let name = drives::folder(&label, &dev);
                let base = format!("/media/{}", a.name);
                let _ = std::fs::create_dir_all(&base);
                // root's: in a folder of theirs a program of theirs could put a link where the drive is
                // about to be mounted (earlier versions gave it to them)
                let _ = std::os::unix::fs::chown(&base, Some(0), Some(0));
                let mut at = format!("{base}/{name}");
                let mut n = 2;
                while std::fs::symlink_metadata(&at).is_ok_and(|m| !m.is_dir() || std::fs::read_dir(&at).map(|mut d| d.next().is_some()).unwrap_or(true)) {
                    at = format!("{base}/{name} {n}");
                    n += 1;
                }
                let _ = std::fs::create_dir_all(&at);
                if std::path::Path::new(drives::STICK).exists() {
                    if fs == drives::Fs::Ntfs {
                        let _ = std::fs::remove_dir(&at);
                        eprintln!("phai-display: {dev} ({}): not read on this system yet", fs.kernel());
                        let t = format!("{name} เป็นแบบ NTFS ระบบนี้ยังเปิดไม่ได้");
                        self.tell(phai_display::bell::Kind::DriveTrouble, &format!("เปิด {name} ไม่ได้"), "เป็นแบบ NTFS ระบบนี้ยังเปิดไม่ได้", Some(t));
                        continue;
                    }
                    match drives::Stick::start(drives::STICK, &dev, &at, &name, a.uid, a.gid) {
                        Ok(s) => self.sticks.push(s),
                        Err(e) => {
                            eprintln!("phai-display: phai-stickfs: {e}");
                            let _ = std::fs::remove_dir(&at);
                            let t = format!("เปิด {name} ไม่ได้");
                            self.tell(phai_display::bell::Kind::DriveTrouble, &t, "ไดรฟ์อาจเสีย หรือเป็นแบบที่ระบบนี้ยังอ่านไม่ได้", Some(t.clone()));
                        }
                    }
                    continue;
                }
                let r = std::process::Command::new("mount").args(["-t", fs.kernel(), "-o", &fs.options(a.uid, a.gid), &dev, &at]).status();
                if r.is_ok_and(|s| s.success()) {
                    eprintln!("phai-display: {dev} ({}) mounted at {at}", fs.kernel());
                    self.drive_ready(dev, at, name);
                } else {
                    eprintln!("phai-display: {dev} ({}) could not be mounted", fs.kernel());
                    let _ = std::fs::remove_dir(&at);
                    let t = format!("เปิด {name} ไม่ได้");
                    self.tell(phai_display::bell::Kind::DriveTrouble, &t, "ไดรฟ์อาจเสีย หรือเป็นแบบที่ระบบนี้ยังอ่านไม่ได้", Some(t.clone()));
                }
            }
        }

        fn drive_ready(&mut self, dev: String, at: String, name: String) {
            // its size, as disks are sold by
            let size = phai_display::drives::size(&std::fs::read_to_string("/proc/partitions").unwrap_or_default(), &dev);
            let line = match size {
                0 => "เปิดดูได้ในไฟล์ไผ่".to_string(),
                s if s < 1_000_000_000 => format!("{} MB · เปิดดูได้ในไฟล์ไผ่", s / 1_000_000),
                s => format!("{} GB · เปิดดูได้ในไฟล์ไผ่", s / 1_000_000_000),
            };
            self.tell(phai_display::bell::Kind::Drive, &format!("เสียบ {name} แล้ว"), &line, Some(format!("{name} พร้อมใช้แล้ว")));
            // shown at once in the file manager, as the person
            if let Ok(c) = self.command("phai-files").arg(&at).spawn() {
                self.children.push(c);
            }
            self.drives.push((dev, at, name));
            self.full = true;
        }

        /// "ถอด": every mounted drive written out and let go, so it may be pulled out.
        fn eject(&mut self) {
            let _ = std::process::Command::new("sync").status();
            let mut left = vec![];
            let mut names = vec![];
            let mut writing = None;
            for (dev, at, name) in std::mem::take(&mut self.drives) {
                // The file manager looks at the folder every second: one that is busy for that moment is asked again, for a second.
                let mut tries = 0;
                let gone = loop {
                    if std::process::Command::new("umount").arg(&at).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) {
                        break true;
                    }
                    tries += 1;
                    if tries == 10 {
                        break false;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                };
                if gone {
                    let _ = std::fs::remove_dir(&at);
                    // its program marks the stick as put away last
                    if let Some(k) = self.sticks.iter().position(|s| s.dev == dev) {
                        if self.sticks[k].put_away(std::time::Duration::from_secs(1)) != Some(true) {
                            // scan_drives says when it may be pulled out, or that it went wrong
                            writing = Some(name);
                            continue;
                        }
                        self.sticks.remove(k);
                    }
                    eprintln!("phai-display: {dev} taken off from {at}");
                    names.push(name);
                } else {
                    left.push((dev, at, name));
                }
            }
            if !left.is_empty() {
                self.toast(format!("{} ยังมีโปรแกรมเปิดไฟล์อยู่ ปิดก่อนแล้วกดถอดอีกครั้ง", left[0].2));
            } else if let Some(name) = writing {
                self.toast(format!("กำลังเขียนลง {name} อย่าเพิ่งดึงออก"));
            } else if !names.is_empty() {
                self.toast(format!("ถอด {} ได้อย่างปลอดภัยแล้ว", names.join(", ")));
            }
            self.drives = left;
            self.full = true;
        }

        fn wheel(&mut self, v: f64) {
            if self.login.is_some() {
                let (w, h) = (self.w(), self.h());
                if let Some(c) = self.login.as_mut().and_then(|l| l.wifi.as_mut()) {
                    c.scroll(w, h, (v / 15.0).round() as i32);
                    self.full = true;
                }
                return;
            }
            // ระฆังแจ้งเตือน: a notice a notch
            if self.bell.open {
                let (w, h) = (self.w(), self.h());
                self.full |= self.bell.wheel(w, h, now_unix(), (v / 15.0).round() as i32);
                return;
            }
            // แผงควบคุม's list of programs scrolls
            let (px, py) = (self.ptr.0 as i32, self.ptr.1 as i32);
            if let Hit::Win(i, Part::Content) = self.hit(px, py) {
                // the installer's lists: time zones, networks, disks
                if (self.wins[i].client, self.wins[i].toplevel) == (ABOUT, SETUP_WIN) {
                    if let Some((r, _)) = self.content(&self.wins[i]) {
                        phai_display::setup::scroll(r, &mut self.setup, (v / 15.0).round() as i32);
                        self.full = true;
                    }
                    return;
                }
                if (self.wins[i].client, self.wins[i].toplevel) == (ABOUT, CONTROL_WIN) {
                    if let Some((r, _)) = self.content(&self.wins[i]) {
                        let notches = (v / 15.0).round() as i32;
                        if phai_display::control_panel_ui::FORM.scroll(shell::to_surface(r), &mut self.cp, px, py, notches) {
                            self.full = true;
                        }
                    }
                    return;
                }
                // จัดการเซิร์ฟเวอร์'s lists (users, backups, shares) scroll
                if (self.wins[i].client, self.wins[i].toplevel) == (ABOUT, SERVER_WIN) {
                    if let Some((r, _)) = self.content(&self.wins[i]) {
                        let notches = (v / 15.0).round() as i32;
                        if phai_display::server_manager::scroll(shell::to_surface(r), &mut self.server, px, py, notches) {
                            self.full = true;
                        }
                    }
                    return;
                }
            }
            // the program panel: the wheel scrolls its body
            let (w, h) = (self.w(), self.h());
            if let Some(l) = self.menu.as_mut() {
                let r = shell::to_surface(phai_display::programs::area(l, w, h));
                if let Some(p) = l.launchers.get_mut(phai_display::programs::ID) {
                    phai_surface::launcher::scroll(r, p, (v * 4.0) as i32);
                }
                self.full = true;
                return;
            }
            // the wheel over the sound in the menu bar: louder (up) or softer
            if matches!(self.hit(self.ptr.0 as i32, self.ptr.1 as i32), Hit::Sound) {
                if let Some(now) = self.volume {
                    self.sound(phai_display::sound::louder(v < 0.0, now));
                }
                return;
            }
            // Ctrl + the wheel on the desktop: the icons bigger (up) or smaller, as on Windows
            if self.kb.ctrl && self.surface_at(self.ptr.0 as i32, self.ptr.1 as i32).is_none() && matches!(self.hit(self.ptr.0 as i32, self.ptr.1 as i32), Hit::Desktop | Hit::DeskIcon(_)) {
                let px = shell::icon_step(self.settings.icon_px, v < 0.0);
                if px != self.settings.icon_px {
                    self.settings.icon_px = px;
                    let _ = std::fs::create_dir_all("/etc/phai");
                    let _ = std::fs::write(SETTINGS_FILE, self.settings.to_text());
                    self.full = true;
                }
                return;
            }
            if let Some((c, _)) = self.pointer_in {
                if let Some(cl) = self.clients.get_mut(&c) {
                    let _ = cl.pointer_axis(0, v);
                }
            }
        }

        /// What lies at a place, in words for the log: a program's command, never a window's title (it may name a file).
        fn on_what(&self, x: i32, y: i32) -> String {
            if self.login.is_some() {
                return "the login page".into();
            }
            let owner = |i: usize| match self.owner_of(i) {
                shell::Owner::App(a) => shell::apps().get(a).map_or("a program", |a| a.cmd).to_string(),
                shell::Owner::Other(_) => "a program".into(),
            };
            match self.hit(x, y) {
                Hit::DockApp(k) => format!("the dock's {}", shell::pinned().get(k).and_then(|&i| shell::apps().get(i)).map_or("tile", |a| a.cmd)),
                Hit::DockWin(k) => format!("the dock's tile {k} after the line"),
                Hit::Tab(k) => format!("the tab of {}", self.listed().get(k).map_or("nothing".into(), |&i| owner(i))),
                Hit::Win(i, part) => format!("{part:?} of {}", owner(i)),
                other => format!("{other:?}"),
            }
        }

        /// A button of the mouse, and what became of it when the log asks for that.
        fn button(&mut self, code: u16, pressed: bool) {
            if pressed {
                self.down_since = Instant::now();
            }
            let Some(mut m) = self.mouse.take() else { return self.pressed(code, pressed) };
            let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
            let on = self.on_what(x, y);
            let held = self.dock_held.as_ref().is_some_and(|d| d.3);
            let before = (self.wins.len(), self.focus, self.children.len());
            self.pressed(code, pressed);
            let mut then = Vec::new();
            if held && !pressed {
                then.push("a dock tile was being carried".to_string());
            }
            if self.children.len() > before.2 {
                then.push("a program started".into());
            }
            if self.wins.len() != before.0 {
                then.push(format!("windows {} -> {}", before.0, self.wins.len()));
            }
            if self.focus != before.1 {
                then.push("another window in front".into());
            }
            m.button(code, pressed, (x, y), &on, &then.join(", "));
            self.mouse = Some(m);
        }

        fn pressed(&mut self, code: u16, pressed: bool) {
            if code == phai_input::BTN_LEFT {
                self.pressed_at = pressed.then_some((self.ptr.0 as i32, self.ptr.1 as i32));
            }
            let (sw, sh) = (self.w(), self.h());
            // ปิดเครื่องตอนนี้ไหม over the login page: it alone takes a press
            if self.login.is_some() {
                if let Some(a) = &self.power_ask {
                    use phai_display::power_ask::Press as P;
                    if pressed {
                        match phai_display::power_ask::hit(sw, sh, a, self.ptr.0 as i32, self.ptr.1 as i32) {
                            P::Go => self.power_answer(Answer::Go),
                            P::Force => self.power_answer(Answer::Force),
                            P::Cancel | P::Off => self.power_answer(Answer::Cancel),
                            P::Card => {}
                        }
                    }
                    return;
                }
            }
            // the security page: its rows, ยกเลิก, the power key and its menu; nothing under it
            if self.secure.is_some() && self.login.is_none() {
                if pressed && code == phai_input::BTN_LEFT {
                    let p = self.secure.as_ref().map(|p| phai_display::secure::hit(sw, sh, p, self.ptr.0 as i32, self.ptr.1 as i32));
                    if let Some(p) = p {
                        self.secure_do(p);
                    }
                }
                return;
            }
            if let Some(l) = self.login.as_mut() {
                // a press (or a touch) lifts the curtain, and is only that
                if l.curtain {
                    if pressed {
                        l.curtain = false;
                        self.full = true;
                    }
                    return;
                }
                // nothing under the login page may be clicked (login.phf's form): the password's eye
                // shows or hides it, a person under the card is chosen
                let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
                // the second key's pages open: they alone take a press
                if let Some(p) = l.phone.as_mut() {
                    if pressed {
                        let r = phai_display::login::phone_place(sw, sh);
                        match phai_display::setup::controls(r, p).iter().find(|(b, _)| b.contains(x, y)).map(|(_, c)| *c) {
                            Some(Ctl::Field(_)) => {
                                phai_display::setup::click_field(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, r, p, x, y);
                                self.full = true;
                            }
                            Some(c) => self.phone_click(c),
                            None => {}
                        }
                    }
                    return;
                }
                // the Wi-Fi card open: it alone takes a press
                if let Some(c) = &l.wifi {
                    if pressed {
                        let p = c.hit(sw, sh, x, y);
                        self.login_wifi_do(p);
                    }
                    return;
                }
                match phai_display::login::hit(sw, sh, l, x, y) {
                    Some(phai_display::login::Press::Eye) if pressed => {
                        l.show = !l.show;
                        self.full = true;
                    }
                    Some(phai_display::login::Press::Person(i)) if pressed => {
                        l.choose(i);
                        self.full = true;
                    }
                    // the power key at the page's corner: its menu, พักเครื่อง, เริ่มใหม่, ปิดเครื่อง (the last
                    // two asked first; a Server's has no พักเครื่อง: all its services would stop unasked)
                    Some(phai_display::login::Press::Power) if pressed && !l.busy => {
                        l.power_menu = match l.power_menu {
                            Some(_) => None,
                            None => phai_display::login::power_menu(sw, sh, l, self.power.caps.sleep.is_some() && !shell::server()),
                        };
                        self.full = true;
                    }
                    Some(phai_display::login::Press::Wifi) if pressed && !l.busy => {
                        l.wifi = Some(Default::default());
                        l.show = false;
                        self.wifi_note.clear();
                        self.login_wifi_fill();
                        self.wifi_ask(WifiJob::Scan);
                        self.full = true;
                    }
                    Some(phai_display::login::Press::MenuOff) if pressed => {
                        l.power_menu = None;
                        self.full = true;
                    }
                    Some(phai_display::login::Press::Sleep) if pressed && !l.busy => {
                        l.power_menu = None;
                        self.full = true;
                        let state = self.power.caps.sleep.unwrap_or("mem");
                        self.suspend(state);
                    }
                    Some(phai_display::login::Press::Restart) if pressed && !l.busy => {
                        l.power_menu = None;
                        self.ask_power(phai_display::power_ask::Act::Restart);
                    }
                    Some(phai_display::login::Press::Shutdown) if pressed && !l.busy => {
                        l.power_menu = None;
                        self.ask_power(phai_display::power_ask::Act::Shutdown);
                    }
                    // outside the card: it goes down, what was typed forgotten (not while the
                    // Server is being asked)
                    Some(phai_display::login::Press::Away) if pressed && !l.busy => {
                        l.curtain = true;
                        l.show = false;
                        l.password.clear();
                        l.code_left();
                        self.asked = None;
                        self.full = true;
                    }
                    _ => {}
                }
                return;
            }
            let (x, y) = (self.ptr.0 as i32, self.ptr.1 as i32);
            // Win+Tab's cards: a click brings that window, anywhere else goes back
            if pressed && self.switcher_stays {
                let (sw, sh) = (self.w(), self.h());
                if let Some((cards, chosen)) = self.switcher.as_mut() {
                    match switcher::hit(cards.len(), *chosen, sw, sh, x, y) {
                        Some(k) => {
                            *chosen = k;
                            self.switcher_stays = false;
                            self.switcher_done();
                        }
                        None => {
                            self.switcher = None;
                            self.switcher_stays = false;
                            self.full = true;
                        }
                    }
                    return;
                }
            }
            // a release that never came (the screen switched away): a new press lets the tile go
            if pressed {
                self.dock_held = None;
            }
            if !pressed && self.quick_drag.take().is_some() {
                return;
            }
            if !pressed {
                if let Some((tile, cmd, _, moving)) = self.dock_held.take() {
                    if moving {
                        if let Some(cmd) = cmd {
                            self.dock_drop(&cmd, x);
                        }
                    } else {
                        match tile {
                            phai_display::dock::Tile::App(k) => self.dock_open(k),
                            phai_display::dock::Tile::Win(k) => self.dock_win_open(k),
                        }
                    }
                    self.full = true;
                    return;
                }
            }
            if !pressed && self.cp_held.take().is_some() {
                return;
            }
            // the Phai menu open: a row does its thing (รายการล่าสุด opens a program); anywhere else closes it
            if pressed && code != phai_input::BTN_RIGHT {
                if let Some(m) = self.phai_menu.as_mut() {
                    use phai_display::phai_menu::{self as pm, Choice};
                    // a press opens รายการล่าสุด's side menu as resting there does
                    pm::point(m, sw, x, y);
                    match pm::hit(m, sw, x, y) {
                        Choice::Recent(k) => {
                            self.phai_menu = None;
                            if let Some(cmd) = self.recent.get(k).cloned() {
                                self.launch(&cmd);
                            }
                        }
                        Choice::Item(it) => self.phai_item(it),
                        Choice::On => {}
                        Choice::Off => {
                            self.phai_menu = None;
                            self.full = true;
                            // the bamboo itself toggles it: the press goes on to close it, not open it again
                            if pm::title(sw).contains(x, y) {
                                return;
                            }
                        }
                    }
                    self.full = true;
                    return;
                }
            }
            // การตั้งค่าด่วน open: a press inside it is its own; outside, it closes (and the press
            // goes nowhere else, as on Windows)
            if pressed && self.quick_open && code != phai_input::BTN_RIGHT {
                match phai_display::quick::press(sw, menubar_h(), x, y) {
                    Some(p) => self.quick_press(p),
                    None => self.quick_toggle(),
                }
                return;
            }
            // ระฆังแจ้งเตือน open: as การตั้งค่าด่วน
            if pressed && self.bell.open && code != phai_input::BTN_RIGHT {
                match self.bell.press(sw, self.h(), now_unix(), x, y) {
                    Some(p) => self.bell_press(p),
                    None => self.bell_toggle(),
                }
                return;
            }
            if !pressed {
                if let Some(d) = self.drag.take() {
                    if let (Drag::Move { key, .. }, Some(z)) = (d, self.snap_hint.take()) {
                        if let Some(i) = self.index(key) {
                            // on the screen the pointer is on, whichever most of it is on
                            self.on_screen(i, self.snap_there);
                            self.snap_to(i, z);
                        }
                    }
                    self.full = true;
                    return;
                }
                if let Some((c, _)) = self.pointer_in {
                    if let Some(cl) = self.clients.get_mut(&c) {
                        let _ = cl.pointer_button(code as u32, false);
                    }
                }
                return;
            }
            // a click outside a program's open menu closes the menu, and goes no further
            let target = self.surface_at(x, y);
            let mut closed = false;
            for (k, c) in self.clients.iter_mut() {
                let grabbing: Vec<u32> = c.popups.iter().filter(|p| p.grab).map(|p| p.popup).collect();
                if grabbing.is_empty() || target.is_some_and(|t| t.0 == *k && c.popups.iter().any(|p| p.surface == t.1)) {
                    continue;
                }
                for p in grabbing {
                    let _ = c.popup_done(p);
                }
                closed = true;
            }
            if closed {
                self.full = true;
                return;
            }
            // on a program's menu or its subsurface: the program has the click
            if let Some((c, s, lx, ly)) = target {
                let is_top = self.wins.iter().any(|w| w.client == c && w.surface == s);
                if !is_top {
                    if self.pointer_in != Some((c, s)) {
                        self.moved();
                    }
                    if let Some(cl) = self.clients.get_mut(&c) {
                        let _ = (lx, ly);
                        let _ = cl.pointer_button(code as u32, true);
                    }
                    return;
                }
            }
            // the right-click menu open: a row acts, a press anywhere else closes it
            if let Some(l) = self.ctx_live() {
                let (dx, w, h) = self.ctx_from();
                let ctx = self.ctx.take().expect("open");
                self.full = true;
                if let Some(row) = phai_display::desktop::hit(&l, w, h, x - dx, y) {
                    if let Some((_, _, true, act)) = row.and_then(|k| ctx.rows.get(k)).cloned() {
                        self.ctx_act(act);
                    }
                    return;
                }
                // the right button elsewhere: this menu closes and the one there opens, as on Windows
                if code != phai_input::BTN_RIGHT {
                    return;
                }
            }
            // the right button on Phai's own parts: its menu (on a program's own content, the
            // program has the right button, as below)
            // installing from the CD: no menus (the owner, 2026-12-21: "คือจะทำอะไรไม่ได้เลย")
            if code == phai_input::BTN_RIGHT && !self.bare() {
                let hit = self.hit(x, y);
                let mut rows = self.ctx_rows(&hit);
                if rows.is_empty() {
                    rows = self.cp_ctx_rows(&hit, x, y);
                }
                if !rows.is_empty() {
                    self.ctx = Some(Ctx { at: (x, y), rows });
                    self.full = true;
                    return;
                }
            }
            let hit = self.hit(x, y);
            if self.menu.is_some() && !matches!(hit, Hit::Menu(..) | Hit::MenuPanel | Hit::Start) {
                self.menu = None;
                self.full = true;
            }
            let double = self.last_click.0.elapsed().as_millis() < 400 && (self.last_click.1 - x).abs() < 6 && (self.last_click.2 - y).abs() < 6;
            self.last_click = (Instant::now(), x, y);
            match hit {
                // the bamboo at the top left: the Phai menu, as the Apple menu (the program panel
                // stays on the Win key and the dock's bamboo)
                Hit::Start => {
                    self.phai_menu = if self.phai_menu.is_some() { None } else { Some(self.open_phai_menu()) };
                    self.menu = None;
                    self.ctx = None;
                    self.quick_open = false;
                    self.full = true;
                }
                Hit::Menu(_, r) => {
                    use phai_surface::launcher::Item as M;
                    self.full = true;
                    // the form's own click: a group opens, back closes it; the rest is phai-display's
                    let (w, h) = (self.w(), self.h());
                    let Some(l) = self.menu.as_mut() else { return };
                    let area = shell::to_surface(phai_display::programs::area(l, w, h));
                    let Some((_, it)) = phai_display::programs_ui::FORM.click_launcher(area, l, x, y) else { return };
                    match it {
                        M::App(i) => {
                            let app = phai_display::programs::app_of(l, i);
                            self.launched_from = Some((r, Instant::now()));
                            self.menu = None;
                            if let Some(i) = app {
                                self.launch(shell::apps()[i].cmd);
                            }
                        }
                        M::Group(_) | M::Back => {}
                        M::Lock => {
                            self.menu = None;
                            self.lock();
                        }
                        M::Logout => {
                            self.menu = None;
                            self.logout();
                        }
                        M::Power => self.ask_power(phai_display::power_ask::Act::Shutdown),
                    }
                }
                Hit::MenuPanel | Hit::Bar | Hit::Dock | Hit::Desktop | Hit::Notice(2..) | Hit::Update(2..) | Hit::PowerAsk(2) => {}
                // taken before this (the press handler), as the login page
                Hit::Secure => {}
                Hit::PowerAsk(k) => self.power_answer(match k {
                    0 => Answer::Go,
                    4 => Answer::Force,
                    _ => Answer::Cancel,
                }),
                Hit::Update(k) => {
                    self.update_answer(k == 0);
                }
                Hit::Notice(k) => {
                    // the details: phai-init's log in the notes; either way the card goes
                    if k == 0 {
                        self.launch("phai-notes /var/log/phai-init.log");
                    }
                    self.notice = None;
                    self.full = true;
                }
                Hit::DeskIcon(i) => {
                    let icons = phai_display::desktop::icons(self.live, self.settings.icon_px);
                    if let Some(r) = phai_display::desktop::icon_place(&icons, self.w(), self.h(), i) {
                        self.launched_from = Some((r, Instant::now()));
                    }
                    if let Some(d) = shell::desk_list().get(i) {
                        self.launch(d.cmd);
                    }
                    self.full = true;
                }
                // held: opened when let go, or moved along the dock (`moved`)
                Hit::DockApp(k) => {
                    let cmd = shell::pinned().get(k).map(|&i| shell::apps()[i].cmd.to_string());
                    self.dock_held = Some((phai_display::dock::Tile::App(k), cmd, (x, y), false));
                    self.full = true;
                }
                Hit::Lang => self.switch_language(),
                // the sound and the battery on the menu bar open การตั้งค่าด่วน, as Windows' do
                Hit::Sound => self.quick_toggle(),
                Hit::Drive => self.eject(),
                Hit::Bell => self.bell_toggle(),
                // a program of the list after the line is held as the main ones are (it may be moved
                // before the line); another program's windows come forward at once
                Hit::DockWin(k) => {
                    let owners: Vec<shell::Owner> = self.listed().into_iter().map(|i| self.owner_of(i)).collect();
                    match shell::extras(&owners).get(k) {
                        Some(shell::Owner::App(i)) => {
                            let cmd = shell::apps().get(*i).map(|a| a.cmd.to_string());
                            self.dock_held = Some((phai_display::dock::Tile::Win(k), cmd, (x, y), false));
                        }
                        Some(o) => {
                            let o = o.clone();
                            self.activate(&o);
                        }
                        None => {}
                    }
                    self.full = true;
                }
                Hit::Tab(k) => {
                    // the window comes forward; the one in front already goes down, as Windows' taskbar does
                    if let Some(&j) = self.listed().get(k) {
                        let key = (self.wins[j].client, self.wins[j].toplevel);
                        if self.focus == Some(key) && !self.wins[j].minimized {
                            self.minimize(j);
                        } else {
                            self.ctx_act(CtxAct::Show(key));
                        }
                    }
                    self.full = true;
                }
                Hit::Win(i, part) => {
                    let key = (self.wins[i].client, self.wins[i].toplevel);
                    if self.focus != Some(key) {
                        self.set_focus(Some(key));
                    }
                    let Some(i) = self.index(key) else { return };
                    match part {
                        Part::Close => self.close(i),
                        Part::Maximize => self.toggle_max(i),
                        Part::Minimize => self.minimize(i),
                        Part::Title if double => self.toggle_max(i),
                        Part::Title => self.drag = Some(Drag::Move { key, dx: x - self.wins[i].x, dy: y - self.wins[i].y }),
                        Part::Edge(e) => self.ask(key, Ask::Resize(e)),
                        Part::Content if (key.0, key.1) == (ABOUT, CONTROL_WIN) => {
                            if let Some((r, _)) = self.content(&self.wins[i]) {
                                self.cp_click(r, x, y);
                            }
                        }
                        Part::Content if (key.0, key.1) == (ABOUT, SERVER_WIN) => {
                            if let Some((r, _)) = self.content(&self.wins[i]) {
                                // the name box (Studio's text box): the keyboard in it, the caret where pressed
                                let area = shell::to_surface(r);
                                let mut l = phai_display::server_manager::live(&self.server);
                                if phai_display::server_manager_ui::FORM.click_text(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, area, &mut l, x, y) {
                                    phai_display::server_manager::keep_name(&mut self.server, &l);
                                    self.full = true;
                                    return;
                                }
                                self.server.name_focus = false;
                                // a row of a page's list chosen (เพิ่มบริการ's service for its button)
                                // (ออฟฟิศ: a machine's delete button)
                                if let Some(k) = phai_display::server_manager::press_list(area, &mut self.server, x, y) {
                                    if let Some(k) = k {
                                        self.server_click(k);
                                    }
                                    self.full = true;
                                    return;
                                }
                                // the form's (designed in Phai Studio)
                                if let Some(k) = phai_display::server_manager::click(shell::to_surface(r), &self.server, x, y) {
                                    self.server_click(k);
                                }
                            }
                        }
                        Part::Content if (key.0, key.1) == (ABOUT, MACHINE_WIN) => {
                            if let Some((r, _)) = self.content(&self.wins[i]) {
                                if let Some(k) = phai_display::about::button_at(r, x, y) {
                                    self.machine_click(k, r);
                                }
                            }
                        }
                        Part::Content if (key.0, key.1) == (ABOUT, SUDO_WIN) => {
                            if let Some((r, _)) = self.content(&self.wins[i]) {
                                match phai_display::sudo::controls(r).iter().find(|(b, _)| b.contains(x, y)).map(|&(_, k)| k) {
                                    Some(SudoCtl::Eye) => self.sudo.show = !self.sudo.show,
                                    Some(SudoCtl::Ok) => self.sudo_try(),
                                    Some(SudoCtl::Cancel) => self.sudo_close(),
                                    _ => {}
                                }
                                self.full = true;
                            }
                        }
                        Part::Content if (key.0, key.1) == (ABOUT, SETUP_WIN) => {
                            if let Some((r, _)) = self.content(&self.wins[i]) {
                                if let Some(&(_, ctl)) = phai_display::setup::controls(r, &self.setup).iter().find(|(b, _)| b.contains(x, y)) {
                                    self.setup_click(ctl);
                                    // a field: the caret where the click landed, as in every box
                                    if let Ctl::Field(_) = ctl {
                                        phai_display::setup::click_field(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, r, &mut self.setup, x, y);
                                    }
                                }
                            }
                        }
                        Part::Content => {
                            if self.kb.alt {
                                self.drag = Some(Drag::Move { key, dx: x - self.wins[i].x, dy: y - self.wins[i].y });
                            } else {
                                if self.pointer_in.is_none() {
                                    self.moved();
                                }
                                if let Some(cl) = self.clients.get_mut(&key.0) {
                                    let _ = cl.pointer_button(code as u32, true);
                                }
                            }
                        }
                    }
                }
            }
        }

        fn switch_language(&mut self) {
            self.kb.group = 1 - self.kb.group;
            self.language_changed();
        }

        fn language_changed(&mut self) {
            let t = if self.kb.group == 1 { format!("ภาษา{}", self.kb.thai.thai_name) } else { "ภาษาอังกฤษ (English)".to_string() };
            self.toast(t);
            self.send_modifiers();
        }

        fn send_modifiers(&mut self) {
            if let Some(k) = self.focus {
                let (dep, locked) = self.kb.masks();
                let g = self.kb.group;
                if let Some(c) = self.clients.get_mut(&k.0) {
                    let _ = c.modifiers(dep, 0, locked, g);
                }
            }
        }

        /// A key, a click, a move or a touch: idle counted afresh, the screen back if it was off.
        fn touched(&mut self) {
            self.last_input = Instant::now();
            let d = self.power.input();
            if !d.is_empty() {
                self.power_do(d);
            }
        }

        fn english(&self) -> bool {
            phai_surface::words::language() == "en"
        }

        /// What power.rs is told this moment.
        fn power_now(&self) -> phai_display::power::Now {
            let i = self.focus.and_then(|k| self.index(k));
            phai_display::power::Now {
                ms: self.power_clock.0.elapsed().as_millis() as u64,
                idle_ms: self.last_input.elapsed().as_millis() as u64,
                battery: self.power_battery,
                full_screen: i.is_some_and(|i| self.wins[i].full && !self.wins[i].minimized),
                playing: self.wins.iter().any(|w| !w.minimized && self.clients.get(&w.client).is_some_and(|c| c.keeps_on(w.surface))),
                installing: self.live,
                external: self.external,
            }
        }

        /// Once a second: the settings read the first time, the battery and the other screens every
        /// ten seconds, a sleep noticed (ours answered, or the clock jumped: another's), then what
        /// idle and the battery ask.
        fn power_tick(&mut self) {
            if self.power_ready && self.power_tick_at.elapsed() < Duration::from_secs(1) {
                return;
            }
            self.power_tick_at = Instant::now();
            if !self.power_ready {
                self.power_ready = true;
                let set = phai_display::power::Settings::parse(&std::fs::read_to_string(phai_display::power::SETTINGS_FILE).unwrap_or_default(), shell::server());
                let lid = self.devices.iter().any(|d| d.kind == Kind::Lid);
                let caps = phai_display::power::machine::caps(shell::server(), lid);
                eprintln!("phai-display: power: lid {}, battery {}, sleep {:?}, hibernate {}, modes {}", caps.lid, caps.battery, caps.sleep, caps.hibernate, caps.modes.any());
                self.power = phai_display::power::Engine::new(set, caps);
                self.power_read = Instant::now() - Duration::from_secs(60);
            }
            if self.power_read.elapsed() >= Duration::from_secs(10) {
                self.power_read = Instant::now();
                self.power_battery = phai_display::power::machine::supply().reading();
                self.external = self.screen.others_connected();
            }
            // a sleep: ours answered, or the wall clock ran ahead of the monotonic one (a sleep
            // from elsewhere: the monotonic clock does not count it)
            let mut woke = false;
            if let Some(rx) = &self.suspend_rx {
                match rx.try_recv() {
                    Ok((state, r)) => {
                        self.suspend_rx = None;
                        woke = true;
                        if let Err(e) = r {
                            eprintln!("phai-display: {state} refused: {e}");
                            let en = self.english();
                            // hibernate: the memory did not fit the swap (ENOSPC, ENOMEM) said as such
                            let full = matches!(e.raw_os_error(), Some(28) | Some(12));
                            self.toast(match (state == "disk", full, en) {
                                (true, true, false) => "ไฮเบอร์เนตไม่สำเร็จ: พื้นที่ swap ไม่พอเก็บงานที่เปิดอยู่ ลองปิดบางโปรแกรมแล้วลองใหม่".to_string(),
                                (true, true, true) => "Could not hibernate: the swap space cannot hold what is open; close some programs and try again".to_string(),
                                (true, false, false) => format!("ไฮเบอร์เนตไม่สำเร็จ ({e})"),
                                (true, false, true) => format!("Could not hibernate ({e})"),
                                (false, _, false) => format!("พักเครื่องไม่สำเร็จ ({e})"),
                                (false, _, true) => format!("The machine could not sleep ({e})"),
                            });
                        }
                    }
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => self.suspend_rx = None,
                    Err(_) => {}
                }
            }
            let mono = self.power_clock.0.elapsed();
            let wall = std::time::SystemTime::now().duration_since(self.power_clock.1).unwrap_or_default();
            if wall > mono + Duration::from_secs(5) {
                woke = true;
            }
            // the two clocks start together again (the wall clock also moves when the time is set)
            let ms = self.power_clock.0.elapsed().as_millis() as u64;
            self.power_clock.1 = std::time::SystemTime::now() - mono;
            if woke {
                eprintln!("phai-display: awake again");
                if let Err(e) = self.screen.set_again() {
                    eprintln!("phai-display: the screen's mode again after the wake: {e}");
                }
                self.second_again();
                self.full = true;
                self.last_input = Instant::now();
                self.power_read = Instant::now() - Duration::from_secs(60);
                let d = self.power.woke(ms);
                self.power_do(d);
            }
            // the office's policy of the person logged in (none at the login page)
            self.power.most_lock = self.policy.lock_minutes;
            let now = self.power_now();
            let d = self.power.tick(&now, self.english());
            self.power_do(d);
        }

        /// Sleep (`mem` or `freeze`) or hibernate (`disk`): the screen locked first when the
        /// settings ask (and the person has a password), then the kernel told, from a thread (the
        /// write returns when the machine is awake).
        fn suspend(&mut self, state: &'static str) {
            if self.suspend_rx.is_some() {
                return;
            }
            if self.power.set.wake_lock {
                self.lock();
            }
            self.full = true;
            let (tx, rx) = std::sync::mpsc::channel();
            self.suspend_rx = Some(rx);
            eprintln!("phai-display: to {state}");
            std::thread::spawn(move || {
                // the lock screen drawn before the machine stops
                std::thread::sleep(Duration::from_millis(600));
                let _ = tx.send((state, phai_display::power::machine::suspend(state)));
            });
        }

        /// What power.rs decided, done.
        fn power_do(&mut self, ds: Vec<phai_display::power::Do>) {
            use phai_display::power::Do;
            use phai_display::quick::machine as hw;
            for d in ds {
                match d {
                    Do::Dim(on) => {
                        // the backlight lowered where there is one (it saves power); else the picture
                        if on {
                            if let Some(b) = hw::backlight() {
                                self.backlight_dim = Some(b);
                                hw::set_backlight(b * 0.3);
                            }
                        } else if let Some(b) = self.backlight_dim.take() {
                            hw::set_backlight(b);
                        }
                        self.full = true;
                    }
                    Do::Screen(on) => {
                        if let Err(e) = self.screen.dark(!on) {
                            eprintln!("phai-display: the screen {}: {e}", if on { "on" } else { "off" });
                        }
                        self.second_dark(!on);
                        if on {
                            self.full = true;
                        }
                    }
                    Do::Sleep => {
                        let state = self.power.caps.sleep.unwrap_or("mem");
                        self.suspend(state);
                    }
                    Do::Hibernate => self.suspend("disk"),
                    Do::Shutdown => self.power(),
                    Do::Lock => {
                        // no key, click or move for the lock's minutes (แผงควบคุม › พลังงาน, or the
                        // office's policy): the lock screen, the wallpaper and the clock, until the
                        // screen goes off; only over a person's session (not the login page or the CD's)
                        if self.login.is_none() && self.session_started && !self.live {
                            eprintln!("phai-display: no input for a while: locked");
                            self.lock_quietly();
                        }
                    }
                    // the menu is of a person's session: over the login page and the lock, the question alone
                    Do::Ask if self.login.is_none() => {
                        self.phai_menu = Some(self.open_phai_menu());
                        self.full = true;
                    }
                    Do::Ask | Do::AskOff => {
                        if self.power_ask.is_none() {
                            self.ask_power(phai_display::power_ask::Act::Shutdown);
                        }
                    }
                    Do::Saver(on) => {
                        if self.power.set.saver_dim {
                            if on {
                                if let Some(b) = hw::backlight() {
                                    self.backlight_saver = Some(b);
                                    hw::set_backlight(b * 0.7);
                                }
                            } else if let Some(b) = self.backlight_saver.take() {
                                hw::set_backlight(b);
                            }
                        }
                        self.quick_hw.2 = Some(on);
                        self.full = true;
                    }
                    Do::Mode(m) => {
                        for f in phai_display::power::machine::set_mode(&self.power.caps.modes, m) {
                            eprintln!("phai-display: power mode {}: {f}", m.key());
                        }
                        // battery saver: 60 Hz (unless a refresh was chosen)
                        self.apply_refresh();
                    }
                    Do::Note(t) => self.toast(t),
                    Do::Charger => {
                        let (t, line) = if self.english() { ("This computer is slow because of its charger", "Its power cannot be read. Unplug it, then plug it in firmly") } else { ("เครื่องช้าลงเพราะสายชาร์จ", "อ่านกำลังไฟไม่ได้ ถอดแล้วเสียบใหม่ให้แน่น") };
                        self.tell(phai_display::bell::Kind::Battery, t, line, Some(format!("{t} {line}")));
                    }
                    Do::Low(t, empty) => {
                        // nearly empty comes up through ห้ามรบกวน: the work is about to be lost
                        let line = if self.english() { "Plug in the charger" } else { "เสียบสายชาร์จก่อนเครื่องดับ" };
                        if self.bell.quiet && empty {
                            self.toast(t.clone());
                        }
                        self.tell(phai_display::bell::Kind::Battery, &t, line, Some(t.clone()));
                    }
                }
            }
        }

        fn power(&mut self) {
            if std::env::var("PHAI_DESKTOP_SESSION").is_ok_and(|v| v == "1") {
                return self.leave("poweroff");
            }
            self.quit = true;
        }

        fn restart(&mut self) {
            if std::env::var("PHAI_DESKTOP_SESSION").is_ok_and(|v| v == "1") {
                return self.leave("reboot");
            }
            self.quit = true;
        }

        /// ปิดเครื่องตอนนี้ไหม (the owner, 2026-12-13): asked before shutting down or restarting, with
        /// the programs still open (people's own, not Phai's own panels) named; the menus close.
        fn ask_power(&mut self, act: phai_display::power_ask::Act) {
            let mut a = phai_display::power_ask::Ask::new(act, &self.people_open(), shell::server(), Instant::now());
            // from the lock screen: the programs are behind the lock and cannot be asked to close
            a.locked = self.login.is_some();
            self.power_ask = Some(a);
            self.power_ask_drawn = None;
            self.menu = None;
            self.phai_menu = None;
            self.quick_open = false;
            self.bell.open = false;
            self.full = true;
        }

        /// The people's programs open now (not Phai's own panels), by the names people read.
        fn people_open(&self) -> Vec<String> {
            self.listed().into_iter().filter(|&i| self.wins[i].client != ABOUT).map(|i| self.title_of(i)).collect()
        }

        /// The question answered. ปิดเครื่อง with programs open asks each to close (each asks about its
        /// unsaved work in its own window) and waits for them ([`Self::power_closing`]); บังคับปิด, or
        /// ปิดเครื่อง with nothing open, does the act at once; anything else puts it away.
        fn power_answer(&mut self, ans: Answer) {
            self.power_ask_drawn = None;
            self.full = true;
            // the sound at the press, not when the programs have closed
            let session = std::env::var("PHAI_DESKTOP_SESSION").is_ok_and(|v| v == "1");
            match ans {
                Answer::Go | Answer::Force if session && self.power_ask.is_some() => self.goodbye(),
                Answer::Cancel => self.goodbye_cancel(),
                _ => {}
            }
            if ans == Answer::Go && self.power_ask.as_ref().is_some_and(|a| a.go_asks()) {
                let ask: Vec<usize> = self.listed().into_iter().filter(|&i| self.wins[i].client != ABOUT).collect();
                // each window asked once, from the last (closing one moves the others' places)
                for &i in ask.iter().rev() {
                    self.close(i);
                }
                if let Some(a) = self.power_ask.as_mut() {
                    a.closing = true;
                }
                eprintln!("phai-display: {} programs asked to close before the machine stops", ask.len());
                return;
            }
            let act = self.power_ask.take().map(|a| a.act);
            match (ans, act) {
                (Answer::Go | Answer::Force, Some(phai_display::power_ask::Act::Shutdown)) => self.power(),
                (Answer::Go | Answer::Force, Some(phai_display::power_ask::Act::Restart)) => self.restart(),
                _ => {}
            }
        }

        /// Ctrl+Alt+Delete: the security page over everything; the window in front lets go of the keyboard
        /// (it has it back on ยกเลิก).
        fn secure_open(&mut self) {
            let Some(a) = self.person.clone() else { return };
            self.menu = None;
            self.ctx = None;
            self.phai_menu = None;
            self.quick_open = false;
            self.bell.open = false;
            self.switcher = None;
            let keep = self.focus;
            self.set_focus(None);
            self.focus_before_secure = keep;
            let who = if a.full_name.trim().is_empty() { a.name.clone() } else { a.full_name.clone() };
            self.secure = Some(phai_display::secure::Page::new(&who));
            eprintln!("phai-display: Ctrl+Alt+Delete: the security page");
            self.full = true;
        }

        /// The page put away; `back`: the window that had the keyboard has it again (not when the page
        /// leads to the lock screen or out of the session).
        fn secure_close(&mut self, back: bool) {
            self.secure = None;
            let keep = self.focus_before_secure.take();
            if back {
                if let Some(k) = keep.filter(|k| self.index(*k).is_some()) {
                    self.set_focus(Some(k));
                }
            } else {
                self.focus_before_lock = keep;
            }
            self.full = true;
        }

        fn secure_step(&mut self, by: i32) {
            if let Some(p) = self.secure.as_mut() {
                p.menu = None;
                p.step(by);
            }
            self.full = true;
        }

        /// What the page's press, key or menu row chose.
        fn secure_do(&mut self, press: phai_display::secure::Press) {
            use phai_display::secure::Press as P;
            let (sw, sh) = (self.w(), self.h());
            let can_sleep = self.power.caps.sleep.is_some();
            self.full = true;
            match press {
                P::Cancel => self.secure_close(true),
                P::Nothing => {}
                P::MenuOff => {
                    if let Some(p) = self.secure.as_mut() {
                        p.menu = None;
                    }
                }
                P::Power => {
                    if let Some(p) = self.secure.as_mut() {
                        p.menu = match p.menu {
                            Some(_) => None,
                            None => phai_display::secure::power_menu(sw, sh, p, can_sleep),
                        };
                    }
                }
                P::Lock => {
                    self.secure_close(false);
                    self.lock();
                    // an account with no password cannot be locked: the desktop as it was
                    if self.login.is_none() {
                        let k = self.focus_before_lock.take();
                        if let Some(k) = k.filter(|k| self.index(*k).is_some()) {
                            self.set_focus(Some(k));
                        }
                    }
                }
                // the screen locked with ผู้ใช้อื่น chosen and the card up, to type another's name (the
                // card says the first person's programs end if another logs in); an account with no
                // password cannot be locked: ออกจากระบบ, whose page has everyone on it
                P::Switch => {
                    self.secure_close(false);
                    self.lock();
                    match self.login.as_mut() {
                        Some(l) => {
                            if l.people.len() > 1 {
                                l.choose(1);
                            }
                            l.curtain = false;
                        }
                        None => self.logout(),
                    }
                }
                P::Logout => {
                    self.secure_close(false);
                    self.logout();
                }
                P::Password => {
                    self.secure_close(false);
                    self.change_password();
                }
                P::Tasks => {
                    self.secure_close(true);
                    let (w, h) = (self.w(), self.h());
                    self.force_quit_list((w / 2 - 120, h / 3));
                }
                P::Sleep => {
                    self.secure_close(true);
                    let state = self.power.caps.sleep.unwrap_or("mem");
                    self.suspend(state);
                }
                // asked over the desktop, where the programs can answer whether to save
                P::Restart => {
                    self.secure_close(true);
                    self.ask_power(phai_display::power_ask::Act::Restart);
                }
                P::Shutdown => {
                    self.secure_close(true);
                    self.ask_power(phai_display::power_ask::Act::Shutdown);
                }
            }
        }

        /// เปลี่ยนรหัสผ่าน: the lock screen's card asks the person's old password, then the new one twice
        /// (the steps an office account that must change its password takes); Escape goes back. Only the
        /// person whose session it is: no one else is offered.
        fn change_password(&mut self) {
            if self.login.is_some() || self.live {
                return;
            }
            let Some(a) = self.person.clone() else { return };
            let office = std::fs::read_to_string(account::OFFICE_FILE).ok().and_then(|t| account::office_name(&t));
            let mut l = shell::Login::of(vec![(a.name.clone(), a.full_name.clone())], &a.name);
            if account::is_office(&a) {
                l = l.with_office(office.as_deref().unwrap_or(""));
            }
            l.locked = true;
            l.changing = true;
            // an account with no password yet: straight to the new one
            let shadow = std::fs::read_to_string("/etc/shadow").unwrap_or_default();
            if !account::is_office(&a) && account::shadow_hash(&shadow, &a.name).is_none() {
                l.must_change(String::new());
            }
            self.login = Some(l);
            self.menu = None;
            self.full = true;
        }

        /// เปลี่ยนรหัสผ่าน put away (Escape): the desktop as it was, no password asked (the person was at it).
        fn change_password_cancel(&mut self) {
            self.login = None;
            let k = self.focus_before_lock.take();
            if let Some(k) = k.filter(|k| self.index(*k).is_some()) {
                self.set_focus(Some(k));
            }
            self.full = true;
        }

        /// A local account's new password: SHA-512 crypt (as phai-users makes it), given to chpasswd -e.
        fn set_local_password(&mut self, login: &str, new: &str) -> bool {
            let mut salt = [0u8; 12];
            let ok = std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut salt)).is_ok();
            if !ok {
                return false;
            }
            const ABC: &[u8] = b"./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
            let salt: String = salt.iter().map(|b| ABC[(*b as usize) % 64] as char).collect();
            let hash = phai_crypto::shacrypt::sha512_crypt(new.as_bytes(), salt.as_bytes(), None);
            let _users = phai_sys::account::alone();
            let child = std::process::Command::new("chpasswd").arg("-e").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
            let Ok(mut child) = child else { return false };
            if let Some(mut i) = child.stdin.take() {
                let _ = std::io::Write::write_all(&mut i, format!("{login}:{hash}\n").as_bytes());
            }
            child.wait().is_ok_and(|s| s.success())
        }

        /// While the programs close: the card names those left, and the act is done when none is.
        fn power_closing(&mut self) {
            let open = self.people_open();
            let Some(a) = self.power_ask.as_mut().filter(|a| a.closing) else { return };
            let before = a.open.len();
            a.still(&open);
            if a.open.is_empty() {
                eprintln!("phai-display: every program closed: the machine stops");
                self.power_answer(Answer::Force);
            } else if a.open.len() != before {
                self.full = true;
            }
        }

        fn key(&mut self, code: u16, value: i32) {
            let pressed = value != 0;
            // ปิดเครื่องตอนนี้ไหม: Escape cancels, Enter does it (not while the programs close: the keys
            // are theirs, to answer what they ask)
            if value == 1 && self.power_ask.as_ref().is_some_and(|a| !a.closing) {
                match code {
                    phai_input::KEY_ESC => return self.power_answer(Answer::Cancel),
                    phai_input::KEY_ENTER | 96 => return self.power_answer(Answer::Go),
                    _ => {}
                }
            }
            // Ctrl+Alt+Delete: the security page, over a person's session (phai-display holds the keyboard,
            // so the kernel never restarts the machine on these keys)
            if value == 1 && code == phai_input::KEY_DELETE && self.kb.ctrl && self.kb.alt && self.login.is_none() && self.session_started && !self.bare() && self.secure.is_none() && self.power_ask.is_none() {
                self.secure_open();
                return;
            }
            // while it is open the keys are its own: ↑ ↓ Tab choose a row, Enter does it, Escape goes back
            if self.secure.is_some() && self.login.is_none() {
                self.kb.key(code, pressed);
                if value != 0 {
                    use phai_display::secure::Press as P;
                    match code {
                        phai_input::KEY_ESC => self.secure_do(if self.secure.as_ref().is_some_and(|p| p.menu.is_some()) { P::MenuOff } else { P::Cancel }),
                        phai_input::KEY_UP => self.secure_step(-1),
                        phai_input::KEY_DOWN => self.secure_step(1),
                        phai_input::KEY_TAB => self.secure_step(if self.kb.shift { -1 } else { 1 }),
                        phai_input::KEY_ENTER | 96 | phai_input::KEY_SPACE if value == 1 => {
                            if let Some(p) = self.secure.as_ref().and_then(|p| p.enter()) {
                                self.secure_do(p);
                            }
                        }
                        _ => {}
                    }
                }
                return;
            }
            // Win alone opens the program panel when let go, as Windows' Start; Win with another key
            // (Win+I, Win+A, Win+L, Win+arrows) does that key's thing only
            if code == phai_input::KEY_LEFTMETA {
                if value == 1 {
                    self.meta_alone = true;
                }
            } else if value == 1 {
                self.meta_alone = false;
            }
            // the way out: Ctrl+Alt+Backspace
            if pressed && code == phai_input::KEY_BACKSPACE && self.kb.ctrl && self.kb.alt {
                self.quit = true;
                return;
            }
            if self.login.is_some() {
                let press = if value == 2 { self.kb.key(code, true) } else { self.kb.key(code, pressed) };
                if let Some(Press::Switch(_)) = press {
                    self.language_changed();
                    return;
                }
                if pressed {
                    self.login_key(press);
                }
                return;
            }
            // Win+L: lock the screen
            if value == 1 && code == KEY_L && self.kb.meta {
                self.menu = None;
                self.lock();
                return;
            }
            // Win+Tab: every window as a picture, staying (Task View): Tab and the arrows move, Enter or a
            // click brings one, Esc goes back
            if value == 1 && code == phai_input::KEY_TAB && self.kb.meta && !self.bare() && self.login.is_none() && self.switcher.is_none() {
                self.switcher_open(false);
                if let Some((_, chosen)) = self.switcher.as_mut() {
                    *chosen = 0;
                    self.switcher_stays = true;
                }
                return;
            }
            if self.switcher.is_some() && self.switcher_stays && value != 0 {
                use phai_input::{KEY_DOWN, KEY_ENTER, KEY_KPENTER, KEY_LEFT, KEY_RIGHT, KEY_SPACE, KEY_UP};
                let back = (code == phai_input::KEY_TAB && self.kb.shift) || code == KEY_LEFT || code == KEY_UP;
                let on = (code == phai_input::KEY_TAB && !self.kb.shift) || code == KEY_RIGHT || code == KEY_DOWN;
                if back || on {
                    if let Some((cards, chosen)) = self.switcher.as_mut() {
                        let n = cards.len();
                        *chosen = if back { (*chosen + n - 1) % n } else { (*chosen + 1) % n };
                    }
                    self.full = true;
                    return;
                }
                if value == 1 && matches!(code, KEY_ENTER | KEY_KPENTER | KEY_SPACE) {
                    self.switcher_stays = false;
                    self.switcher_done();
                    return;
                }
            }
            // Alt+Tab (Shift: back): the windows as pictures; letting go of Alt brings the chosen one
            if value != 0 && code == phai_input::KEY_TAB && self.kb.alt && !self.bare() && self.login.is_none() {
                match self.switcher.as_mut() {
                    Some((cards, chosen)) => {
                        let n = cards.len();
                        *chosen = if self.kb.shift { (*chosen + n - 1) % n } else { (*chosen + 1) % n };
                        self.full = true;
                    }
                    None => self.switcher_open(self.kb.shift),
                }
                return;
            }
            if self.switcher.is_some() {
                if value == 0 && matches!(code, phai_input::KEY_LEFTALT | phai_input::KEY_RIGHTALT) {
                    self.kb.key(code, false);
                    self.switcher_done();
                    return;
                }
                if value == 1 && code == phai_input::KEY_ESC {
                    self.switcher = None;
                    self.full = true;
                    return;
                }
            }
            // Win+arrows: Snap (left and right halves, up the whole area, down back)
            if value == 1 && self.kb.meta && !self.bare() && matches!(code, phai_input::KEY_LEFT | phai_input::KEY_RIGHT | phai_input::KEY_UP | phai_input::KEY_DOWN) {
                // with Shift, to the other screen, as Windows'
                if self.span.is_some() && self.kb.shift && matches!(code, phai_input::KEY_LEFT | phai_input::KEY_RIGHT) {
                    self.send_key();
                } else {
                    self.snap_key(code);
                }
                return;
            }
            // Ctrl+Alt+Esc: บังคับปิดโปรแกรม (as the Mac's Force Quit), in the middle of the screen; Ctrl+Shift+Esc
            // too, where Windows' hands look for the Task Manager
            if value == 1 && code == phai_input::KEY_ESC && self.kb.ctrl && (self.kb.alt || self.kb.shift) && !self.bare() {
                let (w, h) = (self.w(), self.h());
                self.force_quit_list((w / 2 - 120, h / 3));
                return;
            }
            // Windows' keys with Win (the owner, 2026-12-15: "อยากได้ shortcut หรือกดปุ่มต่างๆ เหมือน windows เลย"):
            // Win+E ไฟล์ไผ่, Win+D the desktop and back, Win+S / Win+R the program panel to type a name,
            // Win+Shift+S a picture of the screen. Notebooks send Win+S, Win+Q or Win+F for the key with the glass under Fn, and
            // Win+P for the one with two screens
            if value == 1 && self.kb.meta && !self.bare() && matches!(code, KEY_E | KEY_D | KEY_S | KEY_R | KEY_Q | KEY_F | KEY_P) {
                match code {
                    KEY_E => self.launch("phai-files"),
                    KEY_D => self.show_desktop(),
                    KEY_S if self.kb.shift => self.screenshot(),
                    KEY_R if self.kb.shift => self.record_toggle(),
                    KEY_P => self.second_key(),
                    _ => {
                        if self.menu.is_none() {
                            self.toggle_menu();
                        }
                    }
                }
                return;
            }
            // the search key of its own
            if code == phai_input::events::KEY_SEARCH {
                if value == 1 && !self.bare() && self.menu.is_none() {
                    self.toggle_menu();
                }
                return;
            }
            // Win+1..9 and Win+0, as Windows' taskbar: the dock's N-th tile after ไผ่ opened, or its
            // windows brought forward
            if value == 1 && self.kb.meta && !self.bare() && (phai_input::KEY_1..=phai_input::KEY_0).contains(&code) {
                let n = if code == phai_input::KEY_0 { 0 } else { (code - phai_input::KEY_1 + 1) as usize };
                let owners: Vec<shell::Owner> = self.listed().into_iter().map(|i| self.owner_of(i)).collect();
                match switcher::numbered(n, shell::pinned().len(), shell::extras(&owners).len()) {
                    Some(phai_display::dock::Tile::App(k)) => self.dock_open(k),
                    Some(phai_display::dock::Tile::Win(k)) => self.dock_win_open(k),
                    None => {}
                }
                self.full = true;
                return;
            }
            // Win+I: แผงควบคุม
            if value == 1 && code == KEY_I && self.kb.meta && !self.bare() {
                self.open_settings();
                return;
            }
            if value == 1 && code == phai_input::KEY_ESC && self.phai_menu.is_some() {
                self.phai_menu = None;
                self.full = true;
                return;
            }
            // Win+A: การตั้งค่าด่วน, as on Windows
            if value == 1 && code == KEY_A && self.kb.meta && !self.bare() {
                self.quick_toggle();
                return;
            }
            // Win+N: ระฆังแจ้งเตือน, as on Windows; Escape closes it
            if value == 1 && (code == KEY_N && self.kb.meta && !self.bare() || code == phai_input::KEY_ESC && self.bell.open) {
                self.bell_toggle();
                return;
            }
            // Escape closes การตั้งค่าด่วน
            if value == 1 && code == phai_input::KEY_ESC && self.quick_open {
                self.quick_toggle();
                return;
            }
            // Alt+F4: closes the window in front, as its red button does (as on Windows)
            if value == 1 && code == 62 && self.kb.alt {
                if let Some(i) = self.focus.and_then(|f| self.index(f)) {
                    self.close(i);
                }
                return;
            }
            // Print Screen: จับภาพจอ
            if value == 1 && code == 99 {
                self.screenshot();
                return;
            }
            if value == 0 && code == phai_input::KEY_LEFTMETA && !self.bare() && std::mem::take(&mut self.meta_alone) {
                self.toggle_menu();
                self.full = true;
            }
            // the installer's end, from the keyboard too (its pages before: setup.rs `key`)
            if value == 1 && self.menu.is_none() && self.focus == Some((ABOUT, SETUP_WIN)) {
                let ctl = match (self.setup.page, code) {
                    (2, phai_input::KEY_ENTER) => Some(Ctl::Restart),
                    (5, phai_input::KEY_ENTER) => Some(Ctl::Restart),
                    (3, phai_input::KEY_ENTER) => Some(Ctl::Again),
                    _ => None,
                };
                if let Some(c) = ctl {
                    self.setup_click(c);
                    return;
                }
            }
            let press = if value == 2 { self.kb.key(code, true) } else { self.kb.key(code, pressed) };
            if let Some(Press::Switch(_)) = press {
                self.language_changed();
                return;
            }
            if code == phai_input::KEY_GRAVE {
                return;
            }
            // Escape closes the right-click menu
            if pressed && self.ctx.is_some() && code == phai_input::KEY_ESC {
                self.ctx = None;
                self.full = true;
                return;
            }
            if pressed && self.menu.is_none() && self.focus == Some((ABOUT, SUDO_WIN)) {
                self.sudo_key(press);
                return;
            }
            // จัดการเซิร์ฟเวอร์'s name box, in Studio's own way of typing; Enter renames
            if pressed && self.menu.is_none() && self.focus == Some((ABOUT, SERVER_WIN)) && self.server.name_focus && self.server.page == 4 {
                use phai_surface::EditKey as E;
                let ctrl = self.kb.ctrl;
                let k = match press {
                    // Ctrl+A: KEY_A is 30 (linux/input-event-codes.h), whatever the layout gives
                    Some(Press::Key(30)) if ctrl => Some(E::SelectAll),
                    Some(Press::Char('a' | 'A' | 'ฟ' | 'ฤ')) if ctrl => Some(E::SelectAll),
                    Some(Press::Char(c)) if !c.is_control() && !ctrl => Some(E::Char(c)),
                    Some(Press::Key(phai_input::KEY_BACKSPACE)) => Some(E::Backspace),
                    Some(Press::Key(phai_input::KEY_DELETE)) => Some(E::Delete),
                    Some(Press::Key(phai_input::KEY_LEFT)) => Some(E::Left),
                    Some(Press::Key(phai_input::KEY_RIGHT)) => Some(E::Right),
                    Some(Press::Key(phai_input::KEY_HOME)) => Some(E::Home),
                    Some(Press::Key(phai_input::KEY_END)) => Some(E::End),
                    Some(Press::Key(phai_input::KEY_ENTER)) => Some(E::Enter),
                    Some(Press::Key(phai_input::KEY_ESC)) => {
                        self.server.name_focus = false;
                        self.full = true;
                        return;
                    }
                    _ => None,
                };
                if let Some(k) = k {
                    if k == E::Enter {
                        self.server_click(shell::SrvCtl::Rename);
                        return;
                    }
                    let typed = self.server.name_edit.text.clone();
                    if let Some(k) = phai_display::server_manager::name_key(&typed, k) {
                        if let Some((r, _)) = self.wins.iter().find(|w| (w.client, w.toplevel) == (ABOUT, SERVER_WIN)).and_then(|w| self.content(w)) {
                            let mut l = phai_display::server_manager::live(&self.server);
                            phai_display::server_manager_ui::FORM.type_key(&mut shell::Surface { c: &mut self.canvas, look: &mut self.look }, shell::to_surface(r), &mut l, k);
                            phai_display::server_manager::keep_name(&mut self.server, &l);
                        }
                    } else {
                        // a letter it cannot take (Thai, a space, a dot): said, not typed
                        self.server.note = "ชื่อเครื่องใช้ภาษาอังกฤษตัวเล็ก ตัวเลข และ - ได้ไม่เกิน 63 ตัว (กด ~ เพื่อสลับภาษา)".into();
                    }
                    self.full = true;
                    return;
                }
            }
            // แผงควบคุม's boxes (the searches, the passwords), in Studio's own way of typing
            if pressed && self.menu.is_none() && self.focus == Some((ABOUT, CONTROL_WIN)) {
                use phai_surface::EditKey as E;
                let k = match press {
                    Some(Press::Key(phai_input::KEY_UP)) => Some(E::Up),
                    Some(Press::Key(phai_input::KEY_DOWN)) => Some(E::Down),
                    Some(Press::Key(phai_input::KEY_ENTER)) => Some(E::Enter),
                    // the rest as every box of the desktop's own takes them, Ctrl+A too
                    p => phai_display::setup::edit_key(p, self.kb.ctrl),
                };
                if let Some(k) = k {
                    if self.cp_key(k) {
                        return;
                    }
                }
            }
            if pressed && self.menu.is_none() && self.focus == Some((ABOUT, SETUP_WIN)) && matches!(self.setup.page, 0 | 4 | 6 | 8 | 9 | 10 | 11 | 12) {
                // a key held down goes no further by itself: Enter held on one page must never reach the disk's erasing
                if value != 2 || !matches!(press, Some(Press::Key(phai_input::KEY_ENTER | phai_input::KEY_ESC))) {
                    self.person_key(press);
                }
                return;
            }
            let (w, h) = (self.w(), self.h());
            if self.menu.is_some() {
                if pressed {
                    use phai_surface::EditKey as E;
                    let k = match press {
                        Some(Press::Char(c)) => Some(E::Char(c)),
                        Some(Press::Key(phai_input::KEY_BACKSPACE)) => Some(E::Backspace),
                        // the grid: left and right one, up and down a row
                        Some(Press::Key(phai_input::KEY_RIGHT)) => Some(E::Right),
                        Some(Press::Key(phai_input::KEY_LEFT)) => Some(E::Left),
                        Some(Press::Key(phai_input::KEY_DOWN)) => Some(E::Down),
                        Some(Press::Key(phai_input::KEY_UP)) => Some(E::Up),
                        Some(Press::Key(phai_input::KEY_ENTER)) => Some(E::Enter),
                        Some(Press::Key(phai_input::KEY_ESC)) => {
                            self.menu = None;
                            self.full = true;
                            return;
                        }
                        _ => None,
                    };
                    let Desk { menu, canvas, look, .. } = self;
                    let Some(l) = menu.as_mut() else { return };
                    let area = shell::to_surface(phai_display::programs::area(l, w, h));
                    let did = k.and_then(|k| phai_display::programs_ui::FORM.launcher_key(&mut shell::Surface { c: canvas, look }, area, l, k));
                    match did.map(|(_, d)| d) {
                        Some(phai_surface::launcher::KeyDid::Open(i)) => {
                            let app = phai_display::programs::app_of(l, i);
                            self.menu = None;
                            if let Some(i) = app {
                                self.launch(shell::apps()[i].cmd);
                            }
                            self.full = true;
                        }
                        Some(phai_surface::launcher::KeyDid::Changed) => self.full = true,
                        _ => {}
                    }
                }
                return;
            }
            if value == 2 {
                return;
            }
            if let Some(k) = self.focus {
                if let Some(c) = self.clients.get_mut(&k.0) {
                    let _ = c.key(code as u32, pressed);
                }
                if matches!(code, phai_input::KEY_LEFTSHIFT | phai_input::KEY_RIGHTSHIFT | phai_input::KEY_LEFTCTRL | phai_input::KEY_RIGHTCTRL | phai_input::KEY_LEFTALT | phai_input::KEY_RIGHTALT | phai_input::KEY_CAPSLOCK | phai_input::KEY_LEFTMETA) {
                    self.send_modifiers();
                }
            }
        }

        /// The wind stopped: the still wallpaper back, the grove's parts let go.
        fn calm(&mut self) {
            self.breeze_rx = None;
            if let Some(b) = self.breeze.take() {
                (self.look.wallpaper, self.look.frosted) = b.still;
                self.full = true;
            }
        }

        /// Whether the grove moves now: while the login page shows, never behind a person's desktop (the owner,
        /// 2026-12-27: "desktop ไผ่ไม่ต้องโยกนะ ลายตา"), unless turned off
        /// (`PHAI_WIND=off` in phai-display's environment, the look's wind off or no grove:
        /// แผงควบคุม › ปรับแต่ง › พื้นหลัง) or its parts could not be made.
        fn breeze_wanted(&self) -> bool {
            self.login.is_some() && !self.breeze_off && std::env::var_os("PHAI_WIND").map_or(true, |v| v != "off") && phai_display::personalize::wind()
        }

        /// The look changed (แผงควบคุม › ปรับแต่ง, the person's file written by another program, the
        /// hour turning a look light by day, a login): the wallpaper made again when it is what changed,
        /// everything drawn again in it, แผงควบคุม filled again.
        fn look_tick(&mut self) {
            use phai_display::personalize::Change;
            let change = phai_display::personalize::poll();
            if change == Change::None {
                return;
            }
            if change == Change::Look {
                let t = Instant::now();
                let (w, h) = (self.screen.width, self.screen.height);
                let (wall, frost) = phai_display::wallpaper(w, h);
                // the login page's wind made again in the new colour
                self.breeze = None;
                self.breeze_rx = None;
                (self.look.wallpaper, self.look.frosted) = (wall.into(), frost.into());
                eprintln!("phai-display: the look's wallpaper made again in {} ms", t.elapsed().as_millis());
                self.wide_wall();
            }
            if self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, CONTROL_WIN)) {
                self.cp_fill();
            }
            self.full = true;
        }

        /// The next frame of the login page's wind, when one is due.
        fn breeze_tick(&mut self) {
            if !self.breeze_wanted() {
                self.calm();
                return;
            }
            // nobody sees it: the bamboo rests until the screen is on again
            if self.screen.is_dark() {
                return;
            }
            let (w, h) = (self.screen.width as usize, self.screen.height as usize);
            if self.breeze.is_none() {
                // the grove's parts are made in a thread (a few hundred ms on a slow machine): the
                // page answers keys meanwhile, still
                let Some(rx) = &self.breeze_rx else {
                    let (tx, rx) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        let grove = phai_display::bamboo::Moving::new(w, h, 0x5EED_0B5);
                        // the card, if there is one, takes the parts too
                        let card = grove.on_card();
                        let _ = tx.send((grove, card));
                    });
                    self.breeze_rx = Some(rx);
                    return;
                };
                let (grove, card) = match rx.try_recv() {
                    Ok(g) => g,
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        eprintln!("phai-display: the grove's wind could not be made: still");
                        self.breeze_rx = None;
                        self.breeze_off = true;
                        return;
                    }
                };
                self.breeze_rx = None;
                // made for another size (the screen changed meanwhile): made again
                if grove.size() != (w, h) {
                    return;
                }
                let seed = (now_unix() as u32).wrapping_mul(0x9E37_79B9) ^ std::process::id();
                let now = Instant::now();
                match &card {
                    Some(c) => eprintln!("phai-display: the login page's grove in the wind, laid by the graphics card {}", phai_display::bamboo::card_name(c)),
                    None => eprintln!("phai-display: the login page's moving wallpaper, drawn by the processor"),
                }
                self.breeze = Some(Breeze { grove, card, seed, born: now, due: now, costs: Vec::with_capacity(12), slow_said: false, frosted: false, band: 0, spare: Vec::new(), drawn: false, still: (self.look.wallpaper.clone(), self.look.frosted.clone()) });
            }
            let Some(b) = self.breeze.as_mut() else { return };
            let now = Instant::now();
            if now < b.due {
                return;
            }
            let t = b.born.elapsed().as_secs_f32();
            // rising over 2 s
            let strength = (t / 2.0).clamp(0.0, 1.0);
            let wind = phai_display::bamboo::Wind { t: t + 40.0, strength, seed: b.seed };
            // the login card's glass only when the card is up: under the curtain nothing is glass
            let card = self.login.as_ref().is_some_and(|l| !l.curtain);
            // by the graphics card, the frost with it (the processor's frost cost more than the
            // whole grove there), or the processor's bands; a card that fails is let go for good
            let on_card = b.card.as_mut().map(|c| if card { b.grove.frame_frosted_on(c, wind).map(|(g, f)| (g, Some(f))) } else { b.grove.frame_on(c, wind).map(|g| (g, None)) });
            let (wall, frost) = match on_card {
                Some(Some(both)) => both,
                Some(None) => {
                    eprintln!("phai-display: the graphics card failed the grove: drawn by the processor from now on");
                    b.card = None;
                    let mut wall = Vec::new();
                    b.grove.frame_into(t, wind, &mut wall);
                    let frost = card.then(|| phai_display::bamboo::frost(&wall, w, h));
                    (wall, frost)
                }
                None => {
                    let mut wall = std::mem::take(&mut b.spare);
                    b.grove.frame_into(t, wind, &mut wall);
                    // the frost only where glass is; whole the first time, and when the card has just come up
                    if card && b.frosted {
                        let sc = self.canvas.scale;
                        let (lw, lh) = (self.canvas.logical().w, self.canvas.logical().h);
                        let mut parts: Vec<_> = self.login.iter().flat_map(|l| phai_display::login::glass(lw, lh, l)).map(|r| {
                            let at = |v: i32| (v.max(0) as f32 * sc) as usize;
                            let (x, y) = (at(r.x), at(r.y));
                            (x, y, at(r.right()) + 2 - x.min(at(r.right())), at(r.bottom()) + 2 - y.min(at(r.bottom())))
                        }).collect();
                        let band = h.div_ceil(FROST_BANDS).max(1);
                        // the water's bands alone where only the water moves
                        let still = b.grove.top().saturating_sub(phai_display::bamboo::FROST_ROUND) / band;
                        b.band = b.band.max(still);
                        parts.push((0, b.band * band, w, band));
                        b.band = (b.band + 1) % FROST_BANDS;
                        // the other painters' hold on it let go, so it is written where it is (they are given it again below)
                        self.painters.iter_mut().for_each(|p| p.0.frosted = Default::default());
                        let frosted = std::sync::Arc::make_mut(&mut self.look.frosted);
                        for p in parts {
                            phai_display::bamboo::frost_part(&wall, w, h, p, frosted);
                        }
                    }
                    let whole = (card && !b.frosted).then(|| phai_display::bamboo::frost(&wall, w, h));
                    b.frosted = card;
                    (wall, whole)
                }
            };
            let cost = now.elapsed().as_secs_f32() * 1000.0;
            if b.costs.len() == 12 {
                b.costs.remove(0);
            }
            b.costs.push(cost);
            // the next frame: the wind's pace, or slower where a frame takes long (half the time
            // left to the rest of the screen and the programs), or on battery
            let mut c = b.costs.clone();
            c.sort_by(f32::total_cmp);
            let typical = Duration::from_secs_f32(c[c.len() / 2] * 2.0 / 1000.0);
            let pace = if self.battery.is_some_and(|b| !b.plugged && !b.charging) { BREEZE_BATTERY } else { BREEZE_FRAME };
            b.due = now + pace.max(typical);
            if b.costs.len() == 12 && b.slow_said != (typical > BREEZE_FRAME) {
                b.slow_said = typical > BREEZE_FRAME;
                eprintln!("phai-display: the login page's wallpaper takes {:.0} ms a frame here: {:.0} frames a second", c[6], 1.0 / pace.max(typical).as_secs_f32());
            }
            let whole = !b.drawn || b.card.is_some() || frost.is_some();
            let before = std::mem::replace(&mut self.look.wallpaper, wall.into());
            if let Some(f) = frost {
                self.look.frosted = f.into();
            }
            for (l, _) in &mut self.painters {
                (l.wallpaper, l.frosted) = (self.look.wallpaper.clone(), self.look.frosted.clone());
            }
            b.spare = std::sync::Arc::try_unwrap(before).unwrap_or_default();
            b.drawn = true;
            // drawn again from where the picture moves, and the glass that sees it
            let top = b.grove.top().saturating_sub(phai_display::bamboo::FROST_ROUND + 4);
            if whole || top == 0 {
                self.full = true;
            } else {
                let all = self.canvas.logical();
                let top = (top as f32 / self.canvas.scale) as i32;
                self.damage = self.damage.union(&Rect::new(all.x, top, all.w, all.h - top));
            }
        }

        fn tick(&mut self) {
            // a program installed: its tile is on the dock, and so it is after a restart
            if shell::kept_changed() {
                self.keep_dock();
                self.full = true;
            }
            // ปิดเครื่องตอนนี้ไหม: done by itself when its count runs out; drawn again as it moves
            if let Some(a) = &self.power_ask {
                let now = Instant::now();
                if a.due(now) {
                    self.power_answer(Answer::Go);
                } else if a.left(now) != self.power_ask_drawn {
                    self.power_ask_drawn = a.left(now);
                    self.full = true;
                }
            }
            self.power_closing();
            self.goodbye_tick();
            self.look_tick();
            self.power_tick();
            self.bell_tick();
            self.login_tick();
            self.breeze_tick();
            // the card down again after a minute with nothing typed (what was typed forgotten)
            if let Some(l) = self.login.as_mut() {
                // (not while a phone is taken out and codes are written on paper: that takes longer than a minute)
                let after = if l.phone.is_some() { CURTAIN_AFTER * 15 } else { CURTAIN_AFTER };
                if !l.curtain && !l.busy && self.last_input.elapsed() >= after {
                    l.curtain = true;
                    l.power_menu = None;
                    l.wifi = None;
                    // เปลี่ยนรหัสผ่าน left a minute: the lock screen itself (Escape no longer goes back
                    // to the desktop without the password)
                    if l.changing {
                        l.changing = false;
                        l.step = shell::Step::Password;
                        l.old.clear();
                        l.first.clear();
                        l.note.clear();
                    }
                    l.show = false;
                    l.password.clear();
                    // the password typed a minute ago lets nobody else go on from the code
                    l.code_left();
                    l.phone = None;
                    self.asked = None;
                    self.full = true;
                }
            }
            if self.large_at.is_some_and(|t| t.elapsed() >= Duration::from_secs(1)) {
                self.large_at = None;
                shell::rest(&mut self.painters);
            }
            if self.fade_in.is_some() {
                // every frame of the fade from the boot screen
                self.full = true;
            }
            if self.shot_due.is_some_and(|t| Instant::now() >= t) {
                self.shot_due = None;
                self.screenshot();
            }
            self.setup_progress();
            // the installer's liquid bar: following the steps smoothly, flowing
            if self.setup.page == 1 {
                let target = self.setup.share.unwrap_or(if self.setup.total > 0 { self.setup.done as f32 / self.setup.total as f32 } else { 0.0 });
                self.setup.fill += (target - self.setup.fill) * 0.06;
                self.setup.phase = self.started_at.elapsed().as_secs_f32();
                if let Some(i) = self.wins.iter().position(|w| (w.client, w.toplevel) == (ABOUT, SETUP_WIN)) {
                    if let Some((r, _)) = self.content(&self.wins[i]) {
                        self.damage = self.damage.union(&Rect::new(r.x, r.y + 90, r.w, 130));
                    }
                }
            }
            let when = shell::when(now_unix());
            if when.minute != self.minute {
                self.minute = when.minute;
                self.setup.now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
                // how long it has been up, the disk's space: as they are now
                if self.wins.iter().any(|w| (w.client, w.toplevel) == (ABOUT, MACHINE_WIN) && !w.minimized) {
                    self.machine = self.read_machine();
                }
                self.full = true;
            }
            // the login page's clock shows its seconds: drawn again each second (the wind, when
            // it blows, draws it anyway)
            if self.login.is_some() && when.second != self.clock_second {
                self.clock_second = when.second;
                self.full = true;
            }
            if self.toast.as_ref().is_some_and(|t| t.1.elapsed().as_millis() > 1600) {
                self.toast = None;
                self.full = true;
            }
        }

        fn render(&mut self) {
            // the screen off (power.rs): nothing drawn until it is on again (then all of it)
            if self.screen.is_dark() {
                self.film.off();
                self.full = true;
                return;
            }
            // windows that just opened: drawn once without showing, their picture taken, then
            // they come out of their dock tile (not while installing or on the login page)
            let fresh: Vec<usize> = (0..self.wins.len()).filter(|&i| self.wins[i].appearing && self.wins[i].placed && !self.wins[i].minimized && self.content(&self.wins[i]).is_some()).collect();
            if !fresh.is_empty() {
                let quiet = self.bare() || self.login.is_some();
                if !quiet {
                    self.full = true;
                    self.draw_without_pointer();
                }
                for i in fresh {
                    self.wins[i].appearing = false;
                    if quiet {
                        continue;
                    }
                    if let Some((r, _)) = self.content(&self.wins[i]) {
                        let o = shell::outline(r, self.framed(&self.wins[i]));
                        let (pic, pw, ph, _) = self.snap_round(o);
                        let shot = (pic, pw, ph);
                        if shot.1 > 0 && shot.2 > 0 {
                            self.wins[i].shot = Some(shot);
                            self.come_out(i);
                        }
                    }
                }
                self.full = true;
            }
            self.draw(true);
        }

        /// Draws what has changed, not shown and without the pointer, for a picture of a window that then moves: a second pointer
        /// went along with it (seen 2026-12-28).
        fn draw_without_pointer(&mut self) {
            let at = std::mem::replace(&mut self.ptr, (-4096.0, -4096.0));
            self.wide_draw(false);
            self.draw(false);
            self.ptr = at;
        }

        /// Draws what has changed; to the screen when `show`.
        fn draw(&mut self, show: bool) {
            let t = Instant::now();
            self.film_before(!show);
            let ghosting = !self.ghosts.is_empty();
            let (ckey, cur) = self.cursor_now();
            let crect = cur.as_ref().map(|c| shell::cursor_rect(c, self.ptr.0 as i32, self.ptr.1 as i32)).unwrap_or_else(|| shell::pointer_rect(self.ptr.0 as i32, self.ptr.1 as i32));
            // the other screen says so of the pointer on it
            if show && !self.beyond(self.ptr.0 as i32) {
                (self.drawn_cursor, self.drawn_cursor_rect) = (ckey, crect);
            }
            // a frame where only the fading windows changed: the screen kept from before, copied
            // back under them, and they drawn over it
            if ghosting && show && !self.full && self.damage.here.is_empty() && self.backdrop.is_some() {
                let clip = self.ghost_damage.here.intersect(&self.canvas.logical());
                self.ghost_damage.here = Rect::default();
                if clip.is_empty() {
                    return;
                }
                let w = self.canvas.w;
                let pc = self.canvas.phys(clip).intersect(&self.canvas.full());
                if let Some(b) = &self.backdrop {
                    for y in pc.y..pc.bottom() {
                        let a = y as usize * w + pc.x as usize;
                        self.canvas.px[a..a + pc.w as usize].copy_from_slice(&b[a..a + pc.w as usize]);
                    }
                }
                self.canvas.clip = clip;
                let ghosts: Vec<_> = self.ghosts.iter().map(Ghost::view).collect();
                shell::draw_ghosts(&mut self.canvas, &ghosts);
                shell::draw_cursor(&mut self.canvas, cur.as_ref(), self.ptr.0 as i32, self.ptr.1 as i32);
                self.share_overlay(cur.as_ref());
                self.door_overlay(cur.as_ref());
                self.record_overlay(cur.as_ref());
                self.show(clip, t);
                return;
            }
            let clip = if self.full { self.canvas.logical() } else { self.damage.here.union(&self.ghost_damage.here).intersect(&self.canvas.logical()) };
            // one program's picture changed, solid where it did, and nothing else did
            let split = self.span.map_or(i32::MAX, |s| s.x);
            let (inner, there): (Vec<_>, Vec<_>) = std::mem::take(&mut self.inner).into_iter().partition(|p| p.1.x < split);
            self.inner = there;
            let alone = inner.first().map(|f| f.0).filter(|w| {
                !std::mem::take(&mut self.mixed[0]) && !self.full && !ghosting && self.fade_in.is_none() && inner.iter().all(|p| p.0 == *w && p.2) && inner.iter().fold(Rect::default(), |a, p| a.union(&p.1)).intersect(&self.canvas.logical()) == clip
            });
            self.mixed[0] = false;
            if std::mem::take(&mut self.full) {
                self.wide_full();
            }
            self.damage.here = Rect::default();
            self.ghost_damage.here = Rect::default();
            if clip.is_empty() {
                return;
            }
            let (px, py) = (self.ptr.0 as i32, self.ptr.1 as i32);
            let shown = self.shown();
            let listed = self.listed();
            let hover = match self.hit(px, py) {
                Hit::Win(i, p @ (Part::Close | Part::Maximize | Part::Minimize)) => shown.iter().position(|&s| s == i).map(|k| (k, p)),
                _ => None,
            };
            let titles: Vec<String> = (0..self.wins.len()).map(|i| self.title_of(i)).collect();
            let owners: Vec<shell::Owner> = (0..self.wins.len()).map(|i| self.owner_of(i)).collect();
            let geos: Vec<Option<(Rect, Rect)>> = self.wins.iter().map(|w| self.content(w)).collect();
            let layers: Vec<Vec<(u32, i32, i32, usize, usize, bool)>> = self.wins.iter().map(|w| self.layers(w)).collect();
            let framed: Vec<bool> = self.wins.iter().map(|w| self.framed(w)).collect();
            let ctx_view: Option<(Vec<(String, &'static str, bool)>, (i32, i32))> = self.ctx.as_ref().map(|c| (c.rows.iter().map(|(t, i, on, _)| (t.clone(), *i, *on)).collect(), c.at));
            let quick_view = self.quick_open.then(|| self.quick_view());
            let snap_target = self.snap_hint.filter(|_| !self.snap_there).map(|z| shell::zone_outer(self.w(), self.h(), z));
            let ctx_here = !self.ctx.as_ref().is_some_and(|c| self.beyond(c.at.0));
            let full_screen = self.full_front();
            let switch_view: Option<(Vec<switcher::Card>, usize)> = self.switcher.as_ref().map(|(cards, chosen)| (cards.iter().map(|(p, t, i, _)| switcher::Card { picture: p.as_ref(), title: t.as_str(), icon: i }).collect(), *chosen));
            let update_card = self.update_card().cloned();
            let Desk { canvas, look, painters, clients, wins, focus, menu, toast, kb, machine, setup, settings, live, trying, sudo, server, ghosts, cp, .. } = self;
            let own = Own { setup: &*setup, machine: &*machine, control: &*cp, sudo: &*sudo, server: &*server };
            let views = win_views(0, &shown, &geos, &layers, &framed, &titles, *focus, wins, clients, own);
            let tasks: Vec<shell::Task> = listed.iter().map(|&i| shell::Task { title: titles[i].as_str(), active: *focus == Some((wins[i].client, wins[i].toplevel)), owner: owners[i].clone(), minimized: wins[i].minimized }).collect();
            // the menu bar names the program in front, Thai then English when Phai knows it
            // (ไฟล์ไผ่ · Phai Files, not "File System - Thunar")
            let app: String = focus
                .and_then(|f| wins.iter().position(|w| (w.client, w.toplevel) == f))
                .map(|i| match &owners[i] {
                    shell::Owner::App(j) => shell::apps()[*j].full(),
                    shell::Owner::Other(_) => titles[i].clone(),
                })
                .unwrap_or_default();
            let dock_held = match &self.dock_held {
                Some((_, Some(c), _, true)) => Some((c.clone(), self.ptr.0 as i32, self.ptr.1 as i32)),
                _ => None,
            };
            let scene = Scene {
                full_screen,
                cursor: cur.as_ref(),
                windows: views,
                tasks,
                dock_held,
                app: &app,
                live: *live && !*trying,
                icon_px: settings.icon_px,
                springs: Some(&self.springs),
                programs: menu.as_ref(),
                ctx: ctx_view.as_ref().filter(|_| ctx_here).map(|(r, at)| (&r[..], *at)),
                person: self.person.as_ref().map(|a| a.full_name.as_str()).unwrap_or(""),
                thai: kb.group == 1,
                caps: kb.caps,
                when: shell::when(now_unix()),
                pointer: (px, py),
                hover,
                toast: toast.as_ref().map(|t| t.0.as_str()),
                notice: if self.login.is_none() { self.notice.as_deref() } else { None },
                update: update_card.as_ref(),
                power_ask: self.power_ask.as_ref(),
                secure: self.secure.as_ref(),
                // fading windows are drawn after, over the screen kept without them
                ghosts: if ghosting { vec![] } else { ghosts.iter().map(Ghost::view).collect() },
                volume: self.volume,
                battery: self.battery,
                drives: self.drives.len(),
                bell: (self.bell.open && self.login.is_none()).then(|| (&self.bell, now_unix())),
                unread: self.bell.unread(),
                login: self.login.as_ref(),
                quick: quick_view.as_ref(),
                switcher: switch_view.as_ref().map(|(v, c)| (&v[..], *c)),
                snap_target,
                phai_menu: self.phai_menu.as_ref(),
            };
            let alone = alone.and_then(|a| shown.iter().position(|&i| (wins[i].client, wins[i].toplevel) == a)).filter(|&n| shell::inside(&scene, n, clip, canvas.logical(), canvas.scale));
            if let Some(n) = alone {
                canvas.clip = clip;
                shell::draw_inside(canvas, look, &scene, n);
                drop(scene);
                if let Some((words, near)) = self.tip.now().filter(|t| show && t.1.x < split) {
                    let screen = self.canvas.logical();
                    shell::draw_tip(&mut self.canvas, &mut self.look, words, near, screen);
                }
                self.share_overlay(cur.as_ref());
                self.door_overlay(cur.as_ref());
                self.record_overlay(cur.as_ref());
                if show {
                    self.show(clip, t);
                    self.last_draw_ms = t.elapsed().as_secs_f32() * 1000.0;
                    self.alone = (self.alone.0 + 1, self.alone.1 + f64::from(self.last_draw_ms));
                }
                return;
            }
            // glass over a window shows it: a change under it is a change of the glass, blurred wider
            let glass = shell::glass_over(&scene, canvas.logical(), canvas.scale);
            look.behind.wake(glass.is_empty(), Instant::now());
            let clip = look.behind.reach(&look.behind.wanted(glass), clip, canvas.logical(), canvas.scale);
            canvas.clip = clip;
            let began = Instant::now();
            // a large redraw is shared among up to four cores (PHAI_PAINTERS=1 draws on one)
            let lg = canvas.logical();
            let large = clip.w as i64 * clip.h as i64 * 3 >= lg.w as i64 * lg.h as i64;
            if large {
                if painters.is_empty() {
                    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
                    let n = std::env::var("PHAI_PAINTERS").ok().and_then(|v| v.parse().ok()).unwrap_or(cores.min(4)).max(1);
                    let t = Instant::now();
                    *painters = (1..n).map(|_| (look.worker(), Canvas::scaled(canvas.w, canvas.h, canvas.scale))).collect();
                    eprintln!("phai-display: {n} painters for large redraws ({} ms to make)", t.elapsed().as_millis());
                }
                shell::draw_bands(canvas, look, painters, &scene);
            } else {
                shell::draw(canvas, look, &scene);
            }
            drop(scene);
            if let Some((words, near)) = self.tip.now().filter(|t| show && t.1.x < split) {
                self.canvas.clip = clip;
                let screen = self.canvas.logical();
                shell::draw_tip(&mut self.canvas, &mut self.look, words, near, screen);
            }
            if large {
                self.large_at = Some(Instant::now());
            }
            if let Some((glass, all)) = self.look.behind.judge(began.elapsed(), Instant::now()) {
                eprintln!("phai-display: the glass over windows was too slow here ({glass:.0} of {all:.0} ms); the wallpaper alone behind it for a while");
                self.full = true;
            }
            if ghosting {
                // keep the screen without the fading windows, then draw them over it
                match &mut self.backdrop {
                    Some(b) => {
                        let w = self.canvas.w;
                        let pc = self.canvas.phys(clip).intersect(&self.canvas.full());
                        for y in pc.y..pc.bottom() {
                            let a = y as usize * w + pc.x as usize;
                            b[a..a + pc.w as usize].copy_from_slice(&self.canvas.px[a..a + pc.w as usize]);
                        }
                    }
                    None => {
                        self.backdrop = Some(self.canvas.px.clone());
                        self.record_kept(clip);
                    }
                }
                let ghosts: Vec<_> = self.ghosts.iter().map(Ghost::view).collect();
                shell::draw_ghosts(&mut self.canvas, &ghosts);
                shell::draw_cursor(&mut self.canvas, cur.as_ref(), px, py);
            }
            // a helper connected: the bar over everything, programs and the lock screen too
            self.share_overlay(cur.as_ref());
            self.door_overlay(cur.as_ref());
            self.record_overlay(cur.as_ref());
            if !show {
                return;
            }
            if let Some((from, at)) = &self.fade_in {
                let k = at.elapsed().as_secs_f32() / 0.4;
                if k >= 1.0 {
                    self.fade_in = None;
                } else if from.len() == self.canvas.px.len() {
                    let pc = self.canvas.phys(clip).intersect(&self.canvas.full());
                    let w = self.canvas.w;
                    for y in pc.y..pc.bottom() {
                        for i in y as usize * w + pc.x as usize..y as usize * w + pc.right() as usize {
                            self.canvas.px[i] = phai_display::canvas::mix(from[i], self.canvas.px[i], k);
                        }
                    }
                }
            }
            self.show(clip, t);
            self.last_draw_ms = t.elapsed().as_secs_f32() * 1000.0;
        }

        /// How long until the programs waiting for a frame callback are answered though nothing is
        /// drawn; None: none waits.
        fn frames_due_in(&self) -> Option<Duration> {
            let hidden = self.unseen(false);
            let waits = self.clients.iter().any(|(k, c)| c.wants_frame_except(&hidden.iter().filter(|h| h.0 == *k).map(|h| h.1).collect::<Vec<_>>()));
            let seen = shell::frames_due_in(waits, self.last_told.elapsed(), self.screen.mode.vrefresh, self.power.screen_off());
            // only minimized windows wait: once a second, as on a dark screen
            let unseen = shell::frames_due_in(self.clients.values().any(|c| c.wants_frame()), self.last_told_hidden.elapsed(), 0, true);
            match (seen, unseen) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            }
        }

        /// The surfaces of minimized windows: nobody sees what their programs draw.
        fn hidden(&self) -> Vec<(u64, u32)> {
            self.wins.iter().filter(|w| w.minimized).map(|w| (w.client, w.surface)).collect()
        }

        /// Every program waiting for its frame callback may draw its next frame.
        fn tell_frames(&mut self) {
            let mut hidden = self.unseen(false);
            if self.last_told_hidden.elapsed() >= Duration::from_secs(1) {
                hidden.clear();
                self.last_told_hidden = Instant::now();
            }
            for (k, c) in self.clients.iter_mut() {
                let of: Vec<u32> = hidden.iter().filter(|h| h.0 == *k).map(|h| h.1).collect();
                let _ = c.frame_done_except(&of);
            }
            self.last_told = Instant::now();
        }

        /// The canvas's `clip` to the screen; the frame counted. With two buffers: into the one not
        /// shown (once the last flip is done), with the last frame's change too, then flipped.
        fn show(&mut self, clip: Rect, t: Instant) {
            let (px, py) = (self.ptr.0 as i32, self.ptr.1 as i32);
            // the last flip done first: its buffer may not be written while the screen still reads it;
            // a driver that never says (a second and more): one buffer from now on
            if self.screen.flipping() && !self.screen.wait_flip(100) {
                eprintln!("phai-display: the screen did not say its flip was done; one buffer from now on");
                self.screen.flip_off();
                self.full = true;
            }
            let canvas = &self.canvas;
            // to the screen: the rows of the clip, in the screen's pixels
            let changed = canvas.phys(clip).intersect(&canvas.full());
            let (rx, ry, rw, rh) = self.screen.copy_region((changed.x, changed.y, changed.w, changed.h));
            let clip = Rect::new(rx, ry, rw, rh).intersect(&canvas.full());
            let (cw, pitch, night) = (canvas.w, self.screen.pitch, self.night);
            // dimmed while idle, before the screen goes off, where there is no backlight to lower
            let dim = self.power.dimmed() && self.backlight_dim.is_none();
            let fb = self.screen.draw_pixels();
            for y in clip.y..clip.bottom() {
                let src = &canvas.px[y as usize * cw + clip.x as usize..y as usize * cw + clip.right() as usize];
                let at = y as usize * pitch + clip.x as usize * 4;
                // แสงกลางคืน: warmer as it goes out, the canvas itself kept as drawn
                if night || dim {
                    for (d, s) in fb[at..at + src.len() * 4].chunks_exact_mut(4).zip(src) {
                        let p = if night { phai_display::quick::warm(*s) } else { *s };
                        d.copy_from_slice(&(if dim { phai_display::power::dim(p) } else { p }).to_le_bytes());
                    }
                } else {
                    for (d, s) in fb[at..at + src.len() * 4].chunks_exact_mut(4).zip(src) {
                        d.copy_from_slice(&s.to_le_bytes());
                    }
                }
            }
            self.share_damage(changed);
            self.record_shown(changed);
            self.second_changed(changed);
            if let Err(e) = self.screen.present((changed.x, changed.y, changed.w, changed.h)) {
                // the driver cannot flip: the picture is in the buffer shown, one buffer from now on
                eprintln!("phai-display: no flipping on this screen ({e}); one buffer");
                self.full = true;
            }
            self.film_after();
            self.second_tick();
            if !self.beyond(px) {
                self.drawn_ptr = (px, py);
            }
            for i in 0..self.wins.len() {
                let r = self.content(&self.wins[i]).map(|(r, _)| shell::outline(r, self.framed(&self.wins[i])).grow(32)).unwrap_or_default();
                self.wins[i].last = r;
            }
            self.laid = self.places();
            self.tell_frames();
            self.frames += 1;
            self.second.1 += 1;
            self.draw_ms += t.elapsed().as_secs_f64() * 1000.0;
            // the next frame counted from this one's start, so a frame's own work does not slow the rate
            self.pace.drew(t.saturating_duration_since(self.last_draw), self.screen.mode.vrefresh);
            self.last_draw = t;
        }
    }
}
