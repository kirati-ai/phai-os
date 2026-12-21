//! Each answer is PHP 8's, as its manual gives it.
use super::f;
use super::*;

fn s(x: &str) -> Value {
    v(x)
}

#[test]
fn keys_as_php_makes_them() {
    assert_eq!(Key::of(&s("5")), Key::Int(5));
    assert_eq!(Key::of(&s("-5")), Key::Int(-5));
    for kept in ["05", "+5", "5 ", "-0", "1.5", "", "abc"] {
        assert!(matches!(Key::of(&s(kept)), Key::Str(_)), "{kept}");
    }
    assert_eq!(Key::of(&v(1.7)), Key::Int(1));
    assert_eq!(Key::of(&v(true)), Key::Int(1));
    assert_eq!(Key::of(&NULL), Key::Str("".into()));
    let a = Array::of(vec![(None, v("a")), (Some(v("5")), v("b")), (None, v("c")), (Some(v("x")), v("d"))]);
    assert_eq!(a.keys().cloned().collect::<Vec<_>>(), vec![Key::Int(0), Key::Int(5), Key::Int(6), Key::Str("x".into())]);
    let mut b = a.clone();
    b.remove(&Key::Int(5));
    assert_eq!(Value::from(b.clone()).at(6).to_string(), "c");
    b.set(Key::Int(5), v("again"));
    assert_eq!(b.keys().last(), Some(&Key::Int(5)), "set again goes at the end");
}

#[test]
fn true_and_false() {
    for f in [NULL, v(false), v(0), v(0.0), s(""), s("0"), arr([])] {
        assert!(!f.truthy(), "{f:?}");
    }
    for t in [v(true), v(-1), v(0.1), s("0.0"), s(" "), s("a"), arr([(None, NULL)])] {
        assert!(t.truthy(), "{t:?}");
    }
}

#[test]
fn floats_written_as_php_writes_them() {
    let cases = [(0.1 + 0.2, "0.3"), (100.0, "100"), (1.5, "1.5"), (-0.0, "-0"), (1e15, "1.0E+15"), (1.0e14, "1.0E+14"), (99999999999999.0, "99999999999999"), (0.0001, "0.0001"), (0.00001, "1.0E-5"), (1.0 / 3.0, "0.33333333333333"), (2.5e-5, "2.5E-5"), (123456789.12345678, "123456789.12346")];
    for (x, want) in cases {
        assert_eq!(float_text(x), want, "{x}");
    }
    assert_eq!(v(7.0).to_string(), "7");
    assert_eq!(s("a").concat(&v(1.10)).to_string(), "a1.1");
}

#[test]
fn round_as_php_rounds() {
    let cases = [(3.4, 0, 3.0), (3.5, 0, 4.0), (-3.5, 0, -4.0), (1.955, 2, 1.96), (5.045, 2, 5.05), (5.055, 2, 5.06), (1241757.0, -3, 1242000.0), (0.285, 2, 0.29), (1.45, 1, 1.5), (-1.45, 1, -1.5), (0.5, 0, 1.0), (2.675, 2, 2.68)];
    for (x, p, want) in cases {
        assert_eq!(round(x, p), want, "round({x}, {p})");
    }
}

#[test]
fn number_format_as_php() {
    let nf = |a: &[Value]| f::number_format(a).to_string();
    assert_eq!(nf(&[v(1234.567)]), "1,235");
    assert_eq!(nf(&[v(1234.567), v(2)]), "1,234.57");
    assert_eq!(nf(&[v(1234.5678), v(2), s(","), s(".")]), "1.234,57");
    assert_eq!(nf(&[v(1234.5678), v(2), s("."), s("")]), "1234.57");
    assert_eq!(nf(&[v(-0.004), v(2)]), "0.00", "no -0.00");
    assert_eq!(nf(&[v(-1234567.891), v(2)]), "-1,234,567.89");
    assert_eq!(nf(&[s("1250.50"), v(2)]), "1,250.50");
    assert_eq!(nf(&[v(1.005), v(2)]), "1.01");
    assert_eq!(nf(&[NULL, v(2)]), "0.00");
}

