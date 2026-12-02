//! Path data (SVG 1.1 section 8.3, the same in Tiny 1.2) to subpaths of lines and cubic Béziers:
//! every command, relative and absolute, the implicit repeats, quadratics raised to cubics, and
//! elliptical arcs by the endpoint-to-centre conversion of SVG's implementation notes (F.6).

pub type P = (f64, f64);

#[derive(Debug, Clone, PartialEq)]
pub enum Seg {
    Line(P),
    Cubic(P, P, P),
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Sub {
    pub start: P,
    pub segs: Vec<Seg>,
    pub closed: bool,
}

struct Num<'a> {
    s: &'a [u8],
    at: usize,
}

impl Num<'_> {
    fn skip(&mut self) {
        while matches!(self.s.get(self.at), Some(b' ' | b'\t' | b'\r' | b'\n' | b',')) {
            self.at += 1;
        }
    }

    fn number(&mut self) -> Option<f64> {
        self.skip();
        let start = self.at;
        let mut i = self.at;
        if matches!(self.s.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let mut digits = false;
        while self.s.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
            digits = true;
        }
        if self.s.get(i) == Some(&b'.') {
            i += 1;
            while self.s.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
                digits = true;
            }
        }
        if !digits {
            return None;
        }
        if matches!(self.s.get(i), Some(b'e' | b'E')) {
            let mut j = i + 1;
            if matches!(self.s.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            if self.s.get(j).is_some_and(u8::is_ascii_digit) {
                while self.s.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                i = j;
            }
        }
        self.at = i;
        std::str::from_utf8(&self.s[start..i]).ok()?.parse().ok()
    }

    /// An arc flag: one character, 0 or 1, with or without a separator after it.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let b = *self.s.get(self.at)?;
        self.at += 1;
        match b {
            b'0' => Some(false),
            b'1' => Some(true),
            _ => None,
        }
    }

    fn more_numbers(&mut self) -> bool {
        self.skip();
        matches!(self.s.get(self.at), Some(b'0'..=b'9' | b'.' | b'-' | b'+'))
    }
}

/// Cubic Béziers for an elliptical arc from `p0` to `p1` (SVG F.6.5 and F.6.6).
fn arc(p0: P, mut rx: f64, mut ry: f64, phi_deg: f64, large: bool, sweep: bool, p1: P) -> Vec<Seg> {
    if p0 == p1 {
        return vec![];
    }
    rx = rx.abs();
    ry = ry.abs();
    if rx == 0.0 || ry == 0.0 {
        return vec![Seg::Line(p1)];
    }
    let phi = phi_deg.to_radians();
    let (s, c) = phi.sin_cos();
    let dx = (p0.0 - p1.0) / 2.0;
    let dy = (p0.1 - p1.1) / 2.0;
    let x1 = c * dx + s * dy;
    let y1 = -s * dx + c * dy;
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        rx *= lambda.sqrt();
        ry *= lambda.sqrt();
    }
    let num = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let den = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let mut coef = if den == 0.0 { 0.0 } else { (num / den).sqrt() };
    if large == sweep {
        coef = -coef;
    }
    let cx1 = coef * rx * y1 / ry;
    let cy1 = -coef * ry * x1 / rx;
    let cx = c * cx1 - s * cy1 + (p0.0 + p1.0) / 2.0;
    let cy = s * cx1 + c * cy1 + (p0.1 + p1.1) / 2.0;
    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| {
        let a = (ux * vy - uy * vx).atan2(ux * vx + uy * vy);
        a
    };
    let t1 = angle(1.0, 0.0, (x1 - cx1) / rx, (y1 - cy1) / ry);
    let mut dt = angle((x1 - cx1) / rx, (y1 - cy1) / ry, (-x1 - cx1) / rx, (-y1 - cy1) / ry);
    if !sweep && dt > 0.0 {
        dt -= std::f64::consts::TAU;
    } else if sweep && dt < 0.0 {
        dt += std::f64::consts::TAU;
    }
    let n = (dt.abs() / std::f64::consts::FRAC_PI_2).ceil().max(1.0) as usize;
    let step = dt / n as f64;
    let k = 4.0 / 3.0 * (step / 4.0).tan();
    let point = |t: f64| {
        let (st, ct) = t.sin_cos();
        (cx + rx * ct * c - ry * st * s, cy + rx * ct * s + ry * st * c)
    };
    let deriv = |t: f64| {
        let (st, ct) = t.sin_cos();
        (-rx * st * c - ry * ct * s, -rx * st * s + ry * ct * c)
    };
    let mut out = Vec::new();
    for i in 0..n {
        let a = t1 + step * i as f64;
        let b = a + step;
        let (pa, pb) = (point(a), point(b));
        let (da, db) = (deriv(a), deriv(b));
        let end = if i + 1 == n { p1 } else { pb };
        out.push(Seg::Cubic((pa.0 + k * da.0, pa.1 + k * da.1), (pb.0 - k * db.0, pb.1 - k * db.1), end));
    }
    out
}

