//! What a program shows outside its window on Windows: progress on its taskbar button
//! (ITaskbarList3), a notification (a tray icon's balloon, which Windows 10 and 11 show as a
//! notification), and the tasks of its jump list (ICustomDestinationList). Phai Browser's batch 3
//! of Windows' functions (the owner, 2026-12-10). Raw COM by its vtables, as the rest of phai-app
//! speaks to Windows without the windows crate; each call made only when what it shows changes.

use std::ffi::c_void;

type HWND = isize;

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, flags: u32) -> i32;
    fn CoCreateInstance(clsid: *const Guid, outer: *mut c_void, ctx: u32, iid: *const Guid, out: *mut *mut c_void) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconData) -> i32;
    fn SetCurrentProcessExplicitAppUserModelID(id: *const u16) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn SetForegroundWindow(h: HWND) -> i32;
    fn ShowWindow(h: HWND, cmd: i32) -> i32;
    fn IsIconic(h: HWND) -> i32;
    fn GetForegroundWindow() -> HWND;
}

const CLSCTX_INPROC_SERVER: u32 = 1;
const CLSID_TASKBAR_LIST: Guid = Guid(0x56FDF344, 0xFD6D, 0x11D0, [0x95, 0x8A, 0x00, 0x60, 0x97, 0xC9, 0xA0, 0x90]);
const IID_ITASKBAR_LIST3: Guid = Guid(0xEA1AFB91, 0x9E28, 0x4B86, [0x90, 0xE9, 0x9E, 0x9F, 0x8A, 0x5E, 0xEF, 0xAF]);
const CLSID_DESTINATION_LIST: Guid = Guid(0x77F10CF0, 0x3DB5, 0x4966, [0xB5, 0x20, 0xB7, 0xC5, 0x4F, 0xD3, 0x5E, 0xD6]);
const IID_ICUSTOM_DESTINATION_LIST: Guid = Guid(0x6332DEBF, 0x87B5, 0x4670, [0x90, 0xC0, 0x5E, 0x57, 0xB4, 0x08, 0xA4, 0x9E]);
const CLSID_OBJECT_COLLECTION: Guid = Guid(0x2D3468C1, 0x36A7, 0x43B6, [0xAC, 0x24, 0xD3, 0xF0, 0x2F, 0xD9, 0x60, 0x7A]);
const IID_IOBJECT_COLLECTION: Guid = Guid(0x5632B1A4, 0xE38A, 0x400A, [0x92, 0x8A, 0xD4, 0xCD, 0x63, 0x23, 0x02, 0x95]);
const IID_IOBJECT_ARRAY: Guid = Guid(0x92CA9DCD, 0x5622, 0x4BBA, [0xA8, 0x05, 0x5E, 0x9F, 0x54, 0x1B, 0xD8, 0xC9]);
const CLSID_SHELL_LINK: Guid = Guid(0x00021401, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_ISHELL_LINK_W: Guid = Guid(0x000214F9, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IPROPERTY_STORE: Guid = Guid(0x886D8EEB, 0x8CF2, 0x4446, [0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99]);
const IID_IPERSIST_FILE: Guid = Guid(0x0000010B, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
/// PKEY_AppUserModel_ID: which program a shortcut's windows are, on the taskbar.
const PKEY_APP_ID: (Guid, u32) = (Guid(0x9F4C2855, 0x9F79, 0x4B39, [0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3]), 5);
/// PKEY_Title: a jump list task's words.
const PKEY_TITLE: (Guid, u32) = (Guid(0xF29F85E0, 0x4FF9, 0x1068, [0xAB, 0x91, 0x08, 0x00, 0x2B, 0x27, 0xB3, 0xD9]), 2);

/// The COM object at `p`: its method `i` of the vtable.
unsafe fn method(p: *mut c_void, i: usize) -> usize {
    unsafe { *(*(p as *const *const usize)).add(i) }
}

unsafe fn release(p: *mut c_void) {
    if !p.is_null() {
        let f: extern "system" fn(*mut c_void) -> u32 = unsafe { std::mem::transmute(method(p, 2)) };
        f(p);
    }
}

unsafe fn query(p: *mut c_void, iid: &Guid) -> *mut c_void {
    let mut out = std::ptr::null_mut();
    let f: extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 = unsafe { std::mem::transmute(method(p, 0)) };
    if f(p, iid, &mut out) < 0 {
        return std::ptr::null_mut();
    }
    out
}

fn create(clsid: &Guid, iid: &Guid) -> *mut c_void {
    let mut p = std::ptr::null_mut();
    unsafe {
        // COINIT_APARTMENTTHREADED; already so (or otherwise) on this thread is fine
        CoInitializeEx(std::ptr::null_mut(), 2);
        if CoCreateInstance(clsid, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, iid, &mut p) < 0 {
            return std::ptr::null_mut();
        }
    }
    p
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// What a taskbar button shows of work going on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Progress {
    /// Nothing (the button as it is).
    None,
    /// Going, how much not known (a moving bar).
    Unknown,
    /// Going: done of 1.
    Part(f32),
    /// Stopped by a fault (red).
    Failed,
}

thread_local! {
    static TASKBAR: std::cell::Cell<*mut c_void> = const { std::cell::Cell::new(std::ptr::null_mut()) };
    static SHOWN: std::cell::Cell<Option<(u32, u64)>> = const { std::cell::Cell::new(None) };
    static TRAY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The thousandths a part is shown in, so a fraction changing by a little calls Windows no more.
fn thousandths(p: Progress) -> (u32, u64) {
    match p {
        Progress::None => (0, 0),       // TBPF_NOPROGRESS
        Progress::Unknown => (1, 0),    // TBPF_INDETERMINATE
        Progress::Part(f) => (2, (f.clamp(0.0, 1.0) * 1000.0).round() as u64), // TBPF_NORMAL
        Progress::Failed => (4, 1000),  // TBPF_ERROR
    }
}

/// Shows `p` on the window's taskbar button (Windows 7 and later); nothing when it is as shown.
pub fn set_progress(hwnd: HWND, p: Progress) {
    let now = thousandths(p);
    if hwnd == 0 || SHOWN.with(|s| s.get()) == Some(now) {
        return;
    }
    let mut t = TASKBAR.with(|t| t.get());
    if t.is_null() {
        t = create(&CLSID_TASKBAR_LIST, &IID_ITASKBAR_LIST3);
        if t.is_null() {
            return;
        }
        let init: extern "system" fn(*mut c_void) -> i32 = unsafe { std::mem::transmute(method(t, 3)) };
        if init(t) < 0 {
            unsafe { release(t) };
            return;
        }
        TASKBAR.with(|c| c.set(t));
    }
    unsafe {
        let state: extern "system" fn(*mut c_void, HWND, u32) -> i32 = std::mem::transmute(method(t, 10));
        state(t, hwnd, now.0);
        if now.0 == 2 || now.0 == 4 {
            let value: extern "system" fn(*mut c_void, HWND, u64, u64) -> i32 = std::mem::transmute(method(t, 9));
            value(t, hwnd, now.1, 1000);
        }
    }
    SHOWN.with(|s| s.set(Some(now)));
}

#[repr(C)]
struct NotifyIconData {
    size: u32,
    hwnd: HWND,
    id: u32,
    flags: u32,
    callback: u32,
    icon: isize,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: Guid,
    balloon_icon: isize,
}

/// The message the tray icon sends the window (a click on the notification).
pub const TRAY_MESSAGE: u32 = 0x8000 + 0x51;
/// NIN_BALLOONUSERCLICK, in the low word of the tray message's lParam.
pub const BALLOON_CLICKED: u32 = 0x405;

fn copy(into: &mut [u16], s: &str) {
    // at most what fits, the last place kept for the end; a surrogate pair is never cut in two
    let mut n = 0;
    for c in s.chars() {
        let mut b = [0u16; 2];
        let units = c.encode_utf16(&mut b);
        if n + units.len() >= into.len() {
            break;
        }
        into[n..n + units.len()].copy_from_slice(units);
        n += units.len();
    }
    into[n] = 0;
}

fn tray_data(hwnd: HWND, icon: isize) -> NotifyIconData {
    NotifyIconData {
        size: std::mem::size_of::<NotifyIconData>() as u32,
        hwnd,
        id: 1,
        flags: 0,
        callback: TRAY_MESSAGE,
        icon,
        tip: [0; 128],
        state: 0,
        state_mask: 0,
        info: [0; 256],
        version: 0,
        info_title: [0; 64],
        info_flags: 0,
        guid: Guid(0, 0, 0, [0; 8]),
        balloon_icon: icon,
    }
}

/// A notification from the program (Windows 10 and 11 show it in their notification centre):
/// `title` and `words` cut to what Windows takes, `tip` the tray icon's name; the tray icon is
/// added the first time and taken away by [`remove_tray`] as the window closes.
pub fn notify(hwnd: HWND, icon: isize, tip: &str, title: &str, words: &str) -> bool {
    if hwnd == 0 {
        return false;
    }
    let mut d = tray_data(hwnd, icon);
    copy(&mut d.tip, tip);
    // NIF_MESSAGE | NIF_ICON | NIF_TIP
    d.flags = 0x1 | 0x2 | 0x4;
    if !TRAY.with(|t| t.get()) {
        // NIM_ADD
        if unsafe { Shell_NotifyIconW(0, &mut d) } == 0 {
            return false;
        }
        TRAY.with(|t| t.set(true));
    }
    copy(&mut d.info_title, title);
    copy(&mut d.info, if words.trim().is_empty() { " " } else { words });
    // NIF_INFO; NIIF_USER | NIIF_LARGE_ICON: the program's own icon in it
    d.flags = 0x10;
    d.info_flags = 0x4 | 0x20;
    // NIM_MODIFY
    unsafe { Shell_NotifyIconW(1, &mut d) != 0 }
}

/// The tray icon of [`notify`] taken away (the window closes); nothing when there is none.
pub fn remove_tray(hwnd: HWND) {
    if TRAY.with(|t| t.replace(false)) {
        let mut d = tray_data(hwnd, 0);
        // NIM_DELETE
        unsafe { Shell_NotifyIconW(2, &mut d) };
    }
}

/// The window brought to the front (a click on its notification).
pub fn bring_forward(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, 9); // SW_RESTORE
        }
        SetForegroundWindow(hwnd);
    }
}

/// Whether the window is the one in front (a notification then shows inside it instead).
pub fn in_front(hwnd: HWND) -> bool {
    hwnd != 0 && unsafe { GetForegroundWindow() } == hwnd
}

/// One task of a jump list: its words, the arguments the program is started with, the icon
/// (a file and its index; None: the program's own).
#[derive(Debug, Clone, PartialEq)]
pub struct Task {
    pub words: String,
    pub args: String,
    pub icon: Option<(String, i32)>,
}

/// The program's jump list (right-click on its taskbar button or Start entry): `tasks`, each
/// starting this program with its arguments. Written once (Windows keeps it); an empty list takes
/// it away. False when Windows did not take it.
pub fn set_jump_list(tasks: &[Task]) -> bool {
    let list = create(&CLSID_DESTINATION_LIST, &IID_ICUSTOM_DESTINATION_LIST);
    if list.is_null() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else {
        unsafe { release(list) };
        return false;
    };
    let exe = wide(&exe.to_string_lossy());
    let ok = unsafe { write_jump_list(list, &exe, tasks) };
    unsafe { release(list) };
    ok
}

unsafe fn write_jump_list(list: *mut c_void, exe: &[u16], tasks: &[Task]) -> bool {
    unsafe {
        if tasks.is_empty() {
            let delete: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(list, 10));
            return delete(list, std::ptr::null()) >= 0;
        }
        let mut slots = 0u32;
        let mut removed = std::ptr::null_mut();
        let begin: extern "system" fn(*mut c_void, *mut u32, *const Guid, *mut *mut c_void) -> i32 = std::mem::transmute(method(list, 4));
        if begin(list, &mut slots, &IID_IOBJECT_ARRAY, &mut removed) < 0 {
            return false;
        }
        release(removed);
        let tasks_made = create(&CLSID_OBJECT_COLLECTION, &IID_IOBJECT_COLLECTION);
        if tasks_made.is_null() {
            let abort: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(list, 11));
            abort(list);
            return false;
        }
        for t in tasks {
            let link = create(&CLSID_SHELL_LINK, &IID_ISHELL_LINK_W);
            if link.is_null() {
                continue;
            }
            let set_path: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(link, 20));
            let set_args: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(link, 11));
            let set_icon: extern "system" fn(*mut c_void, *const u16, i32) -> i32 = std::mem::transmute(method(link, 17));
            let set_description: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(link, 7));
            set_path(link, exe.as_ptr());
            set_args(link, wide(&t.args).as_ptr());
            set_description(link, wide(&t.words).as_ptr());
            match &t.icon {
                Some((file, i)) => set_icon(link, wide(file).as_ptr(), *i),
                None => set_icon(link, exe.as_ptr(), 0),
            };
            // the words shown: PKEY_Title through the link's property store
            let store = query(link, &IID_IPROPERTY_STORE);
            if !store.is_null() {
                let words = wide(&t.words);
                // PROPVARIANT: VT_LPWSTR (31), the string's pointer at 8
                let mut pv = [0u64; 3];
                pv[0] = 31;
                pv[1] = words.as_ptr() as u64;
                let set_value: extern "system" fn(*mut c_void, *const (Guid, u32), *const [u64; 3]) -> i32 = std::mem::transmute(method(store, 6));
                let commit: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(store, 7));
                set_value(store, &PKEY_TITLE, &pv);
                commit(store);
                release(store);
            }
            let add: extern "system" fn(*mut c_void, *mut c_void) -> i32 = std::mem::transmute(method(tasks_made, 5));
            add(tasks_made, link);
            release(link);
        }
        let array = query(tasks_made, &IID_IOBJECT_ARRAY);
        let add_tasks: extern "system" fn(*mut c_void, *mut c_void) -> i32 = std::mem::transmute(method(list, 7));
        let added = !array.is_null() && add_tasks(list, array) >= 0;
        release(array);
        release(tasks_made);
        if !added {
            let abort: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(list, 11));
            abort(list);
            return false;
        }
        let commit: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(list, 8));
        commit(list) >= 0
    }
}

