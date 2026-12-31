//! The installer window ติดตั้งไผ่ (ด7), its pages out of Phai Studio, in the owner's four steps (2026-12-29): 1 ภาษา
//! (setup_machine.phf, with setup_zone.phf to find the time zone by typing), 2 เครือข่าย (setup_net.phf; on a server
//! setup_address.phf after it), 3 ผู้ใช้
//! (setup_person.phf), 4 ดิสก์ (setup_disk.phf: the disk, and all that was chosen to look over), then
//! setup_progress.phf (installing) and setup_end.phf (installed, already installed, failed), each a form for Phai
//! OS in desktop.css's look, laid out and drawn by phai-surface.
//!
//! Nothing is written on the machine before ล้างดิสก์และติดตั้ง on the last page, so every page before it can be gone
//! back from, and the last page's แก้ไข opens any of them and returns.
//!
//! The installer speaks the language chosen on its first page ([`Setup::lang`]), not the
//! desktop's: each form's words from its `.en.phs` when English. Words in {braces} in a form are
//! filled here (the edition, the machine's name, the disk, the percent). What the pages show comes
//! from [`shell::Setup`], which main.rs keeps and changes; this file turns it into the page's form
//! state and says where each control is (`Ctl`) for main.rs's press, cursor and damage.

use crate::canvas::Rect;
use crate::shell::{self, Caret, Ctl, Setup, FIND_FIELD, ADDRESS_FIELD, CODE_FIELD, MACHINE_FIELD, PASS_FIELD, TYPED_FIELD, ZONES};
use phai_input::Press;
use phai_surface::edit::Edit;
use phai_surface::list::{self, List, Row};
use phai_surface::{EditKey, Form, Live, Painter, Springs};

/// The form of the page the installer is on.
pub fn form(s: &Setup) -> &'static Form<'static> {
    match s.page {
        0 => &crate::setup_disk_ui::FORM,
        6 => &crate::setup_machine_ui::FORM,
        8 => &crate::setup_zone_ui::FORM,
        9 => &crate::setup_net_ui::FORM,
        10 => &crate::setup_address_ui::FORM,
        4 => &crate::setup_person_ui::FORM,
        11 => &crate::setup_two_step_ui::FORM,
        12 => &crate::setup_recovery_ui::FORM,
        1 => &crate::setup_progress_ui::FORM,
        _ => &crate::setup_end_ui::FORM,
    }
}

/// The page's form in the installer's language, with its sheet.
fn blank(s: &Setup) -> Live {
    let lang = if s.lang == 1 { "en" } else { "th" };
    // at its designed size in the middle when the window is larger (the installer filling the screen on
    // the CD: main.rs's `content`, shell::installing_area); the same as before in a window its own size
    let mut live = Live { centred: true, ..Live::default() };
    match s.page {
        0 => {
            live.css = crate::setup_disk_ui::sheet();
            crate::setup_disk_ui::set_language(&mut live, lang);
        }
        6 => {
            live.css = crate::setup_machine_ui::sheet();
            crate::setup_machine_ui::set_language(&mut live, lang);
        }
        8 => {
            live.css = crate::setup_zone_ui::sheet();
            crate::setup_zone_ui::set_language(&mut live, lang);
        }
        9 => {
            live.css = crate::setup_net_ui::sheet();
            crate::setup_net_ui::set_language(&mut live, lang);
        }
        10 => {
            live.css = crate::setup_address_ui::sheet();
            crate::setup_address_ui::set_language(&mut live, lang);
        }
        4 => {
            live.css = crate::setup_person_ui::sheet();
            crate::setup_person_ui::set_language(&mut live, lang);
        }
        11 => {
            live.css = crate::setup_two_step_ui::sheet();
            crate::setup_two_step_ui::set_language(&mut live, lang);
        }
        12 => {
            live.css = crate::setup_recovery_ui::sheet();
            crate::setup_recovery_ui::set_language(&mut live, lang);
        }
        1 => {
            live.css = crate::setup_progress_ui::sheet();
            crate::setup_progress_ui::set_language(&mut live, lang);
        }
        _ => {
            live.css = crate::setup_end_ui::sheet();
            crate::setup_end_ui::set_language(&mut live, lang);
        }
    }
    live
}

/// Control `id`'s words as the form has them in its language, with each {key} put in.
fn fill(f: &Form, live: &mut Live, id: &str, with: &[(&str, &str)]) {
    let Some(c) = f.get(id) else { return };
    let mut t = live.designed(c).to_string();
    for (k, v) in with {
        t = t.replace(k, v);
    }
    live.text.insert(id.into(), t);
}

/// Control `id` shows line `i` of the words the form has for it, with each {key} put in.
fn line(f: &Form, live: &mut Live, id: &str, i: usize, with: &[(&str, &str)]) {
    fill(f, live, id, with);
    let t = live.text.get(id).and_then(|t| t.split('\n').nth(i)).unwrap_or("").to_string();
    live.text.insert(id.into(), t);
}

/// The steps along the top: those done have a tick (the form's picture) in place of their number.
fn steps(f: &Form, live: &mut Live, now: usize) {
    for k in 1..now {
        let id = format!("step{k}");
        if let Some(c) = f.get(&id) {
            let t = live.designed(c).trim_start_matches(|c: char| c.is_ascii_digit()).trim_start().to_string();
            live.text.insert(id, t);
        }
    }
}

/// Zone `i`'s country and cities in the installer's language.
fn zone_name(s: &Setup, i: usize) -> &'static str {
    let (_, th, en) = ZONES[i.min(ZONES.len() - 1)];
    if s.lang == 1 { en } else { th }
}

/// The time there now, "06:45"; None when the CD's tzdata has not got it.
fn zone_time(s: &Setup, i: usize) -> Option<String> {
    let at = (s.now + i64::from((*s.zone_offsets.get(i)?)?)).rem_euclid(86400);
    Some(format!("{:02}:{:02}", at / 3600, at / 60 % 60))
}

/// How far zone `i` is from Greenwich now, summer time with it, "GMT+7", "GMT+5:45": what its time beside it goes by.
fn zone_gmt(s: &Setup, i: usize) -> Option<String> {
    let min = (*s.zone_offsets.get(i)?)? / 60;
    let (sign, h, m) = (if min < 0 { '-' } else { '+' }, min.abs() / 60, min.abs() % 60);
    Some(match (h, m) {
        (0, 0) => "GMT".into(),
        (_, 0) => format!("GMT{sign}{h}"),
        _ => format!("GMT{sign}{h}:{m:02}"),
    })
}

/// The zones what is typed finds, by country or city, Thai or English, or the tz database's own name, those that begin
/// with it first; all when nothing is. Or by the time from Greenwich: "gmt+7", "+7".
pub fn zones_found(s: &Setup) -> Vec<usize> {
    let find = s.zone_find.trim().to_lowercase();
    let gmt = find.replace(' ', "");
    let gmt = gmt.strip_prefix("gmt").or(gmt.strip_prefix("utc")).unwrap_or(&gmt);
    if gmt.len() > 1 && gmt.starts_with(['+', '-']) {
        return (0..ZONES.len()).filter(|&i| zone_gmt(s, i).is_some_and(|z| &z[3..] == gmt)).collect();
    }
    let mut found: Vec<usize> = (0..ZONES.len())
        .filter(|&i| {
            let (tz, th, en) = ZONES[i];
            find.split_whitespace().all(|w| th.contains(w) || en.to_lowercase().contains(w) || tz.to_lowercase().replace('_', " ").contains(w))
        })
        .collect();
    found.sort_by_key(|&i| !(ZONES[i].1.starts_with(&find) || ZONES[i].2.to_lowercase().starts_with(&find)));
    found
}

/// The zone lit in the list: the one picked while it is among those found, else the first of them.
fn zone_lit(s: &Setup, found: &[usize]) -> Option<usize> {
    found.iter().position(|&i| i == s.zone_pick).or((!found.is_empty()).then_some(0))
}

/// What the network page's main button is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetWay {
    /// Wi-Fi is off, and no cable.
    Power,
    /// A network can be joined: one chosen, or still to be chosen.
    Join,
    /// Connected, or nothing here to connect to.
    Next,
}

pub fn net_way(s: &Setup) -> NetWay {
    let online = s.cable == Some(true) || s.wifi.nets.iter().any(|n| n.connected);
    match s.wifi.chosen_net() {
        Some(n) if !n.connected && s.wifi.on != Some(false) => NetWay::Join,
        _ if online => NetWay::Next,
        _ if s.wifi.on == Some(false) => NetWay::Power,
        _ if !s.wifi.nets.is_empty() => NetWay::Join,
        _ => NetWay::Next,
    }
}

/// What is known of the network now. Nobody's network is chosen for the person, but the one connected; the one they
/// chose stays though a look around misses it once, so a password being typed is not lost. True when what ต่อแล้วไปต่อ
/// asked for is there: the next page has come.
pub fn net_seen(s: &mut Setup, cable: Option<bool>, on: Option<bool>, mut nets: Vec<crate::login_wifi::Net>, note: String, busy: bool) -> bool {
    s.cable = cable;
    if s.net_picked && on != Some(false) {
        if let Some(mine) = s.wifi.chosen_net().filter(|m| !nets.iter().any(|n| n.id == m.id)) {
            nets.push(crate::login_wifi::Net { connected: false, ..mine.clone() });
        }
    }
    (s.wifi.on, s.wifi.nets, s.wifi.note, s.wifi.busy) = (on, nets, note, busy);
    if !s.net_picked || s.wifi.chosen_net().is_none() {
        s.net_picked = false;
        let joined = s.wifi.nets.iter().find(|n| n.connected).map(|n| n.id.clone());
        if joined != s.wifi.chosen {
            s.wifi.chosen = joined;
            s.wifi.forget_typed();
        }
    }
    s.net_top = s.net_top.min(s.wifi.nets.len());
    if !s.net_going || busy {
        return false;
    }
    s.net_going = false;
    let there = s.page == 9 && s.wifi.chosen_net().is_some_and(|n| n.connected);
    if there {
        onward(s);
    }
    there
}

/// What the card in use has now, for a server's page of its address.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OnCard {
    pub card: String,
    pub wireless: bool,
    /// IP, subnet, gateway, DNS.
    pub boxes: [String; 4],
}

/// The card in use and what it has: the one of the default route, else the first with a cable or a network on it. `routes` is
/// /proc/net/route, `addrs` what `ip -4 -o addr` says, `resolv` /etc/resolv.conf.
pub fn on_card(cards: &[phai_sys::ifaces::Card], routes: &str, addrs: &str, resolv: &str) -> OnCard {
    use phai_sys::ifaces;
    let hex = |s: &str| u32::from_str_radix(s, 16).ok().map(|v| std::net::Ipv4Addr::from(v.to_le_bytes()));
    let out = routes
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            let whole = f.get(1) == Some(&"00000000") && f.get(7) == Some(&"00000000");
            let gateway = hex(f.get(2)?).filter(|g| !g.is_unspecified())?;
            whole.then(|| (f.get(6).and_then(|m| m.parse::<u32>().ok()).unwrap_or(0), f[0].to_string(), gateway))
        })
        .min_by_key(|r| r.0);
    let real = |c: &&ifaces::Card| c.device && c.link == Some(true);
    let card = out.as_ref().and_then(|o| cards.iter().find(|c| c.name == o.1)).or_else(|| cards.iter().find(real));
    let Some(card) = card else { return OnCard::default() };
    let at = addrs.lines().find_map(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let i = f.iter().position(|w| *w == "inet")?;
        (f.get(1)?.trim_end_matches(':') == card.name).then(|| ifaces::parse_cidr(f.get(i + 1)?)).flatten()
    });
    let mut seen = OnCard { card: card.name.clone(), wireless: card.wireless, ..OnCard::default() };
    if let Some((a, p)) = at {
        (seen.boxes[0], seen.boxes[1]) = (a.to_string(), ifaces::mask_words(p));
    }
    if let Some((_, _, g)) = out.filter(|o| o.1 == card.name) {
        seen.boxes[2] = g.to_string();
        seen.boxes[3] = ifaces::name_servers(resolv).iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" ");
    }
    seen
}

/// The boxes of a server's address filled with what the network gives now, until a person types in them; another card is
/// begun anew.
pub fn address_seen(s: &mut Setup, seen: OnCard) {
    let a = &mut s.address;
    if a.busy {
        return;
    }
    if a.card != seen.card {
        *a = shell::Address { card: seen.card, wireless: seen.wireless, auto: a.auto, ..Default::default() };
    }
    if !a.own && a.boxes != seen.boxes {
        a.boxes = seen.boxes;
        s.carets[ADDRESS_FIELD..].fill(None);
    }
}

