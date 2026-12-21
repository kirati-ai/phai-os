//! DNG (Adobe's DNG 1.7.1.0): pictures made by tests/data/make_dng.py from a known scene, taken
//! back through the specification's processing model to what a camera stores, in every kind of
//! DNG phai-image reads; each must give the scene back.

use phai_image::{dng, meta, Limits};

fn data(name: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data")
            .join(name),
    )
    .unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// The mean difference of the colour channels, the largest within the picture and the largest in
/// the two pixels round its edge (where demosaicing has only one side to go by).
fn differ(got: &[u8], want: &[u8], w: usize, h: usize) -> (f64, u8, u8) {
    let (mut sum, mut inner, mut edge) = (0u64, 0u8, 0u8);
    for y in 0..h {
        for x in 0..w {
            for k in 0..3 {
                let i = (y * w + x) * 4 + k;
                let d = got[i].abs_diff(want[i]);
                sum += d as u64;
                if x < 2 || y < 2 || x + 2 >= w || y + 2 >= h {
                    edge = edge.max(d);
                } else {
                    inner = inner.max(d);
                }
            }
        }
    }
    (sum as f64 / (w * h * 3) as f64, inner, edge)
}

const FILES: [&str; 16] = [
    "dng_rggb16.dng",
    "dng_bggr12_be.dng",
    "dng_grbg_ljpeg.dng",
    "dng_gbrg_ljpeg1.dng",
    "dng_gbrg_ljpeg2.dng",
    "dng_gbrg_ljpeg3.dng",
    "dng_gbrg_ljpeg4.dng",
    "dng_gbrg_ljpeg5.dng",
    "dng_gbrg_ljpeg6.dng",
    "dng_gbrg_ljpeg7.dng",
    "dng_linear_deflate.dng",
    "dng_float16.dng",
    "dng_mono.dng",
    "dng_opcodes.dng",
    "dng_identity_profile.dng",
    "dng_preview.dng",
];

#[test]
fn every_kind_gives_the_scene_back() {
    let mut bad = Vec::new();
    for f in FILES {
        let bytes = data(f);
        assert!(dng::is_dng(&bytes), "{f} is a DNG");
        let img = phai_image::decode_with(&bytes, &Limits::default())
            .unwrap_or_else(|e| panic!("{f}: {e}"));
        let want = data(&format!("{f}.rgba"));
        assert_eq!(
            img.rgba.len(),
            want.len(),
            "{f}: size {}x{}",
            img.width,
            img.height
        );
        let (mean, inner, edge) = differ(&img.rgba, &want, img.width, img.height);
        eprintln!(
            "{f}: {}x{}, mean {mean:.2}, largest {inner} within, {edge} at the edge",
            img.width, img.height
        );
        // LinearRaw needs no demosaicing: exact but for rounding
        let (most_inner, most_edge) =
            if f.contains("linear") || f.contains("float") || f.contains("mono") {
                (1, 1)
            } else {
                (8, 12)
            };
        if mean > 0.6 || inner > most_inner || edge > most_edge {
            bad.push(format!(
                "{f}: mean {mean:.2}, largest {inner} within, {edge} at the edge"
            ));
        }
    }
    assert!(bad.is_empty(), "{bad:?}");
}

/// The orientation is IFD 0's, for the caller to turn the picture by (as EXIF's); a DNG's colours
/// are its own, not an ICC profile's.
#[test]
fn orientation_and_no_icc() {
    let i = meta::info(&data("dng_preview.dng"));
    assert_eq!((i.orientation, i.icc.is_none()), (6, true));
    assert_eq!(meta::info(&data("dng_rggb16.dng")).orientation, 1);
    assert!(
        !dng::is_dng(&data("w_none.tif")),
        "a plain TIFF is not a DNG"
    );
    // the preview is what is shown when the raw cannot be read (JPEG XL here)
    let b = data("dng_preview.dng");
    assert!(dng::render(&b, phai_image::MOST_PIXELS).is_err());
    assert_eq!(
        dng::preview(&b, phai_image::MOST_PIXELS).map(|i| (i.width, i.height)),
        Ok((48, 36))
    );
}
