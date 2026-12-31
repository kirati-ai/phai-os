//! Programs of other families that were tried on Phai OS, whole, by hand or by script, and how far each works (blueprint 2.9: ใช้ได้, บางส่วน, ยังไม่ได้).
//! Only what was seen is written here; the runs are in docs/results/.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Works,
    /// Works but for what is said.
    Partly(&'static str),
    NotYet(&'static str),
}

impl Level {
    pub fn thai(self) -> String {
        match self {
            Level::Works => "ลองบนไผ่แล้ว ใช้ได้".into(),
            Level::Partly(w) => format!("ลองบนไผ่แล้ว ใช้ได้บางส่วน: {w}"),
            Level::NotYet(w) => format!("ลองบนไผ่แล้ว ยังใช้ไม่ได้: {w}"),
        }
    }
}

/// By package, of Debian's.
pub const TRIED: &[(&str, Level)] = &[
    ("abiword", Level::Works),
    ("aisleriot", Level::Works),
    ("drawing", Level::Works),
    ("eog", Level::Works),
    ("evince", Level::Works),
    ("galculator", Level::Works),
    ("geany", Level::Works),
    ("gnome-mines", Level::Works),
    ("gnumeric", Level::Works),
    ("gthumb", Level::Works),
    ("inkscape", Level::Works),
    ("kcalc", Level::Works),
    ("mousepad", Level::Works),
    ("mpv", Level::Partly("ยังไม่มีเสียง")),
    ("nano", Level::Works),
    ("okular", Level::Works),
    ("scribus", Level::NotYet("ต้องใช้จอแบบ X11")),
    ("xournalpp", Level::Works),
];

/// The same of openSUSE's.
pub const TRIED_OPENSUSE: &[(&str, Level)] = &[("gnome-mines", Level::Works), ("kcalc", Level::Works), ("mousepad", Level::Works)];

/// And of Ubuntu's.
pub const TRIED_UBUNTU: &[(&str, Level)] = &[("featherpad", Level::Works), ("gimp", Level::Works), ("gnome-chess", Level::Works), ("kolourpaint", Level::Works)];

pub fn of(family: &str, package: &str) -> Option<Level> {
    let list = match family {
        "debian" => TRIED,
        "opensuse" => TRIED_OPENSUSE,
        "ubuntu" => TRIED_UBUNTU,
        _ => &[],
    };
    list.iter().find(|t| t.0 == package).map(|t| t.1)
}
