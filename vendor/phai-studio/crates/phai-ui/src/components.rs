//! WinForms' components - what is put on a form without being a control in it: the file, folder,
//! colour and font dialogs, the ErrorProvider's marks beside controls, and the NotifyIcon in the
//! corner of the screen. Each is made by the generated code from the form's properties and is the
//! form's field: `ui.open_file.show_dialog()`.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi;
use windows::Win32::UI::Controls::Dialogs as dlg;
use windows::Win32::UI::Shell::{self as shell, DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging as wm;

use crate::theme::Color;
use crate::win::{self, wide};

/// WinForms' filter, `Text files|*.txt|All files|*.*`, as Windows wants it: pairs ended by nothing.
fn filter_of(filter: &str) -> Vec<u16> {
    let mut out: Vec<u16> = Vec::new();
    for part in filter.split('|') {
        out.extend(part.encode_utf16());
        out.push(0);
    }
    if filter.split('|').count() % 2 == 1 {
        out.extend("*.*".encode_utf16());
        out.push(0);
    }
    out.push(0);
    out
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn file_dialog(owner: HWND, save: bool, title: &str, filter: &str, dir: &str, ext: &str, name: &str, multi: bool) -> Vec<PathBuf> {
    // A test driving the program quietly answers the dialogs itself: PHAI_FILE_ANSWERS holds the
    // paths chosen, one a dialog, in order, '|' between them (an empty one is Cancel); the dialog
    // never shows.
    if crate::win::quiet() {
        if let Some(all) = std::env::var_os("PHAI_FILE_ANSWERS") {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let all = all.to_string_lossy().into_owned();
            return all.split('|').nth(n).filter(|p| !p.is_empty()).map(|p| vec![PathBuf::from(p)]).unwrap_or_default();
        }
    }
    let filter = filter_of(if filter.is_empty() { "All files|*.*" } else { filter });
    let mut file = vec![0u16; 32 * 1024];
    for (i, u) in name.encode_utf16().take(1000).enumerate() {
        file[i] = u;
    }
    let (title, dir, ext) = (wide(title), wide(dir), wide(ext.trim_start_matches('.')));
    let mut flags = if save { dlg::OFN_OVERWRITEPROMPT | dlg::OFN_PATHMUSTEXIST } else { dlg::OFN_FILEMUSTEXIST | dlg::OFN_PATHMUSTEXIST };
    flags |= dlg::OFN_EXPLORER;
    if multi {
        flags |= dlg::OFN_ALLOWMULTISELECT;
    }
    let mut ofn = dlg::OPENFILENAMEW {
        lStructSize: std::mem::size_of::<dlg::OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrTitle: if title.len() > 1 { PCWSTR(title.as_ptr()) } else { PCWSTR::null() },
        lpstrInitialDir: if dir.len() > 1 { PCWSTR(dir.as_ptr()) } else { PCWSTR::null() },
        lpstrDefExt: if ext.len() > 1 { PCWSTR(ext.as_ptr()) } else { PCWSTR::null() },
        Flags: flags,
        ..Default::default()
    };
    let ok = unsafe { if save { dlg::GetSaveFileNameW(&mut ofn) } else { dlg::GetOpenFileNameW(&mut ofn) } }.as_bool();
    if !ok {
        return Vec::new();
    }
    // Several: the folder, then each name, each ended by nothing, the last by two.
    let parts: Vec<String> = file.split(|c| *c == 0).take_while(|p| !p.is_empty()).map(String::from_utf16_lossy).collect();
    match parts.as_slice() {
        [] => Vec::new(),
        [one] => vec![PathBuf::from(one)],
        [dir, names @ ..] => names.iter().map(|n| PathBuf::from(dir).join(n)).collect(),
    }
}

/// WinForms' OpenFileDialog.
#[derive(Clone, Debug, Default)]
pub struct OpenFileDialog {
    pub owner: HWND,
    /// Its id on the form: FileOk is raised to the form with it (0: no FileOk).
    pub id: i32,
    pub title: String,
    /// `Text files|*.txt|All files|*.*`.
    pub filter: String,
    pub initial_directory: String,
    pub default_ext: String,
    pub multiselect: bool,
}

impl OpenFileDialog {
    pub fn new(owner: HWND, title: &str, filter: &str, initial_directory: &str, default_ext: &str, multiselect: bool) -> OpenFileDialog {
        OpenFileDialog { owner, id: 0, title: title.into(), filter: filter.into(), initial_directory: initial_directory.into(), default_ext: default_ext.into(), multiselect }
    }
    /// Its id on the form, for its FileOk.
    pub fn with_id(mut self, id: i32) -> OpenFileDialog {
        self.id = id;
        self
    }
    /// The file chosen, or `None` for Cancel.
    pub fn show_dialog(&self) -> Option<PathBuf> {
        checked(self.owner, self.id, |name| file_dialog(self.owner, false, &self.title, &self.filter, &self.initial_directory, &self.default_ext, name, false)).into_iter().next()
    }
    /// Every file chosen (Multiselect); none for Cancel.
    pub fn show_dialog_multi(&self) -> Vec<PathBuf> {
        checked(self.owner, self.id, |name| file_dialog(self.owner, false, &self.title, &self.filter, &self.initial_directory, &self.default_ext, name, self.multiselect))
    }
}

/// A file dialog shown, its choice put to the form's FileOk (when it has an id): cancelled,
/// the dialog opens again at once on the same choice, as if it had stayed open.
fn checked(owner: HWND, id: i32, show: impl Fn(&str) -> Vec<PathBuf>) -> Vec<PathBuf> {
    let mut name = String::new();
    loop {
        let files = show(&name);
        if files.is_empty() || id == 0 {
            return files;
        }
        let e = crate::events::FileOkEventArgs::new(files.clone());
        crate::events::raise(owner, id, crate::events::FILE_OK, &e);
        if !e.cancelled() {
            return files;
        }
        name = files[0].to_string_lossy().to_string();
    }
}

/// WinForms' SaveFileDialog: asks before writing over a file that is there.
#[derive(Clone, Debug, Default)]
pub struct SaveFileDialog {
    pub owner: HWND,
    /// Its id on the form: FileOk is raised to the form with it (0: no FileOk).
    pub id: i32,
    pub title: String,
    pub filter: String,
    pub initial_directory: String,
    pub default_ext: String,
}

impl SaveFileDialog {
    pub fn new(owner: HWND, title: &str, filter: &str, initial_directory: &str, default_ext: &str) -> SaveFileDialog {
        SaveFileDialog { owner, id: 0, title: title.into(), filter: filter.into(), initial_directory: initial_directory.into(), default_ext: default_ext.into() }
    }
    /// Its id on the form, for its FileOk.
    pub fn with_id(mut self, id: i32) -> SaveFileDialog {
        self.id = id;
        self
    }
    pub fn show_dialog(&self) -> Option<PathBuf> {
        self.show_dialog_named("")
    }
    /// With `name` (FileName) in its box to begin with.
    pub fn show_dialog_named(&self, name: &str) -> Option<PathBuf> {
        checked(self.owner, self.id, |again| file_dialog(self.owner, true, &self.title, &self.filter, &self.initial_directory, &self.default_ext, if again.is_empty() { name } else { again }, false)).into_iter().next()
    }
}

/// WinForms' FolderBrowserDialog: Windows' own folder chooser.
#[derive(Clone, Debug, Default)]
pub struct FolderBrowserDialog {
    pub owner: HWND,
    pub title: String,
    pub initial_directory: String,
}

impl FolderBrowserDialog {
    pub fn new(owner: HWND, title: &str, initial_directory: &str) -> FolderBrowserDialog {
        FolderBrowserDialog { owner, title: title.into(), initial_directory: initial_directory.into() }
    }
    pub fn show_dialog(&self) -> Option<PathBuf> {
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let d: shell::IFileOpenDialog = CoCreateInstance(&shell::FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            let opts = d.GetOptions().ok()?;
            d.SetOptions(opts | shell::FOS_PICKFOLDERS | shell::FOS_FORCEFILESYSTEM).ok()?;
            if !self.title.is_empty() {
                let t = wide(&self.title);
                let _ = d.SetTitle(PCWSTR(t.as_ptr()));
            }
            if !self.initial_directory.is_empty() {
                let p = wide(&self.initial_directory);
                if let Ok(item) = shell::SHCreateItemFromParsingName::<_, _, shell::IShellItem>(PCWSTR(p.as_ptr()), None) {
                    let _ = d.SetFolder(&item);
                }
            }
            d.Show(Some(self.owner)).ok()?;
            let item = d.GetResult().ok()?;
            let name = item.GetDisplayName(shell::SIGDN_FILESYSPATH).ok()?;
            let s = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as *const _));
            s.map(PathBuf::from)
        }
    }
}

