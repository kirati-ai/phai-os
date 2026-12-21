//! A form's colours ([`crate::Live::theme`]): Phai's own emerald glass, a light one and a dark one,
//! so a program lets the person choose, as a web browser does (the owner, 2026-12-04: "มีให้เลือก
//! theme ได้"; Phai Browser starts light: "default theme เป็นสีสว่าง สีเขียวดำ มันมืดไป").

use crate::{rgba, Rgb};

/// The colours a form is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    /// Its name in a settings file: `light`, `dark`, `phai`.
    pub name: &'static str,
    /// Its name for people.
    pub thai: &'static str,
    /// Words.
    pub text: Rgb,
    /// Words that matter less.
    pub dim: Rgb,
    /// The light that marks: a caret, the tab shown's icon, a text box with the keyboard.
    pub accent: Rgb,
    /// Behind a row of tabs (a panel of class `frame`).
    pub frame: Rgb,
    /// The tab shown and the bar under it (a panel of class `bar`).
    pub bar: Rgb,
    /// The window's own background.
    pub window: Rgb,
    /// What lights up under the pointer, and how strongly (percent of the emerald glass's own).
    pub hover: Rgb,
    pub hover_k: u32,
    /// Inside a text box, how opaque, and its rim.
    pub field: Rgb,
    pub field_a: u8,
    pub rim: Rgb,
    /// A menu's paper.
    pub menu: Rgb,
    /// Dark glass behind everything (phai-app's gradient), as Phai OS's own programs have.
    pub glass: bool,
}

impl Theme {
    /// Phai OS's water-drop emerald glass: dark green, light words.
    pub const PHAI: Theme = Theme {
        name: "phai",
        thai: "มรกต",
        text: crate::TEXT,
        dim: crate::DIM,
        accent: crate::EMERALD,
        frame: crate::tabs::FRAME,
        bar: crate::tabs::BAR,
        window: (14, 34, 24),
        hover: (150, 255, 200),
        hover_k: 100,
        field: (4, 14, 9),
        field_a: 200,
        rim: (150, 255, 200),
        menu: (18, 40, 29),
        glass: true,
    };
    /// Light: white bar and paper, a soft grey-green behind the tabs, dark words, emerald to mark.
    pub const LIGHT: Theme = Theme {
        name: "light",
        thai: "สว่าง",
        text: (31, 41, 36),
        dim: (92, 108, 100),
        accent: (5, 150, 105),
        frame: (223, 232, 227),
        bar: (255, 255, 255),
        window: (255, 255, 255),
        hover: (20, 60, 40),
        hover_k: 45,
        field: (240, 245, 242),
        field_a: 255,
        rim: (40, 90, 65),
        menu: (255, 255, 255),
        glass: false,
    };
    /// Dark grey, for the night: not green.
    pub const DARK: Theme = Theme {
        name: "dark",
        thai: "มืด",
        text: (232, 234, 237),
        dim: (165, 170, 176),
        accent: (52, 211, 153),
        frame: (30, 31, 34),
        bar: (53, 54, 58),
        window: (53, 54, 58),
        hover: (255, 255, 255),
        hover_k: 70,
        field: (32, 33, 36),
        field_a: 255,
        rim: (200, 205, 210),
        menu: (45, 46, 50),
        glass: false,
    };
    /// The system's contrast colours as a theme (Windows' high contrast: Settings > Accessibility >
    /// Contrast themes), for people who need them: the window's ground and words, what is chosen
    /// (its ground and words), nothing see-through, no glass, every word as clear as the main ones.
    /// It is not offered among [`Theme::ALL`]: the system puts it on and takes it off.
    pub fn high_contrast(window: Rgb, text: Rgb, chosen: Rgb) -> Theme {
        Theme {
            name: "contrast",
            thai: "ความคมชัดสูง",
            text,
            dim: text,
            accent: chosen,
            frame: window,
            bar: window,
            window,
            hover: chosen,
            hover_k: 100,
            field: window,
            field_a: 255,
            rim: text,
            menu: window,
            glass: false,
        }
    }

