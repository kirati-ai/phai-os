//! What Phai Browser's Servo asks of phai-image (`picture_stored`, blueprint-rust ช5), and the
//! PNG cases WPT checks that a browser must read as the specification says: a tRNS key's bits
//! above the bit depth, fcTL before acTL, eXIf after the picture's data.

use phai_image::{picture, picture_stored, Limits, Picture};

/// A chunk: its length, its name, its body and a CRC of 0 (phai-image does not stop on a CRC, as
/// browsers show a picture whose IDAT's CRC is wrong: WPT png/errors).
fn chunk(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut c = (body.len() as u32).to_be_bytes().to_vec();
    c.extend_from_slice(name);
    c.extend_from_slice(body);
    c.extend_from_slice(&[0; 4]);
    c
}

/// Raw scanlines in a zlib stream of stored blocks.
fn zlib(raw: &[u8]) -> Vec<u8> {
    let mut z = vec![0x78, 0x01, 1];
    z.extend_from_slice(&(raw.len() as u16).to_le_bytes());
    z.extend_from_slice(&(!(raw.len() as u16)).to_le_bytes());
    z.extend_from_slice(raw);
    let (mut a, mut b) = (1u32, 0u32);
    for &x in raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    z
}

fn ihdr(w: u32, h: u32, depth: u8, colour: u8) -> Vec<u8> {
    let mut b = w.to_be_bytes().to_vec();
    b.extend_from_slice(&h.to_be_bytes());
    b.extend_from_slice(&[depth, colour, 0, 0, 0]);
    chunk(b"IHDR", &b)
}

fn png(chunks: &[Vec<u8>]) -> Vec<u8> {
    let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
    for c in chunks {
        p.extend_from_slice(c);
    }
    p.extend_from_slice(&chunk(b"IEND", b""));
    p
}

fn fctl(seq: u32, w: u32, h: u32) -> Vec<u8> {
    let mut b = seq.to_be_bytes().to_vec();
    for v in [w, h, 0, 0] {
        b.extend_from_slice(&v.to_be_bytes());
    }
    b.extend_from_slice(&[0, 10, 0, 100, 0, 0]);
    chunk(b"fcTL", &b)
}

fn still(p: &[u8]) -> phai_image::Image {
    match picture_stored(p, &Limits::default()).unwrap() {
        Picture::Still(i) => i,
        Picture::Moving(_) => panic!("read as moving"),
    }
}

#[test]
fn a_trns_key_is_compared_at_the_bit_depth() {
    // one red pixel, 8-bit RGB, the key 0xFFFF 0x0000 0x0000: red is transparent (WPT png/trns-chunk)
    let p = png(&[ihdr(1, 1, 8, 2), chunk(b"tRNS", &[0xff, 0xff, 0, 0, 0, 0]), chunk(b"IDAT", &zlib(&[0, 255, 0, 0]))]);
    assert_eq!(still(&p).rgba, [255, 0, 0, 0]);
    // a 16-bit key is compared whole
    let p = png(&[ihdr(1, 1, 16, 2), chunk(b"tRNS", &[0xff, 0xff, 0, 0, 0, 0]), chunk(b"IDAT", &zlib(&[0, 0, 255, 0, 0, 0, 0]))]);
    assert_eq!(still(&p).rgba[3], 255, "0x00FF is not 0xFFFF");
}

#[test]
fn fctl_before_actl_still_animates() {
    // WPT png/apng/fcTL-acTL-ordering: fcTL, acTL, IDAT, fcTL, fdAT
    let red = zlib(&[0, 255, 0, 0]);
    let mut fdat = 2u32.to_be_bytes().to_vec();
    fdat.extend_from_slice(&zlib(&[0, 0, 255, 0]));
    let mut actl = 2u32.to_be_bytes().to_vec();
    actl.extend_from_slice(&1u32.to_be_bytes());
    let p = png(&[ihdr(1, 1, 8, 2), fctl(0, 1, 1), chunk(b"acTL", &actl), chunk(b"IDAT", &red), fctl(1, 1, 1), chunk(b"fdAT", &fdat)]);
    let Picture::Moving(frames) = picture_stored(&p, &Limits::default()).unwrap() else { panic!("read as still") };
    assert_eq!(frames.loops, 1);
    let f: Vec<_> = frames.map(|f| f.unwrap().image.rgba).collect();
    assert_eq!(f, [vec![255, 0, 0, 255], vec![0, 255, 0, 255]]);
    // fcTL without any acTL: a still picture
    let p = png(&[ihdr(1, 1, 8, 2), fctl(0, 1, 1), chunk(b"IDAT", &red)]);
    assert_eq!(still(&p).rgba, [255, 0, 0, 255]);
}

