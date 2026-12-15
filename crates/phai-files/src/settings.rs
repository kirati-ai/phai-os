//! ไฟล์'s settings (ตัวเลือก, as Explorer's Folder Options): kept in `~/.config/phai-files/settings`,
//! a `name=value` a line, read when the window opens and again when the file changes (the
//! options window writes it; every ไฟล์ window open takes the change). A line it does not know is
//! kept as it is; a value it cannot read is the default.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The view (the View menu's ids: v_l, v_details...), for every folder.
    pub view: String,
    /// Sorted by (name, date, kind, size) and from the largest.
    pub sort: String,
    pub desc: bool,
    /// Hidden files and folders shown.
    pub hidden: bool,
    /// Icons only, never a picture's small copy.
    pub icons_only: bool,
    /// The details pane open when a window opens.
    pub pane: bool,
    /// The full path in the window's title.
    pub full_path: bool,
    /// Asked before something goes to the trash.
    pub ask_trash: bool,
    /// One click opens (a folder, a file), as a link does.
    pub single_click: bool,
    /// The details view's columns after ชื่อ, in order ([`crate::files::COLUMNS`]' keys), as the right
    /// button on the header chose them (Explorer's).
    pub columns: Vec<String>,
    /// Lines of the file not known here, kept.
    pub other: Vec<String>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { view: "v_l".into(), sort: "name".into(), desc: false, hidden: false, icons_only: false, pane: false, full_path: false, ask_trash: false, single_click: false, columns: DEFAULT_COLUMNS.iter().map(|c| c.to_string()).collect(), other: vec![] }
    }
}

/// The details view's columns when none were chosen: Explorer's.
pub const DEFAULT_COLUMNS: [&str; 3] = ["date", "kind", "size"];

/// Where the settings are kept for the person whose home is `home`.
pub fn file(home: &Path) -> PathBuf {
    home.join(".config/phai-files/settings")
}

impl Settings {
    /// The settings in a file's words.
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        let yes = |v: &str| matches!(v.trim(), "1" | "yes" | "true");
        for line in text.lines() {
            // its own heading is written again each time
            if line.starts_with("# ไฟล์") {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                if !line.trim().is_empty() {
                    s.other.push(line.to_string());
                }
                continue;
            };
            let v = v.trim();
            match k.trim() {
                "view" if crate::files::VIEWS.iter().any(|(id, _)| *id == v) => s.view = v.into(),
                "sort" if ["name", "date", "kind", "size", "made", "owner", "rights"].contains(&v) => s.sort = v.into(),
                // known columns once each, in the order written (none at all is ชื่อ alone)
                "columns" => {
                    let mut cols: Vec<String> = vec![];
                    for c in v.split(',').map(str::trim).filter(|c| crate::files::COLUMNS.iter().any(|k| k.0 == *c)) {
                        if !cols.iter().any(|x| x == c) {
                            cols.push(c.to_string());
                        }
                    }
                    s.columns = cols;
                }
                "desc" => s.desc = yes(v),
                "hidden" => s.hidden = yes(v),
                "icons_only" => s.icons_only = yes(v),
                "pane" => s.pane = yes(v),
                "full_path" => s.full_path = yes(v),
                "ask_trash" => s.ask_trash = yes(v),
                "single_click" => s.single_click = yes(v),
                "view" | "sort" => {}
                _ => s.other.push(line.to_string()),
            }
        }
        s
    }

    /// The settings as the file's words.
    pub fn words(&self) -> String {
        let b = |v: bool| if v { "1" } else { "0" };
        let mut out = format!(
            "# ไฟล์ (phai-files): its settings, as ตัวเลือก writes them\nview={}\nsort={}\ndesc={}\nhidden={}\nicons_only={}\npane={}\nfull_path={}\nask_trash={}\nsingle_click={}\n",
            self.view,
            self.sort,
            b(self.desc),
            b(self.hidden),
            b(self.icons_only),
            b(self.pane),
            b(self.full_path),
            b(self.ask_trash),
            b(self.single_click)
        );
        out.push_str(&format!("columns={}\n", self.columns.join(",")));
        for l in &self.other {
            out.push_str(l);
            out.push('\n');
        }
        out
    }

    /// The settings of the person whose home is `home` (the defaults when there are none).
    pub fn load(home: &Path) -> Settings {
        std::fs::read_to_string(file(home)).map(|t| Settings::parse(&t)).unwrap_or_default()
    }

    /// Written whole (through a file beside it, renamed, so a reader never sees half).
    pub fn save(&self, home: &Path) -> std::io::Result<()> {
        let f = file(home);
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        let part = f.with_extension("part");
        std::fs::write(&part, self.words())?;
        std::fs::rename(&part, &f)
    }

    /// When the file was last written (to see another window's change).
    pub fn time(home: &Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(file(home)).and_then(|m| m.modified()).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_and_written_back() {
        let s = Settings::parse("view=v_details\nsort=size\ndesc=1\nhidden=yes\nnot_mine=7\nview=nonsense\n");
        assert_eq!((s.view.as_str(), s.sort.as_str(), s.desc, s.hidden), ("v_details", "size", true, true), "a value it cannot read leaves the one before");
        assert_eq!(s.other, vec!["not_mine=7"]);
        let again = Settings::parse(&s.words());
        assert_eq!(again, s, "written and read back the same");
        assert_eq!(Settings::parse(""), Settings::default());
        let home = std::env::temp_dir().join(format!("phai-files-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        assert_eq!(Settings::load(&home), Settings::default(), "no file: the defaults");
        s.save(&home).unwrap();
        assert_eq!(Settings::load(&home), s);
        assert!(Settings::time(&home).is_some());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
