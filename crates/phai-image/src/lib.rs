//! phai-image: pictures read from their specifications, for ดูรูป (phai-view), Phai Browser and
//! every Phai program that shows one: PNG with APNG (ISO/IEC 15948, W3C PNG Third Edition), JPEG
//! (ITU-T T.81 with JFIF's colours), GIF (GIF89a) and WebP (RFC 9649: lossless VP8L, lossy VP8
//! key frames from RFC 6386, alpha, animation), with the EXIF orientation and ICC profile read
//! (meta.rs). Each is checked against what the reference programs (libpng, libjpeg, libwebp and
//! Pillow's GIF reader) decode the same files to (tests/data/README.md).
//!
//! Nothing a file says is trusted: sizes are checked against the caller's [`Limits`] before
//! memory is taken, a broken or cut file gives an [`Error`] (or, for GIF and APNG, what browsers
//! show of it), never a panic. Moving pictures come one frame at a time ([`frames`]), so a long
//! one costs the memory of one canvas.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

mod anim;
pub mod gif;
pub mod jpeg;
pub mod meta;
pub mod png;
mod vp8;
mod vp8_tables;
mod vp8l;
pub mod webp;

pub use anim::{Animation, Frame};
pub use meta::{info, oriented, Info};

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

/// How much a picture may ask for, given by the program that reads it (a browser gives less to
/// a page than a picture viewer to a file the person opened).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most pixels of one picture or canvas (never more than [`MOST_PIXELS`]).
    pub pixels: usize,
    /// The most frames [`decode_animation`] keeps.
    pub frames: usize,
    /// The most pixels of all the frames [`decode_animation`] keeps, together.
    pub all_pixels: usize,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits { pixels: MOST_PIXELS, frames: 100_000, all_pixels: MOST_PIXELS }
    }
}

/// Reads a picture, by what its bytes say it is: PNG (its still picture), JPEG, GIF or WebP (the
/// first frame of a moving one).
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    decode_with(bytes, &Limits::default())
}

/// [`decode`] within `limits`.
pub fn decode_with(bytes: &[u8], limits: &Limits) -> Result<Image, Error> {
    if png::is_png(bytes) {
        png::decode_with(bytes, limits)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg::decode_with(bytes, limits.pixels)
    } else if gif::is_gif(bytes) {
        frames(bytes, limits)?.next().ok_or(Error::Short)?.map(|f| f.image)
    } else if webp::is_webp(bytes) {
        webp::decode_with(bytes, limits)
    } else {
        Err(Error::Bad("not a picture read here (PNG, JPEG, GIF, WebP)"))
    }
}

enum Source<'a> {
    Still(Option<Image>),
    Png(png::Png<'a>),
    Gif(gif::Gif<'a>),
    Webp(webp::Anim<'a>),
}

/// The frames of a picture, one at a time, each the whole canvas as it shows then. A still
/// picture has one frame. After an error no more frames come.
pub struct Frames<'a> {
    source: Source<'a>,
    canvas: anim::Canvas,
    limits: Limits,
    /// How many times it plays through: 0 is for ever.
    pub loops: u32,
    /// How many frames the file says it has.
    pub count: usize,
    failed: bool,
}

impl Frames<'_> {
    pub fn width(&self) -> usize {
        self.canvas.w
    }

    pub fn height(&self) -> usize {
        self.canvas.h
    }
}

/// The frames of a moving picture (GIF, APNG, animated WebP), or a still one's one frame.
pub fn frames<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Frames<'a>, Error> {
    let (source, w, h, loops, count) = if png::is_png(bytes) {
        let p = png::Png::new(bytes, limits)?;
        let (w, h, l, n) = (p.width, p.height, p.loops, p.frame_count());
        (Source::Png(p), w, h, l, n)
    } else if gif::is_gif(bytes) {
        let g = gif::Gif::new(bytes, limits)?;
        let (w, h, l, n) = (g.width, g.height, g.loops, g.frame_count());
        (Source::Gif(g), w, h, l, n)
    } else if webp::is_webp(bytes) && webp::Anim::new(bytes, limits).is_ok() {
        let a = webp::Anim::new(bytes, limits)?;
        let (w, h, l, n) = (a.width, a.height, a.loops, a.frame_count());
        (Source::Webp(a), w, h, l, n)
    } else {
        let img = decode_with(bytes, limits)?;
        let (w, h) = (img.width, img.height);
        (Source::Still(Some(img)), w, h, 1, 1)
    };
    Ok(Frames { source, canvas: anim::Canvas::new(w, h, limits)?, limits: *limits, loops, count, failed: false })
}

impl Iterator for Frames<'_> {
    type Item = Result<Frame, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        let patch = match &mut self.source {
            Source::Still(img) => {
                return img.take().map(|image| Ok(Frame { image, delay_ms: 0 }));
            }
            Source::Png(p) => p.next_patch()?,
            Source::Gif(g) => g.next_patch(&self.limits)?,
            Source::Webp(a) => a.next_patch(&self.limits)?,
        };
        Some(match patch {
            Ok(p) => Ok(self.canvas.draw(&p)),
            Err(e) => {
                self.failed = true;
                Err(e)
            }
        })
    }
}

/// Every frame of a picture at once, within `limits` (its frames and all their pixels): for a
/// long animation [`frames`] keeps less in memory.
pub fn decode_animation(bytes: &[u8], limits: &Limits) -> Result<Animation, Error> {
    let fr = frames(bytes, limits)?;
    let (width, height, loops) = (fr.width(), fr.height(), fr.loops);
    let mut out = Vec::new();
    let mut total = 0usize;
    for f in fr {
        let f = f?;
        total += width * height;
        if out.len() >= limits.frames || total > limits.all_pixels {
            return Err(Error::Bad("an animation larger than allowed"));
        }
        out.push(f);
    }
    Ok(Animation { width, height, loops, frames: out })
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
    [".png", ".apng", ".jpg", ".jpeg", ".jpe", ".jfif", ".gif", ".webp"].iter().any(|e| n.ends_with(e))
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
        assert_eq!(&r.rgba[28 * 4..28 * 4 + 4], &img.rgba[0..4], "the top-left goes to the top-right");
        assert_eq!(rotate(&rotate(&rotate(&rotate(&img)))), img);
    }

    #[test]
    fn what_is_not_a_picture_is_refused() {
        assert_eq!(decode(b"hello"), Err(Error::Bad("not a picture read here (PNG, JPEG, GIF, WebP)")));
        assert!(decode(&data("rgb8.png")[..60]).is_err(), "cut short");
        assert!(is_picture("รูป.JPG") && !is_picture("note.txt"));
    }
}
