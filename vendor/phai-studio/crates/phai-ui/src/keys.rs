//! The keys written beside a form's menu items (`key = "F5"` in a `.phf`, "Run\tF5" on the menu)
//! made to work, as a Windows accelerator table would: pressed anywhere in the window, the item's
//! command is sent - before the box with the focus gets the key, so Ctrl+L in a SQL box is the
//! menu's Display Plan, as SQL Server Management Studio and Visual Studio have it.
//!
//! - Two-step keys: "Ctrl+K, Ctrl+C" - the first held back until the second comes.
//! - A greyed item's key goes on to the box, as if the menu had none.
//! - In a box where text is typed, the box keeps its own keys: plain keys (letters, Enter, Delete,
//!   the arrows), and Ctrl+A/C/V/X/Z/Y, Ctrl+Insert, Ctrl+Backspace/Delete, Ctrl and the arrows,
//!   Home and End. F-keys, and Ctrl with any other key, go to the menu.
//! - [`alias`]: another key for the same item (SSMS runs a query on F5, Ctrl+E and Alt+X).
//! - [`from_key`]: while a command a key chose is handled, the control the key was pressed in -
//!   for a program that does something else with it there (F5 refreshes, but in a SQL box runs it).
//!
//! [`crate::win::run_loop`] and [`crate::win::modal_loop`] call [`translate`] on every message.

use std::collections::HashMap;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Mutex;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse as km;
use windows::Win32::UI::WindowsAndMessaging as wm;

/// One key with the modifiers held: Ctrl+Shift+S is `Key { vk: 0x53, ctrl: true, shift: true, .. }`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub vk: u16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

/// Ctrl+Break comes as VK_CANCEL, not VK_PAUSE: the two taken as one key, Break.
const VK_CANCEL: u16 = 0x03;
const VK_PAUSE: u16 = 0x13;

/// The virtual key of a key's name as menus write it: `F5`, `L`, `Enter`, `Del`, `Up`, `-`, `,`.
fn vk_of(name: &str) -> Option<u16> {
    let n = name.trim();
    let lower = n.to_ascii_lowercase();
    if let Some(f) = lower.strip_prefix('f').and_then(|d| d.parse::<u16>().ok()) {
        return (1..=24).contains(&f).then_some(0x6F + f);
    }
    let one = |c: char| -> Option<u16> {
        match c {
            'A'..='Z' | '0'..='9' => Some(c as u16),
            'a'..='z' => Some(c.to_ascii_uppercase() as u16),
            ';' => Some(0xBA),
            '=' | '+' => Some(0xBB),
            ',' => Some(0xBC),
            '-' => Some(0xBD),
            '.' => Some(0xBE),
            '/' => Some(0xBF),
            '`' => Some(0xC0),
            '[' => Some(0xDB),
            '\\' => Some(0xDC),
            ']' => Some(0xDD),
            '\'' => Some(0xDE),
            _ => None,
        }
    };
    let mut chars = n.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return one(c);
    }
    Some(match lower.as_str() {
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "tab" => 0x09,
        "space" => 0x20,
        "backspace" | "back" => 0x08,
        "del" | "delete" => 0x2E,
        "ins" | "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pgup" | "pageup" => 0x21,
        "pgdn" | "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "break" | "pause" => VK_PAUSE,
        _ => return None,
    })
}

/// One key as a menu writes it: `Ctrl+Shift+S`, `Alt+X`, `F5`, `Ctrl+-`, `Ctrl++`.
pub fn parse_key(s: &str) -> Option<Key> {
    let s = s.trim();
    let mut k = Key { vk: 0, ctrl: false, shift: false, alt: false };
    let mut rest = s;
    loop {
        let lower = rest.to_ascii_lowercase();
        let cut = ["ctrl+", "shift+", "alt+"].into_iter().find(|p| lower.starts_with(p) && rest.len() > p.len());
        match cut {
            Some("ctrl+") => k.ctrl = true,
            Some("shift+") => k.shift = true,
            Some("alt+") => k.alt = true,
            _ => break,
        }
        rest = &rest[cut.map_or(0, str::len)..];
    }
    k.vk = vk_of(rest)?;
    Some(k)
}

