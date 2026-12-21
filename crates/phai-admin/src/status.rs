//! สถานะ (/phai/): the page is the form status.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html; this file fills it. The form itself is in status_ui.rs, which Phai Studio
//! writes from status.phf. The big word is ปกติ or เตือน with why; the machine's facts a list
//! turned off whose rows have one cell each (written as a table); the QR the picture of
//! /phai/qr.svg (HTTPS where the machine has it). ขอบคุณ posts to /phai/thanks, which sends the page there;
//! ดาวน์โหลดใบรับรองของเครื่องนี้ posts there too and is answered with the machine's authority (ca.rs).

use crate::status_ui::FORM;
use crate::Status;
use phai_surface::{html, List, Row};

/// Whether a POST of the page pressed ดาวน์โหลดใบรับรองของเครื่องนี้ (its other button, ขอบคุณ,
/// goes on to /phai/thanks).
pub fn cert_pressed(raw: &str) -> bool {
    let mut live = FORM.live();
    html::post(&FORM, &mut live, raw).is_some_and(|c| c.id == "cert")
}

/// The status page's big word: ปกติ, or เตือน and why.
pub fn verdict(s: &Status) -> (&'static str, Vec<&'static str>) {
    let mut why = Vec::new();
    if s.machine.memory.used_percent() >= 90 {
        why.push("หน่วยความจำใกล้เต็ม");
    }
    if s.machine.load[1] > 4.0 {
        why.push("เครื่องทำงานหนักมาตลอด 5 นาที");
    }
    (if why.is_empty() { "ปกติ" } else { "เตือน" }, why)
}

/// The page's body for machine `s`, at `address` (the page's own: https:// where the machine has
/// HTTPS, the name as asked), with the machine's authority (`ca`, DER) under the QR.
pub fn body(s: &Status, address: &str, ca: Option<&[u8]>) -> String {
    let m = &s.machine;
    let mut live = FORM.live();
    let (_, why) = verdict(s);
    if !why.is_empty() {
        live.hidden.insert("fine".into());
        live.hidden.remove("warn");
        live.hidden.remove("why");
        live.set_text("why", why.join("\n"));
    }
    let mib = |k: u64| k / 1024;
    let facts = [
        ("ชื่อเครื่อง", "office", m.hostname.clone()),
        ("ระบบ", "settings", phai_sys::thai_first(&m.os.name)),
        ("ติดตั้งอยู่ที่", "disk", match &s.installed_on {
            Some(d) => format!("ดิสก์ {d}"),
            None => "รันจากแผ่น ยังไม่ได้ติดตั้ง".to_string(),
        }),
        ("เปิดมาแล้ว", "clock", phai_sys::duration_th(m.uptime_seconds)),
        ("หน่วยความจำ", "memory", format!("ใช้ {} จาก {} MiB ({}%)", mib(m.memory.used_kib()), mib(m.memory.total_kib), m.memory.used_percent())),
        ("ภาระเครื่อง", "network", format!("{:.2} · {:.2} · {:.2} (1, 5, 15 นาที)", m.load[0], m.load[1], m.load[2])),
        ("ตัวดูแลระบบ", "user", format!("ทำงานอยู่ ใช้ {} KiB", s.phaid_rss_kib)),
    ];
    let rows = facts.into_iter().map(|(k, icon, v)| Row { id: k.into(), words: k.into(), icon: icon.into(), cells: vec![v], ..Row::default() }).collect();
    live.lists.insert("facts".into(), List::new(rows));
    live.off.insert("facts".into());
    live.set_text("qr", "/phai/qr.svg");
    live.set_text("address", address);
    crate::ca::fill(&mut live, ca);
    html::page_with_icons(&FORM, &live, "/phai/thanks", &[], |n| crate::icons::icon(n, 20))
}
