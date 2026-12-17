//! ภาพรวม (Dash): the machine's last hour, today's people and the last nightly backups, as charts, from phaid's
//! `status` and `history` asked with the session phaid passed (`Phai-Session`; docs/admin.md 6).
//! The page is dash.phs and the form's code dash_ui.rs, both written by Phai Studio from dash.phf.
//!
//! What if: no session (the page reached without phaid's door) or phaid refuses it: nothing of the machine is shown,
//! only words saying so; phaid not answering: the same, the charts hidden; an hour with gaps (phaid started again, a
//! minute unread): the gaps stay gaps (NaN), never drawn as 0; a night that failed: its bar empty and its words under
//! the chart, one line a night; a reply with more than the documented counts: only the first 60 minutes, 24 hours and
//! 7 nights are read.

use crate::phs_site::prelude::*;
use phai_json::Value;
use phs_form::{Chart, Control, Ui};

include!("dash_ui.rs");

#[derive(Default)]
pub struct Dash {}

/// The charts on the form, in its order.
const CHARTS: [&str; 4] = ["machine", "net", "people", "nights"];

impl DashEvents for Dash {
    fn load(&mut self, ui: &mut Ui, _db: &Db) -> Result<()> {
        let session = ui.header("Phai-Session").unwrap_or("").to_string();
        let asked = if session.is_empty() { Err("no session".to_string()) } else { crate::phs_site::site::ask_phaid("status", &session).and_then(|s| Ok((s, crate::phs_site::site::ask_phaid("history", &session)?))) };
        let (status, history) = match asked {
            Ok(two) => two,
            Err(why) => {
                eprintln!("phai-admin-site: {why}");
                ui.set_text("said", "อ่านข้อมูลของเครื่องไม่ได้ ลองเข้าใหม่จากหน้าหลังบ้าน");
                ui.show("said", true);
                ui.show("facts", false);
                for c in CHARTS {
                    ui.show(c, false);
                }
                return Ok(());
            }
        };
        ui.set_text("facts", facts(&status));
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let offset = phai_sys::tz::local_offset(now as i64) as i64;
        let form = ui.form();
        let words = |id: &str| form.get(id).map(|c| c.text.to_string()).unwrap_or_default();
        let (machine, net) = hour_charts(&history, offset, &words("machine"), &words("net"));
        ui.set_chart("machine", machine);
        ui.set_chart("net", net);
        ui.set_chart("people", people_chart(&history, &words("people")));
        let (nights, failed) = nights_chart(&history, &words("nights"));
        ui.set_chart("nights", nights);
        if !failed.is_empty() {
            ui.set_text("nights_said", failed.join("\n"));
            ui.show("nights_said", true);
        }
        Ok(())
    }
}

/// The line over the charts: how long it has run, its load, its memory.
fn facts(status: &Value) -> String {
    match phai_ipc::status::from_value(status) {
        Some((m, _)) => {
            let used = if m.memory.total_kib > 0 { m.memory.total_kib.saturating_sub(m.memory.available_kib) * 100 / m.memory.total_kib } else { 0 };
            // each fact kept whole on a narrow screen: a line breaks only between them (a word joiner inside
            // หน่วยความจำ, whose parts are words of their own to a browser, and no-break spaces before numbers)
            let keep = |s: String| s.replace(' ', "\u{a0}");
            let facts = [m.hostname.clone(), keep(format!("เปิดมา {}", phai_sys::duration_th(m.uptime_seconds))), keep(format!("โหลด {:.2}", m.load[0])), keep(format!("หน่วย\u{2060}ความ\u{2060}จำ {used} %"))];
            facts.join(" · ")
        }
        None => "อ่านสถานะของเครื่องไม่ได้".into(),
    }
}

/// A chart of `kind` titled `title`, its categories named `head` and its series `series`.
fn chart(kind: &str, title: &str, head: &str, series: &[&str]) -> Chart {
    let mut c = Chart::new();
    c.set("chart_type", kind);
    c.set("text", title);
    c.set("legend", if series.len() > 1 { "true" } else { "false" });
    c.data.headers = std::iter::once(head).chain(series.iter().copied()).map(str::to_string).collect();
    c
}

fn numbers(v: Option<&Value>, most: usize) -> Vec<f64> {
    v.and_then(Value::as_array).unwrap_or(&[]).iter().take(most).map(|x| x.as_f64().unwrap_or(f64::NAN)).collect()
}

/// The last hour: CPU and memory in per cent, the network in KB a second; each minute named by its local time.
fn hour_charts(h: &Value, offset: i64, machine: &str, net: &str) -> (Chart, Chart) {
    let minutes: Vec<u64> = h.get("minutes").and_then(Value::as_array).unwrap_or(&[]).iter().take(60).filter_map(Value::as_u64).collect();
    let (cpu, mem, bytes) = (numbers(h.get("cpu"), 60), numbers(h.get("mem"), 60), numbers(h.get("net"), 60));
    let mut a = chart("line", machine, "เวลา", &["CPU", "หน่วยความจำ"]);
    a.set("value_min", "0");
    a.set("value_max", "100");
    let mut b = chart("area", net, "เวลา", &["รับและส่ง"]);
    b.set("value_min", "0");
    for (i, m) in minutes.iter().enumerate() {
        let t = (*m as i64 * 60 + offset).rem_euclid(86400);
        let label = format!("{:02}:{:02}", t / 3600, t / 60 % 60);
        let at = |v: &[f64]| v.get(i).copied().unwrap_or(f64::NAN);
        a.add_point(&label, &[at(&cpu) * 100.0, at(&mem) * 100.0]);
        b.add_point(&label, &[at(&bytes) / 1000.0]);
    }
    (a, b)
}