    /// Every theme, in the order a person is offered them.
    pub const ALL: [Theme; 3] = [Theme::LIGHT, Theme::DARK, Theme::PHAI];

    /// The theme named `name` (a settings file's word).
    pub fn named(name: &str) -> Option<Theme> {
        Theme::ALL.into_iter().find(|t| t.name == name.trim())
    }

    /// The theme as the standard's CSS variables (phai_theme::standard::VARIABLES), for a program's
    /// own HTML pages ([`crate::page`]): a page's stylesheet says `var(--surface)`, `var(--accent)`...,
    /// and the page then wears the window's theme, whichever is chosen, with no colour of its own
    /// (asked by phai-browser's session, 2026-12-10, whose pages kept a copy of each theme's colours).
    /// `--canvas` the page's ground, `--surface` a card's paper, `--raised` a box to type in,
    /// `--hover` a row under the pointer, `--accent-tint` a chosen one, `--border` a rule between rows.
    pub fn page_css(&self) -> String {
        let mix = |a: Rgb, b: Rgb, k: f32| -> String {
            let m = |x: u8, y: u8| (x as f32 * k + y as f32 * (1.0 - k)).round().clamp(0.0, 255.0) as u8;
            format!("#{:02x}{:02x}{:02x}", m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
        };
        let hex = |c: Rgb| format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2);
        let paper = self.menu;
        let light = (paper.0 as u32 + paper.1 as u32 + paper.2 as u32) > 3 * 128;
        format!(
            ":root{{color-scheme:{scheme};--canvas:{canvas};--surface:{surface};--raised:{raised};--text:{text};--muted:{muted};--accent:{accent};--accent-hover:{accent_hover};--accent-tint:{tint};--on-accent:{on};--border:{border};--hover:{hover};--elevation-1:{shadow};--elevation-2:{shadow2}}}
",
            scheme = if light { "light" } else { "dark" },
            canvas = mix(self.field, self.window, 0.5),
            surface = hex(paper),
            raised = mix(self.text, paper, 0.06),
            text = hex(self.text),
            muted = hex(self.dim),
            accent = hex(self.accent),
            accent_hover = mix(self.text, self.accent, 0.15),
            tint = mix(self.accent, paper, 0.18),
            on = if light { "#ffffff".to_string() } else { hex(paper) },
            border = mix(self.text, paper, 0.11),
            hover = mix(self.text, paper, 0.07),
            shadow = if light { "0 1px 2px rgba(0,0,0,.06),0 1px 3px 1px rgba(0,0,0,.05)" } else { "none" },
            shadow2 = if light { "0 4px 18px rgba(0,0,0,.14)" } else { "0 4px 18px rgba(0,0,0,.45)" },
        )
    }

    /// The light under the pointer at strength `a` (the emerald glass's alpha; scaled for the theme).
    pub fn lit(&self, a: u8) -> u32 {
        let a = (a as u32 * self.hover_k / 100).min(255) as u8;
        rgba(self.hover.0, self.hover.1, self.hover.2, a)
    }

    /// One of its colours, opaque.
    pub fn solid(c: Rgb) -> u32 {
        rgba(c.0, c.1, c.2, 255)
    }