/// A TIFF block (EXIF's body) saying orientation `o`.
fn exif(o: u16) -> Vec<u8> {
    let mut t = b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01".to_vec();
    t.extend_from_slice(&o.to_be_bytes());
    t.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    t
}

#[test]
fn a_still_picture_is_turned_upright_unless_its_exif_comes_late() {
    // 2 x 1: red, green
    let idat = chunk(b"IDAT", &zlib(&[0, 255, 0, 0, 0, 255, 0]));
    // orientation 6 (turned a quarter clockwise to show): 1 x 2, red on top
    let early = still(&png(&[ihdr(2, 1, 8, 2), chunk(b"eXIf", &exif(6)), idat.clone()]));
    assert_eq!((early.width, early.height), (1, 2));
    assert_eq!(early.rgba, [255, 0, 0, 255, 0, 255, 0, 255]);
    // eXIf after IDAT is not used (WPT css-images image-orientation-exif-png)
    let late = still(&png(&[ihdr(2, 1, 8, 2), idat.clone(), chunk(b"eXIf", &exif(6))]));
    assert_eq!((late.width, late.height), (2, 1));
}

#[test]
fn moving_and_still_kinds() {
    let data = |n: &str| std::fs::read(format!("{}/tests/data/{n}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    for (name, moving) in [("anim.png", true), ("rgb8.png", false), ("still.gif", true), ("anim_patch.gif", true), ("q90_420.jpg", false), ("lossless.webp", false)] {
        let b = data(name);
        let p = picture_stored(&b, &Limits::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(matches!(p, Picture::Moving(_)), moving, "{name}");
    }
    // the colours as stored: no ICC profile used
    let b = data("rgb8.png");
    assert_eq!(still(&b).rgba, phai_image::decode_stored(&b, &Limits::default()).unwrap().rgba);
    // a huge header refused before memory
    let p = png(&[ihdr(30000, 30000, 8, 6)]);
    assert!(picture_stored(&p, &Limits::default()).is_err());
}

fn still_of(p: Result<Picture<'_>, phai_image::Error>) -> phai_image::Image {
    match p {
        Ok(Picture::Still(img)) => img,
        _ => panic!("not a still picture"),
    }
}

/// `picture` (the browser's colour-managed reading) gives what `decode_with` gives for every
/// picture with a profile or colour chunk: matrix and curves (P3, ROMM, wide gamma), tables, grey,
/// Lab, CMYK, PNG's cICP, gAMA with cHRM; `picture_stored` what `decode_stored` gives.
#[test]
fn picture_manages_colours_as_decode_with() {
    let l = Limits::default();
    for name in [
        "icc_p3_para.png", "icc_p3_para.webp", "icc_romm_para.png", "icc_wide_gamma.jpg", "icc_wide_gamma.png", "icc_mab_matrix.png", "icc_mab_clut.png",
        "icc_lut16_lab.png", "icc_gray.png", "icc_bt2020_table.png", "icc_cmyk_lut8.jpg", "icc_cmyk_mab.jpg", "png_cicp_p3.png", "png_cicp_2020.png",
        "png_cicp_narrow.png", "png_cicp_over_iccp.png", "png_chrm_gama.png", "png_gama18.png", "png_gama22.png", "rgba8.png", "q90_420.jpg",
    ] {
        let b = std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let managed = still_of(picture(&b, &l));
        assert!(managed.rgba == phai_image::decode_with(&b, &l).unwrap().rgba, "{name}");
        let stored = still_of(picture_stored(&b, &l));
        assert!(stored.rgba == phai_image::decode_stored(&b, &l).unwrap().rgba, "{name}");
        if name.starts_with("icc_p3") || name.starts_with("icc_wide") || name == "png_gama18.png" {
            assert!(managed.rgba != stored.rgba, "{name}: its profile changes its colours");
        }
    }
}

/// A moving picture's frames are managed too: an APNG given a gAMA of 1/1.8 has every frame
/// made sRGB by the same transform as a still one.
#[test]
fn picture_manages_every_frame() {
    let l = Limits::default();
    let b = std::fs::read(format!("{}/tests/data/anim.png", env!("CARGO_MANIFEST_DIR"))).unwrap();
    // gAMA 55556 (1/1.8) right after IHDR (8 + 25 bytes)
    let mut g = b[..33].to_vec();
    g.extend(chunk(b"gAMA", &55556u32.to_be_bytes()));
    g.extend_from_slice(&b[33..]);
    let t = phai_image::colours(&g).expect("a gamma of 1.8 is not sRGB");
    let (Ok(Picture::Moving(managed)), Ok(Picture::Moving(stored))) = (picture(&g, &l), picture_stored(&g, &l)) else { panic!("anim.png is moving") };
    let mut n = 0;
    for (m, s) in managed.zip(stored) {
        let (m, mut s) = (m.unwrap(), s.unwrap());
        t.apply(&mut s.image.rgba);
        assert!(m.image.rgba == s.image.rgba);
        n += 1;
    }
    assert!(n > 1);
}

/// A PNG cut inside its IDAT (a file still loading, or cut: WPT png/progressive) is shown with the
/// rows it holds, each with its final value (PNG 13.4), the rest transparent; interlaced or not,
/// the more of it there is, the more is shown; a file cut before any IDAT stays an error.
#[test]
fn a_cut_png_shows_what_it_holds() {
    for name in ["interlaced.png", "rgba8.png", "rgb8.png", "pal4.png", "gray16.png"] {
        let b = std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let full = still(&b);
        let idat = b.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        let len = u32::from_be_bytes(b[idat - 8..idat - 4].try_into().unwrap()) as usize;
        let mut shown_before = 0;
        for cut in (idat + 2..idat + len + 4).step_by((len / 40).max(1)).chain([idat + len + 4]) {
            let part = still(&b[..cut]);
            assert_eq!((part.width, part.height), (full.width, full.height), "{name} cut at {cut}");
            let mut shown = 0;
            for (p, f) in part.rgba.chunks(4).zip(full.rgba.chunks(4)) {
                if p == f {
                    shown += 1;
                } else {
                    assert_eq!(p, [0, 0, 0, 0], "{name} cut at {cut}: a pixel shown with a value not its own");
                }
            }
            assert!(shown >= shown_before, "{name} cut at {cut}: less shown with more data");
            shown_before = shown;
        }
        assert_eq!(shown_before, full.width * full.height, "{name}: whole at the end of its IDAT");
        assert!(picture_stored(&b[..idat - 8], &Limits::default()).is_err(), "{name}: no IDAT at all");
    }
}

/// A PNG larger than one batch of rows (they are inflated, unfiltered and made RGBA about 256 KiB at
/// a time, phai-gzip's reader): every filter type in turn, of every kind of row, the same pixels
/// as were written, across the batches' edges; cut anywhere, the whole rows before the cut.
#[test]
fn rows_in_batches_are_the_picture() {
    fn paeth(a: u8, b: u8, c: u8) -> u8 {
        let p = a as i16 + b as i16 - c as i16;
        let (pa, pb, pc) = ((p - a as i16).abs(), (p - b as i16).abs(), (p - c as i16).abs());
        if pa <= pb && pa <= pc { a } else if pb <= pc { b } else { c }
    }
    // (depth, colour, bytes a pixel for the filters, samples a pixel, palette)
    for (depth, colour, bpp, spp) in [(8u8, 6u8, 4usize, 4usize), (8, 2, 3, 3), (8, 3, 1, 1), (16, 0, 2, 1), (8, 4, 2, 2), (1, 0, 1, 1)] {
        let (w, h) = (1000usize, 300usize);
        let stride = (w * spp * depth as usize).div_ceil(8);
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as u8
        };
        // smooth rows with some noise, so every filter has work to do
        let rows: Vec<Vec<u8>> = (0..h).map(|y| (0..stride).map(|i| ((i * 3 + y * 5) as u8).wrapping_add(next() & 7)).collect()).collect();
        let mut raw = Vec::new();
        let zero = vec![0u8; stride];
        for (y, r) in rows.iter().enumerate() {
            let up = if y > 0 { &rows[y - 1] } else { &zero };
            let kind = (y % 5) as u8;
            raw.push(kind);
            for i in 0..stride {
                let a = if i >= bpp { r[i - bpp] } else { 0 };
                let c = if i >= bpp { up[i - bpp] } else { 0 };
                raw.push(r[i].wrapping_sub(match kind {
                    0 => 0,
                    1 => a,
                    2 => up[i],
                    3 => ((a as u16 + up[i] as u16) / 2) as u8,
                    _ => paeth(a, up[i], c),
                }));
            }
        }
        let mut chunks = vec![ihdr(w as u32, h as u32, depth, colour)];
        if colour == 3 {
            let plte: Vec<u8> = (0..=255u8).flat_map(|i| [i, 255 - i, i / 2]).collect();
            chunks.push(chunk(b"PLTE", &plte));
        }
        chunks.push(chunk(b"IDAT", &phai_gzip::zlib(&raw)));
        let file = png(&chunks);
        let got = still(&file);
        // what each pixel must be
        for (y, r) in rows.iter().enumerate() {
            for x in 0..w {
                let want: [u8; 4] = match (depth, colour) {
                    (8, 6) => [r[x * 4], r[x * 4 + 1], r[x * 4 + 2], r[x * 4 + 3]],
                    (8, 2) => [r[x * 3], r[x * 3 + 1], r[x * 3 + 2], 255],
                    (8, 3) => [r[x], 255 - r[x], r[x] / 2, 255],
                    (16, 0) => [r[x * 2], r[x * 2], r[x * 2], 255],
                    (8, 4) => [r[x * 2], r[x * 2], r[x * 2], r[x * 2 + 1]],
                    _ => {
                        let g = if (r[x / 8] >> (7 - x % 8)) & 1 == 1 { 255 } else { 0 };
                        [g, g, g, 255]
                    }
                };
                let o = (y * w + x) * 4;
                assert_eq!(got.rgba[o..o + 4], want, "depth {depth} colour {colour} at ({x}, {y})");
            }
        }
        // cut in the stream: the whole rows before the cut, the rest transparent
        let idat = file.windows(4).position(|v| v == b"IDAT").unwrap() + 4;
        let len = u32::from_be_bytes(file[idat - 8..idat - 4].try_into().unwrap()) as usize;
        for cut in [idat + 3, idat + len / 3, idat + len / 2 + 17, idat + len - 1] {
            let part = still(&file[..cut]);
            let whole_rows = part.rgba.chunks(w * 4).take_while(|r| r.iter().any(|&v| v != 0)).count();
            assert!(part.rgba[..whole_rows * w * 4] == got.rgba[..whole_rows * w * 4], "depth {depth} colour {colour} cut at {cut}");
            assert!(part.rgba[whole_rows * w * 4..].iter().all(|&v| v == 0), "depth {depth} colour {colour} cut at {cut}: a row shown after one not");
        }
    }
}

/// WPT png/progressive (the suite's own files, `PHAI_IMAGE_WPT=<servo/tests/wpt/tests>`; said and
/// skipped without it): every `-truncN.png` (cut after Adam7 pass N), read as a browser reads it,
/// has every pixel `-maskN.png` leaves visible as `-pass7.png` has it: 174 of 174, HDR ones (PQ with
/// cLLI) too, as their tone map comes from cLLI and not from the rows that have come.
#[test]
fn wpt_png_progressive() {
    let Ok(root) = std::env::var("PHAI_IMAGE_WPT") else {
        eprintln!("PHAI_IMAGE_WPT not set: WPT png/progressive skipped");
        return;
    };
    let dir = format!("{root}/png/progressive/support");
    let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).filter(|n| n.ends_with("-pass7.png")).collect();
    names.sort();
    let read = |f: &str| still(&std::fs::read(format!("{dir}/{f}")).unwrap());
    let mut checked = 0;
    for n in names {
        let base = n.trim_end_matches("-pass7.png");
        let full = read(&n);
        for k in 1..=6 {
            if !std::path::Path::new(&format!("{dir}/{base}-mask{k}.png")).exists() {
                continue;
            }
            let (mask, cut) = (read(&format!("{base}-mask{k}.png")), read(&format!("{base}-trunc{k}.png")));
            let wrong = cut.rgba.chunks(4).zip(full.rgba.chunks(4)).zip(mask.rgba.chunks(4)).filter(|((a, b), m)| m[3] == 0 && a != b).count();
            assert_eq!(wrong, 0, "{base} trunc{k}");
            checked += 1;
        }
    }
    assert!(checked >= 100, "{checked}");
}
