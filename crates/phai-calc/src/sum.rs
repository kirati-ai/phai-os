//! What the keys do to the sum being typed (the advanced calculator, HANDOFF 2026-12-06): the sum
//! is kept as shown (`sin(30)×2+√16`, signs as `×` `÷` `−`) and worked out by [`expr::eval`] on `=`.
//!
//! - After `=` the sum's answer is shown and kept as `Ans`. A digit, a function, a bracket or a
//!   constant then starts a new sum; an operator, `²` `!` `%`, `1/x` and `±` go on from the answer,
//!   as `Ans` (so `Ans × 2` keeps every digit, and `−5` squared is 25).
//! - `=` again works the same sum out again with the new `Ans` (`Ans × 2 = = =` doubles).
//! - ⌫ after `=` brings the sum back to be corrected (a sum left unfinished says พิมพ์ไม่ครบ).
//! - What cannot follow is not typed: two operators (the second takes the first's place, except a
//!   minus after × ÷ ^, which is a sign), a second point in a number, `)` with nothing open, `²` after
//!   an operator.
//! - A sum is at most [`LONGEST`] letters, the list of answers at most [`KEPT`] rows: nothing grows
//!   without end however long the calculator is used.

use crate::expr::{self, Angle, MINUS};

/// The longest sum, in letters.
pub const LONGEST: usize = 160;
/// The most answers kept in the list ที่คิดไว้ (the oldest go first).
pub const KEPT: usize = 100;

/// The functions a key types, each with its bracket.
const FUNCTIONS: [&str; 5] = ["sin(", "cos(", "tan(", "log(", "ln("];

/// One sum worked out, for the list ที่คิดไว้.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    /// A number for the row's id, never used twice.
    pub id: u64,
    /// The sum as shown (`sin(30) × 2 + √16`).
    pub sum: String,
    pub value: f64,
}

/// The calculator's state.
#[derive(Debug, Clone, Default)]
pub struct Sum {
    /// The sum as typed, no spaces.
    s: String,
    /// The last answer (`Ans`), when there is one.
    pub ans: Option<f64>,
    /// The sum was just worked out: the answer (or the error) is shown.
    fresh: bool,
    /// Why the sum just worked out has no answer.
    error: Option<&'static str>,
    /// What MC, MR, M+ and M− keep; none: nothing kept.
    pub memory: Option<f64>,
    pub angle: Angle,
    /// The sums worked out, the newest first.
    pub history: Vec<Done>,
    next_id: u64,
}

/// The last letter of a value: a digit, a point, a bracket closed, π, e, Ans, ² ! %.
fn ends_value(s: &str) -> bool {
    s.chars().next_back().is_some_and(|c| c.is_ascii_digit() || ".)πe²!%".contains(c) || s.ends_with("Ans"))
}

/// Ends with digits or a point (a number being typed).
fn ends_number(s: &str) -> bool {
    s.chars().next_back().is_some_and(|c| c.is_ascii_digit() || c == '.')
}

fn is_op(c: char) -> bool {
    "+×÷^".contains(c) || c == MINUS
}

/// How many brackets are open.
fn open_brackets(s: &str) -> i32 {
    s.chars().fold(0, |n, c| match c {
        '(' => n + 1,
        ')' => n - 1,
        _ => n,
    })
}