#[test]
fn loose_and_strict_comparison() {
    // PHP 8's table
    assert!(v(0).eq(&s("0")) && !v(0).eq(&s("a")) && s("1").eq(&s("01")));
    assert!(s("1").eq(&s("01")) && s("10").eq(&s("1e1")) && v(100).eq(&s("1e2")));
    assert!(!v(0).eq(&s("")) && NULL.eq(&v(false)) && NULL.eq(&s("")) && !NULL.eq(&s("0")));
    assert!(s("abc").eq(&s("abc")) && !s("abc").eq(&s("ABC")));
    assert!(v(1).eq(&v(1.0)) && !v(1).same(&v(1.0)));
    assert!(arr([(None, v(1))]).eq(&arr([(None, s("1"))])));
    assert!(v(2).lt(&v(10)) && s("2").lt(&s("10")) && s("abc").lt(&s("b")));
    assert!(s("a").gt(&v(0)) == ("a" > "0"));
    assert_eq!(v(1).spaceship(&v(2)).int(), -1);
    assert!(s("1e3").same(&s("1e3")) && !s("1e3").same(&s("1000")));
}

#[test]
fn arithmetic_as_php() {
    assert_eq!(v(1).add(&s("2")).to_string(), "3");
    assert_eq!(s("1.5").add(&v(1)).to_string(), "2.5");
    assert_eq!(v(7).div(&v(2)).to_string(), "3.5");
    assert!(matches!(v(6).div(&v(3)), Value::Int(2)));
    assert_eq!(v(7).rem(&v(-3)).to_string(), "1");
    assert_eq!(v(i64::MAX).add(&v(1)).to_string(), "9.2233720368548E+18");
    assert_eq!(s("12abc").add(&v(1)).to_string(), "13");
    assert_eq!(v(2).pow(&v(10)).to_string(), "1024");
    assert_eq!(v(5).neg().to_string(), "-5");
    let a = arr([(Some(s("a")), v(1))]).add(&arr([(Some(s("a")), v(9)), (Some(s("b")), v(2))]));
    assert_eq!(f::json_encode(&[a]).to_string(), r#"{"a":1,"b":2}"#);
}

#[test]
fn json_as_php_writes_it() {
    let row = arr([(Some(s("name")), s("ไผ่ <b>&'\"/")), (Some(s("n")), v(1.0)), (Some(s("x")), v(0.1)), (Some(s("list")), arr([(None, v(1)), (None, NULL), (None, v(true))]))]);
    assert_eq!(f::json_encode(std::slice::from_ref(&row)).to_string(), r#"{"name":"\u0e44\u0e1c\u0e48 <b>&'\"\/","n":1,"x":0.1,"list":[1,null,true]}"#);
    assert_eq!(f::json_encode(&[row.clone(), v(256 | 1 | 2 | 4 | 8 | 64)]).to_string(), r#"{"name":"ไผ่ \u003Cb\u003E\u0026\u0027\u0022/","n":1,"x":0.1,"list":[1,null,true]}"#);
    assert_eq!(f::json_encode(&[arr([(Some(v(1)), v(1)), (Some(v(2)), v(2))])]).to_string(), r#"{"1":1,"2":2}"#, "not from 0: an object");
    assert_eq!(f::json_encode(&[arr([])]).to_string(), "[]");
    assert_eq!(f::json_encode(&[v(10.0), v(1024)]).to_string(), "10.0");
    let back = f::json_decode(&[s(r#"{"a":[1,2.5,"x\u0e44"],"b":{"c":null},"d":true}"#), v(true)]);
    assert_eq!(f::json_encode(&[back, v(256)]).to_string(), r#"{"a":[1,2.5,"xไ"],"b":{"c":null},"d":true}"#);
    assert!(f::json_decode(&[s("{nope")]).is_null());
}

#[test]
fn strings_as_php() {
    assert_eq!(f::explode(&[s(","), s("a,b,,c")]).values().map(|v| v.to_string()).collect::<Vec<_>>(), ["a", "b", "", "c"]);
    assert_eq!(f::implode(&[s(", "), f::explode(&[s(","), s("a,b,c"), v(2)])]).to_string(), "a, b,c");
    assert_eq!(f::implode(&[s("-"), f::explode(&[s(","), s("a,b,c"), v(-1)])]).to_string(), "a-b");
    assert_eq!(f::substr(&[s("abcdef"), v(-3), v(2)]).to_string(), "de");
    assert_eq!(f::substr(&[s("abcdef"), v(1), v(-2)]).to_string(), "bcd");
    assert_eq!(f::mb_substr(&[s("ไผ่ทอง"), v(3)]).to_string(), "ทอง");
    assert_eq!(f::rtrim(&[s("1.500"), s("0")]).to_string(), "1.5");
    assert_eq!(f::trim(&[s("xxhizz"), s("x..z")]).to_string(), "hi");
    assert_eq!(f::trim(&[s("xxhixx"), s("a..x")]).to_string(), "", "h and i are in a..x");
    assert_eq!(f::rawurlencode(&[s("ไผ่ a+b~")]).to_string(), "%E0%B9%84%E0%B8%9C%E0%B9%88%20a%2Bb~");
    assert_eq!(f::urlencode(&[s("a b~")]).to_string(), "a+b%7E");
    assert_eq!(f::http_build_query(&[arr([(Some(s("q")), s("ไผ่ 1")), (Some(s("p")), v(2)), (Some(s("f")), arr([(None, s("a"))]))])]).to_string(), "q=%E0%B9%84%E0%B8%9C%E0%B9%88+1&p=2&f%5B0%5D=a");
    assert_eq!(f::sprintf(&[s("%05.1f|%-4s|%'*6d|%2$s|%%"), v(3.12), s("ab"), v(42)]).to_string(), "003.1|ab  |****42|ab|%");
    assert_eq!(f::sprintf(&[s("%x %X %b %e"), v(42), v(255), v(5), v(1234.5)]).to_string(), "2a FF 101 1.234500e+3");
    assert_eq!(f::sprintf(&[s("%04d"), v(-12)]).to_string(), "-012");
    assert_eq!(f::str_pad(&[s("5"), v(3), s("0"), v(0)]).to_string(), "005");
    assert_eq!(f::str_replace(&[arr([(None, s("a")), (None, s("b"))]), arr([(None, s("1"))]), s("abc")]).to_string(), "1c");
    assert_eq!(f::nl2br(&[s("a\nb\r\nc")]).to_string(), "a<br />\nb<br />\r\nc");
    assert_eq!(f::htmlspecialchars(&[s("<a href='x'>&\"")]).to_string(), "&lt;a href=&#039;x&#039;&gt;&amp;&quot;");
    assert_eq!(f::mb_strimwidth(&[s("Hello World"), v(0), v(10), s("...")]).to_string(), "Hello W...");
    assert_eq!(f::ucfirst(&[s("hello")]).to_string(), "Hello");
    assert!(matches!(f::strpos(&[s("abc"), s("d")]), Value::Bool(false)));
}

#[test]
fn arrays_as_php() {
    let rows = arr([
        (None, arr([(Some(s("id")), v(3)), (Some(s("name")), s("ก"))])),
        (None, arr([(Some(s("id")), v(5)), (Some(s("name")), s("ข"))])),
    ]);
    assert_eq!(f::json_encode(&[f::array_column(&[rows.clone(), s("name"), s("id")]), v(256)]).to_string(), r#"{"3":"ก","5":"ข"}"#);
    assert_eq!(f::array_sum(&[f::array_column(&[rows.clone(), s("id")])]).to_string(), "8");
    let doubled = f::array_map(&[func(|a| a[0].mul(&v(2))), arr([(Some(s("a")), v(1)), (Some(s("b")), v(2))])]).unwrap();
    assert_eq!(f::json_encode(&[doubled]).to_string(), r#"{"a":2,"b":4}"#);
    assert_eq!(f::json_encode(&[f::array_map(&[s("trim"), arr([(None, s(" x "))])]).unwrap()]).to_string(), r#"["x"]"#);
    assert_eq!(f::json_encode(&[f::array_filter(&[arr([(None, v(0)), (None, v(1)), (None, s("")), (None, s("a"))])]).unwrap()]).to_string(), r#"{"1":1,"3":"a"}"#);
    assert_eq!(f::json_encode(&[f::array_merge(&[arr([(Some(v(5)), s("a")), (Some(s("k")), s("b"))]), arr([(Some(v(9)), s("c")), (Some(s("k")), s("d"))])])]).to_string(), r#"{"0":"a","k":"d","1":"c"}"#);
    assert_eq!(f::json_encode(&[f::array_slice(&[arr([(None, s("a")), (None, s("b")), (None, s("c"))]), v(1)])]).to_string(), r#"["b","c"]"#);
    assert_eq!(f::json_encode(&[f::array_reverse(&[arr([(None, s("a")), (Some(s("x")), s("b"))])])]).to_string(), r#"{"x":"b","0":"a"}"#);
    assert!(f::in_array(&[s("1"), arr([(None, v(1))])]).truthy() && !f::in_array(&[s("1"), arr([(None, v(1))]), v(true)]).truthy());
    assert_eq!(f::max(&[v(1), v(5), v(3)]).to_string(), "5");
    assert_eq!(f::min(&[arr([(None, v(4)), (None, v(2))])]).to_string(), "2");
    assert_eq!(f::count(&[rows]).to_string(), "2");
}

#[test]
fn dates_as_php() {
    // 2026-12-13 10:00:00 at +07:00
    let ts = f::strtotime(&[s("2026-12-13 10:00:00")]).int();
    assert_eq!(ts, 1_797_130_800);
    assert_eq!(f::date_text("Y-m-d H:i:s D N jS F y A g", ts, 7 * 3600), "2026-12-13 10:00:00 Sun 7 13th December 26 AM 10");
    assert_eq!(f::date_text("d/m/Y t L z", f::strtotime(&[s("2024-02-29")]).int(), 7 * 3600), "29/02/2024 29 1 59");
    assert_eq!(f::date_text("c", 0, 0), "1970-01-01T00:00:00+00:00");
    assert_eq!(f::date_text("\\Y\\-Y", 0, 0), "Y-1970");
    assert!(matches!(f::strtotime(&[s("next tuesday-ish")]), Value::Bool(false)));
    assert!(f::checkdate(&[v(2), v(29), v(2024)]).truthy() && !f::checkdate(&[v(2), v(29), v(2026)]).truthy());
    for day in [-800_000, -1, 0, 1, 19_000, 2_932_896] {
        let (y, m, d) = f::civil_from_days(day);
        assert_eq!(f::days_from_civil(y, m, d), day);
    }
}

#[test]
fn escape_and_back() {
    for t in ["a & b", "<b>\"it's\"</b>", "&amp;lt;", "ไผ่ &copy; &#x27;", "", "&", "&am"] {
        let e = f::htmlspecialchars(&[v(t)]);
        assert_eq!(f::htmlspecialchars_decode(&[e]).string(), t, "{t}");
    }
    // PHP 8.2: htmlspecialchars_decode("&amp;lt; &#39; &#039; &apos; &copy;") === "&lt; ' ' &apos; &copy;"
    assert_eq!(f::htmlspecialchars_decode(&[v("&amp;lt; &#39; &#039; &apos; &copy;")]).string(), "&lt; ' ' &apos; &copy;");
}

#[test]
fn unset_costs_no_square() {
    // 200,000 items unset one by one, then the rest kept in order with their keys
    let mut a = Array::new();
    for i in 0..200_000 {
        a.push(v(i));
    }
    let started = std::time::Instant::now();
    for i in (0..200_000).step_by(2) {
        assert!(a.remove(&Key::Int(i)).is_some());
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(2), "{:?}", started.elapsed());
    assert_eq!(a.len(), 100_000);
    assert_eq!(a.get(&Key::Int(199_999)).map(Value::int), Some(199_999));
    assert!(a.get(&Key::Int(0)).is_none());
    assert_eq!(a.keys().take(3).cloned().collect::<Vec<_>>(), [Key::Int(1), Key::Int(3), Key::Int(5)]);
    // the next index stays past the largest ever used, as PHP's
    a.push(v("next"));
    assert_eq!(a.get(&Key::Int(200_000)).map(Value::string).as_deref(), Some("next"));
}
