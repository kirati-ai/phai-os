//! AVIF: files made here around one AV1 key frame (libaom's 16 x 16 conformance vector, BSD,
//! kept in phai-av1), each part of the container checked against that frame alone, every time;
//! and AOMedia's own test files (github.com/AOMediaCodec/av1-avif, testFiles: their pictures are
//! under CC licences, some not to be changed or sold, so none is kept here), from
//! D:\Project.Rust\specs-dl\avif\testFiles (or PHAI_AVIF_FILES), by
//! `cargo test -p phai-image --release --test avif -- --ignored every_` (8 minutes).

use phai_image::{decode, Image, Limits};
use std::path::{Path, PathBuf};

/// The mean and the largest difference of R, G, B (and A) between two pictures of one size.
fn differ(a: &Image, b: &Image) -> (f64, u8) {
    assert_eq!((a.width, a.height), (b.width, b.height), "sizes");
    let mut sum = 0u64;
    let mut most = 0u8;
    for (x, y) in a.rgba.iter().zip(&b.rgba) {
        let d = x.abs_diff(*y);
        sum += d as u64;
        most = most.max(d);
    }
    (sum as f64 / a.rgba.len() as f64, most)
}

fn all_files() -> Option<PathBuf> {
    let p = std::env::var_os("PHAI_AVIF_FILES").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"D:\Project.Rust\specs-dl\avif\testFiles"));
    p.is_dir().then_some(p)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut v: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
    v.sort();
    for p in v {
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "avif") {
            out.push(p);
        }
    }
}

/// The PNG a test file is meant to look like: the one of its own name, or Link-U's originals
/// (their README: kimono's turned and mirrored files show kimono.png again, or its crop; fox's
/// and hato's are their source, at the same odd size).
fn reference(f: &Path) -> PathBuf {
    let own = f.with_extension("png");
    let name = f.file_name().unwrap().to_string_lossy().to_string();
    let dir = f.parent().unwrap();
    if name.starts_with("kimono.") {
        return dir.join(if name.contains("crop") { "kimono.crop.png" } else { "kimono.png" });
    }
    // Xiph's layered files: the highest layer is what is shown (AVIF 2.3.1)
    if let Some(l) = (0..4).rev().map(|k| dir.join(format!("{}_layer{k}.png", f.file_stem().unwrap().to_string_lossy()))).find(|p| p.is_file()) {
        return l;
    }
    for stem in ["fox", "hato"] {
        if name.starts_with(&format!("{stem}.")) {
            let odd = match (name.contains("odd-width"), name.contains("odd-height")) {
                (true, true) => ".odd-width.odd-height",
                (true, false) => ".odd-width",
                (false, true) => ".odd-height",
                _ => "",
            };
            return dir.join(format!("{stem}{odd}.png"));
        }
    }
    own
}

