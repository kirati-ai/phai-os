//! A treemap (a panel of class `treemap`): each tile a rectangle as large as its share, laid out
//! squarified (Bruls, Huizing, van Wijk, "Squarified Treemaps", 2000: rows of tiles as near to
//! squares as the place allows), its words on it when they fit, its own tiles inside it under a
//! strip with its name. Made for รากไผ่'s folders (the owner, 2026-12-09: "เพิ่มเมนูที่ขาด"), for
//! any program with parts of a whole: a disk's folders, a budget's lines, a sale's goods.
//!
//! The program fills [`Map`] in `Live::treemaps`; a click is found with [`hit`] (the deepest tile
//! under it). What it bears: tens of thousands of tiles (laid out in one pass after a sort; only
//! the [`MOST`] largest of a level drawn, the rest one tile "อื่นๆ"), tiles of nothing (left out),
//! a place too small for words (colour alone), a level too small for its tiles (not opened).

use crate::{fit, Painter, Rect, Theme};

/// One tile: what it is to the program, its words, how much it is, a second line (its size as
/// words), the tiles inside it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tile {
    pub id: String,
    pub words: String,
    pub value: u64,
    pub more: String,
    pub tiles: Vec<Tile>,
}

impl Tile {
    pub fn new(id: impl Into<String>, words: impl Into<String>, value: u64) -> Tile {
        Tile { id: id.into(), words: words.into(), value, ..Tile::default() }
    }
    pub fn more(mut self, s: impl Into<String>) -> Tile {
        self.more = s.into();
        self
    }
    pub fn tiles(mut self, t: Vec<Tile>) -> Tile {
        self.tiles = t;
        self
    }
}

/// A treemap's tiles and the one chosen (ringed in the accent).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Map {
    pub tiles: Vec<Tile>,
    pub chosen: Option<String>,
}

/// How many tiles of a level are drawn at most; the rest are one.
pub const MOST: usize = 300;
/// The strip with a tile's name over the tiles inside it.
pub const STRIP: i32 = 18;

/// Rectangles for `values` (any order; each place in the order given) filling `r`, each as large
/// as its share, rows of them as near to squares as they can be. Nothing has an empty place.
pub fn layout(values: &[u64], r: Rect) -> Vec<Rect> {
    let mut out = vec![Rect::new(r.x, r.y, 0, 0); values.len()];
    let total: f64 = values.iter().map(|&v| v as f64).sum();
    if total <= 0.0 || r.w <= 0 || r.h <= 0 {
        return out;
    }
    let mut order: Vec<usize> = (0..values.len()).filter(|&i| values[i] > 0).collect();
    order.sort_by(|a, b| values[*b].cmp(&values[*a]));
    let scale = r.w as f64 * r.h as f64 / total;
    let areas: Vec<f64> = order.iter().map(|&i| values[i] as f64 * scale).collect();
    // the place left: x, y, w, h in floats
    let (mut x, mut y, mut w, mut h) = (r.x as f64, r.y as f64, r.w as f64, r.h as f64);
    let mut start = 0;
    while start < areas.len() {
        let side = w.min(h).max(1e-9);
        // the row grows while it makes its worst tile no worse
        let mut end = start + 1;
        let mut sum = areas[start];
        let mut worst_now = worst(&areas[start..end], sum, side);
        while end < areas.len() {
            let s2 = sum + areas[end];
            let w2 = worst(&areas[start..=end], s2, side);
            if w2 > worst_now {
                break;
            }
            sum = s2;
            worst_now = w2;
            end += 1;
        }
        // the row laid along the shorter side, as thick as its area needs
        let thick = if side > 0.0 { sum / side } else { 0.0 };
        let mut at = 0.0;
        for k in start..end {
            let len = if sum > 0.0 { areas[k] / sum * side } else { 0.0 };
            let (fx, fy, fw, fh) = if w >= h { (x, y + at, thick, len) } else { (x + at, y, len, thick) };
            at += len;
            let (x0, y0, x1, y1) = (fx.round() as i32, fy.round() as i32, (fx + fw).round() as i32, (fy + fh).round() as i32);
            out[order[k]] = Rect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
        }
        if w >= h {
            x += thick;
            w -= thick;
        } else {
            y += thick;
            h -= thick;
        }
        start = end;
    }
    out
}

