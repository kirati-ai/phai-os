//! Login (หน้าเข้าสู่ระบบ, ล็อกจอ): the page a person logs in on, and the one that comes back when
//! the screen is locked. Phai Studio made this file once; it is yours. The form itself is in
//! login_ui.rs, which Phai Studio writes from login.phf.
//!
//! It was drawn in shell.rs's code first (`draw_login`, `login_card`, `login_people`, `lang_mark`);
//! it is now the form, in desktop.css's look (`panel.card.glass`, `label.danger`), laid out and drawn
//! by phai-surface (the owner, 2026-12-08: "ทุกอย่าง ต้องออกจาก phai studio ทั้งหมด"): the password
//! box with its eye and the language typed inside it (`Live::typing`), the people in a list's People
//! view. What it shows comes from [`shell::Login`] (who, what was typed, what went wrong), which
//! main.rs keeps and changes; this file turns it into the form's state and says what a press hit.

use crate::canvas::Rect;
use crate::login_ui::{LoginEvents, FORM};
use crate::shell::{self, Step, When, DAYS, MONTHS};
use phai_surface::edit::Edit;
use phai_surface::list::{self, List, Row, View};
use phai_surface::{Live, Painter};

/// The form's events (none: main.rs handles a press by [`hit`] and the keys itself).
#[derive(Default)]
pub struct Login {}

impl LoginEvents for Login {}

/// What a press on the page hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// The password's eye: shown or hidden.
    Eye,
    /// A person under the card, by their place among [`shell::Login::people`].
    Person(usize),
    /// The field being typed in.
    Field,
    /// Outside the card and the people under it: the card goes down, the curtain back (the
    /// owner, 2026-12-10: "คลิกนอก box login box จะหายไป").
    Away,
    /// The power key at the corner: its menu opened or closed.
    Power,
    /// The power menu's พักเครื่อง.
    Sleep,
    /// The power menu's เริ่มใหม่ (asked first, power_ask.rs).
    Restart,
    /// The power menu's ปิดเครื่อง (asked first).
    Shutdown,
    /// Off the open power menu: it closes, and is only that.
    MenuOff,
    /// The Wi-Fi key: its card opened (login_wifi.rs).
    Wifi,
}

/// The power key's menu for the page `l` on a `w` x `h` screen (login.phf's menu `power`): above the
/// key, its right edge on the screen; พักเครื่อง left out where the machine cannot sleep.
pub fn power_menu(w: i32, h: i32, l: &shell::Login, can_sleep: bool) -> Option<phai_surface::menu::Menu> {
    let mut live = live(l, &ANY_TIME, true);
    fit(w, h, &mut live);
    if live.hidden.contains("power") {
        return None;
    }
    let key = place_in(w, h, &live, "power")?;
    let table = live.words.clone();
    let items: Vec<_> = crate::login_ui::menu_power_in(table).into_iter().filter(|i| can_sleep || i.id != "sleep").collect();
    let mut m = phai_surface::menu::Menu::from_bar(items, "", key);
    // above the key (the corner has no room under it), its right edge at the key's
    m.above = Some(key.y);
    m.right = key.right();
    Some(m)
}

/// The form fills the `w` x `h` screen; everything in it stays in the middle.
pub fn area(w: i32, h: i32) -> Rect {
    Rect::new(0, 0, w.max(0), h.max(0))
}

/// What the curtain shows.
const CURTAIN: [&str; 6] = ["logo_large", "time", "date", "os_kernel", "os_th", "os_ver"];

/// The date as written formally, in the language chosen: วันพฤหัสบดีที่ 10 ธันวาคม พ.ศ. 2569, or Thursday 10 December 2026.
fn date_line(when: &When, english: bool) -> String {
    if english {
        const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
        const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
        return format!("{} {} {} {}", DAYS[when.weekday % 7], when.day, MONTHS[when.month % 12], when.year);
    }
    thai_digits(&format!("วัน{}ที่ {} {} พ.ศ. {}", DAYS[when.weekday % 7], when.day, MONTHS[when.month % 12], when.year_be()))
}

/// The time by the page's language: ๐๗:๐๕:๓๕ on the Thai one (the owner, 2026-12-28: "ถ้าภาษาไทย เอาเป็นเลขไทย").
fn time_line(when: &When, english: bool) -> String {
    let t = format!("{:02}:{:02}:{:02}", when.hour, when.minute, when.second);
    if english { t } else { thai_digits(&t) }
}

