//! รหัสกู้คืน (docs/phai-security-draft.md, ห0): the page is the form spare.phf, designed in Phai Studio, written as plain
//! HTML by phai_surface::html; this file fills it. An admin with no recovery codes left (never given any, or all of
//! them used) gets ten new ones after the phone's code, writes them down, and types one back; only then are they kept
//! and the pages opened. The form itself is in spare_ui.rs, which Phai Studio writes from spare.phf.

use crate::spare_ui::FORM;
use phai_surface::html;

/// The page's body: the codes, the `ask`th of them (from 0) asked back, and what was wrong.
pub fn body(codes: &[String], ask: usize, said: Option<&str>) -> String {
    let mut live = FORM.live();
    for (i, c) in codes.iter().enumerate() {
        live.set_text(&format!("c{}", i + 1), format!("{}. {c}", i + 1));
    }
    let words = FORM.get("ask").map_or("", |c| c.text).replace("{n}", &(ask + 1).to_string());
    live.set_text("ask", words);
    if let Some(w) = said {
        live.hidden.remove("said");
        live.set_text("said", w);
    }
    html::page_with_icons(&FORM, &live, "/phai/spare", &[], |n| crate::icons::icon(n, 20))
}
