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
    }
    l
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
