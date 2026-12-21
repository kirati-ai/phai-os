//! A web page inside a window, as WinForms' WebView2 control: `kind = "browser"` in a form,
//! `url` the page it opens, `ui.<id>.navigate(...)` to open another.
//!
//! The page is drawn by **Phai's own engine**, Phai Web Runtime, when it is installed (phai-browser's
//! request, docs/plan-big-requests.md ว4): a process of its own, Servo with Phai's patches, that
//! this control talks to through crate phai-webview (docs/webview.md): the page's pictures drawn
//! here, the mouse and keys sent there, `window.chrome.webview.postMessage` heard as before. No
//! feature is needed for it. Without the runtime (or with `PHAI_WEB_ENGINE=edge`) the page is
//! Microsoft Edge WebView2, as before: It is built only with this crate's `browser` feature,
//! which brings in Microsoft's WebView2 COM bindings (`webview2-com`); a program that does not
//! turn it on still compiles, and the control says in its place that the page cannot be shown.
//! The designer never opens a page: it shows the address in a frame ([`placeholder`]).
//!
//! WebView2 is loaded at run time, never at load time: `WebView2Loader.dll` is looked for beside
//! the program only (`LOAD_LIBRARY_SEARCH_APPLICATION_DIR`, so a copy planted elsewhere on the
//! search path is never picked up). A program whose loader or runtime is missing starts all the
//! same, and the control says why it shows nothing.
//!
//! The page starts once the window exists (a message the control posts to itself), never while
//! the form is still being built: making WebView2 pumps messages, and a form half made would get
//! them. Its data (cookies, cache) is kept under `%LOCALAPPDATA%\<program>\WebView2`, because the
//! default - beside the program - is not writable in Program Files.

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi;
use windows::Win32::UI::WindowsAndMessaging as wm;

use crate::text::t;
use crate::win;

/// Posted by the control to itself once it exists: start the page.
const WM_START: u32 = wm::WM_APP + 0x0B10;

/// The notification code the parent hears (in WM_COMMAND's high word) when the page sent the
/// program a message - `window.chrome.webview.postMessage("...")` - which [`message`] then reads.
pub const MESSAGE_RECEIVED: u16 = 0x0B01;

struct Browser {
    /// The page asked for: opened when WebView2 is ready, or now if it already is.
    url: String,
    /// What the control says while there is no page: why, or the address in the designer.
    note: String,
    /// The one host whose certificate errors are accepted ([`allow_certificate_errors_for`]).
    trusted_host: Option<String>,
    /// What the page sent last ([`message`]).
    message: String,
    #[cfg(feature = "browser")]
    view: Option<engine::View>,
    /// The page in Phai Web Runtime, when it draws it.
    phai: Option<phai_engine::Page>,
}

/// A browser control showing `url` (empty: a blank page).
pub fn browser(parent: HWND, id: i32, url: &str) -> HWND {
    let h = make(parent, id, url, String::new());
    unsafe {
        let _ = wm::PostMessageW(Some(h), WM_START, WPARAM(0), LPARAM(0));
    }
    h
}

/// What the designer draws for a browser control: its address in a frame, no page.
pub fn placeholder(parent: HWND, id: i32, url: &str) -> HWND {
    let note = if url.trim().is_empty() { t("Web page").to_string() } else { format!("{}: {}", t("Web page"), url.trim()) };
    make(parent, id, url, note)
}

fn make(parent: HWND, id: i32, url: &str, note: String) -> HWND {
    let class = win::register("PhaiBrowser", Some(proc_), None);
    let h = unsafe {
        wm::CreateWindowExW(
            Default::default(),
            PCWSTR(class.as_ptr()),
            PCWSTR::null(),
            wm::WS_CHILD | wm::WS_VISIBLE | wm::WS_CLIPSIBLINGS | wm::WS_CLIPCHILDREN | wm::WS_TABSTOP,
            0,
            0,
            10,
            10,
            Some(parent),
            Some(wm::HMENU(id as isize as *mut _)),
            Some(win::instance()),
            None,
        )
        .unwrap_or_default()
    };
    // Known to the library, as a split container is, so a form's id finds it (control_by_id).
    win::register_kind(h, win::Kind::Group);
    win::set_state(
        h,
        Box::new(Browser {
            url: url.trim().to_string(),
            note,
            trusted_host: None,
            message: String::new(),
            #[cfg(feature = "browser")]
            view: None,
            phai: None,
        }),
    );
    h
}

/// Opens `url`. Before the page is ready it is remembered and opened when it is.
pub fn navigate(h: impl Into<HWND>, url: &str) {
    let h: HWND = h.into();
    let Some(b) = (unsafe { win::state::<Browser>(h) }) else { return };
    b.url = url.trim().to_string();
    if let Some(p) = &mut b.phai {
        p.open(&b.url);
        return;
    }
    #[cfg(feature = "browser")]
    if let Some(v) = &b.view {
        v.navigate(&b.url);
    }
}

