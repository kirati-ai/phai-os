//! Colour management (src/icc.rs) checked against littleCMS 2.19 (through Pillow 12.3's
//! ImageCms): each picture of make_icc.py carries a profile of another kind, and NAME.icc.rgba is
//! what littleCMS turns its colours to in sRGB.

use phai_image::{decode, decode_stored, Limits};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

/// sRGB 8 bits back to linear light.
fn linear(v: u8) -> f64 {
    let e = v as f64 / 255.0;
    if e <= 0.040_45 { e / 12.92 } else { ((e + 0.055) / 1.055).powf(2.4) }
}

/// Every channel within `most` steps of littleCMS's or else within `light` (a share of white) in
/// linear light: near black sRGB's curve is so steep that 0.3 % of white is 11 steps, and there
/// two ways of interpolating a table differ by that much.
fn check(name: &str, most: i32, light: f64) {
    let img = decode(&data(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let want = data(&format!("{name}.icc.rgba"));
    assert_eq!(img.rgba.len(), want.len(), "{name}");
    let (mut steps, mut worst, mut changed) = (0, 0f64, 0);
    let stored = decode_stored(&data(name), &Limits::default()).unwrap();
    // where a reference decoder's colours as stored are given, only the pixels both read alike
    let same = std::fs::read(format!("{}/tests/data/{name}.stored.rgba", env!("CARGO_MANIFEST_DIR"))).ok();
    for (i, (a, b)) in img.rgba.iter().zip(&want).enumerate() {
        if same.as_ref().is_some_and(|s| s[i / 4 * 4..i / 4 * 4 + 3] != stored.rgba[i / 4 * 4..i / 4 * 4 + 3]) {
            continue;
        }
        if i % 4 == 3 {
            assert_eq!(a, b, "{name}: alpha");
            continue;
        }
        let (d, l) = ((*a as i32 - *b as i32).abs(), (linear(*a) - linear(*b)).abs());
        steps = steps.max(d);
        if *a == 0 || *a == 255 {
            // out of sRGB's gamut (exactly so by the profile's own numbers, as the unit test
            // the_grid_follows_the_profile checks): littleCMS's grid, its points clipped before
            // interpolating, lifts such a colour off the edge
            assert!(d <= 25, "{name}: {d} steps at the edge");
        } else if d > most {
            worst = worst.max(l);
        }
        if stored.rgba[i] != *a {
            changed += 1;
        }
    }
    let n = img.rgba.len() / 4 * 3;
    println!("{name}: {steps} steps, past {most} steps {worst:.4} of white in light, changed from stored: {changed} of {n}");
    assert!(worst <= light, "{name}: {steps} steps, {worst:.4} in light");
    assert!(changed > n / 4, "{name}: the profile did little ({changed})");
}

#[test]
fn matrix_profiles_as_littlecms_turns_them() {
    for name in ["icc_wide_gamma.png", "icc_p3_para.png", "icc_romm_para.png", "icc_bt2020_table.png", "icc_gray.png"] {
        check(name, 1, 0.0);
    }
}

#[test]
fn table_profiles_as_littlecms_turns_them() {
    // both through a grid of 33 points, tetrahedral; littleCMS's grid clips each point to
    // 0..1 first, phai-image's after interpolating (closer to the profile itself, as the unit test
    // the_grid_follows_the_profile shows)
    for name in ["icc_lut16_lab.png", "icc_mab_clut.png", "icc_mab_matrix.png"] {
        check(name, 2, 0.01);
    }
}

#[test]
fn every_kind_that_carries_a_profile() {
    // the JPEG as phai-image decodes it and as libjpeg does differ by a step or two first
    for name in ["icc_p3_para.webp", "icc_p3_para.tif", "icc_wide_gamma.jpg"] {
        check(name, 2, 0.01);
    }
}

#[test]
fn cmyk_through_its_profile() {
    for name in ["icc_cmyk_lut8.tif", "icc_cmyk_mab.tif", "icc_cmyk_lut8.jpg", "icc_cmyk_mab.jpg"] {
        check(name, 2, 0.01);
    }
}

#[test]
fn an_srgb_profile_changes_nothing() {
    // orient6.jpg carries Pillow's sRGB profile: no colour moves
    let b = data("orient6.jpg");
    assert!(phai_image::info(&b).icc.is_some());
    assert!(phai_image::colours(&b).is_none());
    assert_eq!(decode(&b).unwrap(), decode_stored(&b, &Limits::default()).unwrap());
}


#[test]
fn pngs_own_colour_chunks() {
    // gAMA, gAMA with cHRM, cICP (P3, BT.2020, narrow range), in PNG's order: cICP before iCCP
    for name in ["png_gama18.png", "png_chrm_gama.png", "png_cicp_p3.png", "png_cicp_2020.png", "png_cicp_narrow.png", "png_cicp_over_iccp.png"] {
        check(name, 1, 0.0);
    }
    // a cICP of PQ before an iCCP: once it gave way to the profile, as PQ was not read; now it is
    // read (high dynamic range, below), and as PNG's order says it wins: no profile is used
    let b = data("png_pq_gives_way.png");
    assert!(phai_image::colours(&b).is_none());
    assert_ne!(decode(&b).unwrap().rgba, data("png_pq_gives_way.png.icc.rgba"), "the profile was used");
    // a gAMA of 1/2.2 alone is sRGB, as browsers take it: nothing changes
    let b = data("png_gama22.png");
    assert_eq!(phai_image::png::colours(&b).gamma, Some(45455));
    assert!(phai_image::colours(&b).is_none());
    assert_eq!(decode(&b).unwrap(), decode_stored(&b, &Limits::default()).unwrap());
}

/// A 16-bit RGB PNG of the pixels given, with a cICP chunk.
fn png16(w: usize, px: &[[u16; 3]], cicp: [u8; 4]) -> Vec<u8> {
    let chunk = |kind: &[u8; 4], body: &[u8]| {
        let mut c = (body.len() as u32).to_be_bytes().to_vec();
        let start = c.len();
        c.extend_from_slice(kind);
        c.extend_from_slice(body);
        let crc = phai_gzip::crc32(&c[start..]);
        c.extend_from_slice(&crc.to_be_bytes());
        c
    };
    let h = px.len() / w;
    let mut ihdr = (w as u32).to_be_bytes().to_vec();
    ihdr.extend((h as u32).to_be_bytes());
    ihdr.extend([16, 2, 0, 0, 0]);
    let mut raw = Vec::new();
    for row in px.chunks(w) {
        raw.push(0);
        for p in row {
            for v in p {
                raw.extend(v.to_be_bytes());
            }
        }
    }
    [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &ihdr), chunk(b"cICP", &cicp), chunk(b"IDAT", &phai_gzip::zlib(&raw)), chunk(b"IEND", &[])].concat()
}

/// PNG's cICP of PQ and HLG (PNG Third Edition, BT.2100): made light at BT.2408's white (203
/// cd/m2), tone mapped and shown as sRGB, as AVIF's HDR is; narrow range by its flag.
#[test]
fn pngs_high_dynamic_range_by_cicp() {
    let v = |e: f64| (e * 65535.0).round() as u16;
    // PQ in BT.2020: 203 cd/m2 grey (0.58069) is white; 100 cd/m2 (0.5081) is 100/203 of it,
    // sRGB 186; black is black. Nothing past white: no tone mapping.
    let img = phai_image::decode(&png16(3, &[[v(0.58069); 3], [v(0.5081); 3], [0; 3]], [9, 16, 0, 1])).unwrap();
    let px = |i: usize| &img.rgba[i * 4..i * 4 + 4];
    assert!(px(0)[..3].iter().all(|&c| c >= 254), "{:?}", px(0));
    assert!(px(1)[..3].iter().all(|&c| (184..=188).contains(&c)), "{:?}", px(1));
    assert_eq!(px(2), [0, 0, 0, 255]);
    // a grey stays grey through BT.2020's primaries
    assert!(px(1)[0].abs_diff(px(1)[1]) <= 1 && px(1)[1].abs_diff(px(1)[2]) <= 1);
    // past white (1000 cd/m2 beside 203): the brightest rolled into white, 203 kept below the knee
    // only by its own share, never brighter than white
    let img = phai_image::decode(&png16(2, &[[v(0.7518); 3], [v(0.58069); 3]], [9, 16, 0, 1])).unwrap();
    assert!(img.rgba[..3].iter().all(|&c| c >= 250), "{:?}", &img.rgba[..4]);
    assert!(img.rgba[4] < img.rgba[0], "{:?}", img.rgba);
    // HLG: 75 % is near SDR's white on a 1000 cd/m2 display (BT.2408)
    let img = phai_image::decode(&png16(1, &[[v(0.75); 3]], [9, 18, 0, 1])).unwrap();
    assert!(img.rgba[..3].iter().all(|&c| c >= 250), "{:?}", img.rgba);
    // narrow range: 940 of 1023 (at 16 bits, 235 << 8) is the top: PQ 1.0, far past white
    let top = 235u16 << 8;
    let img = phai_image::decode(&png16(2, &[[top; 3], [16 << 8; 3]], [9, 16, 0, 0])).unwrap();
    assert!(img.rgba[..3].iter().all(|&c| c >= 250) && img.rgba[4..7].iter().all(|&c| c == 0), "{:?}", img.rgba);
    // a PQ PNG with an iCCP besides: the cICP wins (PNG's order), no profile after it
    assert!(phai_image::colours(&png16(1, &[[v(0.5); 3]], [9, 16, 0, 1])).is_none());
}
