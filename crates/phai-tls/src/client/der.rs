//! DER (X.690) as certificates use it: elements read one by one, definite lengths only. Lifted
//! from phs's openssl.rs (its `tlv`, `take`, `items`, `der_time`), so both read the same way.

/// One element: its tag, its body and what follows (definite lengths, at most 4 length bytes).
pub fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    if b.len() < 2 {
        return None;
    }
    let tag = b[0];
    let (len, at) = if b[1] < 0x80 {
        (b[1] as usize, 2)
    } else {
        let k = (b[1] & 0x7f) as usize;
        if k == 0 || k > 4 || b.len() < 2 + k {
            return None;
        }
        (b[2..2 + k].iter().fold(0usize, |a, &x| a << 8 | x as usize), 2 + k)
    };
    let end = at.checked_add(len)?;
    (end <= b.len()).then(|| (tag, &b[at..end], &b[end..]))
}

/// One element that must have `tag`: its body and what follows.
pub fn take(b: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (t, body, rest) = tlv(b)?;
    (t == tag).then_some((body, rest))
}

/// One element whole (its tag and length too) and what follows.
pub fn whole(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let (_, body, rest) = tlv(b)?;
    let len = b.len() - rest.len();
    let _ = body;
    Some((&b[..len], rest))
}

/// Every element in a body.
pub fn items(mut b: &[u8]) -> Option<Vec<(u8, &[u8])>> {
    let mut v = Vec::new();
    while !b.is_empty() {
        let (t, body, rest) = tlv(b)?;
        v.push((t, body));
        b = rest;
    }
    Some(v)
}

/// Days from 1970-01-01 to a date of the proleptic Gregorian calendar.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// UTCTime (YYMMDDHHMMSSZ, 50-99 meaning 19xx: RFC 5280 4.1.2.5.1) or GeneralizedTime as seconds
/// since 1970.
pub fn time(tag: u8, b: &[u8]) -> Option<i64> {
    let t = std::str::from_utf8(b).ok()?;
    let t = t.strip_suffix('Z')?;
    let (year, rest) = match tag {
        0x17 if t.len() == 12 => {
            let y: i64 = t[..2].parse().ok()?;
            (if y >= 50 { 1900 + y } else { 2000 + y }, &t[2..])
        }
        0x18 if t.len() >= 14 => (t[..4].parse().ok()?, &t[4..14]),
        _ => return None,
    };
    let n = |i: usize| -> Option<i64> { rest.get(i..i + 2)?.parse().ok() };
    let (mo, d, h, mi, s) = (n(0)?, n(2)?, n(4)?, n(6)?, n(8)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some(days_from_civil(year, mo, d) * 86400 + h * 3600 + mi * 60 + s)
}
