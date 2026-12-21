//! Theme packs and Phai's gallery (docs/theme-plan.md 6). A pack is a folder: `theme.css`, and
//! `theme.toml` saying what it is (name, its Thai name, what it is for, who made it, its version,
//! its licence, the sheet it grows from); fonts, icons, backdrops and `preview.png` may sit beside
//! them. Phai's own packs are built in and imported by name, `@import "phai:ocean";`, the same on
//! Windows, the web and Phai OS; anyone's pack is a folder a project carries (`themes/<id>/`) and
//! imports by its path.
//!
//! One `@import` line in a project's `theme.css` is the whole project's theme: every form that
//! takes the project's theme, every platform, the designer and a debug build that is running
//! follow it, and what the project writes below the line still wins.

use std::path::{Path, PathBuf};

use crate::{builtin, line_at, Theme, ThemeError};

/// A theme pack: what it is, and its sheet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pack {
    /// Its name as an `@import` and a folder give it: `ocean` (lowercase, `-` between words).
    pub id: String,
    pub name: String,
    pub name_th: String,
    pub about: String,
    pub about_th: String,
    pub author: String,
    pub version: String,
    pub licence: String,
    /// The sheet it grows from (`phai:light`), when it says.
    pub based_on: Option<String>,
    /// Its `theme.css`.
    pub css: String,
    /// The folder it was read from; None: built into Phai.
    pub dir: Option<PathBuf>,
}

/// The gallery's packs built into Phai: (id, theme.toml, theme.css).
const BUILT_IN: &[(&str, &str, &str)] = &[
    ("ocean", include_str!("../themes/packs/ocean/theme.toml"), include_str!("../themes/packs/ocean/theme.css")),
    ("royal", include_str!("../themes/packs/royal/theme.toml"), include_str!("../themes/packs/royal/theme.css")),
    ("sunset", include_str!("../themes/packs/sunset/theme.toml"), include_str!("../themes/packs/sunset/theme.css")),
    ("rose", include_str!("../themes/packs/rose/theme.toml"), include_str!("../themes/packs/rose/theme.css")),
    ("teal", include_str!("../themes/packs/teal/theme.toml"), include_str!("../themes/packs/teal/theme.css")),
    ("graphite", include_str!("../themes/packs/graphite/theme.toml"), include_str!("../themes/packs/graphite/theme.css")),
    ("paper", include_str!("../themes/packs/paper/theme.toml"), include_str!("../themes/packs/paper/theme.css")),
    ("glass", include_str!("../themes/packs/glass/theme.toml"), include_str!("../themes/packs/glass/theme.css")),
    ("grove", include_str!("../themes/packs/grove/theme.toml"), include_str!("../themes/packs/grove/theme.css")),
];

/// The standard theme as the gallery's first pack (`phai:light`, its modes with it).
const LIGHT_TOML: &str = "name = \"Bamboo\"\nname_th = \"ไผ่\"\nabout = \"Phai's standard theme: Phai green, light, with its dark and high-contrast modes.\"\nabout_th = \"ธีมมาตรฐานของไผ่: สีเขียวไผ่ สว่าง พร้อมโหมดมืดและคอนทราสต์สูง\"\nauthor = \"Phai\"\nversion = \"1.0\"\nlicence = \"MIT\"\n";

/// A built-in pack's sheet by its id (`ocean`), for [`builtin`]'s `phai:ocean`.
pub fn builtin_css(id: &str) -> Option<&'static str> {
    BUILT_IN.iter().find(|(k, _, _)| *k == id).map(|(_, _, css)| *css)
}

/// Phai's gallery: the standard theme first, then every built-in pack, in the order they are shown.
pub fn gallery() -> Vec<Pack> {
    let mut out = vec![Pack::from_parts("light", LIGHT_TOML, crate::LIGHT_CSS, None)];
    out.extend(BUILT_IN.iter().map(|(id, toml, css)| Pack::from_parts(id, toml, css, None)));
    out
}

/// A pack of the gallery by its id, or by the name an `@import` gives it (`phai:ocean`).
pub fn find(name: &str) -> Option<Pack> {
    let id = name.strip_prefix("phai:").unwrap_or(name);
    let id = if id == "dark" { "light" } else { id };
    gallery().into_iter().find(|p| p.id == id)
}

/// Every pack in `dir`'s folders (a project's `themes/`, a person's library), by id: each read, or
/// why it could not be (its folder named).
pub fn packs_in(dir: &Path) -> Vec<Result<Pack, String>> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.join("theme.css").is_file()).collect();
    dirs.sort();
    dirs.iter().map(|d| Pack::read(d)).collect()
}

/// A folder's name as a pack's id: lowercase letters and digits, `-` for anything else, never
/// empty (`My Theme 2` is `my-theme-2`).
pub fn id_of(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "theme".into() } else { out }
}