fn thai_digits(s: &str) -> String {
    s.chars().map(|c| c.to_digit(10).and_then(|d| char::from_u32('๐' as u32 + d)).unwrap_or(c)).collect()
}

/// The edition and its version, in both languages so (the owner, 2026-12-28: "Phai Server xxxxxx แบบนี้"): Phai Server 1.0.0.
fn version_line(server: bool) -> String {
    format!("Phai {} {}", if server { "Server" } else { "Desktop" }, shell::version())
}

/// The name of the kernel the machine runs on, "" when it is not known; it does not change while we run.
fn kernel() -> &'static str {
    static NAME: std::sync::OnceLock<&str> = std::sync::OnceLock::new();
    NAME.get_or_init(|| kernel_name(&std::fs::read_to_string("/proc/version").unwrap_or_default()))
}

/// The kernel's name from `/proc/version`'s words. Phai Kernel says "Linux version" too, for the programs that look for it, so
/// its own name is asked first. Alpine is a distribution's name, not a kernel's: its kernel is Linux.
fn kernel_name(version: &str) -> &'static str {
    if version.contains("Phai Kernel ") {
        "Phai Kernel"
    } else if version.starts_with("Linux version ") {
        "Linux Kernel"
    } else {
        ""
    }
}

/// A moment for what does not show the time (where a press lands).
const ANY_TIME: When = When { hour: 0, minute: 0, second: 0, weekday: 0, day: 1, month: 0, year: 2026 };

/// The box that takes what is typed now: the office login name or the phone's code (shown as typed), or the password.
fn field_id(l: &shell::Login) -> &'static str {
    if matches!(l.step, Step::Name | Step::Code) {
        "name"
    } else {
        "password"
    }
}

/// Where the second key's pages stand on the login page ([`shell::Login::phone`]): a window's inside, in the middle.
pub fn phone_place(w: i32, h: i32) -> Rect {
    Rect::new((w - shell::SETUP_W) / 2, ((h - shell::SETUP_H + shell::title_h()) / 2).max(shell::title_h()), shell::SETUP_W, shell::SETUP_H)
}

/// The form's state for the page `l` at `when`, the keyboard typing Thai (`thai`) or English.
pub fn live(l: &shell::Login, when: &When, thai: bool) -> Live {
    let mut live = Live { css: crate::login_ui::sheet(), ..Live::default() };
    crate::login_ui::set_language(&mut live, &phai_surface::words::language());
    // the time large above, as a phone's lock screen; the date in Thai under it
    // (the owner, 2026-12-10: "เวลา HH:MM:SS และด้านล่าง ภาษาไทย วันที่ เดือน พศ. และ ระบบปฏิบัติการไผ่",
    // "มีภาษาอังกฤษ Phai Operating System ver xxxx")
    let english = phai_surface::words::language() == "en";
    live.text.insert("time".into(), time_line(when, english));
    live.text.insert("date".into(), date_line(when, english));
    // the system's name, its edition and version under it, in the one language chosen (the owner, 2026-12-28)
    live.text.insert("os_th".into(), if english { "Phai Operating System" } else { "ระบบปฏิบัติการไผ่" }.into());
    live.text.insert("os_ver".into(), version_line(shell::server()));
    live.text.insert("who".into(), l.who.clone());
    live.menu = l.power_menu.clone();
    live.text.insert("asks".into(), l.asks());
    // the field: a name is no secret (shown, no eye); a password is dots until its eye is pressed
    let field = field_id(l);
    live.hidden.insert(if field == "name" { "password" } else { "name" }.into());
    live.edits.insert(field.into(), Edit::new(match l.step {
        Step::Name => l.typed.as_str(),
        Step::Code => l.code.as_str(),
        _ => l.password.as_str(),
    }));
    live.focus = Some(field.into());
    if l.show {
        live.shown.insert("password".into());
    }
    live.typing = Some(if thai { "lang-th" } else { "lang-en" }.into());
    // while the Server is asked, no caret: Enter waits
    if l.busy {
        live.phase = 0.4;
    }
    // the line under the field: the keys, the Server being asked, or what went wrong
    let line = match (l.note.is_empty(), l.busy) {
        (true, _) if l.choosing() => "hint_people",
        (true, _) => "hint",
        (false, true) => "busy",
        (false, false) => "wrong",
    };
    for id in ["hint", "hint_people", "busy", "wrong"] {
        if id != line {
            live.hidden.insert(id.into());
        }
    }
    if !l.note.is_empty() {
        live.text.insert(line.into(), l.note.clone());
    } else if l.step == Step::Code {
        live.text.insert(line.into(), if english { "Press Enter to confirm · Esc to start again" } else { "กด Enter เพื่อยืนยัน · Esc เริ่มใหม่" }.into());
    } else if l.changing {
        live.text.insert("hint".into(), "กด Enter เพื่อไปต่อ · Esc ยกเลิก · ~ สลับไทย/อังกฤษ".into());
    }
    // everyone who can log in, under the card (not on the lock screen: the one who locked it
    // comes back)
    if l.choosing() {
        let mut people = List::new(l.people.iter().map(|(name, shown)| Row::new(name, shown).icon("user")).collect());
        people.view = View::People;
        people.chosen = Some(l.chosen.min(l.people.len().saturating_sub(1)));
        live.lists.insert("people".into(), people);
    } else {
        live.hidden.insert("people".into());
    }
    if !l.wifi_here {
        live.hidden.insert("wifi".into());
    }
    // the curtain: only the time, the date and the system's name over the grove, no caret,
    // nothing to type in; the card up: the system's name gives it its room
    // the power key at the corner, on both editions (the Server's was hidden until 2026-12-19: "หน้า login
    // screen server มันไม่มีปุ่มปิดเครื่อง"): whoever stands there has the machine's own button, and this one asks
    // first, saying that every service stops
    if l.curtain {
        for c in FORM.controls.iter().filter(|c| !CURTAIN.contains(&c.id.as_ref())) {
            live.hidden.insert(c.id.to_string());
        }
        live.focus = None;
        // the kernel the machine really runs on (the owner, 2026-12-28: Phai Kernel or Linux Kernel)
        match l.kernel.unwrap_or_else(kernel) {
            "" => {
                live.hidden.insert("os_kernel".into());
            }
            name => {
                live.text.insert("os_kernel".into(), name.into());
            }
        }
    } else {
        live.hidden.insert("os_th".into());
        live.hidden.insert("os_kernel".into());
        live.hidden.insert("os_ver".into());
        live.hidden.insert("logo_large".into());
    }
    live
}

