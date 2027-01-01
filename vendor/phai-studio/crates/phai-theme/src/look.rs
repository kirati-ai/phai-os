//! A person's look on Phai OS (แผงควบคุม › ปรับแต่ง; phai-os's session, 2026-12-12, the owner: "ใน
//! windows มีเลือก theme ของเราก็น่าจะมีให้เลือก theme ด้วยนะ มีเปลี่ยน background สีของหน้าต่าง ได้"):
//! a ready theme, light or dark, the accent, the wallpaper (the grove in the theme's colour, a
//! picture, a plain colour), how see-through the glass is and the windows' own colour.
//!
//! It is kept as `key = value` lines, one file a person (`~/.config/phai/look`; the machine's own,
//! for the login page and new people, `/etc/phai/look`). [`Look::vars`] turns it into the standard
//! variables (`--accent`, `--glass`, `--rim`, `--window`...) every sheet of Phai OS speaks, so one
//! change recolours the dock, the bars, the menus, the window frames and every form at once;
//! [`Tint`] recolours the bamboo grove the same way. Nothing here is bound to an OS: Phai OS reads
//! it today, any system drawing Phai's forms may tomorrow.

use crate::{color_css, Color};

/// A ready theme: its name, its colour family, the pack its colours come from, its hue (the glass,
/// the grove and the windows take it), its accent and whether it is light. Graphite and mist are
/// grey (little of their hue), opaque and plain: the lightest work for an old machine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Preset {
    pub id: &'static str,
    pub th: &'static str,
    pub en: &'static str,
    /// Its colour family: the id of the family's dark theme (`grove`, `ocean`...), what a person's
    /// file keeps, so the same choice is light by day and dark by night.
    pub family: &'static str,
    /// The theme pack (pack.rs) whose colours it wears, in its own mode: program windows that
    /// import `phai:<pack>` look the same as the desktop.
    pub pack: &'static str,
    /// The hue of its glass and grove, in degrees (the bamboo's own green is 150).
    pub hue: f32,
    /// How much of the hue its greys hold (1 as Look 2; graphite a little).
    pub sat: f32,
    /// Its accent: the pack's `--accent` in the theme's mode, read from the pack's sheet.
    pub accent: Color,
    pub light: bool,
    /// How see-through its glass is, 0 (opaque) to 100 (Look 2's own).
    pub glass: u8,
    /// Its wallpaper: the grove, or (Some) a plain colour.
    pub plain: Option<Color>,
}

/// One theme as written below, before its accent is read from its pack.
struct Row {
    id: &'static str,
    th: &'static str,
    en: &'static str,
    family: &'static str,
    pack: &'static str,
    hue: f32,
    sat: f32,
    light: bool,
    glass: u8,
    plain: Option<Color>,
}

const fn row(id: &'static str, th: &'static str, en: &'static str, family: &'static str, pack: &'static str, hue: f32, sat: f32, light: bool, glass: u8, plain: Option<Color>) -> Row {
    Row { id, th, en, family, pack, hue, sat, light, glass, plain }
}

/// The twelve: six colour families, each dark and light (the owner, 2026-12-21: "12 themes, 6
/// colours x light and dark"); the dark one's id is the family's. The first is Look 2, what Phai OS
/// looked like before there was a choice. Green's light one wears the standard theme (`light`),
/// since the grove pack is dark only.
const ROWS: [Row; 12] = [
    row("grove", "ป่าไผ่", "Bamboo Grove", "grove", "grove", 150.0, 1.0, false, 100, None),
    row("morning", "ป่าไผ่ยามเช้า", "Bamboo Morning", "grove", "light", 150.0, 1.0, true, 100, None),
    row("ocean", "มหาสมุทร", "Ocean", "ocean", "ocean", 214.0, 1.0, false, 100, None),
    row("sky", "ท้องฟ้า", "Sky", "ocean", "ocean", 214.0, 1.0, true, 100, None),
    row("sunset", "อาทิตย์ตก", "Sunset", "sunset", "sunset", 24.0, 1.0, false, 100, None),
    row("dawn", "รุ่งอรุณ", "Dawn", "sunset", "sunset", 24.0, 1.0, true, 100, None),
    row("royal", "ราชา", "Royal", "royal", "royal", 272.0, 1.0, false, 100, None),
    row("queen", "ราชินี", "Queen", "royal", "royal", 272.0, 1.0, true, 100, None),
    row("graphite", "แกรไฟต์", "Graphite", "graphite", "graphite", 214.0, 0.14, false, 0, Some(Color::rgb(0x2a, 0x2e, 0x33))),
    row("mist", "หมอก", "Mist", "graphite", "graphite", 214.0, 0.14, true, 0, Some(Color::rgb(0xe4, 0xe7, 0xeb))),
    row("lotus", "บัวราตรี", "Night Lotus", "lotus", "rose", 336.0, 1.0, false, 100, None),
    row("bloom", "บัวบาน", "Lotus Bloom", "lotus", "rose", 336.0, 1.0, true, 100, None),
];

/// The six families' names, in [`families`]' order: what a family's tile says above its two.
pub const FAMILY_NAMES: [(&str, &str, &str); 6] = [("grove", "เขียว", "Green"), ("ocean", "น้ำเงิน", "Blue"), ("sunset", "ส้ม", "Orange"), ("royal", "ม่วง", "Purple"), ("graphite", "เทา", "Grey"), ("lotus", "ชมพู", "Pink")];

/// Ids that were themes once and are kept working in a person's file (none yet besides the twelve;
/// `rose`, the pack's name, means the pink family).
const OLD_IDS: &[(&str, &str)] = &[("rose", "lotus"), ("green", "grove"), ("blue", "ocean"), ("orange", "sunset"), ("purple", "royal"), ("grey", "graphite"), ("gray", "graphite"), ("pink", "lotus")];

/// The twelve ready themes, each with its accent read once from its pack (one source of truth:
/// the pack's sheet; a pack that cannot be read keeps Look 2's emerald, and a test says it never is).
pub static PRESETS: std::sync::LazyLock<[Preset; 12]> = std::sync::LazyLock::new(|| {
    ROWS.each_ref().map(|r| Preset { id: r.id, th: r.th, en: r.en, family: r.family, pack: r.pack, hue: r.hue, sat: r.sat, accent: pack_accent(r.pack, r.light).unwrap_or(Color::rgb(0x10, 0xb9, 0x81)), light: r.light, glass: r.glass, plain: r.plain })
});

/// A pack's `--accent` in its light or dark mode.
pub fn pack_accent(pack: &str, light: bool) -> Option<Color> {
    let t = crate::pack::find(pack)?.theme().ok()?.in_mode(if light { "light" } else { "dark" });
    t.var_color("--accent").map(|c| Color { a: 255, ..c })
}

/// The six families, each as its dark theme (the id a person's file keeps), in order.
pub fn families() -> impl Iterator<Item = &'static Preset> {
    PRESETS.iter().filter(|p| p.id == p.family)
}

/// A set: one of Phai's own pictures with the theme that goes with it, worn together by one click (the
/// owner, 2026-12-22: "มันควรจะมี select theme หรือ ชุด bg เพราะฉันอยากให้ไผ่ยังอยุ่ แล้วมีชุดนั้น ชุดนี้ หลายๆ ชุด").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Set {
    pub th: &'static str,
    pub en: &'static str,
    /// The ready theme's id, a light one's for a light set.
    pub theme: &'static str,
    pub wallpaper: Wallpaper,
}

const fn set_of(th: &'static str, en: &'static str, theme: &'static str, wallpaper: Wallpaper) -> Set {
    Set { th, en, theme, wallpaper }
}

