//! A program started out of its box: what of the machine is let in with it, and what is not (docs/blueprint.md 2.9).
//!
//! It sees its own files (read), a home of its own that is kept, the person's folders of work, the letters (fonts), the screen's socket.
//! It does not see the rest of the person's home, the machine's files, settings and secrets, other programs, the keyboard's or the sound's
//! devices, the desktop's message bus; nor the network, unless the person said so. phai-box puts that into force; what is to be shown is
//! decided here, as plain data.
//!
//! Where a package's install script would have made a list (GTK's settings, its picture readers, the kinds of files), the box's own program makes it, in the
//! same room and with the same rights, beside the program's own home: a stranger's program never runs outside its room, nor as root.

#[cfg(target_os = "linux")]
use phai_box::room::user_dirs;
use phai_box::room::{work_folders, Room, Shown};
use phai_box::Access;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Who starts it, as the machine says.
#[derive(Debug, Clone)]
pub struct Person {
    pub name: String,
    pub uid: u32,
    pub gid: u32,
    pub home: String,
    /// `XDG_RUNTIME_DIR`: the person's alone, gone when they leave.
    pub runtime: PathBuf,
    /// `WAYLAND_DISPLAY`: a name in `runtime`, or a path.
    pub screen: Option<String>,
    pub lang: String,
    /// `LANGUAGE`: what language words are to be in, where the box has no such locale.
    pub words: String,
    /// The box's own C library finds `lang` among the room's lists.
    pub made: bool,
    pub term: String,
    /// `PHAI_PROGRAM`: the desktop's own entry of the program, by which its windows are known for its whatever they call themselves; none: empty.
    pub entry: String,
}

/// Of the box's own top folders, those that the room has of its own.
const OWN: [&str; 12] = ["etc", "dev", "proc", "sys", "tmp", "run", "home", "root", "mnt", "media", "boot", "lost+found"];
/// What of the machine's devices any program may use: they lead to nobody.
const DEVICES: [&str; 6] = ["null", "zero", "full", "random", "urandom", "tty"];
/// Names in `/etc` that are the room's and not the package's.
const ETC: [&str; 6] = ["passwd", "group", "hosts", "hostname", "localtime", "resolv.conf"];

/// One thing at the top of a box, or in its `etc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Top {
    Folder,
    Link(String),
    File,
}

/// What stands in a folder of the box, by name. A name or a link that is not UTF-8 is passed over: no package has one there.
pub fn tops(dir: &Path) -> std::io::Result<Vec<(String, Top)>> {
    let mut all = vec![];
    let list = match std::fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(all),
        l => l?,
    };
    for e in list {
        let e = e?;
        let Ok(name) = e.file_name().into_string() else { continue };
        let kind = e.file_type()?;
        let what = if kind.is_symlink() {
            match std::fs::read_link(e.path())?.into_os_string().into_string() {
                Ok(l) => Top::Link(l),
                Err(_) => continue,
            }
        } else if kind.is_dir() {
            Top::Folder
        } else {
            Top::File
        };
        all.push((name, what));
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(all)
}

/// The name a box is known by: its folder's. Used in paths of the person's, so only letters, digits and `-_.+`, none hidden.
pub fn name_of(dir: &Path) -> Result<String, String> {
    let n = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let plain = !n.is_empty() && n.len() <= 100 && !n.starts_with('.') && n.chars().all(|c| c.is_alphanumeric() || "-_.+".contains(c));
    if plain { Ok(n.to_owned()) } else { Err(format!("{}: no name for a box", dir.display())) }
}

/// Where a program's own home is kept, outside.
pub fn kept(p: &Person, name: &str) -> PathBuf {
    Path::new(&p.home).join(".local/share/phai-boxes").join(name)
}

/// What of the machine's own files goes into the room as bytes.
#[derive(Debug, Clone, Default)]
pub struct Machine {
    /// `/etc/localtime`.
    pub clock: Option<Vec<u8>>,
    /// `/etc/resolv.conf`, when the network is let in.
    pub names: Option<Vec<u8>>,
    /// The machine's own order of letters, Thai with the Latin ones first (its `60-phai.conf`, fontconfig's fonts-conf(5)).
    pub letters: Option<Vec<u8>>,
    /// `~/.config/user-dirs.dirs`.
    pub folders: String,
}

