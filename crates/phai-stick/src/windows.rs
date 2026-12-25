//! Windows' way, from its documents of the Win32 API: the disks as `\\.\PhysicalDriveN` (IOCTL_STORAGE_QUERY_PROPERTY,
//! IOCTL_DISK_GET_DRIVE_GEOMETRY_EX), which volume lies on which (IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS). Looking needs no
//! rights; writing needs the administrator. Before a disk's bytes are written its volumes are locked and taken off
//! (FSCTL_LOCK_VOLUME, FSCTL_DISMOUNT_VOLUME): Windows itself refuses a write under a volume that is not, and a volume with an
//! open file is not locked. The locks are held until the stick is let go.

use crate::{refuse, same, Disk, Error, Stick};
use std::ffi::c_void;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::os::windows::fs::{FileExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, RawHandle};

const QUERY_PROPERTY: u32 = 0x002D_1400;
const EJECT_MEDIA: u32 = 0x002D_4808;
const GEOMETRY_EX: u32 = 0x0007_00A0;
const IS_WRITABLE: u32 = 0x0007_0024;
const DISK_EXTENTS: u32 = 0x0056_0000;
const LOCK_VOLUME: u32 = 0x0009_0018;
const DISMOUNT_VOLUME: u32 = 0x0009_0020;
const NO_BUFFERING: u32 = 0x2000_0000;
const WRITE_THROUGH: u32 = 0x8000_0000;
const SHARE_ALL: u32 = 7;
/// STORAGE_BUS_TYPE's BusTypeUsb.
const USB: u32 = 7;
/// No machine is asked for more disks than this.
const DISKS_MAX: u32 = 64;

#[link(name = "kernel32")]
extern "system" {
    fn DeviceIoControl(h: RawHandle, code: u32, input: *const c_void, input_len: u32, out: *mut c_void, out_len: u32, got: *mut u32, overlapped: *mut c_void) -> i32;
    fn FindFirstVolumeW(name: *mut u16, len: u32) -> RawHandle;
    fn FindNextVolumeW(h: RawHandle, name: *mut u16, len: u32) -> i32;
    fn FindVolumeClose(h: RawHandle) -> i32;
    fn GetVolumePathNamesForVolumeNameW(volume: *const u16, names: *mut u16, len: u32, got: *mut u32) -> i32;
    fn GetSystemWindowsDirectoryW(to: *mut u16, len: u32) -> u32;
}

fn control(f: &File, code: u32, input: &[u8], out: &mut [u8]) -> std::io::Result<usize> {
    let mut got = 0u32;
    // SAFETY: the handle is open as long as `f` is; both buffers live through the call with their own lengths; no OVERLAPPED,
    // as the file was opened without FILE_FLAG_OVERLAPPED.
    let ok = unsafe {
        DeviceIoControl(f.as_raw_handle(), code, input.as_ptr().cast(), input.len() as u32, out.as_mut_ptr().cast(), out.len() as u32, &mut got, std::ptr::null_mut())
    };
    if ok == 0 { Err(std::io::Error::last_os_error()) } else { Ok((got as usize).min(out.len())) }
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// STORAGE_DEVICE_DESCRIPTOR: names, serial, on USB, removable. The stick itself wrote the words: they are not trusted.
pub(crate) fn descriptor(b: &[u8]) -> Option<(String, String, bool, bool)> {
    let word = |at: usize| -> Option<String> {
        let from = u32_at(b, at)? as usize;
        if from == 0 {
            return Some(String::new());
        }
        let s = b.get(from..)?;
        let s = &s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())];
        Some(String::from_utf8_lossy(s).chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string())
    };
    let name = [word(12)?, word(16)?].join(" ").trim().to_string();
    Some((name, word(24)?, u32_at(b, 28)? == USB, *b.get(10)? != 0))
}