/// A menu's key, one step or two: `F5`, `Ctrl+K, Ctrl+C`.
pub fn parse_keys(s: &str) -> Option<Vec<Key>> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // "Ctrl+," is one key, not a step and an empty one: split only on ", " between steps.
    let steps: Vec<&str> = s.split(", ").collect();
    let keys: Option<Vec<Key>> = steps.iter().map(|p| parse_key(p)).collect();
    keys.filter(|k| (1..=2).contains(&k.len()))
}

/// A menu item that has a key: its command, whether it can be chosen now, its key.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u32,
    pub enabled: bool,
    pub keys: Vec<Key>,
}

/// Every item with a key on menu `menu` and the menus within it.
pub fn items(menu: wm::HMENU) -> Vec<Item> {
    let mut out = Vec::new();
    collect(menu, &mut out);
    out
}

fn collect(menu: wm::HMENU, out: &mut Vec<Item>) {
    let n = unsafe { wm::GetMenuItemCount(Some(menu)) };
    for i in 0..n.max(0) {
        let sub = unsafe { wm::GetSubMenu(menu, i) };
        if !sub.is_invalid() {
            collect(sub, out);
            continue;
        }
        let mut buf = [0u16; 256];
        let len = unsafe { wm::GetMenuStringW(menu, i as u32, Some(&mut buf), wm::MF_BYPOSITION) };
        let text = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
        let Some((_, key)) = text.split_once('\t') else { continue };
        let Some(keys) = parse_keys(key) else { continue };
        let id = unsafe { wm::GetMenuItemID(menu, i) };
        let state = unsafe { wm::GetMenuState(menu, i as u32, wm::MF_BYPOSITION) };
        let enabled = state & (wm::MF_GRAYED.0 | wm::MF_DISABLED.0) == 0;
        out.push(Item { id, enabled, keys });
    }
}

/// What a key press does, given the menu's items and the first step of a two-step key if one is
/// waiting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Found {
    /// The item's command.
    Command(u32),
    /// The first step of a two-step key: wait for the second.
    First(Key),
    /// A second step no item has: swallowed, as Visual Studio does.
    Nothing,
    /// Not a menu's key: the box with the focus gets it.
    Pass,
}

/// The menu's answer to `key` - pressed after `first` when one waits. A one-step key comes before
/// a two-step key that starts with it; a greyed item is as if it had no key.
pub fn find(items: &[Item], first: Option<Key>, key: Key) -> Found {
    if let Some(first) = first {
        return match items.iter().find(|i| i.keys.len() == 2 && i.keys[0] == first && i.keys[1] == key) {
            Some(i) if i.enabled => Found::Command(i.id),
            _ => Found::Nothing,
        };
    }
    if let Some(i) = items.iter().find(|i| i.enabled && i.keys.len() == 1 && i.keys[0] == key) {
        return Found::Command(i.id);
    }
    if items.iter().any(|i| i.enabled && i.keys.len() == 2 && i.keys[0] == key) {
        return Found::First(key);
    }
    Found::Pass
}

/// Whether a box where text is typed keeps `key` for itself, though a menu item has it.
pub fn box_keeps(key: Key) -> bool {
    let fkey = (0x70..=0x87).contains(&key.vk) || key.vk == VK_PAUSE;
    if fkey || key.alt {
        return false;
    }
    if !key.ctrl {
        return true;
    }
    matches!(
        key.vk,
        0x41 | 0x43 | 0x56 | 0x58 | 0x59 | 0x5A // A C V X Y Z
            | 0x2D | 0x2E | 0x08 // Insert, Delete, Backspace
            | 0x21..=0x28 // PgUp PgDn End Home and the arrows
    )
}

/// The first step of a two-step key, and the window it was pressed in.
static PENDING: Mutex<Option<(isize, Key)>> = Mutex::new(None);

/// A window's other keys for its menu's items: (the other key, the item's own key).
type Aliases = Vec<(Vec<Key>, Vec<Key>)>;

/// Each window's other keys, by its handle.
static ALIASES: Mutex<Option<HashMap<isize, Aliases>>> = Mutex::new(None);

