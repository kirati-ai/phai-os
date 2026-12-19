//! Help: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in help_ui.rs, which Phai Studio writes from help.phf.
//!
//! A page list on the left (the form's nav rows); the page's words drawn in its area, wrapped
//! between Thai words; the arrow keys scroll a long page.

use crate::help_ui::{clicked, HelpEvents, FORM};
use crate::pages::PAGES;
use phai_ui::drawn::{Key, Program};
use phai_surface::{Control, Form, Live, Painter, Rect};

pub struct Help {
    live: Live,
    pub page: usize,
    /// Lines scrolled past.
    pub scroll: usize,
}

impl Help {
    pub fn new(page: usize) -> Help {
        let mut h = Help { live: Live { css: crate::help_ui::sheet(), ..Live::default() }, page: 0, scroll: 0 };
        h.show(page.min(PAGES.len() - 1));
        h
    }

    pub fn show(&mut self, page: usize) {
        self.page = page;
        self.scroll = 0;
        let id = PAGES[page].0;
        self.live.check_nav(&FORM, id);
        let title = FORM.get(id).map(|c| c.text).unwrap_or("");
        self.live.set_text("title", title);
    }
}

impl HelpEvents for Help {
    fn page(&mut self, sender: &Control) {
        if let Some(i) = PAGES.iter().position(|(id, _)| *id == sender.id) {
            self.show(i);
        }
    }
}

const SIZE: f32 = 15.0;
const LINE: i32 = 27;

impl Program for Help {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
    }

    fn key(&mut self, k: Key) {
        match k {
            Key::Down => self.scroll += 1,
            Key::Up => self.scroll = self.scroll.saturating_sub(1),
            Key::Home => self.scroll = 0,
            Key::Right | Key::Tab => self.show((self.page + 1) % PAGES.len()),
            Key::Left => self.show((self.page + PAGES.len() - 1) % PAGES.len()),
            _ => {}
        }
    }

    /// The page's paragraphs, each wrapped between words; a list's points hang after their dot.
    fn paint(&mut self, p: &mut dyn Painter, area: Rect) {
        let Some(r) = FORM.rect(area, "page") else { return };
        let text = PAGES[self.page].1;
        let mut lines: Vec<(i32, String)> = Vec::new();
        for para in text.split("\n\n") {
            for item in para.split('\n') {
                let (indent, body) = match item.strip_prefix("• ") {
                    Some(b) => (20, b),
                    None => (0, item),
                };
                let wrapped = phai_surface::edit::wrap(p, body, SIZE, (r.w - indent - 8) as f32);
                for (n, (s, e)) in wrapped.iter().enumerate() {
                    let mark = if indent > 0 && n == 0 { "•" } else { "" };
                    lines.push((indent, format!("{mark}\u{0}{}", &body[*s..*e])));
                }
            }
            lines.push((0, String::new()));
        }
        // the person's look: light or dark
        let t = phai_surface::look::theme(self.live.theme);
        let rows = (r.h / LINE).max(1) as usize;
        self.scroll = self.scroll.min(lines.len().saturating_sub(rows));
        for (i, (indent, l)) in lines.iter().skip(self.scroll).take(rows).enumerate() {
            let y = r.y + i as i32 * LINE + 18;
            let (mark, words) = l.split_once('\u{0}').unwrap_or(("", l));
            if !mark.is_empty() {
                p.text(mark, SIZE, r.x + 4, y, t.accent, true);
            }
            p.text(words, SIZE, r.x + indent, y, t.text, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_its_row_and_words() {
        for (id, words) in PAGES {
            let c = FORM.get(id).unwrap_or_else(|| panic!("a row for {id}"));
            assert_eq!(c.on_click, "page");
            assert!(words.chars().any(|ch| ('\u{0E01}'..='\u{0E5B}').contains(&ch)), "{id} is in Thai");
        }
        let mut h = Help::new(0);
        assert_eq!(h.live().text["title"], "เริ่มต้นใช้เดสก์ท็อปไผ่");
        Program::clicked(&mut h, FORM.get("windows").unwrap());
        assert_eq!((h.page, h.live().text["title"].as_str()), (1, "ย้ายมาจาก Windows"));
        assert!(h.live().checked.contains("windows"));
        h.key(Key::Left);
        assert_eq!(h.page, 0);
    }
}
