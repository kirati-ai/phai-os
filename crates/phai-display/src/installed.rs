//! The Linux programs installed on the machine, read from their desktop entries (freedesktop.org's
//! Desktop Entry Specification 1.5 and Icon Theme Specification): their Thai and English names,
//! their own icons, their category, how they start and which windows are theirs. The dock and the
//! program panel show them after Phai's own (shell.rs, `with_installed_apps`).
//!
//! A person may write entries in their own folder and phai-display runs as root, so every file here
//! is read only when it is a plain file, up to a size, and a program starts as the person.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, RwLock};

/// What an App's `cmd` of such a program starts with; the entry's id follows.
pub const CMD: &str = "app ";
/// What its icon's name starts with: `app:CHANGED:/path` (CHANGED: the file's time, so a new icon
/// at the same place is drawn again).
pub const ICON: &str = "app:";

/// The most read of an entry and of an icon, and the most programs kept.
const ENTRY_MAX: u64 = 64 * 1024;
const ICON_MAX: u64 = 4 * 1024 * 1024;
const MOST: usize = 500;

/// Entries of the packages Phai Desktop's CD brings for its own use (iso/mkimg.phai-desktop.sh):
/// on every machine, installed by nobody (films open in วิดีโอไผ่). And LibreOffice's Start Center: Writer, Calc
/// and Impress are listed each, and a document made from it is not given the keyboard (tdf#157375).
const MACHINE: [&str; 8] = ["foot-server", "footclient", "mpv", "thunar", "thunar-bulk-rename", "thunar-settings", "xfce4-about", "libreoffice-startcenter"];

/// An installed program.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Program {
    /// The entry's id: its file's name without `.desktop`.
    pub id: String,
    pub th: String,
    pub en: String,
    /// As `crate::app_icon` takes it; empty when it has none that can be drawn.
    pub icon: String,
    /// The program and its arguments.
    pub argv: Vec<String>,
    /// The app id its windows give (`StartupWMClass`), when the entry says.
    pub class: String,
    /// Its category, an index into `shell::CATEGORIES`.
    pub group: usize,
    /// When it was installed (its entry's file, in Unix seconds); 0: not known.
    pub when: u64,
    /// Of a program of another family (ป่าไผ่, crates/phai-universal/src/entry.rs): its name there, the names its windows may give, its version, the
    /// family it is of and its size on the disk; empty and 0 for the rest.
    pub family: String,
    pub windows: Vec<String>,
    pub version: String,
    pub maker: String,
    pub size: u64,
}

impl Program {
    /// What the desktop's lists and settings call it.
    pub fn cmd(&self) -> String {
        format!("{CMD}{}", self.id)
    }

    /// Its program file's name.
    pub fn file(&self) -> &str {
        self.argv.first().map_or("", |a| a.rsplit('/').next().unwrap_or(""))
    }
}

static PROGRAMS: RwLock<Vec<Program>> = RwLock::new(Vec::new());

/// The programs as last read.
pub fn set(list: Vec<Program>) {
    *PROGRAMS.write().unwrap_or_else(|e| e.into_inner()) = list;
}

/// The installed program `cmd` (`app ID`) is.
pub fn find(cmd: &str) -> Option<Program> {
    let id = cmd.strip_prefix(CMD)?;
    PROGRAMS.read().unwrap_or_else(|e| e.into_inner()).iter().find(|p| p.id == id).cloned()
}

/// The entry a program of another family was opened by, from the environment its room gave it (`PHAI_PROGRAM`; crates/phai-bundle/src/run.rs): None for any
/// other, and for a name there is no such program of. A program could write another's name there, or give it as its app id: it would wear that one's picture,
/// of another family's, never one of Phai's own.
pub fn of_environment(environ: &[u8]) -> Option<String> {
    of_these(&PROGRAMS.read().unwrap_or_else(|e| e.into_inner()), environ)
}

fn of_these(list: &[Program], environ: &[u8]) -> Option<String> {
    let id = environ.split(|&b| b == 0).find_map(|v| v.strip_prefix(b"PHAI_PROGRAM="))?;
    std::str::from_utf8(id).ok().filter(|id| list.iter().any(|p| p.id == *id && !p.family.is_empty())).map(str::to_owned)
}

