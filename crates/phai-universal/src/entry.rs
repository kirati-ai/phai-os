//! A program's desktop entry (freedesktop.org's Desktop Entry Specification 1.5) out of its package, and the one written for the person's desktop, which starts
//! it through `phai-universal open`. What the package says is data: only its names, picture, kinds and command line are taken.

use crate::catalogue::plain;

/// One way to open an installed program.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Entry {
    /// Its file's name in the package, without `.desktop`.
    pub id: String,
    pub name: String,
    pub thai: String,
    /// The program and its arguments; `%f` where files go.
    pub argv: Vec<String>,
    pub icon: String,
    pub terminal: bool,
    /// The names its windows may give themselves.
    pub windows: Vec<String>,
    pub kinds: String,
    pub files: String,
}

fn key<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut inside = false;
    for l in text.lines().map(str::trim) {
        if l.starts_with('[') {
            inside = l == "[Desktop Entry]";
        } else if inside {
            if let Some((_, v)) = l.split_once('=').filter(|(k, _)| k.trim_end() == name) {
                return Some(v.trim_start());
            }
        }
    }
    None
}

/// `Exec`'s words (its chapter "The Exec key"): None when it is broken.
fn words(line: &str) -> Option<Vec<String>> {
    // the value's own escapes first, then the quotes'
    let line = line.replace("\\\\", "\\");
    let (mut argv, mut it) = (vec![], line.chars().peekable());
    loop {
        while it.next_if(|c| c.is_whitespace()).is_some() {}
        if it.peek().is_none() {
            return (!argv.is_empty()).then_some(argv);
        }
        let (mut arg, mut quoted, mut any) = (String::new(), false, false);
        loop {
            match it.next() {
                None if quoted => return None,
                None => break,
                Some('"') => (quoted, any) = (!quoted, true),
                Some('\\') if quoted => arg.push(it.next()?),
                Some(c) if c.is_whitespace() && !quoted => break,
                Some('%') if !quoted => match it.next()? {
                    '%' => arg.push('%'),
                    'f' | 'F' | 'u' | 'U' => arg.push_str(FILES),
                    // %i, %c, %k and those no longer used
                    _ => {}
                },
                Some(c) if c.is_control() => return None,
                Some(c) => arg.push(c),
            }
        }
        if any || !arg.is_empty() {
            argv.push(arg);
        }
    }
}

/// Where the files a person opens go.
pub const FILES: &str = "%f";

/// The entry of file `id`.desktop; None when it is no program a person opens.
pub fn read(id: &str, text: &str) -> Option<Entry> {
    let yes = |k: &str| key(text, k) == Some("true");
    if key(text, "Type") != Some("Application") || yes("NoDisplay") || yes("Hidden") {
        return None;
    }
    // for one desktop only, and not one of its kind
    if key(text, "OnlyShowIn").is_some() {
        return None;
    }
    let mut argv = words(key(text, "Exec")?)?;
    // `env NAME=VALUE program`: the room's environment is the room's
    if argv[0] == "env" || argv[0] == "/usr/bin/env" {
        let n = argv.iter().skip(1).take_while(|a| a.contains('=')).count();
        argv.drain(..=n);
    }
    let program = argv.first().filter(|p| !p.is_empty() && !p.contains(FILES))?.rsplit('/').next().unwrap_or("").to_owned();
    let name = plain(key(text, "Name")?, 120);
    let mut windows: Vec<String> = vec![];
    for s in [key(text, "StartupWMClass").unwrap_or(""), id, &program].map(|s| plain(s, 200)) {
        if !s.is_empty() && !s.contains(';') && !windows.contains(&s) {
            windows.push(s);
        }
    }
    Some(Entry {
        id: id.into(),
        thai: key(text, "Name[th]").map(|t| plain(t, 120)).unwrap_or_default(),
        argv,
        icon: key(text, "Icon").unwrap_or("").into(),
        terminal: yes("Terminal"),
        windows,
        kinds: plain(key(text, "Categories").unwrap_or(""), 500),
        files: plain(key(text, "MimeType").unwrap_or(""), 4000),
        name,
    })
    .filter(|e| !e.name.is_empty())
}

/// A name or a path as an entry's value.
fn escaped(s: &str) -> String {
    s.replace('\\', "\\\\")
}

