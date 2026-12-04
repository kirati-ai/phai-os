// Made by Phai Studio from calc.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Calc",
    title: "เครื่องคิดเลข",
    size: [320, 458],
    controls: &[
        Control { kind: Kind::Label, id: "expr", text: "", bounds: [16, 14, 288, 26], anchor: 7, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Label, id: "display", text: "0", bounds: [16, 42, 288, 60], anchor: 7, class: "right", image: "", font_size: 30, bold: true, on_click: "" },
        Control { kind: Kind::Button, id: "clear", text: "C", bounds: [16, 120, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "clear" },
        Control { kind: Kind::Button, id: "back", text: "", bounds: [90, 120, 66, 58], anchor: 3, class: "", image: "back", font_size: 16, bold: false, on_click: "back" },
        Control { kind: Kind::Button, id: "percent", text: "%", bounds: [164, 120, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "percent" },
        Control { kind: Kind::Button, id: "divide", text: "÷", bounds: [238, 120, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "d7", text: "7", bounds: [16, 186, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d8", text: "8", bounds: [90, 186, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d9", text: "9", bounds: [164, 186, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "times", text: "×", bounds: [238, 186, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "d4", text: "4", bounds: [16, 252, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d5", text: "5", bounds: [90, 252, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d6", text: "6", bounds: [164, 252, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "minus", text: "−", bounds: [238, 252, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "d1", text: "1", bounds: [16, 318, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d2", text: "2", bounds: [90, 318, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "d3", text: "3", bounds: [164, 318, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "plus", text: "+", bounds: [238, 318, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "op" },
        Control { kind: Kind::Button, id: "negate", text: "±", bounds: [16, 384, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "negate" },
        Control { kind: Kind::Button, id: "d0", text: "0", bounds: [90, 384, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "digit" },
        Control { kind: Kind::Button, id: "point", text: ".", bounds: [164, 384, 66, 58], anchor: 3, class: "", image: "", font_size: 16, bold: false, on_click: "point" },
        Control { kind: Kind::Button, id: "equals", text: "=", bounds: [238, 384, 66, 58], anchor: 3, class: "primary", image: "", font_size: 16, bold: false, on_click: "equals" },
    ],
};

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait CalcEvents {
    fn clear(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn back(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn percent(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn op(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn digit(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn negate(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn point(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn equals(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: CalcEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "clear" => events.clear(c),
        "back" => events.back(c),
        "percent" => events.percent(c),
        "op" => events.op(c),
        "digit" => events.digit(c),
        "negate" => events.negate(c),
        "point" => events.point(c),
        "equals" => events.equals(c),
        _ => {}
    }
}