/// The ready sets, in the order they are shown: the bamboo grove, Phai's original, first.
pub const SETS: [Set; 9] = [
    set_of("ป่าไผ่", "Bamboo Grove", "grove", Wallpaper::Grove),
    set_of("ป่าไผ่ยามเช้า", "Bamboo Morning", "morning", Wallpaper::Grove),
    set_of("ป่าไผ่สีน้ำเงิน", "Blue Bamboo", "ocean", Wallpaper::Grove),
    set_of("จันทร์ทะเลสาบ", "Moonlit Lake", "ocean", Wallpaper::Lake),
    set_of("ทะเลสาบยามเช้า", "Lake Morning", "sky", Wallpaper::Lake),
    set_of("อาทิตย์ตกริมน้ำ", "Lake Sunset", "sunset", Wallpaper::Lake),
    set_of("หมอกเช้า", "Morning Mist", "dawn", Wallpaper::Dawn),
    set_of("ริ้วแสงราชา", "Royal Ribbons", "royal", Wallpaper::Ribbon),
    set_of("บัวราตรี", "Night Lotus", "lotus", Wallpaper::Ribbon),
];

/// The theme of family `family` (a family's id, or any theme of it) that is light or dark.
pub fn variant(family: &str, light: bool) -> &'static Preset {
    let f = preset(family).family;
    PRESETS.iter().find(|p| p.family == f && p.light == light).unwrap_or(&PRESETS[0])
}

/// The accents offered beside the theme's own (แผงควบคุม › ปรับแต่ง › สี), in order.
pub const ACCENTS: [Color; 7] = [
    Color::rgb(0x34, 0xd3, 0x99),
    Color::rgb(0x38, 0xbd, 0xf8),
    Color::rgb(0xfb, 0x92, 0x3c),
    Color::rgb(0xc0, 0x84, 0xfc),
    Color::rgb(0xf4, 0x72, 0xb6),
    Color::rgb(0xfa, 0xcc, 0x15),
    Color::rgb(0x94, 0xa3, 0xb8),
];

/// The plain wallpapers offered (สีพื้น).
pub const PLAINS: [Color; 6] = [
    Color::rgb(0x0b, 0x14, 0x10),
    Color::rgb(0x0d, 0x1a, 0x33),
    Color::rgb(0x2a, 0x12, 0x08),
    Color::rgb(0x1c, 0x0f, 0x2e),
    Color::rgb(0x2a, 0x2e, 0x33),
    Color::rgb(0xe9, 0xef, 0xe9),
];

/// The windows' own colours offered (สีพื้นของหน้าต่าง); None in the list: the theme's.
pub const WINDOWS: [Color; 4] = [Color::rgb(0x0a, 0x1c, 0x13), Color::rgb(0x0a, 0x12, 0x24), Color::rgb(0x1f, 0x1f, 0x22), Color::rgb(0xf4, 0xf6, 0xf5)];

/// The most a picture's path may be (a file written by hand with a huge line stays small).
const MOST_PATH: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    /// Light by day (06:00 to 18:00), dark by night.
    Auto,
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Wallpaper {
    /// The moon over a lake, drawn at the screen's size in the theme's colour (morning in a light look).
    #[default]
    Lake,
    /// The bamboo grove, drawn the same way.
    Grove,
    /// Mountains in the morning's mist, drawn the same way.
    Dawn,
    /// Ribbons of light, drawn the same way.
    Ribbon,
    /// A picture of the person's (PNG or JPEG), laid as [`Fit`] says.
    Picture,
    /// One colour.
    Plain,
}

impl Wallpaper {
    /// Drawn by Phai in the theme's colour: not a person's picture, not a plain colour.
    pub fn is_ours(self) -> bool {
        !matches!(self, Wallpaper::Picture | Wallpaper::Plain)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Fit {
    /// The whole screen covered, the picture's edges cut (its shape kept).
    #[default]
    Fill,
    /// All of the picture seen, the plain colour beside it.
    Fit,
    /// Stretched to the screen's shape.
    Stretch,
    /// At its own size in the middle, the plain colour round it.
    Center,
}

/// A person's look, as `~/.config/phai/look` keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// The ready theme's id ([`PRESETS`]); one not known is the first.
    pub theme: String,
    pub mode: Mode,
    /// The accent chosen; None: the theme's.
    pub accent: Option<Color>,
    /// The accent taken from the picture (when the wallpaper is one).
    pub accent_from_picture: bool,
    pub wallpaper: Wallpaper,
    /// The picture's path (when the wallpaper is one).
    pub picture: String,
    pub fit: Fit,
    /// The plain wallpaper's colour (and round a picture that does not cover); None: the theme's.
    pub plain: Option<Color>,
    /// Whether the lake's light or the grove moves on the login page: on until a person turns it off (the
    /// owner, 2026-12-28: "ตอนรอ login ป่าไผ่ต้องโยก"); the desktop never moves.
    pub wind: bool,
    /// How see-through the glass is, 0 to 100.
    pub glass: u8,
    /// The windows' own colour; None: the theme's.
    pub window: Option<Color>,
}

impl Default for Look {
    fn default() -> Look {
        Look::of(&PRESETS[0])
    }
}

/// Where the hour turns the look light (from) and dark again (until), for [`Mode::Auto`].
pub const DAY: (u8, u8) = (6, 18);

impl Look {
    /// A ready theme as it comes: its mode, its accent, its glass, its wallpaper (choosing one sets
    /// them all, as a theme does; a person's picture is kept to choose again). The look keeps the
    /// theme's family, so Auto turns it light by day and dark by night.
    pub fn of(p: &Preset) -> Look {
        Look {
            theme: p.family.to_string(),
            mode: if p.light { Mode::Light } else { Mode::Dark },
            accent: None,
            accent_from_picture: false,
            wallpaper: if p.plain.is_some() { Wallpaper::Plain } else { Wallpaper::Grove },
            picture: String::new(),
            fit: Fit::Fill,
            plain: None,
            wind: true,
            glass: p.glass,
            window: None,
        }
    }

    /// This look with ready theme `id` chosen: its accent, glass and wallpaper; the picture and how it
    /// is laid kept, to choose again. A family's id (`ocean`, its dark one's) keeps the mode: light stays
    /// light and dark dark (the owner's Dell, 2026-12-19: a colour chosen on a light desktop turned it
    /// dark, as if it had no light look); a light theme's own id (`sky`) makes it light. Auto stays Auto.
    pub fn choose(&self, id: &str) -> Look {
        let p = preset(id);
        let mode = match self.mode {
            Mode::Auto => Mode::Auto,
            m if p.id == p.family => m,
            _ => Mode::Light,
        };
        let q = variant(p.family, mode == Mode::Light || (mode == Mode::Auto && p.light));
        let mut l = Look { mode, picture: self.picture.clone(), fit: self.fit, wind: self.wind, ..Look::of(q) };
        // one of Phai's own wallpapers stays the chosen one, in the new theme's colour
        if l.wallpaper.is_ours() && self.wallpaper.is_ours() {
            l.wallpaper = self.wallpaper;
        }
        l
    }

    /// This look with `set` worn: its picture, its colours, light or dark as the set is (also from a look
    /// that follows the time); the person's own picture, how it is laid and the login page's wind kept.
    pub fn wear(&self, set: &Set) -> Look {
        Look { wallpaper: set.wallpaper, picture: self.picture.clone(), fit: self.fit, wind: self.wind, ..Look::of(preset(set.theme)) }
    }

    /// The place in [`SETS`] of the set worn; none when the look was mixed by hand. The glass is not
    /// part of a set: dragged, the set is still the one worn.
    pub fn set_worn(&self) -> Option<usize> {
        let own = self.accent.is_some() || self.accent_from_picture || self.window.is_some();
        SETS.iter().position(|s| {
            let p = preset(s.theme);
            !own && self.wallpaper == s.wallpaper && self.preset().family == p.family && self.mode == if p.light { Mode::Light } else { Mode::Dark }
        })
    }

    /// The ready theme it starts from: its family's dark one (the id its file keeps).
    pub fn preset(&self) -> &'static Preset {
        preset(&self.theme)
    }