/// Today's people by the hour, up to this hour (hours to come are null in the reply and left out).
fn people_chart(h: &Value, title: &str) -> Chart {
    let mut c = chart("column", title, "ชั่วโมง", &["คน"]);
    c.set("value_min", "0");
    let mut most = 0;
    for (hour, n) in h.get("people").and_then(Value::as_array).unwrap_or(&[]).iter().take(24).enumerate() {
        if let Some(n) = n.as_u64() {
            most = most.max(n);
            c.add_point(&format!("{hour:02}"), &[n as f64]);
        }
    }
    // people are whole: a step of at least one, about five steps up the axis
    c.set("value_step", &most.div_ceil(5).max(1).to_string());
    c.set("value_max", &(most.div_ceil(5).max(1) * 5).to_string());
    c
}

const MONTHS: [&str; 12] = ["ม.ค.", "ก.พ.", "มี.ค.", "เม.ย.", "พ.ค.", "มิ.ย.", "ก.ค.", "ส.ค.", "ก.ย.", "ต.ค.", "พ.ย.", "ธ.ค."];

/// `2026-12-17` as `17 ธ.ค.`; another shape as it is.
fn thai_day(date: &str) -> String {
    let mut p = date.split('-');
    match (p.next(), p.next().and_then(|m| m.parse::<usize>().ok()), p.next().and_then(|d| d.parse::<u32>().ok())) {
        (Some(_), Some(m @ 1..=12), Some(d)) => format!("{d} {}", MONTHS[m - 1]),
        _ => date.to_string(),
    }
}

/// The last nights' backups in MiB (a failed night has no bar), and a line for each night that failed.
fn nights_chart(h: &Value, title: &str) -> (Chart, Vec<String>) {
    let mut c = chart("column", title, "คืน", &["ขนาด"]);
    c.set("value_min", "0");
    let mut failed = Vec::new();
    let nights = h.get("nights").and_then(Value::as_array).unwrap_or(&[]);
    for n in nights.iter().take(7) {
        let day = thai_day(n.get("date").and_then(Value::as_str).unwrap_or(""));
        if n.get("ok").and_then(Value::as_bool) == Some(true) {
            c.add_point(&day, &[n.get("bytes").and_then(Value::as_u64).unwrap_or(0) as f64 / 1048576.0]);
        } else {
            c.add_point(&day, &[f64::NAN]);
            failed.push(format!("คืน {day} สำรองไม่สำเร็จ: {}", n.get("why").and_then(Value::as_str).unwrap_or("")));
        }
    }
    if nights.is_empty() {
        failed.push("ยังไม่มีการสำรองข้อมูลรายคืน".into());
    }
    (c, failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What phaid's history gives becomes the charts: per cent, KB, local times, gaps kept, failed nights said.
    #[test]
    fn history_becomes_charts() {
        let h = phai_json::parse(
            r#"{"minutes":[29000000,29000001],"cpu":[0.25,null],"mem":[0.5,0.5],"net":[2000,null],"cpus":2,"mem_total_kib":1,
            "people":[0,3,null],"nights":[{"date":"2026-12-16","ok":true,"bytes":2097152,"ms":1,"why":""},{"date":"2026-12-17","ok":false,"bytes":0,"ms":0,"why":"no room"}]}"#,
        )
        .unwrap();
        let (a, b) = hour_charts(&h, 7 * 3600, "m", "n");
        // 29000000 minutes = 1,740,000,000 s: 21:20 UTC, 04:20 the next day in Thailand
        assert_eq!(a.data.labels, ["04:20", "04:21"]);
        assert_eq!(a.data.values[0], [25.0, 50.0]);
        assert!(a.data.values[1][0].is_nan() && b.data.values[1][0].is_nan(), "a minute unread stays a gap");
        assert_eq!(b.data.values[0], [2.0]);
        let p = people_chart(&h, "p");
        assert_eq!((p.data.labels.clone(), p.data.values.clone()), (vec!["00".to_string(), "01".into()], vec![vec![0.0], vec![3.0]]));
        let (n, failed) = nights_chart(&h, "x");
        assert_eq!(n.data.labels, ["16 ธ.ค.", "17 ธ.ค."]);
        assert_eq!(n.data.values[0], [2.0]);
        assert_eq!(failed, ["คืน 17 ธ.ค. สำรองไม่สำเร็จ: no room"]);
        assert_eq!(nights_chart(&phai_json::parse("{}").unwrap(), "x").1, ["ยังไม่มีการสำรองข้อมูลรายคืน"]);
    }
}
