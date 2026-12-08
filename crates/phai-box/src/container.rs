//! An AppContainer: the wall Windows gives a process when it is made (Microsoft's documentation:
//! "AppContainer isolation", `CreateAppContainerProfile`, `SECURITY_CAPABILITIES`,
//! `UpdateProcThreadAttribute`). A process in one has no capabilities, so:
//! - none of the person's files, nor any file not given to the container by name (the program's
//!   own files are given with [`Container::grant_read`]; Windows' own and its fonts are readable
//!   to every container);
//! - no network (no `internetClient`): fetching is the browser's;
//! - no other process: the child's own process and thread objects are given to the person and
//!   the system only, never to the container, so two children of the same container cannot open
//!   each other (one site's process cannot reach another's);
//! - no process of its own (`PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`), on top of the job
//!   object [`crate::windows::enter`] puts up inside it;
//! - only the handles given to it ([`Container::spawn`]'s `inherit`), never the rest the parent
//!   happens to have made inheritable.
//!
//! Low integrity comes with it, so it cannot write to anything above it either.

use std::ffi::{c_void, OsStr, OsString};
use std::io;
use std::os::windows::ffi::OsStrExt;
#[cfg(test)]
use std::os::windows::ffi::OsStringExt;
use std::path::Path;

pub type Handle = *mut c_void;

#[repr(C)]
struct SecurityCapabilities {
    app_container_sid: *mut c_void,
    capabilities: *mut c_void,
    capability_count: u32,
    reserved: u32,
}

#[repr(C)]
struct StartupInfo {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_count_chars: u32,
    y_count_chars: u32,
    fill_attribute: u32,
    flags: u32,
    show_window: u16,
    reserved2_size: u16,
    reserved2: *mut u8,
    std_input: Handle,
    std_output: Handle,
    std_error: Handle,
}

#[repr(C)]
struct StartupInfoEx {
    startup: StartupInfo,
    attributes: *mut c_void,
}

