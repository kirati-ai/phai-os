//! The boot screen and its trouble page from boot.phf (designed in Phai Studio): what phai-splash
//! (and phai-display's first frame) shows, filled here; Studio writes boot_ui.rs.

use crate::boot_ui::FORM;
use phai_surface::Live;

/// The words of the form, in the language shown, and its sheet.
fn base(en: bool) -> Live {
    let mut l = Live::default();
    crate::boot_ui::set_language(&mut l, if en { "en" } else { "th" });
    l.css = crate::boot_ui::sheet();
    l
}

/// The boot screen in English (`en`) or Thai: boot.phf's words from its .en.phs, and this file's own.
/// phai-splash speaks English on the installer's CD, where no language has been chosen yet (the
/// owner, 2026-12-21: "ตรงโหลด driver เอาเป็น ภาษาอังกฤษ"), and on a machine whose person chose it.
pub fn speak(en: bool) {
    phai_surface::words::set_language(if en { "en" } else { "" });
}

/// Whether the screen speaks English now.
fn english() -> bool {
    phai_surface::words::language() == "en"
}

/// The trouble page's controls, hidden on the boot screen.
const TROUBLE: [&str; 10] = ["trouble", "trouble_mark", "trouble_title", "trouble_what", "key_enter", "say_enter", "key_r", "say_r", "key_console", "say_console"];
/// The boot screen's, hidden on the trouble page.
const SCREEN: [&str; 8] = ["mark", "bar", "percent", "status", "step", "failed_1", "failed_2", "failed_3"];

/// The boot screen: the bar `k` full (0 to 1), its liquid flowing with `phase` (seconds), `status`
/// what is being done (Thai), `step` the step's own name, quieter; what did not start in amber, the
/// last two and how many more (the boot goes on).
pub fn screen(k: f32, phase: f32, status: &str, step: &str, failed: &[String]) -> Live {
    screen_in(english(), k, phase, status, step, failed)
}

/// [`screen`] in English (`en`) or Thai.
pub fn screen_in(en: bool, k: f32, phase: f32, status: &str, step: &str, failed: &[String]) -> Live {
    let mut l = base(en);
    l.hidden.extend(TROUBLE.map(String::from));
    l.hidden.insert("trouble_log".into());
    let k = if k.is_finite() { k.clamp(0.0, 1.0) } else { 0.0 };
    l.value.insert("bar".into(), k);
    l.phase = phase;
    l.set_text("percent", format!("{}%", (k * 100.0).round() as i32));
    l.set_text("status", status);
    if step.is_empty() {
        l.hidden.insert("step".into());
    } else {
        l.set_text("step", step);
    }
    let shown: Vec<String> = failed.iter().rev().take(2).rev().cloned().chain((failed.len() > 2).then(|| if en { format!("and {} more", failed.len() - 2) } else { format!("และอีก {} อย่าง", failed.len() - 2) })).collect();
    for i in 0..3 {
        let id = format!("failed_{}", i + 1);
        match shown.get(i) {
            Some(f) => l.set_text(&id, f.clone()),
            None => {
                l.hidden.insert(id);
            }
        }
    }
    l
}

/// The trouble page: `title` what happened; `failed` the steps that did not start; `live`, from
/// the CD (no recovery entry to start once: hold Shift).
pub fn trouble(title: &str, failed: &[String], live: bool) -> Live {
    trouble_in(english(), title, failed, live)
}

/// [`trouble`] in English (`en`) or Thai.
pub fn trouble_in(en: bool, title: &str, failed: &[String], live: bool) -> Live {
    let mut l = base(en);
    l.hidden.extend(SCREEN.map(String::from));
    l.set_text("trouble_title", title);
    let what = match (failed.is_empty(), en) {
        (true, false) => "ไม่มีส่วนใดแจ้งว่าเริ่มไม่สำเร็จ รายละเอียดอยู่ในข้อความของระบบ".to_string(),
        (true, true) => "Nothing said it did not start; the details are in the system's messages".to_string(),
        (false, false) => format!("ที่เริ่มไม่สำเร็จ: {}", failed.join(", ")),
        (false, true) => format!("Did not start: {}", failed.join(", ")),
    };
    l.set_text("trouble_what", what);
    if live {
        l.set_text("say_r", if en { "Restart, hold Shift and choose recovery" } else { "เริ่มเครื่องใหม่ แล้วกด Shift ค้างไว้ เลือก recovery" });
    }
    l
}

