//! JPEG XR against what Windows' own JPEG XR codec (WIC) decodes the same files to: the w_*.jxr
//! files, written by WIC's encoder with every setting it offers (tests/data/make_jxr.ps1), and
//! their references from wic_decode.ps1.

use phai_image::decode;

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Pixels whose alpha differs, pixels whose colour differs, the largest colour difference.
fn differ(got: &[u8], want: &[u8]) -> (usize, usize, u8) {
    let (mut a, mut c, mut peak) = (0, 0, 0u8);
    for (g, w) in got.chunks(4).zip(want.chunks(4)) {
        if g[3] != w[3] {
            a += 1;
        }
        if w[3] > 0 && g[..3] != w[..3] {
            c += 1;
            for k in 0..3 {
                peak = peak.max(g[k].abs_diff(w[k]));
            }
        }
    }
    (a, c, peak)
}

fn check(files: &[(&str, (usize, usize, u8))]) {
    check_with(files, decode)
}

/// High dynamic range clipped at white, as Windows shows most of it.
fn clipped(b: &[u8]) -> Result<phai_image::Image, phai_image::Error> {
    phai_image::jxr::decode_hdr(b, usize::MAX, phai_image::jxr::Hdr::Clip)
}

fn check_with(files: &[(&str, (usize, usize, u8))], decode: fn(&[u8]) -> Result<phai_image::Image, phai_image::Error>) {
    let mut wrong = Vec::new();
    for &(file, most) in files {
        let want = data(&format!("{}.rgba", file.replace('.', "_")));
        match decode(&data(file)) {
            Err(e) => wrong.push(format!("{file}: {e}")),
            Ok(img) if img.rgba.len() != want.len() => wrong.push(format!("{file}: {}x{}, {} bytes where WIC gives {}", img.width, img.height, img.rgba.len(), want.len())),
            Ok(img) => {
                let d = differ(&img.rgba, &want);
                eprintln!("{file}: {}x{}, alpha differs {}, colour differs {}, largest {}", img.width, img.height, d.0, d.1, d.2);
                if d.0 > most.0 || d.1 > most.1 || d.2 > most.2 {
                    wrong.push(format!("{file}: {d:?}, at most {most:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

const EXACT: (usize, usize, u8) = (0, 0, 0);
/// Windows makes a 16-bit grey sample 8 bits by a rule of its own that rounds some up and some
/// down by place, not by value; the 16-bit samples themselves are the same
/// (`sixteen_bit_samples_as_windows_gives_them`).
const GREY16: (usize, usize, u8) = (0, usize::MAX, 1);

#[test]
fn every_kind_as_windows_reads_it() {
    check(&[
        ("w_lossless.jxr", EXACT),
        ("w_big_lossless.jxr", EXACT),
        ("w_gray_lossless.jxr", EXACT),
        ("w_bw.jxr", EXACT),
        ("w_q90.jxr", EXACT),
        ("w_q50.jxr", EXACT),
        ("w_q10.jxr", EXACT),
        ("w_ol0.jxr", EXACT),
        ("w_ol1.jxr", EXACT),
        ("w_ol2.jxr", EXACT),
        ("w_ss0.jxr", EXACT),
        ("w_ss1.jxr", EXACT),
        ("w_ss2.jxr", EXACT),
        ("w_ss3.jxr", EXACT),
        ("w_ss1_ol2.jxr", EXACT),
        ("w_ss2_ol2.jxr", EXACT),
        ("w_freq.jxr", EXACT),
        ("w_tiles.jxr", EXACT),
        ("w_tiles_freq.jxr", EXACT),
        // spatial order, the macroblocks one by one (the others are in frequency order)
        ("w_spatial.jxr", EXACT),
        ("w_spatial_ss1.jxr", EXACT),
        ("w_spatial_tiles.jxr", EXACT),
        ("w_spatial_alpha_il.jxr", EXACT),
        ("w_alpha.jxr", EXACT),
        ("w_alpha_q.jxr", EXACT),
        ("w_alpha_il.jxr", EXACT),
        ("w_pbgra.jxr", EXACT),
        ("w_bgr32.jxr", EXACT),
        ("w_gray.jxr", EXACT),
        ("w_rgb48.jxr", EXACT),
        ("w_gray16.jxr", GREY16),
        ("w_bgr565.jxr", EXACT),
        ("w_bgr555.jxr", EXACT),
        ("w_rgba64.jxr", EXACT),
        // SPATIAL_XFRM_PRIMARY 1..7 (make_jxr.ps1): turned and flipped as Windows shows them
        ("w_xfrm1.jxr", EXACT),
        ("w_xfrm2.jxr", EXACT),
        ("w_xfrm3.jxr", EXACT),
        ("w_xfrm4.jxr", EXACT),
        ("w_xfrm5.jxr", EXACT),
        ("w_xfrm6.jxr", EXACT),
        ("w_xfrm7.jxr", EXACT),
    ]);
}

/// Every sample of `file` at its own depth against WIC's raw ones (wic_raw.ps1), `bytes` a sample.
fn same_samples(file: &str, ext: &str, bytes: usize) {
    let ours = phai_image::jxr::samples(&data(file)).unwrap();
    let wic = data(&format!("{}.{ext}", file.replace('.', "_")));
    let channels = ours.len();
    let n = ours[0].len();
    assert_eq!(wic.len(), n * channels * bytes, "{file}");
    for i in 0..n {
        for (c, plane) in ours.iter().enumerate() {
            let at = (i * channels + c) * bytes;
            let want = if bytes == 2 { u16::from_le_bytes([wic[at], wic[at + 1]]) as u32 } else { wic[at] as u32 };
            assert_eq!(plane[i], want, "{file}: sample {i}, channel {c}");
        }
    }
}

#[test]
fn sixteen_bit_samples_as_windows_gives_them() {
    same_samples("w_gray16.jxr", "raw16", 2);
    same_samples("w_rgb48.jxr", "raw16", 2);
}

/// CMYK: the C, M, Y, K samples as Windows gives them; Windows then makes RGB through a colour
/// profile, phai-image plainly (each colour from white, then black), as for a CMYK TIFF, so the
/// RGB is checked against that rule.
#[test]
fn cmyk_samples_as_windows_gives_them() {
    same_samples("w_cmyk.jxr", "raw", 1);
    let cmyk = phai_image::jxr::samples(&data("w_cmyk.jxr")).unwrap();
    let img = decode(&data("w_cmyk.jxr")).unwrap();
    for i in 0..cmyk[0].len() {
        let k = 255 - cmyk[3][i];
        for c in 0..3 {
            assert_eq!(img.rgba[i * 4 + c] as u32, ((255 - cmyk[c][i]) * k + 127) / 255);
        }
    }
}

#[test]
fn cut_files_and_bare_codestreams() {
    // every byte of a small file cut off at each length: an error or a picture, never a panic
    let file = data("w_q50.jxr");
    for len in (0..file.len()).step_by(7) {
        let _ = decode(&file[..len]);
    }
    // a bare codestream (no container) is read too
    let at = file.windows(8).position(|w| w == b"WMPHOTO\0").unwrap();
    let bare = decode(&file[at..]).unwrap();
    let whole = decode(&file).unwrap();
    assert_eq!(bare.rgba, whole.rgba);
}

/// The high dynamic range files (make_jxr_hdr.ps1): half, float, 16- and 32-bit fixed point and
/// RGBE, each sample's bits against WIC's raw ones; WIC's slots past the colour (alpha, or a
/// fourth left empty) are not the primary plane's.
const HDR: [(&str, usize); 24] = [
    ("half_rgba", 2), ("half_rgb", 2), ("half_rgb64", 2), ("half_gray", 2), ("half_q", 2),
    ("float_rgba", 4), ("float_prgba", 4), ("float_rgb", 4), ("float_gray", 4), ("float_q", 4), ("float_gray_q", 4), ("float_prgba_q", 4),
    ("fixed16_rgba", 2), ("fixed16_rgb", 2), ("fixed16_rgb64", 2), ("fixed16_gray", 2), ("fixed16_q", 2),
    ("fixed32_rgba", 4), ("fixed32_rgb", 4), ("fixed32_rgb128", 4), ("fixed32_gray", 4), ("fixed32_q", 4),
    ("rgbe", 1), ("rgbe_q", 1),
];

/// n channels (make_jxr_hdr.ps1), 8 bits each, some with alpha.
const NC: [&str; 9] = ["nc3", "nc4", "nc5", "nc8", "nc3a", "nc4a", "nc8a", "nc3_q", "nc4a_q"];

#[test]
fn hdr_and_n_channel_samples_as_windows_gives_them() {
    let mut wrong = Vec::new();
    let files = HDR.iter().map(|&(n, b)| (format!("w_hdr_{n}"), b)).chain(NC.iter().map(|n| (format!("w_{n}"), 1)));
    for (name, bytes) in files {
        let file = format!("{name}.jxr");
        let ours = match phai_image::jxr::samples(&data(&file)) {
            Ok(s) => s,
            Err(e) => {
                wrong.push(format!("{file}: {e}"));
                continue;
            }
        };
        let wic = data(&format!("{name}_jxr.raw"));
        let n = ours[0].len();
        let slots = wic.len() / (n * bytes);
        assert!(slots >= ours.len() && wic.len() == n * slots * bytes, "{file}: {} bytes for {n} pixels", wic.len());
        let (mut bad, mut first) = (0, String::new());
        for i in 0..n {
            for (c, plane) in ours.iter().enumerate() {
                let at = (i * slots + c) * bytes;
                let mut want = 0u32;
                for k in 0..bytes {
                    want |= (wic[at + k] as u32) << (8 * k);
                }
                if plane[i] != want {
                    if bad == 0 {
                        first = format!("sample {i} channel {c}: {:#x} where WIC gives {want:#x}", plane[i]);
                    }
                    bad += 1;
                }
            }
        }
        eprintln!("{file}: {bad} of {} differ {first}", n * ours.len());
        if bad > 0 {
            wrong.push(format!("{file}: {bad} differ, first {first}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// HDR made 8 bits: linear light clipped to white and put on the sRGB curve, as Windows does for
/// grey, 3-channel half, fixed point and RGBE (its curve is an approximation: within 1); alpha
/// the same as Windows'.
#[test]
fn hdr_as_windows_shows_it() {
    let files: Vec<String> = ["half_rgb", "half_gray", "half_q", "float_gray", "float_gray_q", "fixed16_rgba", "fixed16_rgb", "fixed16_rgb64", "fixed16_gray", "fixed16_q", "fixed32_rgba", "fixed32_rgb", "fixed32_rgb128", "fixed32_gray", "fixed32_q", "rgbe", "rgbe_q"]
        .iter()
        .map(|n| format!("w_hdr_{n}.jxr"))
        .collect();
    let list: Vec<(&str, (usize, usize, u8))> = files.iter().map(|f| (f.as_str(), (0, usize::MAX, 1))).collect();
    check_with(&list, clipped);
}

/// Windows tone maps 4-channel float and half (64bppRGBAHalf, 128bppRGBFloat...) by the picture
/// itself, so a picture shows otherwise there than as 48bppRGBHalf; phai-image shows each as its
/// 3-channel twin, alpha as Windows', premultiplied light taken apart before the curve.
#[test]
fn hdr_four_channels_as_their_three_channel_twin() {
    let colour = |f: &str| decode(&data(f)).unwrap().rgba.chunks(4).flat_map(|p| p[..3].to_vec()).collect::<Vec<u8>>();
    let alpha = |f: &str| decode(&data(f)).unwrap().rgba.chunks(4).map(|p| p[3]).collect::<Vec<u8>>();
    let wic_alpha = |f: &str| data(&format!("{}.rgba", f.replace('.', "_"))).chunks(4).map(|p| p[3]).collect::<Vec<u8>>();
    assert_eq!(colour("w_hdr_half_rgb64.jxr"), colour("w_hdr_half_rgb.jxr"));
    assert_eq!(colour("w_hdr_half_rgba.jxr"), colour("w_hdr_half_rgb.jxr"));
    assert_eq!(colour("w_hdr_float_rgba.jxr"), colour("w_hdr_float_rgb.jxr"));
    for f in ["w_hdr_half_rgba.jxr", "w_hdr_float_rgba.jxr", "w_hdr_float_prgba.jxr", "w_hdr_float_prgba_q.jxr", "w_hdr_fixed16_rgba.jxr", "w_hdr_fixed32_rgba.jxr"] {
        assert_eq!(alpha(f), wic_alpha(f), "{f}");
    }
    // float and half the same light, to within their rounding
    let (h, f) = (colour("w_hdr_half_rgb.jxr"), colour("w_hdr_float_rgb.jxr"));
    assert!(h.iter().zip(&f).all(|(a, b)| a.abs_diff(*b) <= 1));
    let (p, s) = (colour("w_hdr_float_prgba.jxr"), colour("w_hdr_float_rgba.jxr"));
    let off = p.iter().zip(&s).filter(|(a, b)| a.abs_diff(**b) > 1).count();
    assert_eq!(off, 0, "premultiplied float against straight");
}

/// n channels as Windows shows them: three as RGB (with alpha too), the same to every pixel; four
/// or more as CMYK of the first four (the rest not shown), Windows through its colour profile and
/// phai-image plainly, as a CMYK TIFF, so checked against that rule; alpha as Windows'.
#[test]
fn n_channels_as_windows_shows_them() {
    check(&[("w_nc3.jxr", (0, 0, 0)), ("w_nc3a.jxr", (0, 0, 0)), ("w_nc3_q.jxr", (0, 0, 0))]);
    for f in ["w_nc4.jxr", "w_nc5.jxr", "w_nc8.jxr", "w_nc4a.jxr", "w_nc8a.jxr", "w_nc4a_q.jxr"] {
        let cmyk = phai_image::jxr::samples(&data(f)).unwrap();
        assert_eq!(cmyk.len(), 4, "{f}");
        let img = decode(&data(f)).unwrap();
        let wic = data(&format!("{}.rgba", f.replace('.', "_")));
        for i in 0..cmyk[0].len() {
            let k = 255 - cmyk[3][i];
            for c in 0..3 {
                assert_eq!(img.rgba[i * 4 + c] as u32, ((255 - cmyk[c][i]) * k + 127) / 255, "{f}");
            }
            assert_eq!(img.rgba[i * 4 + 3], wic[i * 4 + 3], "{f}: alpha");
        }
    }
}

/// A file with OUTPUT_CLR_FMT changed (IMAGE_HEADER's eleventh byte, high half).
fn with_output(file: &str, fmt: u8) -> Vec<u8> {
    let mut b = data(file);
    let at = b.windows(8).position(|w| w == b"WMPHOTO\0").unwrap();
    b[at + 11] = fmt << 4 | (b[at + 11] & 15);
    b
}

/// YCC output gives the planes as they are, with only the bias added (Table 188). No encoder
/// writes it (Windows' does not), so Windows' lossless RGB file is made to ask for YUV 4:4:4:
/// its samples must be the forward colour transform (the inverse of Table 185) of the RGB
/// Windows decodes it to, every one; asking for grey gives the Y of the same.
#[test]
fn ycc_output_is_the_planes_as_they_are() {
    let rgb = data("w_lossless_jxr.rgba");
    let ycc = phai_image::jxr::samples(&with_output("w_lossless.jxr", 3)).unwrap();
    let grey = phai_image::jxr::samples(&with_output("w_lossless.jxr", 0)).unwrap();
    assert_eq!((ycc.len(), grey.len()), (3, 1));
    for (i, p) in rgb.chunks(4).enumerate() {
        let (r, g, b) = (p[0] as i32 - 128, p[1] as i32 - 128, p[2] as i32 - 128);
        let v = b - r;
        let u = g - r - ((v + 1) >> 1);
        let y = g + ((-u) >> 1);
        let want = [y, u, v].map(|x| (x + 128).clamp(0, 255) as u32);
        assert_eq!([ycc[0][i], ycc[1][i], ycc[2][i]], want, "pixel {i}");
        assert_eq!(grey[0][i], want[0], "pixel {i}");
    }
    // and each subsampling shows, at the picture's size
    for (file, fmt) in [("w_lossless.jxr", 3), ("w_ss1.jxr", 1), ("w_ss2.jxr", 2), ("w_spatial_ss1.jxr", 1), ("w_alpha_q.jxr", 3)] {
        let img = decode(&with_output(file, fmt)).unwrap();
        assert_eq!((img.width, img.height), (decode(&data(file)).unwrap().width, decode(&data(file)).unwrap().height), "{file}");
    }
}

/// PTM_COLOR_INFO (tag 0xBC05, A.7.21) is read from the file: the same YCC planes as BT.709 at
/// limited range are not what they are as BT.601 at full (the default), and BT.2020's constant
/// luminance is refused rather than shown wrong.
#[test]
fn ycc_takes_the_files_matrix() {
    let plain = with_output("w_lossless.jxr", 3);
    let with_ptm = |ptm: [u8; 4]| {
        let mut b = plain.clone();
        let ifd = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        let count = u16::from_le_bytes([b[ifd], b[ifd + 1]]) as usize;
        // IMAGE_TYPE (0xBC04, of no use here) made PTM_COLOR_INFO: BYTE, 4, in the entry
        let e = (0..count).map(|i| ifd + 2 + 12 * i).find(|&e| b[e..e + 2] == [0x04, 0xBC]).unwrap();
        b[e..e + 12].copy_from_slice(&[0x05, 0xBC, 1, 0, 4, 0, 0, 0, ptm[0], ptm[1], ptm[2], ptm[3]]);
        b
    };
    let default = decode(&plain).unwrap();
    assert_eq!(decode(&with_ptm([2, 2, 2, 1])).unwrap().rgba, default.rgba, "unspecified is the default");
    assert_ne!(decode(&with_ptm([1, 1, 1, 0])).unwrap().rgba, default.rgba);
    assert!(decode(&with_ptm([9, 16, 10, 0])).is_err());
}

/// Tone mapping (the default): a picture no brighter than white is as clipped; one brighter keeps
/// everything below the knee as it was, keeps its hues, and keeps its highlights apart where
/// clipping makes them one white.
#[test]
fn hdr_tone_mapped_keeps_the_highlights() {
    // w_float.jxr is the photo in 0..1: nothing changes
    let f = data("w_float.jxr");
    assert_eq!(decode(&f).unwrap().rgba, clipped(&f).unwrap().rgba);
    for name in ["w_hdr_half_rgb.jxr", "w_hdr_float_rgba.jxr", "w_hdr_fixed32_rgb.jxr", "w_hdr_rgbe.jxr", "w_hdr_float_prgba.jxr", "w_hdr_half_gray.jxr"] {
        let b = data(name);
        let (tone, clip) = (decode(&b).unwrap().rgba, clipped(&b).unwrap().rgba);
        let (mut white_t, mut white_c) = (0, 0);
        let (mut colours_t, mut colours_c) = (std::collections::HashSet::new(), std::collections::HashSet::new());
        for (t, c) in tone.chunks(4).zip(clip.chunks(4)) {
            assert_eq!(t[3], c[3], "{name}: alpha");
            // below the knee (sRGB 225) in every channel: as it was
            if c[..3].iter().all(|&v| v < 224) {
                assert_eq!(&t[..3], &c[..3], "{name}");
            }
            // never brighter than clipped, and the brightest channel stays the brightest
            assert!(t[..3].iter().zip(&c[..3]).all(|(a, b)| a <= b), "{name}: {t:?} {c:?}");
            let top = |p: &[u8]| (0..3).max_by_key(|&k| p[k]).unwrap();
            // (where clipping kept every channel, so which is brightest is still known)
            if c[..3].iter().all(|&v| v < 255) {
                assert_eq!(t[top(c)], *t[..3].iter().max().unwrap(), "{name}: hue {t:?} {c:?}");
            }
            white_t += t[..3].iter().filter(|&&v| v == 255).count();
            white_c += c[..3].iter().filter(|&&v| v == 255).count();
            colours_t.insert([t[0], t[1], t[2]]);
            colours_c.insert([c[0], c[1], c[2]]);
        }
        eprintln!("{name}: channels at 255 {white_t} (clipped {white_c}), colours {} (clipped {})", colours_t.len(), colours_c.len());
        assert!(white_t * 10 < white_c, "{name}: highlights still burnt out");
        assert!(colours_t.len() > colours_c.len(), "{name}: fewer colours than clipped");
    }
}
