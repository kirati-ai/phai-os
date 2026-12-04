//! The calculator's arithmetic, as a pocket calculator does it: a number being typed, the number
//! before it and the operation between them; `=` again repeats the last operation; `%` takes a
//! percent of the number before (100 + 7 % = 107).

/// An operation between two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Plus,
    Minus,
    Times,
    Divide,
}

impl Op {
    pub fn sign(self) -> &'static str {
        match self {
            Op::Plus => "+",
            Op::Minus => "−",
            Op::Times => "×",
            Op::Divide => "÷",
        }
    }
    fn apply(self, a: f64, b: f64) -> Result<f64, &'static str> {
        match self {
            Op::Plus => Ok(a + b),
            Op::Minus => Ok(a - b),
            Op::Times => Ok(a * b),
            Op::Divide if b == 0.0 => Err("หารด้วยศูนย์ไม่ได้"),
            Op::Divide => Ok(a / b),
        }
    }
}

/// The calculator's state.
#[derive(Debug, Clone, Default)]
pub struct Engine {
    /// The number as typed (digits, a point, a sign); empty: showing `value`.
    typed: String,
    /// The number shown when nothing is being typed (a result).
    value: f64,
    /// The number before the operation, and the operation.
    pending: Option<(f64, Op)>,
    /// The last `= b` done, for `=` again.
    repeat: Option<(Op, f64)>,
    /// A message instead of a number (dividing by zero).
    error: Option<&'static str>,
}

/// A number as people read it: up to 12 significant digits, no trailing zeros, commas between
/// thousands.
pub fn show(v: f64) -> String {
    if !v.is_finite() {
        return "ใหญ่เกินไป".into();
    }
    let v = if v == 0.0 { 0.0 } else { v };
    let digits = 12 - (v.abs().max(1.0).log10().floor() as i32 + 1);
    let s = if v.abs() >= 1e15 { format!("{v:e}") } else { format!("{:.*}", digits.clamp(0, 11) as usize, v) };
    let s = if s.contains('.') && !s.contains('e') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s };
    group(&s)
}

/// Commas between thousands of the whole part.
fn group(s: &str) -> String {
    let (sign, rest) = s.strip_prefix('-').map(|r| ("-", r)).unwrap_or(("", s));
    let (whole, frac) = rest.split_once('.').map(|(a, b)| (a, Some(b))).unwrap_or((rest, None));
    if whole.contains('e') || !whole.chars().all(|c| c.is_ascii_digit()) {
        return s.to_string();
    }
    let mut out = String::new();
    for (i, ch) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    format!("{sign}{out}{}", frac.map(|f| format!(".{f}")).unwrap_or_default())
}

impl Engine {
    /// The number now (typed or a result).
    fn now(&self) -> f64 {
        if self.typed.is_empty() {
            self.value
        } else {
            self.typed.parse().unwrap_or(0.0)
        }
    }

    /// What the big line shows.
    pub fn display(&self) -> String {
        if let Some(e) = self.error {
            return e.into();
        }
        if self.typed.is_empty() {
            return show(self.value);
        }
        // as typed, grouped, keeping a trailing point or zeros after it
        group(&self.typed)
    }

    /// What the small line above shows: the number before and the operation.
    pub fn expression(&self) -> String {
        match self.pending {
            Some((a, op)) => format!("{} {}", show(a), op.sign()),
            None => String::new(),
        }
    }

    pub fn digit(&mut self, d: char) {
        self.error = None;
        if self.typed.len() >= 15 {
            return;
        }
        if self.typed == "0" || self.typed == "-0" {
            self.typed.pop();
        }
        self.typed.push(d);
    }

    pub fn point(&mut self) {
        self.error = None;
        if self.typed.is_empty() {
            self.typed.push('0');
        }
        if !self.typed.contains('.') {
            self.typed.push('.');
        }
    }

    pub fn back(&mut self) {
        self.typed.pop();
        if self.typed == "-" {
            self.typed.clear();
        }
    }

