//! ServerManager: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in server_manager_ui.rs, which Phai Studio writes from server_manager.phf.
//!
//! A click on the form becomes what phai-display does ([`SrvCtl`]); main.rs carries it out. What
//! changes as it is used (the page shown, its name, the buttons of other pages hidden) is [`live`].

use crate::server_manager_ui::{clicked, ServerManagerEvents, FORM};
use crate::shell::{role_is_programs, ServerView, SrvCtl, SERVER_PAGES, SERVER_ROLES, SERVER_ROLE_NAMES};
use phai_surface::list::{List, Row};
use phai_surface::{Control, Live, Rect};

/// What the last click asked for; the service chosen in เพิ่มบริการ's list (its button's).
#[derive(Default)]
pub struct ServerManager {
    pub asked: Option<SrvCtl>,
    pub role: usize,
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

    /// เพิ่มบริการ: the service chosen in the list turned on, or off (asked twice)
    fn role_toggle(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Role(self.role));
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

    fn bios(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Bios);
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

    /// the mail role's own program (docs/mail.md ม4)
    fn open_mail(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles mail"));
    }

    /// the VPN role's own program, ทางเข้าออฟฟิศ (docs/vpn.md วพ4)
    fn open_vpn(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles vpn"));
    }

    /// the print role's own program, งานพิมพ์ไผ่ (blueprint 10.2 พม4)
    fn open_print(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles print"));
    }

    /// the certificate centre's own program, ใบรับรองไผ่ (blueprint 10.3 บร5)
    fn open_cert(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles cert"));
    }

    /// เครือข่าย: the cards set in their own program, Phai Network
    fn open_net(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles net"));
    }

    /// เครือข่าย: the ports open to the network, Phai Firewall
    fn open_fw(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles fw"));
    }

    /// ชื่อเครื่องและเวลา: the clock and its servers, Phai Clock
    fn open_clock(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles time"));
    }

    /// ชื่อเครื่องและเวลา: the jobs run at their times, Phai Schedule
    fn open_cron(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles cron"));
    }

    /// แชร์ไฟล์: the office's people, groups and their rights on the shared folders, Phai Directory
    fn open_dir(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles dir"));
    }

    /// ผู้ใช้และ SSH: who may come in and how, Phai SSH
    fn open_ssh(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("phai-roles ssh"));
    }

    /// ผู้ใช้และ SSH: root's SSH keys, กุญแจ SSH ไผ่ as root (after the owner's password)
    fn open_keys(&mut self, _sender: &Control) {
        self.asked = Some(SrvCtl::Open("admin-keys"));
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
    match name_problem(&name, now) {
        Some(why) => Err(why),
        None => Ok(name),
    }
}

