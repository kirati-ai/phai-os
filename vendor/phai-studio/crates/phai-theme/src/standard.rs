//! The one standard every theme speaks (the owner, 2026-12-06: "อิสระของคนสร้างงาน สร้างโปรแกรม มันต้องเป็น
//! standardize"): the kinds a rule may name, each kind's classes, the variables. Anyone may draw a theme
//! any way they like, but with these names, so anyone's theme fits anyone's program and a program may
//! change its theme without breaking. [`crate::Theme::check`] says where a sheet steps outside it, or
//! gives a background its words cannot be read on. docs/theme-standard.md is written from these lists.

/// The kinds of control a rule may name, Windows and Phai OS alike (`edit` is a text area and a
/// number box too; a grid is a `list`, rich text an `edit`, a link a `label`, a split a `group`;
/// `canvas` a program's own drawing surface; `menu` a menu that drops down or opens on a right-click:
/// its paper, `menu:hover` the row under the pointer).
pub const KINDS: &[&str] = &[
    "window", "label", "button", "checkbox", "radio", "edit", "combo", "list", "tree", "tabs", "group", "date", "progress", "slider", "statusbar", "toolbar", "menubar", "menu", "calendar", "chart", "picture", "panel", "canvas",
];

/// Each kind's standard classes (the looks a theme gives them; a form chooses one in Class). `*`:
/// any kind. A picture's tiles are `tile tile-<colour>` (see [`TILE_COLOURS`]).
pub const CLASSES: &[(&str, &[&str])] = &[
    ("*", &["muted", "float", "primary", "secondary", "danger", "success", "warning", "info", "solid", "soft", "outline", "ghost", "glass", "sm", "md", "lg"]),
    ("button", &["primary", "choice", "flat", "quiet", "nav", "danger", "owner", "link", "pager", "pager-page", "pager-current", "pager-gap"]),
    ("label", &["heading", "dim", "section", "right", "center", "emerald", "wrap"]),
    ("panel", &["dock", "launcher", "menubar", "document", "card", "group", "chips", "line", "field", "bar", "frame", "mirror", "ribbon", "backstage", "ruler"]),
    ("group", &["group", "card"]),
    ("checkbox", &["switch"]),
    ("combo", &["segmented"]),
    ("list", &["compact", "desktop"]),
    // numeric, username, latin, new-password, one-time-code: what a phone's keyboard is told on a page (phai_surface::html)
    ("edit", &["password", "address", "numeric", "username", "latin", "new-password", "one-time-code"]),
    ("picture", &["tile", "app"]),
];

/// A tile's colours: `tile-blue`.
pub const TILE_COLOURS: &[&str] = &["green", "blue", "violet", "orange", "pink", "teal", "red", "indigo", "gray", "slate"];

/// The variables of `:root` every theme speaks (the standard sheet's own, light.css), in layers
/// (docs/theme-plan.md 1): the raw colours (`--brand`, the intents), what they mean (`--surface`,
/// `--text`, `--accent`...), sizes and motion (`--radius-*`, `--text-*`, `--elevation-*`,
/// `--motion-*`). Each intent's shades and the brand's scale are worked out by the reader when a
/// theme does not give them ([`is_standard_variable`]).
pub const VARIABLES: &[&str] = &[
    "--brand", "--secondary", "--danger", "--success", "--warning", "--info",
    "--accent", "--accent-hover", "--accent-pressed", "--accent-tint", "--accent-tint-pressed", "--border", "--border-strong", "--disabled-bg", "--disabled-border", "--disabled-text", "--icon", "--muted", "--raised", "--rule", "--surface", "--text", "--hover", "--canvas", "--bar", "--track", "--icon-style",
    "--radius-s", "--radius-m", "--radius-l", "--radius-pill", "--text-s", "--text-m", "--text-l", "--text-xl", "--elevation-0", "--elevation-1", "--elevation-2", "--elevation-3", "--motion-fast", "--motion-normal",
    // Phai OS's glass (a person's look, look.rs): the frost of bars and menus, of cards, of the login card; its edge;
    // under every window; a group of rows; faint tiles of the words' colour; the plain wallpaper
    "--glass", "--glass-strong", "--glass-clear", "--rim", "--window", "--group", "--faint", "--faint-hover", "--faint-strong", "--wallpaper",
];

/// The variants table (docs/theme-plan.md 3): classes any control takes, one from each axis,
/// together - `button.danger.outline.sm`. Intent: what it means; look: how it is drawn; size.
pub const INTENTS: &[&str] = &["primary", "secondary", "danger", "success", "warning", "info"];
pub const LOOKS: &[&str] = &["solid", "soft", "outline", "ghost", "glass"];
pub const SIZES: &[&str] = &["sm", "md", "lg"];

/// The modes one theme may hold, `:root.dark { }` beside `:root { }` (docs/theme-plan.md 2).
pub const MODES: &[&str] = &["light", "dark", "contrast"];

/// An intent's colour variable's name: `primary` is the accent.
pub fn intent_var(intent: &str) -> &str {
    if intent == "primary" {
        "accent"
    } else {
        intent
    }
}

/// The shades the reader works out for each intent colour (`--danger-hover`...), and `--on-danger`.
pub const SHADES: &[&str] = &["-hover", "-pressed", "-tint", "-tint-pressed", "-text", "-glass", "-glass-edge"];

/// Whether a variable is the standard's: listed, a step of the brand's scale, or an intent's shade.
pub fn is_standard_variable(name: &str) -> bool {
    if VARIABLES.contains(&name) || name.strip_prefix("--brand-").is_some_and(|n| crate::tokens::BRAND_STEPS.iter().any(|(s, _)| s.to_string() == n)) {
        return true;
    }
    INTENTS.iter().map(|i| intent_var(i)).any(|v| name.strip_prefix("--on-") == Some(v) || name.strip_prefix("--").and_then(|n| n.strip_prefix(v)).is_some_and(|shade| SHADES.contains(&shade)))
}

/// Whether `class` is a standard class of `kind` (or of any kind).
pub fn is_standard_class(kind: Option<&str>, class: &str) -> bool {
    if class.starts_with("cursor-") || class == "start-hidden" || class.strip_prefix("tile-").is_some_and(|c| TILE_COLOURS.contains(&c)) {
        return true;
    }
    CLASSES.iter().filter(|(k, _)| *k == "*" || kind.is_none_or(|kind| kind == *k)).any(|(_, cs)| cs.contains(&class))
}

/// Something a sheet does that a theme on the standard should not.
#[derive(Clone, Debug, PartialEq)]
pub enum Concern {
    /// A kind no Phai control is (`buton`).
    Kind(String),
    /// A class outside the standard: other themes will not style it (the selector, the class).
    Class(String, String),
    /// A variable outside the standard: other themes will not give it.
    Variable(String),
    /// A mode outside the standard (`:root.sepia`): programs will not choose it.
    Mode(String),
    /// A background with no colour for the words on it, here or in a rule under it (the selector).
    NoWords(String),
    /// Words hard to read on their background: the selector and the contrast (1 to 21; 4.5 is
    /// what words need, 3 what large ones need).
    LowContrast(String, f32),
}

/// One concern and the line of the sheet it is on (0: the sheet as a whole).
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub line: usize,
    pub concern: Concern,
}

/// WCAG's contrast between two colours, 1 to 21.
pub fn contrast(a: crate::Color, b: crate::Color) -> f32 {
    let lum = |c: crate::Color| {
        let ch = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r) + 0.7152 * ch(c.g) + 0.0722 * ch(c.b)
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}