/// WinForms' ColorDialog.
#[derive(Clone, Copy, Debug, Default)]
pub struct ColorDialog {
    pub owner: HWND,
}

/// Windows' colour dialog, starting at `start` (any CSS colour); the colour chosen as `#rrggbb`.
/// It opens beside the mouse - where the click that asked for it was - kept on the screen.
pub fn choose_colour(owner: HWND, start: &str) -> Option<String> {
    static mut CUSTOM: [COLORREF; 16] = [COLORREF(0x00FF_FFFF); 16];
    unsafe extern "system" fn hook(h: HWND, msg: u32, _: WPARAM, _: LPARAM) -> usize {
        if msg == wm::WM_INITDIALOG {
            unsafe {
                let mut pt = windows::Win32::Foundation::POINT::default();
                let _ = wm::GetCursorPos(&mut pt);
                let mut r = RECT::default();
                let _ = wm::GetWindowRect(h, &mut r);
                let (w, ht) = (r.right - r.left, r.bottom - r.top);
                // The screen the mouse is on, the taskbar left out.
                let mon = Gdi::MonitorFromPoint(pt, Gdi::MONITOR_DEFAULTTONEAREST);
                let mut mi = Gdi::MONITORINFO { cbSize: std::mem::size_of::<Gdi::MONITORINFO>() as u32, ..Default::default() };
                let a = if Gdi::GetMonitorInfoW(mon, &mut mi).as_bool() { mi.rcWork } else { RECT { left: 0, top: 0, right: 1920, bottom: 1080 } };
                // Below and left of the mouse, as a drop-down would open; moved in when it would leave the screen.
                let mut x = pt.x - w + win::px(h, 24);
                let mut y = pt.y + win::px(h, 12);
                if y + ht > a.bottom {
                    y = pt.y - ht - win::px(h, 12);
                }
                x = x.clamp(a.left, (a.right - w).max(a.left));
                y = y.clamp(a.top, (a.bottom - ht).max(a.top));
                let _ = wm::SetWindowPos(h, None, x, y, 0, 0, wm::SWP_NOSIZE | wm::SWP_NOZORDER);
            }
        }
        0
    }
    let first = crate::theme::parse_color(start).map(|c| c.colorref()).unwrap_or(0x00FF_FFFF);
    let mut cc = dlg::CHOOSECOLORW {
        lStructSize: std::mem::size_of::<dlg::CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: COLORREF(first),
        lpCustColors: &raw mut CUSTOM as *mut _,
        Flags: dlg::CC_FULLOPEN | dlg::CC_RGBINIT | dlg::CC_ENABLEHOOK,
        lpfnHook: Some(hook),
        ..Default::default()
    };
    if !unsafe { dlg::ChooseColorW(&mut cc) }.as_bool() {
        return None;
    }
    let v = cc.rgbResult.0;
    Some(format!("#{:02x}{:02x}{:02x}", v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF))
}