/// Control `id`'s place on a `w` x `h` screen in the state `live`.
fn place_in(w: i32, h: i32, live: &Live, id: &str) -> Option<phai_surface::Rect> {
    let i = FORM.controls.iter().position(|c| c.id == id)?;
    Some(FORM.layout_live(shell::to_surface(area_live(w, h, live)), live)[i])
}

/// On a screen too short for all that is shown (the time, the date, the card, the people under it):
/// the time, then the date, left out rather than anything drawn cut off.
fn fit(w: i32, h: i32, live: &mut Live) {
    // the logo over the card only where the screen has room for it: it never moves the card
    if place_in(w, h, live, "logo").is_some_and(|r| r.y < EDGE) {
        live.hidden.insert("logo".into());
    }
    for id in ["time", "date"] {
        let places = FORM.layout_live(shell::to_surface(area_live(w, h, live)), live);
        let shown = FORM.controls.iter().zip(&places).filter(|(c, _)| !live.hidden.contains::<str>(&c.id));
        let (top, bottom) = shown.fold((i32::MAX, i32::MIN), |(t, b), (_, r)| (t.min(r.y), b.max(r.y + r.h)));
        if top >= 0 && bottom <= h {
            return;
        }
        live.hidden.insert(id.into());
    }
}

/// Kept this far from the screen's top and bottom on a screen shorter than the form.
const EDGE: i32 = 16;