#[cfg(target_os = "linux")]
const LETTERS: &str = "/etc/fonts/conf.d/60-phai.conf";
/// Read after the package's own: without it a Thai font that holds no digits comes first, and a program that takes only the first one draws boxes (gnumeric's rows and columns, 2026-12-30).
const FONTS: &[u8] = b"<?xml version=\"1.0\"?>\n<!DOCTYPE fontconfig SYSTEM \"fonts.dtd\">\n<fontconfig>\n<include ignore_missing=\"yes\">/etc/fonts/fonts.conf</include>\n<include ignore_missing=\"yes\">/etc/phai-letters.conf</include>\n</fontconfig>\n";

/// The room for the box `dir`, whose top is `top` and whose `/etc` holds `etc`.
pub fn room(dir: &Path, name: &str, top: &[(String, Top)], etc: &[(String, Top)], p: &Person, m: &Machine, network: bool) -> Room {
    let mut r = Room { ground: p.runtime.join("phai-box").join(name), network, works_in: p.home.clone(), ..Room::default() };
    for (n, what) in top.iter().filter(|(n, _)| !OWN.contains(&n.as_str()) && n != crate::place::MARK) {
        match what {
            Top::Folder => r.shown.push(Shown::new(dir.join(n), format!("/{n}"), Access::ReadRun)),
            Top::Link(to) => r.links.push((format!("/{n}"), to.clone())),
            Top::File => {}
        }
    }
    // Its settings where it looks for them, each a link to the package's own; who and where it is are the room's.
    if top.iter().any(|(n, w)| n == "etc" && *w == Top::Folder) {
        r.shown.push(Shown::new(dir.join("etc"), "/.etc", Access::Read));
        r.links.extend(etc.iter().filter(|(n, _)| !ETC.contains(&n.as_str())).map(|(n, _)| (format!("/etc/{n}"), format!("../.etc/{n}"))));
    }
    let (user, id, group, home) = (&p.name, p.uid, p.gid, &p.home);
    let mut file = |n: &str, b: Vec<u8>| r.files.push((format!("/etc/{n}"), b));
    file("passwd", format!("root:x:0:0:root:/:/bin/false\n{user}:x:{id}:{group}:{user}:{home}:/bin/sh\nnobody:x:65534:65534:nobody:/:/bin/false\n").into_bytes());
    file("group", format!("root:x:0:\n{user}:x:{group}:\nnogroup:x:65534:\n").into_bytes());
    file("hosts", b"127.0.0.1 localhost\n::1 localhost\n".to_vec());
    file("hostname", b"box\n".to_vec());
    if let Some(b) = &m.clock {
        file("localtime", b.clone());
    }
    if let Some(b) = &m.letters {
        file("phai-letters.conf", b.clone());
        file("phai-fonts.conf", FONTS.to_vec());
    }
    // Empty without the network: what was let in the last time is not left there.
    file("resolv.conf", m.names.clone().filter(|_| network).unwrap_or_default());

    r.shown.extend(DEVICES.iter().map(|d| Shown::new(format!("/dev/{d}"), format!("/dev/{d}"), Access::Write).may_lack()));
    r.links.extend([("fd", "/proc/self/fd"), ("stdin", "/proc/self/fd/0"), ("stdout", "/proc/self/fd/1"), ("stderr", "/proc/self/fd/2")].map(|(n, to)| (format!("/dev/{n}"), to.to_owned())));
    r.shown.push(Shown::new("/proc", "/proc", Access::Read));
    let runtime = format!("/run/user/{id}");
    r.folders.extend([("/tmp".to_owned(), Access::Write), ("/dev/shm".to_owned(), Access::Write), (runtime.clone(), Access::Write)]);
    if let Some(s) = &p.screen {
        // A path as it is, else a name in the runtime folder (wl_display_connect(3)).
        // In a folder the program may write, so put there from within the room.
        r.inside.push(Shown::new(p.runtime.join(s), format!("{runtime}/wayland-0"), Access::Write).may_lack());
    }
    r.shown.push(Shown::new(kept(p, name).join("home"), home.clone(), Access::Write));
    r.shown.push(Shown::new(kept(p, name).join("lists"), LISTS, Access::Read));
    r.inside.push(Shown::new("/usr/share/fonts", format!("{home}/.local/share/fonts/phai"), Access::Read).may_lack());
    // What the machine's terminals can do: a package may have none, or not know ours (ncurses looks here first, terminfo(5)).
    r.inside.push(Shown::new("/usr/share/terminfo", format!("{home}/.terminfo"), Access::Read).may_lack());
    let works = work_folders(home, &m.folders);
    // what is saved without a word of where goes among the person's own, not into the program's home, which they do not see and which goes when it is taken off
    r.starts_in = works.first().cloned().unwrap_or_default();
    r.inside.extend(works.into_iter().map(|f| Shown::new(f.clone(), f, Access::Write).may_lack()));
    r
}