impl ColorDialog {
    pub fn new(owner: HWND) -> ColorDialog {
        ColorDialog { owner }
    }
    /// The colour chosen, as `#rrggbb`, starting at `start` (any CSS colour, or empty).
    pub fn show_dialog(&self, start: &str) -> Option<String> {
        // A test driving the program quietly answers it: PHAI_COLOR_ANSWERS holds the colours
        // chosen, one a dialog, in order, '|' between them (an empty one is Cancel).
        if crate::win::quiet() {
            if let Some(all) = std::env::var_os("PHAI_COLOR_ANSWERS") {
                static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                return all.to_string_lossy().split('|').nth(n).filter(|c| !c.is_empty()).and_then(crate::theme::parse_color).map(|c| c.hex());
            }
        }
        static mut CUSTOM: [COLORREF; 16] = [COLORREF(0x00FF_FFFF); 16];
        let first = crate::theme::parse_color(start).map(|c| c.colorref()).unwrap_or(0);
        let mut cc = dlg::CHOOSECOLORW { lStructSize: std::mem::size_of::<dlg::CHOOSECOLORW>() as u32, hwndOwner: self.owner, rgbResult: COLORREF(first), lpCustColors: &raw mut CUSTOM as *mut _, Flags: dlg::CC_FULLOPEN | dlg::CC_RGBINIT, ..Default::default() };
        if !unsafe { dlg::ChooseColorW(&mut cc) }.as_bool() {
            return None;
        }
        let v = cc.rgbResult.0;
        Some(format!("#{:02x}{:02x}{:02x}", v & 0xFF, (v >> 8) & 0xFF, (v >> 16) & 0xFF))
    }
}

