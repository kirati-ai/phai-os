//! A form made in Phai Studio (`office/office.phf`, its `office_ui.rs` written by `phai-studio
//! --gen`) with the controls other Phai projects asked for (docs/requests.md): a document's pages
//! (phai-office R1), a list to choose from, a picture from the program, a password box, and Tab
//! from box to box (phai-os ว1). A tiny word processor stands in for Phai Office: it keeps its own
//! words, puts its caret where a click lands, and takes the keys the document gives back.

#[path = "office/office_ui.rs"]
mod office_ui;
#[path = "office/office.rs"]
mod office;

use office_ui::FORM;
use phai_surface::{draw, draw_over, Doc, Edit, EditKey, Live, Painter, Rect, Rgb, Row};

/// Writes down what it is asked to draw; letters are 10 px wide (a Thai mark none).
#[derive(Default)]
struct Paper {
    words: Vec<(String, i32, i32)>,
    images: Vec<(usize, usize, Rect)>,
    fills: Vec<(Rect, u32)>,
}

fn is_mark(c: char) -> bool {
    matches!(c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E)
}

impl Painter for Paper {
    fn fill(&mut self, r: Rect, color: u32) {
        self.fills.push((r, color));
    }
    fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {}
    fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
    fn text(&mut self, s: &str, size: f32, x: i32, baseline: i32, _: Rgb, bold: bool) -> f32 {
        self.words.push((s.to_string(), x, baseline));
        self.width(s, size, bold)
    }
    fn width(&mut self, s: &str, _: f32, _: bool) -> f32 {
        s.chars().filter(|c| !is_mark(*c)).count() as f32 * 10.0
    }
    fn icon(&mut self, _: &str, _: i32, _: i32, _: Rgb) {}
    fn image(&mut self, _: &[u8], w: usize, h: usize, dest: Rect) {
        self.images.push((w, h, dest));
    }
}

const AREA: Rect = Rect::new(0, 0, 900, 600);

/// The stand-in word processor: one line at the top of page 1, letters 12 px wide on the page.
#[derive(Default)]
struct Writer {
    text: String,
    caret: usize,
}

impl Writer {
    const LEFT: f32 = 96.0;
    const TOP: i32 = 96;
    /// A key the document gave back: a letter typed (Thai as the keyboard gave it), or Backspace.
    fn key(&mut self, k: EditKey) {
        match k {
            EditKey::Char(c) => {
                self.text.insert(self.caret, c);
                self.caret += c.len_utf8();
            }
            EditKey::Backspace if self.caret > 0 => {
                let n = self.text[..self.caret].chars().next_back().unwrap().len_utf8();
                self.caret -= n;
                self.text.remove(self.caret);
            }
            _ => {}
        }
    }
    /// The letter nearest a place on the page.
    fn place(&mut self, x: f32) {
        let stops: Vec<usize> = std::iter::once(0).chain(self.text.char_indices().filter(|(_, c)| !is_mark(*c)).map(|(i, c)| i + c.len_utf8())).collect();
        let col = ((x - Self::LEFT) / 12.0).round().max(0.0) as usize;
        self.caret = stops.get(col).copied().unwrap_or(self.text.len());
        // after a letter, its marks with it
        while self.text[self.caret..].chars().next().is_some_and(is_mark) {
            self.caret += self.text[self.caret..].chars().next().unwrap().len_utf8();
        }
    }
    /// The caret as the document shows it.
    fn caret_rect(&self) -> Rect {
        let col = self.text[..self.caret].chars().filter(|c| !is_mark(*c)).count() as i32;
        Rect::new(Self::LEFT as i32 + col * 12, Self::TOP, 2, 20)
    }
}

