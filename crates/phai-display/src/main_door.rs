// ให้ช่างเข้าดูแล (docs/ssh-access.md): the card and the bar of helper_ask.rs joined to the desktop, included into
// main.rs's `mod desk` as main_share.rs is.

use phai_display::helper_ask::{self, DoorAct};

impl Desk {
    /// A turn: phaid asked while the door is open, and once as someone signs in.
    fn door_tick(&mut self) {
        let who = self.person.as_ref().filter(|_| !self.live && self.login.is_none()).map(|p| p.name.clone());
        if who != self.door_who {
            if who.is_some() {
                self.door.look();
            }
            self.door_who = who;
        }
        let now = Instant::now();
        let ready = self.door.ready(now);
        let note = self.door.note.clone();
        let changed = self.door.tick(now, self.cp.english());
        if changed && !self.door.note.is_empty() && self.door.note != note {
            self.toast(self.door.note.clone());
        }
        // the machine's first start of phai-ssh makes its key: the fingerprint is there to read now
        if changed && self.door.shown.open && self.ssh.shown.seen.as_ref().is_none_or(|s| s.host.is_empty()) {
            self.ssh.look();
        }
        // the card's buttons turn on after its first second
        if changed || (ready != self.door.ready(now)) || (!ready && self.door_ask().is_some()) {
            self.cp_fill();
            self.full = true;
        }
    }

    /// The request to ask about now: one of the machine's owners at their own screen, no password window for it open.
    fn door_ask(&self) -> Option<&phai_ssh::door::Asked> {
        self.door.shown.ask.as_ref().filter(|_| !self.live && self.login.is_none() && self.person.is_some() && self.sudo_cp.is_none() && self.office_may())
    }

    fn door_act(&mut self, a: DoorAct) {
        // letting in is a big thing: the owner's password once in 15 minutes; the request goes on waiting meanwhile
        if matches!(a, DoorAct::Allow(_)) && !self.big_ok("ให้ช่างเข้าดูแลเครื่องนี้", phai_display::control_panel::Cp::Door(a)) {
            return;
        }
        let login = self.person.as_ref().map(|p| p.name.clone()).unwrap_or_default();
        self.door.act(a, &login);
        self.cp_fill();
        self.full = true;
    }

    fn door_bar(&self) -> Option<(phai_display::share::Bar, i32)> {
        let g = self.door.shown.guest.as_ref()?;
        // under a remote helper's own bar when both are here
        Some((helper_ask::bar(g, self.english()), if self.share.share.busy() { phai_display::share_bar::area(self.w()).h + 6 } else { 0 }))
    }

    /// A press at the machine itself on the card or the bar. True when taken.
    fn door_input(&mut self, e: &evdev::Event) -> bool {
        if e.kind != EV_KEY || !(0x110..0x118).contains(&e.code) {
            return false;
        }
        let (w, h, x, y) = (self.w(), self.h(), self.ptr.0 as i32, self.ptr.1 as i32);
        if let Some((b, down)) = self.door_bar() {
            if let Some(stop) = phai_display::share_bar::hit(w, &b, x, y - down) {
                if stop && e.value == 1 {
                    self.door_act(DoorAct::Out);
                }
                return true;
            }
        }
        let Some(a) = self.door_ask().cloned() else { return false };
        let Some(on) = helper_ask::hit(w, h, &a, self.door.ready(Instant::now()), x, y) else { return false };
        // only a press made at the machine answers: someone looking after it from afar lets nobody else in
        if let (Some(yes), 1, false) = (on, e.value, self.from_afar) {
            self.door_act(if yes { DoorAct::Allow(a.id) } else { DoorAct::Refuse(a.id) });
        }
        true
    }

    /// The bar and the card over everything drawn, and the pointer over them.
    fn door_overlay(&mut self, cur: Option<&phai_display::cursor::Cursor>) {
        let (bar, ask) = (self.door_bar(), self.door_ask().cloned());
        if bar.is_none() && ask.is_none() {
            return;
        }
        let ready = self.door.ready(Instant::now());
        let (w, h, px, py) = (self.w(), self.h(), self.ptr.0 as i32, self.ptr.1 as i32);
        let Desk { canvas, look, .. } = self;
        if let Some((b, down)) = &bar {
            phai_display::share_bar::draw_at(&mut shell::Surface { c: canvas, look }, w, *down, b);
        }
        if let Some(a) = &ask {
            helper_ask::draw(&mut shell::Surface { c: canvas, look }, w, h, a, ready);
        }
        shell::draw_cursor(canvas, cur, px, py);
    }
}