/// What the page sent last with `window.chrome.webview.postMessage(...)` - a string as it was
/// sent, anything else as JSON. The parent heard [`MESSAGE_RECEIVED`] when it came.
pub fn message(h: impl Into<HWND>) -> String {
    unsafe { win::state::<Browser>(h.into()) }.map(|b| b.message.clone()).unwrap_or_default()
}

/// `text` taken as a message from the page - kept for [`message`], and the parent told - as the
/// page sends one (and as a test sends one in its place: a quiet test cannot click in the page).
pub fn receive(h: impl Into<HWND>, text: &str) {
    let h: HWND = h.into();
    let Some(b) = (unsafe { win::state::<Browser>(h) }) else { return };
    b.message = text.to_string();
    unsafe {
        if let Ok(parent) = wm::GetParent(h) {
            let id = wm::GetDlgCtrlID(h) as usize & 0xFFFF;
            wm::SendMessageW(parent, wm::WM_COMMAND, Some(WPARAM(id | ((MESSAGE_RECEIVED as usize) << 16))), Some(LPARAM(h.0 as isize)));
        }
    }
}

/// Posted to the control from WebView2's handler: a message from the page waits in `pending`.
const WM_MESSAGE: u32 = wm::WM_APP + 0x0B11;

/// The address shown now: the page's own once it has one, else the one asked for.
pub fn url(h: impl Into<HWND>) -> String {
    let h: HWND = h.into();
    let Some(b) = (unsafe { win::state::<Browser>(h) }) else { return String::new() };
    if let Some(p) = b.phai.as_ref().filter(|p| !p.url.is_empty()) {
        return p.url.clone();
    }
    #[cfg(feature = "browser")]
    if let Some(s) = b.view.as_ref().and_then(engine::View::source) {
        return s;
    }
    b.url.clone()
}

/// Loads the page again.
pub fn reload(h: impl Into<HWND>) {
    let Some(b) = (unsafe { win::state::<Browser>(h.into()) }) else { return };
    if let Some(p) = &mut b.phai {
        p.view.send(&phai_webview::Command::Reload);
        return;
    }
    #[cfg(feature = "browser")]
    if let Some(v) = b.view.as_ref() {
        v.reload();
    }
}

/// The page before this one, as the browser's Back button.
pub fn go_back(h: impl Into<HWND>) {
    let Some(b) = (unsafe { win::state::<Browser>(h.into()) }) else { return };
    if let Some(p) = &mut b.phai {
        p.view.send(&phai_webview::Command::Back);
        return;
    }
    #[cfg(feature = "browser")]
    if let Some(v) = b.view.as_ref() {
        v.go_back();
    }
}

/// Which engine shows the page: `"phai"` (Phai Web Runtime), `"edge"` (WebView2), or `""` (none yet).
pub fn engine(h: impl Into<HWND>) -> &'static str {
    let Some(b) = (unsafe { win::state::<Browser>(h.into()) }) else { return "" };
    if b.phai.is_some() {
        return "phai";
    }
    #[cfg(feature = "browser")]
    if b.view.is_some() {
        return "edge";
    }
    ""
}

/// Runs `script` in the page (Phai Web Runtime only); its result comes back to `done` on the
/// window's thread. False when the page is not Phai's.
pub fn eval(h: impl Into<HWND>, script: &str, done: impl FnOnce(String) + 'static) -> bool {
    let Some(p) = (unsafe { win::state::<Browser>(h.into()) }).and_then(|b| b.phai.as_mut()) else { return false };
    let id = p.view.eval(script);
    p.waiting.push((id, Box::new(done)));
    true
}

/// Sends the page a message: `window.chrome.webview`'s `message` event (Phai Web Runtime only).
pub fn post(h: impl Into<HWND>, text: &str) -> bool {
    let Some(p) = (unsafe { win::state::<Browser>(h.into()) }).and_then(|b| b.phai.as_mut()) else { return false };
    p.view.send(&phai_webview::Command::Post(text.to_string()));
    true
}

/// Accepts a certificate the computer does not trust - one a server made itself - for `host` only
/// (`192.168.0.10`, `server.office.local`), instead of WebView2's warning page; every other host
/// is checked as any browser checks it. For a program that talks to one server of its own inside
/// an office, whose address it already holds: what this accepts is no weaker than plain HTTP to
/// that server, and the page stays encrypted. Empty takes it back.
pub fn allow_certificate_errors_for(h: impl Into<HWND>, host: &str) {
    if let Some(b) = unsafe { win::state::<Browser>(h.into()) } {
        let host = host.trim().to_ascii_lowercase();
        b.trusted_host = (!host.is_empty()).then_some(host);
    }
}

