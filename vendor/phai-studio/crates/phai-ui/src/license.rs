//! The one licence of every Phai program: ใบอนุญาตไผ่ 1.1 · Phai License 1.1.
//!
//! Every Phai program's About reads the licence from here, not from words of its own: it shows [`NAME`]
//! and [`COPYRIGHT`], and a link or button "ใบอนุญาต · Licence" calls [`open`], which shows [`TEXT`] in
//! the system's text viewer. [`TEXT`] is the one text, `LICENSES/Phai-License-1.1.md` in Phai Studio's
//! repository, taken in when the program is built: it changes there and nowhere else.
//!
//! ไทย: ใบอนุญาตฉบับเดียวของทุกโปรแกรมไผ่ หน้า About ของทุกโปรแกรมอ่านจากที่นี่ แสดง NAME และ COPYRIGHT
//! และปุ่ม "ใบอนุญาต · Licence" เรียก open() เปิดข้อความเต็ม
//!
//! One exception: Phai OS is under the GNU GPL version 2 or any later version (GPL-2.0-or-later, the owner,
//! 2026-12-21), and the crates it compiles in are the Phai License 1.1 or GPL-2.0-or-later. A program says which
//! licence it is under by its Cargo.toml's `license` and shows it through [`of`]:
//! `phai_ui::license::of(env!("CARGO_PKG_LICENSE"))` gives [`PHAI`] for a Phai project (`license-file`, so the
//! variable is empty), [`GPL2_PLUS`] for `license = "GPL-2.0-or-later"` and [`GPL2`] for `"GPL-2.0-only"`; its [`License::name`]
//! goes on the About page and [`License::open`] shows its whole text. [`NAME`], [`TEXT`] and [`open`] stay the Phai
//! License's, for the programs that use them.
//!
//! What if: the temporary folder cannot be written (read-only, full): the text is opened from nowhere and
//! [`open`] answers `false`, the program going on; two programs open it at once: each writes the same bytes;
//! the file is open in a viewer while written again: the write fails, the file there already says the same.

use std::path::PathBuf;

/// The whole licence, Thai first then English, as the one file holds it: the crate's own LICENSE, a copy
/// of LICENSES/Phai-License-1.1.md that the garden check keeps the same. Not the file above the crate: phai-ui
/// is installed beside Phai Studio alone (its setup packs crates, not the repository), where
/// `../../../LICENSES` is outside it and a project built with the installed Studio did not compile.
pub const TEXT: &str = include_str!("../LICENSE");

/// The licence's name, Thai first.
pub const NAME: &str = "ใบอนุญาตไผ่ 1.1 · Phai License 1.1";

/// The owner's signature, which every Phai program carries.
pub const COPYRIGHT: &str = "Copyright (c) 2026 Phai Family by Monrak Net (Kirati Kittikhun)";

/// The words of a link or button that opens the licence (one short line).
pub const LINK: &str = "ใบอนุญาต · Licence";

/// A licence a Phai program may be under: its name (Thai first), its SPDX words, its whole text, and the name of
/// the file it is written to for a viewer.
#[derive(Debug, PartialEq, Eq)]
pub struct License {
    /// The name for an About page, Thai first.
    pub name: &'static str,
    /// The SPDX identifier Cargo.toml's `license` gives it (`LicenseRef-Phai-1.1` for the Phai License).
    pub spdx: &'static str,
    /// The whole text, as its one file holds it.
    pub text: &'static str,
    /// The file the text is written to in the temporary folder.
    pub file_name: &'static str,
}

/// The Phai License 1.1: every Phai project but Phai OS.
pub const PHAI: License = License { name: NAME, spdx: "LicenseRef-Phai-1.1", text: TEXT, file_name: "Phai-License-1.1.txt" };

/// The GNU General Public License version 2 only: Phai OS (the owner, 2026-12-21). The text is the FSF's, the crate's
/// own `GPL-2.0-only.txt`, a copy of LICENSES/GPL-2.0-only.txt (checked by a test).
pub const GPL2: License = License {
    name: "GNU GPL รุ่น 2 · GNU General Public License v2 (GPL-2.0-only)",
    spdx: "GPL-2.0-only",
    text: include_str!("../GPL-2.0-only.txt"),
    file_name: "GPL-2.0-only.txt",
};

/// The GNU General Public License version 2 or (at the receiver's choice) any later version: Phai OS from
/// 2026-12-21. The same FSF text as [`GPL2`] (its section 9 is the "any later version" door); only the name and the
/// SPDX words differ.
pub const GPL2_PLUS: License = License {
    name: "GNU GPL รุ่น 2 หรือใหม่กว่า · GNU General Public License v2 or later (GPL-2.0-or-later)",
    spdx: "GPL-2.0-or-later",
    text: include_str!("../GPL-2.0-only.txt"),
    file_name: "GPL-2.0.txt",
};

/// The licence a program is under, from its Cargo.toml's `license` (pass `env!("CARGO_PKG_LICENSE")`): GPL-2.0
/// when the words are `GPL-2.0-only` (or the older `GPL-2.0`), GPL-2.0-or-later for `GPL-2.0-or-later` (or the older
/// `GPL-2.0+`), the Phai License for anything else - the Phai
/// projects' `license-file` (empty words), and a dual `LicenseRef-Phai-1.1 OR GPL-2.0-or-later`, whose first choice is
/// shown. Spaces and case do not matter; unknown words fall to the Phai License, never to nothing.
pub fn of(cargo_license: &str) -> &'static License {
    let w = cargo_license.trim().to_ascii_uppercase();
    if w == "GPL-2.0-ONLY" || w == "GPL-2.0" {
        &GPL2
    } else if w == "GPL-2.0-OR-LATER" || w == "GPL-2.0+" {
        &GPL2_PLUS
    } else {
        &PHAI
    }
}

