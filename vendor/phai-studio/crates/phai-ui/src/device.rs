//! What the machine is, on Windows: [`now`] reads [`Device`] (the same set on Phai OS and the
//! web: `device_info.rs`), [`on_change`] says when it changes. Each value from the Win32 page
//! that gives it:
//!
//! - the time zone: GetDynamicTimeZoneInformation (its key name, Bias + DaylightBias in summer);
//! - languages: GetUserPreferredUILanguages (MUI_LANGUAGE_NAME); the calendar and digits:
//!   GetLocaleInfoEx (LOCALE_ICALENDARTYPE: 7 is CAL_THAI; LOCALE_IDIGITSUBSTITUTION 2 with
//!   LOCALE_SNATIVEDIGITS ๐...๙ is Thai digits);
//! - the network: GetNetworkConnectivityHint (InternetAccess or ConstrainedInternetAccess is
//!   online; Windows 10 2004 and later, else unknown) and GetAdaptersAddresses (the kind of the
//!   first adapter up with a gateway: IF_TYPE_IEEE80211 Wi-Fi, IF_TYPE_ETHERNET_CSMACD wired,
//!   IF_TYPE_WWANPP/WWANPP2 a mobile network);
//! - the battery: GetSystemPowerStatus (BatteryFlag 128: none; 255: unknown);
//! - the screen: GetSystemMetrics SM_CXSCREEN, SM_CYSCREEN over GetDpiForSystem / 96;
//!   SM_MAXIMUMTOUCHES for touch;
//! - dark: the Personalize key's AppsUseLightTheme (`theme::windows_dark`); reduce motion:
//!   SystemParametersInfo SPI_GETCLIENTAREAANIMATION off;
//! - memory: GlobalMemoryStatusEx; storage: GetDiskFreeSpaceExW on the program's folder;
//! - being looked at: a window of this thread shown and not minimized (EnumThreadWindows,
//!   IsWindowVisible, IsIconic).

#[path = "device_info.rs"]
mod info;
pub use info::*;

use std::cell::RefCell;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Globalization as glob;
use windows::Win32::NetworkManagement::IpHelper as ip;
use windows::Win32::UI::WindowsAndMessaging as wm;

/// A Windows program is installed already: nothing to offer (the same call as a web app's).
pub fn can_install() -> bool {
    false
}

/// Nothing to do on Windows (a web app's offer to be installed, phai-web's `install`).
pub fn install() {}

/// The machine now.
pub fn now() -> Device {
    let mut d = Device { time_ms: Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|t| t.as_millis() as i64).unwrap_or(0)), installed: Some(true), installable: Some(false), ..Default::default() };
    zone(&mut d);
    locale(&mut d);
    network(&mut d);
    battery(&mut d);
    screen(&mut d);
    d.dark = Some(crate::theme::windows_dark());
    d.reduce_motion = client_area_animation().map(|on| !on);
    d.cores = std::thread::available_parallelism().ok().map(|n| n.get() as u32);
    memory_and_storage(&mut d);
    d.visible = Some(shown());
    d
}

fn zone(d: &mut Device) {
    use windows::Win32::System::Time::{GetDynamicTimeZoneInformation, DYNAMIC_TIME_ZONE_INFORMATION};
    const TIME_ZONE_ID_INVALID: u32 = 0xFFFF_FFFF;
    const TIME_ZONE_ID_DAYLIGHT: u32 = 2;
    let mut z = DYNAMIC_TIME_ZONE_INFORMATION::default();
    let r = unsafe { GetDynamicTimeZoneInformation(&mut z) };
    if r == TIME_ZONE_ID_INVALID {
        return;
    }
    let key = String::from_utf16_lossy(&z.TimeZoneKeyName).trim_end_matches('\0').to_string();
    d.zone = (!key.is_empty()).then_some(key);
    let bias = z.Bias + if r == TIME_ZONE_ID_DAYLIGHT { z.DaylightBias } else { z.StandardBias };
    d.utc_offset_min = Some(-bias);
}

