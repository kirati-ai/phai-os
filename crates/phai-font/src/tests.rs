use crate::raster::rasterize;
use crate::shape::{caret_stops, layout, shape_run, Words};
use crate::{u16be, Cmd, Font};

fn noto() -> Font {
    Font::parse(include_bytes!("../../../assets/fonts/NotoSansThai-Regular.ttf").to_vec()).unwrap()
}

#[test]
fn reads_noto_sans_thai() {
    let f = noto();
    assert_eq!(f.units_per_em, 1000);
    assert!(f.name(4).unwrap().contains("Noto Sans Thai"), "{:?}", f.name(4));
    let ko = f.glyph('ก');
    assert_ne!(ko, 0);
    assert!(f.advance(ko) > 300 && f.advance(ko) < 900, "{}", f.advance(ko));
    let o = f.outline(ko);
    assert!(matches!(o[0], Cmd::Move(..)) && o.contains(&Cmd::Close));
    assert_eq!(f.glyph('\u{10FFFF}'), 0);
    assert!(f.table(b"GPOS").is_some() && f.table(b"GSUB").is_some() && f.table(b"GDEF").is_some());
}

/// A square of 10 x 10 pixels: every pixel inside full, the edges half when on half pixels.
#[test]
fn coverage_is_area() {
    let sq = [Cmd::Move(0.0, 0.0), Cmd::Line(10.0, 0.0), Cmd::Line(10.0, 10.0), Cmd::Line(0.0, 10.0), Cmd::Close];
    let b = rasterize(&sq, 1.0, 0.0);
    assert_eq!((b.w, b.h), (10, 10));
    assert!(b.cov.iter().all(|&c| c == 255));
    let b = rasterize(&sq, 1.0, 0.5);
    assert_eq!(b.w, 11);
    assert_eq!(b.cov[0], 128, "half a pixel");
    assert_eq!(b.cov[5], 255);
    // either direction fills the same (non-zero), and a triangle's area is right
    let tri = [Cmd::Move(0.0, 0.0), Cmd::Line(0.0, 20.0), Cmd::Line(20.0, 0.0), Cmd::Close];
    let b = rasterize(&tri, 1.0, 0.0);
    let area: f32 = b.cov.iter().map(|&c| c as f32 / 255.0).sum();
    assert!((area - 200.0).abs() < 1.0, "{area}");
    // a curve: a quarter disc of radius 40 made of one quadratic is close to its area
    let q = [Cmd::Move(0.0, 0.0), Cmd::Line(40.0, 0.0), Cmd::Quad(40.0, 40.0, 0.0, 40.0), Cmd::Close];
    let b = rasterize(&q, 1.0, 0.0);
    let area: f32 = b.cov.iter().map(|&c| c as f32 / 255.0).sum();
    // the triangle (800) and the parabola's segment over its chord (2/3 of 800)
    // lines a tenth of a pixel inside the curve lose a little (under 1%)
    assert!((area - 4000.0 / 3.0).abs() < 10.0, "{area}");
}

#[test]
fn a_glyph_draws() {
    let f = noto();
    let g = f.glyph('ก');
    let b = rasterize(&f.outline(g), 32.0 / 1000.0, 0.0);
    assert!(b.w > 10 && b.h > 10 && b.top < 0, "{} {} {}", b.w, b.h, b.top);
    let ink = b.cov.iter().filter(|&&c| c > 128).count();
    assert!(ink > 40 && ink < b.w * b.h / 2, "{ink}");
}

fn glyphs(f: &Font, s: &str) -> Vec<(u16, i32, i32, Option<usize>)> {
    let mut x = 0;
    let mut origin = vec![];
    shape_run(f, s, 0)
        .into_iter()
        .map(|(g, p)| {
            let (ox, oy) = match p.attach {
                Some((j, dx, dy)) => (origin[j] as i32 + dx, dy + p.y_off),
                None => (x + p.x_off, p.y_off),
            };
            let o: Vec<i32> = vec![ox];
            origin.push(o[0]);
            x += p.x_adv;
            (g.id, ox, oy, p.attach.map(|a| a.0))
        })
        .collect()
}

/// The ink of a placed glyph, in font units: (xmin, ymin, xmax, ymax).
fn ink(f: &Font, g: (u16, i32, i32, Option<usize>)) -> (f32, f32, f32, f32) {
    let mut b = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for c in f.outline(g.0) {
        if let Cmd::Move(x, y) | Cmd::Line(x, y) | Cmd::Quad(_, _, x, y) = c {
            let (x, y) = (x + g.1 as f32, y + g.2 as f32);
            b = (b.0.min(x), b.1.min(y), b.2.max(x), b.3.max(y));
        }
    }
    b
}

