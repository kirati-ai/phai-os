//! Pure-Rust ELF64 dynamic dependency inspector (`PT_INTERP` and `DT_NEEDED`).
//!
//! Reads only the ELF64 header, program headers, and the `.dynamic`/`.dynstr` bytes
//! to classify each needed shared library as:
//! - `in_box`: found inside the bundle's own folder
//! - `on_machine`: found in the host's provided library directories
//! - `missing`: not found in either
//!
//! Also detects glibc-linked binaries running on a musl machine and reports what base
//! runtime would be needed, without inventing or fetching any base.

use std::collections::BTreeSet;
use std::path::Path;

use crate::BundleError;

const ELF_MAGIC: &[u8; 4] = b"\x7fELF";
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const PT_LOAD: u32 = 1;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const DT_NULL: u64 = 0;
const DT_NEEDED: u64 = 1;
const DT_STRTAB: u64 = 5;
const DT_STRSZ: u64 = 10;

/// Extracted dynamic loader and library names from an ELF64 file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ElfDeps {
    pub interp: Option<String>,
    pub needed: Vec<String>,
}

/// Classification of a binary's dependencies against a box folder and host library list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DepReport {
    pub interp: Option<String>,
    pub in_box: Vec<String>,
    pub on_machine: Vec<String>,
    pub missing: Vec<String>,
    /// Set when the binary expects glibc (`ld-linux-*.so.*`) on a musl machine.
    pub libc_mismatch: Option<String>,
    pub libc_mismatch_th: Option<String>,
}

/// Host C library kind for mismatch detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostLibc {
    Musl,
    Glibc,
    Unknown,
}