#[repr(C)]
struct ProcessInformation {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

#[repr(C)]
struct Trustee {
    multiple: *mut c_void,
    multiple_operation: u32,
    form: u32,
    kind: u32,
    name: *mut c_void,
}

#[repr(C)]
struct ExplicitAccess {
    permissions: u32,
    mode: u32,
    inheritance: u32,
    trustee: Trustee,
}

#[link(name = "userenv")]
extern "system" {
    fn CreateAppContainerProfile(name: *const u16, display: *const u16, description: *const u16, caps: *const c_void, count: u32, sid: *mut *mut c_void) -> i32;
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut *mut c_void) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn FreeSid(sid: *mut c_void) -> *mut c_void;
    fn ConvertSidToStringSidW(sid: *mut c_void, out: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl: *const u16, revision: u32, sd: *mut *mut c_void, size: *mut u32) -> i32;
    fn GetSecurityDescriptorDacl(sd: *mut c_void, present: *mut i32, dacl: *mut *mut c_void, defaulted: *mut i32) -> i32;
    fn SetSecurityInfo(handle: Handle, kind: u32, info: u32, owner: *mut c_void, group: *mut c_void, dacl: *mut c_void, sacl: *mut c_void) -> u32;
    fn GetFileSecurityW(path: *const u16, info: u32, sd: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn SetFileSecurityW(path: *const u16, info: u32, sd: *mut c_void) -> i32;
    fn GetAclInformation(acl: *mut c_void, info: *mut c_void, size: u32, class: u32) -> i32;
    fn GetAce(acl: *mut c_void, index: u32, ace: *mut *mut c_void) -> i32;
    fn EqualSid(a: *mut c_void, b: *mut c_void) -> i32;
    fn SetEntriesInAclW(count: u32, entries: *const ExplicitAccess, old: *mut c_void, new: *mut *mut c_void) -> u32;
    fn InitializeSecurityDescriptor(sd: *mut c_void, revision: u32) -> i32;
    fn SetSecurityDescriptorDacl(sd: *mut c_void, present: i32, dacl: *mut c_void, defaulted: i32) -> i32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(token: Handle, class: u32, info: *mut c_void, size: u32, needed: *mut u32) -> i32;
}

extern "system" {
    fn LocalFree(mem: *mut c_void) -> *mut c_void;
    fn CloseHandle(h: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn GetStdHandle(which: u32) -> Handle;
    fn DuplicateHandle(sp: Handle, s: Handle, tp: Handle, t: *mut Handle, access: u32, inherit: i32, options: u32) -> i32;
    fn InitializeProcThreadAttributeList(list: *mut c_void, count: u32, flags: u32, size: *mut usize) -> i32;
    fn UpdateProcThreadAttribute(list: *mut c_void, flags: u32, attribute: usize, value: *const c_void, size: usize, prev: *mut c_void, ret: *mut usize) -> i32;
    fn DeleteProcThreadAttributeList(list: *mut c_void);
    fn CreateProcessW(app: *const u16, cmd: *mut u16, pa: *mut c_void, ta: *mut c_void, inherit: i32, flags: u32, env: *const c_void, cwd: *const u16, si: *mut StartupInfoEx, pi: *mut ProcessInformation) -> i32;
    fn ResumeThread(thread: Handle) -> u32;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
}

const ALREADY_EXISTS: i32 = 0x8007_00B7_u32 as i32;
const SE_KERNEL_OBJECT: u32 = 6;
const DACL_INFO: u32 = 4;
const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
const PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES: usize = 0x0002_0009;
const PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY: usize = 0x0002_000E;
const CHILD_PROCESS_RESTRICTED: u32 = 1;
const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;
const CREATE_SUSPENDED: u32 = 0x0000_0004;
const STARTF_USESTDHANDLES: u32 = 0x0000_0100;
const DUPLICATE_SAME_ACCESS: u32 = 2;
// FILE_GENERIC_READ | FILE_GENERIC_EXECUTE: open, read, map to run (a file)
const READ_AND_RUN: u32 = 0x0012_0089 | 0x0012_00A0;
// FILE_GENERIC_EXECUTE alone: pass through to a file given by name, never list (a folder)
const PASS_THROUGH: u32 = 0x0012_00A0;
const GRANT_ACCESS: u32 = 1;
const SET_ACCESS: u32 = 2;
const TRUSTEE_IS_SID: u32 = 0;
const TRUSTEE_IS_WELL_KNOWN_GROUP: u32 = 5;
const ACL_SIZE_INFORMATION: u32 = 2;
const TOKEN_QUERY: u32 = 8;
const TOKEN_USER: u32 = 1;

fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

fn last() -> io::Error {
    io::Error::last_os_error()
}

fn hresult(hr: i32) -> io::Error {
    io::Error::other(format!("HRESULT {hr:#010x}"))
}

/// A named AppContainer of this person's (made the first time, found after).
pub struct Container {
    sid: *mut c_void,
}

// SAFETY: the SID is only read after it is made
unsafe impl Send for Container {}
unsafe impl Sync for Container {}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: a SID the AppContainer functions allocated
        unsafe { FreeSid(self.sid) };
    }
}

impl Container {
    /// The container `name` (letters, digits and dots, as `phai.browser.site`), made with
    /// `display` as its name for people the first time.
    pub fn open(name: &str, display: &str) -> io::Result<Container> {
        let n = wide(OsStr::new(name));
        let d = wide(OsStr::new(display));
        let mut sid = std::ptr::null_mut();
        // SAFETY: NUL-ended strings; the SID is ours to free
        let hr = unsafe { CreateAppContainerProfile(n.as_ptr(), d.as_ptr(), d.as_ptr(), std::ptr::null(), 0, &mut sid) };
        if hr == ALREADY_EXISTS {
            // SAFETY: as above
            let hr = unsafe { DeriveAppContainerSidFromAppContainerName(n.as_ptr(), &mut sid) };
            if hr != 0 {
                return Err(hresult(hr));
            }
        } else if hr != 0 {
            return Err(hresult(hr));
        }
        Ok(Container { sid })
    }

    /// The container's SID as text (`S-1-15-2-...`), for a security descriptor.
    pub fn sid_string(&self) -> io::Result<String> {
        sid_string(self.sid)
    }

    /// A security descriptor (SDDL) for what this program shares with its children (pipes):
    /// the system, the person and this container may use it, at low integrity.
    pub fn shared_sddl(&self) -> io::Result<String> {
        Ok(format!("D:P(A;;GA;;;SY)(A;;GA;;;{})(A;;GA;;;{})S:(ML;;NW;;;LW)", user_sid_string()?, self.sid_string()?))
    }

