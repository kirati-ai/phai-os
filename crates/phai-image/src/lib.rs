//! phai-image: pictures read from their specifications, for ดูรูป (phai-view) and every Phai
//! program that shows one: PNG (ISO/IEC 15948) and JPEG (ITU-T T.81 with JFIF's colours). Each is
//! checked against what the reference programs (libpng and libjpeg, through Pillow) decode the
//! same files to (tests/data/README.md).

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

pub mod jpeg;
pub mod png;

/// The most pixels a picture may have here (2^27, 134 million: 512 MiB as RGBA; a 200-million
/// pixel camera's photo is past it). A header asking for more is refused before any memory is
/// taken, so a small broken file cannot ask for gigabytes (found by phai-fuzz).
pub const MOST_PIXELS: usize = 1 << 27;

/// A picture: `width` x `height` pixels, R, G, B, A each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// Why a picture could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The file ends too soon.
    Short,
    /// Something in it is wrong, or of a kind not read here.
    Bad(&'static str),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Short => write!(f, "the file ends too soon"),
            Error::Bad(what) => write!(f, "{what}"),
        }
    }
}

impl std::error::Error for Error {}

/// Reads a picture, PNG or JPEG, by what its bytes say it is.
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    if png::is_png(bytes) {
        png::decode(bytes)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg::decode(bytes)
    } else {
        Err(Error::Bad("not a PNG or a JPEG"))
    }
}