    /// The box a person types or chooses in: a text box's, a choice box's, a colour box's; one rule
    /// for all of them, so a choice box looks like the text box beside it. Glass only where the
    /// theme is glass (Phai's own: the capsule of water-drop glass); in every other theme the
    /// theme's field (as a sheet's `background` and `border-color` change it: [`crate::Live`]'s
    /// themed colours), never glass, so it is the same on a solid ground (a Windows window) and on
    /// a frosted one (a picture, Phai Desktop). `focused` (it has the keyboard, or its list is
    /// open) rings it in the accent; `swell` (under the pointer, 0 at rest) brightens its rim.
    /// A field the sheet made see-through (`background: transparent`) draws no box, as a text box.
    pub fn field_box(&self, p: &mut dyn crate::Painter, r: crate::Rect, radius: f32, focused: bool, swell: f32) {
        if self.glass {
            crate::capsule(p, r, if focused { 0.25 } else { 0.0 }, swell);
            return;
        }
        if self.field_a == 0 || r.w <= 0 || r.h <= 0 {
            return;
        }
        let k = if swell.is_finite() { swell.clamp(0.0, 1.0) } else { 0.0 };
        let rim = if focused { Theme::solid(self.accent) } else { rgba(self.rim.0, self.rim.1, self.rim.2, (40.0 + 70.0 * k) as u8) };
        let inside = rgba(self.field.0, self.field.1, self.field.2, self.field_a);
        let ring = if focused { -2.0 } else { -1.3 };
        let radius = radius.clamp(0.0, r.h.min(r.w) as f32 / 2.0);
        p.round(r, radius, &mut |_, _, d| if d > ring { rim } else { inside });
    }

    /// Words of colour `ink` to lie on `under`, kept readable: `ink` itself when it stands out from
    /// `under` by at least `least` (a contrast ratio, WCAG 2: 4.5 for words, 3 for quieter ones),
    /// else whichever of the theme's words, near-black and white stands out most (a sheet that gave
    /// a box a background and no colour; a theme whose words are as light as its field).
    pub fn readable(&self, ink: Rgb, under: Rgb, least: f32) -> Rgb {
        if contrast(ink, under) >= least {
            return ink;
        }
        [self.text, (20, 24, 22), (255, 255, 255)].into_iter().max_by(|a, b| contrast(*a, under).total_cmp(&contrast(*b, under))).unwrap_or(ink)
    }
}

/// A colour's relative luminance (WCAG 2, sRGB), 0 (black) to 1 (white).
pub fn luminance(c: Rgb) -> f32 {
    let ch = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * ch(c.0) + 0.7152 * ch(c.1) + 0.0722 * ch(c.2)
}

/// How far apart two colours stand (WCAG 2's contrast ratio): 1 (the same) to 21 (black on white).
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

impl Default for Theme {
    /// Phai's own glass: what every form had before themes.
    fn default() -> Theme {
        Theme::PHAI
    }
}

#[cfg(test)]
mod tests {

    /// Windows' "Night sky" and "Desert" contrast themes as a form's: every word as clear as the
    /// main ones (WCAG AAA, 7:1 and more), nothing see-through, no glass.
    #[test]
    fn the_system_s_contrast_colours_are_a_theme() {
        for (window, text, chosen) in [((0, 0, 0), (255, 255, 255), (26, 235, 255)), ((255, 250, 239), (61, 61, 61), (144, 60, 0))] {
            let t = Theme::high_contrast(window, text, chosen);
            assert!(contrast(t.text, t.window) >= 7.0 && contrast(t.dim, t.window) >= 7.0 && contrast(t.text, t.menu) >= 7.0);
            assert!(!t.glass && t.field_a == 255);
            assert!(Theme::named("contrast").is_none(), "not offered: the system's");
        }
    }
    use super::*;

    #[test]
    fn themes_are_found_by_name_and_light_is_light() {
        assert_eq!(Theme::named("light"), Some(Theme::LIGHT));
        assert_eq!(Theme::named(" phai\n"), Some(Theme::PHAI));
        assert_eq!(Theme::named("blue"), None);
        let lum = |c: Rgb| c.0 as u32 + c.1 as u32 + c.2 as u32;
        let l = Theme::LIGHT;
        assert!(lum(l.bar) > 600 && lum(l.text) < 200, "light paper, dark words");
        assert!(lum(Theme::DARK.bar) < 200 && lum(Theme::DARK.text) > 600, "dark paper, light words");
        assert_eq!(Theme::default(), Theme::PHAI, "forms without a theme look as before");
        assert!(l.lit(100) >> 24 < 100, "the light theme's hover is gentler");
    }