/// The host of `url`, in lower case, without its port: what [`allow_certificate_errors_for`] is
/// compared with.
pub fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
    let host = if authority.starts_with('[') {
        authority.split_once(']').map_or(authority, |(h, _)| h).trim_start_matches('[')
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.to_ascii_lowercase()
}

/// Whether a page is showing (Phai Web Runtime or WebView2 started).
pub fn ready(h: impl Into<HWND>) -> bool {
    let Some(b) = (unsafe { win::state::<Browser>(h.into()) }) else { return false };
    #[cfg(feature = "browser")]
    if b.view.is_some() {
        return true;
    }
    b.phai.as_ref().is_some_and(|p| p.ready)
}

fn start(h: HWND) {
    // Phai's own engine first (PHAI_WEB_ENGINE=edge: WebView2 even so)
    let edge_asked = std::env::var("PHAI_WEB_ENGINE").is_ok_and(|e| e.eq_ignore_ascii_case("edge"));
    if !edge_asked {
        if let Some(exe) = phai_webview::runtime() {
            match phai_engine::Page::start(h, &exe) {
                Ok(mut p) => {
                    let Some(b) = (unsafe { win::state::<Browser>(h) }) else { return };
                    if let Some(host) = &b.trusted_host {
                        p.view.send(&phai_webview::Command::TrustHost(host.clone()));
                    }
                    p.open(&b.url);
                    b.phai = Some(p);
                    b.note.clear();
                    fit(h);
                    return;
                }
                Err(e) => {
                    if let Some(b) = unsafe { win::state::<Browser>(h) } {
                        b.note = crate::text::tf("The page cannot be opened: {0}", &[&e]);
                    }
                }
            }
        }
    }
    #[cfg(feature = "browser")]
    {
        // Making WebView2 pumps messages, and the program's own may run in that time - a
        // navigate() among them, which can only remember its address while there is no page. So
        // the state is read again once WebView2 is there, and the page opened is the address asked
        // for last, never the one there was when starting (which left the window blank).
        let made = engine::View::new(h);
        let Some(b) = (unsafe { win::state::<Browser>(h) }) else { return };
        match made {
            Ok(v) => {
                v.navigate(&b.url);
                b.view = Some(v);
                fit(h);
            }
            Err(why) => b.note = why,
        }
    }
    #[cfg(not(feature = "browser"))]
    {
        let Some(b) = (unsafe { win::state::<Browser>(h) }) else { return };
        if b.note.is_empty() {
            b.note = t("The page cannot be shown: Phai Web Runtime is not installed on this computer.").to_string();
        }
    }
    unsafe {
        let _ = Gdi::InvalidateRect(Some(h), None, true);
    }
}

fn fit(h: HWND) {
    if let Some(p) = unsafe { win::state::<Browser>(h) }.and_then(|b| b.phai.as_mut()) {
        let mut r = RECT::default();
        unsafe {
            let _ = wm::GetClientRect(h, &mut r);
        }
        p.resize((r.right - r.left).max(1) as u32, (r.bottom - r.top).max(1) as u32, win::dpi(h) as f32 / 96.0);
        return;
    }
    #[cfg(feature = "browser")]
    if let Some(v) = unsafe { win::state::<Browser>(h) }.and_then(|b| b.view.as_ref()) {
        let mut r = RECT::default();
        unsafe {
            let _ = wm::GetClientRect(h, &mut r);
        }
        v.set_bounds(r);
    }
    #[cfg(not(feature = "browser"))]
    let _ = h;
}