/// `img` scaled to `w` x `h`: each new pixel the average of the pixels it covers when smaller (a
/// photo shrunk stays smooth), bilinear when larger.
pub fn resize(img: &Image, w: usize, h: usize) -> Image {
    let (sw, sh) = (img.width, img.height);
    let mut out = vec![0u8; w * h * 4];
    if sw == 0 || sh == 0 || w == 0 || h == 0 {
        return Image { width: w, height: h, rgba: out };
    }
    let px = |x: usize, y: usize, c: usize| img.rgba[(y * sw + x) * 4 + c] as f32;
    for y in 0..h {
        for x in 0..w {
            let (x0, x1) = (x as f32 * sw as f32 / w as f32, (x + 1) as f32 * sw as f32 / w as f32);
            let (y0, y1) = (y as f32 * sh as f32 / h as f32, (y + 1) as f32 * sh as f32 / h as f32);
            let o = (y * w + x) * 4;
            if x1 - x0 >= 1.0 && y1 - y0 >= 1.0 {
                let (ax, bx) = (x0 as usize, (x1.ceil() as usize).min(sw));
                let (ay, by) = (y0 as usize, (y1.ceil() as usize).min(sh));
                let n = ((bx - ax) * (by - ay)).max(1) as f32;
                for c in 0..4 {
                    let mut sum = 0.0;
                    for yy in ay..by {
                        for xx in ax..bx {
                            sum += px(xx, yy, c);
                        }
                    }
                    out[o + c] = (sum / n).round() as u8;
                }
            } else {
                let fx = ((x as f32 + 0.5) * sw as f32 / w as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
                let fy = ((y as f32 + 0.5) * sh as f32 / h as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
                let (ix, iy) = (fx as usize, fy as usize);
                let (jx, jy) = ((ix + 1).min(sw - 1), (iy + 1).min(sh - 1));
                let (tx, ty) = (fx - ix as f32, fy - iy as f32);
                for c in 0..4 {
                    let v = (px(ix, iy, c) * (1.0 - tx) + px(jx, iy, c) * tx) * (1.0 - ty) + (px(ix, jy, c) * (1.0 - tx) + px(jx, jy, c) * tx) * ty;
                    out[o + c] = v.round() as u8;
                }
            }
        }
    }
    Image { width: w, height: h, rgba: out }
}

/// `img` turned a quarter clockwise.
pub fn rotate(img: &Image) -> Image {
    let (w, h) = (img.width, img.height);
    let mut out = vec![0u8; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let (nx, ny) = (h - 1 - y, x);
            out[(ny * h + nx) * 4..(ny * h + nx) * 4 + 4].copy_from_slice(&img.rgba[(y * w + x) * 4..(y * w + x) * 4 + 4]);
        }
    }
    Image { width: h, height: w, rgba: out }
}

/// Whether a file name is a picture this reads.
pub fn is_picture(name: &str) -> bool {
    let n = name.to_lowercase();
    [".png", ".jpg", ".jpeg", ".jpe", ".jfif"].iter().any(|e| n.ends_with(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// PNG: every kind, exactly what libpng gives.
    #[test]
    fn png_matches_the_reference() {
        for (file, want) in [("rgb8.png", "rgb8.rgba"), ("rgba8.png", "rgba8.rgba"), ("gray8.png", "gray8.rgba"), ("pal4.png", "pal4.rgba"), ("gray1.png", "gray1.rgba"), ("interlaced.png", "rgb8.rgba")] {
            let img = decode(&data(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!((img.width, img.height), (37, 29), "{file}");
            assert!(img.rgba == data(want), "{file}: pixels differ from the reference");
        }
        // 16-bit grey: its high bytes are the 8-bit picture
        let g16 = decode(&data("gray16.png")).unwrap();
        assert!(g16.rgba == data("gray8.rgba"), "gray16");
    }

    /// JPEG: within what the specification allows between decoders (T.81 A.3.3 leaves the IDCT's
    /// rounding to them; chroma upsampling is the decoder's choice).
    #[test]
    fn jpeg_matches_the_reference() {
        for (file, want, mean_max, peak_max) in [("gray.jpg", "gray_jpg.rgba", 0.1, 2), ("q95_444.jpg", "q95_444.rgba", 0.1, 3), ("q90_420.jpg", "q90_420.rgba", 0.5, 4), ("q80_422_restart.jpg", "q80_422.rgba", 0.5, 4), ("progressive.jpg", "progressive.rgba", 0.5, 4)] {
            let img = decode(&data(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert_eq!((img.width, img.height), (37, 29), "{file}");
            let r = data(want);
            let diffs: Vec<i32> = img.rgba.iter().zip(&r).map(|(a, b)| (*a as i32 - *b as i32).abs()).collect();
            let mean = diffs.iter().sum::<i32>() as f64 / diffs.len() as f64;
            let peak = *diffs.iter().max().unwrap();
            eprintln!("{file}: mean difference {mean:.2}, largest {peak}");
            assert!(mean <= mean_max && peak <= peak_max, "{file}: mean {mean:.2}, peak {peak}");
        }
    }

    #[test]
    fn resized_and_turned() {
        let img = decode(&data("rgb8.png")).unwrap();
        let half = resize(&img, 18, 14);
        assert_eq!((half.width, half.height, half.rgba.len()), (18, 14, 18 * 14 * 4));
        // halved exactly: each pixel the average of the two by two it covers
        let four = Image { width: 4, height: 2, rgba: [10, 20, 30, 40, 50, 60, 70, 80].iter().flat_map(|v| [*v, 0, 0, 255]).collect() };
        let two = resize(&four, 2, 1);
        assert_eq!((two.rgba[0], two.rgba[4]), ((10 + 20 + 50 + 60) / 4, (30 + 40 + 70 + 80) / 4));
        let big = resize(&img, 74, 58);
        assert_eq!(big.rgba[0], img.rgba[0], "the corner stays");
        let r = rotate(&img);
        assert_eq!((r.width, r.height), (29, 37));
        assert_eq!(&r.rgba[(0 * 29 + 28) * 4..(0 * 29 + 28) * 4 + 4], &img.rgba[0..4], "the top-left goes to the top-right");
        assert_eq!(rotate(&rotate(&rotate(&rotate(&img)))), img);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert_eq!(decode(b"hello"), Err(Error::Bad("not a PNG or a JPEG")));
        assert!(decode(&data("rgb8.png")[..60]).is_err(), "cut short");
        assert!(is_picture("รูป.JPG") && !is_picture("note.txt"));
    }
}