/// A tone mark over an upper vowel sits above it, higher than over the letter alone (Noto picks
/// the lower tone mark when nothing is above: GSUB; and hangs marks on anchors: GPOS).
#[test]
fn tone_mark_above_a_vowel() {
    let f = noto();
    let alone = glyphs(&f, "ท่");
    let stacked = glyphs(&f, "ที่");
    assert_eq!(alone.len(), 2);
    assert_eq!(stacked.len(), 3);
    assert_eq!(stacked[1].3, Some(0), "the vowel on the letter: {stacked:?}");
    assert_eq!(stacked[2].3, Some(1), "the tone mark on the vowel: {stacked:?}");
    let (t1, v, t2) = (ink(&f, alone[1]), ink(&f, stacked[1]), ink(&f, stacked[2]));
    assert!(t2.1 >= v.3 - 10.0, "tone above vowel: {t2:?} {v:?}");
    assert!(t2.1 > t1.1 + 100.0, "higher than alone: {t2:?} {t1:?}");
    // over the letter: the mark's ink lies over the letter's right half, above it
    let base = ink(&f, alone[0]);
    assert!(t1.0 > base.0 && t1.2 <= base.2 + 30.0 && t1.1 > base.3 - 30.0, "{t1:?} {base:?}");
}

/// SARA AM: NIKHAHIT before the tone mark, SARA AA after: น้ำ = น ํ ้ า; the tone mark above the
/// NIKHAHIT.
#[test]
fn sara_am() {
    let f = noto();
    let g = glyphs(&f, "น้ำ");
    assert_eq!(g.len(), 4);
    assert_eq!((g[0].0, g[1].0, g[3].0), (f.glyph('น'), f.glyph('\u{0E4D}'), f.glyph('\u{0E32}')), "{g:?}");
    assert_eq!(g[2].3, Some(1), "{g:?}");
    let (n, t) = (ink(&f, g[1]), ink(&f, g[2]));
    assert!(t.1 >= n.3 - 10.0, "{t:?} over {n:?}");
}

/// A tall letter (ป) takes its upper vowel clear of its stem, further left than on ก.
#[test]
fn tall_letters_move_marks_left() {
    let f = noto();
    let ko = glyphs(&f, "กิ");
    let po = glyphs(&f, "ปิ");
    let right = |g: &Vec<(u16, i32, i32, Option<usize>)>| ink(&f, g[1]).2 - ink(&f, g[0]).2;
    assert!(right(&po) < right(&ko) - 50.0, "{} {}", right(&po), right(&ko));
}

/// Letters with a tail below lose it over a lower vowel (ccmp in GSUB): ญ before ุ.
#[test]
fn tails_go_under_lower_vowels() {
    let f = noto();
    let plain = glyphs(&f, "ญ");
    let with = glyphs(&f, "ญุ");
    assert_ne!(plain[0].0, with[0].0, "a tail-less ญ: {with:?}");
}

#[test]
fn caret_steps_over_whole_letters() {
    let s = "ที่นี่";
    let stops = caret_stops(s);
    assert_eq!(stops, vec![0, "ที่".len(), s.len()]);
    assert_eq!(caret_stops("น้ำ"), vec![0, "น้".len(), "น้ำ".len()]);
}

#[test]
fn thai_words_break() {
    let w = Words::default();
    let s = "ระบบติดตั้งเสร็จแล้ว";
    let cut: Vec<&str> = {
        let mut v = vec![];
        let mut a = 0;
        for b in w.breaks(s).into_iter().chain([s.len()]) {
            v.push(&s[a..b]);
            a = b;
        }
        v
    };
    assert_eq!(cut, vec!["ระบบ", "ติดตั้ง", "เสร็จ", "แล้ว"]);
    // an unknown word stays whole between known ones, and spaces break
    let s = "ไผ่ฮึกเหิมมาก hello world";
    let b = w.breaks(s);
    assert!(b.contains(&"ไผ่".len()) && b.contains(&"ไผ่ฮึกเหิม".len()), "{b:?}");
    assert!(!b.contains(&"ไผ่ฮึก".len()));
    assert!(b.contains(&"ไผ่ฮึกเหิมมาก hello ".len()));
}

/// Everyday sentences break between their words (the dictionary of 2026-12-03, about 880 words).
#[test]
fn everyday_sentences_break_between_words() {
    let w = Words::default();
    let cut = |s: &str| -> Vec<String> {
        let mut v = vec![];
        let mut a = 0;
        for b in w.breaks(s).into_iter().chain([s.len()]) {
            v.push(s[a..b].to_string());
            a = b;
        }
        v
    };
    for (s, want) in [
        ("วันนี้อากาศดีมาก", vec!["วันนี้", "อากาศ", "ดี", "มาก"]),
        ("ผมไปทำงานที่บริษัททุกวัน", vec!["ผม", "ไป", "ทำงาน", "ที่", "บริษัท", "ทุก", "วัน"]),
        ("กรุณาใส่รหัสผ่านอีกครั้ง", vec!["กรุณา", "ใส่", "รหัสผ่าน", "อีก", "ครั้ง"]),
        ("สำรองข้อมูลเสร็จแล้วครับ", vec!["สำรองข้อมูล", "เสร็จ", "แล้ว", "ครับ"]),
        ("เปิดไฟล์จากแฟลชไดรฟ์", vec!["เปิด", "ไฟล์", "จาก", "แฟลชไดรฟ์"]),
    ] {
        assert_eq!(cut(s), want, "{s}");
    }
}

