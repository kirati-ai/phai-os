//! BMP, ICO, CUR, TIFF, DDS and CMYK JPEG against what Windows' own imaging (WIC) decodes the same
//! files to: the kinds Phai Studio's PictureBox opened through WIC before it read pictures with
//! phai-image (tests/data/make_wic.py writes the files, wic_decode.ps1 the references; ICO and CUR
//! against Pillow, which takes the largest picture as phai-image does).

use phai_image::decode;

fn data(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Pixels whose alpha differs, pixels whose seen colour differs, the largest colour difference.
fn differ(got: &[u8], want: &[u8]) -> (usize, usize, u8) {
    assert_eq!(got.len(), want.len(), "sizes");
    let (mut a, mut c, mut peak) = (0, 0, 0u8);
    for (g, w) in got.as_chunks::<4>().0.iter().zip(want.as_chunks::<4>().0) {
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

/// Each file and how far from the reference it may be: (alpha differs, colour differs, largest).
fn check(files: &[(&str, (usize, usize, u8))]) {
    let mut wrong = Vec::new();
    for &(file, most) in files {
        let want = data(&format!("{}.rgba", file.replace('.', "_")));
        let got = match decode(&data(file)) {
            Ok(img) => img,
            Err(e) => {
                wrong.push(format!("{file}: {e}"));
                continue;
            }
        };
        if got.rgba.len() != want.len() {
            wrong.push(format!("{file}: {}x{}, {} bytes where the reference has {}", got.width, got.height, got.rgba.len(), want.len()));
            continue;
        }
        let d = differ(&got.rgba, &want);
        eprintln!("{file}: {}x{}, alpha differs {}, colour differs {}, largest {}", got.width, got.height, d.0, d.1, d.2);
        if d.0 > most.0 || d.1 > most.1 || d.2 > most.2 {
            wrong.push(format!("{file}: {d:?}, at most {most:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

const EXACT: (usize, usize, u8) = (0, 0, 0);
/// One step off anywhere: two JPEG decoders (T.81 leaves the inverse DCT's last bit to each), and
/// 16-bit TIFF colours, which phai-image rounds to 8 bits where WIC cuts them (a 25 shows as 24).
const ONE_OFF: (usize, usize, u8) = (0, usize::MAX, 1);

#[test]
fn bmp_as_windows_reads_it() {
    check(&[
        ("w_1bit.bmp", EXACT),
        ("w_4bit.bmp", EXACT),
        ("w_8bit.bmp", EXACT),
        ("w_24bit.bmp", EXACT),
        ("w_32rgb.bmp", EXACT),
        ("w_555.bmp", EXACT),
        ("w_565.bmp", EXACT),
        ("w_topdown.bmp", EXACT),
        ("w_v5alpha.bmp", EXACT),
        ("w_core.bmp", EXACT),
        ("w_rle4.bmp", EXACT),
        ("w_rle8.bmp", EXACT),
    ]);
}

#[test]
fn ico_and_cur_take_the_largest_picture() {
    check(&[("w_png.ico", EXACT), ("w_bmp.ico", EXACT), ("w_and.ico", EXACT), ("w.cur", EXACT)]);
}

#[test]
fn tiff_as_windows_reads_it() {
    check(&[
        ("w_none.tif", EXACT),
        ("w_packbits.tif", EXACT),
        ("w_lzw.tif", EXACT),
        ("w_lzw_pred.tif", EXACT),
        ("w_deflate.tif", EXACT),
        ("w_rgba.tif", EXACT),
        ("w_grey.tif", EXACT),
        ("w_greya.tif", EXACT),
        ("w_pal.tif", ONE_OFF),
        ("w_16.tif", ONE_OFF),
        ("w_planar.tif", EXACT),
        ("w_tiles.tif", EXACT),
        ("w_1bit.tif", EXACT),
        ("w_g3.tif", EXACT),
        ("w_g4.tif", EXACT),
        // CCITT Modified Huffman and CMYK against Pillow: WIC shows the first as its negative and turns
        // CMYK to RGB through Windows' own CMYK profile (make_wic.py)
        ("w_ccitt.tif", EXACT),
        ("w_cmyk.tif", EXACT),
        ("w_jpeg.tif", ONE_OFF),
    ]);
}

#[test]
fn dds_as_windows_reads_it() {
    check(&[("w_dxt1.dds", EXACT), ("w_dxt3.dds", EXACT), ("w_dxt5.dds", EXACT), ("w_dx10_bc1.dds", EXACT), ("w_bgra.dds", EXACT), ("w_dx10_rgba.dds", EXACT)]);
}

#[test]
/// Against Pillow, as CMYK TIFF (above).
fn cmyk_jpeg_read_plainly() {
    check(&[("w_cmyk.jpg", ONE_OFF)]);
}