/// A font as the FontDialog answers it.
#[derive(Clone, Debug, PartialEq)]
pub struct ChosenFont {
    pub face: String,
    pub points: i32,
    pub bold: bool,
    pub italic: bool,
}

/// WinForms' FontDialog.
#[derive(Clone, Copy, Debug, Default)]
pub struct FontDialog {
    pub owner: HWND,
}

impl FontDialog {
    pub fn new(owner: HWND) -> FontDialog {
        FontDialog { owner }
    }
    pub fn show_dialog(&self) -> Option<ChosenFont> {
        self.ask(None)
    }

    /// The dialog opened on `font` - its face, size and weight chosen in it to begin with.
    pub fn show_dialog_from(&self, font: &ChosenFont) -> Option<ChosenFont> {
        self.ask(Some(font))
    }

    fn ask(&self, start: Option<&ChosenFont>) -> Option<ChosenFont> {
        let mut lf = Gdi::LOGFONTW::default();
        let mut flags = dlg::CF_SCREENFONTS | dlg::CF_EFFECTS;
        if let Some(f) = start {
            let dpi = unsafe {
                let screen = Gdi::GetDC(None);
                let d = Gdi::GetDeviceCaps(Some(screen), Gdi::LOGPIXELSY);
                Gdi::ReleaseDC(None, screen);
                d
            };
            lf.lfHeight = -(f.points * dpi / 72);
            lf.lfWeight = if f.bold { 700 } else { 400 };
            lf.lfItalic = f.italic as u8;
            for (i, u) in f.face.encode_utf16().take(31).enumerate() {
                lf.lfFaceName[i] = u;
            }
            flags |= dlg::CF_INITTOLOGFONTSTRUCT;
        }
        let mut cf = dlg::CHOOSEFONTW { lStructSize: std::mem::size_of::<dlg::CHOOSEFONTW>() as u32, hwndOwner: self.owner, lpLogFont: &mut lf, Flags: flags, ..Default::default() };
        if !unsafe { dlg::ChooseFontW(&mut cf) }.as_bool() {
            return None;
        }
        let n = lf.lfFaceName.iter().position(|c| *c == 0).unwrap_or(lf.lfFaceName.len());
        Some(ChosenFont { face: String::from_utf16_lossy(&lf.lfFaceName[..n]), points: cf.iPointSize / 10, bold: lf.lfWeight >= 600, italic: lf.lfItalic != 0 })
    }
}

// --- ErrorProvider -------------------------------------------------------------------------------

thread_local! {
    /// Each control with an error: its mark's window and the words.
    static MARKS: RefCell<HashMap<isize, (isize, String)>> = RefCell::new(HashMap::new());
}

/// WinForms' ErrorProvider: a red mark beside a control whose value is wrong, the reason in its
/// tooltip. The mark follows the control as the window is sized.
#[derive(Clone, Copy, Debug, Default)]
pub struct ErrorProvider {
    pub owner: HWND,
}

const MARK: i32 = 16;

fn place_mark(control: HWND, mark: HWND) {
    let r = win::rect_in_parent(control);
    let s = win::px(control, MARK);
    // The control's own visibility, not IsWindowVisible's (which asks its window too): an error set
    // while the window is being made - in its Load - would otherwise leave the mark hidden for good.
    let visible = unsafe { wm::GetWindowLongW(control, wm::GWL_STYLE) } as u32 & wm::WS_VISIBLE.0 != 0;
    unsafe {
        let _ = wm::SetWindowPos(mark, Some(wm::HWND_TOP), r.right + win::px(control, 4), r.top + (r.bottom - r.top - s) / 2, s, s, wm::SWP_NOACTIVATE | if visible { wm::SWP_SHOWWINDOW } else { wm::SWP_HIDEWINDOW });
    }
}

unsafe extern "system" fn watch_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    let r = unsafe { DefSubclassProc(h, msg, w, l) };
    if matches!(msg, wm::WM_WINDOWPOSCHANGED | wm::WM_SHOWWINDOW) {
        if let Some(m) = MARKS.with(|m| m.borrow().get(&(h.0 as isize)).map(|(m, _)| *m)) {
            place_mark(h, HWND(m as *mut _));
        }
    }
    r
}