extern "system" fn proc_(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // the page in Phai Web Runtime: its events, its picture, the mouse and keys
    if let Some(r) = phai_engine::message(h, msg, w, l) {
        return r;
    }
    match msg {
        WM_START => {
            start(h);
            LRESULT(0)
        }
        // The page's message, handed on now that WebView2's own handler has returned.
        WM_MESSAGE => {
            let text = unsafe { Box::from_raw(l.0 as *mut String) };
            receive(h, &text);
            LRESULT(0)
        }
        wm::WM_SIZE => {
            fit(h);
            unsafe {
                let _ = Gdi::InvalidateRect(Some(h), None, false);
            }
            LRESULT(0)
        }
        wm::WM_ERASEBKGND => LRESULT(1),
        wm::WM_PAINT => unsafe {
            let mut ps = Gdi::PAINTSTRUCT::default();
            let screen = Gdi::BeginPaint(h, &mut ps);
            let buf = win::off_screen(h, screen);
            let dc = buf.dc;
            let mut r = RECT::default();
            let _ = wm::GetClientRect(h, &mut r);
            win::fill(dc, &r, win::window_background_for(h));
            phai_engine::paint(h, dc);
            let note = win::state::<Browser>(h).map(|b| b.note.clone()).unwrap_or_default();
            if !note.is_empty() {
                // A frame, so the control can be seen and placed, and the note in the middle.
                let th = crate::theme::current();
                let line = th.var_color("--border").unwrap_or(crate::theme::Color::rgb(0xc8, 0xc8, 0xc8));
                win::fill(dc, &RECT { left: r.left, top: r.top, right: r.right, bottom: r.top + 1 }, line);
                win::fill(dc, &RECT { left: r.left, top: r.bottom - 1, right: r.right, bottom: r.bottom }, line);
                win::fill(dc, &RECT { left: r.left, top: r.top, right: r.left + 1, bottom: r.bottom }, line);
                win::fill(dc, &RECT { left: r.right - 1, top: r.top, right: r.right, bottom: r.bottom }, line);
                let muted = th.var_color("--muted").unwrap_or(crate::theme::Color::rgb(0x5f, 0x5f, 0x5f));
                let font = win::font(h, 9, false);
                let old = Gdi::SelectObject(dc, font.into());
                Gdi::SetBkMode(dc, Gdi::TRANSPARENT);
                Gdi::SetTextColor(dc, windows::Win32::Foundation::COLORREF(muted.r as u32 | (muted.g as u32) << 8 | (muted.b as u32) << 16));
                let mut text: Vec<u16> = note.encode_utf16().collect();
                let mut box_ = RECT { left: r.left + 12, top: r.top + 12, right: r.right - 12, bottom: r.bottom - 12 };
                let _ = Gdi::DrawTextW(dc, &mut text, &mut box_, Gdi::DT_CENTER | Gdi::DT_VCENTER | Gdi::DT_WORDBREAK | Gdi::DT_NOPREFIX);
                Gdi::SelectObject(dc, old);
            }
            drop(buf);
            let _ = Gdi::EndPaint(h, &ps);
            LRESULT(0)
        },
        wm::WM_NCDESTROY => {
            // Dropping the state closes WebView2 (engine::View's Drop).
            drop(unsafe { win::take_state::<Browser>(h) });
            win::forget_kind(h);
            unsafe { wm::DefWindowProcW(h, msg, w, l) }
        }
        _ => unsafe { wm::DefWindowProcW(h, msg, w, l) },
    }
}

#[cfg(test)]
mod tests {
    use super::host_of;

    #[test]
    fn a_host_is_read_out_of_an_address() {
        assert_eq!(host_of("https://192.168.0.108/phaidesk/admin.php"), "192.168.0.108");
        assert_eq!(host_of("https://Server.Office.Local:8443/x"), "server.office.local");
        assert_eq!(host_of("http://user@host.example/"), "host.example");
        assert_eq!(host_of("https://[::1]:443/"), "::1");
        assert_eq!(host_of("https://evil.example/?h=192.168.0.108"), "evil.example");
        assert_eq!(host_of("https://192.168.0.108.evil.example/"), "192.168.0.108.evil.example");
    }
}