    /// The ready theme worn at `hour`: the family's light one by a light look, its dark one by a dark.
    pub fn preset_at(&self, hour: u8) -> &'static Preset {
        variant(&self.theme, self.is_light(hour))
    }

    /// The theme pack worn at `hour` and its mode (`("ocean", "light")`): a program window that
    /// imports `phai:<pack>` in that mode wears the desktop's colours.
    pub fn pack_at(&self, hour: u8) -> (&'static str, &'static str) {
        let p = self.preset_at(hour);
        (p.pack, if p.light { "light" } else { "dark" })
    }

    /// From `key = value` lines; anything unknown or unreadable keeps the theme's own (a file
    /// written by hand, or half written, still gives a look).
    pub fn parse(text: &str) -> Look {
        let mut theme = PRESETS[0].id.to_string();
        let mut pairs: Vec<(&str, &str)> = Vec::new();
        for l in text.lines() {
            let l = l.trim();
            if l.starts_with('#') {
                continue;
            }
            let Some((k, v)) = l.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            if k == "theme" {
                theme = v.to_string();
            } else {
                pairs.push((k, v));
            }
        }
        let mut l = Look::of(preset(&theme));
        for (k, v) in pairs {
            match k {
                "mode" => l.mode = match v { "light" => Mode::Light, "dark" => Mode::Dark, "auto" => Mode::Auto, _ => l.mode },
                "accent" => l.accent = colour(v),
                "accent_from_picture" => l.accent_from_picture = v == "yes",
                "wallpaper" => l.wallpaper = match v { "lake" => Wallpaper::Lake, "grove" => Wallpaper::Grove, "dawn" => Wallpaper::Dawn, "ribbon" => Wallpaper::Ribbon, "picture" => Wallpaper::Picture, "plain" => Wallpaper::Plain, _ => l.wallpaper },
                "picture" if v.len() <= MOST_PATH && !v.contains('\0') => l.picture = v.to_string(),
                "fit" => l.fit = match v { "fill" => Fit::Fill, "fit" => Fit::Fit, "stretch" => Fit::Stretch, "center" => Fit::Center, _ => l.fit },
                "plain" => l.plain = colour(v),
                "wind" => l.wind = v != "no",
                "glass" => l.glass = v.trim_end_matches('%').trim().parse::<u8>().map(|g| g.min(100)).unwrap_or(l.glass),
                "window" => l.window = colour(v),
                _ => {}
            }
        }
        // a picture with no path is the bamboo grove, as a look nobody chose
        if l.wallpaper == Wallpaper::Picture && l.picture.is_empty() {
            l.wallpaper = Wallpaper::Grove;
        }
        l
    }

    pub fn to_text(&self) -> String {
        let mut t = format!(
            "# Phai OS: this person's look, written by แผงควบคุม › ปรับแต่ง\ntheme = {}\nmode = {}\nwallpaper = {}\nfit = {}\nwind = {}\nglass = {}\n",
            self.preset().family,
            match self.mode { Mode::Auto => "auto", Mode::Light => "light", Mode::Dark => "dark" },
            match self.wallpaper { Wallpaper::Lake => "lake", Wallpaper::Grove => "grove", Wallpaper::Dawn => "dawn", Wallpaper::Ribbon => "ribbon", Wallpaper::Picture => "picture", Wallpaper::Plain => "plain" },
            match self.fit { Fit::Fill => "fill", Fit::Fit => "fit", Fit::Stretch => "stretch", Fit::Center => "center" },
            if self.wind { "yes" } else { "no" },
            self.glass
        );
        if let Some(c) = self.accent {
            t.push_str(&format!("accent = {}\n", c.hex()));
        }
        if self.accent_from_picture {
            t.push_str("accent_from_picture = yes\n");
        }
        if !self.picture.is_empty() && !self.picture.contains('\n') {
            t.push_str(&format!("picture = {}\n", self.picture));
        }
        if let Some(c) = self.plain {
            t.push_str(&format!("plain = {}\n", c.hex()));
        }
        if let Some(c) = self.window {
            t.push_str(&format!("window = {}\n", c.hex()));
        }
        t
    }

    /// Whether it is light at `hour` (0 to 23, the machine's local time).
    pub fn is_light(&self, hour: u8) -> bool {
        match self.mode {
            Mode::Light => true,
            Mode::Dark => false,
            Mode::Auto => (DAY.0..DAY.1).contains(&hour),
        }
    }

    /// Its colours at `hour`; `picture_accent`: the picture's own colour, when the accent is taken
    /// from it ([`accent_of`]).
    pub fn palette(&self, hour: u8, picture_accent: Option<Color>) -> Palette {
        let p = self.preset_at(hour);
        let light = self.is_light(hour);
        let from_picture = (self.accent_from_picture && self.wallpaper == Wallpaper::Picture).then_some(picture_accent).flatten();
        let accent = from_picture.or(self.accent).unwrap_or(p.accent);
        Palette::new(p.hue, p.sat, accent, light, self.glass, self.window, self.plain.or(p.plain.filter(|c| c.is_dark() != light)))
    }

    /// The standard variables of its palette at `hour`, for every sheet of Phai OS ([`Palette::vars`]).
    pub fn vars(&self, hour: u8, picture_accent: Option<Color>) -> Vec<(String, String)> {
        self.palette(hour, picture_accent).vars()
    }
}

/// The ready theme named `id` (one of the twelve, or a name kept from before: [`OLD_IDS`]); the first
/// when none is.
pub fn preset(id: &str) -> &'static Preset {
    let id = OLD_IDS.iter().find(|(old, _)| *old == id).map_or(id, |(_, new)| new);
    PRESETS.iter().find(|p| p.id == id).unwrap_or(&PRESETS[0])
}

/// `#rrggbb` (or any colour CSS writes), opaque.
fn colour(v: &str) -> Option<Color> {
    crate::parse_color(v).map(|c| Color { a: 255, ..c })
}

/// A colour from hue (degrees), saturation and lightness (0 to 1).
pub fn hsl(h: f32, s: f32, l: f32) -> Color {
    let (s, l) = (s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let h = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let q = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::rgb(q(r), q(g), q(b))
}

/// A colour's hue (degrees), saturation and lightness.
pub fn to_hsl(c: Color) -> (f32, f32, f32) {
    let (r, g, b) = (c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0, l);
    }
    let s = d / (1.0 - (2.0 * l - 1.0).abs());
    let h = if max == r { 60.0 * ((g - b) / d).rem_euclid(6.0) } else if max == g { 60.0 * ((b - r) / d + 2.0) } else { 60.0 * ((r - g) / d + 4.0) };
    (h, s, l)
}

/// What a look is drawn in: every colour the desktop and the forms take from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub light: bool,
    pub hue: f32,
    pub sat: f32,
    /// What marks and is chosen, readable on the windows.
    pub accent: Color,
    /// Under the frost of every window.
    pub window: Color,
    /// The bars' and menus' frost (with its alpha), a card's (stronger), the login card's (clear).
    pub glass: Color,
    pub glass_strong: Color,
    pub glass_clear: Color,
    /// The glass's edge.
    pub rim: Color,
    /// Words, and words that matter less.
    pub text: Color,
    pub muted: Color,
    /// A group of rows (darker on dark glass, lighter on light).
    pub group: Color,
    /// Faint, faint under the pointer and stronger tiles of the words' own colour (quiet buttons).
    pub faint: Color,
    pub faint_hover: Color,
    pub faint_strong: Color,
    /// The plain wallpaper's colour.
    pub plain: Color,
    /// How see-through the glass is, 0 to 1.
    pub see: f32,
}

