//! A web page in a Phai program, drawn by Phai's own web engine (plan ว2, docs/plan-big-requests.md;
//! phai-browser's request: "หน้าเว็บตอนรันวาดด้วยเครื่องยนต์ของไผ่ ไม่ใช่ Edge").
//!
//! The engine is **Phai Web Runtime** (`phai-web-runtime`, Servo with Phai's patches, made in
//! phai-browser): one program installed once on the computer for every Phai program, as Edge's
//! WebView2 Runtime is. A program starts it ([`WebView::start`]) and talks to it through its
//! standard input and output: it sends [`Command`]s (open a page, the size, the mouse and keys) and
//! hears [`Event`]s (a new picture of the page, its address and title, a message the page posted).
//! So a program never links the engine: it builds in seconds, stays small, keeps running when a
//! page fails, and the same works on Windows and on Phai Desktop. The wire is in [`wire`] and in
//! docs/webview.md.
//!
//! [`runtime`] finds the runtime: `PHAI_WEB_RUNTIME`, beside the program, or where its installer
//! puts it (`%ProgramFiles%\Phai\WebRuntime`, `%LOCALAPPDATA%\Phai\WebRuntime`, `/usr/lib/phai/web-runtime`).

use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub mod wire;

/// The runtime's program name.
pub const RUNTIME_EXE: &str = if cfg!(windows) { "phai-web-runtime.exe" } else { "phai-web-runtime" };

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

/// The mouse over the page, in the page's pixels (the picture's).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mouse {
    Move { x: i32, y: i32 },
    Down { x: i32, y: i32, button: Button },
    Up { x: i32, y: i32, button: Button },
    Leave,
}

/// A key: its name as the DOM's `KeyboardEvent.key` has it (`Enter`, `ArrowLeft`, `a`, `ก`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Key {
    pub down: bool,
    pub key: String,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

/// What a program tells the engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Opens a page (an address, `file:///...`, or `about:blank`).
    Open(String),
    /// The page's size in pixels, and how many pixels a CSS pixel is (1.5 at 150 %).
    Resize { width: u32, height: u32, scale: f32 },
    Mouse(Mouse),
    /// The wheel at (x, y): lines across and down (down positive).
    Wheel { x: i32, y: i32, dx: f32, dy: f32 },
    Key(Key),
    /// Words typed (a Thai letter, what an input method made): inserted as typed.
    Text(String),
    Back,
    Forward,
    Reload,
    Stop,
    /// Runs a script in the page; its result comes back as [`Event::EvalDone`] with this id.
    Eval { id: u32, script: String },
    /// A message to the page: `window.chrome.webview`'s `message` event (WebView2's way, so pages
    /// made for it work).
    Post(String),
    Focus(bool),
    /// The answer to [`Event::Dialog`] `id`: OK or not, and a prompt's words.
    Answer { id: u32, ok: bool, text: String },
    /// Pages of this host are opened even when their certificate is not trusted (a server in the
    /// office with its own certificate).
    TrustHost(String),
    /// The engine closes.
    Quit,
}

/// What kind of question a page asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Alert = 0,
    Confirm = 1,
    Prompt = 2,
}

/// What the engine tells a program.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The engine is up: its name and version.
    Ready { engine: String },
    /// A new picture of the page: B G R A, rows top to bottom.
    Frame { width: u32, height: u32, bgra: Vec<u8> },
    Url(String),
    Title(String),
    Loading(bool),
    /// The pointer's shape the page wants, as CSS's `cursor` (`pointer` over a link).
    Cursor(String),
    /// The page posted the program a message (`window.chrome.webview.postMessage("...")`).
    Message(String),
    EvalDone { id: u32, result: String },
    /// The page asks for a new window (a link with target=_blank, window.open).
    NewWindow(String),
    /// `alert`, `confirm` or `prompt`: the program shows it and sends [`Command::Answer`].
    Dialog { id: u32, kind: DialogKind, text: String, value: String },
    /// What the page says of where the pointer is (a link's address).
    Status(String),
    /// What the page wrote to its console.
    Log(String),
    /// A page could not be opened: why.
    Failed(String),
    /// The engine has ended.
    Gone,
}