extern "system" fn mark_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        wm::WM_ERASEBKGND => LRESULT(1),
        wm::WM_PAINT => unsafe {
            let mut ps = Gdi::PAINTSTRUCT::default();
            let screen = Gdi::BeginPaint(h, &mut ps);
            let buf = crate::win::off_screen(h, screen);
            let dc = buf.dc;
            let mut r = RECT::default();
            let _ = wm::GetClientRect(h, &mut r);
            win::paint_behind(h, dc, &r);
            let red = Color::rgb(0xc4, 0x2b, 0x1c);
            let brush = Gdi::CreateSolidBrush(COLORREF(red.colorref()));
            let pen = Gdi::CreatePen(Gdi::PS_SOLID, 1, COLORREF(red.colorref()));
            let (ob, op) = (Gdi::SelectObject(dc, brush.into()), Gdi::SelectObject(dc, pen.into()));
            let _ = Gdi::Ellipse(dc, r.left, r.top, r.right, r.bottom);
            Gdi::SelectObject(dc, ob);
            Gdi::SelectObject(dc, op);
            let _ = Gdi::DeleteObject(brush.into());
            let _ = Gdi::DeleteObject(pen.into());
            let f = win::font(h, 8, true);
            let old = Gdi::SelectObject(dc, f.into());
            Gdi::SetBkMode(dc, Gdi::TRANSPARENT);
            Gdi::SetTextColor(dc, COLORREF(0x00FF_FFFF));
            let mut bang = wide("!");
            crate::win::draw_text_w(dc, &mut bang[..1], &mut r, Gdi::DT_CENTER | Gdi::DT_VCENTER | Gdi::DT_SINGLELINE);
            Gdi::SelectObject(dc, old);
            let _ = Gdi::DeleteObject(f.into());
            drop(buf);
            let _ = Gdi::EndPaint(h, &ps);
            LRESULT(0)
        },
        _ => win::def(h, msg, w, l),
    }
}

impl ErrorProvider {
    pub fn new(owner: HWND) -> ErrorProvider {
        ErrorProvider { owner }
    }

    /// Marks `control` with `message` - or takes its mark away for an empty one (SetError).
    pub fn set_error(&self, control: impl Into<HWND>, message: &str) {
        let control: HWND = control.into();
        let key = control.0 as isize;
        let had = MARKS.with(|m| m.borrow().get(&key).map(|(m, _)| *m));
        if message.is_empty() {
            if let Some(m) = had {
                MARKS.with(|x| x.borrow_mut().remove(&key));
                unsafe {
                    let _ = wm::DestroyWindow(HWND(m as *mut _));
                }
            }
            return;
        }
        let mark = match had {
            Some(m) => HWND(m as *mut _),
            None => {
                let class = win::register("PhaiErrorMark", Some(mark_proc), None);
                let parent = unsafe { wm::GetParent(control) }.unwrap_or(self.owner);
                let m = unsafe { wm::CreateWindowExW(wm::WINDOW_EX_STYLE(0), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_CHILD | wm::WS_VISIBLE, 0, 0, 1, 1, Some(parent), None, Some(win::instance()), None) }.unwrap_or_default();
                unsafe {
                    let _ = SetWindowSubclass(control, Some(watch_proc), 11, 0);
                }
                m
            }
        };
        MARKS.with(|x| x.borrow_mut().insert(key, (mark.0 as isize, message.to_string())));
        crate::props::tooltip(mark, message);
        place_mark(control, mark);
    }

    /// The words `control` is marked with; empty when none (GetError).
    pub fn error(&self, control: impl Into<HWND>) -> String {
        let key = control.into().0 as isize;
        MARKS.with(|m| m.borrow().get(&key).map(|(_, s)| s.clone())).unwrap_or_default()
    }

    /// Every mark of this window taken away.
    pub fn clear(&self) {
        let mine: Vec<isize> = MARKS.with(|m| m.borrow().keys().copied().filter(|k| unsafe { wm::GetAncestor(HWND(*k as *mut _), wm::GA_ROOT) } == self.owner).collect());
        for k in mine {
            self.set_error(HWND(k as *mut _), "");
        }
    }
}

// --- NotifyIcon ----------------------------------------------------------------------------------

/// What a NotifyIcon tells its window: `WPARAM` its id, `LPARAM`'s low word the mouse message
/// (`WM_LBUTTONUP`, `WM_LBUTTONDBLCLK`, `WM_RBUTTONUP`) or what became of its notice
/// ([`NIN_BALLOONUSERCLICK`], [`NIN_BALLOONTIMEOUT`]).
pub const WM_TRAY: u32 = wm::WM_APP + 0x3E5;

