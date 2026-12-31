//! Versions of Debian's packages compared (deb-version(7)): `[epoch:]upstream[-revision]`.

use std::cmp::Ordering;

fn split(v: &str) -> (u64, &str, &str) {
    let (epoch, rest) = v.split_once(':').map_or((0, v), |(e, r)| (e.parse().unwrap_or(0), r));
    let (up, rev) = rest.rsplit_once('-').unwrap_or((rest, ""));
    (epoch, up, rev)
}

/// A sign's place: `~` before the end, the end before letters, letters before the rest.
fn place(c: Option<u8>) -> i32 {
    match c {
        Some(b'~') => -1,
        None | Some(b'0'..=b'9') => 0,
        Some(c) if c.is_ascii_alphabetic() => i32::from(c),
        Some(c) => i32::from(c) + 256,
    }
}

fn part(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while !a.is_empty() || !b.is_empty() {
        // signs that are no digits, one by one
        while a.first().is_some_and(|c| !c.is_ascii_digit()) || b.first().is_some_and(|c| !c.is_ascii_digit()) {
            let o = place(a.first().copied()).cmp(&place(b.first().copied()));
            if o.is_ne() {
                return o;
            }
            (a, b) = (a.get(1..).unwrap_or(&[]), b.get(1..).unwrap_or(&[]));
        }
        // then a number, of any length: the longer without its zeros is the larger
        let number = |s: &mut &[u8]| {
            let n = s.iter().take_while(|c| c.is_ascii_digit()).count();
            let (d, rest) = s.split_at(n);
            *s = rest;
            d[d.iter().take_while(|c| **c == b'0').count()..].to_vec()
        };
        let (x, y) = (number(&mut a), number(&mut b));
        let o = x.len().cmp(&y.len()).then_with(|| x.cmp(&y));
        if o.is_ne() {
            return o;
        }
    }
    Ordering::Equal
}

pub fn compare(a: &str, b: &str) -> Ordering {
    let (a, b) = (split(a), split(b));
    a.0.cmp(&b.0).then_with(|| part(a.1, b.1)).then_with(|| part(a.2, b.2))
}

/// RPM's own order (rpm-version(7)): runs of digits and runs of letters, whatever parts them; digits are newer than letters, `~` older than the end, `^`
/// newer than the end and older than anything else.
fn run(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        let parted = |c: &u8| !c.is_ascii_alphanumeric() && *c != b'~' && *c != b'^';
        while a.first().is_some_and(parted) { a = &a[1..] }
        while b.first().is_some_and(parted) { b = &b[1..] }
        let (x, y) = (a.first().copied(), b.first().copied());
        if x == Some(b'~') || y == Some(b'~') {
            if x != y { return if x == Some(b'~') { Ordering::Less } else { Ordering::Greater } }
            (a, b) = (&a[1..], &b[1..]);
            continue;
        }
        if x == Some(b'^') || y == Some(b'^') {
            match (x, y) {
                (Some(b'^'), Some(b'^')) => {}
                (Some(b'^'), None) => return Ordering::Greater,
                (None, _) => return Ordering::Less,
                (Some(b'^'), _) => return Ordering::Less,
                _ => return Ordering::Greater,
            }
            (a, b) = (&a[1..], &b[1..]);
            continue;
        }
        let (Some(x), Some(_)) = (x, y) else { return x.is_some().cmp(&y.is_some()) };
        let digits = x.is_ascii_digit();
        let split = |s: &mut &[u8]| {
            let n = s.iter().take_while(|c| if digits { c.is_ascii_digit() } else { c.is_ascii_alphabetic() }).count();
            let (run, rest) = s.split_at(n);
            *s = rest;
            run.to_vec()
        };
        let (p, q) = (split(&mut a), split(&mut b));
        // the other's is of the other kind: digits are the newer
        if q.is_empty() { return if digits { Ordering::Greater } else { Ordering::Less } }
        let o = if digits {
            let bare = |n: &[u8]| n[n.iter().take_while(|c| **c == b'0').count()..].to_vec();
            let (p, q) = (bare(&p), bare(&q));
            p.len().cmp(&q.len()).then_with(|| p.cmp(&q))
        } else { p.cmp(&q) };
        if o.is_ne() { return o }
    }
}

