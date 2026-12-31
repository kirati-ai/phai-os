//! Net: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in net_ui.rs, which Phai Studio writes from net.phf.
//!
//! Phai Network, the machine's network cards and how each gets its address: from DHCP, or fixed
//! (IP, subnet, gateway and DNS). On both editions: a Desktop asks DHCP unless a person sets it;
//! a Server on DHCP is told that a fixed address is better (the owner, 2026-12-29). The office LAN card the DHCP role serves on needs a fixed address, and the installer
//! writes only the first card: this is where a second card gets one, for every boot. It reads the
//! cards (/sys/class/net), their addresses and /etc/network/interfaces; phaid writes the file and
//! sets the card (`net-set`, docs/ipc.md), as จัดการเซิร์ฟเวอร์ asks phaid for everything else.
//!
//! What it bears:
//! - A card with no setting (an address set by hand is lost at the next boot): the row says so.
//! - A card without a cable, or down: the row says so, and it can still be set (for later).
//! - The card that is the way out to the internet: a change is asked twice (machines reaching the
//!   server that way may lose it).
//! - An address another card's network has, one that cannot be a machine's, a gateway outside the
//!   card's network, DHCP on the card the DHCP role serves: said in Thai before phaid is asked
//!   (phaid checks the same again).
//! - Cards coming and going (a USB card, a bridge): looked at every two seconds.
//! - Clicks while phaid works (DHCP can take 15 s): one job at a time.

#![cfg_attr(not(unix), allow(dead_code))]

use crate::net_ui::{clicked, NetEvents, FORM, ONE_SIZE};
use phai_ui::drawn::Program;
use phai_surface::{Control, Form, List, Live, Row};
use phai_sys::ifaces::{self, Card, Stanza, Way, mask_words, name_servers, Wrong};
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

const FILE: &str = "/etc/network/interfaces";
/// The DHCP role is on: its runlevel link.
const DHCP_ON: &str = "/etc/runlevels/default/phai-dhcp-server";
const LOOK_EVERY: Duration = Duration::from_secs(2);
/// The ways of the combo, in its order.
pub const WAYS: [&str; 2] = ["อัตโนมัติ (DHCP)", "กำหนดเอง"];
/// The boxes of a fixed address.
const BOXES: [&str; 4] = ["address", "mask", "gateway", "dns"];

/// What the window knows of the machine.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    pub cards: Vec<Card>,
    /// Every IPv4 address: card, address, prefix.
    pub v4: Vec<(String, Ipv4Addr, u8)>,
    /// /etc/network/interfaces.
    pub file: String,
    /// The card with the default route and its gateway.
    pub route: Option<(String, Ipv4Addr)>,
    /// The card the DHCP role gives addresses on, while it is on.
    pub dhcp_card: Option<String>,
    /// The name servers asked now (/etc/resolv.conf).
    pub dns: Vec<Ipv4Addr>,
    /// This machine is a Server.
    pub server: bool,
}

impl Seen {
    #[cfg(unix)]
    pub fn read() -> Seen {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        let here = phai_discover::net::here();
        let route = phai_dhcp::server::default_route(&read("/proc/net/route"));
        let dhcp_card = std::fs::symlink_metadata(DHCP_ON).is_ok().then(|| phai_dhcp::server::interface_of(&read(crate::dhcp::SETTINGS)).or_else(|| route.as_ref().map(|r| r.0.clone()))).flatten();
        Seen {
            cards: ifaces::cards(),
            v4: here.v4.iter().filter(|v| !v.0.is_loopback() && !v.3.is_empty()).map(|v| (v.3.clone(), v.0, v.2)).collect(),
            file: read(FILE),
            route,
            dhcp_card,
            dns: name_servers(&read("/etc/resolv.conf")),
            server: read("/etc/phai-release").lines().any(|l| l.trim() == "VARIANT_ID=server"),
        }
    }

    /// A Server as installed, with a second card for the office (a picture on Windows).
    #[cfg_attr(unix, allow(dead_code))]
    pub fn example() -> Seen {
        let card = |n: &str, mac: &str, link: Option<bool>| Card { name: n.into(), mac: mac.into(), up: link.is_some(), link, wireless: false, device: true };
        Seen {
            cards: vec![card("eth0", "52:54:00:12:34:56", Some(true)), card("eth1", "52:54:00:50:00:01", Some(true)), card("eth2", "52:54:00:50:00:02", None)],
            v4: vec![("eth0".into(), Ipv4Addr::new(10, 0, 2, 15), 24)],
            file: "auto lo\niface lo inet loopback\n\nauto eth0\niface eth0 inet dhcp\n\tdhcp-program phai\n\tuse phai-dhcp\n".into(),
            route: Some(("eth0".into(), Ipv4Addr::new(10, 0, 2, 2))),
            dhcp_card: None,
            dns: vec![Ipv4Addr::new(10, 0, 2, 3)],
            server: true,
        }
    }

