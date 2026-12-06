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

    fn backup_now(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::BackupNow);
    }

    fn restart(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Restart);
    }

    fn shutdown(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Shutdown);
    }
}

/// The nav rows' ids, in the order of [`SERVER_PAGES`].
pub const PAGES: [&str; 9] = ["overview", "perf", "services", "network", "name_time", "users", "backup", "update", "power"];

/// The form as the view shows it: its page checked and named, the buttons of other pages hidden.
pub fn live(s: &ServerView) -> Live {
    let page = s.page.min(PAGES.len() - 1);
    let mut l = Live::default();
    // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
    l.css = crate::server_manager_ui::sheet();
    l.check_nav(&FORM, PAGES[page]);
    l.set_text("title", SERVER_PAGES[page].0);
    if page != 6 {
        l.hidden.insert("backup_now".into());
    }
    if page != 8 {
        l.hidden.insert("restart".into());
        l.hidden.insert("shutdown".into());
    }
    if !s.read {
        // nothing to back up or power yet: the page says it is still reading
        l.hidden.extend(["backup_now", "restart", "shutdown"].map(String::from));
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
}