#[test]
fn layout_places_a_line() {
    let f = noto();
    let (g, w) = layout(&[&f], "สวัสดีไผ่", 20.0);
    assert!(w > 50.0 && w < 120.0, "{w}");
    // marks come back at their letter's cluster, and x never runs backwards for bases
    assert_eq!(g.first().map(|p| p.cluster), Some(0));
    let mut last = -1.0;
    let s = "สวัสดีไผ่";
    for p in g.iter().filter(|p| !crate::shape::is_thai_mark(s[p.cluster..].chars().next().unwrap())) {
        assert!(p.x >= last);
        last = p.x;
    }
}


/// A collection of one font made from Noto Sans Thai (a `ttcf` header before it, its tables'
/// offsets moved by the header's 16 bytes): font 0 reads as the file alone, font 1 is not there.
#[test]
fn a_font_of_a_collection() {
    let one = noto().data().to_vec();
    let mut ttc = b"ttcf".to_vec();
    ttc.extend_from_slice(&[0, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 16]);
    ttc.extend_from_slice(&one);
    let n = u16::from_be_bytes([one[4], one[5]]) as usize;
    for i in 0..n {
        let at = 16 + 12 + i * 16 + 8;
        let off = u32::from_be_bytes([ttc[at], ttc[at + 1], ttc[at + 2], ttc[at + 3]]) + 16;
        ttc[at..at + 4].copy_from_slice(&off.to_be_bytes());
    }
    let a = Font::parse_index(ttc.clone(), 0).expect("font 0 of the collection");
    let b = noto();
    assert_eq!((a.glyph('ก'), a.advance(a.glyph('ก'))), (b.glyph('ก'), b.advance(b.glyph('ก'))));
    assert!(Font::parse_index(ttc, 1).is_err(), "no font 1");
    assert!(Font::parse_index(one, 1).is_err(), "a file of one font has no font 1");
}

/// A line's room as Word sets it: Noto Sans Thai says USE_TYPO_METRICS (its typographic metrics,
/// 1061 + 450 + 0 of 1000); a font that does not falls back to Windows' metrics and GDI's external
/// leading (a copy of the font with the bit cleared, its Windows ascent raised and hhea's gap set).
#[test]
fn line_metrics_are_word_s() {
    let f = noto();
    let m = f.line_metrics();
    assert_eq!((m.ascent, m.descent, m.gap), (1.061, 0.45, 0.0));
    assert!((m.height() - 1.511).abs() < 1e-6);
    assert_eq!((f.weight(), f.italic()), (400, false));
    // the same font with fsSelection bit 7 off, usWinAscent 1200, hhea's line gap 300
    let mut d = f.data().to_vec();
    let n = u16::from_be_bytes([d[4], d[5]]) as usize;
    let at = |d: &[u8], tag: &[u8; 4]| -> usize {
        (0..n).map(|i| 12 + i * 16).find(|&r| &d[r..r + 4] == tag).map(|r| u32::from_be_bytes([d[r + 8], d[r + 9], d[r + 10], d[r + 11]]) as usize).unwrap()
    };
    let (os2, hhea) = (at(&d, b"OS/2"), at(&d, b"hhea"));
    d[os2 + 62] &= 0xFF;
    d[os2 + 63] &= !0x80;
    d[os2 + 74..os2 + 76].copy_from_slice(&1200u16.to_be_bytes());
    d[hhea + 8..hhea + 10].copy_from_slice(&300i16.to_be_bytes());
    let g = Font::parse(d).unwrap();
    let m = g.line_metrics();
    // Windows' 1200 + 450; GDI's external leading: hhea's gap 300 less (1650 - 1511) = 161
    assert_eq!((m.ascent, m.descent), (1.2, 0.45));
    assert!((m.gap - 0.161).abs() < 1e-6, "{}", m.gap);
}

