//! Calc: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in calc_ui.rs, which Phai Studio writes from calc.phf.
//! What each key does to the sum is in sum.rs; the arithmetic in expr.rs.

use crate::calc_ui::{clicked, CalcEvents, FORM};
use crate::expr::{self, Angle};
use crate::sum::Sum;
use phai_ui::drawn::{Key, Program};
use phai_surface::{Control, Form, List, Live, Row};

/// The calculator: the sum and what its form shows.
pub struct Calc {
    pub sum: Sum,
    live: Live,
}

impl Default for Calc {
    fn default() -> Calc {
        let mut live = Live::default();
        // its look: the form's sheet (the project's theme and its controls' own) over Phai OS's own (Phai Studio)
        live.css = crate::calc_ui::sheet();
        live.set_items("angle", vec!["องศา".into(), "เรเดียน".into()]);
        live.choose("angle", Some(0));
        let mut c = Calc { sum: Sum::new(), live };
        c.show();
        c
    }
}

impl Calc {
    /// The two lines and the list ที่คิดไว้ from the sum.
    fn show(&mut self) {
        self.live.set_text("display", self.sum.display());
        self.live.set_text("expr", self.sum.expression());
        // the rows again only when the list changed (at most sum::KEPT of them)
        let newest = self.sum.history.first().map(|d| d.id.to_string());
        let list = self.live.lists.entry("history".into()).or_default();
        if list.rows.first().map(|r| &r.id) != newest.as_ref() || list.rows.len() != self.sum.history.len() {
            let rows = self.sum.history.iter().map(|d| Row::new(d.id.to_string(), expr::show(d.value)).more(d.sum.clone())).collect();
            *list = List { rows, compact: true, ..List::default() };
        }
    }
}

impl CalcEvents for Calc {
    fn angle(&mut self, _sender: &Control) {
        self.sum.angle = if self.live.chosen_index("angle") == Some(1) { Angle::Radians } else { Angle::Degrees };
    }

    fn memory(&mut self, sender: &Control) {
        self.sum.memory(sender.text);
    }

    fn func(&mut self, sender: &Control) {
        self.sum.function(sender.text);
    }

    fn clear(&mut self, _sender: &Control) {
        self.sum.clear();
    }

    fn back(&mut self, _sender: &Control) {
        self.sum.back();
    }

    fn after(&mut self, sender: &Control) {
        self.sum.after(match sender.id {
            "square" => '²',
            "fact" => '!',
            _ => '%',
        });
    }

    fn op(&mut self, sender: &Control) {
        self.sum.op(match sender.id {
            "power" => '^',
            _ => sender.text.chars().next().unwrap_or('+'),
        });
    }

    fn digit(&mut self, sender: &Control) {
        if let Some(d) = sender.text.chars().next() {
            self.sum.digit(d);
        }
    }

    fn recip(&mut self, _sender: &Control) {
        self.sum.reciprocal();
    }

    fn bracket(&mut self, sender: &Control) {
        if let Some(c) = sender.text.chars().next() {
            self.sum.bracket(c);
        }
    }

    fn constant(&mut self, sender: &Control) {
        self.sum.constant(sender.text);
    }

    fn negate(&mut self, _sender: &Control) {
        self.sum.negate();
    }

    fn equals(&mut self, _sender: &Control) {
        self.sum.equals();
    }
}

