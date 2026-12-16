//! `phai-win`: Windows programs on Phai Desktop (blueprint 2.9, ว1).
//!
//!   phai-win open FILE.exe     the Thai window: ติดตั้ง / เปิดเลย / ยกเลิก (a double-click comes here)
//!   phai-win setup FILE.exe    install it in a box of its own and put it in the menu
//!   phai-win run ID            start an installed program (the menu runs this)
//!   phai-win list              the installed programs
//!   phai-win remove ID         take a program away: its whole box
//!   phai-win info FILE.exe     what the file says about itself
//!   phai-win cannot FILE.exe   the Thai window that says it cannot be opened here yet (`phai exe`
//!                              comes here when neither สะพานไผ่ nor Wine can open it: Phai Server)
//!   phai-win --picture OUT.png FILE.exe   the window drawn to a PNG (on Windows too)

mod install;
mod install_ui;
#[cfg(unix)]
mod landlock;
#[cfg(unix)]
mod ns;

use install::{Choice, Install};
use std::process::ExitCode;
use std::sync::OnceLock;

static FILE: OnceLock<String> = OnceLock::new();

fn display_name(file: &str, info: Option<&phai_win::pe::Info>) -> String {
    phai_win::display_name(file, info)
}

fn icon_of(info: Option<&phai_win::pe::Info>) -> Option<(usize, usize, Vec<u8>)> {
    let i = info?;
    if let Some(png) = &i.icon_png {
        let img = phai_image::decode(png).ok()?;
        return Some((img.width, img.height, img.rgba));
    }
    i.icon_rgba.clone()
}

fn window_for(file: &str) -> Result<Install, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    let info = phai_win::pe::read(&bytes);
    let name = display_name(file, info.as_ref());
    let mut detail: Vec<String> = Vec::new();
    if let Some(i) = &info {
        if let Some(c) = &i.company {
            detail.push(c.clone());
        }
        if let Some(v) = &i.version {
            detail.push(format!("รุ่น {v}"));
        }
    }
    let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let size = bytes.len() as f64 / 1_048_576.0;
    let file_line = format!("{base} · {size:.1} MB{}", if info.as_ref().is_some_and(|i| i.is_64) { " · 64 บิต" } else { "" });
    Ok(Install::new(&name, &detail.join(" · "), &file_line, phai_win::is_installer(base, info.as_ref()), icon_of(info.as_ref())))
}

/// The choice, carried out. ติดตั้ง starts the setup and gives back the file it writes when the
/// box is ready (the window waits for it); the others end the window's process.
pub fn act(ch: Choice) -> Option<String> {
    let file = FILE.get().cloned().unwrap_or_default();
    match ch {
        Choice::Install => {
            let tell = sys::tell_path();
            let _ = std::fs::remove_file(&tell);
            sys::detach(&["setup", &file, "--tell", &tell]);
            return Some(tell);
        }
        Choice::OpenNow => sys::detach_cmd("phai", &["exe", &file]),
        Choice::Cancel => {}
    }
    std::process::exit(0);
}

/// Wine is on this machine (Phai Desktop; Phai Server has none).
fn wine_here() -> bool {
    std::env::var("PATH").unwrap_or_default().split(':').chain(["/usr/bin", "/usr/local/bin"]).any(|d| !d.is_empty() && std::path::Path::new(d).join("wine").is_file())
}