/// What Phai's web engine tells every site it is, the same for Phai Browser and for every page a
/// Phai program shows through Phai Web Runtime (the owner, 2026-12-18: an honest user agent, kept in
/// Studio so no program writes its own). `product` is the program's own name without spaces
/// (`PhaiBrowser`, `PhaiWebRuntime`), `version` its version. Gecko's tokens (`rv:`,
/// `Gecko/20100101`) stay so sites written for Gecko engines keep working; never another browser's
/// name. The rest of what sites see is in docs/webview.md, "สิ่งที่เว็บเห็น".
pub fn user_agent(product: &str, version: &str) -> String {
    let platform = if cfg!(windows) {
        if cfg!(target_arch = "aarch64") { "Windows NT 10.0; ARM64" } else { "Windows NT 10.0; Win64; x64" }
    } else if cfg!(target_os = "macos") {
        "Macintosh; Intel Mac OS X 10.15"
    } else if cfg!(target_arch = "aarch64") {
        "X11; Linux aarch64"
    } else {
        "X11; Linux x86_64"
    };
    // only what a header may carry: a name or version with anything else is cut to its safe part
    let clean = |s: &str| -> String { s.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_')).take(64).collect() };
    format!("Mozilla/5.0 ({platform}; rv:153.0) Gecko/20100101 {}/{}", clean(product), clean(version))
}

/// A picture's B G R A as R G B A: for a Phai form's panel on Phai OS (phai-surface's
/// `Live::set_image(id, w, h, rgba)`), where a program on phai-app shows the page.
pub fn rgba(bgra: &[u8]) -> Vec<u8> {
    let mut v = bgra.to_vec();
    for px in v.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    v
}

/// Where Phai Web Runtime is on this computer, if it is: `PHAI_WEB_RUNTIME` (the program's path),
/// then beside the running program (`phai-web-runtime.exe` or in `phai-web-runtime/`), then where
/// its installer puts it.
pub fn runtime() -> Option<PathBuf> {
    let env = std::env::var_os("PHAI_WEB_RUNTIME").map(PathBuf::from);
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf));
    let mut look: Vec<PathBuf> = Vec::new();
    look.extend(env);
    if let Some(d) = beside {
        look.push(d.join(RUNTIME_EXE));
        look.push(d.join("phai-web-runtime").join(RUNTIME_EXE));
    }
    look.extend(install_folders().into_iter().map(|d| d.join(RUNTIME_EXE)));
    look.into_iter().find(|p| p.is_file())
}

/// The folders the runtime's installer uses, for everyone first.
pub fn install_folders() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "LOCALAPPDATA"] {
            if let Some(d) = std::env::var_os(var) {
                v.push(PathBuf::from(d).join("Phai").join("WebRuntime"));
            }
        }
    } else {
        v.push(PathBuf::from("/usr/lib/phai/web-runtime"));
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join(".local/lib/phai/web-runtime"));
        }
    }
    v
}

/// A page in the engine: commands go out, events come in on a thread of their own, which calls
/// `wake` after each so the program's window loop looks ([`WebView::events`]).
pub struct WebView {
    to: Box<dyn Write + Send>,
    from: Receiver<Event>,
    child: Option<Child>,
    next_id: u32,
    gone: bool,
}

impl WebView {
    /// Starts the runtime at `exe` (from [`runtime`]): no console window, its errors to nowhere.
    pub fn start(exe: &Path, wake: impl Fn() + Send + 'static) -> io::Result<WebView> {
        WebView::start_with(exe, &[], wake)
    }

    /// The same with the runtime's arguments: `--profile NAME` keeps this program's cookies and
    /// site storage apart from other programs' (the program's name; none: kept nowhere),
    /// `--app` for a web app's own window (phai-webapp).
    pub fn start_with(exe: &Path, args: &[&str], wake: impl Fn() + Send + 'static) -> io::Result<WebView> {
        let mut cmd = std::process::Command::new(exe);
        cmd.args(args);
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn()?;
        let to = child.stdin.take().ok_or_else(|| io::Error::other("no stdin"))?;
        let from = child.stdout.take().ok_or_else(|| io::Error::other("no stdout"))?;
        let mut v = WebView::over(from, to, wake);
        v.child = Some(child);
        Ok(v)
    }