impl Pack {
    fn from_parts(id: &str, toml: &str, css: &str, dir: Option<PathBuf>) -> Pack {
        let f = fields(toml);
        let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
        let name = Some(get("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| id.to_string());
        let name_th = Some(get("name_th")).filter(|n| !n.is_empty()).unwrap_or_else(|| name.clone());
        Pack { id: id.to_string(), name, name_th, about: get("about"), about_th: get("about_th"), author: get("author"), version: get("version"), licence: get("licence"), based_on: Some(get("based_on")).filter(|b| !b.is_empty()), css: css.to_string(), dir }
    }

    /// The pack in folder `dir`: its `theme.css` (which must read, with its own imports beside it)
    /// and its `theme.toml` (left out: named after the folder).
    pub fn read(dir: &Path) -> Result<Pack, String> {
        let id = id_of(&dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default());
        let sheet = dir.join("theme.css");
        let css = std::fs::read_to_string(&sheet).map_err(|e| format!("{}: {e}", sheet.display()))?;
        let toml = std::fs::read_to_string(dir.join("theme.toml")).unwrap_or_default();
        let pack = Pack::from_parts(&id, &toml, &css, Some(dir.to_path_buf()));
        pack.theme().map_err(|e| format!("{}: line {}: {}", sheet.display(), e.line, e.message))?;
        Ok(pack)
    }

    /// Built into Phai (imported as `phai:<id>`), not a folder.
    pub fn is_builtin(&self) -> bool {
        self.dir.is_none()
    }

    /// What a theme writes to start from it: `phai:ocean` for a built-in pack; for a folder,
    /// `folder` - its path as the importing sheet sees it (`themes/ocean/theme.css`).
    pub fn import(&self, folder: &str) -> String {
        if self.is_builtin() {
            format!("phai:{}", self.id)
        } else {
            format!("{}/theme.css", folder.trim_end_matches('/'))
        }
    }

    /// Its name in the language shown (Thai: its Thai name).
    pub fn title(&self, thai: bool) -> &str {
        if thai { &self.name_th } else { &self.name }
    }

    /// What it is for, in the language shown (the other's when it says only that).
    pub fn about(&self, thai: bool) -> &str {
        if thai && !self.about_th.is_empty() { &self.about_th } else { &self.about }
    }

    /// The pack read as a theme: a built-in by its name, a folder's with its own imports beside it.
    pub fn theme(&self) -> Result<Theme, ThemeError> {
        match &self.dir {
            None => Theme::parse(&format!("@import \"phai:{}\";", self.id)),
            Some(d) => crate::parse_in(&self.css, d),
        }
    }

    /// Its `theme.toml`, as [`Pack::read`] reads it back.
    pub fn toml(&self) -> String {
        let mut out = String::from("# A theme pack: theme.css and what it is (Phai Studio's docs/theme-plan.md 6)\n");
        for (k, v) in [("name", &self.name), ("name_th", &self.name_th), ("about", &self.about), ("about_th", &self.about_th), ("author", &self.author), ("version", &self.version), ("licence", &self.licence)] {
            if !v.is_empty() {
                out += &format!("{k} = {}\n", quote(v));
            }
        }
        if let Some(b) = &self.based_on {
            out += &format!("based_on = {}\n", quote(b));
        }
        out
    }

    /// The pack written as a folder `dir` (made if it is not there): `theme.css` and `theme.toml`.
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(dir.join("theme.css"), &self.css).map_err(|e| format!("{}: {e}", dir.display()))?;
        std::fs::write(dir.join("theme.toml"), self.toml()).map_err(|e| format!("{}: {e}", dir.display()))
    }
}

/// A string as TOML writes it: in quotes, `"` and `\` escaped, one line.
fn quote(v: &str) -> String {
    let mut out = String::from("\"");
    for ch in v.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The `key = "value"` lines of a small TOML file (a pack's `theme.toml`): comments and tables
/// skipped, a value in quotes unescaped, a bare value as written.
fn fields(toml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in toml.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with('[') {
            continue;
        }
        let Some((k, v)) = l.split_once('=') else { continue };
        let v = v.trim();
        let value = if let Some(body) = v.strip_prefix('"') {
            let mut s = String::new();
            let mut chars = body.chars();
            while let Some(c) = chars.next() {
                match c {
                    '"' => break,
                    '\\' => match chars.next() {
                        Some('n') => s.push('\n'),
                        Some('t') => s.push('\t'),
                        Some(o) => s.push(o),
                        None => {}
                    },
                    c => s.push(c),
                }
            }
            s
        } else {
            v.split('#').next().unwrap_or("").trim().to_string()
        };
        out.push((k.trim().to_string(), value));
    }
    out
}

/// An `@import`'s name as the files are asked for it: a built-in as it is; a file imported by a
/// file in a folder (`themes/ocean/theme.css` importing `fonts.css`) beside that file.
pub(crate) fn import_name(source: &str, what: &str) -> String {
    if what.starts_with("phai:") || what.starts_with('/') || what.contains(':') {
        return what.to_string();
    }
    match source.rfind('/') {
        Some(k) if !source.starts_with("phai:") => format!("{}/{what}", &source[..k]),
        _ => what.to_string(),
    }
}

/// The sheet with every `@import` put in its place - built-in ones and files, as deep as they go -
/// for what reads one sheet's words alone (a web page's CSS, a program that carries its theme in
/// its own code). Comments stay; nothing else changes.
pub fn flatten(css: &str, files: &dyn Fn(&str) -> Result<String, String>) -> Result<String, ThemeError> {
    flatten_in(css, "", files, 0)
}

fn flatten_in(css: &str, source: &str, files: &dyn Fn(&str) -> Result<String, String>, depth: usize) -> Result<String, ThemeError> {
    if depth > 8 {
        return Err(ThemeError { line: 0, message: "@import goes too deep - sheets that import each other?".into() });
    }
    // where the imports are, found in the words without comments (same length, same places)
    let code = blank_comments(css);
    let mut out = String::new();
    let mut at = 0;
    while let Some(i) = code[at..].find("@import").map(|i| at + i) {
        let line = line_at(&code, i);
        let end = code[i..].find(';').map(|e| i + e).ok_or(ThemeError { line, message: "@import without ;".into() })?;
        let what = import_name(source, code[i + 7..end].trim().trim_matches(|c| c == '"' || c == '\''));
        let text = match builtin(&what) {
            Some(text) => text,
            None => files(&what).map_err(|m| ThemeError { line, message: m })?,
        };
        out.push_str(&css[at..i]);
        out.push_str(&flatten_in(&text, &what, files, depth + 1)?);
        out.push('\n');
        at = end + 1;
    }
    out.push_str(&css[at..]);
    Ok(out)
}

/// `css` with each byte of its comments a space (a line break kept): the same length, so a place
/// found in it is the same place in `css` - Thai in a comment too, whose letters are three bytes.
fn blank_comments(css: &str) -> String {
    let b = css.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = css[i + 2..].find("*/").map(|e| i + 2 + e + 2).unwrap_or(b.len());
            out.extend(b[i..end].iter().map(|&c| if c == b'\n' { b'\n' } else { b' ' }));
            i = end;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    // only ASCII spaces put in place of whole comments, so the rest is as valid as it was
    String::from_utf8(out).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gallery_reads_and_every_pack_is_whole() {
        let g = gallery();
        assert_eq!(g[0].id, "light");
        assert_eq!(g[0].title(true), "ไผ่");
        assert!(g.len() >= 9);
        for p in &g {
            let th = p.theme().unwrap_or_else(|e| panic!("{}: {e:?}", p.id));
            assert!(!p.name.is_empty() && !p.name_th.is_empty() && !p.about.is_empty() && !p.about_th.is_empty(), "{}", p.id);
            assert_eq!(p.licence, "MIT", "{}", p.id);
            // whole: every kind, every cell of the variants table, words that can be read
            assert!(th.gaps().is_empty(), "{}: {:?}", p.id, th.gaps());
            let concerns = th.check();
            assert!(concerns.is_empty(), "{}: {concerns:?}", p.id);
            // each with its dark mode (Phai Glass is dark already)
            assert!(p.id == "glass" || p.id == "grove" || th.modes().iter().any(|m| *m == "dark"), "{}", p.id);
            // imported by name, as a theme file says it
            assert!(Theme::parse(&format!("@import \"{}\";", p.import(""))).is_ok(), "{}", p.id);
        }
        // a pack changes what it says: Ocean's blue, worked out into its accent, light and dark
        let ocean = find("phai:ocean").unwrap().theme().unwrap();
        assert_eq!(ocean.var_color("--brand").unwrap().hex(), "#1c6fd1");
        assert_ne!(ocean.var_color("--accent"), Theme::light().var_color("--accent"));
        assert_eq!(ocean.in_mode("dark").var_color("--surface").unwrap().hex(), "#1b2230");
        // a project's file over it still wins
        let mine = Theme::parse("@import \"phai:ocean\";\n:root { --brand: #ff0000; }").unwrap();
        assert_eq!(mine.var_color("--brand").unwrap().hex(), "#ff0000");
        // Phai OS's own look is a sheet of its own, and Phai Glass grows from it
        assert!(builtin("phai:os").unwrap().contains("--intent-glass"));
        assert_eq!(find("glass").unwrap().theme().unwrap().var_color("--accent").unwrap().hex(), "#10b981");
        assert!(find("phai:dark").is_some_and(|p| p.id == "light"));
        assert!(find("nothing").is_none());
    }

    /// The packs Phai OS's twelve themes wear (look.rs), each in its light and its dark mode: words
    /// read at 4.5:1 at least (WCAG AA) on the window, on boxes and on the accent; words of the
    /// accent's colour on the window too; the accent itself seen at 3:1.
    #[test]
    fn the_twelve_themes_packs_read_in_light_and_dark() {
        use crate::standard::contrast;
        for p in crate::look::PRESETS.iter() {
            let mode = if p.light { "light" } else { "dark" };
            let t = find(p.pack).unwrap().theme().unwrap().in_mode(mode);
            let c = |a: &str, b: &str| contrast(t.var_color(a).unwrap_or_else(|| panic!("{} {a}", p.id)), t.var_color(b).unwrap_or_else(|| panic!("{} {b}", p.id)));
            for (a, b, least) in [("--text", "--surface", 4.5), ("--text", "--raised", 4.5), ("--muted", "--surface", 4.5), ("--on-accent", "--accent", 4.5), ("--accent-text", "--surface", 4.5), ("--accent", "--surface", 3.0)] {
                assert!(c(a, b) >= least, "{} ({} {mode}): {a} on {b} {:.2}", p.id, p.pack, c(a, b));
            }
            // the mode is the theme's: a dark one's window dark, a light one's light
            assert_eq!(t.var_color("--surface").unwrap().is_dark(), !p.light, "{}", p.id);
        }
    }

    #[test]
    fn a_pack_is_a_folder_written_and_read_back() {
        let dir = std::env::temp_dir().join(format!("phai-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut p = find("ocean").unwrap();
        p.id = "harbour".into();
        p.name = "Harbour \"blue\"".into();
        p.name_th = "ท่าเรือ".into();
        p.author = "a person".into();
        p.css = "@import \"phai:ocean\";\n@import \"more.css\";\n:root { --brand: #0b5394; }\n".into();
        p.dir = Some(dir.join("harbour"));
        p.save(&dir.join("harbour")).unwrap();
        std::fs::write(dir.join("harbour").join("more.css"), "button { border-radius: 9px; }").unwrap();
        // a folder that is not a pack, and one whose sheet does not read
        std::fs::create_dir_all(dir.join("notes")).unwrap();
        std::fs::create_dir_all(dir.join("broken")).unwrap();
        std::fs::write(dir.join("broken").join("theme.css"), "button { bogus: 1; }").unwrap();
        let found = packs_in(&dir);
        assert_eq!(found.len(), 2);
        assert!(found[0].as_ref().unwrap_err().contains("bogus"));
        let back = found[1].as_ref().unwrap();
        assert_eq!((back.id.as_str(), back.name.as_str(), back.name_th.as_str(), back.author.as_str()), ("harbour", "Harbour \"blue\"", "ท่าเรือ", "a person"));
        assert_eq!(back.import("themes/harbour"), "themes/harbour/theme.css");
        let th = back.theme().unwrap();
        assert_eq!(th.var_color("--brand").unwrap().hex(), "#0b5394");
        // a project's theme importing the pack's folder: the pack's own import read beside it
        let project = crate::parse_in("@import \"harbour/theme.css\";", &dir).unwrap();
        assert_eq!(project.var_color("--brand").unwrap().hex(), "#0b5394");
        // and the same as one sheet, for what reads words alone
        let files = |n: &str| std::fs::read_to_string(dir.join(n)).map_err(|e| e.to_string());
        let flat = flatten("/* mine */\n@import \"harbour/theme.css\";\nbutton { color: red; }", &files).unwrap();
        // (the standard's comments keep their examples of @import; the sheet itself has none)
        assert!(!flat.contains("@import \"harbour") && !flat.contains("@import \"more.css"), "{flat}");
        if let Err(e) = Theme::parse_with(&flat, &|n| Err(format!("asked for {n}"))) { panic!("{e:?}
{}", flat.lines().nth(e.line.saturating_sub(1)).unwrap_or("")); }
        assert!(flat.contains("border-radius: 9px") && flat.contains("/* mine */") && flat.ends_with("button { color: red; }"));
        assert_eq!(Theme::parse(&flat).unwrap().var_color("--brand").unwrap().hex(), "#0b5394");
        // an @import in a comment is an example, not an import
        assert_eq!(flatten("/* @import \"x.css\"; */", &files).unwrap(), "/* @import \"x.css\"; */");
        assert!(flatten("@import \"gone.css\";", &files).is_err());
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(id_of("My Theme 2"), "my-theme-2");
        assert_eq!(id_of("  ไทย "), "theme");
    }
}