#[cfg(feature = "browser")]
mod engine {
    use std::path::PathBuf;
    use std::sync::mpsc;

    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Environment, ICoreWebView2_14, COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW,
    };
    use webview2_com::{CreateCoreWebView2ControllerCompletedHandler, CreateCoreWebView2EnvironmentCompletedHandler, ServerCertificateErrorDetectedEventHandler, WebMessageReceivedEventHandler};
    use windows::core::{Interface, HRESULT, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{E_POINTER, HWND, RECT};
    use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, COINIT_APARTMENTTHREADED};
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_APPLICATION_DIR};

    use crate::text::t;

    pub(super) struct View {
        controller: ICoreWebView2Controller,
        webview: ICoreWebView2,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// `%LOCALAPPDATA%\<program>\WebView2`: the default, beside the program, is not writable in
    /// Program Files, and WebView2 then fails without a word.
    fn data_folder() -> PathBuf {
        let program = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "PhaiApp".to_string());
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join(program).join("WebView2")
    }

    type CreateWithOptions = unsafe extern "system" fn(PCWSTR, PCWSTR, *mut core::ffi::c_void, *mut core::ffi::c_void) -> HRESULT;

    fn environment() -> Result<ICoreWebView2Environment, String> {
        let missing = || t("The page cannot be shown: WebView2Loader.dll is not beside the program.").to_string();
        let name = wide("WebView2Loader.dll");
        let module = unsafe { LoadLibraryExW(PCWSTR(name.as_ptr()), None, LOAD_LIBRARY_SEARCH_APPLICATION_DIR) }.map_err(|_| missing())?;
        let proc = unsafe { GetProcAddress(module, windows::core::s!("CreateCoreWebView2EnvironmentWithOptions")) }.ok_or_else(missing)?;
        // The documented signature of the documented export.
        let create: CreateWithOptions = unsafe { std::mem::transmute(proc) };
        let folder = data_folder();
        let _ = std::fs::create_dir_all(&folder);
        let folder = wide(&folder.to_string_lossy());

        let (tx, rx) = mpsc::channel();
        CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
            Box::new(move |handler| {
                let hr = unsafe { create(PCWSTR::null(), PCWSTR(folder.as_ptr()), std::ptr::null_mut(), handler.as_raw()) };
                hr.ok().map_err(webview2_com::Error::WindowsError)
            }),
            Box::new(move |error, environment| {
                error?;
                let _ = tx.send(environment.ok_or_else(|| windows::core::Error::from(E_POINTER)));
                Ok(())
            }),
        )
        .map_err(|_| no_runtime())?;
        rx.recv().map_err(|_| no_runtime())?.map_err(|_| no_runtime())
    }

    fn no_runtime() -> String {
        t("The page cannot be shown: Microsoft Edge WebView2 Runtime is not installed on this computer.").to_string()
    }

    impl View {
        pub(super) fn new(host: HWND) -> Result<View, String> {
            // WebView2 wants a single-threaded apartment; one the program made already is fine.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            }
            let environment = environment()?;
            let (tx, rx) = mpsc::channel();
            CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
                Box::new(move |handler| unsafe { environment.CreateCoreWebView2Controller(host, &handler).map_err(webview2_com::Error::WindowsError) }),
                Box::new(move |error, controller| {
                    error?;
                    let _ = tx.send(controller.ok_or_else(|| windows::core::Error::from(E_POINTER)));
                    Ok(())
                }),
            )
            .map_err(|_| no_runtime())?;
            let controller = rx.recv().map_err(|_| no_runtime())?.map_err(|_| no_runtime())?;
            let webview = unsafe { controller.CoreWebView2() }.map_err(|_| no_runtime())?;
            unsafe {
                let _ = controller.SetIsVisible(true);
            }
            // A certificate error on the one host the program named is accepted
            // (super::allow_certificate_errors_for); WebView2's own page for every other.
            if let Ok(w14) = webview.cast::<ICoreWebView2_14>() {
                let window = host.0 as isize;
                let mut token = 0i64;
                let handler = ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_view, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut raw = PWSTR::null();
                    let url = unsafe {
                        if args.RequestUri(&mut raw).is_err() || raw.is_null() {
                            return Ok(());
                        }
                        let s = raw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(raw.0 as *const _));
                        s
                    };
                    let trusted = unsafe { crate::win::state::<super::Browser>(HWND(window as *mut _)) }.and_then(|b| b.trusted_host.clone());
                    if trusted.is_some_and(|t| t == super::host_of(&url)) {
                        unsafe {
                            let _ = args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW);
                        }
                    }
                    Ok(())
                }));
                unsafe {
                    let _ = w14.add_ServerCertificateErrorDetected(&handler, &mut token);
                }
            }
            // A message from the page (window.chrome.webview.postMessage): posted to the control,
            // which tells its parent once this handler has returned.
            {
                let window = host.0 as isize;
                let mut token = 0i64;
                let handler = WebMessageReceivedEventHandler::create(Box::new(move |_view, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut raw = PWSTR::null();
                    let text = unsafe {
                        if args.TryGetWebMessageAsString(&mut raw).is_err() || raw.is_null() {
                            raw = PWSTR::null();
                            if args.WebMessageAsJson(&mut raw).is_err() || raw.is_null() {
                                return Ok(());
                            }
                        }
                        let s = raw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(raw.0 as *const _));
                        s
                    };
                    let boxed = Box::into_raw(Box::new(text));
                    unsafe {
                        if windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(window as *mut _)), super::WM_MESSAGE, windows::Win32::Foundation::WPARAM(0), windows::Win32::Foundation::LPARAM(boxed as isize)).is_err() {
                            drop(Box::from_raw(boxed));
                        }
                    }
                    Ok(())
                }));
                unsafe {
                    let _ = webview.add_WebMessageReceived(&handler, &mut token);
                }
            }
            Ok(View { controller, webview })
        }

        pub(super) fn navigate(&self, url: &str) {
            let target = if url.is_empty() { "about:blank" } else { url };
            let w = wide(target);
            unsafe {
                let _ = self.webview.Navigate(PCWSTR(w.as_ptr()));
            }
        }

        pub(super) fn source(&self) -> Option<String> {
            let mut raw = PWSTR::null();
            unsafe {
                self.webview.Source(&mut raw).ok()?;
                if raw.is_null() {
                    return None;
                }
                let s = raw.to_string().ok();
                CoTaskMemFree(Some(raw.0 as *const _));
                s
            }
        }

        pub(super) fn reload(&self) {
            unsafe {
                let _ = self.webview.Reload();
            }
        }

        pub(super) fn go_back(&self) {
            unsafe {
                let _ = self.webview.GoBack();
            }
        }

        pub(super) fn set_bounds(&self, r: RECT) {
            unsafe {
                let _ = self.controller.SetBounds(r);
            }
        }
    }

    impl Drop for View {
        fn drop(&mut self) {
            unsafe {
                let _ = self.controller.Close();
            }
        }
    }

}