/// What is wrong with `name` as the machine's new name (`now`, its name now), if anything: ตั้งค่าไผ่'s
/// หน้าแรก and จัดการเซิร์ฟเวอร์ say the same.
pub fn name_problem(name: &str, now: &str) -> Option<String> {
    if name.is_empty() {
        return Some("พิมพ์ชื่อใหม่ของเครื่องก่อน".into());
    }
    if name == now.trim() {
        return Some(format!("{name} เป็นชื่อของเครื่องนี้อยู่แล้ว"));
    }
    if !phai_ipc::machine_name_ok(name) {
        return Some("ชื่อเครื่องใช้ภาษาอังกฤษตัวเล็ก ตัวเลข และ - ได้ 1-63 ตัว ไม่ขึ้นต้นหรือลงท้ายด้วย - และไม่เป็นตัวเลขล้วน".into());
    }
    None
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

/// The pages' bodies: each control shown only on the pages that have it (and `note` while it has words).
const BODY: &[(&str, &[usize])] = &[
    ("intro", &[2, 6, 8, 9, 10]),
    ("office_none", &[9]),
    ("pin_card", &[9]),
    ("pin", &[9]),
    ("pin_left", &[9]),
    ("pin_wrong", &[9]),
    ("pin_none", &[9]),
    ("pin_how", &[9]),
    ("machines_head", &[9]),
    ("machines", &[9]),
    ("status", &[0]),
    ("status_ok", &[0]),
    ("status_warn", &[0]),
    ("status_bad", &[0]),
    ("word_ok", &[0]),
    ("word_warn", &[0]),
    ("word_bad", &[0]),
    ("status_sub", &[0]),
    ("facts", &[0]),
    ("rows", &[3, 5, 6, 7]),
    ("name_rows", &[4]),
    ("roles", &[2]),
    ("role_toggle", &[2]),
    ("share_how", &[10]),
    ("shares_list", &[10]),
];

/// ประสิทธิภาพ's cards: CPU, memory, network, disk; each a card, its name, the value now, what it is
/// made of and its last minute (a chart).
const PERF: [&str; 4] = ["cpu", "mem", "net", "disk"];
const PERF_PARTS: [&str; 5] = ["card", "title", "now", "sub", "graph"];

impl ServerView {
    /// A reading come. The graphs' lines are a second longer now, so they stand a second less along: where they stood.
    /// (Drawn with the new reading and the old `slide`, they jumped a second on and then back; the owner, 2027-01-01:
    /// "ถอยหลัง แล้วค่อยๆ ไหล".)
    pub fn reading(&mut self, now: crate::server::Raw, secs: f64) {
        self.perf.add(now, secs);
        self.perf_slide = (self.perf_slide - 1.0).max(0.0);
    }

    /// ประสิทธิภาพ's graphs moved on by `passed` seconds: `slide` of the way (0 to 1) from the last reading but one
    /// to the last, the rates' tops nearer to what the minute needs (at once the first time). A reading comes once a
    /// second; drawn only then, the graph jumped a whole second each time (the owner, 2027-01-01: "ดู chart แล้ว
    /// เหมือนกระตุกๆ").
    pub fn flow(&mut self, slide: f32, passed: f32) {
        self.perf_slide = slide.clamp(0.0, 1.0);
        let p = &self.perf;
        for (now, to) in self.perf_tops.iter_mut().zip([top(&p.rx, &p.tx), top(&p.read, &p.written)]) {
            let part = (passed.clamp(0.0, 1.0) as f64 * 4.0).min(1.0);
            *now = if *now <= 0.0 || (to - *now).abs() < to * 0.002 { to } else { *now + (to - *now) * part };
        }
    }
}

/// The places of ประสิทธิภาพ's graphs in the window's `r`: what is drawn again as they flow.
pub fn graphs(r: Rect) -> Vec<Rect> {
    PERF.iter().filter_map(|id| FORM.rect(r, &format!("{id}_graph"))).collect()
}

/// The places of their figures, large and small, which go along with them, and how often these are drawn: more often is a flicker.
pub fn figures(r: Rect) -> Vec<Rect> {
    PERF.iter().flat_map(|id| ["now", "sub", "sub2"].map(|k| format!("{id}_{k}"))).filter_map(|id| FORM.rect(r, &id)).collect()
}
pub const FIGURES_EVERY: std::time::Duration = std::time::Duration::from_millis(200);

/// How long between two drawings of graphs `wide` pixels of the screen across: half a pixel of their flow, 10 to
/// 30 times a second (a small window needs fewer).
pub fn flow_every(wide: f32) -> std::time::Duration {
    let pixels = wide.max(1.0) / (crate::server::PERF_SECONDS - 1) as f32;
    std::time::Duration::from_secs_f32(1.0 / (pixels * 2.0).clamp(10.0, 30.0))
}

/// A rate's top: the most of the minute and a little room, never under 1 KB/s.
fn top(a: &[f64], b: &[f64]) -> f64 {
    a.iter().chain(b).fold(1024.0f64, |m, x| m.max(*x)) * 1.15
}

/// The last minute of `series` (the newest last) as an area chart, the seconds not come yet empty
/// at the left, from 0 to `top`: no axes' numbers, no legend, lines across at each quarter; its right edge
/// `slide` of the way from the last reading but one to the last. None before the first second (the chart's words
/// say it is measuring).
fn minute(series: &[(&str, Vec<f64>)], top: f64, slide: f32) -> Option<phai_surface::chart::phai_chart::Chart> {
    use crate::server::{PERF_KEPT, PERF_SECONDS};
    use phai_surface::chart::phai_chart::{Chart, Type};
    if series.iter().all(|(_, v)| v.is_empty()) {
        return None;
    }
    let mut ch = Chart::new();
    ch.kind = Type::Area;
    ch.legend = false;
    ch.menu = false;
    ch.x.visible = false;
    ch.y.visible = false;
    ch.y.min = Some(0.0);
    ch.y.max = Some(top);
    ch.y.step = Some(top / 4.0);
    ch.data.headers = std::iter::once("s").chain(series.iter().map(|(n, _)| *n)).map(String::from).collect();
    for i in 0..PERF_KEPT {
        let ago = PERF_KEPT - i;
        ch.data.labels.push(format!("-{ago}"));
        ch.data.values.push(series.iter().map(|(_, v)| if v.len() >= ago { v[v.len() - ago] } else { f64::NAN }).collect());
    }
    let right = (PERF_KEPT - 2) as f64 + slide.clamp(0.0, 1.0) as f64;
    ch.view = Some((right - (PERF_SECONDS - 1) as f64, right));
    Some(ch)
}

/// ประสิทธิภาพ's cards from the last minute's readings.
fn perf(l: &mut Live, s: &ServerView) {
    let (p, k) = (&s.perf, s.perf_slide);
    use crate::server::rate;
    let last = |v: &[f64]| v.last().copied().unwrap_or(0.0);
    // the large figures go along with their graphs: each is what its line's right edge stands at, so it goes from one
    // reading to the next as the line does (the owner, 2027-01-01: "ตัวเลขที่แสดก็กระตุก")
    let edge = |v: &[f64]| match v {
        [.., a, b] => a + (b - a) * k.clamp(0.0, 1.0) as f64,
        _ => last(v),
    };
    let pct = |v: &[f32]| v.iter().map(|x| *x as f64 * 100.0).collect::<Vec<f64>>();
    // the tops as they follow the minute; not flowed yet, what the minute needs
    let top = |i: usize, a: &[f64], b: &[f64]| if s.perf_tops[i] > 0.0 { s.perf_tops[i] } else { top(a, b) };
    let cards: [(&str, String, String, Option<phai_surface::chart::phai_chart::Chart>); 4] = [
        ("cpu", format!("{:.0}%", edge(&pct(&p.cpu))), phai_sys::perf::cores_words(p.cores, p.cpus), minute(&[("ซีพียู", pct(&p.cpu))], 100.0, k)),
        ("mem", format!("{:.0}%", edge(&pct(&p.mem))), format!("ใช้ {:.0} MiB จาก {} MiB", edge(&pct(&p.mem)) / 100.0 * p.mem_total_kib as f64 / 1024.0, p.mem_total_kib / 1024), minute(&[("หน่วยความจำ", pct(&p.mem))], 100.0, k)),
        ("net", rate(edge(&p.rx) + edge(&p.tx)), format!("รับ {}", rate(edge(&p.rx))), minute(&[("รับ", p.rx.clone()), ("ส่ง", p.tx.clone())], top(0, &p.rx, &p.tx), k)),
        ("disk", rate(edge(&p.read) + edge(&p.written)), format!("อ่าน {}", rate(edge(&p.read))), minute(&[("อ่าน", p.read.clone()), ("เขียน", p.written.clone())], top(1, &p.read, &p.written), k)),
    ];
    // the second of two figures has a place of its own, so the first growing does not push it about
    l.set_text("net_sub2", format!("ส่ง {}", rate(edge(&p.tx))));
    l.set_text("disk_sub2", format!("เขียน {}", rate(edge(&p.written))));
    for (id, now, sub, chart) in cards {
        l.set_text(&format!("{id}_now"), now);
        l.set_text(&format!("{id}_sub"), sub);
        if let Some(ch) = chart {
            l.charts.insert(format!("{id}_graph"), ch);
        }
    }
}

/// The lists whose rows may be chosen or scrolled, kept in [`ServerView::lists`].
const LISTS: [&str; 6] = ["facts", "rows", "name_rows", "roles", "shares_list", "machines"];

/// Rows of words and what each is (a fact, a card's address), the words on the row's right.
fn pairs(rows: &[(String, String)]) -> Vec<Row> {
    rows.iter().enumerate().map(|(i, (k, v))| Row::new(format!("r{i}"), k.as_str()).cells([v.as_str()])).collect()
}

/// List `id` with `rows`, chosen and scrolled as it was left.
fn put(l: &mut Live, s: &ServerView, id: &str, rows: Vec<Row>) {
    let mut list = List::new(rows);
    if let Some(&(chosen, top)) = s.lists.get(id) {
        list.chosen = chosen.filter(|&c| c < list.rows.len());
        list.top = top.min(list.rows.len().saturating_sub(1));
    }
    l.lists.insert(id.into(), list);
}

/// The service chosen in เพิ่มบริการ (the first when none was).
pub fn role_chosen(s: &ServerView) -> usize {
    s.lists.get("roles").and_then(|l| l.0).unwrap_or(0).min(SERVER_ROLES.len() - 1)
}

/// What each page shows, put in `l` (its controls on other pages hidden).
fn body(l: &mut Live, s: &ServerView, page: usize) {
    for (id, pages) in BODY.iter().copied() {
        if !s.read || !pages.contains(&page) {
            l.hidden.insert(id.into());
        }
    }
    if !s.read || page != 1 {
        l.hidden.extend(PERF.iter().flat_map(|k| PERF_PARTS.iter().map(move |part| format!("{k}_{part}"))));
        l.hidden.extend(["net_sub2".into(), "disk_sub2".into()]);
    }
    if s.note.is_empty() {
        l.hidden.insert("note".into());
    } else {
        l.set_text("note", s.note.clone());
    }
    if !s.read {
        // nothing read yet: the page says so
        l.hidden.remove("intro");
        l.set_text("intro", "กำลังอ่านข้อมูลเครื่อง…");
        return;
    }
    let d = &s.data;
    match page {
        0 => {
            let (keep, sub) = match d.ok {
                Some(true) => ("ok", None),
                Some(false) => ("warn", Some(d.warnings.join(" · "))),
                None => ("bad", Some(if d.warnings.is_empty() { "ถาม phaid ไม่ได้".into() } else { d.warnings.join(" · ") })),
            };
            for k in ["ok", "warn", "bad"].into_iter().filter(|k| *k != keep) {
                l.hidden.insert(format!("status_{k}"));
                l.hidden.insert(format!("word_{k}"));
            }
            if let Some(sub) = sub.filter(|x| !x.is_empty()) {
                l.set_text("status_sub", sub);
            }
            let mut rows = pairs(&d.facts);
            if !d.services.is_empty() {
                rows.push(Row::heading("บริการ"));
                rows.extend(d.services.iter().map(|(name, on)| Row::new(format!("s-{name}"), name.as_str()).icon(if *on { "ok" } else { "close" }).cells([if *on { "ทำงาน" } else { "หยุด" }])));
            }
            put(l, s, "facts", rows);
        }
        1 => perf(l, s),
        2 => {
            l.set_text("intro", "เลือกบริการที่เครื่องนี้จะทำให้ออฟฟิศ แต่ละบริการมีค่าเริ่มต้นที่ใช้ได้ทันที");
            let rows = SERVER_ROLES
                .iter()
                .enumerate()
                .map(|(i, (name, about))| {
                    let on = d.roles.get(i).copied().flatten();
                    let programs = role_is_programs(SERVER_ROLE_NAMES[i]);
                    // what it is doing, or why it did not work, in the place of what it is for
                    let (doing, error) = d.role_words.get(i).map_or(("", ""), |w| (w.0.as_str(), w.1.as_str()));
                    let more = if error.is_empty() { about } else { error };
                    Row::new(SERVER_ROLE_NAMES[i], *name).more(more).icon(if on == Some(true) { "ok" } else { "add" }).cells(match on {
                        _ if !doing.is_empty() => vec![doing],
                        Some(true) if programs => vec!["ติดตั้งแล้ว"],
                        Some(true) => vec!["เปิดอยู่"],
                        Some(false) => vec![],
                        None => vec!["ไม่ทราบ"],
                    })
                })
                .collect();
            put(l, s, "roles", rows);
            let i = role_chosen(s);
            if let Some(list) = l.lists.get_mut("roles") {
                list.chosen = Some(i);
            }
            let on = d.roles.get(i).copied().flatten();
            let asked = on == Some(true) && s.confirm.as_deref() == Some(SERVER_ROLE_NAMES[i]);
            let name = SERVER_ROLES[i].0;
            l.set_text(
                "role_toggle",
                match (role_is_programs(SERVER_ROLE_NAMES[i]), asked, on) {
                    (true, true, _) => "ยืนยันถอนโปรแกรม".into(),
                    (true, _, Some(true)) => "ถอนโปรแกรม".into(),
                    (true, ..) => "ติดตั้งโปรแกรม".into(),
                    (_, true, _) => format!("ยืนยันปิด{name}"),
                    (_, _, Some(true)) => format!("ปิด{name}"),
                    _ => format!("เปิด{name}"),
                },
            );
            let busy = d.role_words.get(i).is_some_and(|w| !w.0.is_empty());
            if on.is_none() || busy {
                l.off.insert("role_toggle".into());
            }
        }
        3 => put(l, s, "rows", pairs(&d.network)),
        4 => put(l, s, "name_rows", pairs(&d.name_time)),
        5 => put(l, s, "rows", pairs(&d.users)),
        6 => {
            l.set_text("intro", "ไฟล์สำรองใน /var/backups/phai เข้ารหัสทุกไฟล์ (ทุกคืนเวลา 02:00 เก็บไว้ 7 วัน)");
            l.set_text("rows", "ยังไม่มีไฟล์สำรอง");
            put(l, s, "rows", d.backups.iter().map(|b| Row::new(b.as_str(), b.as_str()).icon("backup")).collect());
        }
        7 => {
            let v = if d.version.is_empty() { "-".to_string() } else { d.version.clone() };
            put(l, s, "rows", pairs(&[("รุ่นของระบบ".into(), v), ("วิธีอัปเดต".into(), "ศูนย์โปรแกรมไผ่ หน้าอัปเดต: จากเว็บไผ่หรือแฟลชไดรฟ์ (ลงลายเซ็นทุกชิ้น)".into())]));
        }
        8 => l.set_text("intro", "งานที่เครื่องทำอยู่จะหยุด ถามรหัสผ่านเจ้าของเครื่องก่อนทุกครั้ง"),
        9 => office(l, s),
        10 => {
            let host = d.name_time.first().map(|n| n.1.clone()).filter(|h| !h.is_empty()).unwrap_or_else(|| "phai-server".into());
            let on = d.roles.first().copied().flatten();
            l.set_text(
                "intro",
                match on {
                    Some(true) => "เปิดอยู่ เครื่องในออฟฟิศเปิดโฟลเดอร์ด้วยชื่อและรหัสผ่านของแต่ละคน",
                    Some(false) => "ปิดอยู่ เปิดแล้วเครื่อง Windows, Mac และ Linux ในออฟฟิศเปิดโฟลเดอร์เหล่านี้ได้",
                    None => "ถาม phaid ไม่ได้ หรือเครื่องนี้ยังไม่มีบริการแชร์ไฟล์",
                },
            );
            if on == Some(true) {
                l.set_text("share_how", format!("Windows: พิมพ์ \\\\{host} ใน File Explorer · Mac และ Linux: smb://{host}.local"));
            } else {
                l.hidden.insert("share_how".into());
            }
            let rows = d
                .shares
                .iter()
                .map(|sh| {
                    let name = if sh.display.is_empty() || sh.display == sh.name { sh.name.clone() } else { format!("{} ({})", sh.display, sh.name) };
                    Row::new(sh.name.as_str(), name).icon("folder").more(format!("{} · {}", sh.who, sh.dir))
                })
                .collect();
            put(l, s, "shares_list", rows);
        }
        _ => {}
    }
}

/// ออฟฟิศ: the PIN (three and three, as people read it aloud, its minutes and wrong tries) or how to
/// open one; the machines that joined, each with when, its delete button, and its row saying so
/// once it was pressed (a second press removes it).
fn office(l: &mut Live, s: &ServerView) {
    let off = ["intro", "pin_card", "pin", "pin_left", "pin_wrong", "pin_none", "pin_how", "machines_head", "machines"];
    let Some(o) = &s.data.office else {
        l.hidden.extend(off.map(String::from));
        return;
    };
    l.hidden.insert("office_none".into());
    l.set_text("intro", format!("เครื่องเดสก์ท็อปไผ่เข้าร่วมออฟฟิศ {} ได้ที่ แผงควบคุม > ออฟฟิศ ของเครื่องนั้น", o.server));
    match &o.pin {
        Some((digits, secs, wrong)) => {
            l.hidden.extend(["pin_none", "pin_how"].map(String::from));
            let shown = if digits.chars().count() == 6 && digits.is_ascii() { format!("{} {}", &digits[..3], &digits[3..]) } else { digits.clone() };
            l.set_text("pin", shown);
            l.set_text("pin_left", format!("ใช้ได้อีก {} นาที · ใช้ได้ครั้งเดียว", (secs + 59) / 60));
            if *wrong > 0 {
                l.set_text("pin_wrong", format!("ใส่ผิดแล้ว {wrong} ครั้ง (ครบ 3 ครั้ง PIN นี้ใช้ไม่ได้)"));
            } else {
                l.hidden.insert("pin_wrong".into());
            }
        }
        None => l.hidden.extend(["pin", "pin_left", "pin_wrong"].map(String::from)),
    }
    l.set_text("machines_head", format!("เครื่องในออฟฟิศ ({} เครื่อง)", o.machines.len()));
    let rows = o
        .machines
        .iter()
        .map(|(name, joined)| {
            let sure = s.confirm.as_deref() == Some(name.as_str());
            let w = crate::shell::when(*joined as i64);
            let said = if sure { "กดปุ่มลบอีกครั้งเพื่อเอาออก".to_string() } else { format!("เข้าร่วมเมื่อ {} {} {}", w.day, crate::shell::MONTHS[w.month], w.year_be()) };
            Row::new(name.as_str(), name.as_str()).icon(if sure { "error" } else { "disk" }).cells([said]).action("delete")
        })
        .collect();
    put(l, s, "machines", rows);
}

/// A press at (x, y) on one of the pages' lists: its row chosen (เพิ่มบริการ's button then acts on
/// it), kept in `s`; a machine's delete button asks for [`SrvCtl::Remove`]. None when it was not on a
/// list; Some(what it asks for) when it was.
pub fn press_list(r: Rect, s: &mut ServerView, x: i32, y: i32) -> Option<Option<SrvCtl>> {
    let mut l = live(s);
    let (c, hit) = FORM.press_list(r, &mut l, x, y, false, false)?;
    if c.id == "machines" {
        if let Some(phai_surface::list::ListHit::Action(i)) = hit {
            return Some(Some(SrvCtl::Remove(i)));
        }
    }
    if let Some(list) = l.lists.get(c.id) {
        if c.id == "roles" && list.chosen.is_some() && list.chosen != Some(role_chosen(s)) {
            // another service chosen: a first press of ปิด on the one before is forgotten
            s.confirm = None;
        }
        s.lists.insert(c.id.to_string(), (list.chosen.or(s.lists.get(c.id).and_then(|x| x.0)), list.top));
    }
    Some(None)
}

/// The wheel over one of the pages' lists: it scrolls, kept in `s`. False when not over one.
pub fn scroll(r: Rect, s: &mut ServerView, x: i32, y: i32, notches: i32) -> bool {
    let mut l = live(s);
    if !FORM.scroll(r, &mut l, x, y, notches) {
        return false;
    }
    for id in LISTS {
        if let Some(list) = l.lists.get(id) {
            let chosen = s.lists.get(id).and_then(|x| x.0);
            s.lists.insert(id.into(), (chosen, list.top));
        }
    }
    true
}

/// The page the window opens on: ประสิทธิภาพ.
pub const FIRST_PAGE: usize = 1;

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
        l.hidden.extend(["tools", "open_dhcp", "open_dns", "open_web", "open_sql", "open_mail", "open_vpn", "open_print", "open_cert"].map(String::from));
    }
    if page != 3 {
        l.hidden.extend(["open_net", "open_fw"].map(String::from));
    }
    if page != 5 {
        l.hidden.extend(["open_keys", "open_ssh"].map(String::from));
    }
    if page != 10 {
        l.hidden.insert("open_dir".into());
    }
    if page != 4 {
        l.hidden.extend(RENAME.map(String::from));
        l.hidden.extend(["open_clock", "open_cron"].map(String::from));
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
    // a machine started by an old BIOS, or a firmware that cannot be asked: no such button
    if page != 8 || !s.bios || !s.read {
        l.hidden.extend(["bios", "bios_note"].map(String::from));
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
    body(&mut l, s, page);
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
    let mut m = ServerManager { role: role_chosen(s), ..ServerManager::default() };
    clicked(&mut m, c);
    m.asked
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ประสิทธิภาพ follows the window (the owner, 2026-12-21, Server Manager maximized: "ด้านในมันน่าจะขยายตาม"): at
    /// every size the four cards together fill the room right of the side bar within the designed margins,
    /// each a half, the gaps kept; each graph stretches across its card and the value stays at its right.
    #[test]
    fn the_performance_cards_fill_the_window() {
        let [fw, fh] = FORM.size;
        for (w, h) in [(800, 600), (fw, fh), (1280, 800), (1920, 1080), (2560, 1440)] {
            let area = Rect::new(0, 0, w, h);
            let r = |id: &str| FORM.rect(area, id).unwrap();
            let (cpu, mem, net, disk) = (r("cpu_card"), r("mem_card"), r("net_card"), r("disk_card"));
            assert_eq!((cpu.x, net.x), (236, 236), "{w}: from the side bar");
            assert_eq!((mem.right(), disk.right()), (w - 24, w - 24), "{w}: to the right margin");
            assert_eq!((cpu.y, mem.y, net.bottom(), disk.bottom()), (64, 64, h - 36, h - 36), "{w}x{h}: top to bottom");
            assert_eq!((mem.x - cpu.right(), net.y - cpu.bottom()), (14, 14), "{w}: the gaps");
            assert!((cpu.w - mem.w).abs() <= 1 && (cpu.h - net.h).abs() <= 1, "{w}: halves {cpu:?} {mem:?}");
            for (k, card) in [("cpu", cpu), ("mem", mem), ("net", net), ("disk", disk)] {
                // two figures under the name: the second ends at the right
                let last = if matches!(k, "net" | "disk") { "sub2" } else { "sub" };
                let (g, now, sub) = (r(&format!("{k}_graph")), r(&format!("{k}_now")), r(&format!("{k}_{last}")));
                assert_eq!((g.x, g.right(), g.bottom()), (card.x + 16, card.right() - 16, card.bottom() - 12), "{w}: {k}'s graph across its card");
                assert_eq!((now.right(), sub.right()), (card.right() - 16, card.right() - 16), "{w}: {k}'s value at its right");
                assert!(card.contains(r(&format!("{k}_title")).x, r(&format!("{k}_title")).y), "{w}: {k}'s name in its card");
            }
        }
    }

    /// The form Studio wrote has a row for every page, in order, and a click on one shows it.
    #[test]
    fn the_form_s_rows_are_the_pages() {
        assert_eq!(PAGES[FIRST_PAGE], "perf");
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
        // into the BIOS: only where the firmware can be asked, and only on this page
        let bios = FORM.rect(r, "bios").unwrap();
        assert_eq!(click(r, &s, bios.x + 5, bios.y + 5), None);
        s.bios = true;
        assert_eq!(click(r, &s, bios.x + 5, bios.y + 5), Some(SrvCtl::Bios));
        s.page = 1;
        assert_ne!(click(r, &s, bios.x + 5, bios.y + 5), Some(SrvCtl::Bios));
        s.page = 8;
        assert!(live(&s).checked.contains("power"));
        assert_eq!(live(&s).text.get("title").map(String::as_str), Some("พลังงาน"));
    }

    /// ออฟฟิศ: เปิดรับเครื่องใหม่ alone while no PIN is open, PIN ใหม่ and ปิดรับ while one is;
    /// none of them where phai-link does not run, nor on another page; the PIN's words; the
    /// machines a list that scrolls, each with its delete button.
    #[test]
    fn the_office_page() {
        use crate::server::Office;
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
        // the PIN three and three, its minutes; wrong tries said only when there were some
        assert_eq!((l.text["pin"].as_str(), l.text["pin_left"].as_str()), ("123 456", "ใช้ได้อีก 10 นาที · ใช้ได้ครั้งเดียว"));
        assert!(l.hidden.contains("pin_wrong") && l.hidden.contains("pin_none"));
        s.data.office.as_mut().unwrap().pin = Some(("123456".into(), 61, 2));
        assert!(live(&s).text["pin_wrong"].contains("2 ครั้ง") && live(&s).text["pin_left"].contains("อีก 2 นาที"));
        // every machine in one list that scrolls; its delete button asks to remove that one
        let l = live(&s);
        assert_eq!(l.text["machines_head"], "เครื่องในออฟฟิศ (7 เครื่อง)");
        let list = &l.lists["machines"];
        assert_eq!(list.rows.len(), 7);
        assert!(list.rows.iter().all(|r| r.action == "delete"));
        let lr = FORM.rect(r, "machines").unwrap();
        // (the form draws it compact, its class)
        let h = phai_surface::list::row_height(&List { compact: true, ..list.clone() });
        let del = phai_surface::list::action_rect(Rect::new(lr.x, lr.y + h, lr.w, h), lr.w);
        assert_eq!(press_list(r, &mut s, del.x + 4, del.y + 4), Some(Some(SrvCtl::Remove(1))));
        assert_eq!(press_list(r, &mut s, lr.x + 40, lr.y + 4), Some(None), "the row itself: chosen, nothing asked");
        assert_eq!(press_list(r, &mut s, b.x + 5, b.y + 5), None, "not the list");
        // pressed once: its row says a second press removes it
        s.confirm = Some("desk-1".into());
        let row = &live(&s).lists["machines"].rows[1];
        assert_eq!((row.icon.as_str(), row.cells[0].as_str()), ("error", "กดปุ่มลบอีกครั้งเพื่อเอาออก"));
        // scrolled to the end, then the delete button there asks for the last machine
        assert!(scroll(r, &mut s, lr.x + 40, lr.y + 40, 10));
        let top = s.lists["machines"].1;
        assert!(top > 0);
        let last = phai_surface::list::action_rect(Rect::new(lr.x, lr.y + (6 - top as i32) * h, lr.w, h), lr.w);
        assert_eq!(press_list(r, &mut s, last.x + 4, last.y + 4), Some(Some(SrvCtl::Remove(6))));
        // no phai-link here: its words alone; another page
        s.data.office = None;
        let l = live(&s);
        assert!(l.hidden.contains("pin_new") && l.hidden.contains("machines") && l.hidden.contains("pin_card") && !l.hidden.contains("office_none"));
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
        for (id, cmd) in [("open_dhcp", "phai-roles dhcp"), ("open_dns", "phai-roles dns"), ("open_web", "phai-roles web"), ("open_sql", "phai-roles sql"), ("open_mail", "phai-roles mail"), ("open_vpn", "phai-roles vpn"), ("open_print", "phai-roles print"), ("open_cert", "phai-roles cert")] {
            let b = FORM.rect(r, id).unwrap();
            assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Open(cmd)));
            // under the roles' list, inside the window
            assert!(FORM.rect(r, "roles").unwrap().bottom() < b.y);
            assert!(b.bottom() <= r.bottom() - 24);
        }
        s.page = 0;
        assert!(["open_dhcp", "open_dns", "open_web", "open_sql", "open_mail", "open_vpn", "open_print", "open_cert", "open_net"].iter().all(|id| live(&s).hidden.contains(*id)));
    }

    /// เครือข่าย opens Phai Network, below the page's rows; on that page only.
    #[test]
    fn the_network_page_opens_phai_network() {
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, page: 3, ..ServerView::default() };
        s.data.network = (0..crate::server::NETWORK_ROWS).map(|i| (format!("eth{i}"), "กำหนดเอง 192.168.1.1/24 · สายต่ออยู่".to_string())).collect();
        let b = FORM.rect(r, "open_net").unwrap();
        assert!(!live(&s).hidden.contains("open_net"));
        let f = FORM.rect(r, "open_fw").unwrap();
        assert!(!live(&s).hidden.contains("open_fw") && f.x >= b.x + b.w, "beside เครือข่ายไผ่");
        assert_eq!(click(r, &s, f.x + 5, f.y + 5), Some(SrvCtl::Open("phai-roles fw")));
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Open("phai-roles net")));
        assert!(b.bottom() <= r.bottom() - 24);
        s.page = 2;
        assert!(live(&s).hidden.contains("open_net"));
    }

    /// ผู้ใช้และ SSH: รีโมทคำสั่งไผ่ beside กุญแจ SSH, on that page only.
    #[test]
    fn the_ssh_page_opens_phai_ssh() {
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, page: 5, ..ServerView::default() };
        let (k, b) = (FORM.rect(r, "open_keys").unwrap(), FORM.rect(r, "open_ssh").unwrap());
        assert!(!live(&s).hidden.contains("open_ssh") && b.x >= k.x + k.w);
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Open("phai-roles ssh")));
        s.page = 3;
        assert!(live(&s).hidden.contains("open_ssh"));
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
        let c = FORM.rect(r, "open_clock").unwrap();
        assert!(!l.hidden.contains("open_clock") && c.y > b.bottom(), "นาฬิกาไผ่ below เปลี่ยนชื่อ");
        assert_eq!(click(r, &s, c.x + 5, c.y + 5), Some(SrvCtl::Open("phai-roles time")));
        let j = FORM.rect(r, "open_cron").unwrap();
        assert!(!l.hidden.contains("open_cron") && j.x >= c.x + c.w, "ตั้งเวลาไผ่ beside นาฬิกาไผ่");
        assert_eq!(click(r, &s, j.x + 5, j.y + 5), Some(SrvCtl::Open("phai-roles cron")));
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
        // who may open which folder: ไดเรกทอรีไผ่, beside the switch
        let d = FORM.rect(r, "open_dir").unwrap();
        assert!(!live(&s).hidden.contains("open_dir") && d.x >= b.x + b.w && d.y == b.y);
        assert_eq!(click(r, &s, d.x + 5, d.y + 5), Some(SrvCtl::Open("phai-roles dir")));
        s.page = 2;
        assert!(live(&s).hidden.contains("share_toggle") && live(&s).hidden.contains("open_dir"));
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), None);
    }
    /// The pages' bodies are the form's: on each page what it shows lies inside the window and
    /// over nothing else shown (the status card holds its icon and words); the state's own icon
    /// and word only; nothing but "reading" before the data came; the note only with words.
    #[test]
    fn the_pages_bodies_are_the_form_s() {
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, ..ServerView::default() };
        s.data.ok = Some(false);
        s.data.warnings = vec!["ดิสก์เหลือน้อย".into()];
        s.data.facts = vec![("เครื่อง".into(), "phai-office".into())];
        s.data.services = vec![("ssh".into(), true), ("cron".into(), false)];
        s.data.roles = vec![Some(true), Some(false), None, None];
        s.note = "สำรองแล้ว".into();
        for page in (0..PAGES.len()).filter(|p| *p != 9) {
            s.page = page;
            let l = live(&s);
            let skip = |id: &str| PAGES.contains(&id) || ["divider", "title", "page"].contains(&id) || (id.starts_with("status_") || id.starts_with("word_")) && id != "status_sub";
            let shown: Vec<(&str, Rect)> = FORM.controls.iter().filter(|c| !l.hidden.contains(c.id) && !skip(c.id)).map(|c| (c.id, FORM.rect(r, c.id).unwrap())).collect();
            for (i, (a, ra)) in shown.iter().enumerate() {
                assert!(ra.x >= r.x && ra.right() <= r.right() && ra.y >= r.y && ra.bottom() <= r.bottom(), "page {page}: {a} outside");
                for (b, rb) in &shown[i + 1..] {
                    let inside_card = [a, b].iter().any(|id| **id == "status" || id.ends_with("_card"));
                    let meet = ra.x < rb.right() && rb.x < ra.right() && ra.y < rb.bottom() && rb.y < ra.bottom();
                    assert!(!meet || inside_card, "page {page}: {a} over {b}");
                }
            }
            assert_eq!(l.text.get("note").map(String::as_str), Some("สำรองแล้ว"));
        }
        // ภาพรวม: เตือน alone, what is wrong beside it, the facts then the services under a heading
        s.page = 0;
        let l = live(&s);
        assert!(!l.hidden.contains("word_warn") && l.hidden.contains("word_ok") && l.hidden.contains("status_bad"));
        assert_eq!(l.text["status_sub"], "ดิสก์เหลือน้อย");
        let facts = &l.lists["facts"].rows;
        assert_eq!(facts.len(), 4);
        assert!(facts[1].heading && facts[3].icon == "close" && facts[3].cells == ["หยุด"]);
        // phaid silent and the firewall gone: both said, the firewall first
        s.data.ok = None;
        s.data.warnings = vec![crate::server::firewall(Some(3)).1.unwrap().into(), "ถาม phaid ไม่ได้".into()];
        assert!(live(&s).text["status_sub"].starts_with("ไฟร์วอลล์ไม่ทำงาน"));
        // before the data came: only "reading"
        s.read = false;
        let l = live(&s);
        assert!(l.hidden.contains("facts") && !l.hidden.contains("intro") && l.text["intro"].starts_with("กำลังอ่าน"));
        // no note: hidden
        s.read = true;
        s.note.clear();
        assert!(live(&s).hidden.contains("note"));
    }

    /// ประสิทธิภาพ: each card's value now and what it is made of, its minute a chart with the
    /// seconds not come yet empty at the left; before the first second, no chart (its words say it
    /// measures); a rate's top never under 1 KB/s.
    #[test]
    fn the_performance_cards() {
        let mut s = ServerView { read: true, page: 1, ..ServerView::default() };
        let l = live(&s);
        assert!(l.charts.is_empty() && !l.hidden.contains("cpu_graph"));
        (s.perf.cpus, s.perf.cores) = (16, 10);
        s.perf.cpu = vec![0.25, 0.5];
        s.perf.rx = vec![10.0, 3000.0];
        s.perf.tx = vec![0.0, 0.0];
        let l = live(&s);
        // the figure goes with its line's edge, from the last reading but one to the last
        assert_eq!(l.text["cpu_now"], "25%");
        s.flow(1.0, 0.0);
        assert_eq!(live(&s).text["cpu_now"], "50%");
        assert_eq!(live(&s).text["net_now"], "3.0 KB/s");
        s.flow(0.0, 0.0);
        assert_eq!((l.text["net_sub"].as_str(), l.text["net_sub2"].as_str()), ("รับ 10 B/s", "ส่ง 0 B/s"));
        // what is sent is in the large figure too: its line is in the graph
        s.perf.tx = vec![0.0, 2000.0];
        s.flow(1.0, 0.0);
        assert_eq!((live(&s).text["net_now"].as_str(), live(&s).text["net_sub2"].as_str()), ("5.0 KB/s", "ส่ง 2.0 KB/s"));
        s.perf.tx = vec![0.0, 0.0];
        s.flow(0.0, 0.0);
        assert_eq!(l.text["cpu_sub"], "10 แกน 16 เธรด");
        let cpu = &l.charts["cpu_graph"];
        assert_eq!(cpu.data.values.len(), crate::server::PERF_KEPT);
        assert!(cpu.data.values[0][0].is_nan() && cpu.data.values[crate::server::PERF_KEPT - 1][0] == 50.0);
        assert_eq!(cpu.y.max, Some(100.0));
        let net = &l.charts["net_graph"];
        assert_eq!(net.data.headers, ["s", "รับ", "ส่ง"]);
        assert!((net.y.max.unwrap() - 3450.0).abs() < 0.01);
        assert!(!l.charts.contains_key("disk_graph"), "nothing read from the disk yet");
        // between two readings the graph flows: a minute wide always, its right edge from the last but one to the last
        let edge = |s: &ServerView| live(s).charts["cpu_graph"].view.unwrap();
        let (a, b) = edge(&s);
        assert!((b - a - (crate::server::PERF_SECONDS - 1) as f64).abs() < 1e-6 && a >= 0.0);
        s.flow(0.5, 0.033);
        assert!((edge(&s).1 - b - 0.5).abs() < 1e-6);
        s.flow(7.0, 0.033);
        assert!((edge(&s).1 - b - 1.0).abs() < 1e-6, "a reading late: it waits at the last, never past it");
        // a reading come: the lines are a second longer and the edge a second less along, so every second of them
        // stays where it was on the screen, drawn before the next flow or after it
        let mut f = ServerView { read: true, page: 1, ..ServerView::default() };
        let raw = |n: u64| crate::server::Raw { cpu_busy: n * n, cpu_total: n * 1000, mem_total_kib: 4, ..Default::default() };
        let mut last = f64::MIN;
        for n in 1..200u64 {
            f.reading(raw(n), 1.0);
            // seconds since the start at the right edge: only forward, never more than a step at once
            for slide in [None, Some(0.02), Some(0.5), Some(1.0), Some(1.03)] {
                if let Some(k) = slide {
                    f.flow(k, 0.03);
                }
                let at = n as f64 + f.perf_slide as f64;
                assert!(at >= last, "reading {n}: back from {last} to {at}");
                assert!(n == 1 || at - last <= 0.51, "reading {n}: a jump from {last} to {at}");
                last = at;
            }
        }
        // a rate's top follows little by little, and gets there
        let before = s.perf_tops[0];
        s.perf.rx.push(1e6);
        s.flow(0.0, 0.033);
        assert!(s.perf_tops[0] > before && s.perf_tops[0] < 1e6);
        for _ in 0..200 {
            s.flow(0.0, 0.033);
        }
        assert!((s.perf_tops[0] - 1.15e6).abs() < 1.0);
        // how often: by how wide the graphs are
        assert_eq!(flow_every(3000.0).as_millis(), 33);
        assert_eq!(flow_every(100.0).as_millis(), 100);
        assert_eq!(graphs(Rect::new(0, 0, 860, 540)).len(), 4);
        s.page = 0;
        assert!(live(&s).hidden.contains("cpu_graph") && live(&s).hidden.contains("disk_card"));
    }

    /// เพิ่มบริการ: a service chosen in the list, the button turns that one on or off (off asked
    /// twice, forgotten when another is chosen); none for one phaid has not said about.
    #[test]
    fn the_roles_list_and_its_button() {
        let r = Rect::new(100, 50, 860, 540);
        let mut s = ServerView { read: true, page: 2, ..ServerView::default() };
        s.data.roles = vec![Some(true), Some(false), None, Some(false), None];
        let b = FORM.rect(r, "role_toggle").unwrap();
        assert_eq!(live(&s).text["role_toggle"], "ปิดแชร์ไฟล์", "the first chosen at the start");
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Role(0)));
        s.confirm = Some("files".into());
        assert_eq!(live(&s).text["role_toggle"], "ยืนยันปิดแชร์ไฟล์");
        // the second row chosen: its button, the first's ยืนยัน forgotten
        let list = FORM.rect(r, "roles").unwrap();
        let h = phai_surface::list::row_height(&live(&s).lists["roles"]);
        assert_eq!(press_list(r, &mut s, list.x + 40, list.y + h + h / 2), Some(None));
        assert_eq!(role_chosen(&s), 1);
        assert!(s.confirm.is_none());
        assert_eq!(live(&s).text["role_toggle"], format!("เปิด{}", SERVER_ROLES[1].0));
        assert_eq!(click(r, &s, b.x + 5, b.y + 5), Some(SrvCtl::Role(1)));
        // the third: phaid has not said, no button to press
        assert_eq!(press_list(r, &mut s, list.x + 40, list.y + 2 * h + h / 2), Some(None));
        assert!(live(&s).off.contains("role_toggle"));
        // the fourth, the mail role: more roles than the list shows, the rest scrolled to
        assert_eq!(press_list(r, &mut s, list.x + 40, list.y + 3 * h + h / 2), Some(None));
        assert_eq!(role_chosen(&s), 3);
        assert_eq!(live(&s).text["role_toggle"], "เปิดอีเมลของออฟฟิศ");
        assert_eq!(press_list(r, &mut s, b.x + 5, b.y + 5), None, "not a list");
    }

    /// โปรแกรมสำนักงาน: installed and removed, not turned on; no press while it works, and why
    /// it did not work in its row.
    #[test]
    fn the_programs_role_installs() {
        let i = SERVER_ROLE_NAMES.iter().position(|n| *n == "apps").unwrap();
        let mut s = ServerView { read: true, page: 2, ..ServerView::default() };
        s.data.roles = vec![Some(false); SERVER_ROLES.len()];
        s.data.role_words = vec![Default::default(); SERVER_ROLES.len()];
        s.lists.insert("roles".into(), (Some(i), 0));
        assert_eq!(live(&s).text["role_toggle"], "ติดตั้งโปรแกรม");
        s.data.role_words[i].0 = "กำลังติดตั้ง".into();
        let l = live(&s);
        assert!(l.off.contains("role_toggle") && l.lists["roles"].rows[i].cells == ["กำลังติดตั้ง"]);
        s.data.role_words[i] = (String::new(), "ที่ว่างในดิสก์ไม่พอ".into());
        let l = live(&s);
        assert!(!l.off.contains("role_toggle") && l.lists["roles"].rows[i].more == "ที่ว่างในดิสก์ไม่พอ");
        s.data.role_words[i].1.clear();
        s.data.roles[i] = Some(true);
        assert_eq!(live(&s).text["role_toggle"], "ถอนโปรแกรม");
        s.confirm = Some("apps".into());
        assert_eq!(live(&s).text["role_toggle"], "ยืนยันถอนโปรแกรม");
    }
}