    fn stanza(&self, card: &str) -> Option<Stanza> {
        ifaces::read(&self.file).into_iter().find(|s| s.card == card)
    }

    fn addresses(&self, card: &str) -> Vec<(Ipv4Addr, u8)> {
        self.v4.iter().filter(|v| v.0 == card).map(|v| (v.1, v.2)).collect()
    }

    /// The other cards' addresses, as phai-sys's check takes them.
    fn others(&self, card: &str) -> Vec<(String, Ipv4Addr, u8)> {
        self.v4.iter().filter(|v| v.0 != card).cloned().collect()
    }
}

/// How a card is set, in words.
fn way_words(s: Option<&Stanza>, has_address: bool) -> String {
    match s {
        Some(Stanza { way: Some(Way::Dhcp), auto: true, .. }) => "อัตโนมัติ (DHCP)".into(),
        Some(Stanza { way: Some(Way::Fixed { .. }), auto: true, .. }) => "กำหนดเอง".into(),
        Some(Stanza { way: Some(_), auto: false, .. }) => "ตั้งไว้แต่ไม่เริ่มเอง".into(),
        Some(Stanza { method, .. }) => format!("ตั้งแบบ {method}"),
        None if has_address => "ยังไม่ได้ตั้ง (ที่อยู่นี้หายเมื่อเริ่มเครื่องใหม่)".into(),
        None => "ยังไม่ได้ตั้ง".into(),
    }
}

/// The list's rows: each card, its address, how it is set, its cable, and what it is for.
pub fn rows(s: &Seen) -> Vec<Row> {
    s.cards
        .iter()
        .map(|c| {
            let addrs = s.addresses(&c.name);
            let mut more: Vec<String> = Vec::new();
            more.push(if addrs.is_empty() { "ยังไม่มีที่อยู่".into() } else { addrs.iter().map(|(a, p)| format!("{a}/{p}")).collect::<Vec<_>>().join(", ") });
            more.push(way_words(s.stanza(&c.name).as_ref(), !addrs.is_empty()));
            more.push(match (c.link, c.wireless) {
                (Some(true), false) => "สายต่ออยู่".into(),
                (Some(false), false) => "ไม่ได้เสียบสาย".into(),
                (Some(true), true) => "เชื่อมต่ออยู่".into(),
                (Some(false), true) => "ยังไม่ได้เชื่อมต่อ".into(),
                (None, _) => "ปิดอยู่".into(),
            });
            if s.route.as_ref().is_some_and(|r| r.0 == c.name) {
                more.push("ทางออกอินเทอร์เน็ต".into());
            }
            if s.dhcp_card.as_deref() == Some(c.name.as_str()) {
                more.push("โปรแกรมแจกที่อยู่ไผ่ใช้การ์ดนี้".into());
            }
            let name = if c.wireless { format!("Wi-Fi ({})", c.name) } else { format!("สาย LAN ({})", c.name) };
            Row::new(c.name.clone(), name).more(more.join(" · ")).icon(if c.wireless { "wifi" } else { "network" })
        })
        .collect()
}

/// The line under the title.
pub fn state_words(s: &Seen) -> String {
    let out = match &s.route {
        Some((card, gw)) => format!("ต่อออกอินเทอร์เน็ตทาง {card} ผ่าน {gw}"),
        None => "ยังไม่มีทางออกอินเทอร์เน็ต".into(),
    };
    format!("{} การ์ด · {out}", s.cards.len())
}

/// An address to offer a card that has none: the first 192.168.N.1/24 no other card's network has.
pub fn suggest(others: &[(String, Ipv4Addr, u8)]) -> String {
    for n in 1..=254u8 {
        let a = Ipv4Addr::new(192, 168, n, 1);
        if !others.iter().any(|(_, o, p)| ifaces::overlap(a, 24, *o, *p)) {
            return format!("{a}/24");
        }
    }
    "10.10.0.1/24".into()
}

