//! `phai-font-manager [FONT-FILE]`, ฟอนต์ · Fonts: Phai Desktop's fonts (the owner, 2026-12-08: "เรามี install
//! font ได้ไหมฮึใน phai-os"). With a font file (ไฟล์ opens `.ttf .otf .ttc .otc` here): that font
//! looked at in its own face, installed for the person or, after the owner's password, for
//! everyone. With nothing: every family of the machine, each in its own face, a search, มีภาษาไทย,
//! and เอาออก for the fonts people installed. Its windows are Phai Studio forms (font.phf,
//! fonts.phf) run by phai-app; the fonts are checked and installed by phai-font's `install`.
//!
//! As root, run by phai-display after the owner's password (never by people):
//! `phai-font-manager --for-all FILE` installs a checked font into /usr/local/share/fonts;
//! `phai-font-manager --remove-for-all FAMILY` takes a family out of it (never /usr/share/fonts).
//! `phai-font-manager --picture OUT.png [--scale S] [FONT-FILE]` draws the window to a PNG (on Windows too).

mod font;
mod font_ui;
mod fonts;
mod fonts_ui;

use std::path::{Path, PathBuf};

/// The owner's work as root: a font installed for everyone, or a family taken out. Words for the
/// log (phai-display's), and whether it was done.
fn for_all(args: &[String]) -> Option<bool> {
    let at = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1));
    let machine = Path::new(phai_font::install::MACHINE);
    if let Some(file) = at("--for-all") {
        let path = PathBuf::from(file);
        let name = font::file_words(&path);
        let done = phai_font::install::read_checked(&path).and_then(|(data, c)| phai_font::install::install(&data, &c, machine, &phai_font::system::installed()));
        return Some(match done {
            Ok(p) => {
                eprintln!("phai-font-manager: installed {} for everyone", p.display());
                true
            }
            Err(r) => {
                eprintln!("phai-font-manager: {name} not installed: {r:?}");
                false
            }
        });
    }
    if let Some(family) = at("--remove-for-all") {
        return Some(match phai_font::install::remove_family(family, machine) {
            Ok(n) => {
                eprintln!("phai-font-manager: took {family} out of {} ({n} files)", machine.display());
                true
            }
            Err(r) => {
                eprintln!("phai-font-manager: {family} not taken out: {r:?}");
                false
            }
        });
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(ok) = for_all(&args) {
        std::process::exit(if ok { 0 } else { 1 });
    }
    let out = args.iter().position(|a| a == "--picture").and_then(|i| args.get(i + 1).cloned());
    let scale = args.iter().position(|a| a == "--scale").and_then(|i| args.get(i + 1)).and_then(|s| s.parse::<f32>().ok());
    let skip: Vec<&String> = [out.as_ref(), args.iter().position(|a| a == "--scale").and_then(|i| args.get(i + 1))].into_iter().flatten().collect();
    let given = args.iter().filter(|a| !a.starts_with("--") && !skip.contains(a)).last().map(PathBuf::from);
    let mut prog: Box<dyn phai_ui::drawn::Program> = match &given {
        Some(p) => Box::new(font::Font::open(p)),
        None => Box::new(fonts::Fonts::open()),
    };
    if let Some(out) = out {
        if let Some(s) = scale {
            phai_ui::drawn::set_scale(s);
        }
        let c = phai_ui::drawn::picture_scaled(prog.as_mut(), None);
        if let Err(e) = phai_ui::drawn::save_png(&c, Path::new(&out)) {
            eprintln!("phai-font-manager: {out}: {e}");
            std::process::exit(1);
        }
        return;
    }
    let title = if given.is_some() { "ฟอนต์ไผ่" } else { "ฟอนต์ไผ่ · Phai Fonts" };
    #[cfg(any(unix, windows))]
    if let Err(e) = phai_ui::drawn::run(title, "phai-font-manager", prog.as_mut()) {
        eprintln!("phai-font-manager: {e}");
        std::process::exit(1);
    }
    #[cfg(not(any(unix, windows)))]
    eprintln!("phai-font-manager runs on Phai Desktop; here: phai-font-manager --picture OUT.png [FONT-FILE]");
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_ui::drawn::Program;

    fn kanit() -> Option<PathBuf> {
        let p = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts/google-thai/kanit/Kanit-Bold.ttf");
        p.exists().then_some(p)
    }

    /// A font file: named, Thai said, installed for the person into their folder (HOME given), then
    /// shown as installed; a file that is no font says why and offers nothing.
    #[test]
    fn a_font_file_is_looked_at_and_installed_for_me() {
        let Some(k) = kanit() else { return eprintln!("skipped: no Kanit here") };
        let mut f = font::Font::open(&k);
        assert_eq!(f.live().text["family"], "Kanit");
        assert!(f.live().text["about"].contains("Kanit-Bold.ttf") && f.live().text["about"].contains("มีภาษาไทย"), "{}", f.live().text["about"]);
        let pic = phai_ui::drawn::picture(&mut f, None);
        assert!(pic.w == 600 && pic.h == 410);
        // ติดตั้งสำหรับฉัน: into the person's folder, the buttons greyed, the bytes the file's
        let mine = std::env::temp_dir().join(format!("phai-font-manager-me-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&mine);
        f.person = Some(mine.clone());
        if !phai_font::system::installed().iter().any(|x| x.family == "Kanit") {
            f.clicked(font_ui::FORM.get("install_me").unwrap());
            assert!(f.live().text["status"].starts_with("ติดตั้งแล้ว"), "{}", f.live().text["status"]);
            assert_eq!(std::fs::read(mine.join("Kanit.ttf")).unwrap(), std::fs::read(&k).unwrap());
            assert!(f.live().off.contains("install_me") && f.live().off.contains("install_all"));
        }
        let _ = std::fs::remove_dir_all(&mine);
        let junk = std::env::temp_dir().join(format!("phai-font-manager-junk-{}.ttf", std::process::id()));
        std::fs::write(&junk, b"not a font at all").unwrap();
        let bad = font::Font::open(&junk);
        assert_eq!(bad.live().text["family"], "เปิดฟอนต์นี้ไม่ได้");
        assert!(bad.live().text["status"].contains("ไม่ใช่ไฟล์ฟอนต์"), "{}", bad.live().text["status"]);
        assert!(bad.live().off.contains("install_me") && bad.live().off.contains("install_all"));
        let _ = std::fs::remove_file(&junk);
    }

    /// ติดตั้งให้ทุกคน: what the owner's machine answers is said, and the button offered again when
    /// it was not done.
    #[test]
    fn the_owner_s_answer_is_said() {
        use phai_ui::drawn::OwnerAnswer;
        let Some(k) = kanit() else { return eprintln!("skipped: no Kanit here") };
        let mut f = font::Font::open(&k);
        f.live_mut().off.insert("install_all".into());
        f.heard(OwnerAnswer::No);
        assert_eq!(f.live().text["status"], "ยกเลิกแล้ว ยังไม่ได้ติดตั้งให้ทุกคน");
        assert!(!f.live().off.contains("install_all"), "asked again if wanted");
        f.heard(OwnerAnswer::Yes);
        assert!(f.live().text["status"].starts_with("กำลังติดตั้ง"));
        f.heard(OwnerAnswer::Done(false));
        assert_eq!(f.live().text["status"], "ติดตั้งให้ทุกคนไม่สำเร็จ");
        assert!(!f.live().off.contains("install_all"));
    }

    /// The list: every family once, the search and มีภาษาไทย narrow it, each row in its own face,
    /// เอาออก only for a family a person installed, and it takes it out of their folder.
    #[test]
    fn the_list_narrows_and_takes_out_only_a_person_s_font() {
        let Some(k) = kanit() else { return eprintln!("skipped: no Kanit here") };
        let dir = std::env::temp_dir().join(format!("phai-font-manager-mine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (data, c) = phai_font::install::read_checked(&k).unwrap();
        // a made-up family name would need a font of it; Kanit is not installed on Windows, so it is "mine" here
        let _ = phai_font::install::install(&data, &c, &dir, &[]).unwrap();
        let mut l = fonts::Fonts::with_folders(Some(dir.clone()), dir.join("no-machine"));
        assert!(!l.all.is_empty());
        let rows = l.live().lists["fonts"].rows.len();
        assert_eq!(rows, l.all.len(), "every family, none hidden");
        assert!(l.live().lists["fonts"].rows.iter().all(|r| r.font == r.words), "each row in its own face");
        l.live_mut().checked.insert("thai_only".into());
        l.filter_rows();
        assert!(l.live().lists["fonts"].rows.len() <= rows);
        assert!(l.live().lists["fonts"].rows.iter().all(|r| r.more.contains("มีภาษาไทย")));
        l.live_mut().checked.remove("thai_only");
        l.live_mut().edits.entry("search".into()).or_default().text = "zzzz no such font".into();
        l.typed("search");
        assert!(l.live().lists["fonts"].rows.is_empty());
        assert!(l.live().text["count"].starts_with("0 จาก"));
        // "mine" is what the person's folder holds: Kanit
        assert_eq!(l.mine.get("kanit"), Some(&fonts::Place::Mine));
        // choose a family that is the system's: เอาออก greyed
        l.live_mut().edits.get_mut("search").unwrap().text = String::new();
        l.filter_rows();
        let sys = l.live().lists["fonts"].rows.iter().position(|r| !l.mine.contains_key(&r.id.to_lowercase()));
        if let Some(i) = sys {
            l.live_mut().lists.get_mut("fonts").unwrap().chosen = Some(i);
            l.chose("fonts", i);
            assert!(l.live().off.contains("remove"));
        }
        // เอาออก on Kanit (the person's): asked first, then taken out of their folder; the CD's never offered
        let at = l.live().lists["fonts"].rows.iter().position(|r| r.id == "Kanit").unwrap();
        l.live_mut().lists.get_mut("fonts").unwrap().chosen = Some(at);
        l.chose("fonts", at);
        assert!(!l.live().off.contains("remove"));
        l.clicked(fonts_ui::FORM.get("remove").unwrap());
        assert!(l.live().dialog.as_ref().is_some_and(|d| d.message.contains("Kanit")));
        l.live_mut().dialog = None;
        l.dialog("cancel", None);
        assert!(dir.join("Kanit.ttf").exists(), "not taken out when the answer was no");
        l.clicked(fonts_ui::FORM.get("remove").unwrap());
        l.live_mut().dialog = None;
        l.dialog("ok", None);
        assert!(!dir.join("Kanit.ttf").exists(), "taken out");
        assert!(l.live().text["note"].contains("Kanit"), "{}", l.live().text["note"]);
        assert!(!l.mine.contains_key("kanit"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
