//! What there is to choose from: Phai's images on this machine, and the sticks in it, looked for on a thread of their own (a
//! sleeping disk may take seconds to answer) and told when they change.

use crate::language::say;
use phai_stick::image::{self, Edition};
use phai_stick::Disk;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, SystemTime};

/// Of one folder no more files than this are looked into.
const FILES: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub edition: Edition,
    pub version: String,
    pub bytes: u64,
}

impl Found {
    /// เดสก์ท็อปไผ่ 1.0.0-preview · 1.6 GB
    pub fn words(&self) -> String {
        let name = match self.edition { Edition::Desktop => "เดสก์ท็อปไผ่", Edition::Server => "เซิร์ฟเวอร์ไผ่" };
        let name = say(name);
        format!("{name} {} · {}", self.version, crate::job::size(self.bytes))
    }
}

/// The image at `path`, or why it is none.
pub fn image_at(path: &Path) -> Result<Found, phai_stick::Error> {
    let mut f = std::fs::File::open(path).map_err(|e| phai_stick::Error::Io { doing: "reading the image", at: 0, why: e.to_string() })?;
    let i = image::look(&mut f)?;
    let version = i.label.split(' ').nth(1).unwrap_or("").chars().filter(|c| !c.is_control()).collect();
    Ok(Found { path: std::path::absolute(path).unwrap_or_else(|_| path.into()), edition: i.edition, version, bytes: i.bytes })
}

/// The images in `folders`, the newest file first.
pub fn images(folders: &[PathBuf]) -> Vec<Found> {
    let mut all: Vec<(SystemTime, Found)> = Vec::new();
    for dir in folders {
        let isos = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
        for p in isos.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("iso"))).take(FILES) {
            if let Ok(f) = image_at(&p) {
                let when = std::fs::metadata(&p).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
                if !all.iter().any(|(_, a)| a.path == f.path) {
                    all.push((when, f));
                }
            }
        }
    }
    all.sort_by_key(|(when, _)| std::cmp::Reverse(*when));
    all.into_iter().map(|(_, f)| f).collect()
}

/// Where a downloaded image is: beside this program, Downloads, the desktop.
fn folders() -> Vec<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let beside = std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from));
    beside.into_iter().chain(home.into_iter().flat_map(|h| [h.join("Downloads"), h.join("Desktop")])).collect()
}

pub enum News {
    Images(Vec<Found>),
    /// Every disk, those never written too: the window says why one a person sees is not offered.
    Disks(Vec<Disk>),
    NoDisks,
}

/// Looks for as long as somebody listens: the disks every two seconds, the folders every ten.
pub fn watch() -> Receiver<News> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let (mut images_then, mut disks_then) = (None, None);
        for round in 0u32.. {
            if round % 5 == 0 {
                let now = images(&folders());
                if images_then.as_ref() != Some(&now) {
                    images_then = Some(now.clone());
                    if tx.send(News::Images(now)).is_err() {
                        return;
                    }
                }
            }
            let now = phai_stick::list().ok();
            if disks_then.as_ref() != Some(&now) {
                disks_then = Some(now.clone());
                if tx.send(now.map_or(News::NoDisks, News::Disks)).is_err() {
                    return;
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phai_s_images_are_found_and_others_are_not() {
        let dir = std::env::temp_dir().join(format!("phai-usb-find-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut iso = vec![0u8; 40 * 2048];
        iso[510..512].copy_from_slice(&[0x55, 0xAA]);
        iso[32768..32775].copy_from_slice(b"\x01CD001\x01");
        iso[32808..32840].copy_from_slice(b"phai-server 1.0.0-preview x86_64");
        iso[32848] = 40;
        std::fs::write(dir.join("a.ISO"), &iso).unwrap();
        std::fs::write(dir.join("short.iso"), &iso[..70000 / 512 * 512]).unwrap();
        std::fs::write(dir.join("other.iso"), vec![0u8; 81920]).unwrap();
        std::fs::write(dir.join("a.txt"), &iso).unwrap();
        // The same folder twice: found once.
        let got = images(&[dir.clone(), dir.join("not there"), dir.clone()]);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].words(), "เซิร์ฟเวอร์ไผ่ 1.0.0-preview · 0.0 GB");
    }
}