/// What `phai-universal gather` says it moved, one path a line, in words for the person: None when nothing was.
pub fn moved(said: &str) -> Option<String> {
    let all: Vec<&Path> = said.lines().filter(|l| l.starts_with('/')).map(Path::new).collect();
    let name = |p: Option<&std::ffi::OsStr>| -> String { p.map(|n| n.to_string_lossy().chars().filter(|c| !c.is_control()).take(40).collect()).unwrap_or_default() };
    let first = all.first()?;
    let to = name(first.parent().and_then(Path::file_name));
    Some(if all.len() == 1 { format!("ย้าย {} ไปไว้ใน {to} แล้ว", name(first.file_name())) } else { format!("ย้ายไฟล์ที่บันทึกไว้ไปไว้ใน {to} แล้ว") })
}

/// The `cmd` of the installed program a window with `app_id` belongs to.
pub fn of_window(app_id: &str) -> Option<String> {
    owner(&PROGRAMS.read().unwrap_or_else(|e| e.into_inner()), app_id).map(Program::cmd)
}

/// Whose `app_id` is: the program that says so (`StartupWMClass`), then the one whose entry has that
/// name, then the one whose program file has it (only when its entry says no class: several web
/// apps may start the same browser).
fn owner<'a>(list: &'a [Program], app_id: &str) -> Option<&'a Program> {
    if app_id.is_empty() {
        return None;
    }
    let is = |s: &str| s.eq_ignore_ascii_case(app_id);
    list.iter().find(|p| is(&p.class) || p.windows.iter().any(|w| is(w))).or_else(|| list.iter().find(|p| is(&p.id))).or_else(|| list.iter().find(|p| p.class.is_empty() && is(p.file())))
}

/// Where programs' entries and icons are, the person's own first (theirs wins over the machine's).
pub fn data_dirs(home: Option<&Path>) -> Vec<PathBuf> {
    home.map(|h| h.join(".local/share")).into_iter().chain(["/usr/local/share", "/usr/share"].map(PathBuf::from)).collect()
}

/// The programs of `dirs`, by name. `own`: whether Phai's own list has a program of that id.
pub fn scan(dirs: &[PathBuf], own: impl Fn(&str) -> bool) -> Vec<Program> {
    let mut seen = std::collections::HashSet::new();
    let mut list = Vec::new();
    for d in dirs {
        let Ok(files) = std::fs::read_dir(d.join("applications")) else { continue };
        for f in files.flatten().take(10 * MOST) {
            let Some(id) = f.file_name().to_str().and_then(|n| n.strip_suffix(".desktop")).map(str::to_string) else { continue };
            // the first folder's entry of an id is the one, even when it only hides the program
            if id.is_empty() || MACHINE.contains(&id.as_str()) || own(&id) || !seen.insert(id.clone()) {
                continue;
            }
            let Some(text) = read_plain(&f.path(), ENTRY_MAX).and_then(|b| String::from_utf8(b).ok()) else { continue };
            let Some((mut p, icon)) = entry(&id, &text) else { continue };
            if !text_key(&text, "TryExec").is_none_or(|t| on_machine(&t)) {
                continue;
            }
            // when it was installed: its entry's time on the disk, in seconds
            p.when = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            p.icon = icon_file(&icon, dirs).and_then(|f| icon_name(&f)).unwrap_or_default();
            list.push(p);
        }
    }
    list.sort_by(|a, b| (&a.th, &a.id).cmp(&(&b.th, &b.id)));
    list.truncate(MOST);
    list
}

/// Whether program `t` (a path, or a name looked for in the PATH's folders) is here.
fn on_machine(t: &str) -> bool {
    if t.contains('/') {
        return Path::new(t).is_file();
    }
    ["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"].iter().any(|d| Path::new(d).join(t).is_file())
}

/// A key of the `[Desktop Entry]` group, its escapes read.
fn text_key(text: &str, key: &str) -> Option<String> {
    let mut inside = false;
    for l in text.lines() {
        let l = l.trim();
        if l.starts_with('[') {
            inside = l == "[Desktop Entry]";
        } else if inside && !l.starts_with('#') {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim_end() == key {
                    return Some(unescape(v.trim_start()));
                }
            }
        }
    }
    None
}