/// What the page of a server's address asks for: the card, `net-set`'s way, address/prefix, gateway and name servers. None:
/// what is wrong is said on the page, the keyboard in its box.
pub fn address_asked(s: &mut Setup) -> Option<Vec<(&'static str, String)>> {
    use phai_sys::ifaces::{self, Way, Wrong};
    if s.address.busy {
        return None;
    }
    let card = s.address.card.clone();
    if s.address.auto {
        return Some(vec![("card", card), ("way", "dhcp".into())]);
    }
    let [a, m, g, d] = &s.address.boxes;
    let wrong = match ifaces::typed(a, m, g, d) {
        Ok(way) => match (ifaces::check(&card, &way, &[]), way) {
            (Ok(()), Way::Fixed { address, prefix, gateway, dns }) => {
                let dns: Vec<String> = dns.iter().map(|d| d.to_string()).collect();
                return Some(vec![("card", card), ("way", "fixed".into()), ("address", format!("{address}/{prefix}")), ("gateway", gateway.map(|g| g.to_string()).unwrap_or_default()), ("dns", dns.join(" "))]);
            }
            (Err(why), _) => (0, if s.lang == 1 { "This address cannot be used with that subnet and gateway".into() } else { why }),
            _ => return None,
        },
        Err(w) => {
            let (field, th, en) = match w {
                Wrong::Address => (0, "IP เขียนเป็นตัวเลขสี่ชุด เช่น 192.168.1.10", "An IP is four numbers, e.g. 192.168.1.10"),
                Wrong::Mask => (1, "Subnet เขียนแบบ 255.255.255.0", "A subnet is like 255.255.255.0"),
                Wrong::Gateway => (2, "Gateway เขียนเป็นตัวเลขสี่ชุด หรือว่างไว้", "A gateway is four numbers, or nothing"),
                Wrong::Dns => (3, "DNS เขียนเป็นตัวเลขสี่ชุด คั่นด้วยเว้นวรรค", "Name servers are four numbers each, with spaces between"),
            };
            (field, s.say(th, en).to_string())
        }
    };
    (s.address.field, s.note) = wrong;
    None
}

/// The card's answer: on to the next page, or why not (`refused (English) | Thai`, or one line).
pub fn address_answered(s: &mut Setup, answer: Result<(), String>) {
    s.address.busy = false;
    match answer {
        Ok(()) => {
            let a = &mut s.address;
            a.set = (!a.auto).then(|| a.boxes[0].trim().split('/').next().unwrap_or("").to_string());
            // the machine has it now: what is seen of the network is this
            a.own = !a.auto;
            if s.page == 10 {
                onward(s);
            }
        }
        Err(why) => {
            let (en, th) = why.split_once(" | ").unwrap_or((&why, &why));
            let en = en.trim_start_matches("refused (").trim_end_matches(')');
            s.note = if s.lang == 1 { en.to_string() } else { th.to_string() };
        }
    }
}

/// The list of networks: the cable first, when the machine has one.
fn net_list(s: &Setup) -> List {
    let cable = s.cable.map(|there| {
        let (th, en) = if there { ("ต่ออยู่ ใช้ได้เลย", "Connected: ready to use") } else { ("ยังไม่ได้เสียบสาย", "No cable is in") };
        Row::new("cable", s.say("สาย LAN", "Cable (LAN)")).more(s.say(th, en)).icon(if there { "ok" } else { "network" })
    });
    let nets = s.wifi.nets.iter().map(|n| Row::new(&n.id, &n.name).more(&n.words).icon(if n.connected { "ok" } else if n.locked { "key" } else { "wifi" }));
    let mut l = List::new(cable.into_iter().chain(nets).collect());
    let skip = usize::from(s.cable.is_some());
    l.chosen = s.wifi.nets.iter().position(|n| Some(&n.id) == s.wifi.chosen.as_ref()).map(|i| i + skip).or((s.cable == Some(true)).then_some(0));
    l.top = s.net_top;
    l
}

/// A disk as the list shows it, from "/dev/sda · 21.5 GB · MODEL": what it is, where, and its size at the right.
fn disk_row(s: &Setup, dev: &str, shown: &str) -> Row {
    let mut parts = shown.split(" · ");
    let (at, size) = (parts.next().unwrap_or(dev), parts.next().unwrap_or(""));
    let what = parts.collect::<Vec<_>>().join(" · ");
    let words = if what.is_empty() { format!("{} · {at}", s.say("ดิสก์", "Disk")) } else { format!("{what} · {at}") };
    Row::new(dev, words).icon("disk").cells([size])
}

/// The list on the page, by its control's id.
fn list_of(s: &Setup) -> Option<(&'static str, List)> {
    Some(match s.page {
        0 => {
            let mut l = List::new(s.disks.iter().map(|(dev, shown)| disk_row(s, dev, shown)).collect());
            (l.chosen, l.top) = (s.chosen, s.disk_top);
            ("disks", l)
        }
        8 => {
            let found = zones_found(s);
            let mut l = List::new(found.iter().map(|&i| Row::new(ZONES[i].0, zone_name(s, i)).cells(zone_gmt(s, i).into_iter().chain(zone_time(s, i)))).collect());
            (l.chosen, l.top) = (zone_lit(s, &found), s.zone_top);
            ("zones", l)
        }
        9 => ("nets", net_list(s)),
        _ => return None,
    })
}

/// The page's list moved by `f` in the window's inside `r`; where it stands now is kept.
fn move_list(r: Rect, s: &mut Setup, f: impl FnOnce(phai_surface::Rect, &mut List)) {
    let Some((id, mut l)) = list_of(s) else { return };
    let Some(place) = place_of(r, s, id) else { return };
    f(place, &mut l);
    match s.page {
        0 => s.disk_top = l.top,
        8 => s.zone_top = l.top,
        _ => s.net_top = l.top,
    }
}

fn place_of(r: Rect, s: &Setup, id: &str) -> Option<phai_surface::Rect> {
    let f = form(s);
    let i = f.controls.iter().position(|c| c.id == id)?;
    Some(f.layout_live(shell::to_surface(r), &live(s))[i])
}

/// The wheel over the page.
pub fn scroll(r: Rect, s: &mut Setup, lines: i32) {
    move_list(r, s, |r, l| list::scroll_in(r, l, lines));
}

/// The edition being installed, as the pages name it: its Thai name in Thai, its English one in
/// English (the owner, 2026-12-10: Thai first).
fn edition(s: &Setup) -> &'static str {
    match (shell::server(), s.lang == 1) {
        (true, false) => "เซิร์ฟเวอร์ไผ่",
        (true, true) => "Phai Server",
        (false, false) => "เดสก์ท็อปไผ่",
        (false, true) => "Phai Desktop",
    }
}

/// The title's second line, or what is wrong in its place (in amber).
fn line_or_note(live: &mut Live, s: &Setup) {
    if s.note.is_empty() {
        live.hidden.insert("note".into());
    } else {
        live.hidden.insert("line".into());
        live.text.insert("note".into(), s.note.clone());
    }
}

/// Hides every control of `f` but those named in `shown`.
fn only(f: &Form, live: &mut Live, shown: &[&str]) {
    for c in f.controls {
        if !shown.contains(&c.id) {
            live.hidden.insert(c.id.into());
        }
    }
}

/// The form's state for the installer's page in `s`.
pub fn live(s: &Setup) -> Live {
    let f = form(s);
    let mut live = blank(s);
    match s.page {
        0 => {
            steps(f, &mut live, 4);
            fill(f, &mut live, "title", &[("{edition}", edition(s))]);
            line_or_note(&mut live, s);
            let country = zone_name(s, s.zone).split(" · ").next().unwrap_or("");
            fill(f, &mut live, "sum_lang", &[("{zone}", country)]);
            let joined = s.wifi.nets.iter().find(|n| n.connected);
            let how = if joined.is_some() { 2 } else { usize::from(s.cable == Some(true)) };
            line(f, &mut live, "sum_net", how, &[("{name}", joined.map_or("", |n| &n.name))]);
            if let (Some(a), Some(t)) = (&s.address.set, live.text.get_mut("sum_net")) {
                *t = format!("{t} · IP {a}");
            }
            fill(f, &mut live, "sum_who", &[("{login}", &s.login), ("{machine}", &s.machine)]);
            let ready = s.chosen.is_some_and(|i| i < s.disks.len());
            if !ready {
                live.off.insert("start".into());
            }
            live.focus = Some(if s.on_start && ready { "start" } else { "disks" }.into());
        }
        6 => {
            line_or_note(&mut live, s);
            live.checked.insert(if s.lang == 1 { "lang_en" } else { "lang_th" }.into());
            let mut place = zone_name(s, s.zone).to_string();
            if let Some(t) = zone_time(s, s.zone) {
                place = format!("{place} · {} {t}", s.say("ตอนนี้", "now"));
            }
            live.text.insert("zone_name".into(), place);
            line(f, &mut live, "keys_name", usize::from(s.thai_layout == 1), &[]);
            // the desktop is tried from the first step, not in the middle of looking over
            if !s.try_first || s.summing {
                live.hidden.insert("try_first".into());
            }
        }
        8 => {
            line_or_note(&mut live, s);
            live.edits.insert("find".into(), edit_of(s, FIND_FIELD));
            live.focus = Some("find".into());
            if zones_found(s).is_empty() {
                live.off.insert("use_zone".into());
            }
        }
        9 => {
            steps(f, &mut live, 2);
            line_or_note(&mut live, s);
            let way = net_way(s);
            for (id, w) in [("power", NetWay::Power), ("join", NetWay::Join), ("next", NetWay::Next)] {
                if w != way {
                    live.hidden.insert(id.into());
                }
            }
            if way == NetWay::Next {
                live.hidden.insert("skip".into());
            }
            if way == NetWay::Join && !s.wifi.can_join() {
                live.off.insert("join".into());
            }
            if s.wifi.busy {
                live.off.extend(["power", "scan"].map(String::from));
            }
            if s.wifi.on != Some(true) {
                live.hidden.insert("scan".into());
            }
            live.text.insert("said".into(), s.wifi.note.clone());
            if s.wifi.asks() {
                live.edits.insert("pass".into(), edit_of(s, PASS_FIELD));
                live.focus = Some("pass".into());
                live.checked.insert("pass_label".into());
                if s.show {
                    live.shown.insert("pass".into());
                }
            } else {
                live.hidden.extend(["pass", "pass_label"].map(String::from));
                live.focus = Some("nets".into());
            }
        }
        10 => {
            steps(f, &mut live, 2);
            line_or_note(&mut live, s);
            live.checked.insert(if s.address.auto { "auto" } else { "fixed" }.into());
            for (i, id) in ADDRESS_IDS.iter().enumerate() {
                live.edits.insert((*id).into(), edit_of(s, ADDRESS_FIELD + i));
                if s.address.busy {
                    live.off.insert((*id).into());
                }
                // from DHCP there is nothing to type: what it gave is in the line below
                if s.address.auto {
                    live.hidden.extend([id.to_string(), format!("{id}_label")]);
                }
            }
            if !s.address.auto {
                let field = s.address.field.min(ADDRESS_IDS.len() - 1);
                live.focus = Some(ADDRESS_IDS[field].into());
                live.checked.insert(format!("{}_label", ADDRESS_IDS[field]));
            }
            let kind = if s.address.wireless { s.say(" Wi-Fi", "Wi-Fi") } else { s.say("สาย LAN", "the cable (LAN)") };
            fill(f, &mut live, "card", &[("{card}", kind)]);
            if let (true, Some(t)) = (s.address.auto && !s.address.own && !s.address.boxes[0].is_empty(), live.text.get_mut("card")) {
                *t = format!("{t} · {} {}", s.say("ตอนนี้ได้", "now it has"), s.address.boxes[0]);
            }
            if s.address.busy {
                live.off.extend(["fixed", "auto", "back", "next"].map(String::from));
                live.text.insert("said".into(), s.say("กำลังตั้งที่อยู่และดูว่าไม่ซ้ำกับเครื่องอื่น…", "Setting the address, and asking whether another machine has it…").into());
            }
        }
        4 => {
            steps(f, &mut live, 3);
            line_or_note(&mut live, s);
            for (f, id) in PERSON_IDS.iter().enumerate() {
                live.edits.insert((*id).into(), edit_of(s, f));
            }
            // the field typed in, and its label brighter (label.dim:checked)
            let field = s.field.min(PERSON_IDS.len() - 1);
            live.focus = Some(PERSON_IDS[field].into());
            live.checked.insert(format!("{}_label", PERSON_IDS[field]));
            if s.show {
                live.shown.insert("password".into());
                live.shown.insert("again".into());
            }
            if s.person_problem().is_some() || s.machine_problem().is_some() {
                live.off.insert("next".into());
            }
        }
        11 => {
            steps(f, &mut live, 3);
            // a server is used by nobody without the phone; the desktop may leave it for later
            let may = usize::from(!shell::server());
            line(f, &mut live, "must_line", may, &[]);
            line(f, &mut live, "must_note", may, &[]);
            if may == 0 {
                live.hidden.insert("skip".into());
            }
            s.second.show(&mut live);
            live.text.insert("secret".into(), phai_second::grouped(&s.second.secret));
            live.text.insert("said".into(), s.note.clone());
            live.edits.insert("code".into(), edit_of(s, CODE_FIELD));
            live.focus = Some("code".into());
            // the clock found wrong: the button puts it right
            line(f, &mut live, "next", usize::from(s.second.drift.is_some()), &[]);
            if s.second.drift.is_none() && s.second.code.chars().filter(char::is_ascii_digit).count() != 6 {
                live.off.insert("next".into());
            }
        }
        12 => {
            steps(f, &mut live, 3);
            let asking = s.second.asking;
            line(f, &mut live, "next", usize::from(asking), &[]);
            fill(f, &mut live, "ask", &[("{n}", &(s.second.ask + 1).to_string())]);
            for i in 0..phai_second::spare::MANY {
                live.text.insert(format!("c{}", i + 1), s.second.codes.get(i).cloned().unwrap_or_default());
                if asking {
                    live.hidden.extend([format!("c{}", i + 1), format!("n{}", i + 1)]);
                }
            }
            if asking {
                live.hidden.extend(["paper", "once"].map(String::from));
                live.text.insert("said".into(), s.note.clone());
                live.edits.insert("typed".into(), edit_of(s, TYPED_FIELD));
                live.focus = Some("typed".into());
                if phai_second::spare::plain(&s.second.typed).is_none() {
                    live.off.insert("next".into());
                }
            } else {
                live.hidden.extend(["ask", "ask_note", "typed", "said"].map(String::from));
            }
        }
        1 => {
            let k = if s.fill > 0.0 {
                s.fill
            } else if s.total > 0 {
                s.done as f32 / s.total as f32
            } else {
                0.0
            };
            let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 0.0 };
            fill(f, &mut live, "pct", &[("{pct}", &((k * 100.0).round() as i32).to_string())]);
            live.text.insert("step".into(), s.step.clone());
            live.value.insert("bar".into(), k);
            live.phase = s.phase;
            // the part of four and its name in the installer's language (hidden until phai-install says one)
            let (p, of) = s.part;
            if p >= 1 && p <= of {
                let name = phai_install::install::PARTS.iter().find(|(en, _)| *en == s.part_name).map(|(en, th)| if s.lang == 1 { *en } else { *th }).unwrap_or(s.part_name.as_str());
                fill(f, &mut live, "steps", &[("{part}", &p.to_string()), ("{parts}", &of.to_string()), ("{name}", name)]);
            } else {
                live.hidden.insert("steps".into());
            }
            // what is being installed: a package, a package's work, one of Phai's programs, or nothing
            let own = s.doing_own && matches!(&s.doing, Some((_, of, _)) if *of > 0);
            if !own {
                live.hidden.insert("doing_own".into());
            }
            match &s.doing {
                Some((n, of, name)) if own => {
                    fill(f, &mut live, "doing_own", &[("{n}", &n.to_string()), ("{total}", &of.to_string()), ("{name}", name)]);
                    live.hidden.insert("doing".into());
                    live.hidden.insert("doing_after".into());
                }
                Some((n, of, name)) if *of > 0 => {
                    fill(f, &mut live, "doing", &[("{n}", &n.to_string()), ("{total}", &of.to_string()), ("{name}", name)]);
                    live.hidden.insert("doing_after".into());
                }
                Some((_, _, name)) => {
                    fill(f, &mut live, "doing_after", &[("{name}", name)]);
                    live.hidden.insert("doing".into());
                }
                None => {
                    live.hidden.insert("doing".into());
                    live.hidden.insert("doing_after".into());
                }
            }
        }
        2 => {
            only(f, &mut live, &["ok", "done", "take_out", "then", "restart", "logo"]);
            fill(f, &mut live, "then", &[("{edition}", edition(s))]);
        }
        5 => {
            only(f, &mut live, &["ok", "already", "already_on", "press_restart", "over", "keep_line", "keep_note", "reinstall", "keep", "restart", "logo"]);
            if !s.can_keep {
                live.hidden.extend(["keep_line", "keep_note", "keep"].map(String::from));
            }
            fill(f, &mut live, "already", &[("{edition}", edition(s))]);
            fill(f, &mut live, "already_on", &[("{disk}", s.installed_on.as_deref().unwrap_or(""))]);
        }
        _ => {
            // what went wrong: its last five lines
            let last: Vec<&String> = s.error.iter().rev().take(5).rev().collect();
            let mut shown = vec!["error", "failed", "failed_line", "again", "logo"];
            let ids = ["error0", "error1", "error2", "error3", "error4"];
            for (id, l) in ids.iter().zip(&last) {
                live.text.insert((*id).into(), (*l).clone());
                shown.push(id);
            }
            only(f, &mut live, &shown);
        }
    }
    if let Some((id, l)) = list_of(s) {
        live.lists.insert(id.into(), l);
    }
    if s.alone {
        // no installer's steps over them
        for id in ["step1", "step2", "step3", "step4", "tick1", "tick2", "step_now"] {
            live.hidden.insert(id.into());
        }
    }
    live
}