/// The document: A4 pages scrolled and zoomed, a click placing the program's caret, Thai typed
/// reaching the program letter by letter, and the caret drawn where the program says.
#[test]
fn a_document_takes_clicks_and_gives_its_keys_to_the_program() {
    let mut live = Live::default();
    live.docs.insert("page".into(), Doc::a4(3));
    let mut w = Writer::default();
    let r = FORM.rect(AREA, "page").unwrap();
    let page = live.docs["page"].page_rect(r, 0);

    // a click on page 1 takes the keyboard
    let (c, at) = FORM.click_doc(AREA, &mut live, page.x + 96, page.y + 100).expect("the document");
    assert_eq!((c.id, at.page, at.x), ("page", 0, 96.0));
    assert_eq!(live.focus.as_deref(), Some("page"));
    w.place(at.x);

    // สวัสดี typed on a Kedmanee keyboard: each letter is the program's, none the form's
    let mut p = Paper::default();
    for ch in "สวัสดี".chars() {
        assert!(!FORM.type_key(&mut p, AREA, &mut live, EditKey::Char(ch)), "{ch}: the program's key");
        w.key(EditKey::Char(ch));
    }
    assert_eq!(w.text, "สวัสดี");
    assert_eq!(w.caret, w.text.len());
    // a click after ว (the second letter): the caret after วั, its mark with it
    let (_, at) = FORM.click_doc(AREA, &mut live, page.x + 96 + 24, page.y + 100).unwrap();
    w.place(at.x);
    assert_eq!(&w.text[..w.caret], "สวั");
    w.key(EditKey::Backspace);
    assert_eq!(w.text, "สวสดี", "Backspace takes the mark typed last");

    // the program says where its caret is; the form draws it, blinking, over the page
    let d = live.docs.get_mut("page").unwrap();
    d.caret = Some((0, w.caret_rect()));
    let mut p = Paper::default();
    draw(&mut p, &FORM, AREA, &live, None);
    let shown = phai_surface::document::overlap(page, r).unwrap();
    assert!(p.fills.iter().any(|(f, c)| *f == shown && *c == 0xffff_ffff), "the white page, cut to the control");
    draw_over(&mut p, &FORM, AREA, &live, None);
    let caret = live.docs["page"].to_screen(r, 0, w.caret_rect());
    assert!(p.fills.iter().any(|(f, _)| f.x == caret.x && f.y == caret.y && f.w == 2), "the caret where the program put it");

    // the wheel scrolls the pages, the I-beam over them
    assert!(FORM.scroll(AREA, &mut live, page.x + 10, r.y + 10, 3));
    assert_eq!(live.docs["page"].scroll, 3 * 48);
    assert_eq!(FORM.cursor_at(AREA, &live, page.x + 10, r.y + 100), phai_surface::Cursor::Text);

    // the program's picture of a page is drawn cut to the control
    let d = live.docs.get_mut("page").unwrap();
    d.zoom = 0.5;
    d.scroll = 0;
    d.pictures.insert(0, phai_surface::Picture::new(397, 562, vec![255u8; 397 * 562 * 4]));
    let mut p = Paper::default();
    draw(&mut p, &FORM, AREA, &live, None);
    let (_, _, to) = p.images[0];
    let pr = live.docs["page"].page_rect(r, 0);
    assert_eq!((pr.w, pr.h), (397, 562), "half size");
    assert_eq!(to, phai_surface::document::overlap(pr, r).unwrap(), "cut where the control ends");
}

/// A list: rows from the program, a click and the arrows choosing, the program reading the choice.
#[test]
fn a_list_is_chosen_with_clicks_and_arrows() {
    let mut live = Live::default();
    let rows = (0..20).map(|i| Row::new(format!("f{i}"), format!("เอกสาร {i}.docx")).more("แก้ไขเมื่อวาน").icon("doc")).collect();
    live.lists.insert("files".into(), phai_surface::List::new(rows));
    let r = FORM.rect(AREA, "files").unwrap();
    let (c, i) = FORM.click_list(AREA, &mut live, r.x + 20, r.y + 56 + 10).expect("the second row");
    assert_eq!((c.id, i), ("files", 1));
    assert_eq!(live.chosen("files").map(|r| r.id.as_str()), Some("f1"));
    let mut p = Paper::default();
    for _ in 0..12 {
        assert!(FORM.type_key(&mut p, AREA, &mut live, EditKey::Down));
    }
    let l = &live.lists["files"];
    assert_eq!(l.chosen, Some(13));
    assert!(l.top > 0 && 13 < l.top + phai_surface::list::rows_fit(r, l), "scrolled so the row chosen shows");
    let mut p = Paper::default();
    draw(&mut p, &FORM, AREA, &live, None);
    assert!(p.words.iter().any(|w| w.0 == "เอกสาร 13.docx"));
    assert!(!p.words.iter().any(|w| w.0 == "เอกสาร 0.docx"), "scrolled past the first");
    // no rows: its words say so
    live.lists.clear();
    let mut p = Paper::default();
    draw(&mut p, &FORM, AREA, &live, None);
    assert!(p.words.iter().any(|w| w.0 == "ยังไม่มีเอกสาร"));
}