    pub fn clear(&mut self) {
        *self = Engine::default();
    }

    pub fn negate(&mut self) {
        if self.typed.is_empty() {
            self.value = -self.value;
        } else if let Some(t) = self.typed.strip_prefix('-') {
            self.typed = t.to_string();
        } else {
            self.typed.insert(0, '-');
        }
    }

    /// `%`: with an operation waiting, a percent of the number before; alone, a hundredth.
    pub fn percent(&mut self) {
        let b = self.now();
        let v = match self.pending {
            Some((a, Op::Plus | Op::Minus)) => a * b / 100.0,
            _ => b / 100.0,
        };
        self.typed.clear();
        self.value = v;
    }

    pub fn op(&mut self, op: Op) {
        if self.error.is_some() {
            return;
        }
        // a chain: 2 + 3 × works out 2 + 3 first, as a pocket calculator does
        if let (Some((a, prev)), false) = (self.pending, self.typed.is_empty()) {
            match prev.apply(a, self.now()) {
                Ok(v) => self.value = v,
                Err(e) => return self.fail(e),
            }
        } else if !self.typed.is_empty() {
            self.value = self.now();
        }
        self.typed.clear();
        self.pending = Some((self.value, op));
        self.repeat = None;
    }

    pub fn equals(&mut self) {
        if self.error.is_some() {
            return;
        }
        let (a, op, b) = match (self.pending, self.repeat) {
            (Some((a, op)), _) => (a, op, self.now()),
            (None, Some((op, b))) => (self.now(), op, b),
            (None, None) => {
                self.value = self.now();
                self.typed.clear();
                return;
            }
        };
        match op.apply(a, b) {
            Ok(v) => {
                self.value = v;
                self.typed.clear();
                self.pending = None;
                self.repeat = Some((op, b));
            }
            Err(e) => self.fail(e),
        }
    }

    fn fail(&mut self, e: &'static str) {
        *self = Engine { error: Some(e), ..Engine::default() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(keys: &str) -> Engine {
        let mut e = Engine::default();
        for k in keys.split_whitespace() {
            match k {
                "+" => e.op(Op::Plus),
                "-" => e.op(Op::Minus),
                "*" => e.op(Op::Times),
                "/" => e.op(Op::Divide),
                "=" => e.equals(),
                "%" => e.percent(),
                "." => e.point(),
                "neg" => e.negate(),
                "back" => e.back(),
                "C" => e.clear(),
                n => n.chars().for_each(|c| if c == '.' { e.point() } else { e.digit(c) }),
            }
        }
        e
    }

    #[test]
    fn it_adds_and_chains_as_a_pocket_calculator() {
        assert_eq!(run("12 + 30 =").display(), "42");
        assert_eq!(run("2 + 3 * 4 =").display(), "20", "left to right, as a pocket calculator");
        assert_eq!(run("10 - 4 = =").display(), "2", "= again repeats - 4");
        assert_eq!(run("7 / 2 =").display(), "3.5");
        assert_eq!(run("1 / 3 =").display(), "0.33333333333", "eleven places after the point");
        assert_eq!(run("0.1 + 0.2 =").display(), "0.3", "no 0.30000000000000004");
    }

    #[test]
    fn it_shows_numbers_as_people_read_them() {
        assert_eq!(run("1234567 * 1000 =").display(), "1,234,567,000");
        assert_eq!(run("1234.50").display(), "1,234.50", "as typed, its zeros kept");
        assert_eq!(run("5 neg").display(), "-5");
        assert_eq!(run("123 back").display(), "12");
        assert_eq!(run("12 +").expression(), "12 +");
    }

    #[test]
    fn percent_and_errors() {
        assert_eq!(run("200 + 10 % =").display(), "220", "200 plus 10 percent of it");
        assert_eq!(run("50 %").display(), "0.5");
        assert_eq!(run("5 / 0 =").display(), "หารด้วยศูนย์ไม่ได้");
        assert_eq!(run("5 / 0 = C 3").display(), "3", "C starts again");
    }
}