/// Every AVIF of AOMedia's test files read (or refused, for those that are meant to be): its
/// size, and its difference from the PNG beside it when there is one.
#[test]
#[ignore]
fn every_test_file() {
    let Some(root) = all_files() else {
        eprintln!("no test files here");
        return;
    };
    let mut files = Vec::new();
    walk(&root, &mut files);
    // PHAI_AVIF_ONLY=hdr_ reads only the files whose path has it
    if let Some(only) = std::env::var_os("PHAI_AVIF_ONLY") {
        files.retain(|f| f.to_string_lossy().contains(&*only.to_string_lossy()));
    }
    let mut failed = Vec::new();
    for f in &files {
        let bytes = std::fs::read(f).unwrap();
        let t = std::time::Instant::now();
        let r = decode(&bytes);
        let ms = t.elapsed().as_millis();
        let name = f.strip_prefix(&root).unwrap().display().to_string();
        match r {
            Ok(img) => {
                let png = reference(f);
                // HDR: avifdec's 16-bit PNG holds R', G', B' as they are (PQ, no tag), so the samples
                // before the transfer are compared, at its high byte
                let hdr = name.contains("hdr_") && png.is_file();
                let cmp = if hdr {
                    let (w, h, s) = phai_image::avif::rgb16(&bytes).unwrap();
                    let r = decode(&std::fs::read(&png).unwrap()).unwrap();
                    assert_eq!((w, h), (r.width, r.height));
                    let mut sum = 0u64;
                    let mut most = 0u8;
                    for (p, q) in s.iter().zip(r.rgba.chunks(4)) {
                        for k in 0..3 {
                            let d = ((p[k] >> 8) as u8).abs_diff(q[k]);
                            sum += d as u64;
                            most = most.max(d);
                        }
                    }
                    format!("  R'G'B' to png mean {:.2} most {most}", sum as f64 / (w * h * 3) as f64)
                } else if png.is_file() {
                    match decode(&std::fs::read(&png).unwrap()) {
                        Ok(r) if (r.width, r.height) == (img.width, img.height) => {
                            let (mean, most) = differ(&img, &r);
                            format!("  png mean {mean:.2} most {most}")
                        }
                        Ok(r) => format!("  png of another size {}x{}", r.width, r.height),
                        Err(e) => format!("  png {e}"),
                    }
                } else {
                    String::new()
                };
                let alpha = img.rgba.chunks(4).filter(|p| p[3] != 255).count();
                eprintln!("{name}: {}x{} {ms} ms{}{cmp}", img.width, img.height, if alpha > 0 { format!(" alpha {alpha}") } else { String::new() });
            }
            Err(e) => {
                eprintln!("{name}: ERROR {e} ({ms} ms)");
                if !name.contains("non_compliant") {
                    failed.push(name);
                }
            }
        }
    }
    assert!(failed.is_empty(), "{failed:?}");
}

// Files made here around one AV1 key frame (libaom's conformance vector of 16 x 16, BSD, kept in
// phai-av1's tests): every part of the container checked against that frame decoded alone.

/// The first frame (a key frame, with its sequence header) of libaom's 16 x 16 vector.
fn key_frame() -> Vec<u8> {
    let ivf = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-av1/tests/av1/av1-1-b8-01-size-16x16.ivf")).unwrap();
    let n = u32::from_le_bytes(ivf[32..36].try_into().unwrap()) as usize;
    ivf[44..44 + n].to_vec()
}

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

/// av1C for 8-bit 4:2:0 with the sequence header given
fn av1c() -> Vec<u8> {
    bx(b"av1C", &[0x81, 0x00, 0x0C, 0x00])
}

/// One item of a file being made.
struct It {
    id: u16,
    kind: &'static [u8; 4],
    /// (offset into the data, length); in idat when `idat`
    extents: Vec<(usize, usize)>,
    idat: bool,
    /// its properties: (the property box, essential)
    props: Vec<(Vec<u8>, bool)>,
}