/// The worst (largest) side ratio in a row of `areas` summing to `sum` along a side `side` long.
fn worst(areas: &[f64], sum: f64, side: f64) -> f64 {
    let (mut max, mut min) = (0.0f64, f64::MAX);
    for &a in areas {
        max = max.max(a);
        min = min.min(a);
    }
    if sum <= 0.0 || min <= 0.0 {
        return f64::MAX;
    }
    let (s2, w2) = (sum * sum, side * side);
    (w2 * max / s2).max(s2 / (w2 * min))
}

/// A level's tiles to draw: the [`MOST`] largest, the rest summed into one "อื่นๆ" tile.
fn shown(tiles: &[Tile]) -> std::borrow::Cow<'_, [Tile]> {
    if tiles.len() <= MOST {
        return std::borrow::Cow::Borrowed(tiles);
    }
    let mut v: Vec<&Tile> = tiles.iter().collect();
    v.sort_by(|a, b| b.value.cmp(&a.value));
    let rest: u64 = v[MOST - 1..].iter().map(|t| t.value).sum();
    let mut out: Vec<Tile> = v[..MOST - 1].iter().map(|t| (*t).clone()).collect();
    out.push(Tile::new("", format!("อื่นๆ {} รายการ", v.len() - (MOST - 1)), rest));
    std::borrow::Cow::Owned(out)
}

/// Whether a tile `r` is large enough to show the tiles inside it under its strip.
fn opens(r: Rect, t: &Tile) -> bool {
    !t.tiles.is_empty() && r.w >= 60 && r.h >= STRIP + 30
}

/// The place inside a tile `r` for its own tiles.
fn inside(r: Rect) -> Rect {
    Rect::new(r.x + 2, r.y + STRIP, (r.w - 4).max(0), (r.h - STRIP - 2).max(0))
}

/// Each tile's place, the deepest drawn ones too: (path of indexes, place).
pub fn places(r: Rect, map: &Map) -> Vec<(Vec<usize>, Rect)> {
    let mut out = Vec::new();
    fn walk(tiles: &[Tile], r: Rect, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, Rect)>, depth: usize) {
        let tiles = shown(tiles);
        let rects = layout(&tiles.iter().map(|t| t.value).collect::<Vec<_>>(), r);
        for (i, (t, tr)) in tiles.iter().zip(rects).enumerate() {
            if tr.w <= 0 || tr.h <= 0 {
                continue;
            }
            path.push(i);
            out.push((path.clone(), tr));
            if depth < 2 && opens(tr, t) {
                walk(&t.tiles, inside(tr), path, out, depth + 1);
            }
            path.pop();
        }
    }
    walk(&map.tiles, r, &mut Vec::new(), &mut out, 0);
    out
}

/// The id of the deepest tile at (x, y) in the map's place `r` (the "อื่นๆ" tile has none).
pub fn hit(r: Rect, map: &Map, x: i32, y: i32) -> Option<String> {
    if !r.contains(x, y) {
        return None;
    }
    let found = places(r, map).into_iter().filter(|(_, tr)| tr.contains(x, y)).max_by_key(|(p, _)| p.len())?;
    let mut tiles = std::borrow::Cow::Borrowed(&map.tiles[..]);
    let mut tile = None;
    for &i in &found.0 {
        let t = shown(&tiles)[i].clone();
        tiles = std::borrow::Cow::Owned(t.tiles.clone());
        tile = Some(t);
    }
    tile.map(|t| t.id).filter(|id| !id.is_empty())
}

/// The colours tiles take, one a tile of the first level (its own tiles a shade of it): soft on
/// a light theme, deeper on a dark one.
fn hue(k: usize, light: bool) -> (u8, u8, u8) {
    const LIGHT: [(u8, u8, u8); 8] = [(167, 214, 196), (174, 203, 235), (243, 214, 160), (238, 186, 186), (204, 190, 232), (180, 222, 226), (226, 206, 186), (206, 222, 170)];
    const DARK: [(u8, u8, u8); 8] = [(30, 110, 84), (38, 86, 140), (140, 104, 34), (138, 56, 62), (92, 70, 140), (30, 110, 120), (112, 86, 60), (80, 110, 44)];
    if light {
        LIGHT[k % LIGHT.len()]
    } else {
        DARK[k % DARK.len()]
    }
}

fn shade(c: (u8, u8, u8), k: f32) -> (u8, u8, u8) {
    let f = |v: u8| (v as f32 * k).clamp(0.0, 255.0) as u8;
    (f(c.0), f(c.1), f(c.2))
}