/// Files the person chose, each let in alone under its own name: not those it sees already, nor what is in a place the room has of its own.
pub fn let_in(r: &mut Room, files: &[String]) {
    let under = |f: &str, d: &str| f.strip_prefix(d.trim_end_matches('/')).is_some_and(|x| x.starts_with('/'));
    for f in files.iter().filter(|f| f.starts_with('/') && !f.split('/').any(|c| c == "..")) {
        let seen = r.inside.iter().any(|s| under(f, &s.to));
        let own = r.shown.iter().any(|s| s.to != r.works_in && under(f, &s.to)) || ["/tmp", "/run", "/etc", "/dev", "/proc", "/sys"].iter().any(|d| under(f, d));
        if seen || own || r.shown.iter().chain(&r.inside).any(|s| s.to == *f) {
            continue;
        }
        let s = Shown::new(f.clone(), f.clone(), Access::Write).may_lack();
        // in the home, which the program writes in: put there from within, as the folders of work are
        if under(f, &r.works_in) { r.inside.push(s) } else { r.shown.push(s) }
    }
}

/// Where the lists are in the room: GTK's settings, its picture readers, the kinds of files.
pub const LISTS: &str = "/.lists";
#[cfg(target_os = "linux")]
/// What the settings' list is made from.
const SCHEMAS: &str = "/usr/share/glib-2.0/schemas";

/// Under `LISTS`: the person's language as the C library reads it, made from the package's words about each country (localedef(1)).
const TONGUES: &str = "locale";

/// Whether it may be given to a program as a language: `th_TH.UTF-8`.
fn plain(lang: &str) -> bool {
    !lang.is_empty() && lang.len() < 64 && lang.chars().all(|c| c.is_ascii_alphanumeric() || "_.-@".contains(c)) && !lang.starts_with(['.', '-'])
}

/// The language as the box can speak it: `LANG`, `LANGUAGE`, and `LOCPATH` when it is one made for the room (`lists`, on this machine).
/// A C library without the person's locale falls back to one that knows no Thai letter at all; `C.UTF-8` does (Debian's is in `libc-bin`, which every box
/// needs and no package names), but gettext(3) then says all in English, whatever `LANGUAGE` asks.
pub fn language(dir: &Path, lists: &Path, lang: &str) -> (String, String, bool) {
    if !plain(lang) {
        return ("C.UTF-8".into(), String::new(), false);
    }
    let words = lang.split(['_', '.', '@']).next().unwrap_or_default().to_owned();
    if lists.join(TONGUES).join(lang).join("LC_CTYPE").exists() {
        return (lang.into(), words, true);
    }
    let at = dir.join("usr/lib/locale");
    let has = at.join("locale-archive").exists() || at.join(lang).exists() || at.join(lang.replace("UTF-8", "utf8")).exists();
    (if has { lang.to_owned() } else { "C.UTF-8".to_owned() }, words, false)
}