/// What a person typed, as a setting; Err: what is wrong, in Thai.
pub fn typed(way: usize, address: &str, mask: &str, gateway: &str, dns: &str) -> Result<Way, String> {
    if way == 0 {
        return Ok(Way::Dhcp);
    }
    ifaces::typed(address, mask, gateway, dns).map_err(|w| {
        match w {
            Wrong::Address => "ที่อยู่ IP เขียนเป็นตัวเลขสี่ชุด เช่น 192.168.1.10",
            Wrong::Mask => "Subnet เขียนแบบ 255.255.255.0 หรือ /24",
            Wrong::Gateway => "Gateway เขียนเป็นตัวเลขสี่ชุด หรือว่างไว้",
            Wrong::Dns => "DNS เขียนเป็นตัวเลขสี่ชุด คั่นด้วยเว้นวรรค",
        }
        .into()
    })
}

/// The setting checked as phaid will check it, and what this window knows more: Err in Thai.
pub fn check(s: &Seen, card: &str, way: &Way) -> Result<(), String> {
    ifaces::check(card, way, &s.others(card))?;
    if *way == Way::Dhcp && s.dhcp_card.as_deref() == Some(card) {
        return Err(format!("โปรแกรมแจกที่อยู่ไผ่แจกที่อยู่ทางการ์ด {card} การ์ดนี้ต้องมีที่อยู่คงที่"));
    }
    Ok(())
}

pub struct Net {
    live: Live,
    pub seen: Seen,
    real: bool,
    looked: Instant,
    /// The card whose boxes are filled, and the way chosen when they were.
    shown: Option<String>,
    shown_way: Option<usize>,
    /// phaid's answer, while it works.
    job: Option<std::sync::mpsc::Receiver<String>>,
    /// บันทึก pressed once for the card that is the way out: pressed again, it is done.
    confirm: Option<String>,
}

impl Net {
    pub fn new(seen: Seen, real: bool) -> Net {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::net_ui::sheet();
        live.set_items("way", WAYS.iter().map(|w| w.to_string()).collect());
        let mut n = Net { live, seen, real, looked: Instant::now(), shown: None, shown_way: None, job: None, confirm: None };
        n.show();
        // the card to set first: one with a cable and no setting, else the first
        let first = n.seen.cards.iter().position(|c| n.seen.stanza(&c.name).is_none() && c.link != Some(false)).or((!n.seen.cards.is_empty()).then_some(0));
        if let Some(l) = n.live.lists.get_mut("cards") {
            l.chosen = first;
        }
        n.fill();
        n.advise();
        n
    }

    /// The state and the list from what it knows (the boxes are left as they are).
    fn show(&mut self) {
        self.live.set_text("state", state_words(&self.seen));
        let chosen = self.live.chosen("cards").map(|r| r.id.clone()).or_else(|| self.shown.clone());
        let mut list = List::new(rows(&self.seen));
        list.chosen = chosen.and_then(|id| list.rows.iter().position(|r| r.id == id));
        self.live.lists.insert("cards".into(), list);
        self.live.set_text("save", if self.confirm.is_some() { "ยืนยันบันทึก" } else { "บันทึก" });
    }

    fn chosen_card(&self) -> Option<String> {
        self.live.chosen("cards").map(|r| r.id.clone())
    }

