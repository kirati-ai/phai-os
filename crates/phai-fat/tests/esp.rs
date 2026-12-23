//! A real EFI system partition image: PHAI_FAT_IMAGE names it, else the first `*.img` in the kernel's
//! target/run-test/ (run.sh's ESP is a folder today, so cargo shows the test as ignored; run with
//! `-- --ignored`, it fails without an image). Mounted read-only, every directory listed and every file read, and the check clean.
//!
//! Not tried here: a volume formatted by Windows' own tools (no disk is formatted on this machine); that
//! cross-check is left to a machine where it may be done.


use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use phai_fat::*;

struct FileDev(File, u64);

impl BlockDevice for FileDev {
    fn blocks(&self) -> u64 {
        self.1
    }
    fn read(&mut self, lba: u64, buf: &mut [u8]) -> std::result::Result<(), IoError> {
        self.0.seek(SeekFrom::Start(lba * 512)).map_err(|_| IoError)?;
        self.0.read_exact(buf).map_err(|_| IoError)
    }
    fn write(&mut self, _: u64, _: &[u8]) -> std::result::Result<(), IoError> {
        Err(IoError)
    }
}

fn image() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("PHAI_FAT_IMAGE") {
        return Some(p.into());
    }
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/run-test");
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "img"))
}

fn walk(fs: &mut Fs<FileDev>, dir: &Entry, path: &str, n: &mut usize) {
    for e in fs.list(dir).unwrap() {
        let p = format!("{path}/{}", e.name);
        *n += 1;
        if e.is_dir() {
            walk(fs, &e, &p, n);
        } else {
            let v = fs.read_all(&e, 1 << 30).unwrap();
            assert_eq!(v.len(), e.size as usize, "{p}");
        }
    }
}

#[test]
#[ignore = "needs an ESP image, by PHAI_FAT_IMAGE or as *.img in target/run-test: cargo test -- --ignored"]
fn a_real_esp_image_reads_clean() {
    let path = image().expect("no ESP image (PHAI_FAT_IMAGE, or *.img in target/run-test)");
    let f = File::open(&path).unwrap();
    let len = f.metadata().unwrap().len();
    let mut fs = Fs::mount(FileDev(f, len / 512), Options { read_only: true, ..Options::default() }).unwrap();
    let mut n = 0;
    let root = fs.root();
    walk(&mut fs, &root, "", &mut n);
    let r = fs.check().unwrap();
    println!("{}: {n} entries, {r:?}", path.display());
    assert!(r.errors.is_empty(), "{r:#?}");
}