/// While a command a key chose is handled: the control the key was pressed in. One for the whole
/// program, so a test pressing keys from a thread of its own is answered as a person's key is.
static FROM_KEY: AtomicIsize = AtomicIsize::new(0);

/// The control the key was pressed in, while the command it chose is handled; `None` for a click
/// on the menu or a button - for a program that does something else with a key where it was
/// pressed (F5 refreshes, but in a SQL box runs it).
pub fn from_key() -> Option<HWND> {
    let h = FROM_KEY.load(Ordering::SeqCst);
    (h != 0).then_some(HWND(h as *mut _))
}

/// Whether `h` is `control` or a window inside it.
pub fn is_in(h: HWND, control: HWND) -> bool {
    h == control || unsafe { wm::IsChild(control, h) }.as_bool()
}

/// In window `form`, key `also` does what the menu item with key `key` does - `alias(h, "Ctrl+E",
/// "F5")`: Ctrl+E runs, as F5 does. False when either is not a key.
pub fn alias(form: HWND, also: &str, key: &str) -> bool {
    let (Some(also), Some(key)) = (parse_keys(also), parse_keys(key)) else { return false };
    let mut a = ALIASES.lock().unwrap_or_else(|e| e.into_inner());
    let a = a.get_or_insert_with(HashMap::new);
    a.retain(|h, _| unsafe { wm::IsWindow(Some(HWND(*h as *mut _))) }.as_bool());
    let list = a.entry(form.0 as isize).or_default();
    list.retain(|(k, _)| *k != also);
    list.push((also, key));
    true
}

/// The keys held now, with `vk`.
fn key_now(vk: u16) -> Key {
    let down = |k: i32| unsafe { km::GetKeyState(k) } < 0;
    Key { vk: if vk == VK_CANCEL { VK_PAUSE } else { vk }, ctrl: down(0x11), shift: down(0x10), alt: down(0x12) }
}

fn is_box(h: HWND) -> bool {
    if crate::win::kind_of(h) == Some(crate::win::Kind::Edit) {
        return true;
    }
    let mut class = [0u16; 32];
    let n = unsafe { wm::GetClassNameW(h, &mut class) } as usize;
    let class = String::from_utf16_lossy(&class[..n]).to_ascii_lowercase();
    class == "edit" || class.starts_with("richedit")
}

/// A key press in the message loop, before it is dispatched: true when a menu item's key took it
/// (the item's command sent to its window), and the message is not to go on.
pub fn translate(msg: &wm::MSG) -> bool {
    if msg.message != wm::WM_KEYDOWN && msg.message != wm::WM_SYSKEYDOWN {
        return false;
    }
    let vk = msg.wParam.0 as u16;
    // Ctrl, Shift and Alt alone: a key on the way, nothing yet.
    if matches!(vk, 0x10..=0x12 | 0xA0..=0xA5 | 0x5B | 0x5C) {
        return false;
    }
    let root = unsafe { wm::GetAncestor(msg.hwnd, wm::GA_ROOT) };
    if root.is_invalid() || !unsafe { km::IsWindowEnabled(root) }.as_bool() {
        return false;
    }
    let menu = unsafe { wm::GetMenu(root) };
    if menu.is_invalid() {
        return false;
    }
    let key = key_now(vk);
    let mut list = items(menu);
    // Another key for an item: the item again, with that key.
    if let Some(extra) = ALIASES.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|a| a.get(&(root.0 as isize))) {
        for (also, own) in extra {
            if let Some(it) = list.iter().find(|i| &i.keys == own).cloned() {
                list.push(Item { keys: also.clone(), ..it });
            }
        }
    }
    let first = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take().filter(|(h, _)| *h == root.0 as isize).map(|(_, k)| k);
    if first.is_none() && is_box(msg.hwnd) && box_keeps(key) {
        return false;
    }
    match find(&list, first, key) {
        Found::Command(id) => {
            send(root, msg.hwnd, id);
            true
        }
        Found::First(k) => {
            *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((root.0 as isize, k));
            true
        }
        Found::Nothing => true,
        Found::Pass => false,
    }
}