/// Whose packages they are: each family orders its versions its own way.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Debian,
    Rpm,
}

impl Way {
    pub fn compare(self, a: &str, b: &str) -> Ordering {
        if self == Way::Debian {
            return compare(a, b);
        }
        let (a, b) = (split(a), split(b));
        // a release that one of them does not say is not looked at
        a.0.cmp(&b.0).then_with(|| run(a.1, b.1)).then_with(|| if a.2.is_empty() || b.2.is_empty() { Ordering::Equal } else { run(a.2, b.2) })
    }

    /// Whether version `have` is as `how` (`>=`, `<<`, `=`...) asks beside `want`.
    pub fn holds(self, have: &str, how: &str, want: &str) -> bool {
        let o = self.compare(have, want);
        match how {
            "<<" => o.is_lt(),
            "<=" | "<" => o.is_le(),
            "=" => o.is_eq(),
            ">=" | ">" => o.is_ge(),
            ">>" => o.is_gt(),
            _ => false,
        }
    }
}

pub fn holds(have: &str, how: &str, want: &str) -> bool {
    Way::Debian.holds(have, how, want)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_the_manual_orders_them() {
        // deb-version(7)'s own row, and pairs dpkg --compare-versions is known by
        for w in ["~~", "~~a", "~", "", "a"].windows(2) {
            assert!(compare(w[0], w[1]).is_lt(), "{w:?}");
        }
        for (a, b) in [("1.0~rc1", "1.0"), ("1.0", "1.0-1"), ("1.0-1", "1.0-1+deb13u1"), ("1.9", "1.10"), ("9", "1:0"), ("2.36-9", "2.41-12"), ("1.0a", "1.0+"), ("0.0", "0.0a"), ("1.2.3", "1.2.3.1"), ("8.4-1", "8.4-1+deb13u1"), ("99999999999999999999", "100000000000000000000")] {
            assert!(compare(a, b).is_lt() && compare(b, a).is_gt(), "{a} {b}");
        }
        for (a, b) in [("0:1.0", "1.0"), ("1.0-0", "1.0"), ("1.00", "1.0"), ("", "")] {
            assert!(compare(a, b).is_eq(), "{a} {b}");
        }
        assert!(holds("2.41-12", ">=", "2.34") && !holds("2.33", ">=", "2.34") && holds("1", "=", "1") && !holds("1", "=", "2") && holds("1", "<<", "2") && !holds("2", ">>", "2") && !holds("1", "?", "1"));
    }

    /// The pairs of rpm's own manual page on versions, and those its test suite is known by.
    #[test]
    fn as_rpm_orders_them() {
        for (a, o, b) in [("1.0", '=', "1.0"), ("1.0", '<', "2.0"), ("2.0.1", '>', "2.0"), ("2.0.1a", '>', "2.0.1"), ("5.5p1", '<', "5.5p10"), ("10xyz", '<', "10.1xyz"), ("xyz10", '<', "xyz10.1"),
            ("xyz.4", '<', "8"), ("5.6.0", '>', "5.5p2"), ("1.0010", '>', "1.9"), ("1.05", '=', "1.5"), ("2_0", '=', "2.0"), ("a+", '=', "a_"), ("1.0~rc1", '<', "1.0"), ("1.0~rc1", '<', "1.0~rc2"),
            ("1.0^", '>', "1.0"), ("1.0^git1", '>', "1.0"), ("1.0^git1", '<', "1.0^git2"), ("1.0^git1", '<', "1.01"), ("1.0^20160101", '<', "1.0.1"), ("1:0.9", '>', "2.0"), ("1.0-3", '>', "1.0-2"), ("1.0-3", '=', "1.0")] {
            let want = match o { '<' => Ordering::Less, '>' => Ordering::Greater, _ => Ordering::Equal };
            assert_eq!(Way::Rpm.compare(a, b), want, "{a} {b}");
            assert_eq!(Way::Rpm.compare(b, a), want.reverse(), "{b} {a}");
        }
        assert!(Way::Rpm.holds("0.27.0-bp160.1.2", "=", "0.27.0") && !Way::Rpm.holds("0.27.0", ">>", "0.27.0-1"));
    }
}