/// Its notice ([`NotifyIcon::show_balloon_tip`]) clicked - WinForms' BalloonTipClicked.
pub const NIN_BALLOONUSERCLICK: u32 = wm::WM_USER + 5;
/// Its notice gone unclicked: timed out, or closed with its X - BalloonTipClosed.
pub const NIN_BALLOONTIMEOUT: u32 = wm::WM_USER + 4;

/// Explorer's "TaskbarCreated": broadcast when the taskbar comes back (Explorer restarted, or
/// crashed and started again) - every icon in the corner is gone then, and each program adds
/// its own again ([`add_all_again`]; the generated code of a form with a NotifyIcon does).
/// A broadcast reaches top-level windows only, hidden or owned ones too (a form that starts
/// hidden, one not on the taskbar) - not a child window (an MDI child form, a user control).
pub fn taskbar_created() -> u32 {
    static MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *MSG.get_or_init(|| unsafe { wm::RegisterWindowMessageW(windows::core::w!("TaskbarCreated")) })
}

/// WinForms' NotifyIcon: the program's icon in the corner of the taskbar, its words when the mouse
/// rests on it.
#[derive(Clone, Copy, Debug, Default)]
pub struct NotifyIcon {
    pub owner: HWND,
    pub id: u32,
}

/// What each icon shows now - its words, whether it shows, its picture - to add it again as it
/// was when the taskbar comes back. By owner and id.
struct Kept {
    text: String,
    visible: bool,
    icon: isize,
}

static KEPT: std::sync::Mutex<Option<HashMap<(isize, u32), Kept>>> = std::sync::Mutex::new(None);

fn kept<R>(f: impl FnOnce(&mut HashMap<(isize, u32), Kept>) -> R) -> R {
    let mut k = KEPT.lock().unwrap_or_else(|e| e.into_inner());
    f(k.get_or_insert_with(HashMap::new))
}

/// Every icon the program has in the corner put there again, as it is now - after Explorer's
/// [`taskbar_created`]. One already there is let be. How many were added.
pub fn add_all_again() -> usize {
    let all: Vec<(NotifyIcon, String, bool, isize)> = kept(|k| k.iter().map(|((o, id), v)| (NotifyIcon { owner: HWND(*o as *mut _), id: *id }, v.text.clone(), v.visible, v.icon)).collect());
    all.into_iter().filter(|(n, text, visible, icon)| n.add(text, *visible, wm::HICON(*icon as *mut _))).count()
}

fn tray_data(owner: HWND, id: u32) -> shell::NOTIFYICONDATAW {
    shell::NOTIFYICONDATAW { cbSize: std::mem::size_of::<shell::NOTIFYICONDATAW>() as u32, hWnd: owner, uID: id, ..Default::default() }
}

fn copy_into(dst: &mut [u16], s: &str) {
    let w: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect();
    dst[..w.len()].copy_from_slice(&w);
    dst[w.len()] = 0;
}

impl NotifyIcon {
    /// Shown now when `visible`; the program's own icon (the exe's), Windows' when it has none.
    pub fn new(owner: HWND, id: u32, text: &str, visible: bool) -> NotifyIcon {
        let n = NotifyIcon { owner, id };
        let icon = crate::icon::app_icon(win::px(owner, 16)).unwrap_or_else(|| unsafe { wm::LoadIconW(None, wm::IDI_APPLICATION) }.unwrap_or_default());
        kept(|k| k.insert((owner.0 as isize, id), Kept { text: text.to_string(), visible, icon: icon.0 as isize }));
        // A program running with more rights than Explorer (as administrator, as LocalSystem)
        // hears its TaskbarCreated only when it lets it through.
        unsafe {
            let _ = wm::ChangeWindowMessageFilterEx(owner, taskbar_created(), wm::MSGFLT_ALLOW, None);
        }
        n.add(text, visible, icon);
        n
    }

    /// Into the corner: NIM_ADD, as it is. False when Windows did not (it is there already, or
    /// there is no taskbar).
    fn add(&self, text: &str, visible: bool, icon: wm::HICON) -> bool {
        let mut d = tray_data(self.owner, self.id);
        d.uFlags = shell::NIF_ICON | shell::NIF_MESSAGE | shell::NIF_TIP | shell::NIF_STATE;
        d.uCallbackMessage = WM_TRAY;
        d.hIcon = icon;
        copy_into(&mut d.szTip, text);
        d.dwStateMask = shell::NIS_HIDDEN;
        d.dwState = if visible { shell::NOTIFY_ICON_STATE(0) } else { shell::NIS_HIDDEN };
        unsafe { shell::Shell_NotifyIconW(shell::NIM_ADD, &d).as_bool() }
    }

