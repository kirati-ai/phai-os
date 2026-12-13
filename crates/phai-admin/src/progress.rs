//! กำลังติดตั้ง: the page is the form progress.phf, designed in Phai Studio, written as plain HTML by
//! phai_surface::html; this file fills it from the install's progress. The form itself is in
//! progress_ui.rs, which Phai Studio writes from progress.phf. At the end its button posts to
//! /phai/power as that page's ทำเลย (`do=restart`, `button=sure`): one press restarts.

use crate::progress_ui::FORM;
use crate::Progress;
use phai_surface::html;

/// The page's body at `p`.
pub fn body(p: &Progress) -> String {
    let mut live = FORM.live();
    match p.finished {
        None => {
            let steps = p.steps.max(1);
            live.set_text("step", format!("ขั้นที่ {} จาก {steps}", p.step));
            live.value.insert("bar".into(), p.step.min(steps) as f32 / steps as f32);
        }
        Some(Ok(secs)) => {
            live.set_text("title", "ติดตั้งเสร็จแล้ว");
            live.hidden.remove("done");
            live.set_text("step", format!("ใช้เวลา {} นาที {} วินาที", secs / 60, secs % 60));
            live.set_text("note", "เอาแผ่นออก แล้วกดเริ่มเครื่องใหม่");
            live.hidden.insert("bar".into());
            live.hidden.remove("sure");
        }
        Some(Err(())) => {
            live.set_text("title", "ติดตั้งไม่สำเร็จ");
            live.hidden.remove("said");
            for id in ["step", "bar"] {
                live.hidden.insert(id.into());
            }
            live.set_text("note", "เปิดหน้า ติดตั้ง อีกครั้งเพื่อติดตั้งใหม่ ระบบจะเริ่มใหม่ทั้งหมด");
        }
    }
    let fields: &[(&str, &str)] = if matches!(p.finished, Some(Ok(_))) { &[("do", "restart")] } else { &[] };
    html::page_with_icons(&FORM, &live, "/phai/power", fields, |n| crate::icons::icon(n, 20))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn while_it_runs_and_after() {
        let p = body(&Progress { step: 3, steps: 12, finished: None });
        assert!(p.contains("ขั้นที่ 3 จาก 12") && p.contains("<progress max=\"100\" value=\"25\">") && !p.contains("value=\"sure\""));
        let done = body(&Progress { step: 12, steps: 12, finished: Some(Ok(125)) });
        assert!(done.contains("ใช้เวลา 2 นาที 5 วินาที") && done.contains("name=\"do\" value=\"restart\"") && done.contains("value=\"sure\""));
        assert!(done.contains("action=\"/phai/power\""));
        let failed = body(&Progress { step: 4, steps: 12, finished: Some(Err(())) });
        assert!(failed.contains("ติดตั้งไม่สำเร็จ") && failed.contains("install.log") && !failed.contains("value=\"sure\"") && !failed.contains("<progress"));
    }
}