    /// The boxes filled for the card chosen: its setting, else what it has now, else a suggestion.
    fn fill(&mut self) {
        let Some(card) = self.chosen_card() else {
            self.live.set_text("l_card", "เลือกการ์ดในรายการ");
            self.shown = None;
            self.ways();
            return;
        };
        self.live.set_text("l_card", format!("ตั้งค่าการ์ด {card}"));
        let st = self.seen.stanza(&card);
        // what it has now is shown under DHCP too: choosing กำหนดเอง then keeps the very same address
        let now = self.seen.addresses(&card).first().copied();
        let words = |v: &[Ipv4Addr]| v.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" ");
        let out = self.seen.route.as_ref().filter(|r| r.0 == card).map(|r| r.1);
        let (way, at, gateway, dns) = match st.and_then(|s| s.way) {
            Some(Way::Fixed { address, prefix, gateway, dns }) => (1, Some((address, prefix)), gateway, words(&dns)),
            // not set: fixed, at the address it has now or a free network (a server's LAN card); a Desktop's asks DHCP
            w => {
                let way = usize::from(w.is_none() && self.seen.server);
                let at = now.or_else(|| (way == 1).then(|| ifaces::parse_cidr(&suggest(&self.seen.others(&card)))).flatten());
                (way, at, out, if out.is_some() { words(&self.seen.dns) } else { String::new() })
            }
        };
        self.live.choose("way", Some(way));
        self.set_box("address", &at.map(|a| a.0.to_string()).unwrap_or_default());
        self.set_box("mask", &at.map(|a| mask_words(a.1)).unwrap_or_default());
        self.set_box("gateway", &gateway.map(|g| g.to_string()).unwrap_or_default());
        self.set_box("dns", &dns);
        self.shown = Some(card);
        self.shown_way = Some(way);
        self.confirm = None;
        self.ways();
    }

    /// The address boxes are for a fixed address only.
    fn ways(&mut self) {
        self.live.off.clear();
        if self.live.chosen_index("way") != Some(1) {
            self.live.off.extend(BOXES.map(String::from));
        }
        if self.shown.is_none() {
            self.live.off.extend(["way", "save"].map(String::from));
            self.live.off.extend(BOXES.map(String::from));
        }
    }

    /// A Server whose card asks DHCP: said, not forbidden (the owner, 2026-12-29: "อย่าง server มันจะต้อง เปลี่ยน ip ไม่ได้").
    fn advise(&mut self) {
        let on_dhcp = self.seen.server && self.shown.is_some() && self.live.chosen_index("way") == Some(0);
        self.say(if on_dhcp { "เซิร์ฟเวอร์ควรกำหนด IP เอง ที่อยู่จะได้ไม่เปลี่ยน" } else { "" });
    }

    fn set_box(&mut self, id: &str, s: &str) {
        self.live.edits.insert(id.into(), phai_surface::edit::Edit::new(s));
    }

    fn text(&self, id: &str) -> String {
        self.live.edits.get(id).map(|e| e.text.clone()).unwrap_or_default()
    }

    fn say(&mut self, s: impl Into<String>) {
        self.live.set_text("said", s);
    }

    fn read_again(&mut self) {
        #[cfg(unix)]
        if self.real {
            self.seen = Seen::read();
        }
        self.show();
    }
}

impl NetEvents for Net {
    fn save(&mut self, _sender: &Control) {
        if self.job.is_some() {
            self.say("กำลังทำอยู่ รอสักครู่");
            return;
        }
        let Some(card) = self.chosen_card() else { return };
        let way = match typed(self.live.chosen_index("way").unwrap_or(1), &self.text("address"), &self.text("mask"), &self.text("gateway"), &self.text("dns")) {
            Ok(w) => w,
            Err(why) => return self.say(why),
        };
        if let Err(why) = check(&self.seen, &card, &way) {
            return self.say(why);
        }
        // as it is already: nothing to do
        let st = self.seen.stanza(&card);
        let has = |a: Ipv4Addr, p: u8| self.seen.addresses(&card).contains(&(a, p));
        let same = st.as_ref().is_some_and(|s| s.auto && s.way.as_ref() == Some(&way))
            && match &way {
                Way::Fixed { address, prefix, .. } => has(*address, *prefix),
                Way::Dhcp => !self.seen.addresses(&card).is_empty(),
            };
        if same {
            return self.say(format!("{card} ตั้งไว้อย่างนี้อยู่แล้ว"));
        }
        // the way out to the internet: asked twice
        let way_out = self.seen.route.as_ref().is_some_and(|r| r.0 == card);
        if way_out && self.confirm.as_deref() != Some(card.as_str()) {
            self.confirm = Some(card.clone());
            self.say(format!("{card} เป็นทางออกอินเทอร์เน็ต เครื่องที่เข้ามาทางนี้อาจหลุด กด ยืนยันบันทึก"));
            self.show();
            return;
        }
        self.confirm = None;
        self.say(format!("กำลังตั้งค่า {card}…"));
        let (tx, rx) = std::sync::mpsc::channel();
        self.job = Some(rx);
        let real = self.real;
        std::thread::spawn(move || {
            let words = if real { ask(&card, &way) } else { format!("ตั้งค่า {card} แล้ว") };
            let _ = tx.send(words);
        });
        self.show();
    }
}