/// Where the last value of the sum begins (`2 + sin(30)²` → at `sin`), with the roots before it;
/// none when the sum ends with no value (an operator, a bracket opened).
fn last_value(s: &str) -> Option<usize> {
    let c: Vec<(usize, char)> = s.char_indices().collect();
    let mut j = c.len();
    while j > 0 && "²!%".contains(c[j - 1].1) {
        j -= 1;
    }
    if j == 0 {
        return None;
    }
    let mut k = match c[j - 1].1 {
        d if d.is_ascii_digit() || d == '.' => {
            let mut k = j;
            while k > 0 && (c[k - 1].1.is_ascii_digit() || c[k - 1].1 == '.') {
                k -= 1;
            }
            k
        }
        ')' => {
            let (mut depth, mut k) = (0, j);
            loop {
                if k == 0 {
                    return None;
                }
                k -= 1;
                match c[k].1 {
                    ')' => depth += 1,
                    '(' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
            }
            // a function's name before its bracket belongs to the value
            let head: String = c[k.saturating_sub(3)..=k].iter().map(|x| x.1).collect();
            if let Some(f) = FUNCTIONS.iter().find(|f| head.ends_with(*f)) {
                k + 1 - f.chars().count()
            } else {
                k
            }
        }
        'π' | 'e' => j - 1,
        's' if j >= 3 && c[j - 3].1 == 'A' && c[j - 2].1 == 'n' => j - 3,
        _ => return None,
    };
    while k > 0 && c[k - 1].1 == '√' {
        k -= 1;
    }
    Some(c[k].0)
}

impl Sum {
    pub fn new() -> Sum {
        Sum::default()
    }

    /// The sum as typed (for tests).
    #[cfg(test)]
    fn typed(&self) -> &str {
        &self.s
    }

    /// Before a key that starts something new: after `=`, a new sum.
    fn start(&mut self) {
        if self.fresh {
            self.s.clear();
            self.fresh = false;
            self.error = None;
        }
    }

    /// Before a key that goes on from what is there: after `=`, from `Ans` (after an error, from
    /// nothing).
    fn go_on(&mut self) {
        if self.fresh {
            self.s.clear();
            if self.error.is_none() && self.ans.is_some() {
                self.s.push_str("Ans");
            }
            self.fresh = false;
            self.error = None;
        }
    }

    /// Before something that starts a value: a × after a value that is not a number being typed
    /// (`π × e`, `Ans × (4)`, `(2) × sin(`); after a number it is written on (`2π`, `2(3)`). False:
    /// no room.
    fn factor(&mut self) -> bool {
        if ends_value(&self.s) && !ends_number(&self.s) {
            return self.push("×");
        }
        true
    }

    /// Adds `t` if the sum has room.
    fn push(&mut self, t: &str) -> bool {
        if self.s.chars().count() + t.chars().count() > LONGEST {
            return false;
        }
        self.s.push_str(t);
        true
    }

    /// A digit or the point.
    pub fn digit(&mut self, d: char) {
        self.start();
        if d == '.' || d == ',' {
            let number = last_value(&self.s).filter(|_| ends_number(&self.s)).map(|i| &self.s[i..]).unwrap_or("");
            if number.contains('.') {
                return;
            }
            if ends_value(&self.s) && !ends_number(&self.s) {
                self.push("×");
            }
            self.push(if ends_number(&self.s) { "." } else { "0." });
            return;
        }
        if !d.is_ascii_digit() {
            return;
        }
        if ends_number(&self.s) {
            // one 0 alone becomes the digit typed (07 is 7)
            let i = last_value(&self.s).unwrap_or(0);
            if &self.s[i..] == "0" {
                self.s.truncate(i);
            }
        } else if ends_value(&self.s) {
            // after ) π e Ans ² ! %: a number is a new factor
            if !self.push("×") {
                return;
            }
        }
        let mut b = [0; 4];
        self.push(d.encode_utf8(&mut b));
    }

    /// + − × ÷ ^ (and - * / from the keyboard).
    pub fn op(&mut self, c: char) {
        let c = match c {
            '-' => MINUS,
            '*' | 'x' | 'X' => '×',
            '/' => '÷',
            c => c,
        };
        if !is_op(c) {
            return;
        }
        self.go_on();
        let last = self.s.chars().next_back();
        // a minus after × ÷ ^ or an opening bracket, or at the start, is a sign
        if c == MINUS && last.is_none_or(|l| "×÷^(".contains(l)) {
            self.push("−");
            return;
        }
        if last == Some('(') {
            return;
        }
        // a second operator takes the place of the first (and of a sign after it)
        while self.s.chars().next_back().is_some_and(is_op) {
            self.s.pop();
        }
        if self.s.is_empty() {
            // nothing before it: from 0, as a pocket calculator
            self.s.push('0');
        }
        let mut b = [0; 4];
        self.push(c.encode_utf8(&mut b));
    }

    /// ² ! % after a value.
    pub fn after(&mut self, c: char) {
        self.go_on();
        if ends_value(&self.s) && "²!%".contains(c) {
            let mut b = [0; 4];
            self.push(c.encode_utf8(&mut b));
        }
    }

    /// sin cos tan ln log (their bracket typed with them) and √.
    pub fn function(&mut self, name: &str) {
        self.start();
        let t = match name {
            "sin" | "cos" | "tan" | "ln" | "log" => format!("{name}("),
            "√" | "sqrt" => "√".into(),
            _ => return,
        };
        if self.factor() {
            self.push(&t);
        }
    }

    /// π, e or Ans.
    pub fn constant(&mut self, name: &str) {
        self.start();
        let t = match name {
            "π" | "pi" => "π",
            "e" => "e",
            "Ans" | "ans" => "Ans",
            _ => return,
        };
        if self.factor() {
            self.push(t);
        }
    }

    /// ( or ).
    pub fn bracket(&mut self, c: char) {
        match c {
            '(' => {
                self.start();
                if self.factor() {
                    self.push("(");
                }
            }
            ')' => {
                if self.fresh {
                    return;
                }
                if open_brackets(&self.s) > 0 && ends_value(&self.s) {
                    self.push(")");
                }
            }
            _ => {}
        }
    }

    /// A number put into the sum (MR, an answer chosen from the list): as its own factor.
    pub fn value(&mut self, v: f64) {
        self.start();
        let p = expr::plain(v);
        let t = if p.starts_with(MINUS) || p.contains('×') { format!("({p})") } else { p };
        if ends_value(&self.s) && !self.push("×") {
            return;
        }
        self.push(&t);
    }

    /// ±: a minus before the last value, or taken away; a − between two values becomes + (and + −).
    pub fn negate(&mut self) {
        self.go_on();
        let Some(i) = last_value(&self.s) else {
            // nothing to change yet: a sign for what comes
            if self.s.chars().next_back().is_none_or(|l| "×÷^(".contains(l)) {
                self.push("−");
            }
            return;
        };
        let before = self.s[..i].chars().next_back();
        match before {
            Some(MINUS) => {
                let j = i - MINUS.len_utf8();
                if ends_value(&self.s[..j]) {
                    self.s.replace_range(j..i, "+");
                } else {
                    self.s.replace_range(j..i, "");
                }
            }
            Some('+') => {
                let j = i - 1;
                self.s.replace_range(j..i, "−");
            }
            _ => {
                if self.s.chars().count() < LONGEST {
                    self.s.insert(i, MINUS);
                }
            }
        }
    }

    /// 1/x: one over the last value; in brackets unless that reads the same without them.
    pub fn reciprocal(&mut self) {
        self.go_on();
        let Some(i) = last_value(&self.s) else { return };
        if self.s.chars().count() + 4 > LONGEST {
            return;
        }
        let head = &self.s[..i];
        let bare = head.is_empty() || head.ends_with(['(', '+', '×']) || (head.ends_with(MINUS) && ends_value(&head[..head.len() - MINUS.len_utf8()]));
        if bare {
            self.s.insert_str(i, "1÷");
        } else {
            self.s.insert_str(i, "(1÷");
            self.s.push(')');
        }
    }

    /// ⌫: the last letter, or a whole name (`sin(`, `Ans`); after `=`, the sum back to correct.
    pub fn back(&mut self) {
        if self.fresh {
            self.fresh = false;
            self.error = None;
            return;
        }
        for t in FUNCTIONS.iter().copied().chain(["Ans"]) {
            if self.s.ends_with(t) {
                self.s.truncate(self.s.len() - t.len());
                return;
            }
        }
        self.s.pop();
    }

    /// C: a new sum (the answer, the memory and the list are kept).
    pub fn clear(&mut self) {
        self.s.clear();
        self.fresh = false;
        self.error = None;
    }

    /// `=`: the sum worked out; its answer becomes Ans and goes into the list.
    pub fn equals(&mut self) {
        if self.s.is_empty() {
            return;
        }
        // the brackets left open are closed, as they are counted
        let shown = self.s.clone() + &")".repeat(open_brackets(&self.s).max(0) as usize);
        match expr::eval(&shown, self.ans.unwrap_or(0.0), self.angle) {
            Ok(v) => {
                let v = if v == 0.0 { 0.0 } else { v };
                self.s = shown;
                self.ans = Some(v);
                self.error = None;
                let sum = spaced(&self.s);
                // = again on a sum without Ans gives the same row: kept once
                if self.history.first().is_none_or(|d| d.sum != sum || d.value != v) {
                    self.next_id += 1;
                    self.history.insert(0, Done { id: self.next_id, sum, value: v });
                    self.history.truncate(KEPT);
                }
            }
            Err(e) => self.error = Some(e),
        }
        self.fresh = true;
    }

    /// The number the keys stand on now: the answer shown, or the sum worked out (none: an error).
    fn now(&self) -> Option<f64> {
        if self.fresh {
            return if self.error.is_some() { None } else { self.ans };
        }
        if self.s.is_empty() {
            return Some(0.0);
        }
        let s = self.s.clone() + &")".repeat(open_brackets(&self.s).max(0) as usize);
        expr::eval(&s, self.ans.unwrap_or(0.0), self.angle).ok()
    }

    /// MC, MR, M+, M−.
    pub fn memory(&mut self, key: &str) {
        match key {
            "MC" => self.memory = None,
            "MR" => {
                if let Some(m) = self.memory {
                    self.value(m);
                }
            }
            "M+" | "M−" => {
                if let Some(v) = self.now() {
                    let m = self.memory.unwrap_or(0.0) + if key == "M+" { v } else { -v };
                    self.memory = Some(if m == 0.0 { 0.0 } else { m });
                }
            }
            _ => {}
        }
    }

    /// The large line: the sum being typed, or the answer (or why there is none).
    pub fn display(&self) -> String {
        if self.fresh {
            return match (self.error, self.ans) {
                (Some(e), _) => e.to_string(),
                (None, Some(v)) => expr::show(v),
                (None, None) => "0".into(),
            };
        }
        if self.s.is_empty() {
            return "0".into();
        }
        tail(spaced(&self.s).trim_end(), 22)
    }

    /// The small line above: the sum just worked out with ` =`, or what Ans and the memory are.
    pub fn expression(&self) -> String {
        if self.fresh {
            return tail(&(spaced(&self.s) + " ="), 52);
        }
        let mut parts = Vec::new();
        if let Some(a) = self.ans {
            parts.push(format!("Ans = {}", expr::show(a)));
        }
        if let Some(m) = self.memory {
            parts.push(format!("M = {}", expr::show(m)));
        }
        tail(&parts.join("   "), 52)
    }
}

/// The sum as people read it: spaces around + − × ÷ between two values (not a sign), commas in
/// the numbers (`1,250 × 7%`).
pub fn spaced(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + s.len() / 2);
    let mut number = String::new();
    let flush = |out: &mut String, number: &mut String| {
        if !number.is_empty() {
            out.push_str(&expr::group(number));
            number.clear();
        }
    };
    let mut before = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() || c == '.' {
            number.push(c);
            before.push(c);
            continue;
        }
        flush(&mut out, &mut number);
        if "+×÷".contains(c) || (c == MINUS && ends_value(&before)) {
            out.push(' ');
            out.push(c);
            out.push(' ');
        } else {
            out.push(c);
        }
        before.push(c);
    }
    flush(&mut out, &mut number);
    out
}