/// The page in Phai Web Runtime (docs/webview.md): started as a process of its own, its pictures
/// drawn on the control, the mouse and keys sent to it.
mod phai_engine {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    use phai_webview::{Button, Command, DialogKind, Event, Key, Mouse, WebView};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi;
    use windows::Win32::UI::Input::KeyboardAndMouse as kb;
    use windows::Win32::UI::WindowsAndMessaging as wm;

    use crate::win;

    /// Posted by the thread that hears the runtime: events wait.
    const WM_EVENTS: u32 = wm::WM_APP + 0x0B12;
    const WM_MOUSELEAVE: u32 = 0x02A3;

    pub(super) struct Page {
        pub view: WebView,
        /// The runtime said it is up.
        pub ready: bool,
        pub url: String,
        pub title: String,
        /// The page's last picture: width, height, B G R A.
        frame: Option<(u32, u32, Vec<u8>)>,
        cursor: String,
        /// A WM_EVENTS is on its way (one at a time, however many events come).
        posted: Arc<AtomicBool>,
        /// Scripts run with `eval`, waiting for their result.
        pub waiting: Vec<(u32, Box<dyn FnOnce(String)>)>,
        size: (u32, u32, f32),
        tracking: bool,
    }

    impl Page {
        pub fn start(h: HWND, exe: &std::path::Path) -> Result<Page, String> {
            let posted = Arc::new(AtomicBool::new(false));
            let flag = posted.clone();
            let window = h.0 as isize;
            // each program its own cookies and site storage, by its name
            let profile = std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned())).unwrap_or_else(|| "phai".into());
            let view = WebView::start_with(exe, &["--profile", &profile], move || {
                if !flag.swap(true, Ordering::AcqRel) {
                    unsafe {
                        let _ = wm::PostMessageW(Some(HWND(window as *mut _)), WM_EVENTS, WPARAM(0), LPARAM(0));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
            Ok(Page { view, ready: false, url: String::new(), title: String::new(), frame: None, cursor: "default".into(), posted, waiting: Vec::new(), size: (0, 0, 1.0), tracking: false })
        }

        pub fn open(&mut self, url: &str) {
            let target = if url.trim().is_empty() { "about:blank" } else { url.trim() };
            self.view.send(&Command::Open(target.to_string()));
        }

        pub fn resize(&mut self, w: u32, h: u32, scale: f32) {
            if (w, h, scale) != self.size {
                self.size = (w, h, scale);
                self.view.send(&Command::Resize { width: w, height: h, scale });
            }
        }
    }

    fn page(h: HWND) -> Option<&'static mut Page> {
        unsafe { win::state::<super::Browser>(h) }.and_then(|b| b.phai.as_mut())
    }

    /// The page's picture on `dc` at the control's top left.
    pub(super) fn paint(h: HWND, dc: Gdi::HDC) {
        let Some((w, hh, px)) = page(h).and_then(|p| p.frame.as_ref()) else { return };
        let info = Gdi::BITMAPINFO {
            bmiHeader: Gdi::BITMAPINFOHEADER { biSize: std::mem::size_of::<Gdi::BITMAPINFOHEADER>() as u32, biWidth: *w as i32, biHeight: -(*hh as i32), biPlanes: 1, biBitCount: 32, biCompression: Gdi::BI_RGB.0, ..Default::default() },
            ..Default::default()
        };
        unsafe {
            Gdi::SetDIBitsToDevice(dc, 0, 0, *w, *hh, 0, 0, 0, *hh, px.as_ptr() as *const _, &info, Gdi::DIB_RGB_COLORS);
        }
    }

    /// The events come: a picture drawn, a message handed on, a dialog asked.
    fn events(h: HWND) {
        let Some(p) = page(h) else { return };
        p.posted.store(false, Ordering::Release);
        let mut repaint = false;
        let mut messages = Vec::new();
        let mut asks = Vec::new();
        let mut done = Vec::new();
        for e in p.view.events() {
            match e {
                Event::Ready { .. } => p.ready = true,
                Event::Frame { width, height, bgra } => {
                    p.frame = Some((width, height, bgra));
                    repaint = true;
                }
                Event::Url(u) => p.url = u,
                Event::Title(t) => p.title = t,
                Event::Cursor(c) => p.cursor = c,
                Event::Message(m) => messages.push(m),
                Event::EvalDone { id, result } => {
                    if let Some(i) = p.waiting.iter().position(|(w, _)| *w == id) {
                        done.push((p.waiting.remove(i).1, result));
                    }
                }
                Event::NewWindow(u) if !u.is_empty() => p.view.send(&Command::Open(u)),
                Event::Dialog { id, kind, text, value } => asks.push((id, kind, text, value)),
                Event::Failed(why) => {
                    if let Some(b) = unsafe { win::state::<super::Browser>(h) } {
                        b.note = crate::text::tf("The page cannot be opened: {0}", &[&why]);
                    }
                    repaint = true;
                }
                Event::Gone => {
                    if let Some(b) = unsafe { win::state::<super::Browser>(h) } {
                        b.note = crate::text::t("Phai Web Runtime has closed.").to_string();
                        if let Some(p) = b.phai.as_mut() {
                            p.frame = None;
                        }
                    }
                    repaint = true;
                }
                _ => {}
            }
        }
        if repaint {
            unsafe {
                let _ = Gdi::InvalidateRect(Some(h), None, false);
            }
        }
        for (f, r) in done {
            f(r);
        }
        for m in messages {
            super::receive(h, &m);
        }
        // the page's alert, confirm and prompt, asked as Windows asks, then answered
        for (id, kind, text, value) in asks {
            let owner = unsafe { wm::GetAncestor(h, wm::GA_ROOT) };
            let title = page(h).map(|p| p.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| crate::text::t("Web page").to_string());
            let (ok, typed) = match kind {
                DialogKind::Alert => (win::message(Some(owner), &text, &title, wm::MB_ICONINFORMATION) != wm::IDCANCEL, String::new()),
                DialogKind::Confirm => (win::message(Some(owner), &text, &title, wm::MB_OKCANCEL | wm::MB_ICONQUESTION) == wm::IDOK, String::new()),
                DialogKind::Prompt => match crate::dialogs::ask(Some(owner), &title, &text, &value, false) {
                    Some(s) => (true, s),
                    None => (false, String::new()),
                },
            };
            if let Some(p) = page(h) {
                p.view.send(&Command::Answer { id, ok, text: typed });
            }
        }
    }

    fn xy(l: LPARAM) -> (i32, i32) {
        ((l.0 & 0xFFFF) as i16 as i32, ((l.0 >> 16) & 0xFFFF) as i16 as i32)
    }

    fn down(vk: kb::VIRTUAL_KEY) -> bool {
        unsafe { kb::GetKeyState(vk.0 as i32) < 0 }
    }

    /// A key's name as the DOM has it, for the keys that are not letters.
    fn named(vk: u16) -> Option<&'static str> {
        Some(match vk {
            0x08 => "Backspace",
            0x09 => "Tab",
            0x0D => "Enter",
            0x1B => "Escape",
            0x21 => "PageUp",
            0x22 => "PageDown",
            0x23 => "End",
            0x24 => "Home",
            0x25 => "ArrowLeft",
            0x26 => "ArrowUp",
            0x27 => "ArrowRight",
            0x28 => "ArrowDown",
            0x2D => "Insert",
            0x2E => "Delete",
            0x70 => "F1",
            0x71 => "F2",
            0x72 => "F3",
            0x73 => "F4",
            0x74 => "F5",
            0x75 => "F6",
            0x76 => "F7",
            0x77 => "F8",
            0x78 => "F9",
            0x79 => "F10",
            0x7A => "F11",
            0x7B => "F12",
            _ => return None,
        })
    }