/// A made-up italic leans the outline right by tan 12 degrees for each unit up; a made-up bold
/// spreads the coverage right and keeps its place.
#[test]
fn made_up_italic_and_bold() {
    use crate::shape::{embolden, oblique, OBLIQUE};
    let sq = [Cmd::Move(0.0, 0.0), Cmd::Line(10.0, 0.0), Cmd::Line(10.0, 10.0), Cmd::Line(0.0, 10.0), Cmd::Close];
    let o = oblique(&sq);
    assert_eq!(o[0], Cmd::Move(0.0, 0.0));
    assert_eq!(o[2], Cmd::Line(10.0 + 10.0 * OBLIQUE, 10.0));
    let b = rasterize(&sq, 1.0, 0.0);
    let heavy = embolden(&b, 1.5);
    assert_eq!((heavy.w, heavy.h, heavy.left, heavy.top), (12, 10, b.left, b.top));
    let ink = |b: &crate::raster::Bitmap| b.cov.iter().map(|&c| c as u32).sum::<u32>();
    assert!(ink(&heavy) > ink(&b) + 10 * 255, "{} {}", ink(&heavy), ink(&b));
    assert_eq!(ink(&embolden(&b, 0.0)), ink(&b));
    assert_eq!(embolden(&b, 100.0).w, b.w + 9, "at most 8 pixels");
    // drawn through the cache: the leaned glyph is wider than the upright one
    let f = noto();
    let (glyphs, _) = layout(&[&f], "l", 40.0);
    let mut cache = crate::shape::Cache::default();
    let up = cache.glyph(&[&f], &glyphs[0], 40.0).0.w;
    let lean = cache.glyph_styled(&[&f], &glyphs[0], 40.0, true, false).0.w;
    assert!(lean > up + 4, "{lean} {up}");
}

/// A GPOS lookup of extension subtables (type 9) whose real subtables are pair tables: each of
/// them is followed, not only the first (Cambria's kerning is three; Word kerns with all).
#[test]
fn every_extension_subtable_is_followed() {
    fn pair(first: u16, second: u16, adv: i16) -> Vec<u8> {
        let mut p = Vec::new();
        for v in [1u16, 18, 4, 0, 1, 12] {
            p.extend(v.to_be_bytes()); // format 1, coverage at 18, x advance of the first, one set at 12
        }
        p.extend(1u16.to_be_bytes());
        p.extend(second.to_be_bytes());
        p.extend(adv.to_be_bytes());
        for v in [1u16, 1, first] {
            p.extend(v.to_be_bytes()); // coverage format 1 of one glyph
        }
        p
    }
    let (p1, p2) = (pair(1, 2, -50), pair(3, 4, -70));
    let mut t = Vec::new();
    for v in [1u16, 0, 0, 0, 10] {
        t.extend(v.to_be_bytes()); // version 1.0, no scripts or features, lookups at 10
    }
    t.extend([0, 1, 0, 4]); // one lookup at 4 from the list
    for v in [9u16, 0, 2, 10, 18] {
        t.extend(v.to_be_bytes()); // extension, no flags, two subtables
    }
    let ext = |to: u32| [1u16.to_be_bytes().as_slice(), 2u16.to_be_bytes().as_slice(), to.to_be_bytes().as_slice()].concat();
    t.extend(ext(16));
    t.extend(ext(8 + p1.len() as u32));
    t.extend(&p1);
    t.extend(&p2);
    // read when asked, and read once with each subtable's digest (`lookup_infos`): the same pairs
    let infos = crate::ot::lookup_infos(&t, true);
    assert!(infos[0].is_some());
    for gpos in [crate::ot::Table::new(&t, &[], true), crate::ot::Table::new(&t, &[], true).with_lookups(&infos)] {
        for (a, b, want) in [(1, 2, -50), (3, 4, -70), (1, 4, 0), (3, 2, 0)] {
            let buf = [crate::ot::Info { id: a, cluster: 0, class: 1, ..Default::default() }, crate::ot::Info { id: b, cluster: 1, class: 1, ..Default::default() }];
            let mut pos = vec![crate::ot::Pos::default(); 2];
            gpos.position(0, &buf, &mut pos);
            assert_eq!(pos[0].x_adv, want, "{a} then {b}");
        }
    }
}