    /// Put in the corner again as it is now - its words, shown or not, its picture - after the
    /// taskbar came back ([`taskbar_created`]); [`add_all_again`] does every icon.
    pub fn add_again(&self) -> bool {
        let Some((text, visible, icon)) = kept(|k| k.get(&(self.owner.0 as isize, self.id)).map(|v| (v.text.clone(), v.visible, v.icon))) else { return false };
        self.add(&text, visible, wm::HICON(icon as *mut _))
    }

    /// Another picture in the corner - WinForms' Icon. The icon stays the program's to free.
    pub fn set_icon(&self, icon: wm::HICON) {
        kept(|k| {
            if let Some(v) = k.get_mut(&(self.owner.0 as isize, self.id)) {
                v.icon = icon.0 as isize;
            }
        });
        let mut d = tray_data(self.owner, self.id);
        d.uFlags = shell::NIF_ICON;
        d.hIcon = icon;
        unsafe {
            let _ = shell::Shell_NotifyIconW(shell::NIM_MODIFY, &d);
        }
    }

    /// The words shown when the mouse rests on it.
    pub fn set_text(&self, text: &str) {
        kept(|k| {
            if let Some(v) = k.get_mut(&(self.owner.0 as isize, self.id)) {
                v.text = text.to_string();
            }
        });
        let mut d = tray_data(self.owner, self.id);
        d.uFlags = shell::NIF_TIP;
        copy_into(&mut d.szTip, text);
        unsafe {
            let _ = shell::Shell_NotifyIconW(shell::NIM_MODIFY, &d);
        }
    }

    pub fn set_visible(&self, on: bool) {
        kept(|k| {
            if let Some(v) = k.get_mut(&(self.owner.0 as isize, self.id)) {
                v.visible = on;
            }
        });
        let mut d = tray_data(self.owner, self.id);
        d.uFlags = shell::NIF_STATE;
        d.dwStateMask = shell::NIS_HIDDEN;
        d.dwState = if on { shell::NOTIFY_ICON_STATE(0) } else { shell::NIS_HIDDEN };
        unsafe {
            let _ = shell::Shell_NotifyIconW(shell::NIM_MODIFY, &d);
        }
    }

    /// A notice from it, as Windows shows them (ShowBalloonTip).
    pub fn show_balloon_tip(&self, title: &str, text: &str) {
        let mut d = tray_data(self.owner, self.id);
        d.uFlags = shell::NIF_INFO;
        copy_into(&mut d.szInfoTitle, title);
        copy_into(&mut d.szInfo, text);
        d.dwInfoFlags = shell::NIIF_INFO;
        unsafe {
            let _ = shell::Shell_NotifyIconW(shell::NIM_MODIFY, &d);
        }
    }

