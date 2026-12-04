//! `phai-win`: Windows programs on Phai Desktop as a person expects them (docs/blueprint.md 2.9,
//! ว1): a double-click on a .exe asks in Thai, with the program's own name and icon, whether to
//! install it; each program lives in a box of its own (its own Wine prefix: its own C: and
//! registry); it then shows in the menu with its own icon; removing it takes the whole box away.
//! Wine runs underneath (Alpine's, LGPL, a program of its own) and never shows itself.
//!
//! Here, on text and bytes and tested anywhere: [`pe`] (name and icon from the file), the box's
//! name, the app list's format, telling an installer from a program that just runs, and reading
//! the menu entries Wine writes when an installer makes shortcuts.

pub mod pe;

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
/// `WINEPREFIX="..."`, and an Icon): (name, the prefix, the program, the icon's name).
#[derive(Debug, Clone, PartialEq)]
pub struct Shortcut {
    pub name: String,
    pub prefix: String,
    pub target: String,
    pub icon: Option<String>,
}

/// Reads one such .desktop file; None for anything else.
pub fn read_shortcut(text: &str) -> Option<Shortcut> {
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{k}=")).map(str::to_string));
    let name = get("Name")?;
    let exec = get("Exec")?;
    let p = exec.find("WINEPREFIX=\"")? + "WINEPREFIX=\"".len();
    let prefix = exec[p..].split('"').next()?.to_string();
    // what follows `wine ` (or `start /unix`): the target, with Wine's own escaping
    let after = exec.split_once(" wine ").map(|(_, t)| t).or_else(|| exec.split_once("wine ").map(|(_, t)| t))?;
    let target = after.trim().trim_start_matches("start /unix ").replace("\\\\ ", " ").replace("\\ ", " ").replace("\\\\", "\\");
    Some(Shortcut { name, prefix, target, icon: get("Icon") })
}

#[cfg(test)]
mod tests;
