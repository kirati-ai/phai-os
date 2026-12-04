// Made by Phai Studio from notes.phf - do not change this file; change the form.
// Everything here is written again on every save. A form for Phai OS (platform = "phai"):
// phai-surface lays it out and draws it in water-drop glass.

#![allow(dead_code)]

use phai_surface::{Control, Form, Kind};

/// The form as designed.
pub static FORM: Form = Form {
    name: "Notes",
    title: "สมุดจด",
    size: [640, 480],
    controls: &[
        Control { kind: Kind::Button, id: "new_page", text: "หน้าใหม่", bounds: [12, 12, 124, 38], anchor: 3, class: "", image: "add", font_size: 0, bold: false, on_click: "new_page" },
        Control { kind: Kind::Button, id: "save", text: "บันทึก", bounds: [144, 12, 112, 38], anchor: 3, class: "", image: "ok", font_size: 0, bold: false, on_click: "save" },
        Control { kind: Kind::Label, id: "status", text: "", bounds: [264, 18, 364, 28], anchor: 7, class: "dim right", image: "", font_size: 0, bold: false, on_click: "" },
        Control { kind: Kind::Text, id: "page", text: "พิมพ์ที่นี่ บันทึกให้เองทุกครั้งที่หยุดพิมพ์", bounds: [12, 60, 616, 408], anchor: 15, class: "", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};

/// What its controls do: the method each click calls, given the control clicked (as WinForms'
/// sender: buttons may share a method). Each does nothing until the program says.
pub trait NotesEvents {
    fn new_page(&mut self, sender: &Control) {
        let _ = sender;
    }
    fn save(&mut self, sender: &Control) {
        let _ = sender;
    }
}

/// Calls the method of the control clicked (from `FORM.hit`).
pub fn clicked<E: NotesEvents + ?Sized>(events: &mut E, c: &Control) {
    match c.on_click {
        "new_page" => events.new_page(c),
        "save" => events.save(c),
        _ => {}
    }
}