/// Whether the theme's words are dark (a light theme).
fn light_theme(t: &Theme) -> bool {
    (t.text.0 as u32 + t.text.1 as u32 + t.text.2 as u32) < 3 * 128
}

/// Draws the map in `r`.
pub fn draw(p: &mut dyn Painter, r: Rect, map: &Map, t: &Theme) {
    let light = light_theme(t);
    let ink = if light { (32, 40, 36) } else { (236, 244, 240) };
    let dim = if light { (70, 80, 76) } else { (200, 214, 208) };
    fn walk(p: &mut dyn Painter, tiles: &[Tile], r: Rect, depth: usize, colour: Option<(u8, u8, u8)>, light: bool, ink: (u8, u8, u8), dim: (u8, u8, u8), chosen: Option<&str>, t: &Theme) {
        let tiles = shown(tiles);
        let rects = layout(&tiles.iter().map(|x| x.value).collect::<Vec<_>>(), r);
        for (i, (tile, tr)) in tiles.iter().zip(rects).enumerate() {
            if tr.w <= 1 || tr.h <= 1 {
                continue;
            }
            let base = colour.unwrap_or_else(|| hue(i, light));
            let c = if depth == 0 { base } else { shade(base, if light { 0.94 - 0.04 * (i % 3) as f32 } else { 1.12 + 0.06 * (i % 3) as f32 }) };
            let body = Rect::new(tr.x, tr.y, (tr.w - 1).max(1), (tr.h - 1).max(1));
            p.round(body, 2.0, &mut |_, _, _| crate::rgba(c.0, c.1, c.2, 255));
            let open = depth < 2 && opens(tr, tile);
            if open {
                if tr.w >= 40 {
                    let s = fit(p, &format!("{}  {}", tile.words, tile.more), 11.0, false, (tr.w - 8) as f32);
                    p.text(&s, 11.0, tr.x + 4, tr.y + 13, ink, false);
                }
                walk(p, &tile.tiles, inside(tr), depth + 1, Some(base), light, ink, dim, chosen, t);
            } else if tr.w >= 44 && tr.h >= 20 {
                let s = fit(p, &tile.words, 12.0, false, (tr.w - 8) as f32);
                p.text(&s, 12.0, tr.x + 4, tr.y + 15, ink, false);
                if tr.h >= 36 && !tile.more.is_empty() {
                    let s = fit(p, &tile.more, 11.0, false, (tr.w - 8) as f32);
                    p.text(&s, 11.0, tr.x + 4, tr.y + 30, dim, false);
                }
            }
            if chosen.is_some_and(|id| !id.is_empty() && id == tile.id) {
                let a = t.accent;
                p.round(body, 2.0, &mut |_, _, d| if d > -2.5 { crate::rgba(a.0, a.1, a.2, 255) } else { 0 });
            }
        }
    }
    if map.tiles.iter().all(|x| x.value == 0) {
        let s = fit(p, "ไม่มีอะไรให้แสดง", 13.0, false, r.w as f32);
        p.text(&s, 13.0, r.x + 8, r.y + 22, t.dim, false);
        return;
    }
    walk(p, &map.tiles, r, 0, None, light, ink, dim, map.chosen.as_deref(), t);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(r: &Rect) -> i64 {
        r.w as i64 * r.h as i64
    }

    /// The paper's own example (6, 6, 4, 3, 2, 2, 1 in a 6 x 4 place): every tile its share, the
    /// place filled with no overlap, the tiles near squares; the order given kept.
    #[test]
    fn squarified_as_the_paper_lays_it_out() {
        let v = [6u64, 6, 4, 3, 2, 2, 1];
        let r = Rect::new(0, 0, 600, 400);
        let rects = layout(&v, r);
        let total: i64 = rects.iter().map(area).sum();
        assert!((total - 240_000).abs() < 2_000, "the place filled: {total}");
        for (a, b) in [(0, 1), (2, 3), (0, 6)] {
            assert!(area(&rects[a]) > area(&rects[b]) || v[a] == v[b], "{a} larger than {b}");
        }
        for (i, x) in rects.iter().enumerate() {
            let share = v[i] as f64 / 24.0 * 240_000.0;
            assert!((area(x) as f64 - share).abs() / share < 0.06, "tile {i}: {} for {share}", area(x));
            let ratio = x.w.max(x.h) as f64 / x.w.min(x.h).max(1) as f64;
            assert!(ratio < 4.0, "tile {i} near a square: {x:?}");
            for (j, y) in rects.iter().enumerate().skip(i + 1) {
                let over = x.x < y.right() && y.x < x.right() && x.y < y.bottom() && y.y < x.bottom();
                assert!(!over, "{i} and {j} overlap: {x:?} {y:?}");
            }
        }
    }

    /// What if: nothing, zeros, one, a place of nothing, a hundred thousand tiles.
    #[test]
    fn what_if_odd_values() {
        assert!(layout(&[], Rect::new(0, 0, 10, 10)).is_empty());
        assert!(layout(&[0, 0], Rect::new(0, 0, 10, 10)).iter().all(|r| r.w == 0));
        let one = layout(&[0, 5, 0], Rect::new(3, 4, 100, 50));
        assert_eq!(one[1], Rect::new(3, 4, 100, 50), "one: the whole place");
        assert_eq!(one[0].w * one[0].h, 0);
        assert!(layout(&[5, 3], Rect::new(0, 0, 0, 40)).iter().all(|r| r.w == 0));
        let many: Vec<u64> = (1..=100_000).collect();
        let t = std::time::Instant::now();
        let rects = layout(&many, Rect::new(0, 0, 1200, 800));
        assert_eq!(rects.len(), 100_000);
        assert!(t.elapsed().as_millis() < 1500, "{:?}", t.elapsed());
        // a map of so many: only MOST drawn, the rest one tile, no id
        let map = Map { tiles: (0..5000).map(|i| Tile::new(format!("t{i}"), format!("ก{i}"), 1 + i as u64)).collect(), chosen: None };
        let pl = places(Rect::new(0, 0, 1200, 800), &map);
        assert!(pl.len() <= MOST, "{}", pl.len());
    }

    /// A click finds the deepest tile; a tile's own tiles sit under its strip; the chosen one is
    /// ringed; drawing on a light and a dark theme does not panic.
    #[test]
    fn a_click_finds_the_deepest_tile() {
        let map = Map {
            tiles: vec![
                Tile::new("big", "big", 80).more("80 GB").tiles(vec![Tile::new("big/a", "a", 60), Tile::new("big/b", "b", 20)]),
                Tile::new("small", "small", 20).more("20 GB"),
            ],
            chosen: Some("big/b".into()),
        };
        let r = Rect::new(10, 10, 500, 300);
        let pl = places(r, &map);
        let big = pl.iter().find(|(p, _)| p == &vec![0]).unwrap().1;
        let a = pl.iter().find(|(p, _)| p == &vec![0, 0]).unwrap().1;
        assert!(a.y >= big.y + STRIP, "under the strip");
        assert_eq!(hit(r, &map, a.x + 3, a.y + 3).as_deref(), Some("big/a"));
        assert_eq!(hit(r, &map, big.x + 3, big.y + 3).as_deref(), Some("big"), "the strip is the tile's own");
        let small = pl.iter().find(|(p, _)| p == &vec![1]).unwrap().1;
        assert_eq!(hit(r, &map, small.x + 5, small.y + 5).as_deref(), Some("small"));
        assert_eq!(hit(r, &map, 0, 0), None);
        struct Count(usize, usize);
        impl Painter for Count {
            fn fill(&mut self, _: Rect, _: u32) {}
            fn round(&mut self, _: Rect, _: f32, _: &mut dyn FnMut(i32, i32, f32) -> u32) {
                self.0 += 1;
            }
            fn glass(&mut self, _: Rect, _: f32, _: f32, _: f32) {}
            fn text(&mut self, _: &str, _: f32, _: i32, _: i32, _: crate::Rgb, _: bool) -> f32 {
                self.1 += 1;
                10.0
            }
            fn width(&mut self, s: &str, size: f32, _: bool) -> f32 {
                s.chars().count() as f32 * size * 0.5
            }
            fn icon(&mut self, _: &str, _: i32, _: i32, _: crate::Rgb) {}
        }
        for th in [Theme::LIGHT, Theme::DARK, Theme::PHAI] {
            let mut p = Count(0, 0);
            draw(&mut p, r, &map, &th);
            assert_eq!(p.0, 5, "four tiles and the ring");
            assert!(p.1 >= 3, "words where they fit");
        }
        let mut p = Count(0, 0);
        draw(&mut p, r, &Map::default(), &Theme::LIGHT);
        assert_eq!((p.0, p.1), (0, 1), "nothing: it says so");
    }
}