    fn key(vk: u16, is_down: bool) -> Option<Key> {
        let ctrl = down(kb::VK_CONTROL);
        let alt = down(kb::VK_MENU);
        let name = match named(vk) {
            Some(n) => n.to_string(),
            // with Ctrl or Alt a letter or digit is a shortcut (Ctrl+A, Ctrl+C): its own key
            None if (ctrl || alt) && (0x30..=0x39).contains(&vk) || (ctrl || alt) && (0x41..=0x5A).contains(&vk) => (vk as u8 as char).to_ascii_lowercase().to_string(),
            None => return None,
        };
        Some(Key { down: is_down, key: name, ctrl, shift: down(kb::VK_SHIFT), alt, meta: false })
    }

    fn css_cursor(name: &str) -> windows::core::PCWSTR {
        match name {
            "pointer" => wm::IDC_HAND,
            "text" | "vertical-text" => wm::IDC_IBEAM,
            "wait" => wm::IDC_WAIT,
            "progress" => wm::IDC_APPSTARTING,
            "crosshair" | "cell" => wm::IDC_CROSS,
            "help" => wm::IDC_HELP,
            "not-allowed" | "no-drop" => wm::IDC_NO,
            "move" | "all-scroll" | "grab" | "grabbing" => wm::IDC_SIZEALL,
            "ew-resize" | "e-resize" | "w-resize" | "col-resize" => wm::IDC_SIZEWE,
            "ns-resize" | "n-resize" | "s-resize" | "row-resize" => wm::IDC_SIZENS,
            "nwse-resize" | "nw-resize" | "se-resize" => wm::IDC_SIZENWSE,
            "nesw-resize" | "ne-resize" | "sw-resize" => wm::IDC_SIZENESW,
            _ => wm::IDC_ARROW,
        }
    }