/// The whole environment: nothing of the person's own comes along.
pub fn environment(p: &Person, room: &Room) -> Vec<(&'static str, OsString)> {
    let mut e: Vec<(&str, String)> = vec![
        ("HOME", p.home.clone()),
        ("USER", p.name.clone()),
        ("LOGNAME", p.name.clone()),
        ("SHELL", "/bin/sh".into()),
        ("PATH", "/usr/local/bin:/usr/bin:/bin:/usr/games".into()),
        ("LANG", p.lang.clone()),
        ("LANGUAGE", p.words.clone()),
        ("LOCPATH", if p.made { format!("{LISTS}/{TONGUES}") } else { String::new() }),
        ("TERM", p.term.clone()),
        ("PHAI_PROGRAM", p.entry.clone()),
        // GLib takes a localtime that is a file, not a link into the zones, for none at all, and says the time of Greenwich, unless told so
        ("TZ", if room.files.iter().any(|f| f.0 == "/etc/localtime") { ":/etc/localtime".into() } else { String::new() }),
        ("FONTCONFIG_FILE", if room.files.iter().any(|f| f.0 == "/etc/phai-fonts.conf") { "/etc/phai-fonts.conf".into() } else { String::new() }),
        ("TMPDIR", "/tmp".into()),
        ("XDG_RUNTIME_DIR", format!("/run/user/{}", p.uid)),
        ("XDG_DATA_DIRS", format!("{LISTS}:/usr/local/share:/usr/share")),
        ("GSETTINGS_SCHEMA_DIR", LISTS.into()),
        ("GDK_PIXBUF_MODULE_FILE", format!("{LISTS}/loaders")),
        // There is no message bus in the room: nothing is to look for one, nor to start one.
        ("NO_AT_BRIDGE", "1".into()),
        ("GIO_USE_VFS", "local".into()),
        // and GTK's settings are kept in the program's own home, which need no bus: with dconf none was ever saved
        ("GSETTINGS_BACKEND", "keyfile".into()),
        // update-mime-database: the list can be made again, and is not worth 9 s of waiting for the disk after each of its 900 files
        ("PKGSYSTEM_ENABLE_FSYNC", "0".into()),
        // No program writes its own machine code here (Phai Kernel gives no memory that is written and run); these languages can do without, and stop if not told: Guile, GJS, QML
        ("GUILE_JIT_THRESHOLD", "-1".into()),
        ("GJS_DISABLE_JIT", "1".into()),
        ("QV4_FORCE_INTERPRETER", "1".into()),
    ];
    if room.inside.iter().any(|s| s.to.ends_with("/wayland-0")) {
        e.extend([("WAYLAND_DISPLAY", "wayland-0".into()), ("GDK_BACKEND", "wayland".into()), ("QT_QPA_PLATFORM", "wayland".into())]);
    }
    e.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k, v.into())).collect()
}

#[cfg(target_os = "linux")]
mod start {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    /// The person this process is, by /proc and /etc/passwd; root is nobody a stranger's program may run as.
    fn person() -> Result<Person, String> {
        let me = std::fs::metadata("/proc/self").map_err(|e| format!("/proc/self: {e}"))?;
        let (uid, gid) = (me.uid(), me.gid());
        if uid == 0 {
            return Err("not as root: a program from elsewhere runs as a person".into());
        }
        let all = std::fs::read_to_string("/etc/passwd").map_err(|e| format!("/etc/passwd: {e}"))?;
        let line: Vec<&str> = all.lines().map(|l| l.split(':').collect::<Vec<_>>()).find(|l| l.len() >= 7 && l[2] == uid.to_string()).ok_or("no such person in /etc/passwd")?;
        let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
        let runtime = var("XDG_RUNTIME_DIR").map_or_else(|| PathBuf::from(format!("/run/user/{uid}")), PathBuf::from);
        Ok(Person {
            name: line[0].into(),
            uid,
            gid,
            home: line[5].trim_end_matches('/').into(),
            runtime,
            screen: var("WAYLAND_DISPLAY"),
            lang: var("LANG").unwrap_or_default(),
            words: String::new(),
            made: false,
            term: var("TERM").unwrap_or_default(),
            entry: String::new(),
        })
    }

    fn folder(at: &Path) -> Result<(), String> {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(at).map_err(|e| format!("{}: {e}", at.display()))
    }

