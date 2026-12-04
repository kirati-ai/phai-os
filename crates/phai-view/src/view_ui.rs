// Made by Phai Studio from view.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "View",
    title: "ดูรูป",
    size: [800, 560],
    controls: &[
        Control { kind: Kind::Panel, id: "picture", text: "", bounds: [0, 0, 800, 500], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Button, id: "previous", text: "ก่อนหน้า", bounds: [12, 510, 124, 38], anchor: 9, class: "", image: "back", font_size: 0, bold: false, on_click: "previous" },
        Control { kind: Kind::Button, id: "next", text: "ถัดไป", bounds: [144, 510, 96, 38], anchor: 9, class: "", image: "", font_size: 0, bold: false, on_click: "next" },
        Control { kind: Kind::Button, id: "turn", text: "หมุน", bounds: [248, 510, 100, 38], anchor: 9, class: "", image: "restart", font_size: 0, bold: false, on_click: "turn" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [356, 516, 432, 28], anchor: 13, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait ViewEvents {
    fn previous(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn next(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn turn(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: ViewEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "previous" => events.previous(c),
        "next" => events.next(c),
        "turn" => events.turn(c),
        _ => {}
    }
}
