//! ControlPanel (แผงควบคุม): what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in control_panel_ui.rs, which Phai Studio writes from control_panel.phf.
//!
//! A click becomes what phai-display does ([`Cp`]); main.rs carries it out. What the form shows
//! (the page, its words, the chosen options, the programs) is set on its [`Live`] by [`refresh`].

use crate::control_panel_ui::{clicked, ControlPanelEvents, FORM};
use phai_surface::{Control, Live, Rect, Row};

/// What a click asks phai-display to do.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cp {
    Page(usize),
    Size(u16, u16),
    /// The screen's own size, followed when it changes (a VM's window, a monitor plugged in).
    SizeAuto,
    /// How large everything is drawn, in percent; None: from the screen's own size.
    Scale(Option<u16>),
    /// Windows open and close: false fading, true pouring into the dock.
    Pour(bool),
    Layout(u8),
    Softer,
    Louder,
    Mute,
    Users,
    /// ศูนย์โปรแกรม: to install programs, Windows ones and updates.
    Install,
    Uninstall,
    Rename,
    WineWayland,
    Restart,
    Shutdown,
    Logout,
    Defaults,
}

/// The pages: their nav row and name, and the words a search finds them by.
pub const PAGES: [(&str, &str, &str); 9] = [
    ("p_home", "หน้าแรก", "เครื่อง ชื่อ"),
    ("p_system", "ระบบ", "จอ ขนาด ความละเอียด ตัวอักษร ใหญ่ เล็ก ชัด scale dpi เสียง ดัง เบา พลังงาน ปิดเครื่อง เริ่มใหม่ ออกจากระบบ"),
    ("p_network", "เครือข่าย", "อินเทอร์เน็ต ไอพี ip wifi สาย"),
    ("p_look", "หน้าตา", "หน้าต่าง จาง ไหล dock"),
    ("p_programs", "โปรแกรม", "ติดตั้ง ถอน ลบ เปลี่ยนชื่อ แอป"),
    ("p_users", "ผู้ใช้", "บัญชี รหัสผ่าน คน"),
    ("p_time", "เวลาและภาษา", "วัน เวลา แป้นพิมพ์ เกษมณี ปัตตะโชติ ภาษา ไทย"),
    ("p_windows", "โปรแกรม Windows", "wine exe วินโดวส์"),
    ("p_update", "อัปเดต", "ปรับปรุง รุ่น"),
];

/// Each page's own controls (the rest of the form is hidden while it shows).
const ON_PAGE: [&[&str]; 9] = [
    &["machine_card", "machine_pic", "machine_name", "machine_model", "machine_net", "machine_update", "lbl_often", "go_programs", "go_display", "go_users", "go_power", "defaults"],
    &["lbl_size", "size1280", "size1600", "size1920", "size_auto", "lbl_scale", "scale100", "scale125", "scale150", "scale200", "scale_auto", "lbl_sound", "softer", "louder", "mute", "lbl_power", "restart", "shutdown", "logout"],
    &["line0", "line1", "line2", "line3", "line4", "line5", "line6", "line7"],
    &["lbl_win", "fade", "pour"],
    &["apps", "install_new", "uninstall", "new_name", "rename"],
    &["line0", "line1", "open_users"],
    &["line0", "line1", "lbl_kb", "kedmanee", "pattachote", "lbl_switch"],
    &["lbl_wine", "wine_wayland", "line3", "open_center"],
    &["line0", "line1", "open_update"],
];

/// Always shown: the person, the pages, the search, the page's name.
const ALWAYS: [&str; 6] = ["person_pic", "person", "person_sub", "divider", "search", "title"];

/// What the panel shows, gathered by phai-display.
#[derive(Debug, Clone, Default)]
pub struct View {
    pub page: usize,
    pub person: String,
    pub machine: String,
    pub model: String,
    pub net: String,
    pub update: String,
    /// The page's lines of words (network, time, users...).
    pub lines: Vec<String>,
    pub size: (u16, u16),
    /// The size follows the screen (no size chosen).
    pub auto: bool,
    pub pour: bool,
    pub layout: u8,
    pub wine_wayland: bool,
    pub volume: Option<(u8, bool)>,
    /// The scale drawn now, in percent, and whether it was chosen (false: from the screen).
    pub scale: u16,
    pub scale_chosen: bool,
    /// The programs: an id (a command or a Windows program's id), the name, a second line, an icon.
    pub programs: Vec<(String, String, String, String)>,
}

/// A chosen option's words, marked (until Studio's forms draw a chosen capsule: docs/requests.md).
fn mark(on: bool, words: &str) -> String {
    if on {
        format!("• {words}")
    } else {
        words.to_string()
    }
}