    /// The folders of work told to the program, in its own home and by nothing that leads out of it (a link the program put there). It starts without them all the same.
    fn tell(home: &Path, dirs: &str) {
        use phai_beneath::How;
        use std::io::{Read, Write};
        let (at, new) = (Path::new(".config/user-dirs.dirs"), PathBuf::from(format!(".config/user-dirs.{}", std::process::id())));
        let there = phai_beneath::open(home, at, How { read: true, ..How::default() }).and_then(|f| {
            let mut s = String::new();
            f.take(64 << 10).read_to_string(&mut s).map(|_| s)
        });
        if there.is_ok_and(|s| s == dirs) {
            return;
        }
        let made = phai_beneath::open(home, &new, How { write: true, create_new: true, mode: 0o600, ..How::default() }).and_then(|mut f| f.write_all(dirs.as_bytes()));
        if made.and_then(|()| phai_beneath::rename(home, &new, at)).is_err() {
            let _ = phai_beneath::remove(home, &new, false);
        }
    }

    fn ready(dir: &Path, network: bool, making: bool) -> Result<(Person, Room), String> {
        let dir = dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display()))?;
        if !dir.join(crate::place::MARK).symlink_metadata().is_ok_and(|m| m.is_file()) {
            return Err(format!("{} is not a program's box", dir.display()));
        }
        let (name, mut p) = (name_of(&dir)?, person()?);
        (p.lang, p.words, p.made) = language(&dir, &kept(&p, &name).join("lists"), &p.lang);
        let said = |e: std::io::Error| format!("{}: {e}", dir.display());
        let m = Machine {
            clock: std::fs::read("/etc/localtime").ok(),
            names: std::fs::read("/etc/resolv.conf").ok(),
            letters: std::fs::read(LETTERS).ok(),
            folders: std::fs::read_to_string(Path::new(&p.home).join(".config/user-dirs.dirs")).unwrap_or_default(),
        };
        folder(&kept(&p, &name).join("home"))?;
        // Programs that keep settings expect it there. One step, and no more: what stands in that home is the program's, a link of its own too.
        let _ = std::fs::DirBuilder::new().mode(0o700).create(kept(&p, &name).join("home/.config"));
        tell(&kept(&p, &name).join("home"), &user_dirs(&p.home, &m.folders));
        folder(&kept(&p, &name).join("lists"))?;
        let mut r = room(&dir, &name, &tops(&dir).map_err(said)?, &tops(&dir.join("etc")).map_err(said)?, &p, &m, network);
        if making {
            r.shown.iter_mut().filter(|s| s.to == LISTS).for_each(|s| s.access = Access::Write);
        }
        Ok((p, r))
    }

    /// The program in place of this one. Comes back only to say why not. `entry`: [`Person::entry`], or empty. `making`: it is one of the box's own that makes a list.
    pub fn enter(dir: &Path, entry: &str, network: bool, making: bool, files: &[String], program: &str, args: &[&str]) -> String {
        let go = || -> Result<Command, String> {
            let (mut p, mut r) = ready(dir, network, making)?;
            p.entry = entry.into();
            let_in(&mut r, files);
            let mut c = Command::new(program);
            c.args(args).env_clear().envs(environment(&p, &r));
            r.enter()?;
            Ok(c)
        };
        match go() {
            Ok(mut c) => format!("{program}: {}", c.exec()),
            Err(e) => e,
        }
    }

    /// What is left of the room of a program taken away, until the person would have left: its ground, with what the program put in its `/tmp`.
    pub fn forget(name: &str) {
        if let Ok(p) = person() {
            if !name.is_empty() && !name.contains('/') && !name.starts_with('.') {
                let _ = std::fs::remove_dir_all(p.runtime.join("phai-box").join(name));
            }
        }
    }

    /// The most a program that makes a list may say.
    const MOST: u64 = 4 << 20;

    /// What a program of the box says (by this program's own `make-list FOLDER PROGRAM ...`, which whoever uses this crate answers with `enter`), run in the room as one that makes a list; None when it failed or said too much.
    fn ask(dir: &Path, program: &str, args: &[&str]) -> Result<Option<Vec<u8>>, String> {
        let me = std::env::current_exe().map_err(|e| e.to_string())?;
        let mut c = Command::new(&me).arg("make-list").arg(dir).arg(program).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("{}: {e}", me.display()))?;
        let mut said = vec![];
        let read = c.stdout.take().map_or(Ok(0), |o| o.take(MOST + 1).read_to_end(&mut said));
        if read.is_err() || said.len() as u64 > MOST {
            let _ = c.kill();
            let _ = c.wait();
            return Ok(None);
        }
        let fine = c.wait().is_ok_and(|s| s.success());
        if !fine {
            eprintln!("{program}: the list it makes could not be made");
        }
        Ok(fine.then_some(said))
    }

    /// The lists its packages' scripts would have made, once for each box unpacked: by its own programs, in the room, without the network.
    /// Called when it is laid down, so that its first opening does not wait; and at each opening, for what changed (the person's language).
    /// They lie beside the program's home, not in it: the program reads them and does not change them.
    pub fn lists(dir: &Path) -> Result<(), String> {
        let p = person()?;
        let at = kept(&p, &name_of(dir)?).join("lists");
        let mark = std::fs::symlink_metadata(dir.join(crate::place::MARK)).ok().filter(|m| m.is_file()).ok_or_else(|| format!("{} is not a program's box", dir.display()))?;
        let of = format!("{} {} {}\n", mark.ino(), mark.mtime(), if plain(&p.lang) { &p.lang } else { "" });
        if std::fs::read_to_string(at.join("made")).is_ok_and(|m| m == of) {
            return Ok(());
        }
        // One start makes them and another waits; from nothing each time, as what stands there was written by programs of the box before.
        let said = |e: std::io::Error| format!("{}: {e}", at.display());
        folder(&kept(&p, &name_of(dir)?))?;
        let lock = std::fs::File::options().append(true).create(true).open(at.with_file_name("lock")).map_err(said)?;
        lock.lock().map_err(said)?;
        if std::fs::read_to_string(at.join("made")).is_ok_and(|m| m == of) {
            return Ok(());
        }
        match std::fs::remove_dir_all(&at) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(said(e)),
            _ => folder(&at)?,
        }
        let has = |f: &str| dir.join(f.trim_start_matches('/')).exists();
        let kinds = "/usr/bin/update-mime-database";
        if has(kinds) && has("/usr/share/mime/packages") {
            // It writes beside the packages' own words, which stay where they are.
            folder(&at.join("mime"))?;
            std::os::unix::fs::symlink("/usr/share/mime/packages", at.join("mime/packages")).map_err(said)?;
            ask(dir, kinds, &[&format!("{LISTS}/mime")])?;
        }
        if let Some((place, letters)) = p.lang.split_once('.').filter(|_| plain(&p.lang)) {
            if has("/usr/bin/localedef") && has(&format!("/usr/share/i18n/locales/{place}")) {
                folder(&at.join(TONGUES))?;
                // `-c`: what it only warns of does not stop it
                ask(dir, "/usr/bin/localedef", &["-c", "--quiet", "-i", place, "-f", letters, &format!("{LISTS}/{TONGUES}/{}", p.lang)])?;
            }
        }
        // Debian's places, and openSUSE's
        let (x, a) = ("/usr/lib/x86_64-linux-gnu", "/usr/lib/aarch64-linux-gnu");
        for (compile, query) in [x, a].map(|l| (format!("{l}/glib-2.0/glib-compile-schemas"), format!("{l}/gdk-pixbuf-2.0/gdk-pixbuf-query-loaders"))).into_iter().chain([("/usr/bin/glib-compile-schemas".into(), "/usr/bin/gdk-pixbuf-query-loaders-64".into())]) {
            if has(&compile) && has(SCHEMAS) {
                ask(dir, &compile, &[&format!("--targetdir={LISTS}"), SCHEMAS])?;
            }
            if has(&query) {
                if let Some(list) = ask(dir, &query, &[])? {
                    fresh(&at, "loaders", &list)?;
                }
            }
        }
        fresh(&at, "made", of.as_bytes())
    }

    /// A file made new and then given its name: a link that stands there is replaced, never written through.
    fn fresh(at: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
        let new = at.join(format!(".{name}-{}", std::process::id()));
        let _ = std::fs::remove_file(&new);
        let write = std::fs::File::options().write(true).create_new(true).open(&new).and_then(|mut f| f.write_all(bytes));
        write.and_then(|()| std::fs::rename(&new, at.join(name))).map_err(|e| format!("{}: {e}", at.join(name).display()))
    }

    /// `files`: those the person chose to open with it, let in by themselves where they lie outside what it sees.
    pub fn run(dir: &Path, entry: &str, network: bool, files: &[String], program: &str, args: &[&str]) -> String {
        match dir.canonicalize().map_err(|e| format!("{}: {e}", dir.display())).and_then(|d| lists(&d)) {
            Ok(()) => enter(dir, entry, network, false, files, program, args),
            Err(e) => e,
        }
    }
}