/// `\s`, `\n`, `\t`, `\r` and `\\` of a value.
fn unescape(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut it = v.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(o) => out.extend(['\\', o]),
            None => out.push('\\'),
        }
    }
    out
}

/// A name on one line, of a length a person can read.
fn one_line(s: &str) -> String {
    s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

/// An entry read: the program (its icon not found yet) and what it says its icon is. None when
/// it is no program to show: hidden, for another desktop, or broken.
fn entry(id: &str, text: &str) -> Option<(Program, String)> {
    let key = |k: &str| text_key(text, k);
    let yes = |k: &str| key(k).is_some_and(|v| v.trim() == "true");
    if key("Type").as_deref() != Some("Application") || yes("NoDisplay") || yes("Hidden") {
        return None;
    }
    let lists = |k: &str| key(k).map(|v| v.split(';').any(|d| d == "Phai"));
    if lists("OnlyShowIn") == Some(false) || lists("NotShowIn") == Some(true) {
        return None;
    }
    let name = one_line(&key("Name")?);
    let en = key("Name[en]").map(|n| one_line(&n)).filter(|n| !n.is_empty()).unwrap_or_else(|| name.clone());
    let th = key("Name[th]").map(|n| one_line(&n)).filter(|n| !n.is_empty()).unwrap_or(name);
    // "สตูดิโอไผ่ · Phai Studio": the desktop puts the two names together itself
    let th = th.strip_suffix(&format!(" · {en}")).map(str::to_string).unwrap_or(th);
    if th.is_empty() {
        return None;
    }
    let icon = key("Icon").unwrap_or_default();
    let mut argv = exec(&key("Exec")?, &icon, &th)?;
    if yes("Terminal") {
        argv.insert(0, "foot".into());
    }
    let kinds = key("Categories").unwrap_or_default();
    let has = |names: &[&str]| kinds.split(';').any(|k| names.contains(&k));
    let group = if has(&["Development"]) {
        3
    } else if has(&["Network"]) {
        0
    } else if has(&["Office", "TextEditor"]) {
        1
    } else if has(&["AudioVideo", "Audio", "Video", "Graphics"]) {
        2
    } else {
        3
    };
    let class = key("StartupWMClass").unwrap_or_default();
    let family = key("X-Phai-Universal").unwrap_or_default();
    let of_family = |k: &str| key(k).filter(|_| !family.is_empty()).unwrap_or_default();
    let windows = of_family("X-Phai-Windows").split(';').filter(|w| !w.is_empty()).take(8).map(one_line).collect();
    let (version, maker, size) = (one_line(&of_family("X-Phai-Version")), one_line(&of_family("X-Phai-Maker")), of_family("X-Phai-Size").parse().unwrap_or(0));
    Some((Program { id: id.to_string(), th, en, icon: String::new(), argv, class, group, when: 0, family, windows, version, maker, size }, icon))
}

/// `Exec`'s program and arguments: quoted ones unquoted, the field codes for files and addresses
/// left out (it is opened with none), `%i`, `%c` and `%%` filled in. None when it is broken.
fn exec(line: &str, icon: &str, name: &str) -> Option<Vec<String>> {
    let mut argv = Vec::new();
    let mut it = line.chars().peekable();
    loop {
        while it.next_if(|c| c.is_whitespace()).is_some() {}
        if it.peek().is_none() {
            break;
        }
        let (mut arg, mut quoted, mut any, mut code) = (String::new(), false, false, false);
        loop {
            match it.next() {
                None if quoted => return None,
                None => break,
                Some('"') => {
                    quoted = !quoted;
                    any = true;
                }
                Some('\\') if quoted => arg.push(it.next()?),
                Some(c) if c.is_whitespace() && !quoted => break,
                Some('%') => match it.next()? {
                    '%' => arg.push('%'),
                    'c' => arg.push_str(name),
                    'i' => {
                        if !icon.is_empty() {
                            argv.push("--icon".to_string());
                            arg.push_str(icon);
                        }
                        code = true;
                    }
                    _ => code = true,
                },
                Some('\0') => return None,
                Some(c) => arg.push(c),
            }
        }
        if !arg.is_empty() || (any && !code) {
            argv.push(arg);
        }
    }
    argv.first().is_some_and(|p| !p.is_empty()).then_some(argv)
}

/// The file of icon `name` (a path, or a name in the hicolor theme or pixmaps), the size nearest
/// above what the dock draws at 200 % first.
fn icon_file(name: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    if name.starts_with('/') {
        return Some(PathBuf::from(name)).filter(|p| p.is_file());
    }
    if name.is_empty() || name.contains('/') {
        return None;
    }
    // some entries give the file's ending too
    let name = name.strip_suffix(".png").or_else(|| name.strip_suffix(".svg")).unwrap_or(name);
    const SIZES: [&str; 8] = ["128x128", "192x192", "256x256", "512x512", "96x96", "64x64", "48x48", "32x32"];
    for d in dirs {
        let found = SIZES
            .iter()
            .map(|s| d.join(format!("icons/hicolor/{s}/apps/{name}.png")))
            .chain([d.join(format!("icons/hicolor/scalable/apps/{name}.svg")), d.join(format!("pixmaps/{name}.png"))])
            .find(|p| p.is_file());
        if found.is_some() {
            return found;
        }
    }
    None
}

/// The icon's name for `crate::app_icon`, when it can be drawn (looked at once for each file as it is).
fn icon_name(file: &Path) -> Option<String> {
    static DRAWN: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
    let changed = std::fs::metadata(file).ok()?.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let name = format!("{ICON}{changed}:{}", file.to_str()?);
    let mut kept = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    let kept = kept.get_or_insert_with(HashMap::new);
    if kept.len() > 4 * MOST {
        kept.clear();
    }
    let ok = *kept.entry(name.clone()).or_insert_with(|| icon(&name, 48).is_some());
    ok.then_some(name)
}

/// The picture of an icon named `app:CHANGED:/path` at `px`, whole in a square: premultiplied ARGB.
pub fn icon(name: &str, px: usize) -> Option<(Vec<u32>, usize, usize)> {
    let path = name.strip_prefix(ICON)?.split_once(':')?.1;
    if px == 0 {
        return None;
    }
    let bytes = read_plain(Path::new(path), ICON_MAX)?;
    if path.ends_with(".svg") {
        let svg = String::from_utf8(bytes).ok()?;
        let i = phai_icon::read(&svg, phai_icon::Kind::Mark).or_else(|_| phai_icon::read(&svg, phai_icon::Kind::Logo)).ok()?;
        let img = phai_icon::draw::draw(&i, px, px, (255, 255, 255));
        return Some((crate::premultiplied(&img.rgba), px, px));
    }
    let img = phai_image::decode_with(&bytes, &phai_image::Limits { pixels: 2048 * 2048, ..Default::default() }).ok()?;
    if img.width == 0 || img.height == 0 {
        return None;
    }
    let most = img.width.max(img.height);
    let side = |n: usize| (n * px / most).max(1);
    let (w, h) = (side(img.width), side(img.height));
    let small = crate::scale_rgba(&img.rgba, img.width, img.height, w, h);
    let mut out = vec![0; px * px];
    for (y, row) in small.chunks_exact(w).enumerate() {
        let at = ((px - h) / 2 + y) * px + (px - w) / 2;
        out[at..at + w].copy_from_slice(row);
    }
    Some((out, px, px))
}

/// A plain file's bytes, when it has at most `most`. A pipe or a device put in its place is not
/// waited on: it is opened without blocking and looked at before it is read.
fn read_plain(path: &Path, most: u64) -> Option<Vec<u8>> {
    use std::io::Read;
    let mut how = std::fs::OpenOptions::new();
    how.read(true);
    #[cfg(target_os = "linux")]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut how, 0o4000); // O_NONBLOCK
    let f = how.open(path).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    let mut b = Vec::new();
    f.take(most + 1).read_to_end(&mut b).ok()?;
    (b.len() as u64 <= most).then_some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_moved_is_told() {
        assert_eq!(moved("/home/a/เอกสาร/งาน.svg\n").unwrap(), "ย้าย งาน.svg ไปไว้ใน เอกสาร แล้ว");
        assert_eq!(moved("/home/a/Documents/a\n/home/a/Documents/b\n").unwrap(), "ย้ายไฟล์ที่บันทึกไว้ไปไว้ใน Documents แล้ว");
        assert_eq!((moved(""), moved("phai-universal: no\n")), (None, None));
    }

    const STUDIO: &str = "[Desktop Entry]\nType=Application\nVersion=1.0\nName=สตูดิโอไผ่ · Phai Studio\nName[th]=สตูดิโอไผ่ · Phai Studio\nName[en]=Phai Studio\nExec=\"/usr/local/bin/phai-studio\" %F\nIcon=phai-studio\nTerminal=false\nCategories=Development;IDE;\n";

    #[test]
    fn phai_studio_s_entry() {
        let (p, icon) = entry("phai-studio", STUDIO).unwrap();
        assert_eq!((p.th.as_str(), p.en.as_str()), ("สตูดิโอไผ่", "Phai Studio"));
        assert_eq!(p.argv, ["/usr/local/bin/phai-studio"]);
        assert_eq!((p.cmd().as_str(), icon.as_str(), p.group), ("app phai-studio", "phai-studio", 3));
    }

    #[test]
    fn what_is_not_shown() {
        for more in ["NoDisplay=true", "Hidden=true", "OnlyShowIn=XFCE;", "NotShowIn=GNOME;Phai;"] {
            assert!(entry("a", &format!("{STUDIO}{more}\n")).is_none(), "{more}");
        }
        assert!(entry("a", &format!("{STUDIO}OnlyShowIn=GNOME;Phai;\n")).is_some());
        // another group's keys are not the program's
        let (p, _) = entry("a", &format!("{STUDIO}[Desktop Action new]\nName=New\nNoDisplay=true\nExec=other\n")).unwrap();
        assert_eq!(p.argv, ["/usr/local/bin/phai-studio"]);
        for broken in ["", "[Desktop Entry]", "Name=a\nExec=b\nType=Application", "[Desktop Entry]\nType=Application\nName=a", "[Desktop Entry]\nType=Link\nName=a\nExec=b", "[Desktop Entry]\nType=Application\nName=\nExec=b", "[Desktop Entry]\nType=Application\nName=a\nExec=\"b"] {
            assert!(entry("a", broken).is_none(), "{broken:?}");
        }
    }

    #[test]
    fn exec_lines() {
        let x = |s: &str| exec(s, "pic", "ชื่อ");
        let v = |a: &[&str]| Some(a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(x("mpv --a=b -- %U"), v(&["mpv", "--a=b", "--"]));
        assert_eq!(x(r#""/opt/my app/run" "a \"b\" \\ \$c" 100%%"#), v(&["/opt/my app/run", r#"a "b" \ $c"#, "100%"]));
        assert_eq!(x("a %i %c \"\""), v(&["a", "--icon", "pic", "ชื่อ", ""]));
        assert_eq!((x(""), x("  "), x("\"a"), x("a %"), x("%f")), (None, None, None, None, None));
        let (p, _) = entry("t", "[Desktop Entry]\nType=Application\nName=htop\nExec=htop\nTerminal=true\n").unwrap();
        assert_eq!(p.argv, ["foot", "htop"]);
    }

    #[test]
    fn whose_a_window_is() {
        // one of another family: any of the names its windows may give is its own, its command is not
        let text = "[Desktop Entry]\nType=Application\nName=GIMP\nExec=/usr/local/bin/phai-universal open gimp 0 %F\nStartupWMClass=gimp-3.0\nX-Phai-Windows=gimp-3.0;gimp;\nX-Phai-Universal=gimp\nX-Phai-Version=3.0\nX-Phai-Maker=Debian 13\nX-Phai-Size=77\n";
        let (g, _) = entry("phai-universal.gimp.0", text).unwrap();
        assert_eq!((&g.family[..], &g.version[..], &g.maker[..], g.size, g.windows.len()), ("gimp", "3.0", "Debian 13", 77, 2));
        assert_eq!(g.argv, ["/usr/local/bin/phai-universal", "open", "gimp", "0"]);
        let all = [g];
        assert!(owner(&all, "gimp").is_some() && owner(&all, "GIMP-3.0").is_some() && owner(&all, "phai-universal").is_none());
        assert_eq!(entry("x", &text.replace("X-Phai-Universal=gimp\n", "")).unwrap().0.size, 0, "only one of those says so");
        // by who opened it, whatever its windows are called
        let own = Program { id: "org.phai.Files".into(), ..Program::default() };
        let is = |e: &[u8]| of_these(&[all[0].clone(), own.clone()], e);
        assert_eq!(is(b"A=1\0PHAI_PROGRAM=phai-universal.gimp.0\0B=2").as_deref(), Some("phai-universal.gimp.0"));
        for no in [&b""[..], b"PHAI_PROGRAM=", b"PHAI_PROGRAM=org.phai.Files\0", b"PHAI_PROGRAM=phai-universal.gimp.1", b"PHAI_PROGRAM=\xFF\xFE", b"XPHAI_PROGRAM=phai-universal.gimp.0"] {
            assert_eq!(is(no), None);
        }
        let p = |id: &str, file: &str, class: &str| Program { id: id.into(), argv: vec![file.into()], class: class.into(), ..Program::default() };
        let list = [p("web-1", "/usr/bin/phai-browser", "Phai.WebApp.1"), p("web-2", "/usr/bin/phai-browser", "Phai.WebApp.2"), p("org.phai.Browser", "/usr/bin/phai-browser", ""), p("phai-studio", "/usr/local/bin/phai-studio", "")];
        let id = |a: &str| owner(&list, a).map(|p| p.id.as_str());
        assert_eq!(id("Phai.WebApp.2"), Some("web-2"));
        assert_eq!(id("phai-browser"), Some("org.phai.Browser"), "not a web app of its");
        assert_eq!((id("Phai-Studio"), id("phai"), id("")), (Some("phai-studio"), None, None));
    }

    /// Folders as on a machine: the person's entry wins, Phai's own and the CD's are left out, an icon
    /// is found by name and drawn whole, a broken or huge one leaves the program without.
    #[test]
    fn a_machine_s_folders() {
        let root = std::env::temp_dir().join(format!("phai-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, usr) = (root.join("home"), root.join("usr"));
        let icons = usr.join("icons/hicolor/256x256/apps");
        for d in [home.join("applications"), usr.join("applications"), icons.clone()] {
            std::fs::create_dir_all(d).unwrap();
        }
        let app = |d: &Path, id: &str, name: &str, icon: &str| std::fs::write(d.join(format!("applications/{id}.desktop")), format!("[Desktop Entry]\nType=Application\nName={name}\nExec={id}\nIcon={icon}\n")).unwrap();
        app(&usr, "wide", "Wide", "wide");
        app(&usr, "broken", "Broken", "broken");
        app(&usr, "thunar", "Thunar", "");
        app(&usr, "mpv", "mpv", "");
        app(&usr, "phai-notes", "Phai's own", "");
        app(&usr, "same", "The machine's", "");
        app(&home, "same", "Mine", "../../etc/passwd");
        std::fs::create_dir(usr.join("applications/folder.desktop")).unwrap();
        std::fs::write(usr.join("applications/huge.desktop"), vec![b'#'; ENTRY_MAX as usize + 1]).unwrap();
        // 200 x 100, red
        let red: Vec<u8> = [255u8, 0, 0, 255].repeat(200 * 100);
        std::fs::write(icons.join("wide.png"), phai_image::png::encode(&phai_image::Image { width: 200, height: 100, rgba: red })).unwrap();
        std::fs::write(icons.join("broken.png"), b"\x89PNG\r\n\x1a\nno").unwrap();
        let dirs = [home, usr];
        let list = scan(&dirs, |id| id == "phai-notes");
        let shown: Vec<(&str, bool)> = list.iter().map(|p| (p.th.as_str(), p.icon.is_empty())).collect();
        assert_eq!(shown, [("Broken", true), ("Mine", true), ("Wide", false)]);
        let (px, w, h) = crate::app_icon(&list[2].icon, 40).unwrap();
        assert_eq!((w, h, px.len()), (40, 40, 1600));
        assert_eq!((px[5 * 40 + 20], px[20 * 40 + 1], px[20 * 40 + 38]), (0, 0xFFFF_0000, 0xFFFF_0000), "whole, in the middle, no badge");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
