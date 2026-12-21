//! Themes written as CSS: Phai's sheet reader is the crate phai-theme (shared with phai-surface,
//! the forms for Phai OS), all of it given here as before; what only Windows has stays here.

pub use phai_theme::*;

/// Whether Windows is set to dark for apps (Settings > Personalisation > Colours).
pub fn windows_dark() -> bool {
    use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    let mut v: u32 = 1;
    let mut size = 4u32;
    let key = crate::win::wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let name = crate::win::wide("AppsUseLightTheme");
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, windows::core::PCWSTR(key.as_ptr()), windows::core::PCWSTR(name.as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut v as *mut u32 as *mut _), Some(&mut size)) };
    ok.is_ok() && v == 0
}
/// Whether Windows' high contrast is on (Settings > Accessibility > Contrast themes).
pub fn high_contrast() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SystemParametersInfoW, SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS};
    #[repr(C)]
    struct HighContrast {
        size: u32,
        flags: u32,
        scheme: *mut u16,
    }
    const HCF_HIGHCONTRASTON: u32 = 1;
    let mut hc = HighContrast { size: std::mem::size_of::<HighContrast>() as u32, flags: 0, scheme: std::ptr::null_mut() };
    let ok = unsafe { SystemParametersInfoW(SPI_GETHIGHCONTRAST, hc.size, Some(&mut hc as *mut _ as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) };
    ok.is_ok() && hc.flags & HCF_HIGHCONTRASTON != 0
}

/// The mode Windows asks for now: `contrast`, `dark`, or None for light.
pub fn windows_mode() -> Option<&'static str> {
    if high_contrast() {
        Some("contrast")
    } else if windows_dark() {
        Some("dark")
    } else {
        None
    }
}

/// Tells phai-theme what Windows asks for; true when it changed (the windows then repaint with
/// `win::retheme_all`). A theme whose `:root` says `color-scheme: light dark` follows it.
pub fn follow_windows() -> bool {
    phai_theme::set_computer_mode(windows_mode())
}

// The ways a program sets its theme, Windows' mode looked at first, so a theme that follows the
// computer opens in it (phai-theme's own, shadowed here).

/// A form's sheet, as a window is made (`phai_theme::set_from_form`), in Windows' mode when it
/// follows the computer.
pub fn set_from_form(theme: Theme) {
    follow_windows();
    phai_theme::set_from_form(theme);
}

/// Every window's theme (`phai_theme::set`), in Windows' mode when it follows the computer.
pub fn set(theme: Theme) {
    follow_windows();
    phai_theme::set(theme);
}

/// The program's own choice (`phai_theme::set_program`), in Windows' mode when it follows.
pub fn set_program(theme: Theme) {
    follow_windows();
    phai_theme::set_program(theme);
}