/// After a pair applies, the lookup goes on at its second glyph, or past it when the pair moved that
/// glyph too (HarfBuzz's PairPos: a second glyph moved is not the first of another pair). Glyphs 1, 2,
/// 3: pairs (1,2) and (2,3); the first moving both glyphs (value formats 4 and 4), the second only its
/// first.
#[test]
fn a_pair_that_moves_its_second_glyph_is_not_followed_by_one_starting_there() {
    // a PairPos format 1 of `pairs` (first, second, first's x advance, second's x advance), value
    // formats `vf1`, `vf2` (4: x advance, 0: none)
    fn pair_table(vf1: u16, vf2: u16, pairs: &[(u16, u16, i16, i16)]) -> Vec<u8> {
        let mut firsts: Vec<u16> = pairs.iter().map(|p| p.0).collect();
        firsts.dedup();
        let sets: Vec<Vec<u8>> = firsts
            .iter()
            .map(|&f| {
                let mine: Vec<_> = pairs.iter().filter(|p| p.0 == f).collect();
                let mut v = (mine.len() as u16).to_be_bytes().to_vec();
                for p in mine {
                    v.extend(p.1.to_be_bytes());
                    if vf1 != 0 {
                        v.extend(p.2.to_be_bytes());
                    }
                    if vf2 != 0 {
                        v.extend(p.3.to_be_bytes());
                    }
                }
                v
            })
            .collect();
        let head = 10 + 2 * firsts.len();
        let cov_at = head + sets.iter().map(|s| s.len()).sum::<usize>();
        let mut t = Vec::new();
        for v in [1u16, cov_at as u16, vf1, vf2, firsts.len() as u16] {
            t.extend(v.to_be_bytes());
        }
        let mut at = head;
        for s in &sets {
            t.extend((at as u16).to_be_bytes());
            at += s.len();
        }
        for s in &sets {
            t.extend(s);
        }
        for v in [1u16, firsts.len() as u16] {
            t.extend(v.to_be_bytes());
        }
        for f in &firsts {
            t.extend(f.to_be_bytes());
        }
        t
    }
    // one lookup of kind 2 with this one subtable
    fn gpos(sub: &[u8]) -> Vec<u8> {
        let mut t = Vec::new();
        for v in [1u16, 0, 0, 0, 10, 1, 4, 2, 0, 1, 8] {
            t.extend(v.to_be_bytes());
        }
        t.extend(sub);
        t
    }
    for (vf2, want) in [(4u16, [-50, -10, 0]), (0, [-50, -70, 0])] {
        let t = gpos(&pair_table(4, vf2, &[(1, 2, -50, -10), (2, 3, -70, -30)]));
        let infos = crate::ot::lookup_infos(&t, true);
        for table in [crate::ot::Table::new(&t, &[], true), crate::ot::Table::new(&t, &[], true).with_lookups(&infos)] {
            let buf: Vec<_> = (1..=3).map(|id| crate::ot::Info { id, cluster: id as usize, class: 1, ..Default::default() }).collect();
            let mut pos = vec![crate::ot::Pos::default(); 3];
            table.position(0, &buf, &mut pos);
            assert_eq!(pos.iter().map(|p| p.x_adv).collect::<Vec<_>>(), want, "second value format {vf2}");
        }
    }
}

/// A pair of format 2 whose glyph has a class past the subtable's counts is not that subtable's: the
/// next subtable is tried (HarfBuzz's PairPos), where the record read would be the bytes after the
/// records. Glyphs 1 then 2: the first subtable gives glyph 2 class 5 of 1; the second kerns them -40.
#[test]
fn a_pair_class_past_the_counts_leaves_it_to_the_next_subtable() {
    let be = |v: &[u16]| v.iter().flat_map(|x| x.to_be_bytes()).collect::<Vec<u8>>();
    // format 2: coverage at 18, x advance of the first, class definitions at 24 and 32, 1 x 1 classes,
    // the one record -10; coverage of glyph 1; glyph 1 class 0; glyph 2 class 5
    let f2 = [be(&[2, 18, 4, 0, 24, 32, 1, 1]), be(&[(-10i16) as u16]), be(&[1, 1, 1]), be(&[1, 1, 1, 0]), be(&[1, 2, 1, 5])].concat();
    // format 1: one pair set at 12, (2, -40); coverage of glyph 1 at 18
    let f1 = [be(&[1, 18, 4, 0, 1, 12]), be(&[1, 2, (-40i16) as u16]), be(&[1, 1, 1])].concat();
    // version 1.0, no scripts or features, lookups at 10: one at 4, kind 2 with both subtables
    let t = [be(&[1, 0, 0, 0, 10, 1, 4, 2, 0, 2, 10, 10 + f2.len() as u16]), f2, f1].concat();
    let infos = crate::ot::lookup_infos(&t, true);
    for table in [crate::ot::Table::new(&t, &[], true), crate::ot::Table::new(&t, &[], true).with_lookups(&infos)] {
        let buf = [crate::ot::Info { id: 1, cluster: 0, class: 1, ..Default::default() }, crate::ot::Info { id: 2, cluster: 1, class: 1, ..Default::default() }];
        let mut pos = vec![crate::ot::Pos::default(); 2];
        table.position(0, &buf, &mut pos);
        assert_eq!((pos[0].x_adv, pos[1].x_adv), (-40, 0));
    }
}

