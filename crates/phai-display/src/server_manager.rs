//! ServerManager: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in server_manager_ui.rs, which Phai Studio writes from server_manager.phf.
//!
//! A click on the form becomes what phai-display does ([`SrvCtl`]); main.rs carries it out. What
//! changes as it is used (the page shown, its name, the buttons of other pages hidden) is [`live`].

use crate::server_manager_ui::{clicked, ServerManagerEvents, FORM};
use crate::shell::{ServerView, SrvCtl, SERVER_PAGES};
use phai_surface::{Control, Live, Rect};

/// What the last click asked for.
#[derive(Default)]
pub struct ServerManager {
    pub asked: Option<SrvCtl>,
}

impl ServerManagerEvents for ServerManager {
    fn page_overview(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(0));
    }

    fn page_perf(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(1));
    }

    fn page_services(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(2));
    }

    fn page_network(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(3));
    }

    fn page_name_time(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(4));
    }

    fn page_users(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(5));
    }

    fn page_backup(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(6));
    }

    fn page_update(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(7));
    }

    fn page_power(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(8));
    }

    fn page_office(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(9));
    }

    fn page_shares(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Page(10));
    }

    /// แชร์ไฟล์'s own button does what เพิ่มบริการ's does (on; off asked twice)
    fn share_toggle(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Role(0));
    }

    fn pin_new(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::PinNew);
    }

    fn pin_cancel(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::PinCancel);
    }

    fn backup_now(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::BackupNow);
    }

    fn restart(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Restart);
    }

    fn shutdown(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Shutdown);
    }

    fn open_dhcp(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles dhcp"));
    }

    fn open_dns(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles dns"));
    }

    fn open_web(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles web"));
    }

    /// the database role's own program
    fn open_sql(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles sql"));
    }

    /// เครือข่าย: the cards set in their own program, Phai Network
    fn open_net(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles net"));
    }

    /// ชื่อเครื่องและเวลา: the name typed becomes the machine's (after the owner's password)
    fn rename_host(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Rename);
    }
}

/// ชื่อเครื่องและเวลา's controls: shown on that page only.
const RENAME: [&str; 4] = ["rename_title", "new_hostname", "rename_host", "rename_hint"];

/// The name box's id in the form.
pub const NAME_BOX: &str = "new_hostname";

