//! Colours: the screen's two visuals are true colour, so a pixel is its colour and nothing is
//! allotted; and the names of colours, X.Org's list (`rgb.txt`, its notice in NOTICE).

use std::collections::HashMap;
use std::sync::OnceLock;

const LIST: &str = include_str!("rgb.txt");

fn names() -> &'static HashMap<String, u32> {
    static N: OnceLock<HashMap<String, u32>> = OnceLock::new();
    N.get_or_init(|| {
        let mut m = HashMap::new();
        for l in LIST.lines() {
            let mut it = l.split_whitespace();
            let mut n = || it.next().and_then(|v| v.parse::<u32>().ok());
            let (Some(r), Some(g), Some(b)) = (n(), n(), n()) else { continue };
            m.insert(it.collect::<String>().to_ascii_lowercase(), r << 16 | g << 8 | b);
        }
        m
    })
}

/// A colour by its name (spaces and case not minded), 0xRRGGBB.
pub fn named(n: &[u8]) -> Option<u32> {
    let n: String = String::from_utf8_lossy(n).split_whitespace().collect::<String>().to_ascii_lowercase();
    names().get(&n).copied()
}

/// 8 bits a channel from the protocol's 16.
pub fn pixel(r: u16, g: u16, b: u16) -> u32 {
    (r as u32 >> 8) << 16 | (g as u32 >> 8) << 8 | b as u32 >> 8
}

/// A pixel's channels as the protocol says them (0..65535).
pub fn wide(p: u32) -> [u16; 3] {
    [16, 8, 0].map(|s| (p >> s & 0xff) as u16 * 257)
}

#[test]
fn the_names() {
    assert_eq!((named(b"Dark Slate Gray"), named(b"DodgerBlue3"), named(b"no such")), (Some(0x2f4f4f), Some(0x1874cd), None));
    assert_eq!((pixel(0xffff, 0x8000, 0), wide(0xff8000)), (0xff8000, [65535, 0x8080, 0]));
}