/// A locale's value of `lctype`, the person's own locale.
fn locale_info(lctype: u32) -> Option<String> {
    let mut buf = [0u16; 64];
    let n = unsafe { glob::GetLocaleInfoEx(PCWSTR::null(), lctype, Some(&mut buf)) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

fn locale(d: &mut Device) {
    let (mut count, mut len) = (0u32, 0u32);
    unsafe {
        if glob::GetUserPreferredUILanguages(glob::MUI_LANGUAGE_NAME, &mut count, None, &mut len).is_ok() && len > 0 && len < 4096 {
            let mut buf = vec![0u16; len as usize];
            if glob::GetUserPreferredUILanguages(glob::MUI_LANGUAGE_NAME, &mut count, Some(PWSTR(buf.as_mut_ptr())), &mut len).is_ok() {
                d.languages = String::from_utf16_lossy(&buf).split('\0').filter(|s| !s.is_empty()).take(16).map(str::to_string).collect();
            }
        }
    }
    // LOCALE_ICALENDARTYPE: 1 Gregorian, 7 Thai Buddhist (CAL_GREGORIAN, CAL_THAI).
    d.calendar = locale_info(glob::LOCALE_ICALENDARTYPE).map(|v| match v.trim() {
        "1" | "2" | "9" | "10" | "11" | "12" => "gregory".to_string(),
        "7" => "buddhist".to_string(),
        other => format!("windows-{other}"),
    });
    // LOCALE_IDIGITSUBSTITUTION: 2 the locale's own digits always.
    d.digits = match locale_info(glob::LOCALE_IDIGITSUBSTITUTION).as_deref().map(str::trim) {
        Some("2") => locale_info(glob::LOCALE_SNATIVEDIGITS).map(|n| if n.starts_with('๐') { "thai".to_string() } else { "native".to_string() }),
        Some(_) => Some("latn".to_string()),
        None => None,
    };
}

fn network(d: &mut Device) {
    use windows::Win32::Networking::WinSock::{NL_NETWORK_CONNECTIVITY_HINT, NetworkConnectivityLevelHintConstrainedInternetAccess, NetworkConnectivityLevelHintInternetAccess, NetworkConnectivityLevelHintNone, NetworkConnectivityLevelHintLocalAccess, NetworkConnectivityLevelHintHidden};
    let mut hint = NL_NETWORK_CONNECTIVITY_HINT::default();
    // Not on Windows before 10 2004: iphlpapi has no such function, and windows-rs's link says so
    // with an error rather than a crash.
    if unsafe { ip::GetNetworkConnectivityHint(&mut hint) }.is_ok() {
        let l = hint.ConnectivityLevel;
        d.online = if l == NetworkConnectivityLevelHintInternetAccess || l == NetworkConnectivityLevelHintConstrainedInternetAccess {
            Some(true)
        } else if l == NetworkConnectivityLevelHintNone || l == NetworkConnectivityLevelHintLocalAccess || l == NetworkConnectivityLevelHintHidden {
            Some(false)
        } else {
            None
        };
    }
    d.net = adapter_kind();
}

/// The kind of the first adapter that is up and has a gateway (a way out).
fn adapter_kind() -> Option<Net> {
    const IF_TYPE_ETHERNET_CSMACD: u32 = 6;
    const IF_TYPE_IEEE80211: u32 = 71;
    const IF_TYPE_WWANPP: u32 = 243;
    const IF_TYPE_WWANPP2: u32 = 244;
    const AF_UNSPEC: u32 = 0;
    let flags = ip::GAA_FLAG_INCLUDE_GATEWAYS | ip::GAA_FLAG_SKIP_ANYCAST | ip::GAA_FLAG_SKIP_MULTICAST | ip::GAA_FLAG_SKIP_DNS_SERVER;
    // The size it asks for may grow between two calls (an adapter came): three tries.
    let mut size: u32 = 16 * 1024;
    for _ in 0..3 {
        // u64s, so the list is aligned as its pointers want.
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        let first = buf.as_mut_ptr() as *mut ip::IP_ADAPTER_ADDRESSES_LH;
        let r = unsafe { ip::GetAdaptersAddresses(AF_UNSPEC, flags, None, Some(first), &mut size) };
        const ERROR_BUFFER_OVERFLOW: u32 = 111;
        if r == ERROR_BUFFER_OVERFLOW {
            if size > 4 * 1024 * 1024 {
                return None;
            }
            continue;
        }
        if r != 0 {
            return None;
        }
        let mut at = first as *const ip::IP_ADAPTER_ADDRESSES_LH;
        let mut seen = 0;
        while !at.is_null() && seen < 1024 {
            let a = unsafe { &*at };
            let up = a.OperStatus == windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
            if up && !a.FirstGatewayAddress.is_null() {
                return Some(match a.IfType {
                    IF_TYPE_IEEE80211 => Net::Wifi,
                    IF_TYPE_ETHERNET_CSMACD => Net::Wired,
                    IF_TYPE_WWANPP | IF_TYPE_WWANPP2 => Net::Cellular,
                    _ => Net::Other,
                });
            }
            at = a.Next;
            seen += 1;
        }
        return None;
    }
    None
}

fn battery(d: &mut Device) {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
        return;
    }
    match s.BatteryFlag {
        128 => d.has_battery = Some(false),
        255 => {}
        _ => {
            d.has_battery = Some(true);
            d.battery = (s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent);
            // BatteryFlag 8: charging; ACLineStatus 1: on the mains (full, not charging).
            d.charging = Some(s.BatteryFlag & 8 != 0);
        }
    }
}

fn screen(d: &mut Device) {
    unsafe {
        let (w, h) = (wm::GetSystemMetrics(wm::SM_CXSCREEN), wm::GetSystemMetrics(wm::SM_CYSCREEN));
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96);
        let ratio = dpi as f32 / 96.0;
        if w > 0 && h > 0 {
            d.screen = Some(((w as f32 / ratio).round() as i32, (h as f32 / ratio).round() as i32));
            d.pixel_ratio = Some(ratio);
        }
        d.touch = Some(wm::GetSystemMetrics(wm::SM_MAXIMUMTOUCHES) > 0);
    }
}

