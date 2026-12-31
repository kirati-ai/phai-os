//! On Linux: the controller behind /dev/vhci (its own thread), and a scenario's steps run
//! against it, phai-bluetooth's control socket and the kernel's input devices.

use crate::controller::{Controller, Kind, Pairing, Remote};
use crate::evdev;
use crate::hci::{self, Bdaddr};
use crate::script::{DeviceAction, Step};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::io::AsRawFd;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

extern "C" {
    fn poll(fds: *mut PollFd, n: u64, timeout: i32) -> i32;
}

#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

pub const SIM: &str = "02:50:48:41:49:00";
pub const KEYBOARD: &str = "02:50:48:41:49:4B";
pub const MOUSE: &str = "02:50:48:41:49:4D";
pub const SPEAKER: &str = "02:50:48:41:49:53";
pub const SPEAKER_NAME: &str = "ลำโพงจำลอง Phai Sim Speaker";
pub const KEYBOARD_NAME: &str = "แป้นพิมพ์จำลอง Phai Sim Keyboard";
pub const MOUSE_NAME: &str = "Phai Sim Mouse";

/// The controller running: shared with the thread that speaks to /dev/vhci.
pub struct Sim {
    pub ctrl: Arc<Mutex<Controller>>,
    pub index: u16,
    start: Instant,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn wait_readable(fd: i32, ms: i32) -> bool {
    let mut p = PollFd { fd, events: 1, revents: 0 };
    // SAFETY: one valid pollfd.
    unsafe { poll(&mut p, 1, ms) > 0 && p.revents & 1 != 0 }
}

impl Sim {
    /// Opens /dev/vhci, makes a primary controller (the vendor packet 0xff 0x00), and answers
    /// the host from a thread of its own.
    pub fn start(verbose: bool) -> Result<Sim, String> {
        Sim::start_with(verbose, None)
    }

    /// As [`Sim::start`], with these remote devices (as they were) in place of new ones.
    pub fn start_with(verbose: bool, remotes: Option<Vec<Remote>>) -> Result<Sim, String> {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).open("/dev/vhci").map_err(|e| format!("/dev/vhci: {e} (modprobe hci_vhci; as root)"))?;
        f.write_all(&[hci::VENDOR, 0x00]).map_err(|e| format!("/dev/vhci: the vendor packet: {e}"))?;
        // the driver answers with its own vendor packet, the new device's index in its last two bytes
        if !wait_readable(f.as_raw_fd(), 3000) {
            return Err("/dev/vhci: no answer to the vendor packet".into());
        }
        let mut buf = vec![0u8; 4096];
        let n = f.read(&mut buf).map_err(|e| format!("/dev/vhci: {e}"))?;
        if n < 4 || buf[0] != hci::VENDOR {
            return Err(format!("/dev/vhci: an unexpected answer {:02x?}", &buf[..n]));
        }
        let index = u16::from_le_bytes([buf[n - 2], buf[n - 1]]);
        let seed = Instant::now().elapsed().as_nanos() as u64 ^ std::process::id() as u64 ^ 0x5048_4149;
        let mut c = Controller::new(Bdaddr::parse(SIM).unwrap(), seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        c.verbose = verbose;
        c.remotes = remotes.unwrap_or_else(|| vec![Remote::keyboard(Bdaddr::parse(KEYBOARD).unwrap(), KEYBOARD_NAME), Remote::mouse(Bdaddr::parse(MOUSE).unwrap(), MOUSE_NAME), Remote::speaker(Bdaddr::parse(SPEAKER).unwrap(), SPEAKER_NAME)]);
        let ctrl = Arc::new(Mutex::new(c));
        let stop = Arc::new(AtomicBool::new(false));
        let start = Instant::now();
        let (c2, s2) = (ctrl.clone(), stop.clone());
        let thread = std::thread::spawn(move || vhci_loop(f, c2, s2, start));
        println!("sim: controller hci{index} {SIM} on /dev/vhci");
        Ok(Sim { ctrl, index, start, stop, thread: Some(thread) })
    }

