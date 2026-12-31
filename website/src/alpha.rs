//! Phai OS Alpha 1.5.6: what the pages say of its four discs. **This file and `discs.txt` beside it are the one place**
//! of the version, the address to download from, the sizes and the SHA-256.
//!
//! `discs.txt` is written by `sh tools/fill-discs.sh FOLDER...` from the real files, never by hand. A disc without a size
//! and a whole SHA-256 there is not offered: /download says ยังทำอยู่ ไม่เสร็จ in its button's place.

/// Where the files are: a GitHub release's tag. Everything to download is under it (the owner decides which).
pub const RELEASES: &str = "https://github.com/kirati-ai/phai-os/releases/download/v1.5.6-alpha";
pub const VERSION: &str = "1.5.6";

/// Phai USB as people can download it today. A newer one: change these four together, and look at a Phai Kernel disc in it
/// before saying that it takes them (1.0.1 does: it knows a disc by its label, `phai-desktop ...`, which 1.5.6's Phai Kernel discs
/// have; its reader, unchanged since, took one of them on 2026-12-31. No stick has been written so yet).
pub const USB_URL: &str = "https://github.com/kirati-ai/phai-os/releases/download/v1.0.1-preview/phai-usb.exe";
pub const USB_VERSION: &str = "1.0.1";
pub const USB_SHA: &str = "7e509b00d642f7f65f9157e8af6e20e4fb2c067048290debecb3c26156cfa7fd";
pub const USB_TAKES_PHAI_KERNEL: bool = true;

/// Whether the Phai Kernel discs carry the Wi-Fi cards' own files (the owner's word): without them the drivers there are wait.
pub const WIFI_FILES: bool = true;

const DISCS: &str = include_str!("discs.txt");

/// How far this very file was tried, as `discs.txt` says.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tried {
    No,
    Virtual,
    Real,
}

#[derive(Clone, Copy)]
pub struct Disc {
    /// Its number on the page, 1 to 4.
    pub n: u8,
    pub server: bool,
    /// Phai Kernel in the Linux kernel's place.
    pub phai: bool,
    pub file: &'static str,
    pub size: u64,
    /// Empty until the file is there.
    pub sha: &'static str,
    pub tried: Tried,
}

impl Disc {
    pub fn ready(&self) -> bool {
        self.size > 0 && self.sha.len() == 64
    }
    pub fn url(&self) -> String {
        format!("{RELEASES}/{}", self.file)
    }
    /// `1.40 GB`, as the pages before it wrote sizes.
    pub fn gb(&self) -> String {
        format!("{:.2} GB", self.size as f64 / 1e9)
    }
}

/// The four, in the page's order: Desktop then Server, the Linux kernel first in each.
pub fn discs() -> [Disc; 4] {
    [
        read(DISCS, 1, false, false, "phai-desktop-1.5.6-alpha-linux-kernel-x86_64.iso"),
        read(DISCS, 2, false, true, "phai-desktop-1.5.6-alpha-phai-kernel-x86_64.iso"),
        read(DISCS, 3, true, false, "phai-server-1.5.6-alpha-linux-kernel-x86_64.iso"),
        read(DISCS, 4, true, true, "phai-server-1.5.6-alpha-phai-kernel-x86_64.iso"),
    ]
}

/// A line that is missing, cut short or not hexadecimal gives a disc that is not ready, never a wrong button.
fn read(text: &'static str, n: u8, server: bool, phai: bool, file: &'static str) -> Disc {
    let mut d = Disc { n, server, phai, file, size: 0, sha: "", tried: Tried::No };
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let w: Vec<&'static str> = line.split_whitespace().collect();
        if let [name, size, sha, tried] = w[..] {
            if name != file {
                continue;
            }
            if let Ok(size) = size.parse() {
                if sha.len() == 64 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
                    (d.size, d.sha) = (size, sha);
                }
            }
            d.tried = match tried {
                "real" => Tried::Real,
                "virtual" => Tried::Virtual,
                _ => Tried::No,
            };
        }
    }
    d
}

pub fn any_ready() -> bool {
    discs().iter().any(Disc::ready)
}

/// The release's name. The countdown (countdown.js) shows its download button when it reads the words "Alpha 1.5.6" on
/// /download, so they are written in that order there only once a disc can really be downloaded.
pub fn name() -> &'static str {
    if any_ready() {
        "Phai OS Alpha 1.5.6"
    } else {
        "Phai OS 1.5.6 Alpha"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = "phai-desktop-1.5.6-alpha-linux-kernel-x86_64.iso";

    fn one(line: &str) -> Disc {
        read(Box::leak(line.to_string().into_boxed_str()), 1, false, false, FILE)
    }

    #[test]
    fn a_disc_is_offered_only_with_its_size_and_whole_sha() {
        let sha = "ab".repeat(32);
        let d = one(&format!("# words\n{FILE} 1600000000 {sha} virtual\n"));
        assert!(d.ready() && d.gb() == "1.60 GB" && d.tried == Tried::Virtual);
        assert_eq!(d.url(), format!("{RELEASES}/{FILE}"));
        for bad in [String::new(), format!("{FILE} - - no"), format!("{FILE} 0 {sha} no"), format!("{FILE} 16 {} no", &sha[1..]), format!("{FILE} 16 {} no", sha.to_uppercase()), format!("{FILE} 16 {sha}"), format!("other.iso 16 {sha} no"), format!("# {FILE} 16 {sha} no")] {
            assert!(!one(&bad).ready(), "{bad}");
        }
    }

    #[test]
    fn the_version_is_in_every_name() {
        assert!(RELEASES.ends_with(&format!("v{VERSION}-alpha")) && name().contains(VERSION));
        assert!(discs().iter().all(|d| d.file.contains(&format!("-{VERSION}-alpha-"))));
    }
}