/// What a press did to the installer's pages ([`go`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Went {
    /// Done here (a page changed, or a choice made), or nothing to do on this page.
    Done,
    /// Not a page's move: main.rs does it (try, start, restart after installing, Wi-Fi, the eye...).
    Main,
}

fn turn(s: &mut Setup, page: u8) {
    s.page = page;
    s.note.clear();
    (s.show, s.on_start, s.net_going) = (false, false, false);
    // a Wi-Fi password typed and not used does not wait behind another page
    s.wifi.forget_typed();
}

/// A server on a network: its address is asked after it.
fn addressed(s: &Setup) -> bool {
    shell::server() && !s.address.card.is_empty()
}

/// The second key's two pages alone, for `login` of the machine called `machine` (the login page of a server whose admin has none yet).
pub fn alone(login: &str, machine: &str, lang: u8) -> Setup {
    let mut s = Setup { alone: true, page: 4, login: login.into(), machine: machine.into(), lang, ..Setup::default() };
    onward(&mut s);
    s
}

/// From a page of the four to the one after it; to the disk's when it was opened by แก้ไข there.
fn onward(s: &mut Setup) {
    if s.page == 4 {
        // the second key after the person, made for them (another login, another key)
        let mut rnd = [0u8; 128];
        if let Err(e) = phai_sys::random::fill(&mut rnd) {
            s.note = format!("{} ({e})", s.say("อ่านค่าสุ่มของเครื่องไม่ได้", "No random numbers from the computer"));
            return;
        }
        let issuer = if shell::server() { "เซิร์ฟเวอร์ไผ่" } else { "ไผ่" };
        let (login, machine) = (s.login.clone(), s.machine.clone());
        s.second.begin(&login, &machine, issuer, &rnd);
    }
    let to = match s.page {
        12 if s.alone => 0,
        // ไว้ทีหลัง is asked again when the person's page is gone through again, but not when it was only opened by แก้ไข
        4 if !(s.second.done() || s.second.later && s.summing) => 11,
        11 if !s.second.later => 12,
        _ if s.summing && !(s.page == 9 && addressed(s)) => 0,
        6 if s.installed_on.is_some() => 5,
        6 | 5 => 9,
        // a server's address, when it is on a network
        9 if addressed(s) => 10,
        9 | 10 => 4,
        _ => 0,
    };
    if to == 4 {
        s.field = 0;
    }
    s.summing &= to != 0;
    turn(s, to);
}

/// The installer's pages in the owner's order (2026-12-29): the language (6, its time zones 8), Phai already
/// installed (5) when it is, the network (9), the person (4), the disk with all of it to look over (0). Back goes the same
/// way; แก้ไข on the last page opens one of them, and from there on or back returns to it. Installing (1) and its end
/// take none of these.
pub fn go(s: &mut Setup, ctl: Ctl) -> Went {
    let page = s.page;
    match ctl {
        Ctl::Lang(l) if page == 6 => {
            s.lang = l.min(1);
            s.note.clear();
        }
        Ctl::Zones if page == 6 => {
            (s.zone_pick, s.zone_top) = (s.zone, s.zone.saturating_sub(2));
            s.zone_find.clear();
            s.carets[FIND_FIELD] = None;
            turn(s, 8);
        }
        Ctl::Zone(i) if page == 8 && i < ZONES.len() => s.zone_pick = i,
        Ctl::UseZone if page == 8 => {
            let found = zones_found(s);
            if let Some(i) = zone_lit(s, &found) {
                s.zone = found[i];
                turn(s, 6);
            }
        }
        Ctl::Next if matches!(page, 6 | 9) => onward(s),
        Ctl::Next if page == 4 => match s.person_problem().or(s.machine_problem().map(|why| (MACHINE_FIELD, why))) {
            Some((field, why)) => (s.field, s.note) = (field, why.into()),
            None => onward(s),
        },
        Ctl::Next if page == 11 && s.second.drift.is_none() => {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            s.carets[CODE_FIELD] = None;
            match s.second.confirm(now, s.lang == 1) {
                Ok(()) => {
                    (s.second.later, s.second.asking) = (false, false);
                    onward(s);
                }
                Err(why) => s.note = why,
            }
        }
        // the clock put right by main.rs
        Ctl::Next if page == 11 => return Went::Main,
        Ctl::Next if page == 12 && !s.second.asking => {
            s.second.asking = true;
            s.note.clear();
        }
        Ctl::Next if page == 12 => {
            if s.second.typed_back() {
                onward(s);
            } else {
                s.note = if s.lang == 1 { format!("Not code {}: look at your paper and type it again", s.second.ask + 1) } else { format!("ไม่ตรงกับชุดที่ {} ดูในกระดาษแล้วพิมพ์อีกครั้ง", s.second.ask + 1) };
            }
        }
        // the desktop's alone: a server is used by nobody without it
        Ctl::Skip if page == 11 && !shell::server() => {
            s.second.later = true;
            onward(s);
        }
        Ctl::Skip if page == 9 => onward(s),
        Ctl::Reinstall if page == 5 => onward(s),
        Ctl::Net(i) if page == 9 => {
            let first = usize::from(s.cable.is_some());
            match i.checked_sub(first) {
                Some(n) if n < s.wifi.nets.len() => {
                    s.wifi.choose(n);
                    (s.net_picked, s.carets[PASS_FIELD]) = (true, None);
                }
                // the cable: no Wi-Fi network then
                None => {
                    (s.wifi.chosen, s.net_picked) = (None, false);
                    s.wifi.forget_typed();
                }
                _ => {}
            }
        }
        Ctl::Auto(on) if page == 10 && !s.address.busy => {
            s.address.auto = on;
            s.note.clear();
        }
        // asked of the card first (main.rs), and then on
        Ctl::Next if page == 10 => return Went::Main,
        Ctl::Back if s.address.busy => {}
        Ctl::Disk(i) if page == 0 && i < s.disks.len() => (s.chosen, s.on_start) = (Some(i), false),
        Ctl::Edit(k) if page == 0 && k < 3 => {
            s.summing = true;
            s.field = 0;
            turn(s, [6, 9, 4][usize::from(k)]);
        }
        Ctl::Back => match page {
            8 => turn(s, 6),
            10 => turn(s, 9),
            // the codes shown again
            12 if s.second.asking => {
                s.second.asking = false;
                s.note.clear();
            }
            11 | 12 => {
                s.field = 0;
                turn(s, 4);
            }
            _ if s.summing => {
                s.summing = false;
                turn(s, 0);
            }
            9 => turn(s, if s.installed_on.is_some() { 5 } else { 6 }),
            4 => turn(s, if addressed(s) { 10 } else { 9 }),
            0 => {
                s.field = 0;
                turn(s, 4);
            }
            _ => {}
        },
        Ctl::Lang(_) | Ctl::Zones | Ctl::Zone(_) | Ctl::UseZone | Ctl::Next | Ctl::Skip | Ctl::Reinstall | Ctl::Net(_) | Ctl::Disk(_) | Ctl::Edit(_) | Ctl::Auto(_) => {}
        _ => return Went::Main,
    }
    Went::Done
}

/// The ids of the person's page's fields, in `Setup::field`'s order: the machine's name last
/// ([`MACHINE_FIELD`]).
const PERSON_IDS: [&str; 5] = ["name", "login", "password", "again", "machine"];
/// The boxes of a server's address, in `Address::boxes`' order.
const ADDRESS_IDS: [&str; 4] = ["address", "mask", "gateway", "dns"];

/// The box the keyboard is in, when the page has one.
fn field_of(s: &Setup) -> Option<(usize, &'static str)> {
    match s.page {
        4 => {
            let f = s.field.min(PERSON_IDS.len() - 1);
            Some((f, PERSON_IDS[f]))
        }
        8 => Some((FIND_FIELD, "find")),
        9 if s.wifi.asks() => Some((PASS_FIELD, "pass")),
        11 => Some((CODE_FIELD, "code")),
        12 if s.second.asking => Some((TYPED_FIELD, "typed")),
        10 if !s.address.auto && !s.address.busy => {
            let f = s.address.field.min(ADDRESS_IDS.len() - 1);
            Some((ADDRESS_FIELD + f, ADDRESS_IDS[f]))
        }
        _ => None,
    }
}