fn u16_le(b: &[u8], off: usize) -> Result<u16, BundleError> {
    let s = b.get(off..off + 2).ok_or(BundleError::BadFormat("truncated ELF"))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

fn u32_le(b: &[u8], off: usize) -> Result<u32, BundleError> {
    let s = b.get(off..off + 4).ok_or(BundleError::BadFormat("truncated ELF"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn u64_le(b: &[u8], off: usize) -> Result<u64, BundleError> {
    let s = b.get(off..off + 8).ok_or(BundleError::BadFormat("truncated ELF"))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

fn vaddr_to_offset(loads: &[(u64, u64, u64)], vaddr: u64) -> Option<usize> {
    for &(va, off, filesz) in loads {
        if vaddr >= va && vaddr < va.saturating_add(filesz) {
            return usize::try_from(off + (vaddr - va)).ok();
        }
    }
    None
}

fn read_cstr(bytes: &[u8], start: usize, max_len: usize) -> Option<String> {
    let slice = bytes.get(start..)?;
    let limit = slice.len().min(max_len);
    let end = slice[..limit].iter().position(|&b| b == 0).unwrap_or(limit);
    Some(String::from_utf8_lossy(&slice[..end]).to_string())
}

/// Parses `PT_INTERP` and `DT_NEEDED` entries from a little-endian ELF64 binary.
pub fn parse_elf64_deps(bytes: &[u8]) -> Result<ElfDeps, BundleError> {
    if bytes.len() < 64 || &bytes[0..4] != ELF_MAGIC {
        return Err(BundleError::BadFormat("not an ELF binary"));
    }
    if bytes[4] != ELFCLASS64 || bytes[5] != ELFDATA2LSB {
        return Err(BundleError::BadFormat("only ELF64 little-endian supported"));
    }
    let e_phoff = usize::try_from(u64_le(bytes, 32)?).map_err(|_| BundleError::BadFormat("ELF phoff overflow"))?;
    let e_phentsize = usize::from(u16_le(bytes, 54)?);
    let e_phnum = usize::from(u16_le(bytes, 56)?);
    if e_phentsize < 56 || e_phnum > 1024 {
        return Err(BundleError::BadFormat("invalid ELF program header table"));
    }

    let mut interp = None;
    let mut loads = Vec::new();
    let mut dyn_range: Option<(usize, usize)> = None;

    for i in 0..e_phnum {
        let ph = e_phoff.checked_add(i * e_phentsize).ok_or(BundleError::BadFormat("ELF ph overflow"))?;
        if ph.checked_add(56).map_or(true, |end| end > bytes.len()) {
            return Err(BundleError::BadFormat("truncated ELF program header"));
        }
        let p_type = u32_le(bytes, ph)?;
        let p_offset = u64_le(bytes, ph + 8)?;
        let p_vaddr = u64_le(bytes, ph + 16)?;
        let p_filesz = u64_le(bytes, ph + 32)?;
        match p_type {
            PT_LOAD => loads.push((p_vaddr, p_offset, p_filesz)),
            PT_INTERP => {
                if let (Ok(off), Ok(sz)) = (usize::try_from(p_offset), usize::try_from(p_filesz)) {
                    if let Some(s) = read_cstr(bytes, off, sz.min(4096)) {
                        interp = Some(s);
                    }
                }
            }
            PT_DYNAMIC => {
                if let (Ok(off), Ok(sz)) = (usize::try_from(p_offset), usize::try_from(p_filesz)) {
                    if let Some(end) = off.checked_add(sz) {
                        if end <= bytes.len() {
                            dyn_range = Some((off, end));
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut needed = Vec::new();
    if let Some((d_start, d_end)) = dyn_range {
        let mut strtab_va: Option<u64> = None;
        let mut strsz: usize = 0;
        let mut needed_offs = Vec::new();
        let mut pos = d_start;
        while pos + 16 <= d_end {
            let tag = u64_le(bytes, pos)?;
            let val = u64_le(bytes, pos + 8)?;
            pos += 16;
            match tag {
                DT_NULL => break,
                DT_NEEDED => needed_offs.push(val),
                DT_STRTAB => strtab_va = Some(val),
                DT_STRSZ => strsz = usize::try_from(val).unwrap_or(0),
                _ => {}
            }
        }
        if let Some(va) = strtab_va {
            let base = vaddr_to_offset(&loads, va).or_else(|| usize::try_from(va).ok());
            if let Some(base_off) = base {
                let max_str = if strsz > 0 { strsz } else { 4096 };
                for off in needed_offs {
                    if let Ok(off_u) = usize::try_from(off) {
                        if let Some(idx) = base_off.checked_add(off_u) {
                            if let Some(name) = read_cstr(bytes, idx, max_str) {
                                needed.push(name);
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(ElfDeps { interp, needed })
}

/// Returns `true` if the ELF interpreter string refers to the GNU dynamic linker (`glibc`).
pub fn is_glibc_interp(interp: &str) -> bool {
    interp.contains("ld-linux-") || interp.contains("/ld-linux")
}

/// Classifies `deps` against library filenames available in `box_libs` and `machine_libs`.
pub fn classify(deps: &ElfDeps, box_libs: &BTreeSet<String>, machine_libs: &BTreeSet<String>, host: HostLibc) -> DepReport {
    let mut report = DepReport { interp: deps.interp.clone(), ..Default::default() };
    for lib in &deps.needed {
        if box_libs.contains(lib) {
            report.in_box.push(lib.clone());
        } else if machine_libs.contains(lib) {
            report.on_machine.push(lib.clone());
        } else {
            report.missing.push(lib.clone());
        }
    }
    if host == HostLibc::Musl {
        if let Some(ref interp) = deps.interp {
            if is_glibc_interp(interp) {
                report.libc_mismatch = Some(format!(
                    "This binary expects glibc ({interp}), but this machine uses musl. It needs a glibc compatibility base (for example, glibc runtime libraries provided separately by its maker or user; Phai OS does not bundle or fetch one)."
                ));
                report.libc_mismatch_th = Some(format!(
                    "โปรแกรมนี้ต้องการ glibc ({interp}) แต่เครื่องนี้ใช้ musl จึงต้องมีชุดฐาน glibc (เช่น ไลบรารีรันไทม์ glibc ที่ผู้ใช้หรือผู้สร้างจัดหามาเอง; Phai OS ไม่ได้แนบหรือดาวน์โหลดให้)"
                ));
            }
        }
    }
    report
}

/// Collects filenames of `.so` / `.so.*` libraries directly inside the given directories.
pub fn scan_lib_dirs(dirs: &[&Path]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for dir in dirs {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if name.ends_with(".so") || name.contains(".so.") {
                    out.insert(name);
                }
            }
        }
    }
    out
}