    /// Lets the container read and run the file `path`, or pass through the folder `path` to
    /// the files in it it was given (never list it): that object alone, nothing under it, so a
    /// folder's other files stay closed and nothing is walked. Whether it had to
    /// be given (false: it was already). The ACL of a file of the person's is changed: only for
    /// the program's own files.
    pub fn grant_read(&self, path: &Path) -> io::Result<bool> {
        let p = wide(path.as_os_str());
        // SAFETY: buffers of the sizes Windows asks for; every pointer from it freed below
        unsafe {
            let mut needed = 0u32;
            GetFileSecurityW(p.as_ptr(), DACL_INFO, std::ptr::null_mut(), 0, &mut needed);
            if needed == 0 {
                return Err(last());
            }
            let mut sd = vec![0u8; needed as usize];
            if GetFileSecurityW(p.as_ptr(), DACL_INFO, sd.as_mut_ptr().cast(), needed, &mut needed) == 0 {
                return Err(last());
            }
            let (mut present, mut defaulted, mut dacl) = (0, 0, std::ptr::null_mut());
            if GetSecurityDescriptorDacl(sd.as_mut_ptr().cast(), &mut present, &mut dacl, &mut defaulted) == 0 {
                return Err(last());
            }
            if present == 0 || dacl.is_null() {
                // no DACL: everyone may already
                return Ok(false);
            }
            let wanted = if path.is_dir() { PASS_THROUGH } else { READ_AND_RUN };
            let had = acl_names(dacl, self.sid);
            if had == Some(wanted) {
                return Ok(false);
            }
            let entry = ExplicitAccess {
                permissions: wanted,
                // given anew, or what it had before replaced (more than it needs, from an
                // older version)
                mode: if had.is_some() { SET_ACCESS } else { GRANT_ACCESS },
                inheritance: 0,
                trustee: Trustee { multiple: std::ptr::null_mut(), multiple_operation: 0, form: TRUSTEE_IS_SID, kind: TRUSTEE_IS_WELL_KNOWN_GROUP, name: self.sid },
            };
            let mut new = std::ptr::null_mut();
            let e = SetEntriesInAclW(1, &entry, dacl, &mut new);
            if e != 0 {
                return Err(io::Error::from_raw_os_error(e as i32));
            }
            // an absolute descriptor with only the DACL; SetFileSecurityW (unlike
            // SetNamedSecurityInfo) walks nothing under a folder
            let mut abs = [0u64; 8];
            let ok = InitializeSecurityDescriptor(abs.as_mut_ptr().cast(), 1) != 0
                && SetSecurityDescriptorDacl(abs.as_mut_ptr().cast(), 1, new, 0) != 0
                && SetFileSecurityW(p.as_ptr(), DACL_INFO, abs.as_mut_ptr().cast()) != 0;
            let err = last();
            LocalFree(new);
            if ok { Ok(true) } else { Err(err) }
        }
    }