/// The login a name in English letters gives: its first word. A Thai name gives none: how it is spelt is the person's.
fn login_from(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or("");
    let ok = first.is_ascii() && first.starts_with(|c: char| c.is_ascii_alphabetic());
    if !ok {
        return String::new();
    }
    first.chars().filter_map(|c| takes(1, c)).take(most(1)).collect()
}

/// The machine's name after the person's login, as two machines of an office must not have one name.
fn machine_from(login: &str) -> String {
    let l = login.replace('_', "-");
    let l = l.trim_matches('-');
    if l.is_empty() { "phai-desktop".into() } else { format!("{l}-phai") }
}

/// Field `f` typed in: what follows from it is filled in, until the person types that themselves. A Server's name is not
/// its person's.
fn follow(s: &mut Setup, f: usize) {
    match f {
        1 => s.own_login = !s.login.is_empty(),
        MACHINE_FIELD => s.own_machine = !s.machine.is_empty(),
        FIND_FIELD => s.zone_top = 0,
        // another code: what was found of the clock no longer stands
        CODE_FIELD => s.second.drift = None,
        TYPED_FIELD => {}
        ADDRESS_FIELD.. => s.address.own = true,
        _ => {}
    }
    if f == 0 && !s.own_login {
        s.login = login_from(&s.full_name);
        s.carets[1] = None;
    }
    if f <= 1 && !s.own_machine && !shell::server() {
        s.machine = machine_from(&s.login);
        s.carets[MACHINE_FIELD] = None;
    }
}

/// Field `f`'s box as Studio's text box has it: its words, with the caret and the choice where
/// they were left; at the end when none was kept or it no longer stands on the words (a name
/// changed by the program, or shortened).
pub fn edit_of(s: &Setup, f: usize) -> Edit {
    let text = s.field_str(f);
    let mut e = Edit::new(text);
    let on = |i: usize| i <= text.len() && text.is_char_boundary(i);
    if let Some(c) = s.carets.get(f).copied().flatten() {
        if on(c.at) && c.anchor.is_none_or(on) && on(c.top) {
            (e.caret, e.anchor, e.top) = (c.at, c.anchor, c.top);
        }
    }
    e
}

/// Box `e` kept as field `f`: its words and its caret.
fn keep(s: &mut Setup, f: usize, e: &Edit) {
    let t = s.field_text(f);
    if *t != e.text {
        t.clone_from(&e.text);
        s.note.clear();
        follow(s, f);
    }
    if let Some(c) = s.carets.get_mut(f) {
        *c = Some(Caret { at: e.caret, anchor: e.anchor, top: e.top });
    }
}

/// The letter field `f` keeps for `c` typed (a name's letters made small), None when it takes no
/// such letter: the login name a-z 0-9 - _, the machine's name a-z 0-9 - (RFC 1123), the others
/// any letter that is not a control.
pub fn takes(f: usize, c: char) -> Option<char> {
    let c = match f {
        1 | MACHINE_FIELD => c.to_ascii_lowercase(),
        TYPED_FIELD => c.to_ascii_uppercase(),
        _ => c,
    };
    let ok = match f {
        1 => c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_',
        MACHINE_FIELD => c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-',
        CODE_FIELD => c.is_ascii_digit() || c == ' ',
        TYPED_FIELD => c.is_ascii_alphanumeric() || c == ' ' || c == '-',
        // an address: digits and dots; a subnet may be /24, name servers have spaces between
        ADDRESS_FIELD.. => c.is_ascii_digit() || matches!(c, '.' | '/' | ' ' | ','),
        _ => !c.is_control(),
    };
    ok.then_some(c)
}

/// The most field `f` holds: the full name 64 letters, the login name 32, the machine's name 63
/// (a DNS label), a password 128.
pub fn most(f: usize) -> usize {
    match f {
        0 => 64,
        1 => 32,
        MACHINE_FIELD => 63,
        CODE_FIELD => 7,
        TYPED_FIELD => 12,
        // an IEEE 802.11 passphrase, or its key in hex digits
        FIND_FIELD | PASS_FIELD | ADDRESS_FIELD.. => 64,
        _ => 128,
    }
}

/// The keyboard arrives in field `f` (Tab, the arrows, Enter): all its words chosen, so what is
/// typed replaces them, as Studio's `Form::tab` does.
fn arrive(s: &mut Setup, f: usize) {
    match f.checked_sub(ADDRESS_FIELD) {
        Some(k) => s.address.field = k,
        None => s.field = f,
    }
    let len = s.field_str(f).len();
    let top = edit_of(s, f).top;
    s.carets[f] = Some(Caret { at: len, anchor: (len > 0).then_some(0), top });
}

/// A key for the field the keyboard is in, through Studio's text box (`Form::type_key`): the
/// caret, Ctrl+A, Home, End, Delete and the arrows as in every box; a letter the field does not
/// take, or one past its most, changes nothing. True when the box took the key.
pub fn type_key(p: &mut dyn Painter, r: Rect, s: &mut Setup, k: EditKey) -> bool {
    let Some((f, id)) = field_of(s) else { return false };
    let k = match k {
        EditKey::Char(c) => match takes(f, c) {
            Some(c) => EditKey::Char(c),
            None => return true,
        },
        EditKey::Enter => return false,
        k => k,
    };
    let mut live = live(s);
    live.focus = Some(id.into());
    if !form(s).type_key(p, shell::to_surface(r), &mut live, k) {
        return false;
    }
    let Some(e) = live.edits.get(id) else { return false };
    if e.text.chars().count() > most(f) {
        return true;
    }
    keep(s, f, e);
    true
}

/// A click in field `ctl`'s box at (x, y): the keyboard there and the caret where it landed
/// (Studio's `Form::click_text`).
pub fn click_field(p: &mut dyn Painter, r: Rect, s: &mut Setup, x: i32, y: i32) {
    let Some((f, id)) = field_of(s) else { return };
    let mut live = live(s);
    if form(s).click_text(p, shell::to_surface(r), &mut live, x, y) && live.focus.as_deref() == Some(id) {
        if let Some(e) = live.edits.get(id) {
            keep(s, f, e);
        }
    }
}

/// The box's own key for `press` (Ctrl held: `ctrl`), in Studio's way of typing: a letter,
/// Backspace, Delete, ← →, Home, End, Ctrl+A to choose all.
pub fn edit_key(press: Option<Press>, ctrl: bool) -> Option<EditKey> {
    use phai_input::{KEY_BACKSPACE, KEY_DELETE, KEY_END, KEY_HOME, KEY_LEFT, KEY_RIGHT};
    /// The A key (Linux input-event-codes.h).
    const KEY_A: u16 = 30;
    match press? {
        Press::Char(c) if !c.is_control() && !ctrl => Some(EditKey::Char(c)),
        Press::Key(KEY_A) if ctrl => Some(EditKey::SelectAll),
        Press::Key(KEY_BACKSPACE) => Some(EditKey::Backspace),
        Press::Key(KEY_DELETE) => Some(EditKey::Delete),
        Press::Key(KEY_LEFT) => Some(EditKey::Left),
        Press::Key(KEY_RIGHT) => Some(EditKey::Right),
        Press::Key(KEY_HOME) => Some(EditKey::Home),
        Press::Key(KEY_END) => Some(EditKey::End),
        _ => None,
    }
}

/// The arrows in the page's list: the row before or after the one lit, brought into view.
fn step(r: Rect, s: &mut Setup, down: bool) {
    let Some((_, l)) = list_of(s) else { return };
    let Some(last) = l.rows.len().checked_sub(1) else { return };
    let to = match (l.chosen, down) {
        // no cable in: its row is passed over, as nothing is chosen on it
        (None, true) if s.page == 9 && s.cable.is_some() => 1.min(last),
        (None, _) => 0,
        (Some(i), true) => (i + 1).min(last),
        (Some(i), false) => i.saturating_sub(1),
    };
    let ctl = match s.page {
        0 => Ctl::Disk(to),
        8 => Ctl::Zone(zones_found(s)[to]),
        _ => Ctl::Net(to),
    };
    go(s, ctl);
    move_list(r, s, list::keep_chosen_in_view);
}

/// A key on the installer's four steps, the window's inside `r`: all of them can be gone through with no mouse. A box's
/// own keys go to it ([`type_key`]); ↑ ↓ choose in a list or go between the person's fields, as Tab does; Enter is the
/// page's main button, Esc is back. On the disk's page Enter (or Tab) goes to ล้างดิสก์และติดตั้ง first, and only the
/// next one presses it. What main.rs is to do after: the control pressed.
pub fn key(p: &mut dyn Painter, r: Rect, s: &mut Setup, press: Option<Press>, shift: bool, ctrl: bool) -> Option<Ctl> {
    use phai_input::{KEY_DOWN, KEY_ENTER, KEY_ESC, KEY_LEFT, KEY_RIGHT, KEY_TAB, KEY_UP};
    if let Some(k) = edit_key(press, ctrl) {
        if type_key(p, r, s, k) {
            return None;
        }
    }
    let Some(Press::Key(code)) = press else { return None };
    match (s.page, code) {
        (4 | 8 | 9 | 10 | 11 | 12 | 0, KEY_ESC) => return Some(Ctl::Back),
        (6, KEY_ESC) if s.summing => return Some(Ctl::Back),
        (6, KEY_LEFT) => return Some(Ctl::Lang(0)),
        (6, KEY_RIGHT) => return Some(Ctl::Lang(1)),
        (6, KEY_ENTER) => return Some(Ctl::Next),
        (0 | 8 | 9, KEY_UP | KEY_DOWN) => step(r, s, code == KEY_DOWN),
        (8, KEY_ENTER) => return Some(Ctl::UseZone),
        // only as the button can be pressed
        (11 | 12, KEY_ENTER) if !live(s).off.contains("next") => return Some(Ctl::Next),
        (9, KEY_ENTER) => {
            return match net_way(s) {
                NetWay::Power => Some(Ctl::PowerOn),
                NetWay::Next => Some(Ctl::Next),
                NetWay::Join if s.wifi.chosen_net().is_none() => Some(Ctl::Skip),
                NetWay::Join => Some(Ctl::Join),
            }
        }
        (10, KEY_ENTER) if s.address.auto => return Some(Ctl::Next),
        // the two ways; in the boxes the arrows are the caret's
        (10, KEY_UP) if !s.address.auto && s.address.field < 2 => return Some(Ctl::Auto(true)),
        (10, KEY_DOWN | KEY_TAB | KEY_UP) if s.address.auto => return Some(Ctl::Auto(false)),
        (10, _) => {
            let n = ADDRESS_IDS.len();
            let f = s.address.field.min(n - 1);
            match code {
                KEY_TAB if shift => arrive(s, ADDRESS_FIELD + (f + n - 1) % n),
                KEY_TAB => arrive(s, ADDRESS_FIELD + (f + 1) % n),
                KEY_DOWN if f + 2 < n => arrive(s, ADDRESS_FIELD + f + 2),
                KEY_UP if f >= 2 => arrive(s, ADDRESS_FIELD + f - 2),
                KEY_ENTER if f + 1 < n => arrive(s, ADDRESS_FIELD + f + 1),
                KEY_ENTER => return Some(Ctl::Next),
                _ => {}
            }
        }
        (0, KEY_TAB) => s.on_start = !s.on_start,
        (0, KEY_ENTER) if s.on_start => return Some(Ctl::Start),
        (0, KEY_ENTER) => s.on_start = s.chosen.is_some(),
        (4, _) => {
            let n = PERSON_IDS.len();
            let f = s.field.min(n - 1);
            match code {
                KEY_TAB if shift => arrive(s, (f + n - 1) % n),
                KEY_TAB | KEY_DOWN => arrive(s, (f + 1) % n),
                KEY_UP if f > 0 => arrive(s, f - 1),
                KEY_ENTER if f + 1 < n => arrive(s, f + 1),
                KEY_ENTER => return Some(Ctl::Next),
                _ => {}
            }
        }
        _ => {}
    }
    None
}

/// The page in the window's inside `r`, its buttons lit by `springs`.
pub fn draw(p: &mut dyn Painter, r: Rect, s: &Setup, springs: Option<&Springs>) {
    phai_surface::draw(p, form(s), shell::to_surface(r), &live(s), springs);
}