/// Where the form stands on a `w` x `h` screen for `live`: in the middle; on a screen shorter than
/// the form (a netbook's 600, a VM's 400: the time was cut off at the top), when anything shown
/// would be cut off, moved as little as puts it all `EDGE` inside the top and the bottom.
fn area_live(w: i32, h: i32, live: &Live) -> Rect {
    let base = area(w, h);
    let places = FORM.layout_live(shell::to_surface(base), live);
    let shown = FORM.controls.iter().zip(&places).filter(|(c, _)| !live.hidden.contains::<str>(&c.id) && c.id != "logo").map(|(_, r)| (r.y, r.y + r.h));
    let (top, bottom) = shown.fold((i32::MAX, i32::MIN), |(t, b), (y0, y1)| (t.min(y0), b.max(y1)));
    // under the curtain: what it shows, as a group, in the middle of the screen
    if live.hidden.contains("card") && bottom - top + 2 * EDGE <= h {
        return Rect::new(base.x, base.y + (h - bottom - top) / 2, base.w, base.h);
    }
    // nothing cut off: in the middle, as designed
    if top == i32::MAX || (top >= 0 && bottom <= h) {
        return base;
    }
    // as little as it can: none when it fits already; down from the top, up from the bottom; the
    // top kept when it cannot fit at all (fit then leaves the time and the date out)
    let (lo, hi) = (EDGE - top, h - EDGE - bottom);
    let dy = if lo <= hi { 0.clamp(lo, hi) } else { lo };
    Rect::new(base.x, base.y + dy, base.w, base.h)
}

/// The state `live` with the one chosen kept in view, when more people than fit in the line.
fn chosen_in_view(w: i32, h: i32, live: &mut Live) {
    if let Some(r) = place_in(w, h, live, "people") {
        if let Some(people) = live.lists.get_mut("people") {
            list::keep_chosen_in_view(r, people);
        }
    }
}

/// The page `l` drawn on a `w` x `h` screen (over the wallpaper, which shell::draw puts first).
pub fn draw(p: &mut dyn Painter, w: i32, h: i32, l: &shell::Login, when: &When, thai: bool) {
    let mut live = live(l, when, thai);
    fit(w, h, &mut live);
    chosen_in_view(w, h, &mut live);
    let at = shell::to_surface(area_live(w, h, &live));
    phai_surface::draw(p, &FORM, at, &live, None);
    // the Wi-Fi card, over the page
    if let Some(c) = &l.wifi {
        c.draw(p, w, h, thai);
    }
    // the power key's menu, over the page
    if live.menu.is_some() {
        phai_surface::draw_over(p, &FORM, at, &live, None);
    }
}

/// What a press at (x, y) on the page `l` hit, if anything (nothing under the page may be clicked).
pub fn hit(w: i32, h: i32, l: &shell::Login, x: i32, y: i32) -> Option<Press> {
    let mut live = live(l, &ANY_TIME, true);
    fit(w, h, &mut live);
    // the power menu open: it alone takes a press (its key closes it again)
    if let Some(m) = &l.power_menu {
        use phai_surface::menu::MenuHit;
        match m.hit(shell::to_surface(area_live(w, h, &live)), x, y) {
            MenuHit::Item(id) => {
                return match id.as_str() {
                    "sleep" => Some(Press::Sleep),
                    "restart" => Some(Press::Restart),
                    "shutdown" => Some(Press::Shutdown),
                    _ => None,
                }
            }
            MenuHit::Part(_) | MenuHit::Inside => return None,
            MenuHit::Outside => {
                let on_key = place_in(w, h, &live, "power").is_some_and(|r| r.contains(x, y));
                return Some(if on_key { Press::Power } else { Press::MenuOff });
            }
        }
    }
    if field_id(l) == "password" && place_in(w, h, &live, "password").is_some_and(|r| phai_surface::eye_rect(r).contains(x, y)) {
        return Some(Press::Eye);
    }
    if l.choosing() {
        chosen_in_view(w, h, &mut live);
        if let (Some(r), Some(people)) = (place_in(w, h, &live, "people"), live.lists.get("people")) {
            if let Some(i) = list::hit(r, people, x, y) {
                return Some(Press::Person(i));
            }
        }
    }
    if field(w, h, l).contains(x, y) {
        return Some(Press::Field);
    }
    let on = |id: &str| !live.hidden.contains(id) && place_in(w, h, &live, id).is_some_and(|r| r.contains(x, y));
    if on("power") {
        return Some(Press::Power);
    }
    if on("wifi") {
        return Some(Press::Wifi);
    }
    // the card, and the people under it while they are shown, are the page's; the rest is away
    if on("card") || (l.choosing() && on("people")) {
        return None;
    }
    Some(Press::Away)
}

/// The pointer at (x, y) over the open power menu: its row lit. True when that changed.
pub fn menu_point(w: i32, h: i32, l: &mut shell::Login, x: i32, y: i32) -> bool {
    let Some(mut m) = l.power_menu.take() else { return false };
    let mut live = live(l, &ANY_TIME, true);
    fit(w, h, &mut live);
    let changed = m.point(shell::to_surface(area_live(w, h, &live)), x, y);
    l.power_menu = Some(m);
    changed
}

