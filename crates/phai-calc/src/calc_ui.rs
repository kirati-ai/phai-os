// Made by Phai Studio from calc.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Calc",
    title: "เครื่องคิดเลขไผ่ · Phai Calculator",
    size: [580, 340],
    controls: &[
        Control { kind: Kind::Label, id: "expr", text: "", bounds: [16, 6, 400, 22], anchor: 3, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "display", text: "0", bounds: [16, 28, 400, 46], anchor: 3, class: "right", image: "", font_size: 26, bold: true, on_click: "" },
        Control { kind: Kind::Combo, id: "angle", text: "องศา\nเรเดียน", bounds: [16, 84, 150, 26], anchor: 3, class: "segmented", image: "", font_size: 0, bold: false, on_click: "angle" },
        Control { kind: Kind::Button, id: "mc", text: "MC", bounds: [216, 84, 44, 26], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "memory" },
        Control { kind: Kind::Button, id: "mr", text: "MR", bounds: [266, 84, 44, 26], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "memory" },
        Control { kind: Kind::Button, id: "mplus", text: "M+", bounds: [316, 84, 44, 26], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "memory" },
        Control { kind: Kind::Button, id: "mminus", text: "M−", bounds: [366, 84, 44, 26], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "memory" },
        Control { kind: Kind::Button, id: "sin", text: "sin", bounds: [16, 122, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "func" },
        Control { kind: Kind::Button, id: "cos", text: "cos", bounds: [74, 122, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "func" },
        Control { kind: Kind::Button, id: "tan", text: "tan", bounds: [132, 122, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "func" },
        Control { kind: Kind::Button, id: "clear", text: "C", bounds: [198, 122, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "clear" },
        Control { kind: Kind::Button, id: "back", text: "", bounds: [256, 122, 52, 30], anchor: 3, class: "", image: "back", font_size: 14, bold: false, on_click: "back" },
        Control { kind: Kind::Button, id: "percent", text: "%", bounds: [314, 122, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "after" },
        Control { kind: Kind::Button, id: "divide", text: "÷", bounds: [372, 122, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "ln", text: "ln", bounds: [16, 162, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "func" },
        Control { kind: Kind::Button, id: "log", text: "log", bounds: [74, 162, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "func" },
        Control { kind: Kind::Button, id: "sqrt", text: "√", bounds: [132, 162, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "func" },
        Control { kind: Kind::Button, id: "d7", text: "7", bounds: [198, 162, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d8", text: "8", bounds: [256, 162, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d9", text: "9", bounds: [314, 162, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "times", text: "×", bounds: [372, 162, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "square", text: "x²", bounds: [16, 202, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "after" },
        Control { kind: Kind::Button, id: "power", text: "xⁿ", bounds: [74, 202, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "recip", text: "1/x", bounds: [132, 202, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "recip" },
        Control { kind: Kind::Button, id: "d4", text: "4", bounds: [198, 202, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d5", text: "5", bounds: [256, 202, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d6", text: "6", bounds: [314, 202, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "minus", text: "−", bounds: [372, 202, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "open", text: "(", bounds: [16, 242, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "bracket" },
        Control { kind: Kind::Button, id: "close", text: ")", bounds: [74, 242, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "bracket" },
        Control { kind: Kind::Button, id: "fact", text: "n!", bounds: [132, 242, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "after" },
        Control { kind: Kind::Button, id: "d1", text: "1", bounds: [198, 242, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d2", text: "2", bounds: [256, 242, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d3", text: "3", bounds: [314, 242, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "plus", text: "+", bounds: [372, 242, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "pi", text: "π", bounds: [16, 282, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "constant" },
        Control { kind: Kind::Button, id: "e", text: "e", bounds: [74, 282, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "constant" },
        Control { kind: Kind::Button, id: "ans", text: "Ans", bounds: [132, 282, 52, 30], anchor: 3, class: "quiet", image: "", font_size: 12, bold: false, on_click: "constant" },
        Control { kind: Kind::Button, id: "negate", text: "±", bounds: [198, 282, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "negate" },
        Control { kind: Kind::Button, id: "d0", text: "0", bounds: [256, 282, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "point", text: ".", bounds: [314, 282, 52, 30], anchor: 3, class: "", image: "", font_size: 14, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "equals", text: "=", bounds: [372, 282, 52, 30], anchor: 3, class: "primary", image: "", font_size: 14, bold: false, on_click: "equals" },
        Control { kind: Kind::Panel, id: "rule", text: "", bounds: [440, 12, 1, 316], anchor: 3, class: "line", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "history_title", text: "ที่คิดไว้", bounds: [446, 8, 126, 20], anchor: 3, class: "dim", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::List, id: "history", text: "ยังไม่ได้คิด", bounds: [446, 32, 126, 300], anchor: 3, class: "compact", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// It opens at the form's size, not filling the screen (the form's `opens`): the program's `own_size()` gives it.
pub const OWN_SIZE: bool = true;

/// The languages the form has words in besides its own (Thai): a table beside it each
/// (`<form>.<lang>.phs`), and English from its controls' `text_en` too.
pub const LANGUAGES: &[&str] = &["en"];

/// The form's words in en, by key (`ok.Text`, `menu.file.new`), sorted.
pub static WORDS_EN: phai_surface::words::Table = &[
    ("angle.Text", "Degrees\nRadians"),
    ("ans.Text", "Ans"),
    ("clear.Text", "C"),
    ("cos.Text", "cos"),
    ("e.Text", "e"),
    ("fact.Text", "n!"),
    ("form.Title", "Phai Calculator"),
    ("history.Text", "Nothing worked out yet"),
    ("history_title.Text", "History"),
    ("ln.Text", "ln"),
    ("log.Text", "log"),
    ("mc.Text", "MC"),
    ("mminus.Text", "M−"),
    ("mplus.Text", "M+"),
    ("mr.Text", "MR"),
    ("pi.Text", "π"),
    ("power.Text", "xⁿ"),
    ("recip.Text", "1/x"),
    ("sin.Text", "sin"),
    ("square.Text", "x²"),
    ("tan.Text", "tan"),
];

/// The form's words in `lang` (`en`); none when it has none in that language: its own then.
pub fn words(lang: &str) -> Option<phai_surface::words::Table> {
    match lang {
        "en" => Some(WORDS_EN),
        _ => None,
    }
}

/// Shows the form in `lang` (`en`; empty, or one it has no words in: its own, Thai): every
/// word changes at once, on the next drawing.
pub fn set_language(live: &mut phai_surface::Live, lang: &str) {
    live.set_words(lang, words(lang));
}

/// The form's title in the language of `table` (`live.words`).
pub fn title_in(table: Option<phai_surface::words::Table>) -> &'static str {
    phai_surface::words::word(table, "form.Title", FORM.title)
}

/// The form's theme as designed (its `theme`, the project's sheet): laid over Phai OS's own look.
pub const THEME_CSS: &str = "";
/// The controls' own looks (their properties, their states): over the theme.
pub const OWN_CSS: &str = "#display { font-weight: bold }\n";
/// The form's sheet, read once: `live.css = sheet()` (None: Phai OS's own look alone).
pub fn sheet() -> Option<std::sync::Arc<phai_surface::sheet::Sheet>> {
    static SHEET: std::sync::OnceLock<Option<std::sync::Arc<phai_surface::sheet::Sheet>>> = std::sync::OnceLock::new();
    SHEET.get_or_init(|| phai_surface::sheet::layered(THEME_CSS, OWN_CSS)).clone()
}

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait CalcEvents {
    fn angle(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn memory(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn func(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn clear(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn back(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn after(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn op(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn digit(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn recip(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn bracket(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn constant(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn negate(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn equals(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: CalcEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "angle" => events.angle(c),
        "memory" => events.memory(c),
        "func" => events.func(c),
        "clear" => events.clear(c),
        "back" => events.back(c),
        "after" => events.after(c),
        "op" => events.op(c),
        "digit" => events.digit(c),
        "recip" => events.recip(c),
        "bracket" => events.bracket(c),
        "constant" => events.constant(c),
        "negate" => events.negate(c),
        "equals" => events.equals(c),
        _ => {}
    }
}
