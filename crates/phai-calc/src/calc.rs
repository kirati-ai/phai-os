//! Calc: what its controls do. Phai Studio made this file once; it is yours.
//! The form itself is in calc_ui.rs, which Phai Studio writes from calc.phf.

use crate::calc_ui::{clicked, CalcEvents, FORM};
use crate::engine::{Engine, Op};
use phai_app::{Key, Program};
use phai_surface::{Control, Form, Live};

/// The calculator: its arithmetic and what its form shows.
pub struct Calc {
    pub engine: Engine,
    live: Live,
}

impl Default for Calc {
    fn default() -> Calc {
        let mut c = Calc { engine: Engine::default(), live: Live::default() };
        c.show();
        c
    }
}

impl Calc {
    /// The two lines of the display from the arithmetic.
    fn show(&mut self) {
        self.live.set_text("display", self.engine.display());
        self.live.set_text("expr", self.engine.expression());
    }
}

impl CalcEvents for Calc {
    fn clear(&mut self, _sender: &Control) {
        self.engine.clear();
    }

    fn back(&mut self, _sender: &Control) {
        self.engine.back();
    }

    fn percent(&mut self, _sender: &Control) {
        self.engine.percent();
    }

    fn op(&mut self, sender: &Control) {
        self.engine.op(match sender.id {
            "plus" => Op::Plus,
            "minus" => Op::Minus,
            "times" => Op::Times,
            _ => Op::Divide,
        });
    }

    fn digit(&mut self, sender: &Control) {
        if let Some(d) = sender.text.chars().next() {
            self.engine.digit(d);
        }
    }

    fn negate(&mut self, _sender: &Control) {
        self.engine.negate();
    }

    fn point(&mut self, _sender: &Control) {
        self.engine.point();
    }

    fn equals(&mut self, _sender: &Control) {
        self.engine.equals();
    }
}

impl Program for Calc {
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
        self.show();
    }

    /// The keyboard as on a calculator: digits, + - * / (and x), Enter or =, Backspace, Escape,
    /// a point or a comma, %.
    fn key(&mut self, k: Key) {
        let e = &mut self.engine;
        match k {
            Key::Char(c) if c.is_ascii_digit() => e.digit(c),
            Key::Char('.') | Key::Char(',') => e.point(),
            Key::Char('+') => e.op(Op::Plus),
            Key::Char('-') => e.op(Op::Minus),
            Key::Char('*') | Key::Char('x') | Key::Char('X') => e.op(Op::Times),
            Key::Char('/') => e.op(Op::Divide),
            Key::Char('%') => e.percent(),
            Key::Char('=') | Key::Enter => e.equals(),
            Key::Backspace | Key::Delete => e.back(),
            Key::Escape => e.clear(),
            _ => return,
        }
        self.show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use phai_surface::Rect;

    /// Clicking the form's buttons works the arithmetic: 7 × 6 = shows 42.
    #[test]
    fn the_form_s_buttons_calculate() {
        let mut c = Calc::default();
        let area = Rect::new(0, 0, FORM.size[0], FORM.size[1]);
        for id in ["d7", "times", "d6", "equals"] {
            let r = FORM.rect(area, id).unwrap();
            let hit = FORM.hit(area, c.live(), r.x + 5, r.y + 5).unwrap();
            assert_eq!(hit.id, id);
            Program::clicked(&mut c, hit);
        }
        assert_eq!(c.live().text.get("display").map(String::as_str), Some("42"));
        c.key(Key::Char('+'));
        assert_eq!(c.live().text.get("expr").map(String::as_str), Some("42 +"));
    }
}
