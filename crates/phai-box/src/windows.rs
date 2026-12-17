//! The walls Windows lets a process put up around itself at its start (Microsoft's documentation
//! of job objects and process mitigation policies; Phai Browser's docs/security.md ส3):
//! - a job object of its own: no other process can be started from it (ActiveProcessLimit 1),
//!   no clipboard, no other programs' windows or atoms, no logging off or changing the display,
//!   and a cap on its memory (a page that eats memory is stopped alone);
//! - mitigation policies: no legacy extension points (AppInit DLLs, hooks put in by others), a
//!   wrong handle ends it at once, no DLLs from the network or of low integrity.
//!
//! The AppContainer, which walls the person's files, the network and other processes, can only be
//! given when the process is made: `container.rs`.

use std::ffi::c_void;

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct BasicLimits {
    per_process_user_time: i64,
    per_job_user_time: i64,
    limit_flags: u32,
    minimum_working_set: usize,
    maximum_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}

#[repr(C)]
#[derive(Default)]
struct IoCounters {
    counts: [u64; 6],
}

#[repr(C)]
#[derive(Default)]
struct ExtendedLimits {
    basic: BasicLimits,
    io: IoCounters,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory: usize,
    peak_job_memory: usize,
}

extern "system" {
    fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, info: *const c_void, size: u32) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn SetProcessMitigationPolicy(policy: i32, buffer: *const c_void, size: usize) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

/// Whether this process runs in an AppContainer (its token says so).
pub fn in_container() -> bool {
    #[link(name = "advapi32")]
    extern "system" {
        fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
        fn GetTokenInformation(token: Handle, class: u32, info: *mut c_void, size: u32, needed: *mut u32) -> i32;
    }
    // SAFETY: this process's token, queried for a u32 (TokenIsAppContainer, 29)
    unsafe {
        let mut token = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), 8, &mut token) == 0 {
            return false;
        }
        let (mut is, mut needed) = (0u32, 0u32);
        let ok = GetTokenInformation(token, 29, (&mut is as *mut u32).cast(), 4, &mut needed) != 0;
        CloseHandle(token);
        ok && is != 0
    }
}

const JOB_BASIC_UI_RESTRICTIONS: i32 = 4;
const JOB_EXTENDED_LIMITS: i32 = 9;
const LIMIT_ACTIVE_PROCESS: u32 = 0x0000_0008;
const LIMIT_PROCESS_MEMORY: u32 = 0x0000_0100;
const LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x0000_0400;
// JOB_OBJECT_UILIMIT_*: every one
const UI_ALL: u32 = 0x0000_0001 | 0x0000_0002 | 0x0000_0004 | 0x0000_0008 | 0x0000_0010 | 0x0000_0020 | 0x0000_0040 | 0x0000_0080;

// PROCESS_MITIGATION_POLICY values and their flags
const STRICT_HANDLE_CHECK: i32 = 3;
const EXTENSION_POINT_DISABLE: i32 = 6;
const IMAGE_LOAD: i32 = 10;

/// What stands, as names (for the report).
pub struct Walls {
    pub job: bool,
    pub mitigations: Vec<&'static str>,
    pub missing: Vec<String>,
}

/// Puts the walls up around this process. `programs`: whether it may start programs;
/// `memory_limit`: bytes it may commit (0: none).
pub fn enter(programs: bool, memory_limit: usize) -> Walls {
    let mut w = Walls { job: false, mitigations: Vec::new(), missing: Vec::new() };
    let last = || std::io::Error::last_os_error();
    // SAFETY: calls on handles this function makes and on this process; the structs are the
    // sizes Windows reads
    unsafe {
        let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if job.is_null() {
            w.missing.push(format!("job object: {}", last()));
        } else {
            let mut limits = ExtendedLimits::default();
            limits.basic.limit_flags = LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
            if !programs {
                limits.basic.limit_flags |= LIMIT_ACTIVE_PROCESS;
                limits.basic.active_process_limit = 1;
            }
            if memory_limit > 0 {
                limits.basic.limit_flags |= LIMIT_PROCESS_MEMORY;
                limits.process_memory_limit = memory_limit;
            }
            let ui = UI_ALL;
            let ok = SetInformationJobObject(job, JOB_EXTENDED_LIMITS, &limits as *const _ as *const c_void, std::mem::size_of::<ExtendedLimits>() as u32) != 0
                && SetInformationJobObject(job, JOB_BASIC_UI_RESTRICTIONS, &ui as *const u32 as *const c_void, 4) != 0
                && AssignProcessToJobObject(job, GetCurrentProcess()) != 0;
            if ok {
                // kept open for the process's life: the job ends with it
                w.job = true;
            } else {
                w.missing.push(format!("job object: {}", last()));
                // not ours to keep: the process is not in it (PHAI-BOX-01)
                CloseHandle(job);
            }
        }
        for (policy, flags, name) in [
            (EXTENSION_POINT_DISABLE, 1u32, "no extension points"),
            (STRICT_HANDLE_CHECK, 1 | 2, "strict handle checks"),
            // no remote images, no low-integrity images, the system's DLLs first
            (IMAGE_LOAD, 1 | 2 | 4, "no DLLs from the network"),
        ] {
            if SetProcessMitigationPolicy(policy, &flags as *const u32 as *const c_void, 4) != 0 {
                w.mitigations.push(name);
            } else {
                w.missing.push(format!("{name}: {}", last()));
            }
        }
    }
    w
}