    /// The control's messages the page takes; none: the control's own.
    pub(super) fn message(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
        if msg == WM_EVENTS {
            events(h);
            return Some(LRESULT(0));
        }
        let p = page(h)?;
        let button = |m: u32| match m {
            wm::WM_RBUTTONDOWN | wm::WM_RBUTTONUP => Button::Right,
            wm::WM_MBUTTONDOWN | wm::WM_MBUTTONUP => Button::Middle,
            _ => Button::Left,
        };
        match msg {
            wm::WM_MOUSEMOVE => {
                if !p.tracking {
                    let mut t = kb::TRACKMOUSEEVENT { cbSize: std::mem::size_of::<kb::TRACKMOUSEEVENT>() as u32, dwFlags: kb::TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                    unsafe {
                        let _ = kb::TrackMouseEvent(&mut t);
                    }
                    p.tracking = true;
                }
                let (x, y) = xy(l);
                p.view.send(&Command::Mouse(Mouse::Move { x, y }));
            }
            WM_MOUSELEAVE => {
                p.tracking = false;
                p.view.send(&Command::Mouse(Mouse::Leave));
            }
            wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN => {
                unsafe {
                    let _ = kb::SetFocus(Some(h));
                    kb::SetCapture(h);
                }
                let (x, y) = xy(l);
                p.view.send(&Command::Mouse(Mouse::Down { x, y, button: button(msg) }));
            }
            wm::WM_LBUTTONUP | wm::WM_RBUTTONUP | wm::WM_MBUTTONUP => {
                unsafe {
                    let _ = kb::ReleaseCapture();
                }
                let (x, y) = xy(l);
                p.view.send(&Command::Mouse(Mouse::Up { x, y, button: button(msg) }));
            }
            wm::WM_MOUSEWHEEL | wm::WM_MOUSEHWHEEL => {
                // a notch (120) is three lines, as Windows scrolls; on screen coordinates
                let notches = ((w.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0;
                let mut pt = POINT { x: (l.0 & 0xFFFF) as i16 as i32, y: ((l.0 >> 16) & 0xFFFF) as i16 as i32 };
                unsafe {
                    let _ = Gdi::ScreenToClient(h, &mut pt);
                }
                let (dx, dy) = if msg == wm::WM_MOUSEWHEEL { (0.0, -notches * 3.0) } else { (notches * 3.0, 0.0) };
                p.view.send(&Command::Wheel { x: pt.x, y: pt.y, dx, dy });
            }
            wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN | wm::WM_KEYUP | wm::WM_SYSKEYUP => {
                let is_down = matches!(msg, wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN);
                match key(w.0 as u16, is_down) {
                    Some(k) => p.view.send(&Command::Key(k)),
                    // letters come as WM_CHAR (Thai from the keyboard's layout, an input method's words)
                    None => return None,
                }
            }
            wm::WM_CHAR => {
                let c = w.0 as u32;
                // control characters are keys (sent as WM_KEYDOWN); a surrogate pair's halves joined
                if c >= 0x20 && !down(kb::VK_CONTROL) {
                    if let Some(ch) = char::from_u32(c) {
                        p.view.send(&Command::Text(ch.to_string()));
                    }
                }
            }
            wm::WM_GETDLGCODE => return Some(LRESULT((wm::DLGC_WANTALLKEYS | wm::DLGC_WANTARROWS | wm::DLGC_WANTCHARS | wm::DLGC_WANTTAB) as isize)),
            wm::WM_SETFOCUS => p.view.send(&Command::Focus(true)),
            wm::WM_KILLFOCUS => p.view.send(&Command::Focus(false)),
            wm::WM_SETCURSOR if (l.0 & 0xFFFF) as u32 == wm::HTCLIENT => unsafe {
                if let Ok(c) = wm::LoadCursorW(None, css_cursor(&p.cursor)) {
                    wm::SetCursor(Some(c));
                }
                return Some(LRESULT(1));
            },
            _ => return None,
        }
        Some(LRESULT(0))
    }
}