/// The form's Live made to show `v`; what the person typed and chose stays.
pub fn refresh(l: &mut Live, v: &View) {
    let page = v.page.min(PAGES.len() - 1);
    l.check_nav(&FORM, PAGES[page].0);
    l.set_text("title", PAGES[page].1);
    l.set_text("person", if v.person.is_empty() { "ผู้ใช้" } else { &v.person });
    l.hidden.clear();
    for c in FORM.controls.iter() {
        let keep = c.id.starts_with("p_") || ALWAYS.contains(&c.id) || ON_PAGE[page].contains(&c.id);
        let line_empty = c.id.starts_with("line") && c.id[4..].parse::<usize>().ok().and_then(|k| v.lines.get(k)).is_none_or(|t| t.is_empty());
        // a line with no words is hidden too
        if !keep || line_empty {
            l.hidden.insert(c.id.to_string());
        }
    }
    for (k, t) in v.lines.iter().enumerate() {
        l.set_text(&format!("line{k}"), t);
    }
    l.set_text("machine_name", &v.machine);
    l.set_text("machine_model", &v.model);
    l.set_text("machine_net", &v.net);
    l.set_text("machine_update", &v.update);
    for (w, h) in [(1280u16, 800u16), (1600, 900), (1920, 1080)] {
        l.set_text(&format!("size{w}"), &mark(!v.auto && v.size == (w, h), &format!("{w}×{h}")));
    }
    l.set_text("size_auto", &mark(v.auto, "ตามจอ"));
    for p in crate::shell::SCALES {
        l.set_text(&format!("scale{p}"), &mark(v.scale_chosen && v.scale == p, &format!("{p}%")));
    }
    l.set_text("scale_auto", &mark(!v.scale_chosen, "ตามจอ"));
    l.set_text("fade", &mark(!v.pour, "ค่อยๆ จาง"));
    l.set_text("pour", &mark(v.pour, "ไหลเข้า dock"));
    l.set_text("kedmanee", &mark(v.layout == 0, "เกษมณี"));
    l.set_text("pattachote", &mark(v.layout == 1, "ปัตตะโชติ"));
    l.set_text("wine_wayland", if v.wine_wayland { "เปิดอยู่" } else { "ปิดอยู่" });
    let sound = match v.volume {
        Some((p, true)) => format!("เสียง {p}% (ปิดอยู่)"),
        Some((p, false)) => format!("เสียง {p}%"),
        None => "เสียง (ไม่มีลำโพง)".into(),
    };
    l.set_text("lbl_sound", &sound);
    // the programs, the chosen one kept by its id
    let was = l.chosen("apps").map(|r| r.id.clone());
    let list = l.lists.entry("apps".into()).or_default();
    list.rows = v.programs.iter().map(|(id, name, more, icon)| Row::new(id, name).more(more).icon(icon)).collect();
    list.chosen = was.and_then(|w| list.rows.iter().position(|r| r.id == w));
}

/// The page a search finds: the first whose name or words hold what was typed.
pub fn search(q: &str) -> Option<usize> {
    let q = q.trim().to_lowercase();
    if q.is_empty() {
        return None;
    }
    PAGES.iter().position(|(_, name, words)| name.to_lowercase().contains(&q) || words.to_lowercase().contains(&q))
}

#[derive(Default)]
struct Asked(Option<Cp>);