/// A key for the name box as a host name takes it: capitals lowered, anything but a-z 0-9 -
/// dropped (Thai typed by mistake, a space, a dot), at most 63; `None` drops the key. Moving
/// and deleting keys pass as they are.
pub fn name_key(typed: &str, k: phai_surface::EditKey) -> Option<phai_surface::EditKey> {
    use phai_surface::EditKey as E;
    match k {
        E::Char(c) => {
            let c = c.to_ascii_lowercase();
            (c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-').then_some(E::Char(c)).filter(|_| typed.len() < 63)
        }
        k => Some(k),
    }
}

/// What the name typed asks: `Ok(name)` to rename, or the Thai words of why not (said on the
/// page's note line, nothing asked of phaid).
pub fn rename_asked(s: &ServerView) -> Result<String, String> {
    let name = s.name_edit.text.trim().to_ascii_lowercase();
    let now = s.data.name_time.first().map(|n| n.1.as_str()).unwrap_or("");
    if name.is_empty() {
        return Err("พิมพ์ชื่อใหม่ของเครื่องก่อน".into());
    }
    if name == now {
        return Err(format!("{name} เป็นชื่อของเครื่องนี้อยู่แล้ว"));
    }
    if !phai_ipc::machine_name_ok(&name) {
        return Err("ชื่อเครื่องใช้ภาษาอังกฤษตัวเล็ก ตัวเลข และ - ได้ 1-63 ตัว ไม่ขึ้นต้นหรือลงท้ายด้วย - และไม่เป็นตัวเลขล้วน".into());
    }
    Ok(name)
}

/// The words for phaid's answer to `set-hostname`: the new name, and what the office must change
/// for each role that is on.
pub fn renamed_words(v: &phai_json::Value) -> String {
    let name = v.get("name").and_then(|x| x.as_str()).unwrap_or("");
    let old = v.get("old").and_then(|x| x.as_str()).unwrap_or("");
    if v.get("changed").and_then(|x| x.as_bool()) == Some(false) {
        return format!("{name} เป็นชื่อของเครื่องนี้อยู่แล้ว");
    }
    let on = |k: &str| v.get(k).and_then(|x| x.as_bool()) == Some(true);
    let mut w = format!("เปลี่ยนชื่อเป็น {name} แล้ว (เดิม {old}) ในวงแลนหาได้ที่ {name}.local");
    if on("sql") {
        w.push_str(&format!(" · ฐานข้อมูลไผ่: ต่อด้วย {name}:3306"));
    }
    if on("files") {
        w.push_str(&format!(" · แชร์ไฟล์: \\\\{name}"));
    }
    if on("web") {
        w.push_str(&format!(" · เว็บเซิร์ฟเวอร์ไผ่: http://{name}/"));
    }
    w
}

/// The nav rows' ids, in the order of [`SERVER_PAGES`].
pub const PAGES: [&str; 11] = ["overview", "perf", "services", "network", "name_time", "users", "backup", "update", "power", "office", "shares"];

/// The form as the view shows it: its page checked and named, the buttons of other pages hidden.
pub fn live(s: &ServerView) -> Live {
    let page = s.page.min(PAGES.len() - 1);
    let mut l = Live::default();
    // in the language the desktop shows (server_manager.en.phs, Phai Studio)
    crate::server_manager_ui::set_language(&mut l, &phai_surface::words::language());
    // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
    l.css = crate::server_manager_ui::sheet();
    l.check_nav(&FORM, PAGES[page]);
    // the page's title: its row's words, in the language shown
    let title = FORM.get(PAGES[page]).map(|c| l.designed(c).to_string()).unwrap_or_else(|| SERVER_PAGES[page].0.to_string());
    l.set_text("title", title);
    if page != 6 {
        l.hidden.insert("backup_now".into());
    }
    // the roles' own programs: on เพิ่มบริการ
    if page != 2 {
        l.hidden.extend(["tools", "open_dhcp", "open_dns", "open_web", "open_sql"].map(String::from));
    }
    if page != 3 {
        l.hidden.insert("open_net".into());
    }
    if page != 4 {
        l.hidden.extend(RENAME.map(String::from));
    }
    // the name box as it was left: its words and caret, and the keyboard in it
    l.edits.insert(NAME_BOX.into(), s.name_edit.clone());
    if s.name_focus && page == 4 {
        l.focus = Some(NAME_BOX.into());
    }
    if page != 8 {
        l.hidden.insert("restart".into());
        l.hidden.insert("shutdown".into());
    }
    // ออฟฟิศ: a new PIN while one is open ("PIN ใหม่"), closing only an open one
    let pin_open = s.data.office.as_ref().is_some_and(|o| o.pin.is_some());
    if page != 9 || s.data.office.is_none() {
        l.hidden.extend(["pin_new", "pin_cancel"].map(String::from));
    } else if !pin_open {
        l.hidden.insert("pin_cancel".into());
    } else {
        l.set_text("pin_new", "PIN ใหม่");
    }
    // แชร์ไฟล์: เปิด while off, ปิด while on, ยืนยันปิด after a first press; none where phaid
    // cannot turn it on
    match s.data.roles.first().copied().flatten() {
        Some(on) if page == 10 => {
            let asked = on && s.confirm.as_deref() == Some(crate::shell::SERVER_ROLE_NAMES[0]);
            l.set_text("share_toggle", if asked { "ยืนยันปิด" } else if on { "ปิดแชร์ไฟล์" } else { "เปิดแชร์ไฟล์" });
        }
        _ => {
            l.hidden.insert("share_toggle".into());
        }
    }
    if !s.read {
        // nothing to back up or power yet: the page says it is still reading
        l.hidden.extend(["backup_now", "restart", "shutdown", "pin_new", "pin_cancel", "share_toggle"].map(String::from));
        l.hidden.extend(RENAME.map(String::from));
    }
    l
}

/// The name box's words, caret and focus kept from `l` after the form typed or clicked in it.
pub fn keep_name(s: &mut ServerView, l: &Live) {
    if let Some(e) = l.edits.get(NAME_BOX) {
        s.name_edit = e.clone();
    }
    s.name_focus = l.focus.as_deref() == Some(NAME_BOX);
}

/// What a click at (x, y) asks for, the form filling `r` (the window's content).
pub fn click(r: Rect, s: &ServerView, x: i32, y: i32) -> Option<SrvCtl> {
    let c = FORM.hit(r, &live(s), x, y)?;
    let mut m = ServerManager::default();
    clicked(&mut m, c);
    m.asked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The form Studio wrote has a row for every page, in order, and a click on one shows it.
    #[test]
    fn the_form_s_rows_are_the_pages() {
        for (i, id) in PAGES.iter().enumerate() {
            let c = FORM.get(id).expect("a row for each page");
            assert_eq!(c.text, SERVER_PAGES[i].0, "row {id}");
            assert_eq!(c.image, SERVER_PAGES[i].1, "row {id}'s icon");
        }
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, ..ServerView::default() };
        let perf = FORM.rect(r, "perf").unwrap();
        assert_eq!(click(r, &s, perf.x + 5, perf.y + 5), Some(SrvCtl::Page(1)));
        // the power buttons answer only on their page
        let restart = FORM.rect(r, "restart").unwrap();
        assert_eq!(click(r, &s, restart.x + 5, restart.y + 5), None);
        s.page = 8;
        assert_eq!(click(r, &s, restart.x + 5, restart.y + 5), Some(SrvCtl::Restart));
        assert!(live(&s).checked.contains("power"));
        assert_eq!(live(&s).text.get("title").map(String::as_str), Some("พลังงาน"));
    }

    /// ออฟฟิศ: เปิดรับเครื่องใหม่ alone while no PIN is open, PIN ใหม่ and ปิดรับ while one is;
    /// none of them where phai-link does not run, nor on another page; a row's เอาออก and the
    /// pages of machines where the page draws them.
    #[test]
    fn the_office_page() {
        use crate::server::Office;
        use crate::shell::{server_controls, OFFICE_ROWS};
        let r = Rect::new(100, 50, 860, 540);
        let machines: Vec<(String, u64)> = (0..7).map(|i| (format!("desk-{i}"), 1_796_000_000)).collect();
        let mut s = ServerView { read: true, page: 9, ..ServerView::default() };
        s.data.office = Some(Office { server: "phai-office".into(), pin: None, machines: machines.clone() });
        let l = live(&s);
        assert!(!l.hidden.contains("pin_new") && l.hidden.contains("pin_cancel"));
        let b = FORM.rect(r, "pin_new").unwrap();
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::PinNew));
        s.data.office.as_mut().unwrap().pin = Some(("123456".into(), 600, 0));
        let l = live(&s);
        assert!(!l.hidden.contains("pin_cancel"));
        assert_eq!(l.text.get("pin_new").map(String::as_str), Some("PIN ใหม่"));
        let b = FORM.rect(r, "pin_cancel").unwrap();
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::PinCancel));
        // a page of machines, then the next; the last page has the rest and no "next"
        let shell_r = crate::canvas::Rect::new(100, 50, 860, 540);
        let c = server_controls(shell_r, &s);
        assert_eq!(c.iter().filter(|(_, k)| matches!(k, SrvCtl::Remove(_))).count(), OFFICE_ROWS);
        assert!(c.iter().any(|(_, k)| *k == SrvCtl::Machines(true)) && !c.iter().any(|(_, k)| *k == SrvCtl::Machines(false)));
        s.office_from = OFFICE_ROWS;
        let c = server_controls(shell_r, &s);
        assert_eq!(c.iter().filter_map(|(_, k)| if let SrvCtl::Remove(i) = k { Some(*i) } else { None }).collect::<Vec<_>>(), (OFFICE_ROWS..7).collect::<Vec<_>>());
        assert!(!c.iter().any(|(_, k)| *k == SrvCtl::Machines(true)) && c.iter().any(|(_, k)| *k == SrvCtl::Machines(false)));
        // the controls stay inside the window
        assert!(c.iter().all(|(b, _)| b.bottom() <= shell_r.bottom() - 24), "above the note line");
        // no phai-link here; another page
        s.data.office = None;
        assert!(live(&s).hidden.contains("pin_new"));
        assert!(server_controls(shell_r, &s).is_empty());
        s.data.office = Some(Office::default());
        s.page = 0;
        assert!(live(&s).hidden.contains("pin_new") && live(&s).hidden.contains("pin_cancel"));
    }

    /// เพิ่มบริการ opens each role's own program (Phai DHCP, Phai DNS) below the roles; the buttons
    /// are on that page only.
    #[test]
    fn the_roles_own_programs() {
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, page: 2, ..ServerView::default() };
        for (id, cmd) in [("open_dhcp", "phai-roles dhcp"), ("open_dns", "phai-roles dns"), ("open_web", "phai-roles web"), ("open_sql", "phai-roles sql")] {
            let b = FORM.rect(r, id).unwrap();
            assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Open(cmd)));
            // under the roles' rows, inside the window
            assert!(crate::shell::server_controls(crate::canvas::Rect::new(100, 50, 860, 540), &s).iter().all(|(c, _)| c.y + c.h < b.y));
            assert!(b.bottom() <= r.bottom() - 24);
        }
        s.page = 0;
        assert!(["open_dhcp", "open_dns", "open_web", "open_sql", "open_net"].iter().all(|id| live(&s).hidden.contains(*id)));
    }

    /// เครือข่าย opens Phai Network, below the page's rows; on that page only.
    #[test]
    fn the_network_page_opens_phai_network() {
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, page: 3, ..ServerView::default() };
        s.data.network = (0..crate::server::NETWORK_ROWS).map(|i| (format!("eth{i}"), "กำหนดเอง 192.168.1.1/24 · สายต่ออยู่".to_string())).collect();
        let b = FORM.rect(r, "open_net").unwrap();
        assert!(!live(&s).hidden.contains("open_net"));
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Open("phai-roles net")));
        assert!(b.bottom() <= r.bottom() - 24);
        s.page = 2;
        assert!(live(&s).hidden.contains("open_net"));
    }

    /// ชื่อเครื่องและเวลา: the name box and เปลี่ยนชื่อ on that page only, below its rows; what is
    /// typed kept between frames; a name checked before phaid is asked; phaid's answer in words.
    #[test]
    fn the_name_page_renames() {
        use phai_surface::EditKey as E;
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, page: 4, ..ServerView::default() };
        s.data.name_time = vec![("ชื่อเครื่อง".into(), "office".into()), ("หาในวงแลน".into(), "office.local".into()), ("เขตเวลา".into(), "Asia/Bangkok".into())];
        let l = live(&s);
        assert!(RENAME.iter().all(|id| !l.hidden.contains(*id)));
        let b = FORM.rect(r, "rename_host").unwrap();
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Rename));
        // below the three rows (the last at r.y + 158), inside the window
        let boxr = FORM.rect(r, NAME_BOX).unwrap();
        assert!(boxr.y > r.y + 158 + 10 && b.bottom() <= r.bottom() - 24);
        s.page = 0;
        assert!(RENAME.iter().all(|id| live(&s).hidden.contains(*id)));
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), None);
        s.page = 4;
        // typed: capitals lowered, others dropped, 63 at most
        assert_eq!(name_key("", E::Char('O')), Some(E::Char('o')));
        assert_eq!(name_key("", E::Char('ก')), None);
        assert_eq!(name_key("", E::Char('.')), None);
        assert_eq!(name_key(&"a".repeat(63), E::Char('a')), None);
        assert_eq!(name_key(&"a".repeat(63), E::Backspace), Some(E::Backspace));
        // kept from the form's Live
        let mut l = live(&s);
        l.edits.insert(NAME_BOX.into(), phai_surface::edit::Edit::new("srv-2"));
        l.focus = Some(NAME_BOX.into());
        keep_name(&mut s, &l);
        assert!(s.name_focus && s.name_edit.text == "srv-2");
        assert_eq!(live(&s).edits.get(NAME_BOX).map(|e| e.text.as_str()), Some("srv-2"));
        assert_eq!(live(&s).focus.as_deref(), Some(NAME_BOX));
        assert_eq!(rename_asked(&s), Ok("srv-2".into()));
        for (typed, why) in [("", "พิมพ์"), ("office", "อยู่แล้ว"), ("-x", "ภาษาอังกฤษ"), ("1234", "ตัวเลขล้วน")] {
            s.name_edit = phai_surface::edit::Edit::new(typed);
            assert!(rename_asked(&s).unwrap_err().contains(why), "{typed:?}");
        }
        let v = phai_json::parse(r#"{"name":"srv-2","old":"office","changed":true,"dns":true,"files":true,"web":false,"sql":true}"#).unwrap();
        let w = renamed_words(&v);
        assert!(w.contains("srv-2.local") && w.contains("srv-2:3306") && w.contains("\\\\srv-2") && !w.contains("http://"), "{w}");
        assert!(renamed_words(&phai_json::parse(r#"{"name":"office","old":"office","changed":false}"#).unwrap()).contains("อยู่แล้ว"));
    }

    /// แชร์ไฟล์: its button says what a press does and does what เพิ่มบริการ's does; hidden
    /// where phaid cannot turn it on and on every other page.
    #[test]
    fn the_shares_page() {
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, page: 10, ..ServerView::default() };
        assert!(live(&s).hidden.contains("share_toggle"), "phaid has not said");
        s.data.roles = vec![Some(false), None, None, None];
        assert_eq!(live(&s).text.get("share_toggle").map(String::as_str), Some("เปิดแชร์ไฟล์"));
        let b = FORM.rect(r, "share_toggle").unwrap();
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Role(0)));
        s.data.roles[0] = Some(true);
        assert_eq!(live(&s).text.get("share_toggle").map(String::as_str), Some("ปิดแชร์ไฟล์"));
        s.confirm = Some("files".into());
        assert_eq!(live(&s).text.get("share_toggle").map(String::as_str), Some("ยืนยันปิด"));
        s.page = 2;
        assert!(live(&s).hidden.contains("share_toggle"));
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), None);
    }
}
