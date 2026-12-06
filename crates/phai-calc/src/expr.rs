//! The advanced calculator's arithmetic (the owner, 2026-12-06: "ทำเป็น advance calculator"): a sum is
//! typed as people write it (`sin(30) × 2 + √16`) and worked out on `=`, by the usual order: brackets,
//! then powers and the signs after a number (`²` `!` `%`), then × ÷, then + −. A minus before a number
//! is its sign. Functions take their argument in brackets; a bracket left open is closed at `=`.
//! `%` is a hundredth (`1250 × 7%` = 87.5).

/// What the sum can hold, as shown.
pub const MINUS: char = '−';

/// Degrees or radians for sin, cos and tan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Angle {
    #[default]
    Degrees,
    Radians,
}

/// Works out the sum `s` (as shown: × ÷ − √ π ²), `ans` the last answer.
pub fn eval(s: &str, ans: f64, angle: Angle) -> Result<f64, &'static str> {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace() && *c != ',').collect();
    if chars.is_empty() {
        return Ok(0.0);
    }
    let mut p = Parser { s: chars, i: 0, ans, angle };
    let v = p.sum()?;
    // brackets left open close at the end; anything else left over is a mistake
    while p.peek() == Some(')') {
        p.i += 1;
    }
    if p.i < p.s.len() {
        return Err("พิมพ์ไม่ครบ");
    }
    if v.is_nan() {
        return Err("คิดไม่ได้");
    }
    if v.is_infinite() {
        return Err("ใหญ่เกินไป");
    }
    // 1250 × 7% is 87.5, not 87.50000000000001
    Ok(tidy(v))
}

struct Parser {
    s: Vec<char>,
    i: usize,
    ans: f64,
    angle: Angle,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn eat(&mut self, word: &str) -> bool {
        let w: Vec<char> = word.chars().collect();
        if self.s[self.i..].starts_with(&w) {
            self.i += w.len();
            return true;
        }
        false
    }

    /// + and −, left to right.
    fn sum(&mut self) -> Result<f64, &'static str> {
        let mut v = self.product()?;
        loop {
            match self.peek() {
                Some('+') => {
                    self.i += 1;
                    v += self.product()?;
                }
                Some('-') | Some(MINUS) => {
                    self.i += 1;
                    v -= self.product()?;
                }
                _ => return Ok(v),
            }
        }
    }

    /// × and ÷, left to right; a number right after a bracket or a name multiplies (2π, 3(4)).
    fn product(&mut self) -> Result<f64, &'static str> {
        let mut v = self.unary()?;
        loop {
            match self.peek() {
                Some('×') | Some('*') => {
                    self.i += 1;
                    v *= self.unary()?;
                }
                Some('÷') | Some('/') => {
                    self.i += 1;
                    let d = self.unary()?;
                    if d == 0.0 {
                        return Err("หารด้วยศูนย์ไม่ได้");
                    }
                    v /= d;
                }
                Some(c) if c == '(' || c == 'π' || c == 'e' || c == '√' || c.is_alphabetic() => v *= self.unary()?,
                _ => return Ok(v),
            }
        }
    }

    /// A sign before: −2² is −4, as written.
    fn unary(&mut self) -> Result<f64, &'static str> {
        match self.peek() {
            Some('-') | Some(MINUS) => {
                self.i += 1;
                Ok(-self.unary()?)
            }
            Some('+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    /// `^`, right to left (2^3^2 is 2^9).
    fn power(&mut self) -> Result<f64, &'static str> {
        let base = self.postfix()?;
        if self.peek() == Some('^') {
            self.i += 1;
            let e = self.unary()?;
            return Ok(base.powf(e));
        }
        Ok(base)
    }

    /// A number and the signs after it: ² (squared), ! (factorial), % (a hundredth).
    fn postfix(&mut self) -> Result<f64, &'static str> {
        let mut v = self.atom()?;
        loop {
            match self.peek() {
                Some('²') => {
                    self.i += 1;
                    v *= v;
                }
                Some('!') => {
                    self.i += 1;
                    v = factorial(v)?;
                }
                Some('%') => {
                    self.i += 1;
                    v /= 100.0;
                }
                _ => return Ok(v),
            }
        }
    }

    fn atom(&mut self) -> Result<f64, &'static str> {
        let Some(c) = self.peek() else { return Err("พิมพ์ไม่ครบ") };
        if c.is_ascii_digit() || c == '.' {
            let start = self.i;
            while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                self.i += 1;
            }
            let n: String = self.s[start..self.i].iter().collect();
            return n.parse().map_err(|_| "ตัวเลขผิด");
        }
        if c == '(' {
            self.i += 1;
            let v = self.sum()?;
            // a bracket left open is closed at the end
            if self.peek() == Some(')') {
                self.i += 1;
            }
            return Ok(v);
        }
        if c == 'π' {
            self.i += 1;
            return Ok(std::f64::consts::PI);
        }
        if self.eat("Ans") {
            return Ok(self.ans);
        }
        if c == '√' {
            self.i += 1;
            let v = self.postfix_arg()?;
            if v < 0.0 {
                return Err("คิดไม่ได้");
            }
            return Ok(v.sqrt());
        }
        let to_rad = |v: f64, a: Angle| if a == Angle::Degrees { v.to_radians() } else { v };
        for (name, f) in [("sin", 0), ("cos", 1), ("tan", 2), ("ln", 3), ("log", 4)] {
            if self.eat(name) {
                let v = self.postfix_arg()?;
                let r = match f {
                    0 => to_rad(v, self.angle).sin(),
                    1 => to_rad(v, self.angle).cos(),
                    2 => {
                        // tan 90° has no value
                        if self.angle == Angle::Degrees && (v / 90.0).fract() == 0.0 && (v / 90.0) as i64 % 2 != 0 {
                            return Err("คิดไม่ได้");
                        }
                        to_rad(v, self.angle).tan()
                    }
                    3 | 4 if v <= 0.0 => return Err("คิดไม่ได้"),
                    3 => v.ln(),
                    _ => v.log10(),
                };
                // sin 30° is 0.5, not 0.49999999999999994
                return Ok(tidy(r));
            }
        }
        if c == 'e' {
            self.i += 1;
            return Ok(std::f64::consts::E);
        }
        Err("พิมพ์ไม่ครบ")
    }

    /// What a function takes: a bracket's sum, or the number right after it (√16).
    fn postfix_arg(&mut self) -> Result<f64, &'static str> {
        self.postfix()
    }
}