/// `l` drawn over the whole screen of `c` (its green ground already there).
pub fn draw(c: &mut crate::canvas::Canvas, look: &mut crate::shell::Look, l: &Live) {
    let area = crate::shell::to_surface(c.logical());
    phai_surface::draw(&mut crate::shell::Surface { c, look }, &FORM, area, l, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_surface::Rect;

    /// The boot screen: its bar and percent, the step under the words only when there is one, the
    /// last two that did not start and how many more; in the middle of any screen; the trouble
    /// page's controls hidden, and the other way round.
    #[test]
    fn the_boot_screen_and_its_trouble_page() {
        let failed: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        let l = screen(0.426, 1.0, "กำลังเริ่มเครือข่าย", "networking", &failed);
        assert_eq!((l.value["bar"], l.text["percent"].as_str()), (0.426, "43%"));
        assert_eq!((l.text["failed_1"].as_str(), l.text["failed_2"].as_str(), l.text["failed_3"].as_str()), ("c", "d", "และอีก 2 อย่าง"));
        assert!(TROUBLE.iter().all(|id| l.hidden.contains(*id)));
        let l = screen(f32::NAN, 0.0, "เริ่ม", "", &[]);
        assert_eq!(l.text["percent"], "0%");
        assert!(l.hidden.contains("step") && l.hidden.contains("failed_1"));
        // the mark and the bar in the middle at 1280 x 800 and at 1920 x 1080
        for (w, h) in [(1280, 800), (1920, 1080), (1024, 768)] {
            let area = Rect::new(0, 0, w, h);
            let m = FORM.rect(area, "mark").unwrap();
            let b = FORM.rect(area, "bar").unwrap();
            assert_eq!((m.x + m.w / 2, b.x + b.w / 2), (w / 2, w / 2));
            assert!(m.bottom() < b.y && b.bottom() < h, "{w}x{h}");
        }
        let t = trouble("เข้าเดสก์ท็อปไม่สำเร็จ", &["networking".into()], true);
        assert!(SCREEN.iter().all(|id| t.hidden.contains(*id)));
        assert_eq!(t.text["trouble_what"], "ที่เริ่มไม่สำเร็จ: networking");
        assert!(t.text["say_r"].contains("Shift"));
        assert!(trouble("x", &[], false).text["trouble_what"].starts_with("ไม่มีส่วนใด"));
        // in English (the installer's CD): the form's words and this file's own
        let l = screen_in(true, 0.5, 0.0, "Loading drivers", "hwdrivers", &failed);
        let t = trouble_in(true, "The desktop did not start", &["networking".into()], true);
        assert_eq!(l.text["failed_3"], "and 2 more");
        assert_eq!((t.text["trouble_what"].as_str(), t.text["say_r"].as_str()), ("Did not start: networking", "Restart, hold Shift and choose recovery"));
        assert_eq!(t.designed(FORM.get("say_enter").unwrap()), "Try the desktop again", "the form's words from its .en.phs");
        assert_eq!(trouble_in(false, "x", &[], true).designed(FORM.get("say_enter").unwrap()), FORM.get("say_enter").unwrap().text);
        // the card's words inside the card
        let area = Rect::new(0, 0, 1280, 800);
        let card = FORM.rect(area, "trouble").unwrap();
        for c in FORM.controls.iter().filter(|c| c.id.starts_with("trouble_") || c.id.starts_with("key_") || c.id.starts_with("say_")) {
            let r = FORM.rect(area, c.id).unwrap();
            assert!(r.x >= card.x && r.right() <= card.right() && r.y >= card.y && r.bottom() <= card.bottom(), "{}", c.id);
        }
    }
}