fn main() -> ExitCode {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r: Result<(), String> = match (a.first().map(String::as_str), a.get(1)) {
        (Some("--picture"), Some(out)) => {
            let file = a.get(2).cloned().unwrap_or_default();
            window_for(&file).and_then(|mut w| {
                let c = phai_ui::drawn::picture(&mut w, None);
                phai_ui::drawn::save_png(&c, std::path::Path::new(out)).map_err(|e| e.to_string())
            })
        }
        (Some("info"), Some(file)) => std::fs::read(file).map_err(|e| e.to_string()).map(|b| match phai_win::pe::read(&b) {
            Some(i) => println!(
                "name: {}\nproduct: {}\ndescription: {}\ncompany: {}\nversion: {}\n64-bit: {}\nicon: {}\ninstaller: {}",
                display_name(file, Some(&i)),
                i.product.clone().unwrap_or_default(),
                i.description.clone().unwrap_or_default(),
                i.company.clone().unwrap_or_default(),
                i.version.clone().unwrap_or_default(),
                i.is_64,
                i.icon_rgba.as_ref().map(|(w, h, _)| format!("{w}x{h}")).or(i.icon_png.as_ref().map(|_| "PNG".into())).unwrap_or_else(|| "none".into()),
                phai_win::is_installer(file, Some(&i))
            ),
            None => println!("not a Windows program"),
        }),
        (Some("open"), Some(file)) => {
            let _ = FILE.set(file.clone());
            window_for(file).and_then(|mut w| {
                // a box is Wine's (its own C: and registry): where there is no Wine, เปิดเลย alone,
                // and where nothing opens Windows programs (neither Wine nor สะพานไผ่, both off the CDs
                // since 2026-12-14) the window says so, with no button that would do nothing
                if !wine_here() {
                    if on_path("saphan") {
                        w.no_install();
                    } else {
                        w.cannot(0);
                    }
                }
                sys::show(&mut w)
            })
        }
        (Some("cannot"), Some(file)) => window_for(file).and_then(|mut w| {
            let missing = std::process::Command::new("saphan").args(["can", file]).output().map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| l.starts_with("missing ")).count()).unwrap_or(0);
            w.cannot(missing);
            sys::show(&mut w)
        }),
        (Some("setup"), Some(file)) => {
            let tell = a.get(2).filter(|f| *f == "--tell").and(a.get(3)).cloned();
            let r = sys::setup(file, &display_name(file, std::fs::read(file).ok().and_then(|b| phai_win::pe::read(&b)).as_ref()), tell.as_deref());
            // a failure lets the waiting window go too, and is written down: the setup runs with no
            // terminal (~/.local/share/phai-win/setup.log)
            if let Err(e) = &r {
                if let Some(t) = &tell {
                    let _ = std::fs::write(t, "");
                }
                sys::log(&format!("setup {file}: {e}"));
            }
            r
        }
        (Some("run"), Some(id)) => sys::run(id),
        // a command inside a box's wall (to see what a program in that box can reach)
        (Some("inside"), Some(id)) => sys::inside(id, &a[2..]),
        (Some("remove"), Some(id)) => sys::remove(id),
        (Some("list"), _) => sys::list(),
        _ => Err("usage: phai-win open|setup|info|cannot FILE.exe | run|remove ID | list | --picture OUT.png FILE.exe".into()),
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("phai-win: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(unix))]
mod sys {
    fn no() -> Result<(), String> {
        Err("runs on Phai Desktop; here: info and --picture".into())
    }
    pub fn show(w: &mut crate::Install) -> Result<(), String> {
        phai_ui::drawn::run("แอป Windows", "phai-win", w).map_err(|e| e.to_string())
    }
    pub fn detach(_: &[&str]) {}
    pub fn detach_cmd(_: &str, _: &[&str]) {}
    pub fn log(_: &str) {}
    pub fn tell_path() -> String {
        std::env::temp_dir().join("phai-win-ready").to_string_lossy().into_owned()
    }
    pub fn setup(_: &str, _: &str, _: Option<&str>) -> Result<(), String> {
        no()
    }
    pub fn run(_: &str) -> Result<(), String> {
        no()
    }
    pub fn remove(_: &str) -> Result<(), String> {
        no()
    }
    pub fn inside(_: &str, _: &[String]) -> Result<(), String> {
        no()
    }
    pub fn list() -> Result<(), String> {
        no()
    }
}

#[cfg(unix)]
mod sys {
    use phai_win::{box_id, for_the_menu, is_installer, read_shortcut, App, APPS, BOXES};
    use std::os::unix::process::CommandExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    extern "C" {
        fn setsid() -> i32;
    }

    /// Wine as Phai Desktop runs it: no download prompts, no debug noise (crates/phai/src/exe.rs).
    const WINE_ENV: [(&str, &str); 2] = [("WINEDLLOVERRIDES", "mscoree,mshtml="), ("WINEDEBUG", "-all")];

    fn home() -> PathBuf {
        std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| "/root".into())
    }

    pub fn show(w: &mut crate::Install) -> Result<(), String> {
        phai_ui::drawn::run("แอป Windows", "phai-win", w).map_err(|e| e.to_string())
    }

    pub fn detach_cmd(prog: &str, args: &[&str]) {
        let mut c = Command::new(prog);
        c.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // SAFETY: setsid(2) only, between fork and exec: the work outlives the window.
        unsafe {
            c.pre_exec(|| {
                setsid();
                Ok(())
            });
        }
        let _ = c.spawn();
    }

    /// A line in ~/.local/share/phai-win/setup.log.
    pub fn log(line: &str) {
        use std::io::Write;
        let path = home().join(".local/share/phai-win/setup.log");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{line}");
        }
    }

    /// Where the setup says the box is ready (the person's runtime folder, theirs alone).
    pub fn tell_path() -> String {
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".into());
        format!("{dir}/phai-win-ready-{}", std::process::id())
    }

    pub fn detach(args: &[&str]) {
        let me = std::env::current_exe().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| "phai-win".into());
        detach_cmd(&me, args);
    }

    /// One box: its folder, and the wall every program in it runs behind.
    ///
    /// Everything Wine writes for the box stays in it: the prefix (`wine/`: its C: and registry),
    /// and, through XDG_DATA_HOME, the menu entries, icons and file types Wine makes when an
    /// installer makes shortcuts (`data/`); while an installer runs, XDG_CONFIG_HOME too (Wine's
    /// `.menu` files, `config/`). Taking the folder away takes the program away, all of it.
    struct Boxed {
        dir: PathBuf,
        wall: Option<crate::landlock::Wall>,
        /// The box's own /tmp (crate::ns), entered before the wall goes up.
        tmp: Option<std::sync::Arc<crate::ns::OwnTmp>>,
    }

    impl Boxed {
        fn open(dir: PathBuf) -> Boxed {
            let home = home();
            let h = home.to_string_lossy().into_owned();
            let mut dirs = phai_win::wall::user_dirs(&h, &std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default());
            if dirs.is_empty() {
                dirs = phai_win::wall::DEFAULT_USER_DIRS.iter().map(|d| format!("{h}/{d}")).collect();
            }
            // the box's own /tmp first: the wall has a rule on it, so it must be there
            let tmp = crate::ns::OwnTmp::new(&dir).map(std::sync::Arc::new);
            let runtime = std::env::var("XDG_RUNTIME_DIR").ok();
            let rules = phai_win::wall::rules(&h, &dir.to_string_lossy(), &dirs, runtime.as_deref());
            let wall = match crate::landlock::Wall::new(&rules) {
                Ok(w) => Some(w),
                Err(e) => {
                    // the program still runs (in its own prefix), without the kernel's wall
                    log(&format!("no wall for {}: {e}", dir.display()));
                    None
                }
            };
            Boxed { dir, wall, tmp }
        }

        fn prefix(&self) -> PathBuf {
            self.dir.join("wine")
        }

        /// A command for this box: Wine's settings, the box's folders, behind the wall.
        fn cmd(&self, program: &str) -> Command {
            let mut c = Command::new(program);
            c.envs(WINE_ENV).env("WINEPREFIX", self.prefix()).env("XDG_DATA_HOME", self.dir.join("data")).env_remove("DISPLAY");
            // first the box's own /tmp (mounting is no longer allowed once the wall is up); a
            // kernel without user namespaces leaves the shared /tmp, and the program still runs
            if let Some(t) = &self.tmp {
                let t = t.clone();
                // SAFETY: OwnTmp::enter makes system calls on bytes made before the fork
                unsafe {
                    c.pre_exec(move || {
                        let _ = t.enter();
                        Ok(())
                    });
                }
            }
            if let Some(w) = &self.wall {
                w.put_on(&mut c);
            }
            c
        }

        /// Wine's menu entries for this box (winemenubuilder writes them under XDG_DATA_HOME).
        fn shortcuts(&self) -> PathBuf {
            self.dir.join("data/applications/wine")
        }

        /// The largest PNG of a hicolor icon by name (where winemenubuilder puts a shortcut's icon).
        fn icon(&self, name: &str) -> Option<String> {
            let base = self.dir.join("data/icons/hicolor");
            let mut best: Option<(u32, PathBuf)> = None;
            for e in std::fs::read_dir(&base).ok()?.flatten() {
                let size: u32 = e.file_name().to_string_lossy().split('x').next().and_then(|s| s.parse().ok()).unwrap_or(0);
                let p = e.path().join("apps").join(format!("{name}.png"));
                if p.exists() && best.as_ref().is_none_or(|(s, _)| size > *s) {
                    best = Some((size, p));
                }
            }
            best.map(|(_, p)| p.to_string_lossy().into_owned())
        }

        fn prepare(&self) {
            let _ = std::fs::create_dir_all(self.dir.join("data"));
            // A new box is made by wineboot with no screen to draw on (a Wayland socket that is
            // not there: with WAYLAND_DISPLAY unset libwayland falls back to wayland-0), so Wine's
            // own "The Wine configuration is being updated" window never shows (2026-12-04)
            if !self.prefix().join("system.reg").exists() {
                let _ = self.cmd("wine").args(["wineboot", "--init"]).env("WAYLAND_DISPLAY", "phai-win-no-screen").stdout(Stdio::null()).stderr(Stdio::null()).status();
                let _ = self.cmd("wineserver").arg("-w").status();
            }
            let _ = self.cmd("phai").arg("wine-prepare").stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
    }

    /// Empty folders under `dir` taken away, deepest first (`dir` itself kept).
    fn prune_empty(dir: &Path) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && !p.is_symlink() {
                prune_empty(&p);
                let _ = std::fs::remove_dir(&p);
            }
        }
    }

    fn write_app(app: &App) -> Result<(), String> {
        let dir = home().join(APPS);
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(format!("{}.app", app.id)), app.to_text()).map_err(|e| e.to_string())
    }

    fn read_app(id: &str) -> Option<App> {
        if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        App::parse(id, &std::fs::read_to_string(home().join(APPS).join(format!("{id}.app"))).ok()?)
    }

    fn all_apps() -> Vec<App> {
        let mut v: Vec<App> = std::fs::read_dir(home().join(APPS))
            .map(|d| {
                d.flatten()
                    .filter_map(|e| {
                        let n = e.file_name().to_string_lossy().into_owned();
                        let id = n.strip_suffix(".app")?.to_string();
                        App::parse(&id, &std::fs::read_to_string(e.path()).ok()?)
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }

    /// A free box name: the program's, then -2, -3...
    fn free_box(name: &str) -> String {
        let base = box_id(name);
        let mut id = base.clone();
        let mut n = 2;
        while home().join(BOXES).join(&id).exists() {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    fn save_icon(file: &str, to: &Path) -> Option<String> {
        let info = phai_win::pe::read(&std::fs::read(file).ok()?)?;
        let png = match (&info.icon_png, &info.icon_rgba) {
            (Some(p), _) => p.clone(),
            (None, Some((w, h, rgba))) => phai_image::png::encode(&phai_icon::draw::Image { width: *w, height: *h, rgba: rgba.clone() }),
            _ => return None,
        };
        std::fs::write(to, png).ok()?;
        Some(to.to_string_lossy().into_owned())
    }

    /// Where Wine wrote menu entries before boxes kept their own (phai-win before 2026-12-05):
    /// cleaned on remove.
    fn old_shortcuts_dir() -> PathBuf {
        home().join(".local/share/applications/wine")
    }

    fn walk(dir: &Path, out: &mut Vec<PathBuf>, depth: u32) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 8 {
                walk(&p, out, depth + 1);
            } else if p.extension().is_some_and(|x| x == "desktop") {
                out.push(p);
            }
        }
    }

    /// Installs `file` in a box of its own. A file that is not there makes no box; a setup that
    /// fails takes away the box it made (nothing left behind, 2026-12-05: a mistyped path left an
    /// empty box on the VM).
    pub fn setup(file: &str, name: &str, tell: Option<&str>) -> Result<(), String> {
        std::fs::metadata(file).map_err(|e| format!("{file}: {e}"))?;
        let id = free_box(name);
        let r = setup_in(file, name, tell, &id);
        if r.is_err() {
            let boxdir = home().join(BOXES).join(&id);
            let _ = Boxed::open(boxdir.clone()).cmd("wineserver").arg("-k").status();
            let _ = std::fs::remove_dir_all(&boxdir);
        }
        r
    }

    fn setup_in(file: &str, name: &str, tell: Option<&str>, id: &str) -> Result<(), String> {
        let id = id.to_string();
        let boxdir = home().join(BOXES).join(&id);
        let prefix = boxdir.join("wine");
        std::fs::create_dir_all(&prefix).map_err(|e| e.to_string())?;
        std::fs::write(boxdir.join("name"), name).map_err(|e| e.to_string())?;
        let icon = save_icon(file, &boxdir.join("icon.png"));
        let b = Boxed::open(boxdir.clone());
        b.prepare();
        // the box is ready: the window that waited for it can go (the program comes next)
        if let Some(t) = tell {
            let _ = std::fs::write(t, &id);
        }
        let base = file.rsplit('/').next().unwrap_or(file);
        if is_installer(base, std::fs::read(file).ok().and_then(|b| phai_win::pe::read(&b)).as_ref()) {
            // the program's own installer, in the box; then everything in the box has ended
            // (the installer's file must be inside the wall: it is copied into the box first)
            let inbox = boxdir.join("installer");
            let _ = std::fs::create_dir_all(&inbox);
            let copy = inbox.join(base);
            std::fs::copy(file, &copy).map_err(|e| format!("{file}: {e}"))?;
            let _ = b.cmd("wine").args(["start", "/wait", "/unix"]).arg(&copy).env("XDG_CONFIG_HOME", boxdir.join("config")).status();
            let _ = b.cmd("wineserver").arg("-w").status();
            let _ = std::fs::remove_dir_all(&inbox);
            let mut found = Vec::new();
            walk(&b.shortcuts(), &mut found, 0);
            let pre = prefix.to_string_lossy().into_owned();
            let mut n = 0;
            for f in found {
                let Some(s) = std::fs::read_to_string(&f).ok().and_then(|t| read_shortcut(&t)) else { continue };
                if s.prefix != pre || !for_the_menu(&s.name) {
                    continue;
                }
                n += 1;
                let app_id = if n == 1 { id.clone() } else { format!("{id}-{n}") };
                let icon = s.icon.as_deref().and_then(|i| b.icon(i)).or(icon.clone());
                write_app(&App { id: app_id, name: s.name, boxed: id.clone(), exe: s.target, icon })?;
            }
            if n == 0 {
                return Err(format!("{name}: the installer made no program to put in the menu"));
            }
            Ok(())
        } else {
            // a program that runs where it is: kept in its box, then opened
            let dir = boxdir.join("program");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let kept = dir.join(base);
            std::fs::copy(file, &kept).map_err(|e| format!("{file}: {e}"))?;
            write_app(&App { id: id.clone(), name: name.into(), boxed: id.clone(), exe: kept.to_string_lossy().into_owned(), icon })?;
            run(&id)
        }
    }

    pub fn run(id: &str) -> Result<(), String> {
        let app = read_app(id).ok_or_else(|| format!("no program {id}"))?;
        let b = Boxed::open(home().join(BOXES).join(&app.boxed));
        if app.exe.starts_with('/') {
            let e = b.cmd("phai").args(["exe", &app.exe]).exec();
            return Err(format!("phai exe: {e}"));
        }
        b.prepare();
        let e = b.cmd("wine").args(["start", &app.exe]).exec();
        Err(format!("wine: {e}"))
    }

    pub fn inside(id: &str, cmd: &[String]) -> Result<(), String> {
        let dir = home().join(BOXES).join(id);
        if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') || !dir.is_dir() {
            return Err(format!("no box {id}"));
        }
        let b = Boxed::open(dir);
        match &b.wall {
            Some(w) => eprintln!("phai-win: box {id} behind Landlock ABI {}", w.abi),
            None => eprintln!("phai-win: box {id} with no wall (see setup.log)"),
        }
        eprintln!("phai-win: its /tmp is {}", if b.tmp.is_some() { "the box's own (tmp/)" } else { "the shared one" });
        let (prog, args) = cmd.split_first().ok_or("inside ID COMMAND...")?;
        let e = b.cmd(prog).args(args).exec();
        Err(format!("{prog}: {e}"))
    }

    pub fn list() -> Result<(), String> {
        let apps = all_apps();
        if apps.is_empty() {
            println!("no Windows program installed");
        }
        for a in apps {
            println!("{:<20} {:<30} box {}", a.id, a.name, a.boxed);
        }
        Ok(())
    }

    pub fn remove(id: &str) -> Result<(), String> {
        // a program in the menu, or a box by its name (one whose installer put nothing in the menu)
        let app = read_app(id)
            .or_else(|| {
                let ok = !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
                let name = std::fs::read_to_string(home().join(BOXES).join(id).join("name")).unwrap_or_else(|_| id.into());
                (ok && home().join(BOXES).join(id).is_dir()).then(|| App { id: id.into(), name, boxed: id.into(), exe: String::new(), icon: None })
            })
            .ok_or_else(|| format!("no program or box {id}"))?;
        let boxdir = home().join(BOXES).join(&app.boxed);
        let prefix = boxdir.join("wine").to_string_lossy().into_owned();
        // the box's wineserver ends (its socket is in the box's own /tmp: asked from inside)
        if boxdir.is_dir() {
            let _ = Boxed::open(boxdir.clone()).cmd("wineserver").arg("-k").status();
        }
        for a in all_apps().into_iter().filter(|a| a.boxed == app.boxed) {
            let _ = std::fs::remove_file(home().join(APPS).join(format!("{}.app", a.id)));
            // an icon Wine wrote outside the box (boxes made before they kept their own)
            if let Some(i) = a.icon.as_deref().map(Path::new).filter(|i| !i.starts_with(&boxdir) && i.starts_with(home().join(".local/share/icons"))) {
                let _ = std::fs::remove_file(i);
            }
        }
        // shortcuts Wine wrote outside the box before boxes kept their own
        let mut found = Vec::new();
        walk(&old_shortcuts_dir(), &mut found, 0);
        for f in found {
            if std::fs::read_to_string(&f).ok().and_then(|t| read_shortcut(&t)).is_some_and(|s| s.prefix == prefix) {
                let _ = std::fs::remove_file(f);
            }
        }
        prune_empty(&old_shortcuts_dir());
        std::fs::remove_dir_all(&boxdir).map_err(|e| format!("{}: {e}", boxdir.display()))?;
        println!("removed {} and its box", app.name);
        Ok(())
    }
}

/// Whether a program is on PATH.
fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(name).is_file()))
}