    /// Starts `exe` with `args` in the container, its environment this process's with `env`
    /// added (or changed). Only the handles in `inherit` (and the standard ones) reach it.
    /// It cannot start programs, and no other process in the container can open it.
    pub fn spawn(&self, exe: &Path, args: &[OsString], env: &[(OsString, OsString)], inherit: &[Handle]) -> io::Result<Child> {
        let exe_w = wide(exe.as_os_str());
        let mut command = command_line(exe.as_os_str(), args);
        let block = environment(env);
        // SAFETY: every structure the size Windows reads; the attribute list made, used and
        // deleted here; the handles duplicated here closed here
        unsafe {
            // the standard handles, made inheritable copies, so the list can name them
            let mut std_handles: [Handle; 3] = [std::ptr::null_mut(); 3];
            let mut listed: Vec<Handle> = Vec::new();
            for (i, which) in [-10i32 as u32, -11i32 as u32, -12i32 as u32].into_iter().enumerate() {
                let h = GetStdHandle(which);
                if h.is_null() || h as isize == -1 {
                    continue;
                }
                let mut copy = std::ptr::null_mut();
                if DuplicateHandle(GetCurrentProcess(), h, GetCurrentProcess(), &mut copy, 0, 1, DUPLICATE_SAME_ACCESS) != 0 {
                    std_handles[i] = copy;
                    listed.push(copy);
                }
            }
            let ours = listed.len();
            listed.extend(inherit.iter().copied().filter(|h| !h.is_null()));
            let close_ours = |listed: &[Handle]| {
                for h in &listed[..ours] {
                    CloseHandle(*h);
                }
            };

            let mut size = 0usize;
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 3, 0, &mut size);
            let mut list = vec![0u64; size.div_ceil(8)];
            let lp = list.as_mut_ptr().cast::<c_void>();
            if InitializeProcThreadAttributeList(lp, 3, 0, &mut size) == 0 {
                let e = last();
                close_ours(&listed);
                return Err(e);
            }
            let caps = SecurityCapabilities { app_container_sid: self.sid, capabilities: std::ptr::null_mut(), capability_count: 0, reserved: 0 };
            let policy = CHILD_PROCESS_RESTRICTED;
            let mut ok = UpdateProcThreadAttribute(lp, 0, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, (&caps as *const SecurityCapabilities).cast(), std::mem::size_of::<SecurityCapabilities>(), std::ptr::null_mut(), std::ptr::null_mut()) != 0
                && UpdateProcThreadAttribute(lp, 0, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, (&policy as *const u32).cast(), 4, std::ptr::null_mut(), std::ptr::null_mut()) != 0;
            if ok && !listed.is_empty() {
                ok = UpdateProcThreadAttribute(lp, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST, listed.as_ptr().cast(), listed.len() * std::mem::size_of::<Handle>(), std::ptr::null_mut(), std::ptr::null_mut()) != 0;
            }
            if !ok {
                let e = last();
                DeleteProcThreadAttributeList(lp);
                close_ours(&listed);
                return Err(e);
            }

            let mut si: StartupInfoEx = std::mem::zeroed();
            si.startup.cb = std::mem::size_of::<StartupInfoEx>() as u32;
            if ours > 0 {
                si.startup.flags = STARTF_USESTDHANDLES;
                si.startup.std_input = std_handles[0];
                si.startup.std_output = std_handles[1];
                si.startup.std_error = std_handles[2];
            }
            si.attributes = lp;
            let mut pi: ProcessInformation = std::mem::zeroed();
            let made = CreateProcessW(
                exe_w.as_ptr(),
                command.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                !listed.is_empty() as i32,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED,
                block.as_ptr().cast(),
                std::ptr::null(),
                &mut si,
                &mut pi,
            ) != 0;
            let e = last();
            DeleteProcThreadAttributeList(lp);
            close_ours(&listed);
            if !made {
                return Err(e);
            }
            // its own process and thread: the person and the system only, never the container
            // (another child of it could otherwise open this one)
            if let Err(e) = keep_to_the_person(pi.process).and_then(|_| keep_to_the_person(pi.thread)) {
                TerminateProcess(pi.process, 1);
                CloseHandle(pi.thread);
                CloseHandle(pi.process);
                return Err(e);
            }
            ResumeThread(pi.thread);
            CloseHandle(pi.thread);
            Ok(Child { process: pi.process, pid: pi.process_id })
        }
    }
}

/// A process started in a container.
pub struct Child {
    process: Handle,
    pid: u32,
}

// SAFETY: a process handle, usable from any thread
unsafe impl Send for Child {}

impl Child {
    pub fn pid(&self) -> u32 {
        self.pid
    }
    /// Ends it at once.
    pub fn kill(&mut self) {
        // SAFETY: our own process handle
        unsafe { TerminateProcess(self.process, 1) };
    }
    /// Whether it has ended.
    pub fn ended(&mut self) -> bool {
        // SAFETY: as above
        unsafe { WaitForSingleObject(self.process, 0) == 0 }
    }
    /// Waits for it to end.
    pub fn wait(&mut self) {
        // SAFETY: as above
        unsafe { WaitForSingleObject(self.process, u32::MAX) };
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // SAFETY: closed once
        unsafe { CloseHandle(self.process) };
    }
}

