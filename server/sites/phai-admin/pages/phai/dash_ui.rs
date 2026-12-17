// Made by Phai Studio from dash.phf - do not change this file; change the form.
// Everything here is written again on every save. A web form of ภาษาไผ่ (platform = "phs"):
// dash.rs puts it in its module with include!("dash_ui.rs"); phs-form makes the page.

/// The form as designed.
pub static FORM: phs_form::Form<'static> = phs_form::Form {
    name: "Dash",
    title: "ภาพรวม",
    size: [600, 1240],
    controls: &[
        phs_form::Control { kind: phs_form::Kind::Label, id: "title", text: "ภาพรวมเครื่อง", bounds: [16, 12, 568, 36], anchor: 3, class: "heading", image: "", font_size: 0, bold: false, on_click: "" },
        phs_form::Control { kind: phs_form::Kind::Label, id: "said", text: "", bounds: [16, 56, 568, 24], anchor: 3, class: "danger start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
        phs_form::Control { kind: phs_form::Kind::Label, id: "facts", text: "เปิดมา 3 วัน · โหลด 0.12 · หน่วยความจำ 12 %", bounds: [16, 56, 568, 24], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        phs_form::Control { kind: phs_form::Kind::Chart, id: "machine", text: "เครื่องในชั่วโมงล่าสุด (%)", bounds: [16, 92, 568, 260], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        phs_form::Control { kind: phs_form::Kind::Chart, id: "net", text: "เครือข่าย (KB ต่อวินาที)", bounds: [16, 364, 568, 260], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        phs_form::Control { kind: phs_form::Kind::Chart, id: "people", text: "คนเข้าระบบวันนี้ (คน)", bounds: [16, 636, 568, 260], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        phs_form::Control { kind: phs_form::Kind::Chart, id: "nights", text: "สำรองข้อมูล 7 คืนล่าสุด (MiB)", bounds: [16, 908, 568, 260], anchor: 3, class: "", image: "", font_size: 0, bold: false, on_click: "" },
        phs_form::Control { kind: phs_form::Kind::Label, id: "nights_said", text: "", bounds: [16, 1180, 568, 48], anchor: 3, class: "danger start-hidden", image: "", font_size: 0, bold: false, on_click: "" },
    ],
};


/// What the page does: `load` each time it is made, and the method each button calls,
/// given the button (buttons may share a method). Each does nothing until the program says.
pub trait DashEvents {
    /// Each time the page is made (shown, or a button pressed), before the bound grids are read and
    /// what the visitor typed is put back: fill the lists (`ui.is_post_back()` says which).
    fn load(&mut self, ui: &mut phs_form::Ui, db: &crate::phs_site::Db) -> phs::Result<()> {
        let _ = (ui, db);
        Ok(())
    }
}

/// The page made: the program's `load`, then the grids bound to tables read (so `load` may
/// make a table first, as WebForms binds after Page_Load).
fn dash_made(me: &mut Dash, ui: &mut phs_form::Ui, db: &crate::phs_site::Db) -> phs::Result<()> {
    DashEvents::load(me, ui, db)?;
    Ok(())
}

/// Calls the method of the button pressed.
fn dash_clicked(me: &mut Dash, ui: &mut phs_form::Ui, db: &crate::phs_site::Db, c: &phs_form::Control) -> phs::Result<()> {
    let _ = (me, ui, db, c);
    Ok(())
}

/// What dash.phs shows.
pub struct Page {
    pub form: phs::Html,
}

pub fn load(req: &phs::Request, db: &crate::phs_site::Db) -> phs::Result<Page> {
    let mut me = <Dash as Default>::default();
    let form = phs_form::show(req, &FORM, &mut me, |me, ui| dash_made(me, ui, db))?;
    Ok(Page { form })
}

/// A button pressed: its method, then back to the page.
pub fn post_form(req: &phs::Request, db: &crate::phs_site::Db) -> phs::Result<phs::Reply> {
    let mut me = <Dash as Default>::default();
    phs_form::post(req, &FORM, &mut me, |me, ui| dash_made(me, ui, db), |me, ui, c| dash_clicked(me, ui, db, c))
}