/// `raster::draw_glyph`: what `rasterize` drew for upright text, the box `glyph_box` says, the same
/// pixels turned a quarter, mirrored or moved down a whole pixel, nothing for absurd sizes, and the
/// font's instance.
#[test]
fn glyphs_drawn_upright_turned_mirrored_and_moved() {
    use crate::raster::{draw_glyph, glyph_box, rasterize, GlyphStyle};
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let f = Font::parse(std::fs::read(dir.join("NotoSansThai-Regular.ttf")).unwrap()).unwrap();
    let at = |b: &crate::raster::Bitmap, x: i32, y: i32| -> i32 {
        let (u, v) = (x - b.left, y - b.top);
        if u < 0 || v < 0 || u >= b.w as i32 || v >= b.h as i32 { 0 } else { b.cov[v as usize * b.w + u as usize] as i32 }
    };
    for c in "กฎฐญปฝฟำ่้๊๋ิีุู็์ั๙".chars() {
        let g = f.glyph(c);
        assert_ne!(g, 0, "{c}");
        for size in [11.0, 16.0, 33.5] {
            let mut st = GlyphStyle::new(size);
            st.offset = (0.25, 0.0);
            let b = draw_glyph(&f, g, &st);
            let r = rasterize(&f.outline(g), size / f.units_per_em as f32, 0.25);
            assert_eq!((b.left, b.top, b.w, b.h, &b.cov), (r.left, r.top, r.w, r.h, &r.cov), "{c} at {size}");
            // the box without drawing, for every style
            for m in [[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, -1.0, 0.0], [-1.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.2, 1.0], [0.7, 0.7, -0.7, 0.7]] {
                for off in [(0.0, 0.0), (0.5, 0.25), (-0.75, 3.5)] {
                    let st = GlyphStyle { size, matrix: m, offset: off };
                    let d = draw_glyph(&f, g, &st);
                    assert_eq!(glyph_box(&f, g, &st), Some((d.left, d.top, d.w, d.h)), "{c} {m:?} {off:?}");
                }
            }
            let up = draw_glyph(&f, g, &GlyphStyle::new(size));
            // a quarter turn to the left (x' = -y, y' = x): pixel (x, y) of the upright glyph is at (y, -x - 1)
            let turned = draw_glyph(&f, g, &GlyphStyle { size, matrix: [0.0, 1.0, -1.0, 0.0], offset: (0.0, 0.0) });
            // mirrored: (x, y) at (-x - 1, y)
            let mirrored = draw_glyph(&f, g, &GlyphStyle { size, matrix: [-1.0, 0.0, 0.0, 1.0], offset: (0.0, 0.0) });
            // a whole pixel down: (x, y) at (x, y + 1)
            let down = draw_glyph(&f, g, &GlyphStyle { size, matrix: [1.0, 0.0, 0.0, 1.0], offset: (0.0, -1.0) });
            let mut ink = 0;
            for y in up.top..up.top + up.h as i32 {
                for x in up.left..up.left + up.w as i32 {
                    let v = at(&up, x, y);
                    ink += v;
                    assert!((at(&turned, y, -x - 1) - v).abs() <= 2, "{c} at {size}: turned ({x}, {y})");
                    assert!((at(&mirrored, -x - 1, y) - v).abs() <= 1, "{c} at {size}: mirrored ({x}, {y})");
                    assert!((at(&down, x, y + 1) - v).abs() <= 1, "{c} at {size}: down ({x}, {y})");
                }
            }
            assert!(ink > 0, "{c}");
        }
    }
    // a space: nothing; absurd sizes and matrices: nothing, at once
    let space = f.glyph(' ');
    assert_eq!(draw_glyph(&f, space, &GlyphStyle::new(16.0)).w, 0);
    assert_eq!(glyph_box(&f, space, &GlyphStyle::new(16.0)), None);
    let g = f.glyph('ก');
    for st in [GlyphStyle::new(1e9), GlyphStyle::new(f32::NAN), GlyphStyle::new(f32::INFINITY), GlyphStyle { size: 16.0, matrix: [1e6, 0.0, 0.0, 1.0], offset: (0.0, 0.0) }, GlyphStyle { size: 16.0, matrix: [1.0, 0.0, 0.0, 1.0], offset: (f32::NAN, 0.0) }] {
        let t = std::time::Instant::now();
        assert_eq!(draw_glyph(&f, g, &st).w, 0, "{st:?}");
        assert_eq!(glyph_box(&f, g, &st), None, "{st:?}");
        assert!(t.elapsed().as_millis() < 100);
    }
    // the largest allowed is drawn (4096 pixels an em)
    assert!(draw_glyph(&f, g, &GlyphStyle::new(4096.0)).w > 1000);
    // the font's instance: Segoe UI Variable's bold inks more than its default
    if let Ok(v) = std::fs::read("C:/Windows/Fonts/SegUIVar.ttf") {
        let mut v = Font::parse(v).unwrap();
        let g = v.glyph('W');
        let ink = |f: &Font| draw_glyph(f, g, &GlyphStyle::new(32.0)).cov.iter().map(|&c| c as u32).sum::<u32>();
        let regular = ink(&v);
        v.set_variations(&[(*b"wght", 700.0)]);
        assert!(ink(&v) as f32 > regular as f32 * 1.3, "{} vs {regular}", ink(&v));
    }
}