/// What an ACL allows `sid`, if it names it.
unsafe fn acl_names(acl: *mut c_void, sid: *mut c_void) -> Option<u32> {
    // ACL_SIZE_INFORMATION: AceCount, AclBytesInUse, AclBytesFree
    let mut info = [0u32; 3];
    // SAFETY: the caller's ACL; a buffer of the class's size
    unsafe {
        if GetAclInformation(acl, info.as_mut_ptr().cast(), 12, ACL_SIZE_INFORMATION) == 0 {
            return None;
        }
        for i in 0..info[0] {
            let mut ace = std::ptr::null_mut();
            if GetAce(acl, i, &mut ace) == 0 {
                continue;
            }
            // ACE_HEADER (4 bytes), the mask (4), then the SID, for allowed and denied ACEs
            let kind = *(ace as *const u8);
            if kind == 0 && EqualSid((ace as *mut u8).add(8).cast(), sid) != 0 {
                return Some(*((ace as *const u8).add(4) as *const u32));
            }
        }
    }
    None
}

/// Gives a kernel object's access to the system and this person only.
///
/// # Safety
/// `object` is a handle this process holds with `WRITE_DAC`.
unsafe fn keep_to_the_person(object: Handle) -> io::Result<()> {
    let sddl = format!("D:P(A;;GA;;;SY)(A;;GA;;;{})", user_sid_string()?);
    let w = wide(OsStr::new(&sddl));
    // SAFETY: a NUL-ended string; the descriptor freed below; a handle with WRITE_DAC
    unsafe {
        let mut sd = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(w.as_ptr(), 1, &mut sd, std::ptr::null_mut()) == 0 {
            return Err(last());
        }
        let (mut present, mut defaulted, mut dacl) = (0, 0, std::ptr::null_mut());
        GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted);
        let e = SetSecurityInfo(object, SE_KERNEL_OBJECT, DACL_INFO, std::ptr::null_mut(), std::ptr::null_mut(), dacl, std::ptr::null_mut());
        LocalFree(sd);
        if e != 0 {
            return Err(io::Error::from_raw_os_error(e as i32));
        }
    }
    Ok(())
}

fn sid_string(sid: *mut c_void) -> io::Result<String> {
    // SAFETY: a valid SID; the string freed with LocalFree
    unsafe {
        let mut out = std::ptr::null_mut();
        if ConvertSidToStringSidW(sid, &mut out) == 0 {
            return Err(last());
        }
        let mut n = 0;
        while *out.add(n) != 0 {
            n += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(out, n));
        LocalFree(out.cast());
        Ok(s)
    }
}

/// Inside an AppContainer, the folder its own pipes are in, as another process (or this one)
/// opens them: `\\.\pipe\Sessions\N\AppContainerNamedObjects\SID\` (a pipe made as
/// `\\.\pipe\LOCAL\name` is there).
pub fn own_pipe_folder() -> io::Result<String> {
    extern "system" {
        fn ProcessIdToSessionId(pid: u32, session: *mut u32) -> i32;
    }
    // SAFETY: this process's token, asked for its AppContainer SID (TokenAppContainerSid, 31)
    unsafe {
        let mut session = 0;
        if ProcessIdToSessionId(std::process::id(), &mut session) == 0 {
            return Err(last());
        }
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(last());
        }
        let mut buf = [0u64; 16];
        let mut needed = 0;
        let ok = GetTokenInformation(token, 31, buf.as_mut_ptr().cast(), 128, &mut needed) != 0;
        let e = last();
        CloseHandle(token);
        if !ok {
            return Err(e);
        }
        let sid = *(buf.as_ptr() as *const *mut c_void);
        if sid.is_null() {
            return Err(io::Error::other("not in an AppContainer"));
        }
        Ok(format!(r"\\.\pipe\Sessions\{session}\AppContainerNamedObjects\{}\", sid_string(sid)?))
    }
}

/// This person's SID as text (from this process's token).
pub fn user_sid_string() -> io::Result<String> {
    // SAFETY: this process's token, queried into a buffer of the size Windows asks for
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(last());
        }
        let mut needed = 0;
        GetTokenInformation(token, TOKEN_USER, std::ptr::null_mut(), 0, &mut needed);
        let mut buf = vec![0u64; (needed as usize).div_ceil(8).max(1)];
        let ok = GetTokenInformation(token, TOKEN_USER, buf.as_mut_ptr().cast(), needed, &mut needed) != 0;
        let e = last();
        CloseHandle(token);
        if !ok {
            return Err(e);
        }
        // TOKEN_USER: SID_AND_ATTRIBUTES { Sid, Attributes }
        sid_string(*(buf.as_ptr() as *const *mut c_void))
    }
}