impl ControlPanelEvents for Asked {
    fn page_home(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(0));
    }
    fn page_system(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(1));
    }
    fn page_network(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(2));
    }
    fn page_look(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(3));
    }
    fn page_programs(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(4));
    }
    fn page_users(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(5));
    }
    fn page_time(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(6));
    }
    fn page_windows(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(7));
    }
    fn page_update(&mut self, _: &Control) {
        self.0 = Some(Cp::Page(8));
    }
    fn size_1280(&mut self, _: &Control) {
        self.0 = Some(Cp::Size(1280, 800));
    }
    fn size_1600(&mut self, _: &Control) {
        self.0 = Some(Cp::Size(1600, 900));
    }
    fn size_1920(&mut self, _: &Control) {
        self.0 = Some(Cp::Size(1920, 1080));
    }
    fn size_auto(&mut self, _: &Control) {
        self.0 = Some(Cp::SizeAuto);
    }
    fn scale_100(&mut self, _: &Control) {
        self.0 = Some(Cp::Scale(Some(100)));
    }
    fn scale_125(&mut self, _: &Control) {
        self.0 = Some(Cp::Scale(Some(125)));
    }
    fn scale_150(&mut self, _: &Control) {
        self.0 = Some(Cp::Scale(Some(150)));
    }
    fn scale_200(&mut self, _: &Control) {
        self.0 = Some(Cp::Scale(Some(200)));
    }
    fn scale_auto(&mut self, _: &Control) {
        self.0 = Some(Cp::Scale(None));
    }
    fn sound_softer(&mut self, _: &Control) {
        self.0 = Some(Cp::Softer);
    }
    fn sound_louder(&mut self, _: &Control) {
        self.0 = Some(Cp::Louder);
    }
    fn sound_mute(&mut self, _: &Control) {
        self.0 = Some(Cp::Mute);
    }
    fn restart(&mut self, _: &Control) {
        self.0 = Some(Cp::Restart);
    }
    fn shutdown(&mut self, _: &Control) {
        self.0 = Some(Cp::Shutdown);
    }
    fn logout(&mut self, _: &Control) {
        self.0 = Some(Cp::Logout);
    }
    fn windows_fade(&mut self, _: &Control) {
        self.0 = Some(Cp::Pour(false));
    }
    fn windows_pour(&mut self, _: &Control) {
        self.0 = Some(Cp::Pour(true));
    }
    fn install_new(&mut self, _: &Control) {
        self.0 = Some(Cp::Install);
    }
    fn uninstall(&mut self, _: &Control) {
        self.0 = Some(Cp::Uninstall);
    }
    fn rename(&mut self, _: &Control) {
        self.0 = Some(Cp::Rename);
    }
    fn open_users(&mut self, _: &Control) {
        self.0 = Some(Cp::Users);
    }
    fn layout_kedmanee(&mut self, _: &Control) {
        self.0 = Some(Cp::Layout(0));
    }
    fn layout_pattachote(&mut self, _: &Control) {
        self.0 = Some(Cp::Layout(1));
    }
    fn wine_wayland(&mut self, _: &Control) {
        self.0 = Some(Cp::WineWayland);
    }
    fn defaults(&mut self, _: &Control) {
        self.0 = Some(Cp::Defaults);
    }
}

/// What a click at (x, y) on a button asks for, the form filling `r`.
pub fn click(r: Rect, l: &Live, x: i32, y: i32) -> Option<Cp> {
    let c = FORM.hit(r, l, x, y)?;
    let mut a = Asked::default();
    clicked(&mut a, c);
    a.0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every page has its row in the form, a click on it asks for it, each page shows its own
    /// controls and hides the others', the chosen options are marked, a search finds a page.
    #[test]
    fn the_pages_and_their_controls() {
        let r = Rect::new(50, 40, 1000, 640);
        for (i, (id, name, _)) in PAGES.iter().enumerate() {
            let c = FORM.get(id).expect("a row for each page");
            assert_eq!(c.text, *name);
            let mut l = Live::default();
            refresh(&mut l, &View { page: i, ..View::default() });
            let b = FORM.rect(r, id).unwrap();
            assert_eq!(click(r, &l, b.x + 5, b.y + 5), Some(Cp::Page(i)), "{id}");
            for own in ON_PAGE[i] {
                assert!(FORM.get(own).is_some(), "{own} is in the form");
            }
        }
        let mut l = Live::default();
        refresh(&mut l, &View { page: 1, size: (1920, 1080), ..View::default() });
        assert!(!l.hidden.contains("size1920") && l.hidden.contains("apps") && l.hidden.contains("fade"));
        assert_eq!(l.text.get("size1920").map(String::as_str), Some("• 1920×1080"));
        let b = FORM.rect(r, "size1600").unwrap();
        assert_eq!(click(r, &l, b.x + 5, b.y + 5), Some(Cp::Size(1600, 900)));
        // the scale: from the screen until one is chosen, then that one marked
        assert_eq!(l.text.get("scale_auto").map(String::as_str), Some("• ตามจอ"));
        refresh(&mut l, &View { page: 1, scale: 150, scale_chosen: true, ..View::default() });
        assert_eq!(l.text.get("scale150").map(String::as_str), Some("• 150%"));
        assert_eq!(l.text.get("scale_auto").map(String::as_str), Some("ตามจอ"));
        let b = FORM.rect(r, "scale200").unwrap();
        assert_eq!(click(r, &l, b.x + 5, b.y + 5), Some(Cp::Scale(Some(200))));
        let b = FORM.rect(r, "scale_auto").unwrap();
        assert_eq!(click(r, &l, b.x + 5, b.y + 5), Some(Cp::Scale(None)));
        // a button of another page is hidden, and so not clicked
        let b = FORM.rect(r, "uninstall").unwrap();
        assert_eq!(click(r, &l, b.x + 5, b.y + 5), None);
        let v = View { page: 4, programs: vec![("calc".into(), "เครื่องคิดเลข".into(), "โปรแกรมของไผ่".into(), "calc".into())], ..View::default() };
        refresh(&mut l, &v);
        assert_eq!(l.lists.get("apps").map(|x| x.rows.len()), Some(1));
        assert_eq!((search("เกษมณี"), search("ถอน"), search("จอ"), search("")), (Some(6), Some(4), Some(1), None));
    }
}