/// A thread's last plan is never another font's: two fonts asked in turns with the same script, language
/// and features, a font parsed again from the same bytes, and a variable font moved to another instance
/// and back, each shape as on a thread of its own that never shaped before.
#[test]
fn a_threads_last_plan_is_only_its_fonts() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let noto = std::fs::read(dir.join("NotoSansThai-Regular.ttf")).unwrap();
    let plex = std::fs::read(dir.join("IBMPlexSansThai-Latin-Regular.ttf")).unwrap();
    let text = "Wave ไผ่ fi";
    let o = crate::shaper::ShapeOptions { language: crate::shaper::language_tag("th"), ..Default::default() };
    let fresh = |bytes: &Vec<u8>, coords: Vec<i16>| {
        let bytes = bytes.clone();
        let o = crate::shaper::ShapeOptions { language: crate::shaper::language_tag("th"), ..Default::default() };
        std::thread::spawn(move || {
            let mut f = Font::parse(bytes).unwrap();
            f.set_coords(&coords);
            crate::shaper::shape(&f, text, &o)
        })
        .join()
        .unwrap()
    };
    let (a, b) = (Font::parse(noto.clone()).unwrap(), Font::parse(plex.clone()).unwrap());
    let (want_a, want_b) = (fresh(&noto, vec![]), fresh(&plex, vec![]));
    assert_ne!(want_a, want_b);
    for _ in 0..3 {
        assert_eq!(crate::shaper::shape(&a, text, &o), want_a);
        assert_eq!(crate::shaper::shape(&b, text, &o), want_b);
    }
    // the same bytes parsed again: a font of its own, the same shapes
    let a2 = Font::parse(noto.clone()).unwrap();
    assert_eq!(crate::shaper::shape(&a2, text, &o), want_a);
    // a variable font (Segoe UI Variable, when the machine has it): another instance, then back
    if let Ok(var) = std::fs::read("C:/Windows/Fonts/SegUIVar.ttf") {
        let mut v = Font::parse(var.clone()).unwrap();
        let light = { let mut t = Font::parse(var.clone()).unwrap(); t.set_variations(&[(*b"wght", 300.0)]); t.coords().to_vec() };
        let (want_0, want_light) = (fresh(&var, vec![]), fresh(&var, light.clone()));
        assert_ne!(want_0, want_light, "the instances should differ for the test to mean anything");
        assert_eq!(crate::shaper::shape(&v, text, &o), want_0);
        v.set_coords(&light);
        assert_eq!(crate::shaper::shape(&v, text, &o), want_light);
        v.set_coords(&[]);
        assert_eq!(crate::shaper::shape(&v, text, &o), want_0);
    }
}

/// The coverages kept as tables indexed by glyph answer every glyph as the search over the coverage,
/// for every subtable of GSUB and GPOS in the fonts at hand; a coverage that is not well formed, or
/// spans too many glyphs, gets no table (and is searched as before).
#[test]
fn every_coverage_table_answers_as_the_search() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let mut fonts: Vec<std::path::PathBuf> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "ttf" || e == "otf")).collect();
    fonts.extend(["C:/Windows/Fonts/arial.ttf", "C:/Windows/Fonts/LeelawUI.ttf", "C:/Windows/Fonts/tahoma.ttf"].map(std::path::PathBuf::from).into_iter().filter(|p| p.exists()));
    let mut tables = 0;
    for path in &fonts {
        let f = Font::parse(std::fs::read(path).unwrap()).unwrap();
        for (tag, gpos) in [(b"GSUB", false), (b"GPOS", true)] {
            if let Some(t) = f.table(tag) {
                tables += crate::ot::check_dense(t, gpos);
            }
        }
    }
    assert!(tables > 100, "{tables} tables in {} fonts", fonts.len());
    // format 1: glyphs 5, 7, 9; format 2: 10-12 from 0, 20-21 from 3
    let f1 = [0, 1, 0, 3, 0, 5, 0, 7, 0, 9];
    let f2 = [0, 2, 0, 2, 0, 10, 0, 12, 0, 0, 0, 20, 0, 21, 0, 3];
    for t in [&f1[..], &f2[..]] {
        let d = crate::ot::dense_of(t).unwrap();
        for g in 0..=u16::MAX {
            assert_eq!(d[g as usize], crate::ot::coverage(t, g), "glyph {g}");
        }
    }
    // not rising, the same glyph twice, ranges overlapping or backwards, too wide, a lying count, a short
    // table: no table
    assert!(crate::ot::dense_of(&[0, 1, 0, 2, 0, 9, 0, 5]).is_none());
    assert!(crate::ot::dense_of(&[0, 1, 0, 2, 0, 9, 0, 9]).is_none());
    assert!(crate::ot::dense_of(&[0, 2, 0, 2, 0, 10, 0, 12, 0, 0, 0, 12, 0, 13, 0, 3]).is_none());
    assert!(crate::ot::dense_of(&[0, 2, 0, 1, 0, 12, 0, 10, 0, 0]).is_none());
    assert!(crate::ot::dense_of(&[0, 1, 0, 2, 0, 1, 0x20, 1]).is_none()); // 8,193 glyphs wide
    assert!(crate::ot::dense_of(&[0, 1, 0, 2, 0, 1, 0x20, 0]).is_some());
    assert!(crate::ot::dense_of(&[0, 2, 0, 1, 0, 0, 0, 1, 0xFF, 0xFF]).is_none());
    assert_eq!(crate::ot::dense_of(&[0, 1, 0xFF, 0xFF, 0, 4]).map(|d| d[4]), Some(Some(0)));
    assert!(crate::ot::dense_of(&[0, 1, 0, 0]).is_none());
    // class definitions of format 2: 10-12 class 4, 20 class 1; too wide, overlapping, format 1: none
    let cd = [0, 2, 0, 2, 0, 10, 0, 12, 0, 4, 0, 20, 0, 20, 0, 1];
    let d = crate::ot::dense_classes_of(&cd).unwrap();
    for g in 0..=u16::MAX {
        assert_eq!(d[g as usize], crate::ot::class_of(&cd, g), "glyph {g}");
    }
    assert!(crate::ot::dense_classes_of(&[0, 2, 0, 1, 0, 0, 0xFF, 0xFF, 0, 1]).is_none());
    assert!(crate::ot::dense_classes_of(&[0, 2, 0, 2, 0, 10, 0, 12, 0, 4, 0, 11, 0, 20, 0, 1]).is_none());
    assert!(crate::ot::dense_classes_of(&[0, 1, 0, 10, 0, 1, 0, 3]).is_none());
}