    /// Words stay readable whatever a sheet does to a box's colour, and every theme's own words
    /// stand out from its own field and menu.
    #[test]
    fn words_are_kept_readable_on_any_box() {
        assert!((contrast((0, 0, 0), (255, 255, 255)) - 21.0).abs() < 0.01 && (contrast((9, 9, 9), (9, 9, 9)) - 1.0).abs() < 1e-6);
        for t in Theme::ALL {
            assert!(contrast(t.text, t.field) >= 4.5 && contrast(t.text, t.menu) >= 4.5, "{}: its words on its field and menu", t.name);
            assert_eq!(t.readable(t.text, t.field, 4.5), t.text, "{}: its own words kept", t.name);
        }
        // a sheet gave a light theme's box a black background and no colour: white words
        assert_eq!(Theme::LIGHT.readable(Theme::LIGHT.text, (0, 0, 0), 4.5), (255, 255, 255));
        // a dark theme's light words on a box a sheet made white: dark words
        assert!(contrast(Theme::DARK.readable(Theme::DARK.text, (255, 255, 255), 4.5), (255, 255, 255)) >= 4.5);
    }

    /// The box a person types or chooses in: the field in a light or dark theme (a see-through
    /// one: nothing), glass in the glass theme, whatever odd numbers it is given.
    #[test]
    fn a_field_box_is_the_theme_s_own() {
        struct Rec(Vec<(crate::Rect, u32, u32)>, usize);
        impl crate::Painter for Rec {
            fn fill(&mut self, _: crate::Rect, _: u32) {}
            fn round(&mut self, r: crate::Rect, _: f32, paint: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0.push((r, paint(r.x, r.y, -0.5), paint(r.x, r.y, -10.0)));
            }
            fn glass(&mut self, _: crate::Rect, _: f32, _: f32, _: f32) {
                self.1 += 1;
            }
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: Rgb, _: bool) -> f32 {
                0.0
            }
            fn width(&mut self, _: &str, _: f32, _: bool) -> f32 {
                0.0
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
        }
        let r = crate::Rect::new(10, 10, 200, 30);
        let mut p = Rec(Vec::new(), 0);
        Theme::LIGHT.field_box(&mut p, r, 8.0, false, f32::NAN);
        Theme::LIGHT.field_box(&mut p, r, 500.0, true, 9.0);
        assert_eq!(p.1, 0, "no glass");
        assert_eq!(p.0[0].2, Theme::solid(Theme::LIGHT.field), "inside: the field");
        assert_eq!(p.0[1].1, Theme::solid(Theme::LIGHT.accent), "with the keyboard: an accent ring");
        let clear = Theme { field_a: 0, ..Theme::DARK };
        clear.field_box(&mut p, r, 8.0, false, 0.0);
        Theme::DARK.field_box(&mut p, crate::Rect::new(0, 0, 0, 30), 8.0, false, 0.0);
        assert_eq!(p.0.len(), 2, "see-through or empty: nothing drawn");
        Theme::PHAI.field_box(&mut p, r, 8.0, false, 0.0);
        assert_eq!(p.1, 1, "Phai's own: glass");
    }
}

#[cfg(test)]
mod page_css_tests {
    use super::Theme;

    #[test]
    fn a_theme_gives_a_page_the_standard_variables() {
        for t in Theme::ALL {
            let css = t.page_css();
            for v in ["--canvas", "--surface", "--raised", "--text", "--muted", "--accent", "--accent-tint", "--on-accent", "--border", "--hover", "--elevation-1"] {
                assert!(css.contains(&format!("{v}:")), "{} lacks {v}", t.name);
                assert!(phai_theme::standard::is_standard_variable(v), "{v} not the standard's");
            }
        }
        assert!(Theme::LIGHT.page_css().contains("--surface:#ffffff") && Theme::LIGHT.page_css().contains("color-scheme:light"));
        assert!(Theme::DARK.page_css().contains("color-scheme:dark"));
    }
}