fn wide(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

/// Every volume: its name (`\\?\Volume{...}\`), the disks it lies on, where it is seen.
fn volumes() -> Vec<(String, Vec<u32>, Vec<String>)> {
    let (mut out, mut name) = (Vec::new(), [0u16; 128]);
    // SAFETY: the buffer and its length in letters; the handle is closed below.
    let h = unsafe { FindFirstVolumeW(name.as_mut_ptr(), name.len() as u32) };
    if h as isize == -1 {
        return out;
    }
    loop {
        let v = wide(&name);
        let mut paths = [0u16; 2048];
        let mut got = 0;
        // SAFETY: `name` ends with a NUL as the call that filled it left it; the other buffer with its length in letters.
        let ok = unsafe { GetVolumePathNamesForVolumeNameW(name.as_ptr(), paths.as_mut_ptr(), paths.len() as u32, &mut got) };
        let paths = if ok == 0 { vec![] } else { paths.split(|c| *c == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect() };
        out.push((v.clone(), on_disks(&v), paths));
        // SAFETY: as the first.
        if unsafe { FindNextVolumeW(h, name.as_mut_ptr(), name.len() as u32) } == 0 {
            break;
        }
    }
    // SAFETY: the handle FindFirstVolumeW gave, closed once.
    unsafe { FindVolumeClose(h) };
    out
}

/// VOLUME_DISK_EXTENTS: a count, then for each part of the volume 24 bytes, its disk's number first.
fn on_disks(volume: &str) -> Vec<u32> {
    let Ok(f) = OpenOptions::new().access_mode(0).share_mode(SHARE_ALL).open(volume.trim_end_matches('\\')) else { return vec![] };
    let mut b = [0u8; 8 + 24 * 32];
    let Ok(got) = control(&f, DISK_EXTENTS, &[], &mut b) else { return vec![] };
    extents(&b[..got])
}

pub(crate) fn extents(b: &[u8]) -> Vec<u32> {
    let n = u32_at(b, 0).unwrap_or(0) as usize;
    (0..n.min(32)).map_while(|i| b.get(8 + i * 24..32 + i * 24).and_then(|e| u32_at(e, 0))).collect()
}

pub fn list() -> Result<Vec<Disk>, Error> {
    let vs = volumes();
    // Where Windows is, and where this program runs from.
    let mut dir = [0u16; 512];
    // SAFETY: the buffer with its length in letters.
    unsafe { GetSystemWindowsDirectoryW(dir.as_mut_ptr(), dir.len() as u32) };
    let homes = [Some(wide(&dir)), std::env::current_exe().ok().map(|p| p.to_string_lossy().trim_start_matches(r"\\?\").to_string())];
    let homes: Vec<String> = homes.into_iter().flatten().map(|h| h.to_lowercase()).collect();
    if vs.is_empty() || homes[0].is_empty() {
        // Without knowing which disk is Windows' own, none is offered.
        return Err(Error::Io { doing: "looking at the disks", at: 0, why: "Windows does not say which volume is on which disk".into() });
    }
    Ok((0..DISKS_MAX).filter_map(|n| one(n, &vs, &homes)).collect())
}

fn one(n: u32, vs: &[(String, Vec<u32>, Vec<String>)], homes: &[String]) -> Option<Disk> {
    let path = format!(r"\\.\PhysicalDrive{n}");
    let f = OpenOptions::new().access_mode(0).share_mode(SHARE_ALL).open(&path).ok()?;
    let mut b = [0u8; 1024];
    // STORAGE_PROPERTY_QUERY: StorageDeviceProperty, PropertyStandardQuery.
    let got = control(&f, QUERY_PROPERTY, &[0; 12], &mut b).ok()?;
    let (name, serial, usb, removable) = descriptor(&b[..got])?;
    let mut g = [0u8; 256];
    // An empty card reader has no geometry.
    let (sector, bytes) = match control(&f, GEOMETRY_EX, &[], &mut g) {
        Ok(got) if got >= 32 => (u32_at(&g, 20)?, u64::from_le_bytes(g[24..32].try_into().ok()?)),
        _ => (0, 0),
    };
    let mine: Vec<_> = vs.iter().filter(|v| v.1.contains(&n)).collect();
    let volumes: Vec<String> = mine.iter().flat_map(|v| v.2.clone()).collect();
    let system = volumes.iter().any(|v| homes.iter().any(|h| h.starts_with(&v.to_lowercase())))
        // A volume over several disks is no stick's.
        || mine.iter().any(|v| v.1.iter().any(|d| *d != n));
    // ERROR_WRITE_PROTECT (19); any other answer is no answer, and the write itself will say.
    let read_only = bytes != 0 && control(&f, IS_WRITABLE, &[], &mut []).is_err_and(|e| e.raw_os_error() == Some(19));
    Some(Disk { path, name, serial, bytes, sector, usb, removable, read_only, system, volumes })
}

/// The stick, held by this program alone.
pub struct Held {
    f: File,
    bytes: u64,
    /// Its volumes, locked: let go when these are closed, after the stick's own file.
    _locked: Vec<File>,
}

pub fn open(chosen: &Disk) -> Result<Held, Error> {
    let find = || list().map(|l| l.into_iter().find(|d| d.path == chosen.path));
    let now = find()?.ok_or(Error::Changed)?;
    if !same(chosen, &now) {
        return Err(Error::Changed);
    }
    if let Some(e) = refuse(&now) {
        return Err(e);
    }
    let io = |doing: &'static str| move |e: std::io::Error| match e.raw_os_error() {
        // ACCESS_DENIED, SHARING_VIOLATION, LOCK_VIOLATION.
        Some(5) => Error::NotAllowed,
        Some(32 | 33) => Error::InUse,
        _ if e.kind() == ErrorKind::NotFound => Error::Changed,
        _ => Error::Io { doing, at: 0, why: e.to_string() },
    };
    let f = OpenOptions::new().read(true).write(true).share_mode(3).custom_flags(NO_BUFFERING | WRITE_THROUGH).open(&now.path).map_err(io("opening the stick"))?;
    let n: u32 = now.path.trim_start_matches(r"\\.\PhysicalDrive").parse().map_err(|_| Error::Changed)?;
    let mut locked = Vec::new();
    for (v, ..) in volumes().into_iter().filter(|v| v.1.contains(&n)) {
        let vf = OpenOptions::new().read(true).write(true).share_mode(3).open(v.trim_end_matches('\\')).map_err(io("locking the stick"))?;
        // An indexer or a virus scanner may have it for a moment: three seconds of asking, then a person has to close something.
        let mut tries = 0;
        while let Err(e) = control(&vf, LOCK_VOLUME, &[], &mut []) {
            tries += 1;
            if tries == 15 {
                return Err(if e.raw_os_error() == Some(5) { Error::InUse } else { io("locking the stick")(e) });
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        control(&vf, DISMOUNT_VOLUME, &[], &mut []).map_err(io("taking the stick's drives off"))?;
        locked.push(vf);
    }
    // While it is held open its number stays its own: asked once more now.
    if !find()?.is_some_and(|d| same(chosen, &d)) {
        return Err(Error::Changed);
    }
    Ok(Held { f, bytes: now.bytes, _locked: locked })
}

impl Held {
    /// Out of Windows' hands, so that it neither offers to format the stick nor writes a folder of its own on it.
    pub fn eject(self) -> Result<(), String> {
        control(&self.f, EJECT_MEDIA, &[], &mut []).map(|_| ()).map_err(|e| e.to_string())
    }
}

impl Stick for Held {
    fn bytes(&self) -> u64 {
        self.bytes
    }
    fn write_at(&mut self, mut at: u64, mut data: &[u8]) -> Result<(), String> {
        while !data.is_empty() {
            match self.f.seek_write(data, at).map_err(|e| e.to_string())? {
                0 => return Err("nothing more is taken".into()),
                n => (data, at) = (&data[n..], at + n as u64),
            }
        }
        Ok(())
    }
    fn read_at(&mut self, mut at: u64, mut data: &mut [u8]) -> Result<(), String> {
        while !data.is_empty() {
            match self.f.seek_read(data, at).map_err(|e| e.to_string())? {
                0 => return Err("it ends early".into()),
                n => (data, at) = (&mut data[n..], at + n as u64),
            }
        }
        Ok(())
    }
    fn flush(&mut self) -> Result<(), String> {
        self.f.sync_all().map_err(|e| e.to_string())
    }
}