#[cfg(target_os = "linux")]
pub use start::{enter, forget, lists, run};

#[cfg(test)]
mod tests {
    use super::*;
    use phai_box::allowed;

    fn rung() -> Person {
        Person { name: "rung".into(), uid: 1000, gid: 1000, home: "/home/rung".into(), runtime: "/run/user/1000".into(), screen: Some("wayland-1".into()), lang: "th_TH.UTF-8".into(), words: "th".into(), made: false, term: String::new(), entry: "phai-universal.a.0".into() }
    }

    fn one(network: bool) -> Room {
        let l = |s: &str| Top::Link(s.into());
        let top = [("bin", l("usr/bin")), ("dev", Top::Folder), ("etc", Top::Folder), ("home", Top::Folder), ("lib64", l("usr/lib64")), ("opt", Top::Folder), ("run", l("/run")), ("usr", Top::Folder), (".phai-bundle", Top::File)];
        let etc = [("fonts", Top::Folder), ("passwd", Top::File), ("resolv.conf", l("/run/x"))];
        let own = |a: &[(&str, Top)]| a.iter().map(|(n, t)| (n.to_string(), t.clone())).collect::<Vec<_>>();
        let m = Machine { clock: None, letters: None, names: Some(b"nameserver 10.0.0.1\n".to_vec()), folders: "XDG_DOCUMENTS_DIR=\"$HOME/เอกสาร\"\n".into() };
        room(Path::new("/opt/box/calc"), "calc", &own(&top), &own(&etc), &rung(), &m, network)
    }