impl Palette {
    /// Worked out from a hue, its saturation, an accent, light or dark, the glass (0 to 100) and a
    /// window's and a plain wallpaper's colour when chosen. Look 2's own colours come out for the
    /// bamboo's hue on dark, lighter since 2026-12-19 (the owner, on a real screen: "มันดำมืดเกินไป"; Look 2 was
    /// window (14, 34, 24), frost (6, 20, 14), rim #2e5c46), and light grounds nearly white.
    pub fn new(hue: f32, sat: f32, accent: Color, light: bool, glass: u8, window: Option<Color>, plain: Option<Color>) -> Palette {
        let see = glass.min(100) as f32 / 100.0;
        // an alpha from Look 2's, made more opaque as the glass is: 0 is opaque
        let a = |k: f32| ((k + (1.0 - k) * (1.0 - see)) * 255.0).round() as u8;
        let with = |c: Color, k: f32| Color { a: a(k), ..c };
        let s = |v: f32| v * sat;
        let ink = if light { Color::rgb(0, 0, 0) } else { Color::rgb(255, 255, 255) };
        let faint = |k: f32| Color { a: (k * 255.0).round() as u8, ..ink };
        let (window_own, frost, rim, text, muted, group, plain_own) = if light {
            (hsl(hue, s(0.40), 0.985), hsl(hue, s(0.55), 0.99), hsl(hue, s(0.35), 0.76), hsl(hue, s(0.45), 0.12), hsl(hue, s(0.22), 0.32), Color { a: 190, ..Color::rgb(255, 255, 255) }, hsl(hue, s(0.40), 0.95))
        } else {
            (hsl(hue, s(0.38), 0.165), hsl(hue, s(0.42), 0.135), hsl(hue, s(0.36), 0.38), hsl(hue, s(1.0), 0.955), hsl(hue, s(0.40), 0.78), Color { a: 45, ..Color::rgb(0, 0, 0) }, hsl(hue, s(0.42), 0.13))
        };
        let window = window.unwrap_or(window_own);
        // words on a window chosen against the theme (a light window in a dark theme): readable
        let (text, muted) = if window.is_dark() == !light { (text, muted) } else if window.is_dark() { (hsl(hue, s(1.0), 0.955), hsl(hue, s(0.35), 0.696)) } else { (hsl(hue, s(0.45), 0.12), hsl(hue, s(0.16), 0.36)) };
        Palette {
            light,
            hue,
            sat,
            accent: readable(accent, window),
            window,
            glass: with(frost, 0.55),
            glass_strong: with(frost, 0.75),
            glass_clear: with(frost, 0.25),
            rim,
            text,
            muted,
            group,
            faint: faint(0.08),
            faint_hover: faint(0.13),
            faint_strong: faint(0.20),
            plain: plain.unwrap_or(plain_own),
            see,
        }
    }

    /// The standard variables (phai-theme's standard: `--accent`, `--surface`, `--text`, `--muted`
    /// and Phai OS's glass: `--glass`, `--glass-strong`, `--glass-clear`, `--rim`, `--window`,
    /// `--group`, `--faint`, `--faint-hover`, `--faint-strong`, `--wallpaper`).
    pub fn vars(&self) -> Vec<(String, String)> {
        [
            ("--accent", self.accent),
            ("--surface", self.window),
            ("--window", self.window),
            ("--text", self.text),
            ("--muted", self.muted),
            ("--glass", self.glass),
            ("--glass-strong", self.glass_strong),
            ("--glass-clear", self.glass_clear),
            ("--rim", self.rim),
            ("--group", self.group),
            ("--faint", self.faint),
            ("--faint-hover", self.faint_hover),
            ("--faint-strong", self.faint_strong),
            ("--wallpaper", self.plain),
        ]
        .into_iter()
        .map(|(k, c)| (k.to_string(), color_css(c)))
        .collect()
    }

    /// The grove's recolouring for this palette.
    pub fn tint(&self) -> Tint {
        Tint::new(self.hue, self.sat, self.light)
    }
}

/// `c` made readable on `under` (at least 3:1, as WCAG asks of what is not body text): deepened on
/// light, lifted on dark, its hue kept.
pub fn readable(c: Color, under: Color) -> Color {
    let mut out = c;
    let to = if under.is_dark() { Color::rgb(255, 255, 255) } else { Color::rgb(0, 0, 0) };
    let mut k = 0.0;
    while crate::standard::contrast(out, under) < 3.0 && k < 1.0 {
        k += 0.05;
        out = c.mix(to, k);
    }
    Color { a: 255, ..out }
}

/// The colour a picture is most of, among its lively colours: for an accent taken from the
/// wallpaper. Looks at no more than about 4096 of its pixels (0x00RRGGBB), so a huge picture costs
/// no more; None when it is all grey.
pub fn accent_of(px: &[u32]) -> Option<Color> {
    if px.is_empty() {
        return None;
    }
    let step = (px.len() / 4096).max(1);
    // 24 hues of 15 degrees, each weighed by how lively its pixels are
    let mut bins = [(0.0f32, 0.0f32, 0.0f32); 24];
    for &p in px.iter().step_by(step) {
        let c = Color::rgb((p >> 16) as u8, (p >> 8) as u8, p as u8);
        let (h, s, l) = to_hsl(c);
        if s < 0.25 || !(0.15..=0.85).contains(&l) {
            continue;
        }
        let w = s * (1.0 - (l - 0.5).abs() * 2.0);
        let b = &mut bins[(h / 15.0) as usize % 24];
        b.0 += w;
        b.1 += s * w;
        b.2 += h * w;
    }
    let best = bins.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    if best.0 <= 0.0 {
        return None;
    }
    Some(hsl(best.2 / best.0, (best.1 / best.0).clamp(0.55, 0.85), 0.58))
}

/// The bamboo grove (drawn green: its hue is 150) recoloured to a theme's hue, as much of it as the
/// theme's saturation keeps, and for a light theme turned to morning: the sky light, the culms
/// against it. A matrix about the grey axis (a hue's turn keeps how light each pixel is), then the
/// lightness turned over for light; the same pixels in, the same out, so frames that move stay
/// the same grove.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    m: [[f32; 3]; 3],
    light: bool,
    plain: bool,
    hue: f32,
    sat: f32,
}