/// Path data to subpaths; `Err` with what is wrong. An empty path is no subpaths.
pub fn parse(d: &str) -> Result<Vec<Sub>, String> {
    let mut n = Num { s: d.as_bytes(), at: 0 };
    let mut subs: Vec<Sub> = Vec::new();
    let mut cur: P = (0.0, 0.0);
    let mut start: P = (0.0, 0.0);
    let mut last_ctrl: Option<(char, P)> = None;
    let mut cmd: Option<u8> = None;
    loop {
        n.skip();
        let Some(&b) = n.s.get(n.at) else { break };
        let c = if b.is_ascii_alphabetic() {
            n.at += 1;
            b
        } else {
            match cmd {
                // after a moveto, more pairs are lineto
                Some(b'M') => b'L',
                Some(b'm') => b'l',
                Some(c) if c != b'z' && c != b'Z' => c,
                _ => return Err(format!("a number with no command at byte {}", n.at)),
            }
        };
        cmd = Some(c);
        let rel = c.is_ascii_lowercase();
        let abs = |p: P, cur: P| if rel { (p.0 + cur.0, p.1 + cur.1) } else { p };
        let need = |v: Option<f64>| v.ok_or_else(|| format!("command {} is missing a number", c as char));
        let open = |subs: &mut Vec<Sub>, cur: P| {
            if subs.last().map_or(true, |s| s.closed) {
                subs.push(Sub { start: cur, segs: vec![], closed: false });
            }
        };
        match c.to_ascii_uppercase() {
            b'M' => {
                let p = abs((need(n.number())?, need(n.number())?), cur);
                subs.push(Sub { start: p, segs: vec![], closed: false });
                cur = p;
                start = p;
                last_ctrl = None;
            }
            b'Z' => {
                if let Some(s) = subs.last_mut() {
                    s.closed = true;
                }
                cur = start;
                last_ctrl = None;
            }
            b'L' | b'H' | b'V' => {
                let p = match c.to_ascii_uppercase() {
                    b'L' => abs((need(n.number())?, need(n.number())?), cur),
                    b'H' => {
                        let x = need(n.number())?;
                        (if rel { cur.0 + x } else { x }, cur.1)
                    }
                    _ => {
                        let y = need(n.number())?;
                        (cur.0, if rel { cur.1 + y } else { y })
                    }
                };
                open(&mut subs, cur);
                subs.last_mut().unwrap().segs.push(Seg::Line(p));
                cur = p;
                last_ctrl = None;
            }
            b'C' | b'S' => {
                let c1 = if c.to_ascii_uppercase() == b'C' {
                    abs((need(n.number())?, need(n.number())?), cur)
                } else {
                    match last_ctrl {
                        Some(('c', q)) => (2.0 * cur.0 - q.0, 2.0 * cur.1 - q.1),
                        _ => cur,
                    }
                };
                let c2 = abs((need(n.number())?, need(n.number())?), cur);
                let p = abs((need(n.number())?, need(n.number())?), cur);
                open(&mut subs, cur);
                subs.last_mut().unwrap().segs.push(Seg::Cubic(c1, c2, p));
                last_ctrl = Some(('c', c2));
                cur = p;
            }
            b'Q' | b'T' => {
                let q = if c.to_ascii_uppercase() == b'Q' {
                    abs((need(n.number())?, need(n.number())?), cur)
                } else {
                    match last_ctrl {
                        Some(('q', q)) => (2.0 * cur.0 - q.0, 2.0 * cur.1 - q.1),
                        _ => cur,
                    }
                };
                let p = abs((need(n.number())?, need(n.number())?), cur);
                let c1 = (cur.0 + 2.0 / 3.0 * (q.0 - cur.0), cur.1 + 2.0 / 3.0 * (q.1 - cur.1));
                let c2 = (p.0 + 2.0 / 3.0 * (q.0 - p.0), p.1 + 2.0 / 3.0 * (q.1 - p.1));
                open(&mut subs, cur);
                subs.last_mut().unwrap().segs.push(Seg::Cubic(c1, c2, p));
                last_ctrl = Some(('q', q));
                cur = p;
            }
            b'A' => {
                let rx = need(n.number())?;
                let ry = need(n.number())?;
                let phi = need(n.number())?;
                let large = n.flag().ok_or("an arc's large-arc flag is not 0 or 1")?;
                let sweep = n.flag().ok_or("an arc's sweep flag is not 0 or 1")?;
                let p = abs((need(n.number())?, need(n.number())?), cur);
                open(&mut subs, cur);
                let segs = arc(cur, rx, ry, phi, large, sweep, p);
                subs.last_mut().unwrap().segs.extend(segs);
                cur = p;
                last_ctrl = None;
            }
            other => return Err(format!("no path command {:?}", other as char)),
        }
        if c.to_ascii_uppercase() != b'Z' && !n.more_numbers() {
            continue;
        }
    }
    Ok(subs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_repeats() {
        let s = parse("M2 2 4 2l0 2h-2V2z m10,10 1-1").unwrap();
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].start, (2.0, 2.0));
        assert_eq!(s[0].segs, vec![Seg::Line((4.0, 2.0)), Seg::Line((4.0, 4.0)), Seg::Line((2.0, 4.0)), Seg::Line((2.0, 2.0))]);
        assert!(s[0].closed);
        assert_eq!(s[1].start, (12.0, 12.0), "relative to where z left the pen");
        assert_eq!(s[1].segs, vec![Seg::Line((13.0, 11.0))]);
    }

    #[test]
    fn numbers_the_way_svg_writes_them() {
        let s = parse("M.5.5L-1e1-2.5").unwrap();
        assert_eq!(s[0].start, (0.5, 0.5));
        assert_eq!(s[0].segs[0], Seg::Line((-10.0, -2.5)));
        assert!(parse("L1 2").is_ok(), "a lineto first starts at 0,0");
        assert!(parse("M1").is_err());
        assert!(parse("M1 1 X").is_err());
    }

    #[test]
    fn a_half_circle_arc() {
        // from (0,0) to (2,0) on a circle of radius 1: through (1,-1) or (1,1) by the flags
        let s = parse("M0 0A1 1 0 0 1 2 0").unwrap();
        let Seg::Cubic(c1, _, end) = s[0].segs[0] else { panic!() };
        assert_eq!(s[0].segs.len(), 2, "180 degrees in two quarter arcs");
        assert!((end.0 - 1.0).abs() < 1e-9 && (end.1 + 1.0).abs() < 1e-9, "sweep 1 goes through (1,-1): {end:?}");
        assert!(c1.1 < 0.0);
        let s = parse("M0 0a1 1 0 0 0 2 0").unwrap();
        let Seg::Cubic(_, _, end) = s[0].segs[0] else { panic!() };
        assert!((end.1 - 1.0).abs() < 1e-9);
        // flags written without separators, radius too small is scaled up (F.6.6)
        let s = parse("M0 0a.1 .1 0 1010 0").unwrap();
        assert_eq!(s[0].segs.last(), Some(&Seg::Cubic(match s[0].segs.last().unwrap() { Seg::Cubic(a, _, _) => *a, _ => panic!() }, match s[0].segs.last().unwrap() { Seg::Cubic(_, b, _) => *b, _ => panic!() }, (10.0, 0.0))));
    }

    #[test]
    fn smooth_curves_reflect() {
        let s = parse("M0 0C0 1 1 2 2 2S4 3 4 4Q5 5 6 4T8 4").unwrap();
        let Seg::Cubic(c1, _, _) = s[0].segs[1] else { panic!() };
        assert_eq!(c1, (3.0, 2.0), "the last control point reflected");
        assert_eq!(s[0].segs.len(), 4);
    }
}