impl Program for Calc {
    fn form(&self) -> &Form<'static> {
        &FORM
    }

    fn own_size(&self) -> bool {
        crate::calc_ui::OWN_SIZE
    }

    fn live(&self) -> &Live {
        &self.live
    }

    fn live_mut(&mut self) -> &mut Live {
        &mut self.live
    }

    fn clicked(&mut self, c: &Control<'static>) {
        clicked(self, c);
        self.show();
    }

    /// An answer chosen in ที่คิดไว้ is typed into the sum; the row is let go, so the same one can
    /// be chosen again.
    fn chose(&mut self, id: &str, index: usize) {
        if id != "history" {
            return;
        }
        if let Some(v) = self.sum.history.get(index).map(|d| d.value) {
            self.sum.value(v);
        }
        if let Some(l) = self.live.lists.get_mut("history") {
            l.chosen = None;
        }
        self.show();
    }

    /// The keyboard: digits, + - * / ^ ( ) . , % !, Enter or =, Backspace, Escape; letters for the
    /// names: s sin, c cos, t tan, l ln, g log, r √, p π, e e, a Ans; x is ×.
    fn key(&mut self, k: Key) {
        let s = &mut self.sum;
        match k {
            Key::Char(c) if c.is_ascii_digit() || c == '.' || c == ',' => s.digit(c),
            Key::Char(c) if "+-*/^xX×÷−".contains(c) => s.op(c),
            Key::Char(c) if "%!²".contains(c) => s.after(c),
            Key::Char(c) if c == '(' || c == ')' => s.bracket(c),
            Key::Char('s') => s.function("sin"),
            Key::Char('c') => s.function("cos"),
            Key::Char('t') => s.function("tan"),
            Key::Char('l') => s.function("ln"),
            Key::Char('g') => s.function("log"),
            Key::Char('r') => s.function("√"),
            Key::Char('p') => s.constant("π"),
            Key::Char('e') => s.constant("e"),
            Key::Char('a') => s.constant("Ans"),
            Key::Char('=') | Key::Enter => s.equals(),
            Key::Backspace | Key::Delete => s.back(),
            Key::Escape => s.clear(),
            _ => return,
        }
        self.show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_surface::Rect;

    /// Clicks on the form's keys, by id.
    fn click(c: &mut Calc, ids: &[&str]) {
        let area = Rect::new(0, 0, FORM.size[0], FORM.size[1]);
        for id in ids {
            let r = FORM.rect(area, id).unwrap();
            let hit = FORM.hit(area, c.live(), r.x + 5, r.y + 5).unwrap();
            assert_eq!(hit.id, *id);
            Program::clicked(c, hit);
        }
    }

    fn text<'a>(c: &'a Calc, id: &str) -> &'a str {
        c.live().text.get(id).map(String::as_str).unwrap_or("")
    }

    /// The draft's sum, by the form's keys: sin(30) × 2 + √16 = 5, and a row in ที่คิดไว้.
    #[test]
    fn the_form_s_keys_calculate() {
        let mut c = Calc::default();
        click(&mut c, &["sin", "d3", "d0", "close", "times", "d2", "plus", "sqrt", "d1", "d6", "equals"]);
        assert_eq!(text(&c, "display"), "5");
        assert_eq!(text(&c, "expr"), "sin(30) × 2 + √16 =");
        let rows = &c.live().lists["history"].rows;
        assert_eq!((rows[0].words.as_str(), rows[0].more.as_str()), ("5", "sin(30) × 2 + √16"));
        // an operator goes on from the answer
        c.key(Key::Char('*'));
        assert_eq!(text(&c, "display"), "Ans ×");
        assert_eq!(text(&c, "expr"), "Ans = 5");
        // the other keys of the form, each once
        click(&mut c, &["clear", "pi", "e", "ans", "open", "d4", "close", "square", "fact", "percent", "back", "back"]);
        assert_eq!(c.sum.display(), "π × e × Ans × (4)²");
        click(&mut c, &["clear", "d2", "power", "d1", "d0", "recip", "negate", "point", "d5", "minus", "cos", "tan", "ln", "log", "d1"]);
        assert_eq!(text(&c, "display"), "….5 − cos(tan(ln(log(1");
        click(&mut c, &["clear", "d8", "divide", "d4", "mplus", "mr", "mminus", "mc"]);
        assert_eq!(text(&c, "display"), "8 ÷ 4 × 2");
        assert_eq!(c.sum.memory, None);
    }

    /// องศา / เรเดียน: the segmented choice says how sin, cos and tan read their angle.
    #[test]
    fn degrees_or_radians() {
        let mut c = Calc::default();
        assert_eq!(c.live().chosen_index("angle"), Some(0));
        c.live_mut().choose("angle", Some(1));
        let combo = FORM.get("angle").unwrap();
        Program::clicked(&mut c, combo);
        assert_eq!(c.sum.angle, Angle::Radians);
        for k in "s".chars().chain("p÷2=".chars()) {
            c.key(Key::Char(k));
        }
        assert_eq!(text(&c, "display"), "1");
    }

    /// A row of ที่คิดไว้ chosen types its answer, and can be chosen again.
    #[test]
    fn an_answer_chosen_is_typed() {
        let mut c = Calc::default();
        for k in "1250*7%=".chars() {
            c.key(Key::Char(k));
        }
        assert_eq!(text(&c, "display"), "87.5");
        c.key(Key::Escape);
        c.live_mut().lists.get_mut("history").unwrap().chosen = Some(0);
        c.chose("history", 0);
        c.key(Key::Char('+'));
        c.chose("history", 0);
        assert_eq!(text(&c, "display"), "87.5 + 87.5");
        assert_eq!(c.live().lists["history"].chosen, None);
        c.key(Key::Enter);
        assert_eq!(text(&c, "display"), "175");
        assert_eq!(c.live().lists["history"].rows.len(), 2);
    }
}