/// phaid sets the card (`net-set`): its answer in Thai.
#[cfg(unix)]
fn ask(card: &str, way: &Way) -> String {
    use phai_json::Value;
    let mut args = vec![("card".to_string(), Value::from(card))];
    match way {
        Way::Dhcp => args.push(("way".into(), Value::from("dhcp"))),
        Way::Fixed { address, prefix, gateway, dns } => {
            args.push(("way".into(), Value::from("fixed")));
            args.push(("address".into(), Value::from(format!("{address}/{prefix}").as_str())));
            if let Some(g) = gateway {
                args.push(("gateway".into(), Value::from(g.to_string().as_str())));
            }
            if !dns.is_empty() {
                args.push(("dns".into(), Value::from(dns.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" ").as_str())));
            }
        }
    }
    match phai_ipc::call_with("net-set", args, Some(Duration::from_secs(60))) {
        Ok(v) => {
            let address = v.get("address").and_then(|a| a.as_str()).unwrap_or("");
            let note = v.get("note").and_then(|n| n.as_str()).unwrap_or("");
            let base = if address.is_empty() { format!("ตั้งค่า {card} แล้ว ยังรอที่อยู่จาก DHCP") } else { format!("ตั้งค่า {card} แล้ว: {address} ใช้ต่อไปทุกครั้งที่เปิดเครื่อง") };
            if note.is_empty() {
                base
            } else {
                format!("{base} ({note})")
            }
        }
        // phaid's refusal carries its Thai after " | "
        Err(e) => {
            let e = e.to_string();
            match e.rsplit_once(" | ") {
                Some((_, th)) => th.to_string(),
                None => format!("ทำไม่สำเร็จ: {e}"),
            }
        }
    }
}

#[cfg(not(unix))]
fn ask(card: &str, _: &Way) -> String {
    format!("ตั้งค่า {card} แล้ว")
}

impl Program for Net {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn one_size(&self) -> bool {
        ONE_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    fn chose(&mut self, id: &str, _index: usize) {
        if id == "cards" {
            self.fill();
        } else {
            self.ways();
        }
        self.advise();
    }

    /// phaid's answer taken; another card or way chosen; the machine looked at every two seconds.
    fn tick(&mut self) -> bool {
        let mut again = false;
        if let Some(rx) = &self.job {
            if let Ok(words) = rx.try_recv() {
                self.job = None;
                self.read_again();
                self.fill();
                self.say(words);
                again = true;
            }
        }
        if self.chosen_card() != self.shown {
            self.fill();
            again = true;
        }
        let way = self.live.chosen_index("way");
        if way != self.shown_way {
            self.shown_way = way;
            self.confirm = None;
            self.ways();
            self.advise();
            self.show();
            again = true;
        }
        #[cfg(unix)]
        if self.real && self.job.is_none() && self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            let s = Seen::read();
            if s != self.seen {
                self.seen = s;
                self.show();
                again = true;
            }
        }
        again
    }

