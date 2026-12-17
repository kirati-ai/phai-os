//! A folder of secrets closed to everyone but its owner: a browser's profile, a program's keys.
//!
//! - **Windows**: the folder's DACL is made the person's own account and SYSTEM alone (full
//!   control, inherited by what is in it), protected from what the folders above it grant. What
//!   it was before (the profile under the person's home usually grants Administrators as well) is
//!   replaced, and Windows carries the new one down to every file and folder in it that inherits.
//!   SYSTEM is kept: it reads every file anyway (backup, the indexer), so leaving it out closes
//!   nothing and breaks backups.
//! - **Unix**: `0700`; a folder owned by another account is refused, never changed.
//!
//! [`close_folder`] looks first and changes nothing when the folder is closed already, so a
//! program can call it at every start.

use std::io;
use std::path::Path;

/// What [`close_folder`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// Only its owner could reach it already.
    Already,
    /// Others could; now they cannot.
    Now,
}

/// Closes `dir` (which must be there) to everyone but the person running this program.
pub fn close_folder(dir: &Path) -> io::Result<Closed> {
    if !std::fs::metadata(dir)?.is_dir() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a folder"));
    }
    imp::close(dir)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;

    use super::Closed;

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER: u32 = 1;
    const WIN_LOCAL_SYSTEM_SID: u32 = 22;
    const SECURITY_MAX_SID_SIZE: usize = 68;
    const SE_FILE_OBJECT: u32 = 1;
    const DACL_SECURITY_INFORMATION: u32 = 0x0000_0004;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;
    const SE_DACL_PROTECTED: u16 = 0x1000;
    const ACL_REVISION: u32 = 2;
    const OBJECT_INHERIT_ACE: u32 = 0x1;
    const CONTAINER_INHERIT_ACE: u32 = 0x2;
    const FILE_ALL_ACCESS: u32 = 0x001F_01FF;
    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;

    #[repr(C)]
    struct Acl {
        revision: u8,
        sbz1: u8,
        size: u16,
        count: u16,
        sbz2: u16,
    }

    #[repr(C)]
    struct AceHeader {
        kind: u8,
        flags: u8,
        size: u16,
    }

    #[repr(C)]
    struct AllowedAce {
        header: AceHeader,
        mask: u32,
        sid_start: u32,
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn GetTokenInformation(token: *mut c_void, class: u32, info: *mut c_void, len: u32, needed: *mut u32) -> i32;
        fn CreateWellKnownSid(kind: u32, domain: *mut c_void, sid: *mut c_void, size: *mut u32) -> i32;
        fn GetLengthSid(sid: *mut c_void) -> u32;
        fn EqualSid(a: *mut c_void, b: *mut c_void) -> i32;
        fn IsValidSid(sid: *mut c_void) -> i32;
        fn InitializeAcl(acl: *mut Acl, len: u32, revision: u32) -> i32;
        fn AddAccessAllowedAceEx(acl: *mut Acl, revision: u32, flags: u32, mask: u32, sid: *mut c_void) -> i32;
        fn GetAce(acl: *mut Acl, index: u32, ace: *mut *mut c_void) -> i32;
        fn GetSecurityDescriptorControl(sd: *mut c_void, control: *mut u16, revision: *mut u32) -> i32;
        fn GetNamedSecurityInfoW(
            name: *const u16,
            kind: u32,
            info: u32,
            owner: *mut *mut c_void,
            group: *mut *mut c_void,
            dacl: *mut *mut Acl,
            sacl: *mut *mut Acl,
            sd: *mut *mut c_void,
        ) -> u32;
        fn SetNamedSecurityInfoW(
            name: *const u16,
            kind: u32,
            info: u32,
            owner: *mut c_void,
            group: *mut c_void,
            dacl: *mut Acl,
            sacl: *mut Acl,
        ) -> u32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(handle: *mut c_void) -> i32;
        fn LocalFree(memory: *mut c_void) -> *mut c_void;
    }

    fn last_error() -> io::Error {
        io::Error::last_os_error()
    }

    /// The SID of the account this process runs as, copied out of its token.
    fn user_sid() -> io::Result<Vec<u8>> {
        let mut token = null_mut();
        // SAFETY: our own process's pseudo-handle; the token handle is closed below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(last_error());
        }
        // u64 elements: TOKEN_USER holds a pointer, so the buffer is aligned for one
        let mut buf = vec![0u64; 64];
        let mut needed = 0u32;
        // SAFETY: the buffer is 512 writable bytes and its length is said; a TOKEN_USER and the
        // SID it points to (inside the same buffer) fit in far less.
        let ok = unsafe {
            GetTokenInformation(token, TOKEN_USER, buf.as_mut_ptr().cast(), (buf.len() * 8) as u32, &mut needed)
        };
        // SAFETY: the handle from OpenProcessToken, closed once.
        unsafe { CloseHandle(token) };
        if ok == 0 {
            return Err(last_error());
        }
        // TOKEN_USER begins with SID_AND_ATTRIBUTES, whose first field is the SID's pointer
        let sid = buf[0] as usize as *mut c_void;
        // SAFETY: the SID is inside `buf`, alive here; it is checked, measured and copied.
        unsafe {
            if sid.is_null() || IsValidSid(sid) == 0 {
                return Err(io::Error::other("the token has no valid user SID"));
            }
            let len = GetLengthSid(sid) as usize;
            Ok(std::slice::from_raw_parts(sid as *const u8, len).to_vec())
        }
    }

    fn system_sid() -> io::Result<Vec<u8>> {
        let mut sid = vec![0u8; SECURITY_MAX_SID_SIZE];
        let mut size = sid.len() as u32;
        // SAFETY: a buffer of SECURITY_MAX_SID_SIZE bytes, its size said.
        if unsafe { CreateWellKnownSid(WIN_LOCAL_SYSTEM_SID, null_mut(), sid.as_mut_ptr().cast(), &mut size) } == 0 {
            return Err(last_error());
        }
        sid.truncate(size as usize);
        Ok(sid)
    }

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Whether the DACL is protected and allows no one but `ours`.
    fn is_closed(name: &[u16], ours: &mut [Vec<u8>]) -> io::Result<bool> {
        let mut dacl: *mut Acl = null_mut();
        let mut sd: *mut c_void = null_mut();
        // SAFETY: the name is NUL-terminated; Windows allocates the descriptor (freed below with
        // LocalFree) and points `dacl` into it.
        let error = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                &mut dacl,
                null_mut(),
                &mut sd,
            )
        };
        if error != 0 {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
        // SAFETY: `sd` and `dacl` are Windows' own, alive until LocalFree; each ACE is read through
        // GetAce within the ACL's own count.
        let closed = unsafe {
            let mut control = 0u16;
            let mut revision = 0u32;
            let protected = GetSecurityDescriptorControl(sd, &mut control, &mut revision) != 0 &&
                control & SE_DACL_PROTECTED != 0;
            // a null DACL lets everyone in
            let mut closed = protected && !dacl.is_null();
            if closed {
                for i in 0..(*dacl).count as u32 {
                    let mut ace = null_mut();
                    if GetAce(dacl, i, &mut ace) == 0 {
                        closed = false;
                        break;
                    }
                    let header = &*(ace as *const AceHeader);
                    if header.kind != ACCESS_ALLOWED_ACE_TYPE {
                        // a deny ACE takes away; any other allowing kind (object, callback) is
                        // not one we write: the folder is made again
                        if header.kind == 1 {
                            continue;
                        }
                        closed = false;
                        break;
                    }
                    let sid = std::ptr::addr_of_mut!((*(ace as *mut AllowedAce)).sid_start).cast::<c_void>();
                    if !ours.iter_mut().any(|o| EqualSid(sid, o.as_mut_ptr().cast()) != 0) {
                        closed = false;
                        break;
                    }
                }
            }
            LocalFree(sd);
            closed
        };
        Ok(closed)
    }

    pub(super) fn close(dir: &Path) -> io::Result<Closed> {
        let name = wide(dir);
        let mut ours = [user_sid()?, system_sid()?];
        if is_closed(&name, &mut ours)? {
            return Ok(Closed::Already);
        }
        let ace = std::mem::size_of::<AllowedAce>() - 4;
        let size = std::mem::size_of::<Acl>() + ours.iter().map(|s| ace + s.len()).sum::<usize>();
        // u32 elements: an ACL is DWORD-aligned
        let mut buf = vec![0u32; size.div_ceil(4)];
        let acl = buf.as_mut_ptr().cast::<Acl>();
        // SAFETY: `buf` is at least `size` bytes, as InitializeAcl is told; each SID is valid and
        // alive; SetNamedSecurityInfoW copies the ACL before it returns.
        unsafe {
            if InitializeAcl(acl, (buf.len() * 4) as u32, ACL_REVISION) == 0 {
                return Err(last_error());
            }
            for sid in ours.iter_mut() {
                if AddAccessAllowedAceEx(acl, ACL_REVISION, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE, FILE_ALL_ACCESS, sid.as_mut_ptr().cast()) == 0 {
                    return Err(last_error());
                }
            }
            let error = SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null_mut(),
            );
            if error != 0 {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
        }
        Ok(Closed::Now)
    }
}

