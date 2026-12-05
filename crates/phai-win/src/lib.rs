//! `phai-win`: Windows programs on Phai Desktop as a person expects them (docs/blueprint.md 2.9,
//! ว1): a double-click on a .exe asks in Thai, with the program's own name and icon, whether to
//! install it; each program lives in a box of its own (its own Wine prefix: its own C: and
//! registry); it then shows in the menu with its own icon; removing it takes the whole box away.
//! Wine runs underneath (Alpine's, LGPL, a program of its own) and never shows itself.
//!
//! Here, on text and bytes and tested anywhere: [`pe`] (name and icon from the file), the box's
//! name, the app list's format, telling an installer from a program that just runs, and reading
//! the menu entries Wine writes when an installer makes shortcuts.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod pe;
pub mod wall;

/// Where the boxes and the app list live, under the person's home.
pub const BOXES: &str = ".local/share/phai-win/boxes";
pub const APPS: &str = ".local/share/phai-win/apps";

/// A box's name from the program's: lower case letters, digits and '-', at most 40.
pub fn box_id(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
        if s.len() >= 40 {
            break;
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() {
        "program".into()
    } else {
        s
    }
}

/// An installer, as opposed to a program that runs where it is: an .msi, or a name or
/// description that says so. (A person can still choose "เปิดเลย" either way.)
pub fn is_installer(file_name: &str, info: Option<&pe::Info>) -> bool {
    let f = file_name.to_ascii_lowercase();
    if f.ends_with(".msi") {
        return true;
    }
    let words = ["setup", "install", "installer", "ติดตั้ง"];
    let says = |s: &str| {
        let s = s.to_lowercase();
        words.iter().any(|w| s.contains(w))
    };
    says(&f) || info.is_some_and(|i| i.description.as_deref().is_some_and(says) || i.product.as_deref().is_some_and(says))
}

/// The name a person sees: the product's, written as the product writes it when the file's own
/// name is in it (putty.exe in "PuTTY suite": "PuTTY"); else a short description that is not
/// about installing ("7-Zip Installer" is not the program's name); else the product; else the
/// file's name.
pub fn display_name(file: &str, info: Option<&pe::Info>) -> String {
    let base = file.rsplit(['/', '\\']).next().unwrap_or(file);
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base).to_string();
    let installing = |s: &str| {
        let s = s.to_lowercase();
        ["setup", "install", "ติดตั้ง"].iter().any(|w| s.contains(w))
    };
    if let Some(i) = info {
        if let Some(p) = &i.product {
            if let Some(at) = p.to_lowercase().find(&stem.to_lowercase()) {
                if p.is_char_boundary(at) && p.is_char_boundary(at + stem.len()) {
                    return p[at..at + stem.len()].to_string();
                }
            }
        }
        if let Some(d) = i.description.as_deref().map(str::trim).filter(|d| !d.is_empty() && d.chars().count() <= 40 && !installing(d)) {
            return d.to_string();
        }
        if let Some(p) = i.product.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            return p.to_string();
        }
        if let Some(d) = i.description.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
            return d.to_string();
        }
    }
    stem
}

/// One installed program in the menu: a file in APPS, `key=value` lines.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    pub id: String,
    pub name: String,
    /// The box it is in.
    pub boxed: String,
    /// The Windows program, as a path inside the box (C:\...), or a Linux path.
    pub exe: String,
    /// Its icon as a PNG, when it had one.
    pub icon: Option<String>,
}

impl App {
    pub fn to_text(&self) -> String {
        let mut s = format!("name={}\nbox={}\nexe={}\n", self.name, self.boxed, self.exe);
        if let Some(i) = &self.icon {
            s.push_str(&format!("icon={i}\n"));
        }
        s
    }

    pub fn parse(id: &str, text: &str) -> Option<App> {
        let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}=")).map(str::to_string));
        Some(App { id: id.into(), name: get("name")?, boxed: get("box")?, exe: get("exe")?, icon: get("icon").filter(|s| !s.is_empty()) })
    }
}

/// A shortcut Wine made (winemenubuilder: a .desktop file whose Exec runs `wine` with
/// WINEPREFIX set, and an Icon): (name, the prefix, the program, the icon's name).
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub name: String,
    pub prefix: String,
    pub target: String,
    pub icon: Option<String>,
}

/// A value of type string in a .desktop file, unescaped (Desktop Entry Specification 1.5,
/// "Possible value types": `\s`, `\n`, `\t`, `\r`, `\\`).
pub fn desktop_string(v: &str) -> String {
    let mut out = String::new();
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
            Some(o) => {
                if o != '\\' {
                    out.push('\\');
                }
                out.push(o)
            }
            None => out.push('\\'),
        }
    }
    out
}

/// An Exec value (already unescaped as a string) split into its arguments, as the Desktop Entry
/// Specification's "The Exec key" quotes them: a double-quoted part may hold spaces, and in it
/// a backslash escapes `"`, `` ` ``, `$` and `\`. Outside quotes a backslash escapes the next
/// character (older Wine wrote `C:\\users\\...` and `\ ` that way). Quotes may start inside an
/// argument (`WINEPREFIX="/home/..."`).
pub fn exec_args(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut started = false;
    let mut quoted = false;
    let mut it = exec.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            '\\' if quoted => match it.peek() {
                Some('"' | '`' | '$' | '\\') => cur.push(it.next().unwrap_or('\\')),
                _ => cur.push('\\'),
            },
            '\\' => {
                cur.push(it.next().unwrap_or('\\'));
                started = true;
            }
            ' ' | '\t' if !quoted => {
                if started || !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
                started = false;
            }
            _ => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started || !cur.is_empty() {
        args.push(cur);
    }
    args
}

/// Reads one such .desktop file; None for anything else.
pub fn read_shortcut(text: &str) -> Option<Shortcut> {
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}=")).map(desktop_string));
    let name = get("Name")?;
    let args = exec_args(&get("Exec")?);
    let prefix = args.iter().find_map(|a| a.strip_prefix("WINEPREFIX="))?.to_string();
    // the command `wine` (or /usr/bin/wine64), not an assignment such as WINEPREFIX=.../wine
    let wine = args.iter().position(|a| !a.contains('=') && matches!(a.rsplit('/').next(), Some("wine" | "wine64")))?;
    let mut rest = args[wine + 1..].iter().peekable();
    // `wine start /unix FILE` or `wine start /ProgIDOpen ...`: the target is after the options
    if rest.peek().is_some_and(|a| a.eq_ignore_ascii_case("start")) {
        rest.next();
        while rest.peek().is_some_and(|a| a.starts_with('/') && a.len() < 16 && !a[1..].contains('/')) {
            rest.next();
        }
    }
    let target = rest.next()?.clone();
    Some(Shortcut { name, prefix, target, icon: get("Icon") })
}

/// Whether a shortcut from an installer belongs in the menu: not its uninstaller, help, readme
/// or web page (one program, one entry).
pub fn for_the_menu(name: &str) -> bool {
    let n = name.to_lowercase();
    !["uninstall", "help", "readme", "read me", "website", "web site", "homepage", "license", "manual", "documentation", "ถอน"].iter().any(|w| n.contains(w))
}

#[cfg(test)]
mod tests;