/// The last `n` letters, with … before when it was longer (a long sum shows its end).
fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    if count <= n {
        return s.to_string();
    }
    let rest: String = s.chars().skip(count - (n - 1)).collect();
    format!("…{rest}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keys as words: digits and signs one by one, names in brackets of their own (`[sin]`).
    fn run(keys: &str) -> Sum {
        let mut s = Sum::new();
        keys_on(&mut s, keys);
        s
    }

    fn keys_on(s: &mut Sum, keys: &str) {
        for k in keys.split_whitespace() {
            match k {
                "=" => s.equals(),
                "C" => s.clear(),
                "back" => s.back(),
                "neg" => s.negate(),
                "recip" => s.reciprocal(),
                "MC" | "MR" | "M+" | "M−" => s.memory(k),
                "sin" | "cos" | "tan" | "ln" | "log" | "√" => s.function(k),
                "π" | "e" | "Ans" => s.constant(k),
                _ => {
                    for c in k.chars() {
                        match c {
                            '0'..='9' | '.' => s.digit(c),
                            '+' | '−' | '×' | '÷' | '^' | '-' | '*' | '/' => s.op(c),
                            '²' | '!' | '%' => s.after(c),
                            '(' | ')' => s.bracket(c),
                            _ => panic!("key {c}"),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn the_draft_s_sum() {
        let s = run("sin 30 ) × 2 + √ 16 =");
        assert_eq!(s.display(), "5");
        assert_eq!(s.expression(), "sin(30) × 2 + √16 =");
        assert_eq!(s.history[0].sum, "sin(30) × 2 + √16");
        assert_eq!(s.ans, Some(5.0));
    }

    #[test]
    fn after_equals() {
        // a digit starts again, an operator goes on from Ans
        let mut s = run("6 × 7 =");
        keys_on(&mut s, "2");
        assert_eq!(s.typed(), "2");
        assert_eq!(s.expression(), "Ans = 42");
        let mut s = run("6 × 7 = + 1 =");
        assert_eq!(s.display(), "43");
        assert_eq!(s.history[0].sum, "Ans + 1");
        // = again with Ans works it again
        keys_on(&mut s, "=");
        assert_eq!(s.display(), "44");
        // −5 squared is 25: Ans is one value
        let s = run("0 − 5 = ²  =");
        assert_eq!(s.display(), "25");
        // = again without Ans: one row, not two
        let s = run("2 + 3 = = =");
        assert_eq!(s.history.len(), 1);
    }

    #[test]
    fn what_cannot_follow_is_not_typed() {
        assert_eq!(run("5 + ×").typed(), "5×", "a second operator takes the place of the first");
        assert_eq!(run("5 × −").typed(), "5×−", "a minus after × is a sign");
        assert_eq!(run("5 × − +").typed(), "5+");
        assert_eq!(run("1.2.3").typed(), "1.23", "one point to a number");
        assert_eq!(run(".5").typed(), "0.5");
        assert_eq!(run("0 0 7").typed(), "7");
        assert_eq!(run("2 )").typed(), "2", "nothing open to close");
        assert_eq!(run("( )").typed(), "(", "an empty bracket");
        assert_eq!(run("5 + ²").typed(), "5+", "no value before it");
        assert_eq!(run("×").typed(), "0×", "from 0, as a pocket calculator");
        assert_eq!(run("( 2 ) 3").typed(), "(2)×3", "a number after a bracket is a new factor");
        assert_eq!(run("π 2").typed(), "π×2");
        assert_eq!(run("2 π").typed(), "2π");
        assert_eq!(run("2 e e").typed(), "2e×e");
        assert_eq!(run("( 2 ) Ans").typed(), "(2)×Ans");
        assert_eq!(run("Ans ( 4").typed(), "Ans×(4");
        assert_eq!(run("2 ( 4 ) ( 5 ) sin").typed(), "2(4)×(5)×sin(");
    }

    #[test]
    fn negate_reciprocal_back() {
        assert_eq!(run("5 neg").typed(), "−5");
        assert_eq!(run("5 neg neg").typed(), "5");
        assert_eq!(run("8 − 3 neg").typed(), "8+3");
        assert_eq!(run("8 + 3 neg").typed(), "8−3");
        assert_eq!(run("2 × 3 neg").typed(), "2×−3");
        assert_eq!(run("2 × sin 30 ) neg").typed(), "2×−sin(30)");
        assert_eq!(run("8 recip").typed(), "1÷8");
        assert_eq!(run("2 ÷ 5 recip =").display(), "10", "2 ÷ (1÷5)");
        assert_eq!(run("2 ^ 3 recip =").display(), "1.25992104989", "2 ^ (1÷3)");
        assert_eq!(run("2 × 5 recip =").display(), "0.4");
        assert_eq!(run("4 = recip =").display(), "0.25");
        assert_eq!(run("sin back").typed(), "", "a whole name");
        assert_eq!(run("Ans back").typed(), "");
        assert_eq!(run("12 back").typed(), "1");
        // ⌫ after = brings the sum back to correct
        let mut s = run("2 × =");
        assert_eq!(s.display(), "พิมพ์ไม่ครบ");
        keys_on(&mut s, "back 3 =");
        assert_eq!(s.display(), "6");
    }

    #[test]
    fn open_brackets_close_on_equals() {
        let s = run("2 ( 3 + 4 =");
        assert_eq!(s.display(), "14");
        assert_eq!(s.expression(), "2(3 + 4) =");
    }

    #[test]
    fn memory_keys() {
        let mut s = run("12 M+ C 3 M+ C MR");
        assert_eq!(s.memory, Some(15.0));
        assert_eq!(s.typed(), "15");
        keys_on(&mut s, "× MR =");
        assert_eq!(s.display(), "225");
        keys_on(&mut s, "M− M−");
        assert_eq!(s.memory, Some(-435.0));
        keys_on(&mut s, "C 2 + MR");
        assert_eq!(s.typed(), "2+(−435)");
        keys_on(&mut s, "MC");
        assert_eq!(s.memory, None);
        // an error is not kept
        let mut s = run("1 ÷ 0 = M+");
        assert_eq!(s.memory, None);
        keys_on(&mut s, "5 M+");
        assert_eq!(s.memory, Some(5.0));
    }

    #[test]
    fn errors_and_new_sums() {
        let mut s = run("1 ÷ 0 =");
        assert_eq!(s.display(), "หารด้วยศูนย์ไม่ได้");
        assert_eq!(s.ans, None, "an error is no answer");
        keys_on(&mut s, "+ 2 =");
        assert_eq!(s.display(), "2", "after an error an operator starts from nothing");
        let s = run("1 ÷ 0 = 3");
        assert_eq!(s.typed(), "3");
    }

    #[test]
    fn what_it_must_bear() {
        // a held key: the sum stops at LONGEST letters
        let mut s = Sum::new();
        for _ in 0..10_000 {
            s.digit('9');
            s.op('+');
            s.bracket('(');
            s.function("sin");
            s.negate();
            s.reciprocal();
            s.value(-1.5e20);
        }
        assert!(s.typed().chars().count() <= LONGEST);
        s.equals();
        assert!(s.display().chars().count() <= 52);
        // thousands of = : the list stays at KEPT rows
        let mut s = run("1");
        for _ in 0..1000 {
            s.op('+');
            s.digit('1');
            s.equals();
        }
        assert_eq!(s.history.len(), KEPT);
        assert_eq!(s.history[0].value, 1001.0);
        assert!(s.history.windows(2).all(|w| w[0].id > w[1].id));
        // the display shows the end of a long sum
        let s = run("1234567890123456789012345678901234567890");
        assert!(s.display().starts_with('…') && s.display().ends_with("890"));
        assert_eq!(s.display().chars().count(), 22);
    }

    #[test]
    fn spaced_sums() {
        assert_eq!(spaced("1250×7%"), "1,250 × 7%");
        assert_eq!(spaced("−2+−3"), "−2 + −3");
        assert_eq!(spaced("2^−3"), "2^−3");
        assert_eq!(spaced("(1÷8)−1"), "(1 ÷ 8) − 1");
    }

    #[test]
    fn last_values() {
        assert_eq!(last_value("2+sin(30)²").map(|i| &"2+sin(30)²"[i..]), Some("sin(30)²"));
        assert_eq!(last_value("2×√√16").map(|i| &"2×√√16"[i..]), Some("√√16"));
        assert_eq!(last_value("5+Ans").map(|i| &"5+Ans"[i..]), Some("Ans"));
        assert_eq!(last_value("3(4)").map(|i| &"3(4)"[i..]), Some("(4)"));
        assert_eq!(last_value("2+"), None);
        assert_eq!(last_value("sin("), None);
        assert_eq!(last_value("4)"), None, "a bracket closed with none open");
    }
}