/// The command sent as Windows sends an accelerator's (1 in the high word), [`from_key`] saying
/// where the key was pressed while it is handled.
fn send(root: HWND, pressed_in: HWND, id: u32) {
    let was = FROM_KEY.swap(pressed_in.0 as isize, Ordering::SeqCst);
    unsafe {
        wm::SendMessageW(root, wm::WM_COMMAND, Some(WPARAM((1 << 16) | (id as usize & 0xFFFF))), Some(LPARAM(0)));
    }
    FROM_KEY.store(was, Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::LRESULT;

    fn k(s: &str) -> Key {
        parse_key(s).unwrap_or_else(|| panic!("{s}"))
    }

    #[test]
    fn keys_read_as_menus_write_them() {
        assert_eq!(k("F5"), Key { vk: 0x74, ctrl: false, shift: false, alt: false });
        assert_eq!(k("Ctrl+Shift+S"), Key { vk: 0x53, ctrl: true, shift: true, alt: false });
        assert_eq!(k("Alt+X"), Key { vk: 0x58, ctrl: false, shift: false, alt: true });
        assert_eq!(k("Ctrl+Alt+Enter").vk, 0x0D);
        assert_eq!(k("Ctrl+-").vk, 0xBD);
        assert_eq!(k("Ctrl++").vk, 0xBB);
        assert_eq!(k("Ctrl+=").vk, 0xBB);
        assert_eq!(k("Ctrl+,").vk, 0xBC);
        assert_eq!(k("Ctrl+\\").vk, 0xDC);
        assert_eq!(k("Alt+Break").vk, VK_PAUSE);
        assert_eq!(k("Ctrl+F4"), Key { vk: 0x73, ctrl: true, shift: false, alt: false });
        assert_eq!(k("Alt+Left").vk, 0x25);
        assert_eq!(k("Del").vk, 0x2E);
        assert_eq!(parse_keys("Ctrl+K, Ctrl+C"), Some(vec![k("Ctrl+K"), k("Ctrl+C")]));
        assert_eq!(parse_keys("Ctrl+,"), Some(vec![k("Ctrl+,")]));
        assert_eq!(parse_keys("Ctrl+\\, Ctrl+E"), Some(vec![k("Ctrl+\\"), k("Ctrl+E")]));
        assert_eq!(parse_key("Ctrl+"), None);
        assert_eq!(parse_key("F25"), None);
        assert_eq!(parse_keys(""), None);
        assert_eq!(parse_keys("Hyper+Q"), None);
    }

    #[test]
    fn a_key_found_on_the_menu() {
        let items = vec![
            Item { id: 1, enabled: true, keys: vec![k("F5")] },
            Item { id: 2, enabled: false, keys: vec![k("Ctrl+L")] },
            Item { id: 3, enabled: true, keys: vec![k("Ctrl+K"), k("Ctrl+C")] },
            Item { id: 4, enabled: true, keys: vec![k("Ctrl+K"), k("Ctrl+U")] },
        ];
        assert_eq!(find(&items, None, k("F5")), Found::Command(1));
        assert_eq!(find(&items, None, k("Shift+F5")), Found::Pass);
        // Greyed: the box gets it.
        assert_eq!(find(&items, None, k("Ctrl+L")), Found::Pass);
        assert_eq!(find(&items, None, k("Ctrl+K")), Found::First(k("Ctrl+K")));
        assert_eq!(find(&items, Some(k("Ctrl+K")), k("Ctrl+U")), Found::Command(4));
        assert_eq!(find(&items, Some(k("Ctrl+K")), k("Ctrl+Q")), Found::Nothing);
    }

    #[test]
    fn a_box_keeps_its_own_keys() {
        for own in ["A", "Enter", "Del", "Left", "Ctrl+C", "Ctrl+V", "Ctrl+Z", "Ctrl+Shift+Left", "Ctrl+Backspace", "Shift+End"] {
            assert!(box_keeps(k(own)), "{own}");
        }
        for menu in ["F5", "Ctrl+L", "Ctrl+E", "Alt+X", "Ctrl+Shift+U", "Alt+Break", "Ctrl+F4", "Shift+F5"] {
            assert!(!box_keeps(k(menu)), "{menu}");
        }
    }

    static GOT: std::sync::Mutex<Vec<(u32, isize)>> = std::sync::Mutex::new(Vec::new());

    extern "system" fn form_proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if msg == wm::WM_COMMAND {
            GOT.lock().unwrap().push(((w.0 & 0xFFFF) as u32, from_key().map_or(0, |h| h.0 as isize)));
            return LRESULT(0);
        }
        unsafe { wm::DefWindowProcW(h, msg, w, l) }
    }

    /// Keys held for this thread alone (SetKeyboardState): the real keyboard is not touched.
    fn hold(ctrl: bool, shift: bool, alt: bool) {
        let mut state = [0u8; 256];
        for (vk, on) in [(0x11, ctrl), (0x10, shift), (0x12, alt)] {
            if on {
                state[vk] = 0x80;
            }
        }
        unsafe {
            let _ = km::SetKeyboardState(&state);
        }
    }

    fn press(to: HWND, key: &str) -> bool {
        let key = k(key);
        hold(key.ctrl, key.shift, key.alt);
        let msg = wm::MSG { hwnd: to, message: if key.alt { wm::WM_SYSKEYDOWN } else { wm::WM_KEYDOWN }, wParam: WPARAM(key.vk as usize), ..Default::default() };
        let took = translate(&msg);
        hold(false, false, false);
        took
    }

    #[test]
    fn menu_keys_work_in_a_real_window() {
        let class = crate::win::register("PhaiKeysTest", Some(form_proc), None);
        let w = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        unsafe {
            let bar = wm::CreateMenu().unwrap();
            let m = wm::CreatePopupMenu().unwrap();
            for (id, text) in [(10, "Run\tF5"), (11, "Plan\tCtrl+L"), (12, "Comment\tCtrl+K, Ctrl+C"), (13, "Greyed\tCtrl+G"), (14, "Copy\tCtrl+C")] {
                let t = w(text);
                let _ = wm::AppendMenuW(m, wm::MF_STRING, id, PCWSTR(t.as_ptr()));
            }
            let _ = wm::EnableMenuItem(m, 13, wm::MF_BYCOMMAND | wm::MF_GRAYED);
            let t = w("&Query");
            let _ = wm::AppendMenuW(bar, wm::MF_POPUP, m.0 as usize, PCWSTR(t.as_ptr()));
            // Never shown: a test takes no focus and no keyboard from the person at the computer.
            let form = wm::CreateWindowExW(Default::default(), PCWSTR(class.as_ptr()), PCWSTR::null(), wm::WS_OVERLAPPEDWINDOW, 0, 0, 400, 300, None, Some(bar), None, None).unwrap();
            let edit_class = w("EDIT");
            let edit = wm::CreateWindowExW(Default::default(), PCWSTR(edit_class.as_ptr()), PCWSTR::null(), wm::WS_CHILD, 0, 0, 100, 20, Some(form), None, None, None).unwrap();
            GOT.lock().unwrap().clear();

            assert!(press(edit, "F5"));
            assert!(press(edit, "Ctrl+L"), "the menu's Ctrl+L comes before the box's");
            assert!(!press(edit, "Ctrl+C"), "a box keeps Ctrl+C");
            assert!(press(form, "Ctrl+C"), "outside a box, the menu's Copy");
            assert!(!press(edit, "Ctrl+G"), "greyed: the box gets it");
            assert!(!press(edit, "F6"), "no item has it");
            assert!(press(edit, "Ctrl+K"));
            assert!(press(edit, "Ctrl+C"), "the second step of Ctrl+K, Ctrl+C - not the box's copy");
            assert!(alias(form, "Ctrl+E", "F5"));
            assert!(press(edit, "Ctrl+E"));
            assert!(from_key().is_none(), "only while the command is handled");
            let (e, f) = (edit.0 as isize, form.0 as isize);
            assert_eq!(*GOT.lock().unwrap(), vec![(10, e), (11, e), (14, f), (12, e), (10, e)]);
            assert!(is_in(edit, form) && is_in(edit, edit) && !is_in(form, edit));
            let _ = wm::DestroyWindow(form);
        }
    }
}