fn client_area_animation() -> Option<bool> {
    let mut on = windows::core::BOOL(1);
    unsafe { wm::SystemParametersInfoW(wm::SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as *mut _), Default::default()) }.ok()?;
    Some(on.as_bool())
}

fn memory_and_storage(d: &mut Device) {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut m = MEMORYSTATUSEX { dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() && m.ullTotalPhys > 0 {
        d.memory_gb = Some(m.ullTotalPhys as f32 / (1024.0 * 1024.0 * 1024.0));
    }
    let folder = crate::app::app_folder();
    let path = crate::win::wide(&folder.to_string_lossy());
    let (mut free, mut total) = (0u64, 0u64);
    if unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(PCWSTR(path.as_ptr()), Some(&mut free), Some(&mut total), None) }.is_ok() && total > 0 {
        d.storage_free_mb = Some(free / (1024 * 1024));
        d.storage_used_mb = Some(total.saturating_sub(free) / (1024 * 1024));
    }
}

/// Whether a window of this thread is shown and not minimized.
fn shown() -> bool {
    extern "system" fn each(h: HWND, l: LPARAM) -> windows::core::BOOL {
        unsafe {
            if wm::IsWindowVisible(h).as_bool() && !wm::IsIconic(h).as_bool() && wm::GetWindow(h, wm::GW_OWNER).map(|o| o.is_invalid()).unwrap_or(true) {
                *(l.0 as *mut bool) = true;
                return false.into();
            }
        }
        true.into()
    }
    let mut any = false;
    unsafe {
        let _ = wm::EnumThreadWindows(windows::Win32::System::Threading::GetCurrentThreadId(), Some(each), LPARAM(&mut any as *mut bool as isize));
    }
    any
}

type Heard = Box<dyn FnMut(&Device, &[What])>;

thread_local! {
    static HEARD: RefCell<Vec<Heard>> = RefCell::new(Vec::new());
    static LAST: RefCell<Option<Device>> = const { RefCell::new(None) };
    static TIMER: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// How often Windows is read again for [`on_change`], milliseconds: Windows tells a window of
/// some changes (WM_SETTINGCHANGE, WM_POWERBROADCAST) but not of all, so it is looked at.
pub const EVERY_MS: u32 = 2000;

/// `f` called on this thread when the machine changes: the new reading and what changed. Read
/// again every [`EVERY_MS`] while the program's message loop runs; a change in the middle of a
/// call to `f` is told in the next.
pub fn on_change(f: impl FnMut(&Device, &[What]) + 'static) {
    HEARD.with(|h| h.borrow_mut().push(Box::new(f)));
    LAST.with(|l| {
        if l.borrow().is_none() {
            *l.borrow_mut() = Some(now());
        }
    });
    if TIMER.with(|t| t.get()) == 0 {
        let id = unsafe { wm::SetTimer(None, 0, EVERY_MS, Some(tick)) };
        TIMER.with(|t| t.set(id));
    }
}

/// Every `on_change` let go of; the reading stops.
pub fn stop_watching() {
    HEARD.with(|h| h.borrow_mut().clear());
    let id = TIMER.with(|t| t.replace(0));
    if id != 0 {
        unsafe {
            let _ = wm::KillTimer(None, id);
        }
    }
}

extern "system" fn tick(_: HWND, _: u32, _: usize, _: u32) {
    let new = now();
    let what = LAST.with(|l| l.borrow().as_ref().map(|old| changes(old, &new)).unwrap_or_default());
    LAST.with(|l| *l.borrow_mut() = Some(new.clone()));
    if what.is_empty() {
        return;
    }
    // Taken out while they run, so one of them may call on_change itself.
    let mut list = HEARD.with(|h| std::mem::take(&mut *h.borrow_mut()));
    for f in list.iter_mut() {
        f(&new, &what);
    }
    HEARD.with(|h| {
        let mut h = h.borrow_mut();
        list.append(&mut h);
        *h = list;
    });
}

#[cfg(test)]
mod windows_tests {
    use super::*;

    /// On this machine: what Windows always knows is known, and the rest is either known or
    /// unknown, never a made-up value.
    #[test]
    fn windows_tells_what_it_knows() {
        let d = now();
        assert!(d.time_ms.unwrap() > 1_700_000_000_000);
        assert!(d.utc_offset_min.is_some_and(|m| (-14 * 60..=14 * 60).contains(&m)));
        assert!(!d.languages.is_empty() && d.languages.iter().all(|l| l.contains('-') || l.len() == 2), "{:?}", d.languages);
        assert!(d.cores.unwrap() >= 1);
        assert!(d.memory_gb.unwrap() > 0.5);
        assert!(d.storage_free_mb.is_some() && d.storage_used_mb.is_some());
        let (w, h) = d.screen.unwrap();
        assert!(w >= 320 && h >= 200, "{w} x {h}");
        if d.has_battery == Some(true) {
            assert!(d.battery.is_none_or(|b| b <= 100));
        }
        assert_eq!(d.installed, Some(true));
        assert_eq!(rows(&d).len(), 19);
        println!("{d:#?}");
    }
}