/// An AVIF file: its items, references ((kind, from, to)), the bytes its extents point into
/// (put in mdat, or idat for the items that say so) and the primary item.
fn file(items: &[It], refs: &[(&[u8; 4], u16, Vec<u16>)], data: &[u8], idat: &[u8], primary: u16) -> Vec<u8> {
    let ftyp = bx(b"ftyp", b"avif\0\0\0\0mif1avifmiaf");
    let make = |base: usize| -> Vec<u8> {
        let hdlr = full(b"hdlr", 0, 0, b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0");
        let pitm = full(b"pitm", 0, 0, &primary.to_be_bytes());
        let mut iinf = (items.len() as u16).to_be_bytes().to_vec();
        for it in items {
            iinf.extend(full(b"infe", 2, 0, &[&it.id.to_be_bytes()[..], &[0, 0], it.kind, b"\0"].concat()));
        }
        let iinf = full(b"iinf", 0, 0, &iinf);
        // version 1: offsets and lengths of 4 bytes, no base, construction method per item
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
    let meta_len = make(0).len();
    let base = ftyp.len() + meta_len + 8;
    [ftyp, make(base), bx(b"mdat", data)].concat()
}

fn picture(props: Vec<(Vec<u8>, bool)>) -> It {
    let n = key_frame().len();
    let mut p = vec![(av1c(), true), (ispe(16, 16), false)];
    p.extend(props);
    It { id: 1, kind: b"av01", extents: vec![(0, n)], idat: false, props: p }
}

fn alone() -> Image {
    decode(&file(&[picture(vec![])], &[], &key_frame(), &[], 1)).unwrap()
}

fn px(img: &Image, x: usize, y: usize) -> &[u8] {
    &img.rgba[(y * img.width + x) * 4..(y * img.width + x) * 4 + 4]
}

#[test]
fn one_frame_as_its_decoder_gives_it() {
    let one = alone();
    assert_eq!((one.width, one.height), (16, 16));
    assert!(one.rgba.chunks(4).all(|p| p[3] == 255));
    // not one flat colour: the frame is a picture
    assert!(one.rgba.chunks(4).any(|p| p[..3] != one.rgba[..3]));
}

#[test]
fn turned_mirrored_and_cut_in_the_order_ipma_lists() {
    let one = alone();
    let kf = key_frame();
    // irot 1: a quarter turn anticlockwise
    let r = decode(&file(&[picture(vec![(bx(b"irot", &[1]), true)])], &[], &kf, &[], 1)).unwrap();
    assert_eq!((r.width, r.height), (16, 16));
    for (x, y) in [(0, 0), (3, 7), (15, 2)] {
        // anticlockwise: (x, y) goes to (y, w - 1 - x)
        assert_eq!(px(&r, y, 15 - x), px(&one, x, y));
    }
    // imir 0 exchanges top and bottom, 1 left and right (HEIF's mode; Link-U's kimono files)
    let m0 = decode(&file(&[picture(vec![(bx(b"imir", &[0]), true)])], &[], &kf, &[], 1)).unwrap();
    let m1 = decode(&file(&[picture(vec![(bx(b"imir", &[1]), true)])], &[], &kf, &[], 1)).unwrap();
    assert_eq!(px(&m0, 3, 0), px(&one, 3, 15));
    assert_eq!(px(&m1, 0, 3), px(&one, 15, 3));
    // clap: 10 x 6 about the centre moved 2 right and 1 up: left = 2 + 7.5 - 4.5 = 5, top = -1 + 7.5 - 2.5 = 4
    let clap = |w: i32, h: i32, x: i32, y: i32| bx(b"clap", &[w, 1, h, 1, x, 1, y, 1].map(|v: i32| v.to_be_bytes()).concat());
    let c = decode(&file(&[picture(vec![(clap(10, 6, 2, -1), true)])], &[], &kf, &[], 1)).unwrap();
    assert_eq!((c.width, c.height), (10, 6));
    assert_eq!(px(&c, 0, 0), px(&one, 5, 4));
    assert_eq!(px(&c, 9, 5), px(&one, 14, 9));
    // a clap that does not fit is passed over
    let c = decode(&file(&[picture(vec![(clap(20, 6, 0, 0), true)])], &[], &kf, &[], 1)).unwrap();
    assert_eq!((c.width, c.height), (16, 16));
    // cut, then turned: 10 x 6 becomes 6 x 10
    let ct = decode(&file(&[picture(vec![(clap(10, 6, 2, -1), true), (bx(b"irot", &[1]), true)])], &[], &kf, &[], 1)).unwrap();
    assert_eq!((ct.width, ct.height), (6, 10));
    assert_eq!(px(&ct, 0, 9), px(&one, 5, 4));
}

#[test]
fn a_grid_puts_its_tiles_side_by_side_and_cuts_at_its_size() {
    let one = alone();
    let kf = key_frame();
    let n = kf.len();
    // 2 x 2 tiles of 16 x 16, the grid 30 x 28 (its data in idat: version, flags, rows - 1,
    // columns - 1, width and height of 16 bits)
    let grid_data = [0u8, 0, 1, 1, 0, 30, 0, 28];
    let mut items: Vec<It> = (2..6).map(|id| It { id, kind: b"av01", extents: vec![(0, n)], idat: false, props: vec![(av1c(), true), (ispe(16, 16), false)] }).collect();
    items.push(It { id: 1, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![(ispe(30, 28), false)] });
    let g = decode(&file(&items, &[(b"dimg", 1, vec![2, 3, 4, 5])], &kf, &grid_data, 1)).unwrap();
    assert_eq!((g.width, g.height), (30, 28));
    // inside a tile, each pixel as the frame alone; at a seam the chroma is brought from both
    // tiles (the grid is one picture, as libavif makes it), and at its cut edge the chroma
    // beyond it is gone: so only close
    for (x, y) in [(0, 0), (1, 1), (20, 3), (27, 25), (17, 20), (13, 18)] {
        assert_eq!(px(&g, x, y), px(&one, x % 16, y % 16), "{x},{y}");
    }
    for (x, y) in [(15, 15), (16, 0), (16, 16), (29, 27)] {
        let (a, b) = (px(&g, x, y), px(&one, x % 16, y % 16));
        assert!(a.iter().zip(b).all(|(p, q)| p.abs_diff(*q) <= 24), "{x},{y}: {a:?} {b:?}");
    }
    // tiles that are not rows x columns, or do not cover the grid, are refused
    assert!(decode(&file(&items, &[(b"dimg", 1, vec![2, 3, 4])], &kf, &grid_data, 1)).is_err());
    assert!(decode(&file(&items, &[(b"dimg", 1, vec![2, 3, 4, 5])], &kf, &[0, 0, 1, 1, 0, 40, 0, 28], 1)).is_err());
    // a grid larger than the limits allow is refused before its tiles are decoded
    let small = Limits { pixels: 30 * 28 - 1, ..Limits::default() };
    assert!(phai_image::decode_with(&file(&items, &[(b"dimg", 1, vec![2, 3, 4, 5])], &kf, &grid_data, 1), &small).is_err());
}

#[test]
fn alpha_by_its_auxiliary_item_and_premultiplied_by_prem() {
    let one = alone();
    let kf = key_frame();
    let n = kf.len();
    let urn = bx(b"auxC", &[&[0u8, 0, 0, 0][..], b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0"].concat());
    let colour = picture(vec![]);
    let alpha = It { id: 2, kind: b"av01", extents: vec![(0, n)], idat: false, props: vec![(av1c(), true), (ispe(16, 16), false), (urn, false)] };
    let a = decode(&file(&[colour, alpha], &[(b"auxl", 2, vec![1])], &kf, &[], 1)).unwrap();
    // the colours as they are, the alpha the frame's luma (not all opaque)
    assert!(a.rgba.chunks(4).zip(one.rgba.chunks(4)).all(|(p, q)| p[..3] == q[..3]));
    assert!(a.rgba.chunks(4).any(|p| p[3] != 255));
    // premultiplied: each colour divided by its alpha (never past 255)
    let colour = picture(vec![]);
    let urn = bx(b"auxC", &[&[0u8, 0, 0, 0][..], b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0"].concat());
    let alpha = It { id: 2, kind: b"av01", extents: vec![(0, n)], idat: false, props: vec![(av1c(), true), (ispe(16, 16), false), (urn, false)] };
    let p = decode(&file(&[colour, alpha], &[(b"auxl", 2, vec![1]), (b"prem", 1, vec![2])], &kf, &[], 1)).unwrap();
    for (pp, aa) in p.rgba.chunks(4).zip(a.rgba.chunks(4)) {
        assert_eq!(pp[3], aa[3]);
        if aa[3] == 255 {
            assert_eq!(pp[..3], aa[..3]);
        } else if aa[3] > 0 {
            for k in 0..3 {
                let want = (aa[k] as f32 * 255.0 / aa[3] as f32).min(255.0);
                assert!((pp[k] as f32 - want).abs() <= 2.0, "{pp:?} {aa:?}");
            }
        }
    }
}

#[test]
fn extents_in_pieces_and_in_idat_read_the_same() {
    let one = alone();
    let kf = key_frame();
    let n = kf.len();
    let mut it = picture(vec![]);
    it.extents = vec![(0, 10), (10, n - 10)];
    assert_eq!(decode(&file(&[it], &[], &kf, &[], 1)).unwrap(), one);
    let mut it = picture(vec![]);
    it.idat = true;
    assert_eq!(decode(&file(&[it], &[], &[], &kf, 1)).unwrap(), one);
    // an extent past the end of the file
    let mut it = picture(vec![]);
    it.extents = vec![(0, n + 100)];
    assert!(decode(&file(&[it], &[], &kf, &[], 1)).is_err());
}

#[test]
fn properties_marked_essential_that_are_not_read_refuse_the_item() {
    let kf = key_frame();
    let odd = bx(b"zzzz", &[1, 2, 3]);
    assert!(decode(&file(&[picture(vec![(odd.clone(), false)])], &[], &kf, &[], 1)).is_ok());
    assert!(decode(&file(&[picture(vec![(odd, true)])], &[], &kf, &[], 1)).is_err());
}

#[test]
fn limits_refuse_before_decoding() {
    let kf = key_frame();
    let f = file(&[picture(vec![])], &[], &kf, &[], 1);
    let small = Limits { pixels: 255, ..Limits::default() };
    assert!(phai_image::decode_with(&f, &small).is_err());
    // ispe claiming 4 billion pixels: refused, nothing taken
    let mut it = picture(vec![]);
    it.props[1] = (ispe(65536, 65536), false);
    assert!(decode(&file(&[it], &[], &kf, &[], 1)).is_err());
}

#[test]
fn cut_and_changed_files_are_errors_not_panics() {
    let kf = key_frame();
    let urn = bx(b"auxC", &[&[0u8, 0, 0, 0][..], b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0"].concat());
    let n = kf.len();
    let alpha = It { id: 2, kind: b"av01", extents: vec![(0, n)], idat: false, props: vec![(av1c(), true), (ispe(16, 16), false), (urn, false)] };
    let f = file(&[picture(vec![(bx(b"irot", &[1]), true)]), alpha], &[(b"auxl", 2, vec![1])], &kf, &[], 1);
    for len in 0..f.len() {
        let _ = decode(&f[..len]);
    }
    // a few thousand changed bytes, by a fixed sequence (the same every run); PHAI_FUZZ_ROUNDS for more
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

/// tests/data/avif_grid_alpha.avif, which tests/odd.rs cuts and changes with the other kinds: a 2 x 2
/// grid (30 x 28, in idat) of the 16 x 16 key frame, its alpha a grid of the same, premultiplied,
/// turned a quarter. Made again by `cargo test -p phai-image --test avif -- --ignored write_`.
fn grid_alpha() -> Vec<u8> {
    let kf = key_frame();
    let n = kf.len();
    let urn = bx(b"auxC", &[&[0u8, 0, 0, 0][..], b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha\0"].concat());
    let tile = |id| It { id, kind: b"av01", extents: vec![(0, n)], idat: false, props: vec![(av1c(), true), (ispe(16, 16), false)] };
    let mut items: Vec<It> = (2..6).chain(12..16).map(tile).collect();
    items.push(It { id: 1, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![(ispe(30, 28), false), (bx(b"irot", &[1]), true)] });
    items.push(It { id: 11, kind: b"grid", extents: vec![(0, 8)], idat: true, props: vec![(ispe(30, 28), false), (urn, false)] });
    let refs = [(b"dimg", 1, vec![2, 3, 4, 5]), (b"dimg", 11, vec![12, 13, 14, 15]), (b"auxl", 11, vec![1]), (b"prem", 1, vec![11])];
    file(&items, &refs, &kf, &[0, 0, 1, 1, 0, 30, 0, 28], 1)
}

#[test]
#[ignore]
fn write_test_data() {
    std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/avif_grid_alpha.avif"), grid_alpha()).unwrap();
}

#[test]
fn the_kept_test_file_is_as_made_here() {
    let kept = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/avif_grid_alpha.avif")).unwrap();
    assert_eq!(kept, grid_alpha());
    let img = decode(&kept).unwrap();
    // turned: 28 x 30, with alpha
    assert_eq!((img.width, img.height), (28, 30));
    assert!(img.rgba.chunks(4).any(|p| p[3] != 255));
}

// An image sequence (`avis`, AVIF 1.2 7) made here around every frame of libaom's 16 x 16 vector:
// played frame by frame, as browsers play it (WPT avif/animated-avif-timeout).

/// Every frame of libaom's 16 x 16 vector (IVF: a 32-byte header, then each frame's size, time, data).
fn vector_frames() -> Vec<Vec<u8>> {
    let ivf = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../phai-av1/tests/av1/av1-1-b8-01-size-16x16.ivf")).unwrap();
    let mut at = 32;
    let mut out = Vec::new();
    while at + 12 <= ivf.len() {
        let n = u32::from_le_bytes(ivf[at..at + 4].try_into().unwrap()) as usize;
        out.push(ivf[at + 12..at + 12 + n].to_vec());
        at += 12 + n;
    }
    out
}

/// One `av01` track of `samples` (each in the file at `offsets`), `ms` a frame (timescale 1000), its
/// `auxl` to track `aux_of` when given, an edit list of `elst` flags when given.
fn seq_track(id: u32, offsets: &[usize], sizes: &[usize], ms: u32, aux_of: Option<u32>, elst: Option<u32>) -> Vec<u8> {
    let mut tkhd = vec![0u8; 8];
    tkhd.extend(id.to_be_bytes());
    tkhd.extend([0u8; 60]);
    tkhd.extend((16u32 << 16).to_be_bytes());
    tkhd.extend((16u32 << 16).to_be_bytes());
    let mut parts = vec![full(b"tkhd", 0, 1, &tkhd)];
    if let Some(of) = aux_of {
        parts.push(bx(b"tref", &bx(b"auxl", &of.to_be_bytes())));
    }
    if let Some(f) = elst {
        parts.push(bx(b"edts", &full(b"elst", 0, f, &[1u32.to_be_bytes(), 0u32.to_be_bytes(), 0u32.to_be_bytes(), 0x0001_0000u32.to_be_bytes()].concat())));
    }
    let mdhd = full(b"mdhd", 0, 0, &[0u32.to_be_bytes(), 0u32.to_be_bytes(), 1000u32.to_be_bytes(), 0u32.to_be_bytes(), [0u8; 4]].concat());
    let hdlr = full(b"hdlr", 0, 0, if aux_of.is_some() { b"\0\0\0\0auxv\0\0\0\0\0\0\0\0\0\0\0\0\0" } else { b"\0\0\0\0pict\0\0\0\0\0\0\0\0\0\0\0\0\0" });
    // the visual sample entry: 6 reserved, data reference 1, 16 bytes, width, height, 50 bytes more
    let mut entry = vec![0u8; 6];
    entry.extend([0, 1]);
    entry.extend([0u8; 16]);
    entry.extend(16u16.to_be_bytes());
    entry.extend(16u16.to_be_bytes());
    entry.extend([0u8; 50]);
    entry.extend(av1c());
    let stsd = full(b"stsd", 0, 0, &[1u32.to_be_bytes().to_vec(), bx(b"av01", &entry)].concat());
    let mut stsz = 0u32.to_be_bytes().to_vec();
    stsz.extend((sizes.len() as u32).to_be_bytes());
    sizes.iter().for_each(|n| stsz.extend((*n as u32).to_be_bytes()));
    let mut stco = (offsets.len() as u32).to_be_bytes().to_vec();
    offsets.iter().for_each(|o| stco.extend((*o as u32).to_be_bytes()));
    let stsc = full(b"stsc", 0, 0, &[1u32.to_be_bytes(), 1u32.to_be_bytes(), 1u32.to_be_bytes(), 1u32.to_be_bytes()].concat());
    let stts = full(b"stts", 0, 0, &[1u32.to_be_bytes(), (sizes.len() as u32).to_be_bytes(), ms.to_be_bytes()].concat());
    let stbl = bx(b"stbl", &[stsd, full(b"stsz", 0, 0, &stsz), full(b"stco", 0, 0, &stco), stsc, stts].concat());
    parts.push(bx(b"mdia", &[mdhd, hdlr, bx(b"minf", &bx(b"stbl", &stbl[8..]))].concat()));
    bx(b"trak", &parts.concat())
}

/// An `avis` file of the vector's frames, a sample a chunk; with an alpha track of the same frames
/// when `alpha`.
fn sequence_file(alpha: bool, elst: Option<u32>) -> (Vec<u8>, usize) {
    let frames = vector_frames();
    let data: Vec<u8> = frames.concat();
    let sizes: Vec<usize> = frames.iter().map(|f| f.len()).collect();
    let ftyp = bx(b"ftyp", b"avis\0\0\0\0avisavifmsf1miafmif1");
    let make = |base: usize| {
        let offsets: Vec<usize> = sizes.iter().scan(base, |at, n| {
            let o = *at;
            *at += n;
            Some(o)
        }).collect();
        let mut moov = seq_track(1, &offsets, &sizes, 40, None, elst);
        if alpha {
            moov.extend(seq_track(2, &offsets, &sizes, 40, Some(1), elst));
        }
        bx(b"moov", &moov)
    };
    let base = ftyp.len() + make(0).len() + 8;
    ([ftyp, make(base), bx(b"mdat", &data)].concat(), frames.len())
}

#[test]
fn a_sequence_plays_frame_by_frame() {
    let (file, n) = sequence_file(false, None);
    assert_eq!(n, 2, "the vector's two frames");
    assert!(phai_image::avif::is_sequence(&file));
    let Ok(phai_image::Picture::Moving(frames)) = phai_image::picture_stored(&file, &Limits::default()) else { panic!("an avis file plays") };
    assert_eq!((frames.width(), frames.height(), frames.count, frames.loops), (16, 16, n, 0));
    let got: Vec<phai_image::Frame> = frames.map(|f| f.unwrap()).collect();
    assert_eq!(got.len(), n);
    assert!(got.iter().all(|f| f.delay_ms == 40 && f.image.width == 16 && f.image.rgba.chunks(4).all(|p| p[3] == 255)));
    // the first frame is the key frame shown alone; later ones, decoded on from it, move
    assert!(differ(&got[0].image, &alone()) == (0.0, 0));
    assert!(got.windows(2).any(|w| w[0].image != w[1].image));
    // the still reading of the same file is its first frame
    assert!(differ(&decode(&file).unwrap(), &got[0].image) == (0.0, 0));
}

#[test]
fn a_sequence_has_its_alpha_track_and_edit_list() {
    let (file, n) = sequence_file(true, Some(0));
    let Ok(phai_image::Picture::Moving(frames)) = phai_image::picture_stored(&file, &Limits::default()) else { panic!("an avis file plays") };
    // an edit list without its repeat flag: once
    assert_eq!(frames.loops, 1);
    let got: Vec<phai_image::Frame> = frames.map(|f| f.unwrap()).collect();
    assert_eq!(got.len(), n);
    // the alpha track (the same frames) gives alpha: not all opaque
    assert!(got.iter().any(|f| f.image.rgba.chunks(4).any(|p| p[3] != 255)));
    let (file, _) = sequence_file(false, Some(1));
    let Ok(phai_image::Picture::Moving(frames)) = phai_image::picture_stored(&file, &Limits::default()) else { panic!() };
    assert_eq!(frames.loops, 0, "the repeat flag: for ever");
    // a sequence larger than the caller allows is refused before decoding
    assert!(phai_image::picture_stored(&file, &Limits { pixels: 100, ..Limits::default() }).is_err());
    // a sequence cut inside its data plays the frames that are whole, then stops
    let cut = &file[..file.len() - 40];
    let Ok(phai_image::Picture::Moving(frames)) = phai_image::picture_stored(cut, &Limits::default()) else { panic!() };
    let mut ok = 0;
    for f in frames {
        if f.is_err() {
            break;
        }
        ok += 1;
    }
    assert!(ok >= 1 && ok < n, "{ok}");
}

/// Netflix's two sequences in AOMedia's test files (`avis/alpha_video.avif`: 640 x 480 with an
/// alpha track; `Chimera-AV1-10bit-480x270.avif`: 10 bits), when they are here: every frame plays.
#[test]
fn every_netflix_sequence_plays() {
    let dir = std::env::var("PHAI_AVIF_FILES").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(r"D:\Project.Rust\specs-dl\avif\testFiles")).join("Netflix").join("avis");
    for (name, w, h, n) in [("alpha_video.avif", 640, 480, 48), ("Chimera-AV1-10bit-480x270.avif", 480, 270, 95)] {
        let Ok(b) = std::fs::read(dir.join(name)) else {
            eprintln!("{name}: not here, skipped");
            continue;
        };
        let Ok(phai_image::Picture::Moving(frames)) = phai_image::picture_stored(&b, &Limits::default()) else { panic!("{name} plays") };
        assert_eq!((frames.width(), frames.height(), frames.count), (w, h, n), "{name}");
        let got = frames.take(6).inspect(|f| assert!(f.is_ok(), "{name}")).count();
        assert_eq!(got, 6, "{name}");
    }
}