/// The field being typed in, on a `w` x `h` screen (the pointer is a text cursor over it).
pub fn field(w: i32, h: i32, l: &shell::Login) -> Rect {
    place(w, h, l, field_id(l)).unwrap_or(Rect::new(0, 0, 0, 0))
}

/// The large glass of the page, which shows the moving grove through it frame by frame: the card, and the networks' when they are shown.
pub fn glass(w: i32, h: i32, l: &shell::Login) -> Vec<Rect> {
    let mut all = Vec::with_capacity(2);
    all.extend(place(w, h, l, "card"));
    if l.wifi.is_some() {
        all.push(crate::login_wifi::area(w, h));
    }
    all
}

/// A control's place on a `w` x `h` screen for the page `l` (the preview, the tests).
pub fn place(w: i32, h: i32, l: &shell::Login, id: &str) -> Option<Rect> {
    let mut live = live(l, &ANY_TIME, true);
    fit(w, h, &mut live);
    let r = place_in(w, h, &live, id)?;
    Some(Rect::new(r.x, r.y, r.w, r.h))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{Login as Page, OTHER_SHOWN};

    fn three() -> Page {
        Page::of(vec![("rung".into(), "รุ่ง กิตติคุณ".into()), ("noi".into(), "น้อย".into()), ("somchai".into(), "Somchai Jaidee".into())], "noi")
    }

    /// A screen shorter than the form (a VM's 720x400, a netbook's 1024x600): under the curtain the
    /// time and the system's name all on the screen; the card up, the card whole on it; a tall screen
    /// as it was.
    #[test]
    fn a_short_screen_cuts_nothing_off() {
        let mut l = three();
        let (tall_time, tall_card) = (place(1280, 800, &l, "time").unwrap(), place(1280, 800, &l, "card").unwrap());
        for (w, h) in [(720, 400), (1024, 600), (800, 480)] {
            l.curtain = true;
            let (time, os) = (place(w, h, &l, "time").unwrap(), place(w, h, &l, "os_ver").unwrap());
            assert!(time.y >= 0 && os.bottom() <= h, "{w}x{h}: {time:?} {os:?}");
            l.curtain = false;
            let card = place(w, h, &l, "card").unwrap();
            assert!(card.y >= 0 && card.bottom() <= h, "{w}x{h}: {card:?}");
            // the time whole, or not drawn at all
            let mut up = live(&l, &ANY_TIME, true);
            fit(w, h, &mut up);
            assert!(up.hidden.contains("time") || place(w, h, &l, "time").unwrap().y >= 0, "{w}x{h}");
            assert!(up.hidden.contains("logo") || place(w, h, &l, "logo").unwrap().y >= 0, "{w}x{h}: no half logo");
            // the people under the card whole too
            let people = place(w, h, &l, "people").unwrap();
            assert!(people.y >= 0 && people.bottom() <= h, "{w}x{h}: {people:?}");
            // a press on the card finds it where it is drawn
            assert_ne!(hit(w, h, &l, card.x + card.w / 2, card.y + 4), Some(Press::Away), "{w}x{h}");
        }
        l.curtain = false;
        assert_eq!((place(1280, 800, &l, "time").unwrap(), place(1280, 800, &l, "card").unwrap()), (tall_time, tall_card));
    }

    /// A press outside the card (and the people under it) is away; on the card it is not.
    #[test]
    fn a_press_outside_the_card_is_away() {
        for l in [three(), Page::of(vec![("rung".into(), "รุ่ง".into())], "rung")] {
            let (w, h) = (1280, 800);
            let card = place(w, h, &l, "card").unwrap();
            assert_ne!(hit(w, h, &l, card.x + card.w / 2, card.y + 4), Some(Press::Away));
            for (x, y) in [(5, 5), (w - 5, h - 5), (card.x - 20, card.y + card.h / 2), (card.x + card.w + 20, card.y)] {
                assert_eq!(hit(w, h, &l, x, y), Some(Press::Away), "({x}, {y})");
            }
            if l.choosing() {
                let people = place(w, h, &l, "people").unwrap();
                let i = hit(w, h, &l, people.x + people.w / 2, people.y + people.h / 2);
                assert_ne!(i, Some(Press::Away));
            }
        }
    }

    /// The curtain down: the time and the date alone, nothing focused to type in; lifted, the card.
    #[test]
    fn the_curtain_shows_the_time_alone() {
        let mut l = three();
        l.curtain = true;
        l.kernel = Some("");
        assert!(super::live(&l, &ANY_TIME, true).hidden.contains("os_kernel"), "a kernel not known has no name");
        let names = ["Linux version 6.18.0-phai #1 Phai Kernel 0.1.0", "Linux version 6.18.70-0-lts (x@y) #1-Alpine SMP PREEMPT", "Linux version 6.8.0 #1 SMP", ""].map(kernel_name);
        assert_eq!(names, ["Phai Kernel", "Linux Kernel", "Linux Kernel", ""]);
        l.kernel = Some("Linux Kernel");
        assert_eq!(super::live(&l, &ANY_TIME, true).text["os_kernel"], "Linux Kernel");
        let live = live(&l, &ANY_TIME, true);
        for id in CURTAIN {
            assert!(!live.hidden.contains(id), "{id} hidden under the curtain");
        }
        let at = When { hour: 9, minute: 5, second: 7, weekday: 4, day: 10, month: 11, year: 2026 };
        let shown = super::live(&l, &at, true);
        assert_eq!(shown.text["time"], "๐๙:๐๕:๐๗");
        assert_eq!(shown.text["date"], "วันพฤหัสบดีที่ ๑๐ ธันวาคม พ.ศ. ๒๕๖๙");
        assert_eq!(shown.text["os_th"], "ระบบปฏิบัติการไผ่");
        assert!(shown.text["os_ver"].starts_with("Phai Desktop "), "{}", shown.text["os_ver"]);
        assert!(version_line(true).starts_with("Phai Server "));
        // the group in the middle of the screen, a large one and a small one
        for (w, h) in [(1280, 800), (1366, 768), (1920, 1080)] {
            let (logo, ver) = (place(w, h, &l, "logo_large").unwrap(), place(w, h, &l, "os_ver").unwrap());
            assert!((logo.y - (h - ver.bottom())).abs() <= 1, "{w}x{h}: {logo:?} {ver:?}");
        }
        assert_eq!((time_line(&at, true).as_str(), date_line(&at, true).as_str()), ("09:05:07", "Thursday 10 December 2026"));
        for id in ["card", "password", "who", "people"] {
            assert!(live.hidden.contains(id), "{id} shown under the curtain");
        }
        assert_eq!(live.focus, None);
        l.curtain = false;
        let up = super::live(&l, &ANY_TIME, true);
        assert!(!up.hidden.contains("card") && !up.hidden.contains("password"));
        assert!(up.hidden.contains("os_th") && !up.hidden.contains("logo"), "the card has the name's room, the logo stays");
    }

    /// The page stands where shell.rs drew it: the card in the middle, 40 below it, the field in
    /// the card, the people in a line under it; a press finds the eye, a person, the field.
    #[test]
    fn the_login_page_comes_out_of_its_form() {
        for (w, h) in [(1280, 800), (1920, 1080), (800, 600), (1366, 768)] {
            let l = three();
            let card = place(w, h, &l, "card").unwrap();
            assert_eq!((card.x, card.y, card.w, card.h), ((w - 420) / 2, (h - 250) / 2 + 40, 420, 250), "{w}x{h}");
            let f = field(w, h, &l);
            assert_eq!((f.x, f.y, f.w, f.h), (card.x + 40, card.y + 132, 340, 36));
            let eye = phai_surface::eye_rect(shell::to_surface(f));
            assert_eq!(hit(w, h, &l, eye.x + 10, eye.y + 10), Some(Press::Eye));
            assert_eq!(hit(w, h, &l, f.x + 20, f.y + 18), Some(Press::Field));
            // the people: 112 wide, 12 apart, in the middle, 22 under the card
            let row = place(w, h, &l, "people").unwrap();
            assert!(row.y == card.bottom() + 22 && row.h == 104, "{row:?}");
            let x0 = (w - (3 * 112 + 2 * 12)) / 2;
            for i in 0..3 {
                assert_eq!(hit(w, h, &l, x0 + i * 124 + 56, row.y + 50), Some(Press::Person(i as usize)), "{w}x{h} person {i}");
            }
            assert_eq!(hit(w, h, &l, 5, h - 5), Some(Press::Away), "outside the card");
        }
    }

    /// What the page shows for each state of shell::Login: the password or the name, the line under
    /// it, the people only when choosing, the language typed.
    #[test]
    fn the_page_follows_the_login() {
        let mut l = three();
        let s = live(&l, &ANY_TIME, true);
        assert!(s.hidden.contains("name") && !s.hidden.contains("password"));
        assert_eq!(s.focus.as_deref(), Some("password"));
        assert_eq!(s.typing.as_deref(), Some("lang-th"));
        assert!(!s.hidden.contains("hint_people") && s.hidden.contains("hint") && s.hidden.contains("wrong"));
        assert_eq!(s.lists["people"].chosen, Some(1));
        assert_eq!(s.text["who"], "น้อย");
        // a wrong password: the note in its colour, in place of the keys
        l.note = "รหัสผ่านไม่ถูกต้อง".into();
        let s = live(&l, &ANY_TIME, false);
        assert!(!s.hidden.contains("wrong") && s.hidden.contains("hint_people"));
        assert_eq!((s.text["wrong"].as_str(), s.typing.as_deref()), ("รหัสผ่านไม่ถูกต้อง", Some("lang-en")));
        // the Server asked: its own line, no caret
        l.busy = true;
        let s = live(&l, &ANY_TIME, true);
        assert!(!s.hidden.contains("busy") && s.hidden.contains("wrong") && (s.phase * 2.0).fract() >= 0.6);
        // the lock screen: no one to choose, the one who locked it
        let lock = Page { who: "รุ่ง".into(), locked: true, ..Page::default() };
        let s = live(&lock, &ANY_TIME, true);
        assert!(s.hidden.contains("people") && !s.hidden.contains("hint"));
        assert!(s.text["asks"].contains("ล็อก"));
        // someone of the office: the name box, shown, no eye
        let mut office = Page::of(vec![("rung".into(), "รุ่ง".into())], "rung").with_office("phai-server");
        office.choose(1);
        office.type_char('s');
        let s = live(&office, &ANY_TIME, true);
        assert!(s.hidden.contains("password") && s.edits["name"].text == "s" && s.text["who"] == OTHER_SHOWN);
        let f = field(1280, 800, &office);
        assert_eq!(hit(1280, 800, &office, f.right() - 20, f.y + 18), Some(Press::Field), "no eye on a name");
        // no one at all (a machine whose accounts were read wrong): nothing to choose, no panic
        let none = Page::default();
        let _ = live(&none, &ANY_TIME, true);
        assert_eq!(hit(1280, 800, &none, 640, 750), Some(Press::Away));
    }

    /// More people than fit in the screen's width: the line holds what fits, the one chosen in view.
    #[test]
    fn many_people_on_a_small_screen() {
        let mut l = Page::of((0..40).map(|i| (format!("p{i}"), format!("คนที่ {i}"))).collect(), "p0");
        l.choose(30);
        let mut s = live(&l, &ANY_TIME, true);
        chosen_in_view(800, 600, &mut s);
        let r = place_in(800, 600, &s, "people").unwrap();
        let people = &s.lists["people"];
        let g = list::geo(r, people);
        assert_eq!(g.per, 6, "as many as fit in 760");
        assert!(people.top <= 30 && 30 < people.top + g.fit(), "the chosen one in view: top {}", people.top);
        let row = place(800, 600, &l, "people").unwrap();
        assert!(matches!(hit(800, 600, &l, 400, row.y + 50), Some(Press::Person(i)) if i >= people.top));
    }

    /// Someone else typed by name, on a machine in no office and on the lock screen; the corner's
    /// เริ่มใหม่ and ปิดเครื่อง (the owner, 2026-12-13).
    #[test]
    fn someone_else_and_the_corner() {
        use crate::shell::{Step, OTHER_LOCAL};
        let home = Page::of(vec![("rung".into(), "รุ่ง".into())], "rung").with_other(None);
        assert!(home.choosing() && home.people[1].1 == OTHER_LOCAL && home.office.is_none(), "one person and someone else");
        let mut lock = Page::of(vec![("rung".into(), "รุ่ง".into())], "rung").with_other(None);
        lock.locked = true;
        assert!(lock.choosing() && !lock.other() && lock.asks().starts_with("ล็อกอยู่"));
        lock.choose(1);
        assert!(lock.other() && lock.step == Step::Name && lock.asks() == "พิมพ์ชื่อเข้าระบบ");
        for c in "admin".chars() {
            assert!(lock.type_char(c));
        }
        assert!(lock.name_done() && lock.step == Step::Password && lock.chosen_name() == Some("admin"));
        assert!(lock.asks().contains("โปรแกรมที่เปิดอยู่ของ รุ่ง จะถูกปิด"), "{}", lock.asks());
        // the phone's code: in the plain box, no eye over it, its own words under it
        let mut code = home.clone();
        code.must_code();
        code.type_char('1');
        let l = live(&code, &ANY_TIME, false);
        assert!(l.hidden.contains("password") && !l.hidden.contains("name") && l.edits["name"].text == "1" && l.text["asks"].contains("6 หลัก"));
        assert!(l.text.values().any(|t| t.contains("Esc เริ่มใหม่")));
        let f = field(1280, 800, &code);
        assert_eq!(hit(1280, 800, &code, f.right() - 12, f.y + f.h / 2), Some(Press::Field));
        let office = Page::of(vec![], "").with_other(Some("phai-office"));
        assert!(office.other() && office.step == Step::Name && office.asks().contains("phai-office"));
        // the corner's one key, on a Desktop, once the curtain is up; its menu above it, each row its
        // own; off the menu only closes it; under the curtain, nothing there
        for (w, h) in [(1280, 800), (1920, 1080), (800, 600), (1024, 600)] {
            let r = place(w, h, &home, "power").unwrap();
            assert!(r.right() <= w && r.bottom() <= h, "power on {w}x{h}");
            assert_eq!(hit(w, h, &home, r.x + r.w / 2, r.y + r.h / 2), Some(Press::Power), "power on {w}x{h}");
            assert!(place(w, h, &home, "restart").is_none(), "one key, not two");
            for sleep in [true, false] {
                let mut open = home.clone();
                open.power_menu = power_menu(w, h, &home, sleep);
                let m = open.power_menu.clone().unwrap();
                let a = shell::to_surface(area(w, h));
                let (paper, rows) = m.places(a);
                assert!(paper.bottom() <= r.y && paper.y >= 0 && paper.right() <= w && paper.x >= 0, "above the key, on the screen: {paper:?} {w}x{h}");
                let mut got = vec![];
                for (it, row) in m.items.iter().zip(&rows) {
                    got.push(hit(w, h, &open, row.x + row.w / 2, row.y + row.h / 2).unwrap());
                    let _ = it;
                }
                let want = if sleep { vec![Press::Sleep, Press::Restart, Press::Shutdown] } else { vec![Press::Restart, Press::Shutdown] };
                assert_eq!(got, want, "{w}x{h} sleep {sleep}");
                assert_eq!(hit(w, h, &open, 10, 10), Some(Press::MenuOff));
                assert_eq!(hit(w, h, &open, r.x + r.w / 2, r.y + r.h / 2), Some(Press::Power), "the key closes it");
            }
        }
        let mut down = home.clone();
        down.curtain = true;
        let r = place(1280, 800, &home, "power").unwrap();
        assert_ne!(hit(1280, 800, &down, r.x + r.w / 2, r.y + r.h / 2), Some(Press::Power));
    }

    #[test]
    fn changing_the_password_asks_the_old_then_the_new_twice() {
        let mut l = Page::of(vec![("rung".into(), "รุ่ง".into())], "rung");
        l.locked = true;
        l.changing = true;
        assert!(!l.choosing(), "only the person whose session it is");
        assert_eq!(l.asks(), "เปลี่ยนรหัสผ่าน: ใส่รหัสผ่านเดิมก่อน");
        assert!(live(&l, &ANY_TIME, true).text["hint"].contains("Esc ยกเลิก"), "how to go back");
        l.must_change("เดิม".into());
        assert_eq!(l.asks(), "ตั้งรหัสผ่านใหม่ อย่างน้อย 8 ตัว");
        "สั้น".chars().for_each(|c| {
            l.type_char(c);
        });
        assert_eq!(l.new_done(), None);
        assert!(l.note.contains("อย่างน้อย 8"), "too short told");
        "ไผ่ไผ่ไผ่ไผ่".chars().for_each(|c| {
            l.type_char(c);
        });
        assert_eq!(l.new_done(), None);
        assert_eq!(l.asks(), "พิมพ์รหัสผ่านใหม่อีกครั้ง");
        "ไผ่ไผ่ไผ่ไผ่".chars().for_each(|c| {
            l.type_char(c);
        });
        assert_eq!(l.new_done().as_deref(), Some("ไผ่ไผ่ไผ่ไผ่"));
    }
}