    fn file(r: &Room, n: &str) -> String {
        String::from_utf8(r.files.iter().find(|f| f.0 == n).unwrap().1.clone()).unwrap()
    }

    #[test]
    fn what_is_let_in() {
        let r = one(false);
        r.sound().unwrap();
        let from: Vec<String> = r.shown.iter().chain(&r.inside).map(|s| s.from.to_string_lossy().replace('\\', "/")).collect();
        for f in &from {
            let fine = ["/opt/box/calc/", "/dev/", "/home/rung/.local/share/phai-boxes/calc/"].iter().any(|p| f.starts_with(p));
            let work = ["เอกสาร", "Downloads", "Music", "Pictures", "Videos"].iter().any(|w| *f == format!("/home/rung/{w}"));
            assert!(fine || work || ["/proc", "/usr/share/fonts", "/usr/share/terminfo", "/run/user/1000/wayland-1"].contains(&&f[..]), "{f}");
        }
        assert!(!from.iter().any(|f| f == "/dev" || f.contains("snd") || f.contains("input") || f.contains("ptmx")));
        assert!(r.links.contains(&("/bin".into(), "usr/bin".into())) && r.links.contains(&("/etc/fonts".into(), "../.etc/fonts".into())));
        assert!(!r.links.iter().any(|l| l.0 == "/etc/passwd" || l.0 == "/run" || l.0 == "/etc/resolv.conf"), "the room's own");
    }

    #[test]
    fn what_runs_and_what_is_written() {
        let rules = one(false).rules();
        for (path, what) in [
            ("/usr/bin/galculator", Access::ReadRun),
            ("/opt/x", Access::ReadRun),
            ("/home/rung/new", Access::Write),
            ("/home/rung/เอกสาร/a.txt", Access::Write),
            ("/tmp/a", Access::Write),
            ("/etc/passwd", Access::Read),
            ("/.lists/loaders", Access::Read),
        ] {
            assert_eq!(allowed(&rules, path), Some(what), "{path}");
        }
        assert!(!rules.iter().any(|r| r.access == Access::All), "nothing is both written and run");
    }

