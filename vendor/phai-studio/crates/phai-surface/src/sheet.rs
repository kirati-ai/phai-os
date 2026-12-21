//! A form's look from CSS, read by phai-theme as Windows forms' sheets are (the owner, 2026-12-06:
//! "css ต่างกัน แต่ properties และ method ไม่ต่างกัน"): Phai OS's own look is a sheet,
//! `phai:os` (phai-theme's `themes/phai-os.css`, where every built-in sheet lives), and a project's sheet ([`crate::Live::css`]) is laid over it, saying
//! only what it changes. Its rules go by the control's kind (`button`), its classes (`.primary`),
//! its id (`#ok`) and its state (`:hover`, `:checked`); the more particular wins, as in a browser.

use std::sync::{Arc, OnceLock};

pub use phai_theme::{flatten, Color, Grove, Query, State, Style, Theme as Sheet, ThemeError};

use crate::Control;

/// Phai OS's own look, as CSS: `phai:os`, kept with the other built-in sheets in phai-theme (it
/// was this crate's `themes/phai-glass.css` until the theme gallery, 2026-12-07).
pub const PHAI_GLASS_CSS: &str = phai_theme::PHAI_OS_CSS;

/// Phai OS's own sheet, read once, as the person's look now has it ([`crate::look`]).
pub fn glass() -> Arc<Sheet> {
    static GLASS: OnceLock<Arc<Sheet>> = OnceLock::new();
    let own = GLASS.get_or_init(|| Arc::new(Sheet::parse(PHAI_GLASS_CSS).expect("phai:os reads")));
    crate::look::follow(own).unwrap_or_else(|| own.clone())
}

/// A project's sheet as the person's look now has it (its variables over the sheet's own): the
/// sheet itself when no look is set. Every reading of a project's sheet goes through here.
pub fn followed(project: Option<&Sheet>) -> Option<Arc<Sheet>> {
    let p = project?;
    Some(crate::look::follow(p).unwrap_or_else(|| Arc::new(p.clone())))
}

/// A form's sheet from its theme's words and its controls' own (`THEME_CSS`, `OWN_CSS` of its
/// `_ui.rs`), the own last so it wins; None when both are empty or it cannot be read (Phai OS's own
/// look then; Studio says what is wrong in the sheet when it is designed).
pub fn layered(theme: &str, own: &str) -> Option<Arc<Sheet>> {
    if theme.trim().is_empty() && own.trim().is_empty() {
        return None;
    }
    Sheet::parse(&format!("{theme}\n{own}")).ok().map(Arc::new)
}

/// What the sheets say of control `c` as a `kind` in `state`: the project's sheet over Phai OS's own.
pub fn style(project: Option<&Sheet>, kind: &str, c: &Control, state: State) -> Style {
    let classes: Vec<&str> = c.class.split_whitespace().collect();
    let q = Query { kind, classes: &classes, id: Some(c.id), state };
    let own = glass().style(&q);
    match project {
        Some(p) => match crate::look::follow(p) {
            Some(f) => own.under(&f.style(&q)),
            None => own.under(&p.style(&q)),
        },
        None => own,
    }
}

/// What the project's sheet alone says of `c` (not Phai OS's own): for a look Phai OS draws its own
/// way (a flat button, a quiet key) until the project says otherwise.
pub fn project_style(project: Option<&Sheet>, kind: &str, c: &Control, state: State) -> Style {
    let classes: Vec<&str> = c.class.split_whitespace().collect();
    let q = Query { kind, classes: &classes, id: Some(c.id), state };
    project.map(|p| crate::look::follow(p).map_or_else(|| p.style(&q), |f| f.style(&q))).unwrap_or_default()
}

/// `a` part of the way (`k`, 0 to 1) to `b`, alpha too: a drop swelling under the pointer.
pub fn mix(a: Color, b: Color, k: f32) -> Color {
    let k = k.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: m(a.a, b.a) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(class: &'static str) -> Control<'static> {
        Control { kind: crate::Kind::Button, id: "ok", text: "ตกลง", bounds: [0, 0, 100, 30], anchor: crate::LEFT | crate::TOP, class, image: "", font_size: 0, bold: false, on_click: "" }
    }

    /// Phai OS's own: clear water, emerald for a primary or a choice chosen; a project's sheet
    /// changes only what it says, its #id over its class over its kind.
    #[test]
    fn a_projects_sheet_over_phai_os_own() {
        let at_rest = State::default();
        let plain = style(None, "button", &button(""), at_rest).background.unwrap();
        assert_eq!((plain.r, plain.g, plain.b, plain.a), (255, 255, 255, 10));
        let primary = style(None, "button", &button("primary"), at_rest).background.unwrap();
        assert_eq!((primary.r, primary.g, primary.b, primary.a), (16, 185, 129, 51));
        let chosen = style(None, "button", &button("choice"), State { checked: true, ..State::default() }).background.unwrap();
        assert_eq!(chosen, primary, "a choice chosen is lit as a primary");
        assert_eq!(style(None, "button", &button("choice"), at_rest).background, Some(plain), "not chosen: plain");
        // the variants table on Phai OS: an intent is a fifth of its colour in the water, more
        // under the pointer; solid an opaque capsule with words that read on it; ghost no shadow
        let danger = style(None, "button", &button("danger"), at_rest).background.unwrap();
        assert_eq!((danger.r, danger.g, danger.b, danger.a), (0xf4, 0x3f, 0x5e, 51));
        assert_eq!(style(None, "button", &button("danger"), State { hover: true, ..State::default() }).background.map(|c| c.a), Some(77));
        let solid = style(None, "button", &button("success solid"), at_rest);
        assert_eq!(solid.background, Some(Color::rgb(0x10, 0xb9, 0x81)));
        assert!(phai_theme::standard::contrast(solid.background.unwrap(), solid.color.unwrap()) >= 4.5);
        assert_eq!(style(None, "button", &button("ghost"), at_rest).shadow, Some(None));
        let rim = style(None, "button", &button("warning outline"), at_rest);
        assert_eq!((rim.border_color, rim.background.map(|c| c.a)), (Some(Color::rgb(0xf5, 0x9e, 0x0b)), Some(255)));
        // phai-desk's sheet: opaque buttons, its own words' colour; a primary still emerald water
        // unless it says so; one button by its id
        let desk = Sheet::parse("button { background: #f4f4f5; color: #18181b; border-radius: 6px; }\n#ok { background: #12855f; color: white; }").unwrap();
        let s = style(Some(&desk), "button", &button(""), at_rest);
        assert_eq!((s.background, s.color), (Some(Color::rgb(0x12, 0x85, 0x5f)), Some(Color::rgb(255, 255, 255))), "#ok over button");
        assert_eq!(s.border_radius, Some(6));
        let other = Control { id: "cancel", ..button("") };
        let s = style(Some(&desk), "button", &other, at_rest);
        assert_eq!((s.background, s.color), (Some(Color::rgb(0xf4, 0xf4, 0xf5)), Some(Color::rgb(0x18, 0x18, 0x1b))));
        assert_eq!(mix(Color { r: 0, g: 0, b: 0, a: 0 }, Color { r: 255, g: 255, b: 255, a: 255 }, 0.5), Color { r: 128, g: 128, b: 128, a: 128 });
    }
}