/// Where each control of the page is for the window's inside `r`, as main.rs presses them: the
/// passwords' eyes before their fields (they are inside them).
pub fn controls(r: Rect, s: &Setup) -> Vec<(Rect, Ctl)> {
    let f = form(s);
    let live = live(s);
    let rects = f.layout_live(shell::to_surface(r), &live);
    let at = |id: &str| f.controls.iter().position(|c| c.id == id).filter(|_| !live.hidden.contains(id)).map(|i| rects[i]);
    let back = |b: phai_surface::Rect| Rect::new(b.x, b.y, b.w, b.h);
    let one = |id: &str, k: Ctl| at(id).map(|b| (back(b), k));
    let mut v: Vec<(Rect, Ctl)> = Vec::new();
    // the rows in view of the page's list
    if let Some((id, l)) = list_of(s) {
        if let Some(place) = at(id) {
            let g = list::geo(place, &l);
            let found = if s.page == 8 { zones_found(s) } else { Vec::new() };
            for i in l.top..l.rows.len().min(l.top + g.fit()) {
                let ctl = match s.page {
                    0 => Ctl::Disk(i),
                    8 => Ctl::Zone(found[i]),
                    _ => Ctl::Net(i),
                };
                v.push((back(g.cell(l.top, i)), ctl));
            }
        }
    }
    let buttons: &[(&str, Ctl)] = match s.page {
        0 => &[("sum_lang_edit", Ctl::Edit(0)), ("sum_net_edit", Ctl::Edit(1)), ("sum_who_edit", Ctl::Edit(2)), ("back", Ctl::Back), ("start", Ctl::Start)],
        6 => {
            v.extend(one("keys_change", Ctl::Layout(1 - s.thai_layout.min(1))));
            &[("lang_th", Ctl::Lang(0)), ("lang_en", Ctl::Lang(1)), ("zone_change", Ctl::Zones), ("try_first", Ctl::Try), ("next", Ctl::Next)]
        }
        8 => &[("find", Ctl::Field(FIND_FIELD)), ("back", Ctl::Back), ("use_zone", Ctl::UseZone)],
        9 => {
            v.extend(at("pass").map(|b| (back(phai_surface::eye_rect(b)), Ctl::Eye)));
            &[("pass", Ctl::Field(PASS_FIELD)), ("back", Ctl::Back), ("scan", Ctl::Scan), ("skip", Ctl::Skip), ("join", Ctl::Join), ("power", Ctl::PowerOn), ("next", Ctl::Next)]
        }
        10 => {
            if !s.address.auto {
                for (i, id) in ADDRESS_IDS.iter().enumerate() {
                    v.extend(one(id, Ctl::Field(ADDRESS_FIELD + i)));
                }
            }
            &[("fixed", Ctl::Auto(false)), ("auto", Ctl::Auto(true)), ("back", Ctl::Back), ("next", Ctl::Next)]
        }
        4 => {
            for id in ["password", "again"] {
                v.extend(at(id).map(|b| (back(phai_surface::eye_rect(b)), Ctl::Eye)));
            }
            for (i, id) in PERSON_IDS.iter().enumerate() {
                v.extend(one(id, Ctl::Field(i)));
            }
            &[("back", Ctl::Back), ("next", Ctl::Next)]
        }
        11 => &[("code", Ctl::Field(CODE_FIELD)), ("back", Ctl::Back), ("skip", Ctl::Skip), ("next", Ctl::Next)],
        12 => &[("typed", Ctl::Field(TYPED_FIELD)), ("back", Ctl::Back), ("next", Ctl::Next)],
        2 => &[("restart", Ctl::Restart)],
        5 => &[("reinstall", Ctl::Reinstall), ("keep", Ctl::Keep), ("restart", Ctl::Restart)],
        3 => &[("again", Ctl::Again)],
        _ => &[],
    };
    v.extend(buttons.iter().filter_map(|(id, k)| one(id, *k)));
    v
}

