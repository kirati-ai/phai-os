//! The program's everyday calls, as short as C#'s: the clipboard (`Clipboard.SetText`), a web
//! page or file opened as Windows opens it (`Process.Start`), the program's folder
//! (`Application.StartupPath`), the end of the program (`Application.Exit`), the time now
//! (`DateTime.Now`). All in the prelude.

use std::path::PathBuf;

use windows::core::PCWSTR;
use windows::Win32::UI::WindowsAndMessaging as wm;

pub use crate::convert::DateTime;

/// The words on the clipboard (what Ctrl+C copied); empty when it holds none - as C#'s
/// `Clipboard.GetText()`.
///
/// ไทย: ข้อความในคลิปบอร์ด (สิ่งที่ Ctrl+C ไว้) ว่างเมื่อไม่มี - เหมือน Clipboard.GetText() ของ C#
/// Example: `ui.notes.set_text(&clipboard_text());`
pub fn clipboard_text() -> String {
    crate::grid::clipboard_words().unwrap_or_default()
}

/// Puts words on the clipboard, for Ctrl+V anywhere - as C#'s `Clipboard.SetText(text)`.
///
/// ไทย: ใส่ข้อความลงคลิปบอร์ด ให้ Ctrl+V ที่ไหนก็ได้ - เหมือน Clipboard.SetText() ของ C#
/// Example: `set_clipboard_text(&ui.result.text());`
pub fn set_clipboard_text(text: &str) {
    crate::grid::put_on_clipboard(text);
}

/// The files on the clipboard (copied or cut in File Explorer); empty when it holds none - as C#'s
/// `Clipboard.GetFileDropList()`. Whether they were cut: [`crate::sys::clipboard_files`].
///
/// ไทย: ไฟล์ในคลิปบอร์ด (คัดลอกหรือตัดจาก File Explorer) ว่างเมื่อไม่มี - เหมือน Clipboard.GetFileDropList() ของ C#
/// Example: `for f in clipboard_files() { ui.files.add(&f.display().to_string()); }`
pub fn clipboard_files() -> Vec<std::path::PathBuf> {
    crate::sys::clipboard_files().map(|c| c.files).unwrap_or_default()
}

/// Puts files on the clipboard for Ctrl+V in File Explorer (copied; `cut` in
/// [`crate::sys::set_clipboard_files`]) - as C#'s `Clipboard.SetFileDropList(files)`. False when
/// there were none or the clipboard was busy.
///
/// ไทย: ใส่ไฟล์ลงคลิปบอร์ด ให้ Ctrl+V ใน File Explorer ได้ - เหมือน Clipboard.SetFileDropList() ของ C#
/// Example: `set_clipboard_files(&[report_path]);`
pub fn set_clipboard_files(files: &[std::path::PathBuf]) -> bool {
    crate::sys::set_clipboard_files(files, false)
}

/// The picture on the clipboard (a screenshot, an image copied in a browser); None when it holds
/// none - as C#'s `Clipboard.GetImage()`. Its pixels: `w` x `h`, RGBA from the top.
///
/// ไทย: รูปในคลิปบอร์ด (ภาพหน้าจอ รูปที่คัดลอกจากเบราว์เซอร์) ไม่มีก็ None - เหมือน Clipboard.GetImage() ของ C#
/// Example: `if let Some(pic) = clipboard_image() { ui.status.set_text(&format!("{} x {}", pic.w, pic.h)); }`
pub fn clipboard_image() -> Option<crate::sys::Picture> {
    crate::sys::clipboard_picture()
}

/// Puts a picture on the clipboard, for Ctrl+V in any program that takes pictures - as C#'s
/// `Clipboard.SetImage(image)`. False when it is not a picture or the clipboard was busy.
///
/// ไทย: ใส่รูปลงคลิปบอร์ด ให้วางในโปรแกรมอื่นได้ - เหมือน Clipboard.SetImage() ของ C#
/// Example: `set_clipboard_image(&Picture { w: 2, h: 1, rgba: vec![255, 0, 0, 255, 0, 0, 255, 255] });`
pub fn set_clipboard_image(pic: &crate::sys::Picture) -> bool {
    crate::sys::set_clipboard_picture(pic)
}

/// Opens a web address, a file or a folder as a double-click in Windows would - the browser,
/// the PDF reader, Explorer - as C#'s `Process.Start(target)`.
///
/// ไทย: เปิดเว็บ ไฟล์ หรือโฟลเดอร์ เหมือนดับเบิลคลิกใน Windows - เบราว์เซอร์ โปรแกรมอ่าน PDF หรือ Explorer
/// Example: `open_with_windows("https://phai-studio.monrak.net");`
pub fn open_with_windows(target: &str) {
    let w: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(None, windows::core::w!("open"), PCWSTR(w.as_ptr()), PCWSTR::null(), PCWSTR::null(), wm::SW_SHOWNORMAL);
    }
}

/// The folder the program is in - for files that go with it; as C#'s `Application.StartupPath`.
///
/// ไทย: โฟลเดอร์ที่โปรแกรมอยู่ - ไว้หาไฟล์ที่มากับโปรแกรม เหมือน Application.StartupPath ของ C#
/// Example: `let db = app_folder().join("data.db");`
pub fn app_folder() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from)).unwrap_or_else(|| PathBuf::from("."))
}

/// Ends the program, once what it is doing now is done - as C#'s `Application.Exit()`.
///
/// ไทย: ปิดโปรแกรม เมื่องานที่ทำอยู่ตอนนี้เสร็จ - เหมือน Application.Exit() ของ C#
/// Example: `if ui.confirm("Quit?") { exit_app(); }`
pub fn exit_app() {
    unsafe {
        wm::PostQuitMessage(0);
    }
}

/// The date and time now, on this computer - as C#'s `DateTime.Now`. `.format(..)` writes it
/// as you like; `bbbb` is the Buddhist year.
///
/// ไทย: วันและเวลาตอนนี้ของเครื่องนี้ - .format(..) เขียนออกมาแบบที่ต้องการ bbbb คือปี พ.ศ.
/// Example: `ui.clock.set_text(&now().format("dd/MM/bbbb HH:mm"));`
pub fn now() -> DateTime {
    crate::sys::local_now()
}