    /// A page over any stream pair (a test's engine, another transport).
    pub fn over(from: impl Read + Send + 'static, to: impl Write + Send + 'static, wake: impl Fn() + Send + 'static) -> WebView {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("phai-webview".into())
            .spawn(move || {
                let mut r = BufReader::with_capacity(1 << 20, from);
                loop {
                    let e = match Event::read(&mut r) {
                        Ok(Some(e)) => e,
                        Ok(None) | Err(_) => Event::Gone,
                    };
                    let end = e == Event::Gone;
                    if tx.send(e).is_err() {
                        return;
                    }
                    wake();
                    if end {
                        return;
                    }
                }
            })
            .expect("a thread for the page's events");
        WebView { to: Box::new(BufWriter::new(to)), from: rx, child: None, next_id: 1, gone: false }
    }

    /// Sends a command. Once the engine is gone this does nothing.
    pub fn send(&mut self, c: &Command) {
        if self.gone {
            return;
        }
        if c.write(&mut self.to).is_err() {
            self.gone = true;
        }
    }

    /// Runs `script` in the page; its result comes as [`Event::EvalDone`] with the id returned.
    pub fn eval(&mut self, script: &str) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.send(&Command::Eval { id, script: script.into() });
        id
    }

    /// The events come so far, oldest first; of several pictures only the newest is kept.
    pub fn events(&mut self) -> Vec<Event> {
        let mut out: Vec<Event> = Vec::new();
        loop {
            match self.from.try_recv() {
                Ok(e) => {
                    if e == Event::Gone {
                        self.gone = true;
                    }
                    if matches!(e, Event::Frame { .. }) {
                        out.retain(|o| !matches!(o, Event::Frame { .. }));
                    }
                    out.push(e);
                }
                Err(TryRecvError::Empty) => return out,
                Err(TryRecvError::Disconnected) => {
                    if !self.gone {
                        self.gone = true;
                        out.push(Event::Gone);
                    }
                    return out;
                }
            }
        }
    }

    /// Waits up to `timeout` for the next event (tests and tools; a window uses `events`).
    pub fn wait(&mut self, timeout: std::time::Duration) -> Option<Event> {
        let e = self.from.recv_timeout(timeout).ok()?;
        if e == Event::Gone {
            self.gone = true;
        }
        Some(e)
    }

    /// Whether the engine has ended.
    pub fn gone(&self) -> bool {
        self.gone
    }
}

impl Drop for WebView {
    fn drop(&mut self) {
        self.send(&Command::Quit);
        if let Some(mut c) = self.child.take() {
            // a moment to close itself, then it is ended
            for _ in 0..20 {
                if matches!(c.try_wait(), Ok(Some(_))) {
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

/// An engine's side: reads commands from its standard input on a thread and hands them over; writes
/// events to its standard output. For phai-web-runtime and for a test's engine.
pub struct Host {
    out: BufWriter<Box<dyn Write + Send>>,
    pub commands: Receiver<Command>,
}

impl Host {
    /// Over this process's standard input and output.
    pub fn stdio(wake: impl Fn() + Send + 'static) -> Host {
        Host::over(io::stdin(), io::stdout(), wake)
    }

    /// Over any stream pair; `wake` is called after each command comes (the engine's loop looks).
    pub fn over(from: impl Read + Send + 'static, to: impl Write + Send + 'static, wake: impl Fn() + Send + 'static) -> Host {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("phai-webview-host".into())
            .spawn(move || {
                let mut r = BufReader::new(from);
                loop {
                    let c = match Command::read(&mut r) {
                        Ok(Some(c)) => c,
                        // the program has gone: the engine closes
                        Ok(None) | Err(_) => Command::Quit,
                    };
                    let end = c == Command::Quit;
                    if tx.send(c).is_err() {
                        return;
                    }
                    wake();
                    if end {
                        return;
                    }
                }
            })
            .expect("a thread for the commands");
        Host { out: BufWriter::with_capacity(1 << 20, Box::new(to)), commands: rx }
    }

    /// Sends an event; false when the program is gone.
    pub fn send(&mut self, e: &Event) -> bool {
        e.write(&mut self.out).is_ok()
    }
}

#[cfg(test)]
mod tests;
