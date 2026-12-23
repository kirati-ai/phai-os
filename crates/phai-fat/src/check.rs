//! A check of the whole volume, as a file system checker would make it (it changes nothing but writing back
//! what the caches hold): every chain walked and bounded, clusters used twice, clusters used by nobody, `.`
//! and `..`, sizes against chains, and every FAT copy the same.

use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use crate::dir::Scan;
use crate::name;
use crate::{BLOCK_SIZE, BlockDevice, Fs, Result};

/// What [`Fs::check`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    pub files: u32,
    /// Directories, the root included (fsck.fat counts files and directories without the root).
    pub dirs: u32,
    pub used_clusters: u32,
    pub free_clusters: u32,
    /// Marked used in the FAT but in no chain reached from the root.
    pub lost_clusters: u32,
    /// Every FAT copy the same (or mirroring off).
    pub fats_equal: bool,
    /// What is wrong, at most [`Report::MAX_ERRORS`] lines.
    pub errors: Vec<String>,
}

impl Report {
    pub const MAX_ERRORS: usize = 100;

    /// Nothing wrong and nothing lost.
    pub fn is_clean(&self) -> bool {
        self.errors.is_empty() && self.lost_clusters == 0 && self.fats_equal
    }

    fn error(&mut self, s: String) {
        if self.errors.len() < Self::MAX_ERRORS {
            self.errors.push(s);
        }
    }
}

impl<D: BlockDevice> Fs<D> {
    fn mark(&mut self, used: &mut [u64], r: &mut Report, first: u32, limit: u32, what: &str) -> Option<u32> {
        match self.walk(first, limit) {
            Ok(ch) => {
                for i in 0..ch.len {
                    let Some((c, _)) = ch.run(i) else { break };
                    let (w, b) = ((c / 64) as usize, c % 64);
                    if used[w] & (1 << b) != 0 {
                        r.error(format!("{what}: cluster {c} is in another chain too"));
                    }
                    used[w] |= 1 << b;
                }
                Some(ch.len)
            }
            Err(e) => {
                r.error(format!("{what}: {e:?}"));
                None
            }
        }
    }

    /// Check the whole volume. Errors of the device stop it; errors of the disk's structures are in the report.
    pub fn check(&mut self) -> Result<Report> {
        if !self.read_only {
            self.fat.flush(&mut self.dev)?;
            self.meta.flush(&mut self.dev)?;
        }
        let mut r = Report::default();
        let max = self.g.max_cluster();
        let mut used = vec![0u64; (max as usize + 64) / 64];
        let cb = u64::from(self.g.cluster_bytes());
        let maxdir = self.g.max_dir_clusters();
        let root = self.root_id();
        if root != 0 {
            self.mark(&mut used, &mut r, root, maxdir, "root directory");
        }
        // (directory, its parent) still to look into.
        let mut todo: Vec<(u32, u32)> = vec![(root, root)];
        while let Some((dir, parent)) = todo.pop() {
            r.dirs += 1;
            if dir != 0 {
                self.drop_chain(dir);
            }
            let mut at = 0;
            let mut dots = 0;
            loop {
                let item = match self.scan(dir, at) {
                    Ok(Scan::Item(x)) => x,
                    Ok(Scan::End(_)) => break,
                    Err(e) => {
                        r.error(format!("directory {dir}: {e:?}"));
                        break;
                    }
                };
                at = item.slot + 1;
                let e = item.e;
                let c = self.cluster_of(&e);
                if name::is_dot(&e) {
                    if dir == root {
                        r.error(format!("root directory holds '.' or '..'"));
                    } else {
                        dots += 1;
                        let want = if e[1] == b'.' { if parent == root { 0 } else { parent } } else { dir };
                        if c != want {
                            r.error(format!("directory {dir}: '{}' points to {c}, not {want}", if e[1] == b'.' { ".." } else { "." }));
                        }
                    }
                    continue;
                }
                let entry = self.to_entry(dir, &item);
                let what = format!("'{}' in directory {dir}", entry.name);
                if entry.is_dir() {
                    if c < 2 || c > max {
                        r.error(format!("{what}: directory whose cluster is {c}"));
                        continue;
                    }
                    let seen = used[(c / 64) as usize] & (1 << (c % 64)) != 0;
                    if self.mark(&mut used, &mut r, c, maxdir, &what).is_some() && !seen {
                        todo.push((c, dir));
                    }
                } else {
                    r.files += 1;
                    let need = u64::from(entry.size).div_ceil(cb) as u32;
                    if c == 0 {
                        if entry.size != 0 {
                            r.error(format!("{what}: {} bytes but no cluster", entry.size));
                        }
                    } else if let Some(len) = self.mark(&mut used, &mut r, c, need.max(1), &what) {
                        if len != need.max(1) {
                            r.error(format!("{what}: {len} clusters for {} bytes", entry.size));
                        }
                    }
                }
            }
            if dir != root && dots != 2 {
                r.error(format!("directory {dir}: {dots} of '.' and '..'"));
            }
        }
        let mut free = 0;
        for c in 2..=max {
            let v = self.fat_get(c)?;
            let u = used[(c / 64) as usize] & (1 << (c % 64)) != 0;
            if v == 0 {
                free += 1;
            } else {
                r.used_clusters += 1;
                if !u {
                    r.lost_clusters += 1;
                }
            }
        }
        r.free_clusters = free;
        if let Some(f) = self.free {
            if f != free {
                r.error(format!("free count kept as {f}, the FAT has {free}"));
            }
        }
        r.fats_equal = true;
        if self.g.active_fat.is_none() && self.g.fats > 1 {
            let bps = self.g.bytes_per_sector as usize;
            let spb = (bps / BLOCK_SIZE) as u64;
            let mut a = vec![0u8; bps];
            let mut b = vec![0u8; bps];
            'all: for s in 0..u64::from(self.g.fat_sectors) {
                self.dev.read((u64::from(self.g.reserved_sectors) + s) * spb, &mut a)?;
                for k in 1..u64::from(self.g.fats) {
                    let at = u64::from(self.g.reserved_sectors) + k * u64::from(self.g.fat_sectors) + s;
                    self.dev.read(at * spb, &mut b)?;
                    if a != b {
                        r.fats_equal = false;
                        r.error(format!("FAT copy {k} differs from FAT 0 in sector {s}"));
                        break 'all;
                    }
                }
            }
        }
        Ok(r)
    }
}