#[cfg(unix)]
mod imp {
    use std::io;
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::path::Path;

    use super::Closed;

    extern "C" {
        fn geteuid() -> u32;
    }

    pub(super) fn close(dir: &Path) -> io::Result<Closed> {
        let meta = std::fs::metadata(dir)?;
        // SAFETY: geteuid takes nothing and cannot fail.
        if meta.uid() != unsafe { geteuid() } {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the folder belongs to another account"));
        }
        if meta.mode() & 0o077 == 0 {
            return Ok(Closed::Already);
        }
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        Ok(Closed::Now)
    }
}

#[cfg(not(any(windows, unix)))]
mod imp {
    use std::io;
    use std::path::Path;

    use super::Closed;

    pub(super) fn close(_dir: &Path) -> io::Result<Closed> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "no way to close a folder here"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(std::path::PathBuf);
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_folder_is_closed_once_and_then_found_closed() {
        let dir = Folder(std::env::temp_dir().join(format!("phai-secret-folder-{}", std::process::id())));
        let _ = std::fs::remove_dir_all(&dir.0);
        std::fs::create_dir_all(dir.0.join("inside")).unwrap();
        std::fs::write(dir.0.join("inside").join("key"), b"k").unwrap();
        // the temporary folder grants others (Administrators, or 0755 by umask): open first
        assert_eq!(close_folder(&dir.0).unwrap(), Closed::Now);
        assert_eq!(close_folder(&dir.0).unwrap(), Closed::Already);
        // still ours to use
        std::fs::write(dir.0.join("inside").join("key"), b"k2").unwrap();
        assert_eq!(std::fs::read(dir.0.join("inside").join("key")).unwrap(), b"k2");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&dir.0).unwrap().permissions().mode() & 0o777, 0o700);
            std::fs::set_permissions(&dir.0, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert_eq!(close_folder(&dir.0).unwrap(), Closed::Now);
        }
        assert!(close_folder(&dir.0.join("inside").join("key")).is_err(), "a file is not a folder");
        assert!(close_folder(&dir.0.join("not-there")).is_err());
    }

    /// A folder of another account is refused, never changed (run only as an ordinary account:
    /// as root `/` would be ours).
    #[cfg(unix)]
    #[test]
    fn another_accounts_folder_is_refused() {
        extern "C" {
            fn geteuid() -> u32;
        }
        // SAFETY: geteuid takes nothing and cannot fail.
        if unsafe { geteuid() } == 0 {
            return;
        }
        let error = close_folder(std::path::Path::new("/")).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    }
}
