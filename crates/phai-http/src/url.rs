//! Percent-encoding (RFC 3986 2.1) and form data (`application/x-www-form-urlencoded`, the WHATWG
//! URL Standard's parser: `&` between pairs, `=` inside one, `+` for a space).

/// `%XX` turned back into bytes; a `%` not followed by two hex digits stays as it is.
pub fn percent_decode(s: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' && i + 2 < s.len() {
            if let (Some(h), Some(l)) = (hex(s[i + 1]), hex(s[i + 2])) {
                out.push(h << 4 | l);
                i += 3;
                continue;
            }
        }
        out.push(s[i]);
        i += 1;
    }
    out
}

/// Every byte outside RFC 3986's unreserved set as `%XX`, for a value put in a URL.
pub fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out += &format!("%{b:02X}");
        }
    }
    out
}

/// The pairs of a query or a form body, decoded as UTF-8 (a bad sequence becomes U+FFFD).
pub fn form_pairs(s: &[u8]) -> Vec<(String, String)> {
    s.split(|&b| b == b'&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (name, value) = match p.iter().position(|&b| b == b'=') {
                Some(i) => (&p[..i], &p[i + 1..]),
                None => (p, &p[p.len()..]),
            };
            let dec = |x: &[u8]| {
                let spaced: Vec<u8> = x.iter().map(|&b| if b == b'+' { b' ' } else { b }).collect();
                String::from_utf8_lossy(&percent_decode(&spaced)).into_owned()
            };
            (dec(name), dec(value))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding() {
        assert_eq!(percent_decode(b"a%20b%2Fc"), b"a b/c");
        assert_eq!(percent_decode(b"100%"), b"100%");
        assert_eq!(percent_decode(b"%zz%4"), b"%zz%4");
        assert_eq!(percent_decode(b"%e0%b9%84"), "ไ".as_bytes());
    }

    #[test]
    fn encoding_round_trips() {
        let s = "ไผ่ a/b?c=d&e";
        assert_eq!(percent_encode("a-b_c.d~"), "a-b_c.d~");
        assert_eq!(String::from_utf8(percent_decode(percent_encode(s).as_bytes())).unwrap(), s);
    }

    #[test]
    fn forms() {
        assert_eq!(form_pairs(b"a=1&b=x+y&&c&d=%3D"), vec![("a".into(), "1".into()), ("b".into(), "x y".into()), ("c".into(), "".into()), ("d".into(), "=".into())]);
        assert_eq!(form_pairs(b"n=%FF")[0].1, "\u{fffd}");
    }
}