/// A picture from the program (an .exe's icon) on a panel, as large as fits, its shape kept.
#[test]
fn a_panel_shows_the_programs_picture() {
    let mut live = Live::default();
    live.set_image("icon", 32, 16, vec![200u8; 32 * 16 * 4]);
    let mut p = Paper::default();
    draw(&mut p, &FORM, AREA, &live, None);
    assert_eq!(p.images, vec![(32, 16, Rect::new(8, 6 + 9, 36, 18))]);
    live.clear_image("icon");
    let mut p = Paper::default();
    draw(&mut p, &FORM, AREA, &live, None);
    assert!(p.images.is_empty());
}

/// A password box: dots for letters, two passwords as long drawn alike, nothing to copy out.
#[test]
fn a_password_is_dots_and_is_never_copied() {
    let drawn = |pw: &str| {
        let mut live = Live::default();
        live.edits.insert("secret".into(), Edit::new(pw));
        live.focus = Some("secret".into());
        let mut p = Paper::default();
        draw(&mut p, &FORM, AREA, &live, None);
        p.words
    };
    assert_eq!(drawn("ไผ่123"), drawn("abcde"), "five letters each: ไ and ผ่ are two");
    assert!(drawn("ไผ่123").iter().any(|w| w.0 == "•••••"));
    assert!(!drawn("ไผ่123").iter().any(|w| w.0.contains("ไผ่")), "the words themselves never drawn");
    let mut live = Live::default();
    let mut e = Edit::new("ลับมาก");
    e.select_all();
    live.edits.insert("secret".into(), e.clone());
    live.focus = Some("secret".into());
    assert_eq!(FORM.copy_words(&live), None, "a password is never copied");
    live.edits.insert("user".into(), Edit { anchor: Some(0), ..Edit::new("รุ่ง") });
    live.focus = Some("user".into());
    assert_eq!(FORM.copy_words(&live).as_deref(), Some("รุ่ง"));
    // a click among the dots places the caret among the letters behind them
    let r = FORM.rect(AREA, "secret").unwrap();
    let mut p = Paper::default();
    assert!(FORM.click_text(&mut p, AREA, &mut live, r.x + 12 + 20, r.y + 10));
    assert_eq!(&live.edits["secret"].text[..live.edits["secret"].caret], "ลับ", "after two dots: two letters, ลั (with its mark) and บ");
    // typing goes into the words, not the dots
    assert!(FORM.type_key(&mut p, AREA, &mut live, EditKey::Char('x')));
    assert_eq!(live.edits["secret"].text, "ลับxมาก");
}

/// Tab goes from box to box in the form's order, round again; Shift+Tab back.
#[test]
fn tab_goes_from_box_to_box() {
    let mut live = Live::default();
    live.edits.insert("secret".into(), Edit::new("1234"));
    let order: Vec<String> = (0..5).map(|_| {
        assert!(FORM.tab(&mut live, false));
        live.focus.clone().unwrap()
    }).collect();
    assert_eq!(order, ["user", "secret", "files", "page", "user"]);
    assert!(FORM.tab(&mut live, true));
    assert_eq!(live.focus.as_deref(), Some("page"), "back: round to the last");
    assert!(FORM.tab(&mut live, true));
    assert!(FORM.tab(&mut live, true));
    assert_eq!(live.focus.as_deref(), Some("secret"));
    assert_eq!(live.edits["secret"].selection(), Some((0, 4)), "its words chosen, to type over them");
    live.hidden.insert("files".into());
    assert!(FORM.tab(&mut live, false));
    assert_eq!(live.focus.as_deref(), Some("page"), "a hidden list is passed by");
    // the program's events, as the form's code made them
    let mut o = office::Office::default();
    office_ui::clicked(&mut o, FORM.get("save").unwrap());
}