impl Tint {
    /// The grove's own green on dark: nothing to change.
    pub const NONE: Tint = Tint { m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], light: false, plain: true, hue: 150.0, sat: 1.0 };

    pub fn new(hue: f32, sat: f32, light: bool) -> Tint {
        let turn = (hue - 150.0).to_radians();
        let (c, s) = (turn.cos(), turn.sin());
        // a hue's turn about the grey axis (luminance weights 0.213, 0.715, 0.072)
        let r = [
            [0.213 + c * 0.787 - s * 0.213, 0.715 - c * 0.715 - s * 0.715, 0.072 - c * 0.072 + s * 0.928],
            [0.213 - c * 0.213 + s * 0.143, 0.715 + c * 0.285 + s * 0.140, 0.072 - c * 0.072 - s * 0.283],
            [0.213 - c * 0.213 - s * 0.787, 0.715 - c * 0.715 + s * 0.715, 0.072 + c * 0.928 + s * 0.072],
        ];
        // then as much of the colour as `sat` keeps
        let k = sat.clamp(0.0, 1.0);
        let lum = [0.213, 0.715, 0.072];
        // m = S × R, S keeping k of the colour: S[i][t] = lum[t] (1 - k) + k when i = t
        let mut m = [[0.0; 3]; 3];
        for (i, row) in m.iter_mut().enumerate() {
            for (j, v) in row.iter_mut().enumerate() {
                *v = (0..3).map(|t| (lum[t] * (1.0 - k) + if i == t { k } else { 0.0 }) * r[t][j]).sum::<f32>();
            }
        }
        Tint { m, light, plain: false, hue, sat }
    }

    /// Whether it is a light look's (a picture painted for the day is then taken).
    pub fn is_light(&self) -> bool {
        self.light
    }

    /// The same theme for a picture whose own hue is `own` degrees, not the grove's 150; the theme of
    /// the grove's own green leaves such a picture in its own hue.
    pub fn from_hue(&self, own: f32) -> Tint {
        if self.plain {
            return *self;
        }
        let hue = if (self.hue - 150.0).abs() < 0.5 { 150.0 } else { self.hue + 150.0 - own };
        Tint { hue: self.hue, ..Tint::new(hue, self.sat, self.light) }
    }

    /// Only the hue and how much colour is kept, each pixel as light as it was: for a picture that has
    /// a night and a day of its own (the lake), where the grove is turned over instead.
    pub fn turn_px(&self, p: u32) -> u32 {
        if self.plain {
            return p;
        }
        let c = [(p >> 16 & 0xff) as f32, (p >> 8 & 0xff) as f32, (p & 0xff) as f32];
        let [r, g, b] = self.m.map(|r| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2] + 0.5).clamp(0.0, 255.0) as u32);
        r << 16 | g << 8 | b
    }

    /// Whether it changes nothing (the grove's own green on dark).
    pub fn is_none(&self) -> bool {
        self.plain
    }

    /// One colour, each part 0 to 1.
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        if self.plain {
            return c;
        }
        let m = &self.m;
        let mut o = [0.0f32; 3];
        for (i, v) in o.iter_mut().enumerate() {
            *v = (m[i][0] * c[0] + m[i][1] * c[1] + m[i][2] * c[2]).max(0.0);
        }
        let y = luma(&o);
        let (to, k) = turned(y, self.light);
        for v in o.iter_mut() {
            *v = to + (*v - y) * k;
        }
        [o[0].clamp(0.0, 1.0), o[1].clamp(0.0, 1.0), o[2].clamp(0.0, 1.0)]
    }

    /// A pixel 0x00RRGGBB, within a step of [`Tint::apply`]. A whole screen goes through here at each
    /// frame of the grove in the wind (the login page), so the curve is read from a table.
    pub fn apply_px(&self, p: u32) -> u32 {
        if self.plain {
            return p;
        }
        let c = [(p >> 16 & 0xff) as f32, (p >> 8 & 0xff) as f32, (p & 0xff) as f32].map(|v| v * (1.0 / 255.0));
        let o = self.m.map(|r| (r[0] * c[0] + r[1] * c[1] + r[2] * c[2]).max(0.0));
        let y = luma(&o);
        let (to, k) = self.curve()[step(y)];
        let [r, g, b] = o.map(|v| nearest((to + (v - y) * k).clamp(0.0, 1.0) * 255.0));
        r << 16 | g << 8 | b
    }

    /// [`Tint::apply_px`] on each of `px`, eight at a time: the login page's grove goes through here whole at every frame, and pixel
    /// by pixel this was most of what the page cost.
    pub fn apply_row(&self, px: &mut [u32]) {
        if self.plain {
            return;
        }
        const N: usize = 8;
        let (curve, m) = (self.curve(), &self.m);
        let mut eights = px.chunks_exact_mut(N);
        for e in &mut eights {
            let mut c = [[0.0f32; N]; 3];
            for i in 0..N {
                for (k, c) in c.iter_mut().enumerate() {
                    c[i] = ((e[i] >> (16 - 8 * k)) & 0xff) as f32 * (1.0 / 255.0);
                }
            }
            let mut o = [[0.0f32; N]; 3];
            for (o, m) in o.iter_mut().zip(m) {
                for i in 0..N {
                    o[i] = (m[0] * c[0][i] + m[1] * c[1][i] + m[2] * c[2][i]).max(0.0);
                }
            }
            let (mut y, mut to, mut k) = ([0.0f32; N], [0.0f32; N], [0.0f32; N]);
            for i in 0..N {
                y[i] = luma(&[o[0][i], o[1][i], o[2][i]]);
            }
            for i in 0..N {
                (to[i], k[i]) = curve[step(y[i])];
            }
            let mut out = [0u32; N];
            for o in &o {
                for i in 0..N {
                    out[i] = out[i] << 8 | nearest((to[i] + (o[i] - y[i]) * k[i]).clamp(0.0, 1.0) * 255.0);
                }
            }
            e.copy_from_slice(&out);
        }
        for p in eights.into_remainder() {
            *p = self.apply_px(*p);
        }
    }

    /// The curve of [`turned`] in [`STEPS`] steps.
    fn curve(&self) -> &'static [(f32, f32)] {
        static CURVES: std::sync::OnceLock<[Vec<(f32, f32)>; 2]> = std::sync::OnceLock::new();
        &CURVES.get_or_init(|| [false, true].map(|light| (0..=STEPS).map(|i| turned(i as f32 / STEPS as f32, light)).collect()))[self.light as usize]
    }
}

/// Steps of lightness in [`Tint::apply_px`]'s table.
const STEPS: usize = 1024;

/// The whole number nearest `v`, which is 0 to 8,388,607: at 2^23 a float has no part left. A cast is held to its ends at each number,
/// and that kept eight from being done together.
#[inline(always)]
fn nearest(v: f32) -> u32 {
    const WHOLE: f32 = 8_388_608.0;
    (v + WHOLE).to_bits() & 0x7F_FFFF
}

/// The step of lightness `y` (0 or more) in the curve's table.
#[inline(always)]
fn step(y: f32) -> usize {
    nearest(y.min(1.0) * STEPS as f32) as usize
}

fn luma(o: &[f32; 3]) -> f32 {
    0.2126 * o[0] + 0.7152 * o[1] + 0.0722 * o[2]
}

/// What a pixel of lightness `y` becomes in a theme: its new lightness, and how much of its colour
/// it keeps.
fn turned(y: f32, light: bool) -> (f32, f32) {
    if light {
        // morning: turned over (the dark sky light, the lit culms darker against it), the sky nearly
        // white and the bamboo soft (the owner, 2026-12-19: "พื้นสีขาว", then "นุ่มมาก" of two strengths)
        (0.985 - 0.52 * y.min(1.0).powf(0.85), 0.13 + 0.47 * ((y - 0.04) / 0.22).clamp(0.0, 1.0))
    } else {
        // night: lifted from near black, the brightest culms held back so none glares
        let gain = 1.75 / (1.0 + 1.1 * y);
        (y * gain, gain * 0.85)
    }
}