/// The entry for the person's desktop: program `box_name`'s way number `n`. `icon`: the picture's own file.
pub fn write(e: &Entry, box_name: &str, n: usize, icon: &str, (version, maker, size): (&str, &str, u64)) -> String {
    let mut out = format!("[Desktop Entry]\nType=Application\nName={}\n", escaped(&e.name));
    if !e.thai.is_empty() {
        out += &format!("Name[th]={}\n", escaped(&e.thai));
    }
    out += &format!("Exec={COMMAND} open {box_name} {n}{}\nTryExec={COMMAND}\n", if e.argv.iter().any(|a| a.contains(FILES)) { " %F" } else { "" });
    if !icon.is_empty() {
        out += &format!("Icon={}\n", escaped(icon));
    }
    if e.terminal {
        out += "Terminal=true\n";
    }
    if !e.kinds.is_empty() {
        out += &format!("Categories={}\n", e.kinds);
    }
    if !e.files.is_empty() {
        out += &format!("MimeType={}\n", e.files);
    }
    out + &format!("StartupWMClass={}\nX-Phai-Windows={}\nX-Phai-Universal={box_name}\nX-Phai-Version={version}\nX-Phai-Maker={maker}\nX-Phai-Size={size}\n", e.windows[0], e.windows.join(";"))
}

/// What opens them, on a Phai machine.
pub const COMMAND: &str = "/usr/local/bin/phai-universal";

/// The command line with `files` in their place: at the end where it has none.
pub fn line(argv: &[String], files: &[String]) -> Vec<String> {
    let mut out = vec![];
    for a in argv {
        if a == FILES {
            out.extend(files.iter().cloned());
        } else if a.contains(FILES) {
            out.push(a.replace(FILES, files.first().map_or("", |f| f)));
        } else {
            out.push(a.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIMP: &str = "[Desktop Entry]\nVersion=1.0\nType=Application\nName=GNU Image Manipulation Program\nName[th]=โปรแกรมภาพ\nExec=gimp-3.0 %U\nTryExec=gimp-3.0\nIcon=gimp\nCategories=Graphics;GTK;\nMimeType=image/png;\nStartupWMClass=gimp-3.0\n\n[Desktop Action x]\nExec=evil\n";

    #[test]
    fn an_entry_and_the_one_written_of_it() {
        let e = read("gimp", GIMP).unwrap();
        assert_eq!((&e.argv, &e.windows), (&vec!["gimp-3.0".to_owned(), "%f".into()], &vec!["gimp-3.0".to_owned(), "gimp".into()]));
        let w = write(&e, "gimp", 0, "/home/a b/icons/gimp.png", ("3.0", "Debian 13", 5));
        assert!(w.contains("\nName[th]=โปรแกรมภาพ\n") && w.contains("\nExec=/usr/local/bin/phai-universal open gimp 0 %F\n") && w.contains("\nIcon=/home/a b/icons/gimp.png\n"), "{w}");
        assert!(!w.contains("evil"));
        assert_eq!(line(&e.argv, &["/a b.png".into()]), ["gimp-3.0", "/a b.png"]);
        assert_eq!(line(&e.argv, &[]), ["gimp-3.0"]);
    }

    #[test]
    fn what_is_no_program_to_show() {
        for bad in ["Type=Link", "NoDisplay=true", "OnlyShowIn=GNOME;", "Hidden=true"] {
            assert_eq!(read("x", &format!("[Desktop Entry]\n{bad}\nType=Application\nName=X\nExec=x\n")), None, "{bad}");
        }
        for bad in ["", "Exec=\"x", "Exec=", "Exec=%f", "Exec=env A=b"] {
            assert_eq!(read("x", &format!("[Desktop Entry]\nType=Application\nName=X\n{bad}\n")), None, "{bad}");
        }
        let e = read("x", "[Desktop Entry]\nType=Application\nName=X\\nExec=evil\nExec=env A=b C=d \"my prog\" --a=%f \"x \\\\\"y\" 50%%\n").unwrap();
        assert_eq!(e.argv, ["my prog", "--a=%f", "x \"y", "50%"]);
        assert_eq!(line(&e.argv, &["f".into()])[1], "--a=f");
        assert_eq!(write(&e, "x", 0, "", ("1", "", 0)).lines().filter(|l| l.starts_with("Exec=")).count(), 1);
    }
}
