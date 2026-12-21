//! HEIC: HEIF files of HEVC pictures (ISO/IEC 23008-12 Annex B), made here around pictures of
//! PCM blocks that phai-hevc's writer makes, so every sample is known and each part of the
//! container (items, grids, alpha, crops, turns, colours, sequences, limits) is checked to the
//! pixel; and cut and changed files are errors, never panics.

use phai_hevc::writer::{hvcc, pcm_picture, with_lengths, PcmPicture};
use phai_image::{decode, decode_with, Image, Limits};

fn bx(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut v = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

fn full(kind: &[u8; 4], version: u8, flags: u32, body: &[u8]) -> Vec<u8> {
    let mut b = vec![version, (flags >> 16) as u8, (flags >> 8) as u8, flags as u8];
    b.extend_from_slice(body);
    bx(kind, &b)
}

fn ispe(w: u32, h: u32) -> Vec<u8> {
    full(b"ispe", 0, 0, &[w.to_be_bytes(), h.to_be_bytes()].concat())
}

/// An HEVC picture: its hvcC property and its item data.
struct Hevc {
    hvcc: Vec<u8>,
    data: Vec<u8>,
    w: u32,
    h: u32,
}

/// A picture of `w` x `h` written as PCM: `fmt` 0-3, depths, the VUI's colours, the samples.
fn hevc(w: usize, h: usize, fmt: u8, depth: u8, colour: Option<(u8, u8, u8, bool)>, sample: &dyn Fn(usize, usize, usize) -> u16) -> Hevc {
    let p = PcmPicture { width: w, height: h, chroma_format: fmt, bit_depth: depth, bit_depth_chroma: depth, colour, sample };
    let (params, slice) = pcm_picture(&p);
    Hevc { hvcc: bx(b"hvcC", &hvcc(&p, &params)), data: with_lengths(&[&slice]), w: w as u32, h: h as u32 }
}

/// 4:4:4, 8 bits, full range, the identity matrix (G, B, R as Y, Cb, Cr): each pixel's colour is
/// its samples, so where each lands is seen exactly. R 50, G 10 x, B 10 y (+ `k` to tell
/// pictures apart).
fn rgb_picture(w: usize, h: usize, k: u16) -> Hevc {
    hevc(w, h, 3, 8, Some((1, 13, 0, true)), &move |c, x, y| match c {
        0 => (10 * x as u16 + k) % 256,
        1 => (10 * y as u16 + k) % 256,
        _ => 50 + k,
    })
}

fn rgb_of(x: usize, y: usize, k: u16) -> [u8; 4] {
    [(50 + k) as u8, ((10 * x as u16 + k) % 256) as u8, ((10 * y as u16 + k) % 256) as u8, 255]
}

struct It {
    id: u16,
    kind: &'static [u8; 4],
    /// (offset into the data, length); in idat when `idat`
    extents: Vec<(usize, usize)>,
    idat: bool,
    props: Vec<(Vec<u8>, bool)>,
}

fn item(id: u16, p: &Hevc, at: usize, more: Vec<(Vec<u8>, bool)>) -> It {
    let mut props = vec![(p.hvcc.clone(), true), (ispe(p.w, p.h), false)];
    props.extend(more);
    It { id, kind: b"hvc1", extents: vec![(at, p.data.len())], idat: false, props }
}

/// An HEIC file: its items, references ((kind, from, to)), the bytes its extents point into
/// (in mdat, or idat for the items that say so) and the primary item.
fn file(items: &[It], refs: &[(&[u8; 4], u16, Vec<u16>)], data: &[u8], idat: &[u8], primary: u16) -> Vec<u8> {
    let ftyp = bx(b"ftyp", b"heic\0\0\0\0mif1heic");
    let make = |base: usize| -> Vec<u8> {
        let hdlr = full(b"hdlr", 0, 0, b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0");
        let pitm = full(b"pitm", 0, 0, &primary.to_be_bytes());
        let mut iinf = (items.len() as u16).to_be_bytes().to_vec();
        for it in items {
            iinf.extend(full(b"infe", 2, 0, &[&it.id.to_be_bytes()[..], &[0, 0], it.kind, b"\0"].concat()));
        }
        let iinf = full(b"iinf", 0, 0, &iinf);
        let mut iloc = vec![0x44, 0x00];
        iloc.extend((items.len() as u16).to_be_bytes());
        for it in items {
            iloc.extend(it.id.to_be_bytes());
            iloc.extend((it.idat as u16).to_be_bytes());
            iloc.extend([0, 0]);
            iloc.extend((it.extents.len() as u16).to_be_bytes());
            for &(o, l) in &it.extents {
                let o = if it.idat { o } else { base + o };
                iloc.extend((o as u32).to_be_bytes());
                iloc.extend((l as u32).to_be_bytes());
            }
        }
        let iloc = full(b"iloc", 1, 0, &iloc);
        let mut ipco = Vec::new();
        let mut ipma = (items.len() as u32).to_be_bytes().to_vec();
        let mut k = 0u8;
        for it in items {
            ipma.extend(it.id.to_be_bytes());
            ipma.push(it.props.len() as u8);
            for (p, e) in &it.props {
                ipco.extend_from_slice(p);
                k += 1;
                ipma.push(k | if *e { 0x80 } else { 0 });
            }
        }
        let iprp = bx(b"iprp", &[bx(b"ipco", &ipco), full(b"ipma", 0, 0, &ipma)].concat());
        let mut iref = Vec::new();
        for (kind, from, to) in refs {
            let mut r = from.to_be_bytes().to_vec();
            r.extend((to.len() as u16).to_be_bytes());
            for t in to {
                r.extend(t.to_be_bytes());
            }
            iref.extend(bx(kind, &r));
        }
        let mut meta = [hdlr, pitm, iinf, iloc, iprp, full(b"iref", 0, 0, &iref)].concat();
        if !idat.is_empty() {
            meta.extend(bx(b"idat", idat));
        }
        full(b"meta", 0, 0, &meta)
    };
    let base = ftyp.len() + make(0).len() + 8;
    [ftyp, make(base), bx(b"mdat", data)].concat()
}

/// A file of one picture with `more` properties.
fn one(p: &Hevc, more: Vec<(Vec<u8>, bool)>) -> Vec<u8> {
    file(&[item(1, p, 0, more)], &[], &p.data, &[], 1)
}

fn px(img: &Image, x: usize, y: usize) -> [u8; 4] {
    img.rgba[(y * img.width + x) * 4..(y * img.width + x) * 4 + 4].try_into().unwrap()
}

#[test]
fn is_heic_by_its_brands() {
    let f = one(&rgb_picture(16, 16, 0), vec![]);
    assert!(phai_image::avif::is_heic(&f));
    assert!(!phai_image::avif::is_avif(&f));
    assert!(phai_image::is_picture("IMG_0001.HEIC") && phai_image::is_picture("a.heif") && phai_image::is_picture("b.hif"));
}

#[test]
fn every_pixel_where_and_as_written() {
    let p = rgb_picture(20, 12, 0);
    let img = decode(&one(&p, vec![])).unwrap();
    assert_eq!((img.width, img.height), (20, 12));
    for y in 0..12 {
        for x in 0..20 {
            assert_eq!(px(&img, x, y), rgb_of(x, y, 0), "{x},{y}");
        }
    }
}

#[test]
fn ycc_by_the_vui_or_by_nclx_and_their_range() {
    // 4:2:0 8 bits, no colours said: BT.601, limited range; Y 16 black, 235 white, 126 grey
    let flat = |y: u16, c: u16, fmt: u8, depth: u8, colour| hevc(32, 16, fmt, depth, colour, &move |k, _, _| if k == 0 { y } else { c });
    let to = |p: &Hevc| px(&decode(&one(p, vec![])).unwrap(), 5, 5);
    assert_eq!(to(&flat(16, 128, 1, 8, None)), [0, 0, 0, 255]);
    assert_eq!(to(&flat(235, 128, 1, 8, None)), [255, 255, 255, 255]);
    let g = to(&flat(126, 128, 1, 8, None));
    assert!(g[0] == g[1] && g[1] == g[2] && g[0].abs_diff(128) <= 1, "{g:?}");
    // 10 bits: 64 black, 940 white
    assert_eq!(to(&flat(64, 512, 1, 10, None)), [0, 0, 0, 255]);
    assert_eq!(to(&flat(940, 512, 1, 10, None)), [255, 255, 255, 255]);
    // full range by the VUI: 255 white, 0 black
    assert_eq!(to(&flat(255, 128, 1, 8, Some((1, 13, 1, true)))), [255, 255, 255, 255]);
    assert_eq!(to(&flat(0, 128, 1, 8, Some((1, 13, 1, true)))), [0, 0, 0, 255]);
    // monochrome
    assert_eq!(to(&flat(235, 0, 0, 8, None)), [255, 255, 255, 255]);
    // 4:2:2 and 12 bits: a red (BT.709 limited: Y 63, Cb 102, Cr 240 at 8 bits, times 16)
    let red = hevc(32, 16, 2, 12, Some((1, 13, 1, false)), &|k, _, _| [63u16, 102, 240][k] << 4);
    let r = to(&red);
    assert!(r[0] >= 250 && r[1] <= 4 && r[2] <= 4, "{r:?}");
    // nclx in the file over the VUI's: Y 128 full range is 128, read as limited (nclx) 130
    let p = flat(128, 128, 1, 8, Some((1, 13, 1, true)));
    assert_eq!(to(&p), [128, 128, 128, 255]);
    let nclx = |full: u8| bx(b"colr", &[&b"nclx"[..], &[0, 1, 0, 13, 0, 1, full]].concat());
    assert_eq!(px(&decode(&one(&p, vec![(nclx(0), false)])).unwrap(), 5, 5), [130, 130, 130, 255]);
    assert_eq!(px(&decode(&one(&p, vec![(nclx(0x80), false)])).unwrap(), 5, 5), [128, 128, 128, 255]);
}

#[test]
fn turned_mirrored_and_cut_in_the_order_ipma_lists() {
    let p = rgb_picture(16, 16, 0);
    // irot 1: a quarter turn anticlockwise, (x, y) to (y, 15 - x)
    let r = decode(&one(&p, vec![(bx(b"irot", &[1]), true)])).unwrap();
    for (x, y) in [(0, 0), (3, 7), (15, 2)] {
        assert_eq!(px(&r, y, 15 - x), rgb_of(x, y, 0));
    }
    // imir 0: top and bottom exchanged; 1: left and right
    let m0 = decode(&one(&p, vec![(bx(b"imir", &[0]), true)])).unwrap();
    let m1 = decode(&one(&p, vec![(bx(b"imir", &[1]), true)])).unwrap();
    assert_eq!(px(&m0, 3, 0), rgb_of(3, 15, 0));
    assert_eq!(px(&m1, 0, 3), rgb_of(15, 3, 0));
    // clap 10 x 6 about the centre moved 2 right and 1 up: from (5, 4)
    let clap = |w: i32, h: i32, x: i32, y: i32| bx(b"clap", &[w, 1, h, 1, x, 1, y, 1].map(|v: i32| v.to_be_bytes()).concat());
    let c = decode(&one(&p, vec![(clap(10, 6, 2, -1), true)])).unwrap();
    assert_eq!((c.width, c.height), (10, 6));
    assert_eq!(px(&c, 0, 0), rgb_of(5, 4, 0));
    assert_eq!(px(&c, 9, 5), rgb_of(14, 9, 0));
    // cut, then turned
    let ct = decode(&one(&p, vec![(clap(10, 6, 2, -1), true), (bx(b"irot", &[1]), true)])).unwrap();
    assert_eq!((ct.width, ct.height), (6, 10));
    assert_eq!(px(&ct, 0, 9), rgb_of(5, 4, 0));
    // a size not a multiple of 16: the HEVC conformance window, not clap
    let odd = decode(&one(&rgb_picture(17, 9, 0), vec![])).unwrap();
    assert_eq!((odd.width, odd.height), (17, 9));
    assert_eq!(px(&odd, 16, 8), rgb_of(16, 8, 0));
}

#[test]
fn a_grid_puts_its_tiles_side_by_side_and_cuts_at_its_size() {
    // 2 x 2 tiles of 16 x 16, each its own (k = 0, 1, 2, 3), the grid 30 x 28 in idat
    let tiles: Vec<Hevc> = (0..4).map(|k| rgb_picture(16, 16, k)).collect();
    let mut data = Vec::new();
    let mut items = Vec::new();
    for (k, t) in tiles.iter().enumerate() {
        items.push(item(2 + k as u16, t, data.len(), vec![]));
        data.extend_from_slice(&t.data);
    }
    items.push(It { id: 1, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![(ispe(30, 28), false)] });
    let grid = [0u8, 0, 1, 1, 0, 30, 0, 28];
    let g = decode(&file(&items, &[(b"dimg", 1, vec![2, 3, 4, 5])], &data, &grid, 1)).unwrap();
    assert_eq!((g.width, g.height), (30, 28));
    for (x, y) in [(0, 0), (15, 15), (16, 0), (29, 3), (0, 16), (17, 27), (29, 27)] {
        let k = (y / 16 * 2 + x / 16) as u16;
        assert_eq!(px(&g, x, y), rgb_of(x % 16, y % 16, k), "{x},{y}");
    }
    // tiles not rows x columns, or not covering the grid, are refused; and a grid over the limit
    assert!(decode(&file(&items, &[(b"dimg", 1, vec![2, 3, 4])], &data, &grid, 1)).is_err());
    assert!(decode(&file(&items, &[(b"dimg", 1, vec![2, 3, 4, 5])], &data, &[0, 0, 1, 1, 0, 40, 0, 28], 1)).is_err());
    let small = Limits { pixels: 30 * 28 - 1, ..Limits::default() };
    assert!(decode_with(&file(&items, &[(b"dimg", 1, vec![2, 3, 4, 5])], &data, &grid, 1), &small).is_err());
}

#[test]
fn alpha_by_hevcs_auxiliary_urn() {
    let p = rgb_picture(16, 16, 0);
    // the alpha: monochrome, full range, 16 x a column
    let a = hevc(16, 16, 0, 8, Some((2, 2, 2, true)), &|_, x, y| if y < 8 { 16 * x as u16 } else { 255 });
    let urn = bx(b"auxC", &[&[0u8, 0, 0, 0][..], b"urn:mpeg:hevc:2015:auxid:1\0"].concat());
    let data = [&p.data[..], &a.data].concat();
    let items = [item(1, &p, 0, vec![]), item(2, &a, p.data.len(), vec![(urn, false)])];
    let img = decode(&file(&items, &[(b"auxl", 2, vec![1])], &data, &[], 1)).unwrap();
    for x in 0..16 {
        let v = px(&img, x, 3);
        assert_eq!(v[..3], rgb_of(x, 3, 0)[..3]);
        assert_eq!(v[3], (16 * x) as u8);
        assert_eq!(px(&img, x, 12)[3], 255);
    }
}

#[test]
fn identity_items_chained_each_with_its_own_transforms() {
    // C039's shape: iden 3 (turned) of iden 2 (cut) of the picture 1, primary 3
    let p = rgb_picture(16, 16, 0);
    let clap = bx(b"clap", &[10, 1, 6, 1, 2, 1, -1, 1].map(|v: i32| v.to_be_bytes()).concat());
    let items = [
        item(1, &p, 0, vec![]),
        It { id: 2, kind: b"iden", extents: vec![], idat: false, props: vec![(clap, true)] },
        It { id: 3, kind: b"iden", extents: vec![], idat: false, props: vec![(bx(b"irot", &[1]), true)] },
    ];
    let img = decode(&file(&items, &[(b"dimg", 2, vec![1]), (b"dimg", 3, vec![2])], &p.data, &[], 3)).unwrap();
    assert_eq!((img.width, img.height), (6, 10));
    assert_eq!(px(&img, 0, 9), rgb_of(5, 4, 0));
    // an identity of two images, or of itself, is refused
    assert!(decode(&file(&items, &[(b"dimg", 2, vec![1, 1]), (b"dimg", 3, vec![2])], &p.data, &[], 3)).is_err());
    assert!(decode(&file(&items, &[(b"dimg", 2, vec![3]), (b"dimg", 3, vec![2])], &p.data, &[], 3)).is_err());
}

#[test]
fn an_overlay_puts_its_images_on_a_canvas_in_order() {
    // canvas 40 x 30, its colour (0x10, 0x20, 0x30, 0xff); picture 0 at (-4, 2), picture 1 at
    // (20, 20) over it, cut at the canvas' edges
    let (a, b) = (rgb_picture(16, 16, 0), rgb_picture(32, 16, 1));
    let data = [&a.data[..], &b.data].concat();
    let mut ovl = vec![0u8, 0];
    for v in [0x1000u16, 0x2000, 0x3000, 0xff00, 40, 30] {
        ovl.extend(v.to_be_bytes());
    }
    for v in [-4i16, 2, 20, 20] {
        ovl.extend(v.to_be_bytes());
    }
    let items = [item(1, &a, 0, vec![]), item(2, &b, a.data.len(), vec![]), It { id: 3, kind: b"iovl", extents: vec![(0, ovl.len())], idat: true, props: vec![(ispe(40, 30), false)] }];
    let img = decode(&file(&items, &[(b"dimg", 3, vec![1, 2])], &data, &ovl, 3)).unwrap();
    assert_eq!((img.width, img.height), (40, 30));
    assert_eq!(px(&img, 0, 0), [0x10, 0x20, 0x30, 0xff]);
    assert_eq!(px(&img, 0, 2), rgb_of(4, 0, 0));
    assert_eq!(px(&img, 11, 17), rgb_of(15, 15, 0));
    assert_eq!(px(&img, 12, 2), [0x10, 0x20, 0x30, 0xff]);
    assert_eq!(px(&img, 20, 20), rgb_of(0, 0, 1));
    assert_eq!(px(&img, 39, 29), rgb_of(19, 9, 1));
    // the same overlay through the hidden reader of one item
    assert_eq!(phai_image::avif::decode_item(&file(&items, &[(b"dimg", 3, vec![1, 2])], &data, &ovl, 1), 3, 1 << 20).unwrap(), img);
    // a canvas larger than allowed, offsets missing
    assert!(decode_with(&file(&items, &[(b"dimg", 3, vec![1, 2])], &data, &ovl, 3), &Limits { pixels: 40 * 30 - 1, ..Limits::default() }).is_err());
    assert!(decode(&file(&items, &[(b"dimg", 3, vec![1, 2])], &data, &ovl[..ovl.len() - 2], 3)).is_err());
}

#[test]
fn a_grid_of_identity_tiles_each_cut() {
    // C023's shape: 2 x 1 tiles, each an iden cutting a 16 x 16 picture to 8 x 8 about its centre
    let tiles: Vec<Hevc> = (0..2).map(|k| rgb_picture(16, 16, k)).collect();
    let data = [&tiles[0].data[..], &tiles[1].data].concat();
    let clap = || bx(b"clap", &[8, 1, 8, 1, 0, 1, 0, 1].map(|v: i32| v.to_be_bytes()).concat());
    let grid = [0u8, 0, 0, 1, 0, 16, 0, 8];
    let items = [
        item(1, &tiles[0], 0, vec![]),
        item(2, &tiles[1], tiles[0].data.len(), vec![]),
        It { id: 3, kind: b"iden", extents: vec![], idat: false, props: vec![(clap(), true)] },
        It { id: 4, kind: b"iden", extents: vec![], idat: false, props: vec![(clap(), true)] },
        It { id: 5, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![(ispe(16, 8), false)] },
    ];
    let img = decode(&file(&items, &[(b"dimg", 3, vec![1]), (b"dimg", 4, vec![2]), (b"dimg", 5, vec![3, 4])], &data, &grid, 5)).unwrap();
    assert_eq!((img.width, img.height), (16, 8));
    assert_eq!(px(&img, 0, 0), rgb_of(4, 4, 0));
    assert_eq!(px(&img, 15, 7), rgb_of(11, 11, 1));
}

#[test]
fn jpeg_items_and_a_grid_of_them() {
    // HEIF Annex H: a JPEG as an item, shown as the JPEG reader shows it
    let jpg = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/gray.jpg")).unwrap();
    let want = decode(&jpg).unwrap();
    let it = |id: u16| It { id, kind: b"jpeg", extents: vec![(0, jpg.len())], idat: false, props: vec![(ispe(want.width as u32, want.height as u32), false)] };
    let f = file(&[it(1)], &[], &jpg, &[], 1);
    assert!(phai_image::avif::is_heic(&f));
    assert_eq!(decode(&f).unwrap(), want);
    // two side by side in a grid
    let (w, h) = (want.width, want.height);
    let grid = [&[0u8, 0, 0, 1][..], &((2 * w) as u16).to_be_bytes(), &(h as u16).to_be_bytes()].concat();
    let g = It { id: 3, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![] };
    let two = decode(&file(&[it(1), it(2), g], &[(b"dimg", 3, vec![1, 2])], &jpg, &grid, 3)).unwrap();
    assert_eq!((two.width, two.height), (2 * w, h));
    assert_eq!(px(&two, w + 3, 2), px(&want, 3, 2));
}

/// A sequence (`msf1`/`hevc` brands, no image items): its first frame, from the first sample of
/// an `hvc1` track.
#[test]
fn a_sequence_shows_its_first_frame() {
    let p = rgb_picture(16, 16, 0);
    let ftyp = bx(b"ftyp", b"msf1\0\0\0\0msf1hevc");
    let make = |off: u32| -> Vec<u8> {
        let tkhd = full(b"tkhd", 0, 3, &[&[0u8; 8][..], &1u32.to_be_bytes(), &[0u8; 68]].concat());
        let hdlr = full(b"hdlr", 0, 0, b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0");
        // the visual sample entry: 6 reserved, data reference 1, 16 bytes, width, height,
        // resolutions, 4 reserved, frame count, 32 of compressor name, depth, -1 (78 in all)
        let mut entry = vec![0u8; 6];
        entry.extend([0, 1]);
        entry.extend([0u8; 16]);
        entry.extend(16u16.to_be_bytes());
        entry.extend(16u16.to_be_bytes());
        entry.extend([0, 0x48, 0, 0, 0, 0x48, 0, 0, 0, 0, 0, 0, 0, 1]);
        entry.extend([0u8; 32]);
        entry.extend([0, 0x18, 0xff, 0xff]);
        assert_eq!(entry.len(), 78);
        entry.extend(&p.hvcc);
        let stsd = full(b"stsd", 0, 0, &[&1u32.to_be_bytes()[..], &bx(b"hvc1", &entry)].concat());
        let stsz = full(b"stsz", 0, 0, &[0u32.to_be_bytes(), 1u32.to_be_bytes(), (p.data.len() as u32).to_be_bytes()].concat());
        let stco = full(b"stco", 0, 0, &[1u32.to_be_bytes(), off.to_be_bytes()].concat());
        let stbl = bx(b"stbl", &[stsd, stsz, stco].concat());
        let mdia = bx(b"mdia", &[hdlr, bx(b"minf", &stbl)].concat());
        bx(b"moov", &bx(b"trak", &[tkhd, mdia].concat()))
    };
    let off = (ftyp.len() + make(0).len() + 8) as u32;
    let f = [ftyp, make(off), bx(b"mdat", &p.data)].concat();
    assert!(phai_image::avif::is_heic(&f));
    let img = decode(&f).unwrap();
    assert_eq!((img.width, img.height), (16, 16));
    assert_eq!(px(&img, 7, 9), rgb_of(7, 9, 0));
}

#[test]
fn limits_refuse_before_decoding() {
    let p = rgb_picture(32, 32, 0);
    let small = Limits { pixels: 32 * 32 - 1, ..Limits::default() };
    assert!(decode_with(&one(&p, vec![]), &small).is_err());
    // ispe claiming 4 billion pixels
    let mut it = item(1, &p, 0, vec![]);
    it.props[1] = (ispe(65536, 65536), false);
    assert!(decode(&file(&[it], &[], &p.data, &[], 1)).is_err());
    // ispe saying small, the SPS saying more than allowed: refused by phai-hevc's own limit
    let mut it = item(1, &p, 0, vec![]);
    it.props[1] = (ispe(8, 8), false);
    assert!(decode_with(&file(&[it], &[], &p.data, &[], 1), &Limits { pixels: 100, ..Limits::default() }).is_err());
}

#[test]
fn cut_and_changed_files_are_errors_not_panics() {
    let p = hevc(32, 16, 1, 10, None, &|c, x, y| ((x * 31 + y * 17 + c * 200) % 1024) as u16);
    let a = hevc(32, 16, 0, 8, None, &|_, x, _| (x * 8) as u16);
    let urn = bx(b"auxC", &[&[0u8, 0, 0, 0][..], b"urn:mpeg:hevc:2015:auxid:1\0"].concat());
    let data = [&p.data[..], &a.data].concat();
    let items = [item(1, &p, 0, vec![(bx(b"irot", &[3]), true)]), item(2, &a, p.data.len(), vec![(urn, false)])];
    let f = file(&items, &[(b"auxl", 2, vec![1])], &data, &[], 1);
    assert!(decode(&f).is_ok());
    for len in 0..f.len() {
        let _ = decode(&f[..len]);
    }
    // changed bytes by a fixed sequence (the same every run); PHAI_FUZZ_ROUNDS for more
    let rounds = std::env::var("PHAI_FUZZ_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(3000usize);
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..rounds {
        let mut g = f.clone();
        for _ in 0..1 + (seed % 4) as usize {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let at = (seed >> 8) as usize % g.len();
            g[at] = (seed >> 32) as u8;
        }
        let _ = decode(&g);
    }
}

/// Nokia's HEIF conformance files (github.com/nokiatech/heif_conformance, made with HM and
/// Nokia's writer; not kept here), from D:\Project.Rust\specs-dl\heif\nokia (or PHAI_HEIC_FILES):
/// each read, or refused for a reason said (multilayer, inter-coded sequences); the HEVC data's
/// own picture hash, where it carries one, checked by phai-hevc. Prints a line a file.
#[test]
#[ignore]
fn every_conformance_file() {
    let dir = std::env::var_os("PHAI_HEIC_FILES").map(std::path::PathBuf::from).unwrap_or_else(|| r"D:\Project.Rust\specs-dl\heif\nokia".into());
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut files: Vec<_> = rd.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|e| e == "heic")).collect();
    files.sort();
    let (mut ok, mut refused) = (0, 0);
    // PHAI_HEIC_PNG=DIR writes each picture read there, to be looked at
    let out = std::env::var_os("PHAI_HEIC_PNG").map(std::path::PathBuf::from);
    let save = |out: &Option<std::path::PathBuf>, name: &str, img: &Image| {
        if let Some(d) = out {
            let small = phai_image::resize(img, (img.width / 4).max(1), (img.height / 4).max(1));
            std::fs::write(d.join(format!("{name}.png")), phai_image::png::encode(&small)).unwrap();
        }
    };
    for f in &files {
        let b = std::fs::read(f).unwrap();
        let name = f.file_name().unwrap().to_string_lossy();
        match decode(&b) {
            Ok(img) => {
                ok += 1;
                let opaque = img.rgba.chunks(4).all(|p| p[3] == 255);
                println!("{name:20} {}x{} {}", img.width, img.height, if opaque { "" } else { "alpha" });
                save(&out, &name, &img);
            }
            Err(e) => {
                refused += 1;
                println!("{name:20} refused: {e}");
            }
        }
        // the derived items that are not the primary (Nokia's overlays and grids)
        for (id, kind) in phai_image::avif::picture_items(&b) {
            if matches!(&kind, b"iden" | b"iovl" | b"grid") {
                let r = phai_image::avif::decode_item(&b, id, 1 << 26);
                println!("    item {id} {}: {}", String::from_utf8_lossy(&kind), r.as_ref().map_or_else(|e| e.to_string(), |i| format!("{}x{}", i.width, i.height)));
                if let Ok(i) = r {
                    save(&out, &format!("{name}.{id}"), &i);
                }
            }
        }
    }
    println!("{ok} read, {refused} refused");
}

/// Writes tests/data/heic_grid_alpha.heic, which tests/odd.rs cuts and changes with the other
/// kinds: a 2 x 2 grid (30 x 28, in idat) of 16 x 16 pictures of 10 bits 4:2:0, its alpha a grid
/// of monochrome pictures, turned a quarter. `cargo test -p phai-image --test heic -- --ignored write_`
#[test]
#[ignore]
fn write_the_sample_odd_rs_reads() {
    let tiles: Vec<Hevc> = (0..4).map(|k| hevc(16, 16, 1, 10, None, &move |c, x, y| ((x * 40 + y * 23 + c * 300 + k * 90) % 1024) as u16)).collect();
    let alphas: Vec<Hevc> = (0..4).map(|k| hevc(16, 16, 0, 8, None, &move |_, x, y| ((x + y) * 8 + k * 20) as u16 % 256)).collect();
    let mut data = Vec::new();
    let mut items = Vec::new();
    for (k, t) in tiles.iter().chain(&alphas).enumerate() {
        items.push(item(3 + k as u16, t, data.len(), vec![]));
        data.extend_from_slice(&t.data);
    }
    let grid = [0u8, 0, 1, 1, 0, 30, 0, 28];
    let urn = bx(b"auxC", &[&[0u8, 0, 0, 0][..], b"urn:mpeg:hevc:2015:auxid:1\0"].concat());
    items.push(It { id: 1, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![(ispe(30, 28), false), (bx(b"irot", &[1]), true)] });
    items.push(It { id: 2, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![(ispe(30, 28), false), (urn, false)] });
    let f = file(&items, &[(b"dimg", 1, vec![3, 4, 5, 6]), (b"dimg", 2, vec![7, 8, 9, 10]), (b"auxl", 2, vec![1])], &data, &grid, 1);
    let img = decode(&f).unwrap();
    assert_eq!((img.width, img.height), (28, 30));
    assert!(img.rgba.chunks(4).any(|p| p[3] != 255));
    std::fs::write(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/heic_grid_alpha.heic"), f).unwrap();
}
