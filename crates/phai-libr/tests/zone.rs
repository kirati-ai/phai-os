//! `zone.rs` with Alpine's own zone files and what its `date` said (phai-sys's tests/tz), beside phai-sys's rules, and with 300,000 broken
//! files and rules (PHAI_FUZZ_ROUNDS).
#![allow(dead_code)]
#[path = "../src/zone.rs"]
mod zone;
use zone::*;

fn dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-sys/tests/tz")
}
#[test]
fn zones_agree_with_date() {
    let mut n = 0;
    for l in std::fs::read_to_string(dir().join("expected.txt")).unwrap().lines() {
        let v: Vec<&str> = l.split(' ').collect();
        let file = std::fs::read(dir().join(v[0].replace('/', "_"))).unwrap();
        let z = v[2];
        let want = (if &z[..1] == "-" { -1 } else { 1 }) * (z[1..3].parse::<i32>().unwrap() * 3600 + z[3..5].parse::<i32>().unwrap() * 60);
        assert_eq!(at(&file, v[1].parse().unwrap()).unwrap().offset, want, "{l}");
        n += 1;
    }
    assert_eq!(n, 48);
}
fn o(r: &str, t: i64) -> Option<i32> {
    rule(r.as_bytes(), t).map(|z| z.offset)
}
#[test]
fn rules() {
    let uk = "GMT0BST,M3.5.0/1,M10.5.0";
    assert_eq!([1711846799, 1711846800, 1729990799, 1729990800].map(|t| o(uk, t)), [Some(0), Some(3600), Some(3600), Some(0)]);
    // the southern half: summer goes over the new year
    let syd = "AEST-10AEDT,M10.1.0,M4.1.0/3";
    assert_eq!([1735689600, 1751328000].map(|t| o(syd, t)), [Some(39600), Some(36000)]);
    assert_eq!([1690000000, 1700000000].map(|t| o("EST5EDT", t)), [Some(-14400), Some(-18000)]);
    assert_eq!((o("JST-9", 0), o("<+07>-7", 0), o("<+0530>-5:30", 0)), (Some(32400), Some(25200), Some(19800)));
    // Jn never counts 29 February, n does
    assert_eq!(["AAA0BBB,J60/0,J61/0", "AAA0BBB,60/0,61/0"].map(|r| o(r, 1709251200)), [Some(3600), Some(3600)]); // 2024-03-01
    for bad in ["", "X", "GMT", "GMT0BST,M13.1.0,M1.1.0", "ABC-999", "Asia/Bangkok", "GMT0BST,M3.5.0", "GMT0BST,M3.5.0,M10.5.0x", "<+07-7"] {
        assert_eq!(o(bad, 0), None, "{bad:?}");
    }
    let z = rule(b"<+07>-7", 0).unwrap();
    assert_eq!((z.name, z.ended, z.daylight), (&b"+07"[..], false, false));
}
#[test]
fn days_and_dates() {
    assert_eq!((days(1970, 1, 1), days(2000, 3, 1), civil(0), civil(-1)), (0, 11017, Some((1970, 1, 1)), Some((1969, 12, 31))));
    for d in (-800_000..800_000).step_by(7).chain([790_000_000_000 - 1, -790_000_000_000]) {
        let (y, m, dd) = civil(d).unwrap();
        assert_eq!(days(y, m, dd), d);
    }
    assert_eq!((civil(i64::MAX), civil(i64::MIN)), (None, None));
}
#[test]
fn fuzz() {
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(300_000);
    let ny = std::fs::read(dir().join("America_New_York")).unwrap();
    for k in 0..ny.len() {
        let _ = at(&ny[..k], 1_800_000_000);
    }
    let mut x = 77u64;
    let mut dice = |n: usize| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 9) as usize % n };
    let times = [0, i64::MAX, i64::MIN, 1_700_000_000, -5_000_000_000, 4_000_000_000];
    let mut read = 0;
    for i in 0..rounds {
        let mut m = if i % 3 == 0 { ny.clone() } else { b"GMT0BST-1:30:15,M3.5.0/-1,J300/25".to_vec() };
        for _ in 0..1 + dice(4) {
            let (at, head) = (dice(m.len()), dice(2) == 0);
            let at = if head { at.min(at % 48) } else { at };
            m[at] = if dice(2) == 0 { dice(256) as u8 } else { b"0123456789<>,.:-+/MJ\n"[dice(21)] };
        }
        let t = times[dice(6)];
        read += (at(&m, t).is_some() || rule(&m, t).is_some()) as usize;
    }
    assert!(read > rounds / 20, "{read}");
}