    fn busy(&self) -> bool {
        self.job.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The installed Server's second card: no setting, offered a fixed address in a free network.
    #[test]
    fn the_second_card_is_offered_a_fixed_address() {
        let n = Net::new(Seen::example(), false);
        let r = rows(&n.seen);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].more, "10.0.2.15/24 · อัตโนมัติ (DHCP) · สายต่ออยู่ · ทางออกอินเทอร์เน็ต");
        assert_eq!(r[1].more, "ยังไม่มีที่อยู่ · ยังไม่ได้ตั้ง · สายต่ออยู่");
        assert_eq!(r[2].more, "ยังไม่มีที่อยู่ · ยังไม่ได้ตั้ง · ปิดอยู่");
        assert_eq!(n.chosen_card().as_deref(), Some("eth1"), "a card with a cable and no setting first");
        assert_eq!(n.live.chosen_index("way"), Some(1));
        assert_eq!((n.text("address"), n.text("mask")), ("192.168.1.1".into(), "255.255.255.0".into()));
        assert!(!n.live.off.contains("address"));
        assert_eq!(state_words(&n.seen), "3 การ์ด · ต่อออกอินเทอร์เน็ตทาง eth0 ผ่าน 10.0.2.2");
    }

    #[test]
    fn what_is_typed_is_checked() {
        let s = Seen::example();
        assert_eq!(typed(1, "192.168.50.1", "", "", "").unwrap(), Way::Fixed { address: Ipv4Addr::new(192, 168, 50, 1), prefix: 24, gateway: None, dns: vec![] }, "no /P: /24");
        assert!(typed(1, "192.168.50", "", "", "").unwrap_err().contains("ตัวเลขสี่ชุด"));
        assert!(typed(1, "192.168.50.1/24", "", "router", "").unwrap_err().contains("Gateway"));
        assert_eq!(typed(0, "junk", "", "junk", "").unwrap(), Way::Dhcp);
        assert!(check(&s, "eth1", &typed(1, "10.0.2.99/24", "", "", "").unwrap()).unwrap_err().contains("eth0"));
        assert!(check(&s, "eth1", &typed(1, "192.168.50.1/24", "", "", "").unwrap()).is_ok());
        let mut served = s.clone();
        served.dhcp_card = Some("eth1".into());
        assert!(check(&served, "eth1", &Way::Dhcp).unwrap_err().contains("แจกที่อยู่ไผ่"));
        // the suggestion steps over a network in use
        assert_eq!(suggest(&[("eth0".into(), Ipv4Addr::new(192, 168, 1, 20), 24)]), "192.168.2.1/24");
    }

    /// บันทึก: the way out asked twice; the boxes off for DHCP; set as it already is: nothing.
    #[test]
    fn saving() {
        let mut n = Net::new(Seen::example(), false);
        let save = FORM.get("save").unwrap();
        n.clicked(save);
        assert!(n.job.is_some(), "eth1 set");
        while n.busy() {
            n.tick();
        }
        assert_eq!(n.live.text.get("said").map(String::as_str), Some("ตั้งค่า eth1 แล้ว"));
        // eth0, the way out: asked again first
        n.live.lists.get_mut("cards").unwrap().chosen = Some(0);
        n.tick();
        assert_eq!(n.live.chosen_index("way"), Some(0));
        assert!(n.live.off.contains("address"), "DHCP: no address to type");
        n.live.choose("way", Some(1));
        n.tick();
        n.set_box("address", "10.0.2.15/24");
        n.set_box("gateway", "10.0.2.2");
        n.clicked(save);
        assert!(n.job.is_none() && n.confirm.as_deref() == Some("eth0"));
        assert_eq!(n.live.text.get("save").map(String::as_str), Some("ยืนยันบันทึก"));
        n.clicked(save);
        assert!(n.job.is_some());
        // as it already is
        let mut n = Net::new(Seen::example(), false);
        n.live.lists.get_mut("cards").unwrap().chosen = Some(0);
        n.tick();
        n.clicked(save);
        assert!(n.job.is_none());
        assert!(n.live.text.get("said").unwrap().contains("อยู่แล้ว"));
    }

    #[test]
    fn what_is_wrong_is_said_of_its_own_box() {
        let Ok(Way::Fixed { prefix, gateway, dns, .. }) = typed(1, "10.1.2.3", "255.255.0.0", "10.1.0.1", "10.1.0.1, 1.1.1.1 10.1.0.1") else { panic!() };
        assert_eq!((prefix, gateway, dns), (16, Some(Ipv4Addr::new(10, 1, 0, 1)), vec![Ipv4Addr::new(10, 1, 0, 1), Ipv4Addr::new(1, 1, 1, 1)]));
        assert!(typed(1, "10.1.2.3", "255.0.255.0", "", "").unwrap_err().contains("Subnet"));
        assert!(typed(1, "10.1.2.3", "", "", "router").unwrap_err().contains("DNS"));
    }

    /// From DHCP to fixed: the same address, way out and name servers, so nothing is cut. A Server is told, a Desktop is not.
    #[test]
    fn from_dhcp_to_fixed_keeps_what_it_has() {
        let mut n = Net::new(Seen::example(), false);
        n.live.lists.get_mut("cards").unwrap().chosen = Some(0);
        n.chose("cards", 0);
        assert_eq!(n.live.chosen_index("way"), Some(0));
        assert!(n.live.off.contains("address") && n.live.off.contains("dns"));
        assert!(n.live.text.get("said").is_some_and(|s| s.contains("กำหนด IP เอง")), "a Server on DHCP is told");
        n.live.choose("way", Some(1));
        n.chose("way", 1);
        assert_eq!(BOXES.map(|b| n.text(b)), ["10.0.2.15", "255.255.255.0", "10.0.2.2", "10.0.2.3"]);
        assert!(!n.live.off.contains("mask"));
        assert_eq!(n.live.text.get("said").map(String::as_str), Some(""));
        let desk = Net::new(Seen { server: false, file: String::new(), ..Seen::example() }, false);
        assert_eq!((desk.live.chosen_index("way"), desk.live.text.get("said").map(String::as_str)), (Some(0), Some("")));
    }
}