    /// A controller with no /dev/vhci and no thread, only to stand in while one is replaced.
    fn placeholder() -> Sim {
        Sim { ctrl: Arc::new(Mutex::new(Controller::new(Bdaddr::default(), 1))), index: u16::MAX, start: Instant::now(), stop: Arc::new(AtomicBool::new(true)), thread: None }
    }

    pub fn now(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

impl Drop for Sim {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn vhci_loop(mut f: File, ctrl: Arc<Mutex<Controller>>, stop: Arc<AtomicBool>, start: Instant) {
    let mut buf = vec![0u8; 70_000];
    let fd = f.as_raw_fd();
    while !stop.load(Ordering::SeqCst) {
        let readable = wait_readable(fd, 5);
        let now = start.elapsed().as_millis() as u64;
        let mut c = ctrl.lock().unwrap();
        if readable {
            match f.read(&mut buf) {
                Ok(0) => {}
                Ok(n) => c.feed(&buf[..n], now),
                Err(e) if e.kind() == io::ErrorKind::Interrupted || e.kind() == io::ErrorKind::WouldBlock => {}
                Err(e) => {
                    println!("sim: /dev/vhci read: {e}");
                    break;
                }
            }
        }
        c.tick(now);
        while let Some(p) = c.pop_due(now) {
            if let Err(e) = f.write_all(&p) {
                println!("sim: /dev/vhci write {:02x?}: {e}", &p[..p.len().min(8)]);
            }
        }
        for line in c.log.drain(..) {
            println!("sim: {line}");
        }
    }
}

/// A program started by `spawn`: its lines printed as they come.
struct Spawned {
    name: String,
    child: Child,
}

/// The control socket of phai-bluetooth's service: answers come back one request at a time,
/// event lines are kept to be waited for.
struct Ctl {
    stream: UnixStream,
    answers: mpsc::Receiver<String>,
    events: Arc<Mutex<Vec<String>>>,
    /// Event lines before this one were used already.
    used: Vec<bool>,
}

fn lines_of(name: String, r: impl Read + Send + 'static) {
    std::thread::spawn(move || {
        for line in BufReader::new(r).lines().map_while(Result::ok) {
            println!("[{name}] {line}");
        }
    });
}

pub struct Runner {
    sim: Sim,
    vars: HashMap<String, String>,
    spawned: Vec<Spawned>,
    ctl: Option<Ctl>,
    input: Option<evdev::linux::Reader>,
    /// Events read from the input device and not yet looked at.
    seen: Vec<evdev::InputEvent>,
}

impl Runner {
    pub fn new(sim: Sim) -> Runner {
        let mut vars = HashMap::new();
        vars.insert("KB".into(), KEYBOARD.into());
        vars.insert("MOUSE".into(), MOUSE.into());
        vars.insert("SPEAKER".into(), SPEAKER.into());
        vars.insert("SIM".into(), SIM.into());
        vars.insert("HCI".into(), format!("hci{}", sim.index));
        let bt = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("phai-bluetooth"))).filter(|p| p.exists()).map(|p| p.display().to_string()).unwrap_or_else(|| "phai-bluetooth".into());
        vars.insert("BT".into(), std::env::var("PHAI_BLUETOOTH").unwrap_or(bt));
        // a tone by the program of whoever has a PipeWire running
        let me = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_else(|_| "phai-bt-sim".into());
        vars.insert("TONE".into(), std::env::var("PHAI_TONE").unwrap_or(format!("{me} tone")));
        Runner { sim, vars, spawned: Vec::new(), ctl: None, input: None, seen: Vec::new() }
    }

    pub fn vars(&self) -> &HashMap<String, String> {
        &self.vars
    }

    pub fn step(&mut self, s: &Step) -> Result<(), String> {
        match s {
            Step::Verbose(on) => self.sim.ctrl.lock().unwrap().verbose = *on,
            Step::KeyboardPairing(passkey) => {
                let mut c = self.sim.ctrl.lock().unwrap();
                for r in c.remotes.iter_mut().filter(|r| r.kind == Kind::Keyboard) {
                    r.pairing = if *passkey { Pairing::Passkey } else { Pairing::JustWorks };
                }
            }
            Step::Spawn { name, argv } => {
                let mut child = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("{}: {e}", argv[0]))?;
                lines_of(name.clone(), child.stdout.take().unwrap());
                lines_of(name.clone(), child.stderr.take().unwrap());
                self.spawned.push(Spawned { name: name.clone(), child });
            }
            Step::Exec(argv) => {
                let out = Command::new(&argv[0]).args(&argv[1..]).stdin(Stdio::null()).output().map_err(|e| format!("{}: {e}", argv[0]))?;
                for l in String::from_utf8_lossy(&out.stdout).lines().chain(String::from_utf8_lossy(&out.stderr).lines()) {
                    println!("  {l}");
                }
                if !out.status.success() {
                    return Err(format!("{} ended with {}", argv[0], out.status));
                }
            }
            Step::Stop(name) => {
                let i = self.spawned.iter().position(|s| s.name == *name).ok_or(format!("{name}: not spawned"))?;
                let mut s = self.spawned.remove(i);
                let _ = s.child.kill();
                let _ = s.child.wait();
                println!("[{name}] stopped");
                self.ctl = None;
            }
            Step::Restart => {
                let verbose = self.sim.ctrl.lock().unwrap().verbose;
                let remotes = std::mem::take(&mut self.sim.ctrl.lock().unwrap().remotes);
                let old = self.sim.index;
                // the old controller goes first: closing /dev/vhci takes its adapter away
                let placeholder = Sim::placeholder();
                drop(std::mem::replace(&mut self.sim, placeholder));
                std::thread::sleep(Duration::from_millis(500));
                self.sim = Sim::start_with(verbose, Some(remotes))?;
                if self.sim.index != old {
                    self.vars.insert("HCI".into(), format!("hci{}", self.sim.index));
                    return Err(format!("the adapter came back as hci{}, not hci{old}: the scenario's $HCI no longer fits", self.sim.index));
                }
            }
            Step::CtlConnect { path, secs } => {
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                let stream = loop {
                    match UnixStream::connect(path) {
                        Ok(s) => break s,
                        Err(e) if Instant::now() >= until => return Err(format!("{path}: {e}")),
                        Err(_) => std::thread::sleep(Duration::from_millis(100)),
                    }
                };
                let (tx, rx) = mpsc::channel();
                let events = Arc::new(Mutex::new(Vec::new()));
                let ev2 = events.clone();
                let r = stream.try_clone().map_err(|e| e.to_string())?;
                std::thread::spawn(move || {
                    for line in BufReader::new(r).lines().map_while(Result::ok) {
                        if line.starts_with("event ") {
                            println!("  {line}");
                            let mut e = ev2.lock().unwrap();
                            if e.len() < 100_000 {
                                e.push(line);
                            }
                        } else if tx.send(line).is_err() {
                            break;
                        }
                    }
                });
                self.ctl = Some(Ctl { stream, answers: rx, events, used: Vec::new() });
            }
            Step::Ctl { request, may_fail } => {
                let (lines, ok) = self.request(request)?;
                if !ok && !*may_fail {
                    return Err(format!("\"{request}\": {}", lines.last().cloned().unwrap_or_default()));
                }
            }
            Step::CtlUntil { secs, text, request } => {
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                loop {
                    let (lines, _) = self.request(request)?;
                    if lines.iter().any(|l| l.contains(text.as_str())) {
                        break;
                    }
                    if Instant::now() >= until {
                        return Err(format!("\"{request}\" never answered \"{text}\" in {secs} s"));
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
            }
            Step::WaitEvent { text, secs } => {
                let ctl = self.ctl.as_mut().ok_or("wait-event before ctl-connect")?;
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                loop {
                    {
                        let e = ctl.events.lock().unwrap();
                        ctl.used.resize(e.len(), false);
                        if let Some(i) = (0..e.len()).find(|&i| !ctl.used[i] && e[i].contains(text.as_str())) {
                            ctl.used[i] = true;
                            break;
                        }
                    }
                    if Instant::now() >= until {
                        return Err(format!("no event \"{text}\" in {secs} s"));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Step::Input { mouse, secs } => {
                let (addr, name) = if *mouse { (MOUSE, MOUSE_NAME) } else { (KEYBOARD, KEYBOARD_NAME) };
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                let dev = loop {
                    let text = std::fs::read_to_string("/proc/bus/input/devices").unwrap_or_default();
                    let devs = evdev::parse_devices(&text);
                    if let Some(d) = evdev::find(&devs, addr, name) {
                        break d.clone();
                    }
                    if Instant::now() >= until {
                        return Err(format!("no input device for {addr} in {secs} s"));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                };
                let path = format!("/dev/input/{}", dev.event.clone().unwrap_or_default());
                let r = evdev::linux::Reader::open(&path).map_err(|e| format!("{path}: {e}"))?;
                println!("  input device {path}: \"{}\" uniq={} phys={} grab={}", dev.name, dev.uniq, dev.phys, match &r.grabbed {
                    Ok(()) => "ok".to_string(),
                    Err(e) => format!("failed ({e}): another program has it"),
                });
                self.input = Some(r);
                self.seen.clear();
            }
            Step::Type(text) => {
                let now = self.sim.now();
                let n = self.sim.ctrl.lock().unwrap().type_text(text, now)?;
                println!("  the keyboard sent {n} reports");
            }
            Step::ExpectKeys { text, secs } => {
                let want = crate::hid::expected_keys(text).ok_or("a character with no key")?;
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                loop {
                    self.read_input()?;
                    let downs: Vec<u16> = self.seen.iter().filter(|e| e.kind == evdev::EV_KEY && e.value == 1 && e.code != crate::hid::KEY_LEFTSHIFT).map(|e| e.code).collect();
                    let ups = self.seen.iter().filter(|e| e.kind == evdev::EV_KEY && e.value == 0).count();
                    if downs.len() >= want.len() && ups >= want.len() {
                        println!("  key codes down: {downs:?} (want {want:?}), {ups} released");
                        if downs[..want.len()] != want[..] {
                            return Err(format!("keys {downs:?}, not {want:?}"));
                        }
                        self.seen.clear();
                        break;
                    }
                    if Instant::now() >= until {
                        return Err(format!("only keys {downs:?} ({ups} released) in {secs} s, want {want:?}"));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            Step::Move { dx, dy } => {
                let now = self.sim.now();
                self.sim.ctrl.lock().unwrap().mouse(0, *dx, *dy, now)?;
            }
            Step::Click => {
                let now = self.sim.now();
                self.sim.ctrl.lock().unwrap().mouse(1, 0, 0, now)?;
                std::thread::sleep(Duration::from_millis(30));
                let now = self.sim.now();
                self.sim.ctrl.lock().unwrap().mouse(0, 0, 0, now)?;
            }
            Step::ExpectMotion { secs } => {
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                loop {
                    self.read_input()?;
                    let rel = self.seen.iter().any(|e| e.kind == evdev::EV_REL);
                    let keys: Vec<(u16, i32)> = self.seen.iter().filter(|e| e.kind == evdev::EV_KEY).map(|e| (e.code, e.value)).collect();
                    if rel {
                        // the rest of a click follows its motion closely
                        std::thread::sleep(Duration::from_millis(200));
                        self.read_input()?;
                        let rel: Vec<(u16, i32)> = self.seen.iter().filter(|e| e.kind == evdev::EV_REL).map(|e| (e.code, e.value)).collect();
                        let keys: Vec<(u16, i32)> = self.seen.iter().filter(|e| e.kind == evdev::EV_KEY).map(|e| (e.code, e.value)).collect();
                        println!("  relative motion (code, value): {rel:?}; buttons (code, value): {keys:?}");
                        self.seen.clear();
                        break;
                    }
                    if Instant::now() >= until {
                        return Err(format!("no motion in {secs} s (buttons {keys:?})"));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
            Step::Device { which: kind, what } => {
                let kind = *kind;
                let now = self.sim.now();
                let mut c = self.sim.ctrl.lock().unwrap();
                match what {
                    DeviceAction::Off => c.power_off(kind, now),
                    DeviceAction::On => c.power_on(kind),
                    DeviceAction::Forget => c.forget(kind),
                    DeviceAction::Call => c.call(kind, now)?,
                }
            }
            Step::ExpectTone { hz, secs } => {
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                self.sim.ctrl.lock().unwrap().speaker.clear();
                loop {
                    let heard = self.sim.ctrl.lock().unwrap().speaker.heard();
                    let good = heard.as_ref().is_some_and(|h| h.seconds >= 1.0 && h.gaps == 0 && h.hz.iter().all(|x| (x - hz).abs() < hz * 0.01));
                    if good || Instant::now() >= until {
                        println!("  the speaker heard {heard:?}");
                        if !good {
                            return Err(format!("no clean second of {hz} Hz in {secs} s"));
                        }
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Step::ExpectRest { secs } => {
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                while self.sim.ctrl.lock().unwrap().speaker.streaming() {
                    if Instant::now() >= until {
                        return Err(format!("the speaker is still started after {secs} s"));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Step::WaitReady { which, secs } => {
                let until = Instant::now() + Duration::from_secs_f64(*secs);
                loop {
                    let ready = {
                        let c = self.sim.ctrl.lock().unwrap();
                        match which {
                            Kind::Mouse => c.mouse_ready(),
                            Kind::Keyboard => c.keyboard_ready(),
                            Kind::Speaker => c.speaker_ready(),
                        }
                    };
                    if ready {
                        break;
                    }
                    if Instant::now() >= until {
                        return Err(format!("not ready in {secs} s"));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Step::Sleep(s) => std::thread::sleep(Duration::from_secs_f64(*s)),
            Step::Echo(t) => println!("  {t}"),
        }
        Ok(())
    }

    /// One request on the control socket: its answer's lines, and whether it ended "ok".
    fn request(&mut self, request: &str) -> Result<(Vec<String>, bool), String> {
        let ctl = self.ctl.as_mut().ok_or("ctl before ctl-connect")?;
        println!("  > {request}");
        ctl.stream.write_all(format!("{request}\n").as_bytes()).map_err(|e| e.to_string())?;
        let until = Instant::now() + Duration::from_secs(15);
        let mut lines = Vec::new();
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let line = ctl.answers.recv_timeout(left).map_err(|_| format!("no answer to \"{request}\""))?;
            println!("  < {line}");
            let end = line == "ok" || line.starts_with("error");
            let ok = line == "ok";
            lines.push(line);
            if end {
                return Ok((lines, ok));
            }
        }
    }

    fn read_input(&mut self) -> Result<(), String> {
        let r = self.input.as_mut().ok_or("no input device opened (input keyboard|mouse first)")?;
        let ev = r.read();
        for e in &ev {
            if e.kind != evdev::EV_SYN {
                println!("  input event type {} code {} value {}", e.kind, e.code, e.value);
            }
        }
        self.seen.extend(ev);
        if self.seen.len() > 100_000 {
            self.seen.drain(..50_000);
        }
        Ok(())
    }

    /// The programs it started are stopped, the control socket closed.
    pub fn finish(&mut self) {
        self.ctl = None;
        for s in self.spawned.iter_mut() {
            let _ = s.child.kill();
            let _ = s.child.wait();
            println!("[{}] stopped", s.name);
        }
        self.spawned.clear();
        let c = self.sim.ctrl.lock().unwrap();
        if !c.unknown.is_empty() {
            let list: Vec<String> = c.unknown.iter().map(|o| format!("0x{o:04x}")).collect();
            println!("sim: commands answered Unknown HCI Command: {}", list.join(" "));
        }
    }
}