/// A theme's small picture for the gallery (แผงควบคุม's theme tiles and its preview): `wall` (its
/// wallpaper at `w` x `h`, 0x00RRGGBB) drawn as a small desktop - the bar across the top, a window of
/// the theme's glass with its accent, and the dock. Every piece carries a rim, so a theme whose
/// wallpaper is a pale plain colour (graphite on a light desktop) still shows its shape and is never
/// an empty square.
pub fn tile(wall: &[u32], w: usize, h: usize, p: &Palette) -> Vec<u32> {
    let mut px = wall.to_vec();
    px.resize(w * h, 0);
    let over = |px: &mut [u32], x0: usize, y0: usize, x1: usize, y1: usize, c: Color, round: usize| {
        let a = c.a as u32;
        for y in y0..y1.min(h) {
            for x in x0..x1.min(w) {
                // rounded corners: a corner's pixels outside its circle left alone
                let (dx, dy) = (if x < x0 + round { x0 + round - x } else if x + round >= x1 { x + round + 1 - x1 } else { 0 }, if y < y0 + round { y0 + round - y } else if y + round >= y1 { y + round + 1 - y1 } else { 0 });
                if dx * dx + dy * dy > round * round {
                    continue;
                }
                let q = &mut px[y * w + x];
                let mix = |s: u32, v: u8| (((*q >> s) & 0xff) * (255 - a) + v as u32 * a) / 255;
                *q = mix(16, c.r) << 16 | mix(8, c.g) << 8 | mix(0, c.b);
            }
        }
    };
    // too small for a desktop to be seen (a wallpaper of the wrong size, a test): the wallpaper alone
    if w < 24 || h < 24 {
        return px;
    }
    // the bar across the top, with its line under it
    let bar = (h / 10).max(2);
    over(&mut px, 0, 0, w, bar, Color { a: 150, ..p.glass }, 0);
    // a wash of the words' colour over it: the bar is seen whatever the glass is, light or dark
    over(&mut px, 0, 0, w, bar, Color { a: 34, ..p.text }, 0);
    over(&mut px, 0, bar, w, bar + 1, Color { a: 110, ..p.rim }, 0);
    // a window: its rim first, so it is seen on a wallpaper of its own colour
    let (cw, ch) = (w / 3, h * 46 / 100);
    let (x0, y0) = (w - cw - w / 16, h * 26 / 100);
    let round = (h / 18).max(1);
    let card = Color { a: 200, ..p.window };
    over(&mut px, x0.saturating_sub(1), y0.saturating_sub(1), x0 + cw + 1, y0 + ch + 1, Color { a: 170, ..p.rim }, round + 1);
    over(&mut px, x0, y0, x0 + cw, y0 + ch, card, round);
    // the window's title strip, then its accent
    let strip = (ch / 6).max(2);
    over(&mut px, x0, y0, x0 + cw, y0 + strip, Color { a: 70, ..p.rim }, round);
    let (bx, by) = (x0 + cw / 6, y0 + ch * 62 / 100);
    over(&mut px, bx, by, x0 + cw - cw / 6, by + (ch / 5).max(2), p.accent, (ch / 10).max(1));
    // the dock at the bottom middle
    let (dw, dh) = (w / 3, (h / 12).max(3));
    let (dx, dy) = ((w - dw) / 2, h.saturating_sub(dh + (h / 16).max(1)));
    over(&mut px, dx, dy, dx + dw, dy + dh, Color { a: 170, ..p.rim }, (dh / 2).max(1));
    over(&mut px, dx + 1, dy + 1, dx + dw - 1, dy + dh - 1, Color { a: 150, ..p.glass }, (dh / 2).max(1));
    px
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    /// A theme whose wallpaper is one pale plain colour still shows a desktop: the bar, the window
    /// and the dock are seen, at the preview's size and at the small tiles' (the owner, 2026-12-19:
    /// "มันควรจะจัดให้ดีกว่านี้" of ปรับแต่ง, where graphite on a light desktop was an empty square).
    #[test]
    fn a_plain_pale_theme_is_not_an_empty_square() {
        for id in ["graphite", "grove", "ocean"] {
            let l = Look { mode: Mode::Light, wallpaper: Wallpaper::Plain, ..Look::default().choose(id) };
            let p = l.palette(12, None);
            let flat = (p.plain.r as u32) << 16 | (p.plain.g as u32) << 8 | p.plain.b as u32;
            for (w, h) in [(250, 156), (142, 74), (112, 58)] {
                let px = tile(&vec![flat; w * h], w, h, &p);
                let far = |q: u32| {
                    let d = |s: u32, v: u8| (((q >> s) & 0xff) as i32 - v as i32).abs();
                    d(16, p.plain.r).max(d(8, p.plain.g)).max(d(0, p.plain.b)) > 6
                };
                let seen = px.iter().filter(|q| far(**q)).count();
                assert!(seen * 100 / px.len() >= 8, "{id} {w}x{h}: only {seen} of {} pixels drawn", px.len());
                // the bar at the top is one of them, whatever the window and dock do
                assert!(px[..w].iter().any(|q| far(*q)), "{id} {w}x{h}: no bar at the top");
            }
        }
    }

    #[test]
    fn the_first_theme_is_look_2_lifted_from_black() {
        let p = Look::default().palette(12, None);
        // Look 2's hue (desktop/docs/look2.md), lighter: within a step of rounding
        let near = |a: Color, b: (u8, u8, u8)| (a.r as i32 - b.0 as i32).abs() <= 3 && (a.g as i32 - b.1 as i32).abs() <= 3 && (a.b as i32 - b.2 as i32).abs() <= 3;
        assert!(near(p.window, (26, 58, 42)), "{:?}", p.window);
        assert!(near(p.rim, (62, 132, 97)), "{:?}", p.rim);
        assert!(near(p.text, (232, 255, 243)), "{:?}", p.text);
        assert!(near(p.muted, (176, 221, 199)), "{:?}", p.muted);
        assert!(near(p.glass, (20, 49, 34)) && p.glass.a == 140, "{:?}", p.glass);
        // its accent the grove pack's (Phai Glass's emerald), as program windows wear it
        assert_eq!(p.accent, Color::rgb(0x10, 0xb9, 0x81));
        assert!(!p.tint().is_none());
        // a theme's own dark wallpaper is not laid under its light look (graphite)
        for id in ["graphite", "grove"] {
            let l = Look { mode: Mode::Light, ..Look::default().choose(id) };
            assert!(!l.palette(12, None).plain.is_dark(), "{id}");
        }
    }

    #[test]
    fn a_look_goes_to_its_file_and_back() {
        let mut l = Look::default().choose("ocean");
        l.accent = Some(Color::rgb(1, 2, 3));
        l.wallpaper = Wallpaper::Picture;
        l.picture = "/home/a/รูปภาพ/ทะเล.jpg".into();
        l.fit = Fit::Center;
        l.plain = Some(Color::rgb(9, 9, 9));
        l.glass = 40;
        l.window = Some(Color::rgb(7, 8, 9));
        l.wind = true;
        l.mode = Mode::Auto;
        l.accent_from_picture = true;
        assert_eq!(Look::parse(&l.to_text()), l);
        assert_eq!(Look::parse(&Look::default().to_text()), Look::default());
    }

    #[test]
    fn what_cannot_be_read_keeps_the_themes_own() {
        // half written, by hand, nonsense: still a look
        let l = Look::parse("theme = sunset\nmode = sideways\naccent = #zz\nglass = 999\nwallpaper = picture\nfit\n=\n\0\nwindow = \n");
        assert_eq!(l.theme, "sunset");
        assert_eq!(l.mode, Mode::Dark);
        assert_eq!(l.accent, None);
        assert_eq!(l.glass, 100);
        // a picture with no path is the grove; a file that says the lake keeps it
        assert_eq!(l.wallpaper, Wallpaper::Grove);
        let g = Look::parse("theme = ocean\nwallpaper = lake\n");
        assert_eq!((g.wallpaper, Look::parse(&g.to_text()).wallpaper), (Wallpaper::Lake, Wallpaper::Lake));
        assert_eq!(Look::parse("theme = nobody's").theme, "grove");
        assert_eq!(Look::parse(""), Look::default());
        // a path past the most is not taken
        assert!(Look::parse(&format!("picture = /{}", "a".repeat(10_000))).picture.is_empty());
    }

    #[test]
    fn choosing_a_theme_sets_its_mode_glass_and_wallpaper_but_keeps_the_picture() {
        let mut l = Look::default();
        l.picture = "/p.png".into();
        l.accent = Some(Color::rgb(255, 0, 0));
        let m = l.choose("morning");
        assert_eq!((m.mode, m.accent, m.picture.as_str()), (Mode::Light, None, "/p.png"));
        let g = l.choose("graphite");
        assert_eq!((g.wallpaper, g.glass), (Wallpaper::Plain, 0));
        // light stays light, dark dark, by the time by the time; the bamboo's two bring their own
        for id in ["ocean", "sunset", "royal", "graphite"] {
            for mode in [Mode::Light, Mode::Dark, Mode::Auto] {
                assert_eq!(Look { mode, ..Look::default() }.choose(id).mode, mode, "{id}");
            }
        }
        // a family keeps the mode (the bamboo's too); a light theme's own id makes it light; Auto stays
        assert_eq!((m.choose("ocean").mode, m.choose("ocean").choose("grove").mode), (Mode::Light, Mode::Light));
        assert_eq!((l.choose("sky").mode, l.choose("sky").theme.as_str()), (Mode::Light, "ocean"));
        assert_eq!(Look { mode: Mode::Auto, ..Look::default() }.choose("bloom").mode, Mode::Auto);
        // graphite's glass is opaque
        let p = g.palette(12, None);
        assert_eq!((p.glass.a, p.glass_clear.a), (255, 255));
    }

    /// Each wallpaper of Phai's is kept in the file and through a change of theme; a plain theme is plain.
    #[test]
    fn a_wallpaper_chosen_stays_through_the_themes() {
        for w in [Wallpaper::Lake, Wallpaper::Grove, Wallpaper::Dawn, Wallpaper::Ribbon] {
            let l = Look { wallpaper: w, ..Look::default() };
            assert_eq!(Look::parse(&l.to_text()).wallpaper, w);
            assert_eq!(l.choose("ocean").wallpaper, w);
            assert_eq!(l.choose("graphite").wallpaper, Wallpaper::Plain);
        }
    }

    /// A picture of another hue than the grove's (phai-os's lake, 185) comes to the theme's own, as light as it was.
    #[test]
    fn a_picture_of_its_own_hue_takes_the_themes() {
        let teal = 0x20_70_78;
        let g = Look::default().palette(0, None).tint();
        assert_eq!(g.from_hue(185.0).turn_px(teal), teal, "the bamboo's theme leaves it");
        assert_eq!(Tint::NONE.from_hue(185.0).turn_px(teal), teal);
        let sea = Look::default().choose("ocean").palette(0, None).tint().from_hue(185.0).turn_px(teal);
        let c = [sea >> 16 & 255, sea >> 8 & 255, sea & 255];
        assert!(c[2] > c[1] && c[1] >= c[0], "blue in the ocean's: {c:?}");
        let l = |p: u32| luma(&[(p >> 16 & 255) as f32, (p >> 8 & 255) as f32, (p & 255) as f32]);
        assert!((l(sea) - l(teal)).abs() < 4.0);
    }

    /// Each set is worn whole, known again as itself after a file, and keeps the person's own picture.
    #[test]
    fn a_set_is_a_picture_and_its_colours_together() {
        assert_eq!((SETS[0].theme, SETS[0].wallpaper), ("grove", Wallpaper::Grove), "the bamboo first");
        let mine = Look { picture: "/home/a/แมว.png".into(), wallpaper: Wallpaper::Picture, accent: Some(ACCENTS[2]), accent_from_picture: true, window: Some(WINDOWS[1]), mode: Mode::Auto, wind: false, ..Look::default() };
        for (i, s) in SETS.iter().enumerate() {
            let p = PRESETS.iter().find(|p| p.id == s.theme).unwrap_or_else(|| panic!("{}: no theme {}", s.th, s.theme));
            let l = mine.wear(s);
            assert_eq!((l.wallpaper, l.preset_at(0).id, l.preset_at(12).id), (s.wallpaper, p.id, p.id), "{}", s.th);
            assert_eq!((l.picture.as_str(), l.wind, l.accent, l.window), ("/home/a/แมว.png", false, None, None));
            assert_eq!(l.set_worn(), Some(i), "{}", s.th);
            assert_eq!(Look::parse(&l.to_text()).set_worn(), Some(i), "{}: from its file", s.th);
            assert_eq!(Look { glass: 40, ..l.clone() }.set_worn(), Some(i), "the glass is the person's");
            // mixed by hand: no set
            assert_eq!(Look { accent: Some(ACCENTS[1]), ..l.clone() }.set_worn(), None);
            assert_eq!(Look { mode: Mode::Auto, ..l }.set_worn(), None);
        }
        assert_eq!(mine.set_worn(), None);
        let mut names: Vec<&str> = SETS.iter().flat_map(|s| [s.th, s.en]).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SETS.len() * 2);
    }

    /// Twelve themes: six colour families, each dark and light, each wearing its pack's colours.
    #[test]
    fn twelve_themes_six_families_each_light_and_dark() {
        assert_eq!(PRESETS.len(), 12);
        let fams: Vec<&str> = families().map(|p| p.id).collect();
        assert_eq!(fams, ["grove", "ocean", "sunset", "royal", "graphite", "lotus"]);
        assert_eq!(FAMILY_NAMES.map(|f| f.0), ["grove", "ocean", "sunset", "royal", "graphite", "lotus"]);
        for f in &fams {
            let (d, l) = (variant(f, false), variant(f, true));
            assert!(!d.light && l.light && d.family == *f && l.family == *f && d.id != l.id, "{f}");
            assert_eq!((d.hue, d.sat), (l.hue, l.sat), "{f}: one hue by night and by day");
        }
        let mut ids: Vec<&str> = PRESETS.iter().map(|p| p.id).collect();
        let mut names: Vec<&str> = PRESETS.iter().map(|p| p.th).collect();
        ids.sort_unstable();
        ids.dedup();
        names.sort_unstable();
        names.dedup();
        assert_eq!((ids.len(), names.len()), (12, 12));
        for p in PRESETS.iter() {
            // the accent is the pack's own, read from its sheet: never the fallback by a pack missing
            let pack = crate::pack::find(p.pack).unwrap_or_else(|| panic!("{}: no pack {}", p.id, p.pack));
            let want = pack.theme().unwrap().in_mode(if p.light { "light" } else { "dark" }).var_color("--accent").unwrap();
            assert_eq!(p.accent, Color { a: 255, ..want }, "{}", p.id);
            assert!(!p.th.is_empty() && !p.en.is_empty());
        }
        // ids a file may hold from before, and the families' plain names
        for (old, fam) in [("morning", "grove"), ("rose", "lotus"), ("pink", "lotus"), ("graphite", "graphite"), ("sky", "ocean")] {
            assert_eq!(Look::parse(&format!("theme = {old}")).theme, fam, "{old}");
        }
        // a file of before: morning, light
        let old = Look::parse("theme = morning\nmode = light\n");
        assert_eq!((old.theme.as_str(), old.mode, old.preset_at(3).id), ("grove", Mode::Light, "morning"));
        // a light theme's id with a mode written after it: the mode wins
        assert_eq!(Look::parse("theme = sky\nmode = dark").preset_at(12).id, "ocean");
        // Auto: the family's light one by day, its dark one by night; the pack and its mode with it
        let a = Look { mode: Mode::Auto, ..Look::default().choose("royal") };
        assert_eq!((a.preset_at(12).id, a.preset_at(22).id), ("queen", "royal"));
        assert_eq!((a.pack_at(12), a.pack_at(22)), (("royal", "light"), ("royal", "dark")));
        assert_eq!(Look::default().pack_at(12), ("grove", "dark"));
        assert_eq!(Look { mode: Mode::Light, ..Look::default() }.pack_at(12), ("light", "light"));
        // by day the light accent, by night the dark: the palette follows
        assert_eq!(a.palette(12, None).light, true);
        assert_ne!(a.palette(12, None).accent, a.palette(22, None).accent);
    }

    #[test]
    fn auto_is_light_by_day_and_dark_by_night() {
        let l = Look { mode: Mode::Auto, ..Look::default() };
        assert!(!l.is_light(5) && l.is_light(6) && l.is_light(17) && !l.is_light(18) && !l.is_light(23));
        assert!(l.palette(12, None).light && !l.palette(22, None).light);
    }

    #[test]
    fn words_and_accent_stay_readable_in_every_theme_and_mode() {
        for p in PRESETS.iter() {
            for mode in [Mode::Light, Mode::Dark] {
                for accent in std::iter::once(None).chain(ACCENTS.iter().copied().map(Some)) {
                    for window in std::iter::once(None).chain(WINDOWS.iter().copied().map(Some)) {
                        let l = Look { mode, accent, window, ..Look::of(p) };
                        let pal = l.palette(12, None);
                        let c = crate::standard::contrast;
                        assert!(c(pal.text, pal.window) >= 7.0, "{} {mode:?} {window:?}: words {:.1}", p.id, c(pal.text, pal.window));
                        assert!(c(pal.muted, pal.window) >= 3.0, "{} {mode:?} {window:?}: muted {:.1}", p.id, c(pal.muted, pal.window));
                        assert!(c(pal.accent, pal.window) >= 3.0, "{} {mode:?} {accent:?}: accent {:.1}", p.id, c(pal.accent, pal.window));
                    }
                }
            }
        }
    }

    #[test]
    fn the_variables_read_as_a_sheet() {
        for p in PRESETS.iter() {
            let vars = Look::of(p).vars(12, None);
            let css = format!(":root {{ {} }}\nbutton {{ background: var(--glass); color: var(--text); border-color: var(--rim); }}", vars.iter().map(|(k, v)| format!("{k}: {v};")).collect::<String>());
            let t = crate::Theme::parse(&css).unwrap_or_else(|e| panic!("{}: {e:?}", p.id));
            assert!(t.var("--accent-glass").is_some(), "the accent's shades are worked out");
            for (k, _) in &vars {
                assert!(crate::standard::is_standard_variable(k), "{k} is in the standard");
            }
        }
    }

    #[test]
    fn a_sheet_follows_the_systems_variables_and_lets_the_last_ones_go() {
        let t = crate::Theme::parse(":root { --accent: #10b981; --glass: rgba(6, 20, 14, 0.55); }\n:root.light { --text: #102018; }\nmenu { background: var(--glass); }\nbutton.primary { background: var(--accent); }\nbutton:hover { background: var(--accent-hover); }").unwrap();
        let q = |kind, class: &'static [&'static str], state| crate::Query { kind, classes: class, id: None, state };
        let bg = |t: &crate::Theme, kind, class, state: crate::State| t.style(&q(kind, class, state)).background;
        let ocean = Look::default().choose("ocean").vars(12, None);
        let o = t.with_system(&ocean);
        let acc = preset("ocean").accent;
        assert_eq!(bg(&o, "button", &["primary"], crate::State::default()), Some(acc));
        // the shades worked out again from the system's accent
        assert_ne!(bg(&o, "button", &[], crate::State { hover: true, ..Default::default() }), bg(&t, "button", &[], crate::State { hover: true, ..Default::default() }));
        assert_ne!(bg(&o, "menu", &[], crate::State::default()), bg(&t, "menu", &[], crate::State::default()));
        // again with the first theme's: the ocean's let go, the same as read once with the first's
        let first = Look::default().vars(12, None);
        let back = o.with_system(&first);
        assert_eq!(bg(&back, "menu", &[], crate::State::default()), bg(&t.with_system(&first), "menu", &[], crate::State::default()));
        // the mode is kept
        let light = t.in_mode("light").with_system(&ocean);
        assert_eq!(light.mode(), Some("light"));
        // following: read once a generation
        let a = t.following(1, &ocean);
        assert!(Arc::ptr_eq(&a, &t.following(1, &ocean)));
        assert!(!Arc::ptr_eq(&a, &t.following(2, &ocean)));
        // nothing from the system: the sheet as it is
        assert_eq!(bg(&t.with_system(&[]), "menu", &[], crate::State::default()), bg(&t, "menu", &[], crate::State::default()));
    }

    #[test]
    fn the_grove_turns_to_the_themes_hue() {
        let green = [46.0 / 255.0, 130.0 / 255.0, 80.0 / 255.0];
        let y = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        for p in PRESETS.iter().filter(|p| !p.light) {
            let t = Tint::new(p.hue, p.sat, false);
            let o = t.apply(green);
            // as light in every theme, lighter than it was drawn
            assert!((y(o) - y(Tint::new(150.0, 1.0, false).apply(green))).abs() < 0.06 && y(o) > y(green) * 1.1, "{}: {:?}", p.id, o);
            // white stays short of white: no culm glares
            assert!(y(t.apply([0.9, 1.0, 0.9])) < 0.85, "{}", p.id);
            let c = Color::rgb((o[0] * 255.0) as u8, (o[1] * 255.0) as u8, (o[2] * 255.0) as u8);
            let (h, s, _) = to_hsl(c);
            if p.sat >= 1.0 {
                let d = (h - p.hue).rem_euclid(360.0).min((p.hue - h).rem_euclid(360.0));
                assert!(d < 25.0, "{}: hue {h} for {}", p.id, p.hue);
            } else {
                assert!(s < 0.2, "{}: grey, saturation {s}", p.id);
            }
        }
        // morning: the night sky turns light, a lit culm darker than it
        let m = Tint::new(150.0, 1.0, true);
        let (sky, culm) = (m.apply([2.0 / 255.0, 8.0 / 255.0, 5.0 / 255.0]), m.apply([0.55, 0.8, 0.6]));
        assert!(y(sky) > 0.93 && y(culm) < y(sky) - 0.3, "{sky:?} {culm:?}");
        assert_eq!(Tint::NONE.apply_px(0x123456), 0x123456);
        // a row is its pixels one by one, whatever its length
        let row: Vec<u32> = (0..60_007u32).map(|i| i.wrapping_mul(0x9E37_79B1) >> 8).collect();
        for tint in [Tint::NONE, Tint::new(210.0, 0.8, false), Tint::new(20.0, 1.0, true), Tint::new(150.0, 0.0, false)] {
            for part in [&row[..], &row[..7], &row[..8], &row[..0]] {
                let mut done = part.to_vec();
                tint.apply_row(&mut done);
                assert!(done.iter().zip(part).all(|(d, p)| *d == tint.apply_px(*p)), "{tint:?} {}", part.len());
            }
        }
        // the table's pixels are the curve's, within a step
        for tint in [m, Tint::new(150.0, 1.0, false), Tint::new(24.0, 1.0, false), Tint::new(272.0, 1.0, true)] {
            for i in 0..20_000u32 {
                let p = i.wrapping_mul(2_654_435_761) >> 8;
                let part = |s: u32| (p >> s & 0xff) as f32 / 255.0;
                let (got, want) = (tint.apply_px(p), tint.apply([part(16), part(8), part(0)]));
                for (s, w) in [(16, want[0]), (8, want[1]), (0, want[2])] {
                    assert!(((got >> s & 0xff) as f32 - w * 255.0).abs() <= 1.5, "{p:06x}: {got:06x}, {want:?}");
                }
            }
        }
    }

    #[test]
    fn a_pictures_colour_is_its_most_lively_one() {
        // mostly a blue sky, some grey road, a little red
        let mut px = vec![0x2a6fd6u32; 6000];
        px.extend(vec![0x808080u32; 3000]);
        px.extend(vec![0xd62a2au32; 500]);
        let c = accent_of(&px).unwrap();
        let (h, _, _) = to_hsl(c);
        assert!((200.0..240.0).contains(&h), "{h}");
        assert_eq!(accent_of(&vec![0x808080; 100]), None);
        assert_eq!(accent_of(&[]), None);
        // huge: only a sample is looked at
        assert!(accent_of(&vec![0x2a6fd6u32; 20_000_000]).is_some());
    }

    #[test]
    fn a_tile_has_the_window_and_the_accent_on_the_wallpaper() {
        let p = Look::default().palette(12, None);
        let t = tile(&vec![0; 138 * 70], 138, 70, &p);
        assert_eq!(t.len(), 138 * 70);
        let a = p.accent;
        let accent = (a.r as u32) << 16 | (a.g as u32) << 8 | a.b as u32;
        assert!(t.contains(&accent));
        // a wallpaper of the wrong size does not panic
        assert_eq!(tile(&[1, 2, 3], 20, 10, &p).len(), 200);
        assert_eq!(tile(&[], 1, 1, &p).len(), 1);
    }
}