impl License {
    /// The text written as a file in the temporary folder, for a viewer to show; `None` when it cannot be written
    /// and no copy of it is there.
    pub fn file(&self) -> Option<PathBuf> {
        write_temp(self.file_name, self.text)
    }

    /// Shows the whole text in the system's text viewer; `false` when it could not be written.
    pub fn open(&self) -> bool {
        match self.file() {
            Some(path) => show(&path),
            None => false,
        }
    }
}

fn write_temp(name: &str, text: &str) -> Option<PathBuf> {
    let path = std::env::temp_dir().join(name);
    // A BOM, so that Notepad and every viewer read the Thai as UTF-8.
    let mut bytes = Vec::with_capacity(text.len() + 3);
    bytes.extend_from_slice(b"\xEF\xBB\xBF");
    bytes.extend_from_slice(text.as_bytes());
    if std::fs::read(&path).ok().as_deref() == Some(&bytes[..]) {
        return Some(path);
    }
    match std::fs::write(&path, &bytes) {
        Ok(()) => Some(path),
        Err(_) => None,
    }
}

fn show(path: &std::path::Path) -> bool {
    let target = path.to_string_lossy().to_string();
    #[cfg(windows)]
    crate::app::open_with_windows(&target);
    #[cfg(not(windows))]
    let _ = std::process::Command::new("xdg-open").arg(&target).spawn();
    true
}

/// The Phai License written as a text file in the temporary folder (`Phai-License-1.1.txt`), for a viewer to
/// show; `None` when it cannot be written and no copy of it is there.
pub fn file() -> Option<PathBuf> {
    PHAI.file()
}

/// Shows the whole Phai License in the system's text viewer; `false` when it could not be written.
pub fn open() -> bool {
    PHAI.open()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_is_the_one_file() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSES/Phai-License-1.1.md");
        let file = std::fs::read_to_string(path).unwrap();
        // CRLF and LF are one: a checkout with core.autocrlf writes this crate's LICENSE with CRLF
        assert_eq!(TEXT.replace('\r', ""), file.replace('\r', ""));
        assert!(TEXT.starts_with(NAME), "the text begins with its name");
        assert!(TEXT.contains(COPYRIGHT), "the text carries the signature");
    }

    #[test]
    fn the_gpl_is_the_one_file() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../LICENSES/GPL-2.0-only.txt");
        let file = std::fs::read_to_string(path).unwrap();
        assert_eq!(GPL2.text.replace('\r', ""), file.replace('\r', ""));
        assert!(GPL2.text.contains("GNU GENERAL PUBLIC LICENSE") && GPL2.text.contains("Version 2, June 1991"));
    }

    #[test]
    fn a_program_chooses_by_its_cargo_license() {
        assert_eq!(of(""), &PHAI, "license-file: the Phai License");
        assert_eq!(of("GPL-2.0-only"), &GPL2);
        assert_eq!(of(" gpl-2.0-only "), &GPL2, "case and spaces");
        assert_eq!(of("GPL-2.0"), &GPL2, "the older SPDX word");
        assert_eq!(of("GPL-2.0-or-later"), &GPL2_PLUS, "Phai OS from 2026-12-21");
        assert_eq!(of(" gpl-2.0-OR-later "), &GPL2_PLUS, "case and spaces");
        assert_eq!(of("GPL-2.0+"), &GPL2_PLUS, "the older SPDX word for it");
        assert_eq!(of("LicenseRef-Phai-1.1 OR GPL-2.0-or-later"), &PHAI, "a dual crate shows its first choice");
        assert_eq!(GPL2_PLUS.text, GPL2.text, "one text: version 2's own section 9 lets a later version be chosen");
        assert!(GPL2_PLUS.name.starts_with("GNU GPL") && GPL2_PLUS.name.contains("GPL-2.0-or-later"));
        assert_eq!(of("LicenseRef-Phai-1.1 OR GPL-2.0-only"), &PHAI, "a dual crate shows its first choice");
        assert_eq!(of("GPL-3.0-only"), &PHAI, "words it does not know: the Phai License, never nothing");
        assert_eq!(of("MIT"), &PHAI);
        // this crate itself is dual
        assert_eq!(of(env!("CARGO_PKG_LICENSE")), &PHAI);
        assert!(PHAI.name.starts_with("ใบอนุญาตไผ่") && GPL2.name.starts_with("GNU GPL"), "Thai first");
    }

    #[test]
    fn the_gpl_file_holds_its_text() {
        let p = GPL2.file().expect("the temporary folder takes it");
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[3..], GPL2.text.as_bytes());
        assert!(p.ends_with("GPL-2.0-only.txt"));
        assert_ne!(PHAI.file(), Some(p.clone()), "each its own file");
        let q = GPL2_PLUS.file().expect("the temporary folder takes it");
        assert_eq!(&std::fs::read(&q).unwrap()[3..], GPL2_PLUS.text.as_bytes());
        assert_ne!(q, p, "its own file name");
    }

    #[test]
    fn the_file_holds_the_text() {
        let p = file().expect("the temporary folder takes it");
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(&bytes[3..], TEXT.as_bytes());
        // written again: the same
        assert_eq!(file(), Some(p));
    }
}