/// A command line Windows' own parsing (and Rust's `args`) splits back into `exe` and `args`
/// exactly: quotes around what has spaces, tabs or quotes or is empty; backslashes before a
/// quote doubled.
pub fn command_line(exe: &OsStr, args: &[OsString]) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    // the program's name: quoted, never escaped (it cannot hold a quote)
    out.push(b'"' as u16);
    out.extend(exe.encode_wide());
    out.push(b'"' as u16);
    for a in args {
        out.push(b' ' as u16);
        let w: Vec<u16> = a.encode_wide().collect();
        let plain = !w.is_empty() && !w.iter().any(|&c| c == b' ' as u16 || c == b'\t' as u16 || c == b'"' as u16 || c == b'\n' as u16);
        if plain {
            out.extend(w);
            continue;
        }
        out.push(b'"' as u16);
        let mut slashes = 0;
        for &c in &w {
            if c == b'\\' as u16 {
                slashes += 1;
            } else if c == b'"' as u16 {
                out.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2 + 1));
                out.push(c);
                slashes = 0;
            } else {
                out.extend(std::iter::repeat_n(b'\\' as u16, slashes));
                slashes = 0;
                out.push(c);
            }
        }
        out.extend(std::iter::repeat_n(b'\\' as u16, slashes * 2));
        out.push(b'"' as u16);
    }
    out.push(0);
    out
}

/// This process's environment with `extra` put in (a name already there replaced, names
/// compared without case as Windows does), sorted as Windows asks, as a block.
fn environment(extra: &[(OsString, OsString)]) -> Vec<u16> {
    let mut vars: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    for (k, v) in extra {
        let key = k.to_string_lossy().to_uppercase();
        vars.retain(|(n, _)| n.to_string_lossy().to_uppercase() != key);
        vars.push((k.clone(), v.clone()));
    }
    vars.sort_by_key(|(n, _)| n.to_string_lossy().to_uppercase());
    let mut out = Vec::new();
    for (k, v) in vars {
        out.extend(k.encode_wide());
        out.push(b'=' as u16);
        out.extend(v.encode_wide());
        out.push(0);
    }
    if out.is_empty() {
        out.push(0);
    }
    out.push(0);
    out
}

/// Text from a command line (for the tests).
#[cfg(test)]
fn text(w: &[u16]) -> String {
    OsString::from_wide(&w[..w.len() - 1]).to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_line_splits_back() {
        #[link(name = "shell32")]
        extern "system" {
            fn CommandLineToArgvW(line: *const u16, count: *mut i32) -> *mut *mut u16;
        }
        let args: Vec<OsString> = ["--content-process", "a b", "", "say \"hi\"", r"C:\dir\", r"C:\with space\", r"a\\b", "tab\there", r#"\""#]
            .iter()
            .map(OsString::from)
            .collect();
        let line = command_line(OsStr::new(r"C:\Program Files\x.exe"), &args);
        // split back as Windows (and Rust's std::env::args) does
        let mut n = 0;
        // SAFETY: a NUL-ended line; the array freed with LocalFree
        let back: Vec<OsString> = unsafe {
            let argv = CommandLineToArgvW(line.as_ptr(), &mut n);
            let v = (0..n as usize)
                .map(|i| {
                    let p = *argv.add(i);
                    let mut len = 0;
                    while *p.add(len) != 0 {
                        len += 1;
                    }
                    OsString::from_wide(std::slice::from_raw_parts(p, len))
                })
                .collect();
            LocalFree(argv.cast());
            v
        };
        assert_eq!(back[0], OsString::from(r"C:\Program Files\x.exe"));
        assert_eq!(&back[1..], &args[..], "{}", text(&line));
    }

    #[test]
    fn the_environment_replaces_without_case() {
        let block = environment(&[(OsString::from("path"), OsString::from("X"))]);
        let s = String::from_utf16_lossy(&block);
        let paths: Vec<&str> = s.split('\0').filter(|v| v.to_uppercase().starts_with("PATH=")).collect();
        assert_eq!(paths, ["path=X"], "one PATH, the one given");
        assert!(block.ends_with(&[0, 0]));
    }

    #[test]
    fn the_person_is_known() {
        assert!(user_sid_string().unwrap().starts_with("S-1-5-"));
    }
}