/// The springs to light for the pointer at (x, y) in the window's inside `r`: the button under it.
pub fn hover_keys(r: Rect, s: &Setup, x: i32, y: i32) -> Vec<String> {
    form(s).hover_keys(shell::to_surface(r), &live(s), x, y)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(page: u8) -> Setup {
        Setup {
            page,
            try_first: true,
            disks: vec![("/dev/sda".into(), "/dev/sda · 21.5 GB".into()), ("/dev/vdb".into(), "/dev/vdb · 8 GB".into())],
            machine: "office-1".into(),
            full_name: "รุ่ง".into(),
            login: "rung".into(),
            // 06:45 in Thailand
            now: 23 * 3600 + 45 * 60,
            zone_offsets: vec![Some(7 * 3600); ZONES.len()],
            ..Setup::default()
        }
    }

    fn net(id: &str, locked: bool, connected: bool) -> crate::login_wifi::Net {
        crate::login_wifi::Net { id: id.into(), name: id.into(), words: "สัญญาณดี".into(), locked, known: false, connected }
    }

    fn find(c: &[(Rect, Ctl)], k: Ctl) -> Rect {
        c.iter().find(|(_, x)| *x == k).map(|(b, _)| *b).unwrap_or_else(|| panic!("{k:?} in {c:?}"))
    }

    /// The installer filling the screen on the CD (the owner, 2026-12-21: "ตอนติดตั้ง ควรเอาปุ่ม close หน้าต่างออก"):
    /// on every page its controls stand where they stand in a window of the form's own size in the middle
    /// of the screen, at 1024 x 768, 1920 x 1080 and a screen smaller than the form.
    #[test]
    fn the_installer_filling_the_screen_keeps_its_page_in_the_middle() {
        for (w, h) in [(1024, 768), (1920, 1080), (1280, 800)] {
            let screen = shell::installing_area(w, h);
            assert_eq!((screen.x, screen.y, screen.w, screen.h), (0, shell::menubar_h(), w, h - shell::menubar_h()));
            let mid = Rect::new((w - shell::SETUP_W) / 2, screen.y + (screen.h - shell::SETUP_H) / 2, shell::SETUP_W, shell::SETUP_H);
            for page in [6, 8, 9, 0, 4, 1, 2, 3, 5] {
                let s = setup(page);
                let a: Vec<_> = controls(screen, &s).into_iter().map(|(b, k)| ((b.x, b.y, b.w, b.h), k)).collect();
                let b: Vec<_> = controls(mid, &s).into_iter().map(|(b, k)| ((b.x, b.y, b.w, b.h), k)).collect();
                assert_eq!(a, b, "page {page} at {w}x{h}");
            }
        }
        // a screen smaller than the form: still laid out inside it, nothing negative
        let small = shell::installing_area(500, 300);
        for (b, k) in controls(small, &setup(6)) {
            assert!(b.w >= 0 && b.h >= 0 && b.x >= 0, "{k:?} {b:?}");
        }
        assert_eq!(shell::installing_area(0, 0).h, 0);
    }

    /// Every page's controls are inside its window, none over another but the eyes in their boxes and the rows of a list,
    /// and the main button stands in the same corner on each.
    #[test]
    fn the_installer_s_pages_come_out_of_their_forms() {
        let r = Rect::new(360, 200, shell::SETUP_W, shell::SETUP_H);
        for page in [6u8, 8, 9, 4, 11, 12, 0, 2, 5, 3] {
            let mut s = setup(page);
            s.can_keep = true;
            net_seen(&mut s, Some(false), Some(true), vec![net("บ้าน", true, false), net("Cafe", false, false)], String::new(), false);
            if page == 9 {
                go(&mut s, Ctl::Net(1));
            }
            let c = controls(r, &s);
            assert!(!c.is_empty(), "{page}");
            for (i, (a, ka)) in c.iter().enumerate() {
                assert!(a.x >= r.x && a.right() <= r.right() && a.y >= r.y && a.bottom() <= r.bottom(), "page {page}: {ka:?} {a:?}");
                for (b, kb) in &c[i + 1..] {
                    let apart = a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                    assert!(apart || *ka == Ctl::Eye, "page {page}: {ka:?} {a:?} over {kb:?} {b:?}");
                }
            }
            let (main, _) = c.last().unwrap();
            assert_eq!((main.right(), main.bottom()), (r.right() - 20, r.bottom() - 20), "page {page}");
        }
        let has = |s: &Setup, k: Ctl| controls(r, s).iter().any(|(_, x)| *x == k);
        let mut s = setup(6);
        assert!(has(&s, Ctl::Try) && !has(&s, Ctl::Back));
        s.try_first = false;
        assert!(!has(&s, Ctl::Try), "not from the installed machine");
        assert!(has(&setup(0), Ctl::Disk(1)) && !has(&setup(0), Ctl::Disk(2)));
        assert!(!has(&setup(5), Ctl::Keep) && has(&Setup { can_keep: true, ..setup(5) }, Ctl::Keep), "kept only where the installer says it can");
        assert!(controls(r, &setup(1)).is_empty(), "nothing to press while installing");
        // forty disks: only those in view can be pressed, and the wheel brings the others
        let mut s = setup(0);
        s.disks = (0..40).map(|i| (format!("/dev/d{i}"), format!("/dev/d{i} · {i} GB"))).collect();
        assert!(has(&s, Ctl::Disk(0)) && !has(&s, Ctl::Disk(39)));
        for _ in 0..100 {
            scroll(r, &mut s, 1);
        }
        assert!(!has(&s, Ctl::Disk(0)) && has(&s, Ctl::Disk(39)));
    }

    /// The second key alone on a server's login page: its two pages with no steps over them, then 0; back from the first is 4,
    /// and nothing of the installer's is asked.
    #[test]
    fn the_second_key_alone() {
        let r = Rect::new(360, 200, shell::SETUP_W, shell::SETUP_H);
        let mut s = alone("rung", "office-1", 0);
        assert!(s.page == 11 && !s.second.secret.is_empty());
        assert!(["step1", "step4", "step_now"].iter().all(|id| live(&s).hidden.contains(*id)));
        go(&mut s, Ctl::Back);
        assert_eq!(s.page, 4);
        let mut s = alone("rung", "office-1", 1);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        s.second.code = phai_crypto::otp::totp(&s.second.secret, now);
        go(&mut s, Ctl::Next);
        go(&mut s, Ctl::Next);
        s.second.typed = s.second.codes[s.second.ask].clone();
        assert!(controls(r, &s).iter().any(|(_, c)| *c == Ctl::Next));
        go(&mut s, Ctl::Next);
        assert!(s.page == 0 && s.second.done());
        // the window whole on the smallest screens
        for (w, h) in [(1024, 600), (1366, 768), (800, 600)] {
            let p = crate::login::phone_place(w, h);
            assert!(p.x >= 0 && p.right() <= w && p.y >= shell::title_h() && p.bottom() <= h, "{w}x{h}: {p:?}");
        }
    }

    /// The owner's four steps (2026-12-29): the language, the network, the person, the disk; back goes the same way, and
    /// แก้ไข on the last page opens one of them and returns.
    #[test]
    fn four_steps_and_back() {
        let mut s = setup(6);
        (s.password, s.again) = ("ไผ่ไผ่".into(), "ไผ่ไผ่".into());
        go(&mut s, Ctl::Lang(1));
        // nothing of the other pages here
        for c in [Ctl::Disk(0), Ctl::Back, Ctl::Skip, Ctl::Net(0), Ctl::Edit(0), Ctl::UseZone, Ctl::Zone(3), Ctl::Reinstall] {
            assert_eq!(go(&mut s, c), Went::Done);
            assert_eq!((s.page, s.chosen, s.zone, s.lang), (6, None, 0, 1), "{c:?}");
        }
        for page in [9, 4, 11] {
            go(&mut s, Ctl::Next);
            assert_eq!(s.page, page);
        }
        // the second key: not passed by an empty code; left for later here, on a desktop
        go(&mut s, Ctl::Next);
        assert!(s.page == 11 && !s.note.is_empty());
        go(&mut s, Ctl::Skip);
        assert_eq!(s.page, 0);
        go(&mut s, Ctl::Next);
        assert_eq!(s.page, 0, "only ล้างดิสก์และติดตั้ง goes on from the last");
        assert_eq!(go(&mut s, Ctl::Start), Went::Main);
        for page in [4, 9, 6, 6] {
            go(&mut s, Ctl::Back);
            assert_eq!(s.page, page);
        }
        // each changed from the last page, gone on or back from: to the last page again
        for (k, page) in [(0, 6), (1, 9), (2, 4)] {
            for ctl in [Ctl::Next, Ctl::Back] {
                s.page = 0;
                s.chosen = Some(1);
                go(&mut s, Ctl::Edit(k));
                assert_eq!((s.page, s.summing), (page, true));
                go(&mut s, ctl);
                assert_eq!((s.page, s.summing, s.chosen), (0, false, Some(1)), "{k} {ctl:?}");
            }
        }
        // the zones opened from there come back to the language, then to the last page
        go(&mut s, Ctl::Edit(0));
        go(&mut s, Ctl::Zones);
        go(&mut s, Ctl::Back);
        assert_eq!(s.page, 6);
        go(&mut s, Ctl::Next);
        assert_eq!(s.page, 0);
        // a person not whole goes no further, and is told why and where
        s.page = 4;
        s.again = "x".into();
        go(&mut s, Ctl::Next);
        assert_eq!((s.page, s.field, s.note.is_empty()), (4, 3, false));
        s.again = s.password.clone();
        s.machine = "-".into();
        go(&mut s, Ctl::Next);
        assert_eq!((s.page, s.field, s.note.is_empty()), (4, MACHINE_FIELD, false));
        // the second key set up: the code, the ten codes, one of them typed back; back from each
        s.machine = "office-1".into();
        go(&mut s, Ctl::Next);
        assert_eq!(s.page, 11, "asked again after it was left for later");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        s.second.code = phai_crypto::otp::totp(&s.second.secret, now);
        go(&mut s, Ctl::Next);
        assert_eq!((s.page, s.second.asking, s.note.as_str()), (12, false, ""));
        go(&mut s, Ctl::Next);
        assert!(s.page == 12 && s.second.asking);
        go(&mut s, Ctl::Back);
        assert!(s.page == 12 && !s.second.asking, "the codes to see again");
        go(&mut s, Ctl::Next);
        s.second.typed = "0000-0000".into();
        go(&mut s, Ctl::Next);
        assert!(s.page == 12 && !s.note.is_empty());
        s.second.typed = s.second.codes[s.second.ask].clone();
        go(&mut s, Ctl::Next);
        assert!(s.page == 0 && s.second.done() && !s.second.later);
        // gone back and on again: it holds; another login has its own
        go(&mut s, Ctl::Back);
        go(&mut s, Ctl::Next);
        assert_eq!(s.page, 0);
        go(&mut s, Ctl::Edit(2));
        s.login = "somsri".into();
        go(&mut s, Ctl::Next);
        assert!(s.page == 11 && !s.second.done());
        // while installing nothing moves
        let mut s = setup(1);
        for c in [Ctl::Back, Ctl::Next, Ctl::Skip, Ctl::Lang(1), Ctl::Edit(0), Ctl::Disk(0), Ctl::Reinstall] {
            go(&mut s, c);
        }
        assert_eq!((s.page, s.lang, s.chosen), (1, 0, None));
        // Phai already on a disk: said after the language, in it; from there on as always, and back to it
        let mut s = setup(6);
        s.installed_on = Some("/dev/sda".into());
        go(&mut s, Ctl::Lang(1));
        go(&mut s, Ctl::Next);
        assert_eq!(s.page, 5);
        assert!(live(&s).designed(form(&s).get("reinstall").unwrap()) == "Install again");
        go(&mut s, Ctl::Reinstall);
        assert_eq!(s.page, 9);
        go(&mut s, Ctl::Back);
        assert_eq!(s.page, 5);
    }

    /// A zone is found by a country or a city, in Thai or English, small or capital; nothing found chooses nothing.
    #[test]
    fn a_time_zone_is_found_by_typing() {
        let mut s = setup(6);
        go(&mut s, Ctl::Zones);
        assert_eq!((s.page, zones_found(&s).len()), (8, ZONES.len()));
        for (typed, tz) in [("ญี่ปุ่น", "Asia/Tokyo"), ("โอซากา", "Asia/Tokyo"), ("tokyo", "Asia/Tokyo"), ("JAPAN", "Asia/Tokyo"), ("  perth ", "Australia/Perth"), ("ออสเตรีย", "Europe/Vienna"), ("new york", "America/New_York"), ("buenos", "America/Argentina/Buenos_Aires"), ("utc", "UTC"), ("ออส", "Europe/Vienna")] {
            s.zone_find = typed.into();
            assert_eq!(ZONES[zones_found(&s)[0]].0, tz, "{typed}");
        }
        // "ออส" is Austria, Australia, then Oslo that has it inside
        let last = *zones_found(&s).last().unwrap();
        assert_eq!(ZONES[last].0, "Europe/Oslo");
        s.zone_find = "zzzz".into();
        assert!(zones_found(&s).is_empty() && live(&s).off.contains("use_zone"));
        go(&mut s, Ctl::UseZone);
        assert_eq!((s.page, s.zone), (8, 0));
        s.zone_find = "japan".into();
        go(&mut s, Ctl::UseZone);
        assert_eq!((s.page, ZONES[s.zone].0), (6, "Asia/Tokyo"));
        // opened again: the one in use is lit and in view, nothing typed; back leaves it
        go(&mut s, Ctl::Zones);
        let l = live(&s).lists["zones"].clone();
        assert_eq!((s.zone_find.as_str(), l.chosen), ("", Some(s.zone)));
        assert!(l.top <= s.zone);
        go(&mut s, Ctl::Zone(5));
        go(&mut s, Ctl::Back);
        assert_eq!(ZONES[s.zone].0, "Asia/Tokyo");
        // by the time from Greenwich, as it is now
        s.zone_offsets[3] = Some(6 * 3600 + 1800);
        s.zone_offsets[4] = Some(-(3 * 3600 + 1800));
        s.zone_offsets[5] = Some(0);
        assert_eq!([0, 3, 4, 5].map(|i| zone_gmt(&s, i).unwrap()), ["GMT+7", "GMT+6:30", "GMT-3:30", "GMT"]);
        for (typed, first, many) in [("GMT+7", 0, ZONES.len() - 3), (" gmt +6:30", 3, 1), ("-3:30", 4, 1), ("utc+7", 0, ZONES.len() - 3)] {
            s.zone_find = typed.into();
            assert_eq!((zones_found(&s)[0], zones_found(&s).len()), (first, many), "{typed}");
        }
        s.zone_find.clear();
        // every zone shows its time, and none where the CD's tzdata has not got it
        assert_eq!(zone_time(&s, 0).as_deref(), Some("06:45"));
        s.zone_offsets[0] = Some(-(9 * 3600 + 1800));
        assert_eq!(zone_time(&s, 0).as_deref(), Some("14:15"));
        s.zone_offsets = vec![None];
        assert_eq!((zone_time(&s, 0), zone_time(&s, 90)), (None, None));
    }

    /// The network page: nobody's network chosen by itself, the button what can be done now, a password not lost while the
    /// list comes again, the next page by itself once joined, and skipped with nothing.
    #[test]
    fn the_network_page() {
        let r = Rect::new(0, 0, shell::SETUP_W, shell::SETUP_H);
        let near = || vec![net("บ้าน", true, false), net("Cafe", false, false)];
        let mut s = setup(9);
        assert_eq!(net_way(&s), NetWay::Next, "nothing known yet");
        net_seen(&mut s, Some(false), Some(true), near(), String::new(), false);
        assert!(net_way(&s) == NetWay::Join && s.wifi.chosen.is_none() && live(&s).off.contains("join") && live(&s).hidden.contains("pass"));
        let c = controls(r, &s);
        assert!(find(&c, Ctl::Skip).right() < find(&c, Ctl::Join).x);
        // the first row is the cable, the second บ้าน, which asks for its password
        go(&mut s, Ctl::Net(1));
        assert_eq!(s.wifi.chosen.as_deref(), Some("บ้าน"));
        press(&mut s, &"bamboo20".chars().map(ch).collect::<Vec<_>>());
        assert!(s.wifi.pass == "bamboo20" && !live(&s).off.contains("join"));
        // a look around that misses it once: still there, still typed
        net_seen(&mut s, Some(false), Some(true), vec![net("Cafe", false, false)], String::new(), false);
        assert_eq!((s.wifi.chosen.as_deref(), s.wifi.pass.as_str(), s.wifi.nets.len()), (Some("บ้าน"), "bamboo20", 2));
        // joining: nothing moves while it is being done; a wrong password stays here and says so
        s.net_going = true;
        assert!(!net_seen(&mut s, Some(false), Some(true), near(), "กำลังเชื่อมต่อ".into(), true) && s.net_going);
        assert!(!net_seen(&mut s, Some(false), Some(true), near(), "รหัสผ่านไม่ถูกต้อง".into(), false));
        assert_eq!((s.page, s.net_going, live(&s).text["said"].as_str()), (9, false, "รหัสผ่านไม่ถูกต้อง"));
        s.net_going = true;
        assert!(net_seen(&mut s, Some(false), Some(true), vec![net("บ้าน", true, true)], String::new(), false));
        assert_eq!((s.page, s.wifi.pass.as_str()), (4, ""), "on to the person, the password let go of");
        // come back: connected, so it goes on; what the last page says of it
        s.page = 9;
        assert!(net_way(&s) == NetWay::Next && live(&s).hidden.contains("skip"));
        s.page = 0;
        assert_eq!(live(&s).text["sum_net"], "Wi-Fi บ้าน");
        // joined after the person went on without waiting: no page turns by itself
        let mut s = setup(4);
        s.net_going = true;
        assert!(!net_seen(&mut s, None, Some(true), vec![net("บ้าน", true, true)], String::new(), false));
        assert_eq!(s.page, 4);
        // a cable in: nothing to choose; Wi-Fi off: turned on, or skipped
        let mut s = setup(9);
        net_seen(&mut s, Some(true), Some(true), near(), String::new(), false);
        assert!(net_way(&s) == NetWay::Next && live(&s).lists["nets"].chosen == Some(0));
        s.page = 0;
        assert_eq!(live(&s).text["sum_net"], "ต่อด้วยสาย LAN");
        let mut s = setup(9);
        net_seen(&mut s, Some(false), Some(false), vec![], "Wi-Fi ปิดอยู่".into(), false);
        assert_eq!((net_way(&s), press(&mut s, &[k(phai_input::KEY_ENTER)])), (NetWay::Power, vec![Ctl::PowerOn]));
        go(&mut s, Ctl::Skip);
        assert_eq!(s.page, 4);
        // a machine with neither: on
        let mut s = setup(9);
        net_seen(&mut s, None, None, vec![], "ไม่มี".into(), false);
        assert_eq!((net_way(&s), live(&s).lists["nets"].rows.len()), (NetWay::Next, 0));
        // three hundred networks: the arrows reach the last, always in view
        let mut s = setup(9);
        net_seen(&mut s, Some(false), Some(true), (0..300).map(|i| net(&format!("n{i}"), false, false)).collect(), String::new(), false);
        press(&mut s, &vec![k(phai_input::KEY_DOWN); 310]);
        assert_eq!(s.wifi.chosen.as_deref(), Some("n299"));
        assert!(controls(r, &s).iter().any(|(_, c)| *c == Ctl::Net(300)));
        // the list comes back short: what is shown is of it
        net_seen(&mut s, Some(false), Some(true), near(), String::new(), false);
        assert!(s.net_top <= 3);
    }

    /// The whole of it with no mouse; and Enter, Enter, Enter never erases a disk by itself before it is on the button.
    #[test]
    fn with_the_keyboard_alone() {
        let mut s = setup(6);
        (s.password, s.again) = ("ไผ่ไผ่".into(), "ไผ่ไผ่".into());
        let enter = k(phai_input::KEY_ENTER);
        let turn = |s: &mut Setup, keys: &[(Option<Press>, bool, bool)]| {
            for c in press(s, keys) {
                go(s, c);
            }
        };
        turn(&mut s, &[k(phai_input::KEY_RIGHT), enter]);
        assert_eq!((s.lang, s.page), (1, 9));
        turn(&mut s, &[enter]);
        assert_eq!(s.page, 4);
        turn(&mut s, &[enter, enter, enter, enter, enter]);
        // the phone's code typed, letters refused; Enter does nothing until six digits stand
        assert_eq!(s.page, 11);
        assert_eq!(press(&mut s, &[enter, ch('a'), ch('ก'), ch('1'), enter]), []);
        assert_eq!(s.second.code, "1");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        let code = phai_crypto::otp::totp(&s.second.secret, now);
        turn(&mut s, &[CTRL_A]);
        turn(&mut s, &code.chars().map(ch).collect::<Vec<_>>());
        turn(&mut s, &[enter]);
        assert_eq!(s.page, 12, "{}", s.note);
        turn(&mut s, &[enter]);
        assert!(s.second.asking);
        // in small letters, as on paper: shown in capitals; one letter short, Enter does nothing
        let back = s.second.codes[s.second.ask].to_lowercase();
        turn(&mut s, &back[..back.len() - 1].chars().map(ch).collect::<Vec<_>>());
        assert_eq!(press(&mut s, &[enter]), []);
        turn(&mut s, &[ch(back.chars().last().unwrap()), enter]);
        assert_eq!(s.page, 0, "{}", s.note);
        turn(&mut s, &[enter]);
        assert!(!s.on_start, "no disk chosen: nothing to start");
        turn(&mut s, &[k(phai_input::KEY_DOWN), k(phai_input::KEY_DOWN), k(phai_input::KEY_DOWN)]);
        assert_eq!(s.chosen, Some(1));
        assert_eq!(press(&mut s, &[enter]), []);
        assert_eq!(live(&s).focus.as_deref(), Some("start"));
        // another disk: the keyboard is back in the list
        turn(&mut s, &[k(phai_input::KEY_UP)]);
        assert_eq!((s.chosen, live(&s).focus.as_deref() == Some("disks")), (Some(0), true));
        assert_eq!(press(&mut s, &[k(phai_input::KEY_TAB), enter]), [Ctl::Start]);
        turn(&mut s, &[k(phai_input::KEY_ESC)]);
        assert_eq!(s.page, 4);
        // the zones: typed, the arrows among those found, Enter
        s.page = 6;
        go(&mut s, Ctl::Zones);
        turn(&mut s, &"united states".chars().map(ch).collect::<Vec<_>>());
        turn(&mut s, &[k(phai_input::KEY_DOWN), enter]);
        assert_eq!((s.page, ZONES[s.zone].0), (6, ZONES[{ s.zone_find = "united states".into(); zones_found(&s)[1] }].0));
    }

    /// The login and the machine's name follow the person's name until they are typed.
    #[test]
    fn names_are_filled_in() {
        let mut s = setup(4);
        (s.full_name, s.login, s.machine) = (String::new(), String::new(), "phai-desktop".into());
        press(&mut s, &"Somchai Jaidee".chars().map(ch).collect::<Vec<_>>());
        assert_eq!((s.login.as_str(), s.machine.as_str()), ("somchai", "somchai-phai"));
        // a Thai name: how it is spelt is the person's to type; the machine's name follows that
        press(&mut s, &[CTRL_A, ch('ส')]);
        assert_eq!((s.login.as_str(), s.machine.as_str()), ("", "phai-desktop"));
        s.field = 1;
        press(&mut s, &"som_".chars().map(ch).collect::<Vec<_>>());
        assert_eq!(s.machine, "som-phai");
        // typed by the person: left alone from then on
        s.field = MACHINE_FIELD;
        press(&mut s, &[CTRL_A, ch('x')]);
        s.field = 0;
        press(&mut s, &[CTRL_A, ch('A'), ch('b')]);
        assert_eq!((s.login.as_str(), s.machine.as_str()), ("som_", "x"));
        for (login, name) in [("", "phai-desktop"), ("__", "phai-desktop"), ("a_b", "a-b-phai")] {
            assert_eq!(machine_from(login), name);
        }
        let long = machine_from(&"y".repeat(32));
        assert_eq!(phai_install::answers::machine_problem(&long), None);
        assert_eq!((login_from("1st"), login_from("O'Brien x"), login_from("  ")), (String::new(), "obrien".into(), String::new()));
    }

    /// Each page speaks the language chosen on the first: every control's words English after English,
    /// Thai after Thai; the first page's title in both until then and after.
    #[test]
    fn the_pages_speak_the_language_chosen() {
        let thai = |t: &str| t.chars().any(|c| ('\u{0E00}'..='\u{0E7F}').contains(&c));
        for page in [6u8, 8, 9, 0, 4, 11, 12, 1, 2, 3, 5] {
            for lang in [0u8, 1] {
                let mut s = setup(page);
                s.lang = lang;
                s.full_name = "Rung".into();
                let l = live(&s);
                let f = form(&s);
                for c in f.controls.iter().filter(|c| !l.hidden.contains(c.id) && matches!(c.kind, phai_surface::Kind::Label | phai_surface::Kind::Button | phai_surface::Kind::Check)) {
                    let words = l.text.get(c.id).cloned().unwrap_or_else(|| l.designed(c).to_string());
                    // the language's own name stays in its own script; the first page's title and its
                    // language label are in both
                    let both = page == 6 && c.id == "title" || c.id == "lang_th";
                    if both {
                        assert!(thai(&words), "{page} {}: {words}", c.id);
                    } else if lang == 1 {
                        assert!(!thai(&words), "page {page} {}: {words:?} in English", c.id);
                    } else if !words.is_empty() && !words.chars().all(|c| c.is_ascii_punctuation() || c.is_ascii_digit() || c.is_whitespace()) && !matches!(c.id, "lang_en" | "error0" | "error1" | "error2" | "error3" | "error4") {
                        assert!(thai(&words), "page {page} {}: {words:?} in Thai", c.id);
                    }
                }
            }
        }
        // the title of the first page is the same in both (nobody has chosen yet)
        let (mut th, mut en) = (setup(6), setup(6));
        en.lang = 1;
        th.lang = 0;
        let f = form(&th);
        let (a, b) = (live(&th).designed(f.get("title").unwrap()).to_string(), live(&en).designed(f.get("title").unwrap()).to_string());
        assert!(a.contains("เลือกภาษา") && a.contains("Choose your language") && b.contains("เลือกภาษา") && b.contains("Choose your language"), "{a} / {b}");
    }

    /// Presses `keys` on the installer at `s` (a window's inside 560 x 360), as main.rs does.
    fn press(s: &mut Setup, keys: &[(Option<Press>, bool, bool)]) -> Vec<Ctl> {
        let r = Rect::new(0, 0, shell::SETUP_W, shell::SETUP_H);
        let mut c = crate::canvas::Canvas::new(r.w as usize, r.h as usize);
        let mut look = crate::look(r.w as usize, r.h as usize);
        let mut p = shell::Surface { c: &mut c, look: &mut look };
        keys.iter().filter_map(|&(k, shift, ctrl)| key(&mut p, r, s, k, shift, ctrl)).collect()
    }

    fn ch(c: char) -> (Option<Press>, bool, bool) {
        (Some(Press::Char(c)), false, false)
    }

    fn k(code: u16) -> (Option<Press>, bool, bool) {
        (Some(Press::Key(code)), false, false)
    }

    const CTRL_A: (Option<Press>, bool, bool) = (Some(Press::Key(30)), false, true);

    /// The machine's name is Studio's text box: Ctrl+A then typing replaces it (found on QEMU on
    /// 2026-12-10: "phai-serveroffice-srv"), Home, End, ← → and Delete move and take where the
    /// caret is, the choice is the form's (drawn by phai-surface), and only a-z 0-9 - up to 63.
    #[test]
    fn the_machine_s_name_is_a_studio_text_box() {
        let mut s = setup(4);
        s.field = MACHINE_FIELD;
        s.machine = "phai-server".into();
        press(&mut s, &[CTRL_A]);
        assert_eq!(live(&s).edits["machine"].selection(), Some((0, 11)), "all of it chosen, drawn by the form");
        let typed: Vec<_> = "office-srv".chars().map(ch).collect();
        press(&mut s, &typed);
        assert_eq!(s.machine, "office-srv");
        assert_eq!(live(&s).edits["machine"].selection(), None);
        // Home, then Delete takes the first letter; End, then a letter at the end
        press(&mut s, &[k(phai_input::KEY_HOME), k(phai_input::KEY_DELETE), k(phai_input::KEY_END), ch('2')]);
        assert_eq!(s.machine, "ffice-srv2");
        // ← and a letter inside; Backspace before the caret
        press(&mut s, &[k(phai_input::KEY_LEFT), k(phai_input::KEY_LEFT), ch('x'), k(phai_input::KEY_BACKSPACE), k(phai_input::KEY_BACKSPACE)]);
        assert_eq!(s.machine, "ffice-sv2");
        assert_eq!(live(&s).edits["machine"].caret, "ffice-s".len());
        // capitals made small; a space, a Thai letter, an underscore are not a name's
        press(&mut s, &[k(phai_input::KEY_HOME), ch('O'), ch(' '), ch('ก'), ch('_')]);
        assert_eq!(s.machine, "office-sv2");
        // Ctrl+A then a letter it does not take: the name stays, still chosen
        press(&mut s, &[CTRL_A, ch('!')]);
        assert_eq!(s.machine, "office-sv2");
        assert_eq!(live(&s).edits["machine"].selection(), Some((0, 10)));
        // then Delete empties it
        press(&mut s, &[k(phai_input::KEY_DELETE)]);
        assert!(s.machine.is_empty());
        assert_eq!(live(&s).edits["machine"].selection(), None);
        // 63 at most, also when typed fast; one more changes nothing
        let long: Vec<_> = std::iter::repeat_n(ch('a'), 70).collect();
        press(&mut s, &long);
        assert_eq!(s.machine.len(), 63);
        // a name chosen all and typed over at its most: the new letter replaces all of it
        press(&mut s, &[CTRL_A, ch('b')]);
        assert_eq!(s.machine, "b");
        // the person's page's last field: Shift+Tab to the second password, Tab around to the name,
        // ↑ from the name stays, Enter on it goes on
        press(&mut s, &[(Some(Press::Key(phai_input::KEY_TAB)), true, false)]);
        assert_eq!(s.field, 3);
        press(&mut s, &[k(phai_input::KEY_TAB), k(phai_input::KEY_TAB)]);
        assert_eq!(s.field, 0, "around to the name");
        press(&mut s, &[(Some(Press::Key(phai_input::KEY_TAB)), true, false)]);
        assert_eq!(s.field, MACHINE_FIELD);
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), [Ctl::Next]);
        assert_eq!((s.page, s.machine.as_str()), (4, "b"));
        // the language page takes no letters: ← → choose the language
        let mut s = setup(6);
        let m = press(&mut s, &[ch('a'), k(phai_input::KEY_DOWN), k(phai_input::KEY_UP), k(phai_input::KEY_RIGHT), k(phai_input::KEY_LEFT), k(phai_input::KEY_TAB), k(phai_input::KEY_ESC)]);
        assert_eq!(m, [Ctl::Lang(1), Ctl::Lang(0)]);
        assert_eq!((s.page, s.machine.as_str()), (6, "office-1"));
    }

    /// The person's fields keep their rules, Tab, ↑ ↓ and Enter go between them as before (each
    /// arrived in all chosen, as Studio's Tab does), Enter on the last goes on, Esc goes back.
    #[test]
    fn the_person_s_fields_are_studio_text_boxes() {
        let mut s = setup(4);
        s.full_name.clear();
        s.login.clear();
        // the name: Thai, up to 64 letters
        let thai: Vec<_> = "รุ่งโรจน์".chars().map(ch).collect();
        press(&mut s, &thai);
        assert_eq!(s.full_name, "รุ่งโรจน์");
        press(&mut s, &[k(phai_input::KEY_HOME), k(phai_input::KEY_DELETE)]);
        assert_eq!(s.full_name, "งโรจน์", "Delete takes a whole Thai letter with its marks");
        s.full_name = "ก".repeat(64);
        s.carets[0] = None;
        press(&mut s, &[ch('ข')]);
        assert_eq!(s.full_name.chars().count(), 64);
        // Tab to the login: all chosen; small English letters only, up to 32
        s.full_name = "รุ่ง".into();
        let m = press(&mut s, &[k(phai_input::KEY_TAB)]);
        assert!(m.is_empty() && s.field == 1);
        let typed: Vec<_> = "Rung Kit_1-ก".chars().map(ch).collect();
        press(&mut s, &typed);
        assert_eq!(s.login, "rungkit_1-");
        press(&mut s, &[CTRL_A, ch('x')]);
        assert_eq!(s.login, "x");
        let long: Vec<_> = std::iter::repeat_n(ch('y'), 40).collect();
        press(&mut s, &long);
        assert_eq!(s.login.len(), 32);
        // Shift+Tab back to the name: all of it chosen, typing replaces it
        press(&mut s, &[(Some(Press::Key(phai_input::KEY_TAB)), true, false)]);
        assert_eq!((s.field, live(&s).edits["name"].selection()), (0, Some((0, "รุ่ง".len()))));
        press(&mut s, &[ch('ส')]);
        assert_eq!(s.full_name, "ส");
        // ↓ ↓ to the password, Enter to the second, to the machine's name, Enter there goes on;
        // ↑ at the top stays
        press(&mut s, &[k(phai_input::KEY_DOWN), k(phai_input::KEY_DOWN), ch('p'), ch('w')]);
        assert_eq!((s.field, s.password.as_str()), (2, "pw"));
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), []);
        assert_eq!(s.field, 3);
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), []);
        assert_eq!(s.field, MACHINE_FIELD);
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ENTER)]), [Ctl::Next]);
        press(&mut s, &[k(phai_input::KEY_UP), k(phai_input::KEY_UP), k(phai_input::KEY_UP), k(phai_input::KEY_UP), k(phai_input::KEY_UP)]);
        assert_eq!(s.field, 0);
        // typing clears what was wrong
        s.note = "x".into();
        press(&mut s, &[ch('a')]);
        assert!(s.note.is_empty());
        assert_eq!(press(&mut s, &[k(phai_input::KEY_ESC)]), [Ctl::Back]);
    }

    /// A caret kept for words the program changed (or shortened) is not trusted: the box starts
    /// at the end, never inside a letter or past the words.
    #[test]
    fn a_caret_off_the_words_starts_at_the_end() {
        let mut s = setup(6);
        s.machine = "ไผ่".into();
        s.carets[MACHINE_FIELD] = Some(Caret { at: 1, anchor: Some(40), top: 0 });
        let e = edit_of(&s, MACHINE_FIELD);
        assert_eq!((e.caret, e.anchor), ("ไผ่".len(), None));
        s.machine = "ab".into();
        s.carets[MACHINE_FIELD] = Some(Caret { at: 9, anchor: None, top: 0 });
        assert_eq!(edit_of(&s, MACHINE_FIELD).caret, 2);
        s.carets[MACHINE_FIELD] = Some(Caret { at: 1, anchor: Some(0), top: 0 });
        assert_eq!(edit_of(&s, MACHINE_FIELD).selection(), Some((0, 1)));
        // a key with no window page for it: not taken
        let mut s = setup(0);
        assert!(press(&mut s, &[ch('a')]).is_empty());
        assert_eq!(s.machine, "office-1");
    }

    /// The box's keys from the keyboard's presses: Ctrl+A chooses all, a letter with Ctrl is not
    /// typed, the keys that move between fields are not the box's.
    #[test]
    fn the_box_s_keys() {
        assert_eq!(edit_key(Some(Press::Key(30)), true), Some(EditKey::SelectAll));
        assert_eq!(edit_key(Some(Press::Key(30)), false), None);
        assert_eq!(edit_key(Some(Press::Char('a')), false), Some(EditKey::Char('a')));
        assert_eq!(edit_key(Some(Press::Char('a')), true), None);
        assert_eq!(edit_key(Some(Press::Char('\u{8}')), false), None);
        for code in [phai_input::KEY_TAB, phai_input::KEY_UP, phai_input::KEY_DOWN, phai_input::KEY_ENTER, phai_input::KEY_ESC] {
            assert_eq!(edit_key(Some(Press::Key(code)), false), None, "{code}");
        }
        assert_eq!(edit_key(Some(Press::Key(phai_input::KEY_DELETE)), false), Some(EditKey::Delete));
        assert_eq!(edit_key(Some(Press::Key(phai_input::KEY_HOME)), false), Some(EditKey::Home));
        assert_eq!(edit_key(None, true), None);
    }

    /// What each page shows follows the installer's state and language.
    #[test]
    fn the_pages_follow_the_installer() {
        // the disk: the one chosen lit, nothing erased until one is; what was chosen before it said again
        let mut s = setup(0);
        let l = live(&s);
        assert!(l.off.contains("start") && l.lists["disks"].rows.len() == 2 && l.lists["disks"].chosen.is_none());
        assert!(l.text["title"].contains("ติดตั้งเดสก์ท็อปไผ่") || l.text["title"].contains("ติดตั้งเซิร์ฟเวอร์ไผ่"), "{}", l.text["title"]);
        assert_eq!((l.text["sum_lang"].as_str(), l.text["sum_net"].as_str(), l.text["sum_who"].as_str()), ("ภาษาไทย · เวลา ประเทศไทย", "ยังไม่ได้ต่อเครือข่าย", "rung บนเครื่อง office-1"));
        s.chosen = Some(1);
        let l = live(&s);
        assert!(!l.off.contains("start") && l.lists["disks"].chosen == Some(1));
        let row = |shown: &str| {
            let r = disk_row(&setup(0), "/dev/sda", shown);
            (r.words, r.cells)
        };
        assert_eq!(row("/dev/sda · 21.5 GB · Samsung SSD · USB"), ("Samsung SSD · USB · /dev/sda".into(), vec!["21.5 GB".to_string()]));
        assert_eq!(row("/dev/sda · 21.5 GB"), ("ดิสก์ · /dev/sda".into(), vec!["21.5 GB".to_string()]));
        // the list came back shorter than the disk chosen
        s.disks.clear();
        assert!(live(&s).off.contains("start"));
        // the language: the zone in the language chosen with its time, ลองใช้ก่อน only from the CD
        let mut s = setup(6);
        s.lang = 1;
        s.thai_layout = 1;
        s.zone = 6;
        let l = live(&s);
        assert_eq!((l.text["zone_name"].as_str(), l.text["keys_name"].as_str()), ("Singapore · now 06:45", "Pattachote"));
        assert!(l.checked.contains("lang_en") && !l.checked.contains("lang_th") && !l.hidden.contains("try_first"));
        s.try_first = false;
        assert!(live(&s).hidden.contains("try_first"));
        // the person: a bad machine's name stops it too
        let mut s = setup(4);
        (s.password, s.again) = ("ไผ่ไผ่".into(), "ไผ่ไผ่".into());
        assert!(!live(&s).off.contains("next"));
        s.machine = "ไผ่".into();
        assert!(live(&s).off.contains("next"));
        s.note = "Only English letters".into();
        let l = live(&s);
        assert!(l.hidden.contains("line") && l.text["note"] == "Only English letters");
        // the person: the field typed in, the passwords shown together
        let mut s = setup(4);
        s.field = 2;
        s.show = true;
        let l = live(&s);
        assert_eq!(l.focus.as_deref(), Some("password"));
        assert!(l.checked.contains("password_label") && l.shown.contains("password") && l.shown.contains("again"));
        assert!(l.off.contains("next"), "no password yet");
        // installing: the percent, the bar, the steps; a fill that is not a number goes by the steps
        let mut s = setup(1);
        (s.done, s.total) = (9, 17);
        let l = live(&s);
        assert_eq!(l.text["pct"].as_str(), "53%");
        assert!(l.hidden.contains("steps") && l.hidden.contains("doing") && l.hidden.contains("doing_after"), "nothing said yet: no part, no package");
        // the part of four, by phai-install's name, in Thai and in English; apk's package; its work after
        (s.part, s.part_name) = ((2, 4), "Installing the system".into());
        s.doing = Some((312, 540, "firefox".into()));
        let l = live(&s);
        assert_eq!((l.text["steps"].as_str(), l.text["doing"].as_str()), ("ช่วงที่ 2 จาก 4 · ติดตั้งระบบ", "แพ็กเกจ 312 จาก 540 · firefox"));
        assert!(!l.hidden.contains("steps") && !l.hidden.contains("doing") && l.hidden.contains("doing_after"));
        s.lang = 1;
        let l = live(&s);
        assert_eq!((l.text["steps"].as_str(), l.text["doing"].as_str()), ("Part 2 of 4 · Installing the system", "Package 312 of 540 · firefox"));
        // one of Phai's own programs: its own line, in both languages
        (s.doing, s.doing_own) = (Some((5, 31, "phai-dns".into())), true);
        let l = live(&s);
        assert_eq!(l.text["doing_own"].as_str(), "Phai program 5 of 31 · phai-dns");
        s.lang = 0;
        let l = live(&s);
        assert_eq!(l.text["doing_own"].as_str(), "โปรแกรมของไผ่ 5 จาก 31 · phai-dns");
        assert!(l.hidden.contains("doing") && l.hidden.contains("doing_after") && !l.hidden.contains("doing_own"));
        s.doing_own = false;
        assert!(live(&s).hidden.contains("doing_own"));
        s.doing = Some((0, 0, "mkinitfs".into()));
        let l = live(&s);
        assert_eq!(l.text["doing_after"].as_str(), "จัดระบบหลังลงแพ็กเกจ · mkinitfs");
        assert!(l.hidden.contains("doing") && !l.hidden.contains("doing_after"));
        // a part out of range or a name phai-install has not got: hidden, or its own words
        s.part = (5, 4);
        assert!(live(&s).hidden.contains("steps"));
        (s.part, s.part_name) = ((3, 5), "Something new".into());
        assert_eq!(live(&s).text["steps"].as_str(), "ช่วงที่ 3 จาก 5 · Something new");
        (s.part, s.doing) = ((0, 0), None);
        s.fill = f32::NAN;
        let l = live(&s);
        assert_eq!((l.text["pct"].as_str(), l.value["bar"]), ("53%", 9.0 / 17.0));
        (s.done, s.total) = (0, 0);
        assert_eq!(live(&s).text["pct"], "0%", "nothing to go by");
        // the end: each its own words; failed shows the last five lines
        let l = live(&setup(2));
        assert!(!l.hidden.contains("done") && l.hidden.contains("failed") && l.hidden.contains("again"));
        let mut s = setup(5);
        s.installed_on = Some("/dev/sda".into());
        let l = live(&s);
        assert!(l.text["already_on"].ends_with("/dev/sda") && !l.hidden.contains("reinstall"));
        let mut s = setup(3);
        s.error = (0..8).map(|i| format!("line {i}")).collect();
        let l = live(&s);
        assert_eq!((l.text["error0"].as_str(), l.text["error4"].as_str()), ("line 3", "line 7"));
        assert!(l.hidden.contains("restart") && !l.hidden.contains("again"));
    }

    /// What the card in use has, read as the kernel and BusyBox say it: the default route of the smallest metric, else a card
    /// with a cable in; nothing in: no page.
    #[test]
    fn the_card_in_use_and_what_it_has() {
        use phai_sys::ifaces::Card;
        let card = |name: &str, link, wireless| Card { name: name.into(), link, wireless, device: true, ..Card::default() };
        let cards = [card("eth0", Some(false), false), card("eth1", Some(true), false), card("wlan0", Some(true), true)];
        let addrs = "1: lo    inet 127.0.0.1/8 scope host lo\n3: eth1    inet 192.168.1.40/24 brd 192.168.1.255 scope global eth1\n4: wlan0    inet 10.1.2.3/16 scope global wlan0\n";
        let routes = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\nwlan0\t00000000\t0100010A\t0003\t0\t0\t100004\t00000000\t0\t0\t0\neth1\t00000000\t0101A8C0\t0003\t0\t0\t203\t00000000\t0\t0\t0\neth1\t0001A8C0\t00000000\t0001\t0\t0\t203\t00FFFFFF\t0\t0\t0\n";
        let s = on_card(&cards, routes, addrs, "nameserver 192.168.1.1\nnameserver 1.1.1.1\n");
        assert_eq!((s.card.as_str(), s.wireless), ("eth1", false), "the cable before the Wi-Fi");
        assert_eq!(s.boxes, ["192.168.1.40", "255.255.255.0", "192.168.1.1", "192.168.1.1 1.1.1.1"]);
        let s = on_card(&cards, "", "", "nameserver 1.1.1.1\n");
        assert_eq!((s.card.as_str(), s.boxes.concat()), ("eth1", String::new()), "a cable in, nothing given: the boxes wait");
        assert_eq!(on_card(&cards[..1], "", addrs, ""), OnCard::default());
    }

    /// A server's address: filled in, fixed unless a person says otherwise, asked for as phaid's `net-set` takes it; what is
    /// wrong is said with the keyboard in its box; an address another machine has keeps the page.
    #[test]
    fn a_servers_address() {
        let seen = || OnCard { card: "eth0".into(), wireless: false, boxes: ["192.168.1.40", "255.255.255.0", "192.168.1.1", "192.168.1.1"].map(String::from) };
        let mut s = setup(10);
        address_seen(&mut s, seen());
        let l = live(&s);
        assert!(l.checked.contains("fixed") && !l.checked.contains("auto") && l.off.is_empty());
        assert_eq!(l.text["card"], "ใช้กับสาย LAN");
        let words = |v: Option<Vec<(&str, String)>>| v.unwrap().into_iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(" ");
        assert_eq!(words(address_asked(&mut s)), "card=eth0 way=fixed address=192.168.1.40/24 gateway=192.168.1.1 dns=192.168.1.1");
        // typed over: what is seen later does not take it back, nor a letter that no address has
        arrive(&mut s, ADDRESS_FIELD);
        assert!(press(&mut s, &"192.168.1.x10".chars().map(ch).collect::<Vec<_>>()).is_empty());
        address_seen(&mut s, seen());
        assert_eq!(s.address.boxes[0], "192.168.1.10");
        // Enter goes through the boxes, then on
        let enter = (Some(Press::Key(phai_input::KEY_ENTER)), false, false);
        assert_eq!(press(&mut s, &[enter; 4]), [Ctl::Next]);
        assert_eq!(go(&mut s, Ctl::Next), Went::Main, "the card is asked first");
        // a gateway of another network, and a word
        s.address.boxes[2] = "10.0.0.1".into();
        assert!(address_asked(&mut s).is_none() && s.note.contains("ทางออก"), "{}", s.note);
        s.address.boxes[2] = "x".into();
        assert!(address_asked(&mut s).is_none() && s.address.field == 2 && s.note.contains("Gateway"));
        s.address.boxes[2] = "192.168.1.1".into();
        // being set: nothing can be pressed twice, nor left
        s.address.busy = true;
        assert!(address_asked(&mut s).is_none());
        assert_eq!((go(&mut s, Ctl::Back), s.page), (Went::Done, 10));
        assert!(live(&s).off.contains("next"));
        address_answered(&mut s, Err("refused (192.168.1.10 answers on eth0) | มีเครื่องอื่นใช้ 192.168.1.10 อยู่แล้ว".into()));
        assert_eq!((s.page, s.note.as_str(), s.address.busy), (10, "มีเครื่องอื่นใช้ 192.168.1.10 อยู่แล้ว", false));
        address_answered(&mut s, Ok(()));
        assert_eq!((s.page, s.address.set.as_deref()), (4, Some("192.168.1.10")));
        s.page = 0;
        s.cable = Some(true);
        assert_eq!(live(&s).text["sum_net"], "ต่อด้วยสาย LAN · IP 192.168.1.10");
        // from DHCP: no boxes
        (s.page, s.address.auto) = (10, true);
        assert!(live(&s).hidden.contains("address") && live(&s).hidden.contains("dns_label"));
        assert_eq!(words(address_asked(&mut s)), "card=eth0 way=dhcp");
        address_answered(&mut s, Ok(()));
        assert_eq!(s.address.set, None);
        // another card in use: begun anew
        address_seen(&mut s, OnCard { card: "wlan0".into(), wireless: true, ..seen() });
        assert_eq!((s.address.boxes[0].as_str(), s.address.own), ("192.168.1.40", false));
    }
}