/// GDEF's classes kept for each glyph (`Font::gdef_classes`) are what the class definitions give, for
/// every glyph.
#[test]
fn every_glyph_keeps_its_gdef_classes() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let mut fonts = vec![dir.join("NotoSansThai-Regular.ttf")];
    fonts.extend(["C:/Windows/Fonts/arial.ttf", "C:/Windows/Fonts/LeelawUI.ttf"].map(std::path::PathBuf::from).into_iter().filter(|p| p.exists()));
    for path in fonts {
        let f = Font::parse(std::fs::read(&path).unwrap()).unwrap();
        let gdef = crate::ot::Gdef(f.table(b"GDEF").unwrap());
        assert_eq!(f.gdef_classes().len(), f.num_glyphs as usize);
        for g in 0..f.num_glyphs {
            assert_eq!(f.glyph_class(g), gdef.class(g), "{} glyph {g}", path.display());
            assert_eq!(f.gdef_classes()[g as usize][1] as u16, gdef.attach_class(g).min(255), "{} glyph {g}", path.display());
        }
    }
}

/// The cmap's glyph for every code point, through the cache and the search by halves, is what reading
/// format 4 segment by segment (as before) or format 12 gives, asked twice (the second from the cache).
#[test]
fn every_character_finds_its_glyph() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/fonts");
    let mut fonts = vec![dir.join("NotoSansThai-Regular.ttf"), dir.join("IBMPlexSansThai-Latin-Regular.ttf")];
    // the machine's, when present: format 12 (Arial) and long format 4 tables
    fonts.extend(["C:/Windows/Fonts/arial.ttf", "C:/Windows/Fonts/LeelawUI.ttf", "C:/Windows/Fonts/tahoma.ttf"].map(std::path::PathBuf::from).into_iter().filter(|p| p.exists()));
    for path in fonts {
        let f = Font::parse(std::fs::read(&path).unwrap()).unwrap();
        let t = &f.data[f.cmap.0..f.cmap.0 + f.cmap.1];
        let slow = |c: u32| -> u16 {
            if f.cmap_format == 12 {
                // unchanged: only the cache is new
                return f.cmap_glyph(char::from_u32(c).unwrap());
            }
            if c > 0xFFFF {
                return 0;
            }
            let seg2 = u16be(t, 6) as usize;
            for i in 0..seg2 / 2 {
                if (u16be(t, 14 + i * 2) as u32) < c {
                    continue;
                }
                let start = u16be(t, 16 + seg2 + i * 2) as u32;
                if start > c {
                    return 0;
                }
                let delta = u16be(t, 16 + seg2 * 2 + i * 2) as u32;
                let ro_at = 16 + seg2 * 3 + i * 2;
                let ro = u16be(t, ro_at) as usize;
                if ro == 0 {
                    return ((c + delta) & 0xFFFF) as u16;
                }
                let g = u16be(t, ro_at + ro + 2 * (c - start) as usize) as u32;
                return if g == 0 { 0 } else { ((g + delta) & 0xFFFF) as u16 };
            }
            0
        };
        let last = if f.cmap_format == 12 { 0x10FFFF } else { 0x1FFFF };
        for c in (0..=last).filter_map(char::from_u32) {
            let want = slow(c as u32);
            assert_eq!(f.glyph(c), want, "{} U+{:04X}", path.display(), c as u32);
            assert_eq!(f.glyph(c), want, "{} U+{:04X} from the cache", path.display(), c as u32);
        }
    }
}