/// Rounds away the last bits a sine leaves (12 significant digits are shown).
fn tidy(v: f64) -> f64 {
    let r = (v * 1e12).round() / 1e12;
    if (r - v).abs() < 1e-13 {
        r
    } else {
        v
    }
}

/// n! for a whole n from 0 to 170.
fn factorial(v: f64) -> Result<f64, &'static str> {
    if v < 0.0 || v.fract() != 0.0 || v > 170.0 {
        return Err("คิดไม่ได้");
    }
    Ok((1..=v as u64).fold(1.0, |a, k| a * k as f64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> f64 {
        eval(s, 0.0, Angle::Degrees).unwrap_or_else(|e| panic!("{s}: {e}"))
    }

    #[test]
    fn the_order_of_working() {
        assert_eq!(d("2+3×4"), 14.0);
        assert_eq!(d("(2+3)×4"), 20.0);
        assert_eq!(d("2^3^2"), 512.0, "powers right to left");
        assert_eq!(d("−2²"), -4.0, "the sign after the power, as written");
        assert_eq!(d("10÷4"), 2.5);
        assert_eq!(d("7−10"), -3.0);
        assert_eq!(d("1,250×7%"), 87.5);
        assert_eq!(d("2(3+4"), 14.0, "a number before a bracket multiplies; an open bracket closes at the end");
    }

    #[test]
    fn functions_and_constants() {
        assert_eq!(d("sin(30)×2+√16"), 5.0, "the draft's sum");
        assert_eq!(d("cos(60)"), 0.5);
        assert_eq!(d("tan(45)"), 1.0);
        assert_eq!(eval("sin(π÷2)", 0.0, Angle::Radians), Ok(1.0));
        assert_eq!(d("log(1000)"), 3.0);
        assert_eq!(d("ln(e)"), 1.0);
        assert_eq!(d("5!"), 120.0);
        assert_eq!(d("3²"), 9.0);
        assert_eq!(d("1÷8"), 0.125);
        assert!((d("π×3²") - 28.274_333_882_308_138).abs() < 1e-12);
        assert_eq!(d("2π"), 2.0 * std::f64::consts::PI);
        assert_eq!(eval("Ans×2", 21.0, Angle::Degrees), Ok(42.0));
    }

    #[test]
    fn what_cannot_be_worked_out_says_so() {
        assert_eq!(eval("1÷0", 0.0, Angle::Degrees), Err("หารด้วยศูนย์ไม่ได้"));
        assert_eq!(eval("√(−4)", 0.0, Angle::Degrees), Err("คิดไม่ได้"));
        assert_eq!(eval("log(0)", 0.0, Angle::Degrees), Err("คิดไม่ได้"));
        assert_eq!(eval("tan(90)", 0.0, Angle::Degrees), Err("คิดไม่ได้"));
        assert_eq!(eval("2.5!", 0.0, Angle::Degrees), Err("คิดไม่ได้"));
        assert_eq!(eval("2×", 0.0, Angle::Degrees), Err("พิมพ์ไม่ครบ"));
        assert_eq!(eval("", 0.0, Angle::Degrees), Ok(0.0));
    }
}