    /// Out of the corner for good - the generated code does it as the window closes (Dispose).
    pub fn remove(&self) {
        kept(|k| k.remove(&(self.owner.0 as isize, self.id)));
        let d = tray_data(self.owner, self.id);
        unsafe {
            let _ = shell::Shell_NotifyIconW(shell::NIM_DELETE, &d);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Which hidden windows a broadcast reaches, as Explorer's TaskbarCreated is broadcast: a
    /// form that starts hidden, one owned by another (ShowInTaskbar = false, or shown over its
    /// owner), the hidden owner itself. The message is one only this test knows, so every other
    /// program's windows let it be.
    #[test]
    #[ignore = "broadcasts a message no other program knows to every window on the desktop"]
    fn a_broadcast_reaches_hidden_and_owned_windows() {
        use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
        static PROBE: AtomicU32 = AtomicU32::new(0);
        static GOT: [AtomicUsize; 3] = [AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0)];
        extern "system" fn hear(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if msg != 0 && msg == PROBE.load(Ordering::SeqCst) {
                let which = unsafe { wm::GetWindowLongPtrW(h, wm::GWLP_USERDATA) } as usize;
                GOT[which].fetch_add(1, Ordering::SeqCst);
                return LRESULT(0);
            }
            win::def(h, msg, w, l)
        }
        win::init();
        let name = wide(&format!("PhaiStudio.BroadcastProbe.{}", std::process::id()));
        PROBE.store(unsafe { wm::RegisterWindowMessageW(PCWSTR(name.as_ptr())) }, Ordering::SeqCst);
        let class = win::register("PhaiBroadcastProbe", Some(hear), None);
        let make = |ex: wm::WINDOW_EX_STYLE, style: wm::WINDOW_STYLE, owner: Option<HWND>, which: isize| unsafe {
            let h = wm::CreateWindowExW(ex, PCWSTR(class.as_ptr()), PCWSTR::null(), style, 0, 0, 100, 100, owner, None, Some(win::instance()), None).unwrap();
            wm::SetWindowLongPtrW(h, wm::GWLP_USERDATA, which);
            h
        };
        // A form that starts hidden: never shown, unowned.
        let form = make(Default::default(), wm::WS_OVERLAPPEDWINDOW, None, 0);
        // The hidden owner a form not on the taskbar gets (`form::hidden_owner`'s kind), and that form.
        let owner = make(wm::WS_EX_TOOLWINDOW, wm::WS_POPUP, None, 1);
        let owned = make(Default::default(), wm::WS_OVERLAPPEDWINDOW, Some(owner), 2);
        unsafe {
            assert!(!wm::IsWindowVisible(form).as_bool() && !wm::IsWindowVisible(owned).as_bool());
            wm::SendNotifyMessageW(wm::HWND_BROADCAST, PROBE.load(Ordering::SeqCst), WPARAM(0), LPARAM(0)).unwrap();
            let start = std::time::Instant::now();
            let mut m = wm::MSG::default();
            while start.elapsed() < std::time::Duration::from_millis(500) {
                while wm::PeekMessageW(&mut m, None, 0, 0, wm::PM_REMOVE).as_bool() {
                    let _ = wm::TranslateMessage(&m);
                    wm::DispatchMessageW(&m);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
        let got: Vec<usize> = GOT.iter().map(|g| g.load(Ordering::SeqCst)).collect();
        unsafe {
            let _ = wm::DestroyWindow(owned);
            let _ = wm::DestroyWindow(owner);
            let _ = wm::DestroyWindow(form);
        }
        println!("hidden form {}, hidden owner {}, hidden owned form {}", got[0], got[1], got[2]);
        assert_eq!(got[0], 1, "a form that starts hidden hears it");
        assert_eq!(got[1], 1, "the hidden owner hears it");
        assert_eq!(got[2], 1, "a hidden form owned by another hears it");
    }

    /// FileOk cancelled: the dialog is shown again on the file chosen; let be, the choice stands.
    #[test]
    fn file_ok_cancelled_shows_the_dialog_again_on_the_same_file() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static ASKED: AtomicUsize = AtomicUsize::new(0);
        extern "system" fn host(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            if msg == crate::events::WM_EVENT && crate::events::decode(w) == (7, crate::events::FILE_OK) {
                let e = unsafe { crate::events::args::<crate::events::FileOkEventArgs>(l) };
                // The first choice refused.
                if ASKED.fetch_add(1, Ordering::SeqCst) == 0 {
                    e.cancel();
                }
                return LRESULT(0);
            }
            win::def(h, msg, w, l)
        }
        win::init();
        let class = win::register("PhaiFileOkTestHost", Some(host), None);
        let owner = unsafe { wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_OVERLAPPEDWINDOW, 0, 0, 100, 100, None, None, Some(win::instance()), None).unwrap_or_default() };
        let shown = std::cell::RefCell::new(Vec::new());
        let got = checked(owner, 7, |name| {
            shown.borrow_mut().push(name.to_string());
            vec![PathBuf::from(r"C:\data\first.txt")]
        });
        assert_eq!(*shown.borrow(), vec![String::new(), r"C:\data\first.txt".to_string()], "shown again on the same file");
        assert_eq!(got, vec![PathBuf::from(r"C:\data\first.txt")]);
        assert_eq!(ASKED.load(Ordering::SeqCst), 2);
        // No id: no FileOk asked.
        assert_eq!(checked(owner, 0, |_| vec![PathBuf::from("x")]), vec![PathBuf::from("x")]);
        assert_eq!(ASKED.load(Ordering::SeqCst), 2);
        unsafe {
            let _ = wm::DestroyWindow(owner);
        }
    }

    #[test]
    fn a_winforms_filter_becomes_windows_pairs() {
        let f = filter_of("Text files|*.txt|All files|*.*");
        assert_eq!(String::from_utf16_lossy(&f), "Text files\0*.txt\0All files\0*.*\0\0");
        assert_eq!(String::from_utf16_lossy(&filter_of("Pictures")), "Pictures\0*.*\0\0");
    }
}