/// This process's windows are the program `id` on the taskbar (its own button, pinned apart, its
/// own jump list), not the program its file is: a web app's window run by the browser's file
/// (Windows' AppUserModelID; at most 128 characters, no spaces). Called before the first window.
pub fn set_app_id(id: &str) -> bool {
    if id.is_empty() || id.chars().count() > 128 || id.contains(' ') {
        return false;
    }
    unsafe { SetCurrentProcessExplicitAppUserModelID(wide(id).as_ptr()) >= 0 }
}

/// A shortcut file at `at` (a `.lnk`) starting `exe` with `args`, its icon `icon` (a file and
/// the index in it), its words `about`, and its windows the program `app_id` on the taskbar (as
/// [`set_app_id`] says). The jump list's links, made as a file. Why not, when Windows refused.
pub fn make_shortcut(at: &std::path::Path, exe: &std::path::Path, args: &str, icon: Option<(&std::path::Path, i32)>, about: &str, app_id: Option<&str>) -> Result<(), String> {
    let link = create(&CLSID_SHELL_LINK, &IID_ISHELL_LINK_W);
    if link.is_null() {
        return Err("Windows made no shortcut (ShellLink)".into());
    }
    unsafe {
        let set_path: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(link, 20));
        let set_args: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(link, 11));
        let set_icon: extern "system" fn(*mut c_void, *const u16, i32) -> i32 = std::mem::transmute(method(link, 17));
        let set_description: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(link, 7));
        let set_dir: extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(link, 9));
        let exe_w = wide(&exe.to_string_lossy());
        set_path(link, exe_w.as_ptr());
        set_args(link, wide(args).as_ptr());
        // the words shown under the pointer: Windows takes up to 259 characters
        set_description(link, wide(&about.chars().take(259).collect::<String>()).as_ptr());
        if let Some(dir) = exe.parent() {
            set_dir(link, wide(&dir.to_string_lossy()).as_ptr());
        }
        match icon {
            Some((file, i)) => set_icon(link, wide(&file.to_string_lossy()).as_ptr(), i),
            None => set_icon(link, exe_w.as_ptr(), 0),
        };
        if let Some(id) = app_id {
            let store = query(link, &IID_IPROPERTY_STORE);
            if !store.is_null() {
                let words = wide(id);
                // PROPVARIANT: VT_LPWSTR (31), the string's pointer at 8
                let mut pv = [0u64; 3];
                pv[0] = 31;
                pv[1] = words.as_ptr() as u64;
                let set_value: extern "system" fn(*mut c_void, *const (Guid, u32), *const [u64; 3]) -> i32 = std::mem::transmute(method(store, 6));
                let commit: extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(store, 7));
                set_value(store, &PKEY_APP_ID, &pv);
                commit(store);
                release(store);
            }
        }
        let file = query(link, &IID_IPERSIST_FILE);
        let saved = if file.is_null() {
            -1
        } else {
            let save: extern "system" fn(*mut c_void, *const u16, i32) -> i32 = std::mem::transmute(method(file, 6));
            let r = save(file, wide(&at.to_string_lossy()).as_ptr(), 1);
            release(file);
            r
        };
        release(link);
        if saved < 0 {
            return Err(format!("Windows did not save the shortcut ({saved:#x})"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_is_made_and_reads_as_one() {
        let dir = std::env::temp_dir().join(format!("phai-shortcut-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let at = dir.join("ร้านไผ่.lnk");
        let exe = std::env::current_exe().unwrap();
        make_shortcut(&at, &exe, "--app 0123456789abcdef", None, "ร้านไผ่ (shop.example)", Some("Phai.WebApp.0123456789abcdef")).unwrap();
        let bytes = std::fs::read(&at).unwrap();
        // a shell link: its header's size and class
        assert_eq!(&bytes[..4], &[0x4c, 0, 0, 0]);
        assert_eq!(&bytes[4..8], &[0x01, 0x14, 0x02, 0x00]);
        // UTF-16 at either alignment
        let text: String = [0, 1].iter().map(|&o| bytes[o..].chunks_exact(2).map(|c| char::from_u32(u16::from_le_bytes([c[0], c[1]]) as u32).unwrap_or(' ')).collect::<String>()).collect::<Vec<_>>().join("|");
        assert!(text.contains("--app 0123456789abcdef"), "the arguments kept");
        assert!(text.contains("Phai.WebApp.0123456789abcdef"), "the app id kept");
        assert!(!set_app_id("has space") && !set_app_id(""));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn progress_is_called_only_as_it_changes() {
        assert_eq!(thousandths(Progress::Part(0.5)), (2, 500));
        assert_eq!(thousandths(Progress::Part(0.5004)), thousandths(Progress::Part(0.5)), "a little more is the same");
        assert_eq!(thousandths(Progress::Part(7.0)), (2, 1000), "never past the end");
        assert_eq!(thousandths(Progress::Part(-1.0)), (2, 0));
        assert_eq!(thousandths(Progress::None).0, 0);
        assert_eq!(thousandths(Progress::Unknown).0, 1);
    }

    #[test]
    fn notification_words_fit_windows_fields() {
        // NOTIFYICONDATAW as Windows has it on 64-bit
        assert_eq!(std::mem::size_of::<NotifyIconData>(), 976);
        let mut title = [1u16; 64];
        copy(&mut title, &"ไผ่".repeat(100));
        assert_eq!(title[63], 0, "cut, and ended");
        let mut small = [1u16; 4];
        copy(&mut small, "a😀b");
        assert_eq!(&small[..3], &[b'a' as u16, 0xD83D, 0xDE00], "the pair whole");
        assert_eq!(small[3], 0);
        let mut one = [1u16; 4];
        copy(&mut one, "ab😀");
        assert_eq!(&one[..3], &[b'a' as u16, b'b' as u16, 0], "a pair that does not fit is left out whole");
    }

    #[test]
    fn a_jump_list_is_written_and_taken_away() {
        // Windows' own list: written, then taken away again (nothing left behind)
        let tasks = [Task { words: "แท็บใหม่".into(), args: "--test-jump".into(), icon: None }];
        assert!(set_jump_list(&tasks), "Windows takes the list");
        assert!(set_jump_list(&[]), "and takes it away");
    }
}