    #[test]
    fn names_of_the_network_only_with_it() {
        assert_eq!(file(&one(false), "/etc/resolv.conf"), "");
        assert_eq!(file(&one(true), "/etc/resolv.conf"), "nameserver 10.0.0.1\n");
        assert!(one(true).network && !one(false).network);
        assert!(file(&one(false), "/etc/passwd").contains("rung:x:1000:1000:rung:/home/rung:"));
    }

    #[test]
    fn a_box_has_a_plain_name() {
        assert_eq!(name_of(Path::new("/opt/box/libre-office_7.1+x")).unwrap(), "libre-office_7.1+x");
        for bad in ["/", "/opt/.x", "/opt/a b", "/opt/a\nb", "/opt/.."] {
            assert!(name_of(Path::new(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn thai_where_the_box_has_no_locale() {
        let d = std::env::temp_dir().join(format!("phai-bundle-lang-{}", std::process::id()));
        std::fs::create_dir_all(d.join("usr/lib/locale")).unwrap();
        let say = |l| language(&d, &d.join("lists"), l);
        assert_eq!(say("th_TH.UTF-8"), ("C.UTF-8".into(), "th".into(), false));
        let none = ("C.UTF-8".to_owned(), String::new(), false);
        assert_eq!((say(""), say("../../x"), say(".."), say("C.UTF-8").0), (none.clone(), none.clone(), none, "C.UTF-8".into()));
        std::fs::create_dir(d.join("usr/lib/locale/th_TH.utf8")).unwrap();
        assert_eq!(say("th_TH.UTF-8"), ("th_TH.UTF-8".into(), "th".into(), false));
        // one made for the room comes first, and is looked for where it was made
        std::fs::create_dir_all(d.join("lists/locale/th_TH.UTF-8")).unwrap();
        std::fs::write(d.join("lists/locale/th_TH.UTF-8/LC_CTYPE"), "").unwrap();
        assert_eq!(say("th_TH.UTF-8"), ("th_TH.UTF-8".into(), "th".into(), true));
        let mut p = rung();
        (p.lang, p.words, p.made) = say("th_TH.UTF-8");
        assert!(environment(&p, &one(false)).contains(&("LOCPATH", "/.lists/locale".into())));
        assert!(!environment(&rung(), &one(false)).iter().any(|v| v.0 == "LOCPATH" || v.0 == "TZ"));
        let clock = Machine { clock: Some(vec![1]), letters: Some(b"<fontconfig/>".to_vec()), ..Machine::default() };
        let r = room(Path::new("/opt/box/a"), "a", &[], &[], &p, &clock, false);
        assert!(environment(&p, &r).contains(&("FONTCONFIG_FILE", "/etc/phai-fonts.conf".into())) && r.files.iter().any(|f| f.0 == "/etc/phai-letters.conf" && f.1 == b"<fontconfig/>"));
        assert!(environment(&p, &room(Path::new("/opt/box/a"), "a", &[], &[], &p, &clock, false)).contains(&("TZ", ":/etc/localtime".into())));
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn nothing_of_the_persons_environment() {
        let r = one(false);
        let e = environment(&rung(), &r);
        let has = |k: &str| e.iter().find(|v| v.0 == k).map(|v| v.1.to_string_lossy().into_owned());
        assert_eq!(has("WAYLAND_DISPLAY").as_deref(), Some("wayland-0"));
        assert!(has("DISPLAY").is_none() && has("DBUS_SESSION_BUS_ADDRESS").is_none() && has("TERM").is_none(), "an empty one is not there");
        assert_eq!(has("PHAI_PROGRAM").as_deref(), Some("phai-universal.a.0"));
        let mut p = rung();
        p.screen = None;
        assert!(!environment(&p, &room(Path::new("/opt/box/a"), "a", &[], &[], &p, &Machine::default(), false)).iter().any(|v| v.0 == "WAYLAND_DISPLAY"));
    }
}
