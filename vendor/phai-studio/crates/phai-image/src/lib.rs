//! phai-image: pictures read from their specifications, for ดูรูป (phai-view), Phai Browser and
//! every Phai program that shows one: PNG with APNG (ISO/IEC 15948, W3C PNG Third Edition), JPEG
//! (ITU-T T.81 with JFIF's colours), GIF (GIF89a) and WebP (RFC 9649: lossless VP8L, lossy VP8
//! key frames from RFC 6386, alpha, animation), AVIF (AOMedia's AV1 Image File Format 1.2: AV1
//! by phai-av1, grids, alpha, HDR; docs/avif.md in Phai Studio), HEIC (the same HEIF container with
//! HEVC pictures by phai-hevc; docs/heic.md), BMP, ICO and CUR, TIFF (with fax and JPEG inside),
//! DNG (Adobe's DNG 1.7.1.0: a camera's raw made a picture; docs/dng.md in Phai Studio),
//! DDS (BC1-BC3) and JPEG XR (ITU-T T.832; docs/jpeg-xr.md in Phai Studio), with the EXIF
//! orientation read (meta.rs) and the colours turned to sRGB by the picture's ICC profile
//! (icc.rs, ICC.1:2022); and PNG written
//! (png::encode), and JPEG (jpeg_write::encode). Each is checked against what the reference programs (libpng, libjpeg, libwebp,
//! libtiff and Pillow's readers, and Windows' own WIC for the kinds PictureBox opened) decode the
//! same files to (tests/data/README.md).
//!
//! Nothing a file says is trusted: sizes are checked against the caller's [`Limits`] before
//! memory is taken, a broken or cut file gives an [`Error`] (or, for GIF and APNG, what browsers
//! show of it), never a panic. Moving pictures come one frame at a time ([`frames`]), so a long
//! one costs the memory of one canvas.

// a reader of text and bytes: no unsafe (docs/blueprint.md 2.8 rule 6)
#![forbid(unsafe_code)]

mod anim;
pub mod avif;
pub mod bmp;
pub mod card;
pub mod dds;
pub mod dng;
mod fax;
pub mod gif;
mod hdr;
pub mod icc;
pub mod ico;
pub mod jpeg;
pub mod jpeg_write;
pub mod jxr;
mod ljpeg;
pub mod meta;
mod par;
pub mod png;
pub mod tiff;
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

impl Image {
    /// The alpha of the pixel at (`x`, `y`).
    pub fn alpha(&self, x: usize, y: usize) -> u8 {
        self.rgba[(y * self.width + x) * 4 + 3]
    }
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
/// first frame of a moving one), BMP, ICO or CUR (the best picture), TIFF (the first page) or DDS.
pub fn decode(bytes: &[u8]) -> Result<Image, Error> {
    decode_with(bytes, &Limits::default())
}

/// The transform of a picture's ICC profile to sRGB, when it has one that changes its colours.
pub fn colours(bytes: &[u8]) -> Option<icc::Transform> {
    // each made once for a page of pictures that say the same (Transform::kept): a grid takes
    // 10-15 ms to make
    let t = if png::is_png(bytes) {
        let c = png::colours(bytes);
        icc::Transform::kept(icc::Made::Png, &png_key(&c), || png_profile(&c).map(|p| icc::Transform::new(&p)))?
    } else if let Some(i) = info(bytes).icc {
        icc::Transform::of_icc(&i)?
    } else if avif::is_avif(bytes) || avif::is_heic(bytes) {
        // nclx's primaries and transfer, as PNG's cICP (its YCC already made R', G', B')
        let c = avif::code_points(bytes)?;
        let make = || icc::Profile::from_code_points(c.primaries, c.transfer, 0, true).map(|p| icc::Transform::new(&p));
        icc::Transform::kept(icc::Made::CodePoints, &[c.primaries, c.transfer], make)?
    } else {
        return None;
    };
    Some(t).filter(|t| !t.is_same())
}

/// Everything of a PNG's colour chunks that [`png_profile`] reads, as bytes: the same key, the
/// same profile. Each field with its own mark and length, so no two sets of chunks write the same.
fn png_key(c: &png::Colours) -> Vec<u8> {
    let mut k = Vec::with_capacity(64 + c.icc.as_ref().map_or(0, Vec::len));
    if let Some(v) = c.cicp {
        k.push(1);
        k.extend(v);
    }
    if let Some(g) = c.gamma {
        k.push(2);
        k.extend(g.to_le_bytes());
    }
    if let Some(m) = c.chrm {
        k.push(3);
        m.iter().for_each(|v| k.extend(v.to_le_bytes()));
    }
    k.push(4 + c.srgb as u8);
    // the profile last, whole
    if let Some(p) = &c.icc {
        k.push(6);
        k.extend(p);
    }
    k
}

/// A PNG's colours by the first of its colour chunks this reader understands, in the order of
/// PNG's Table 1: cICP, iCCP, sRGB, then gAMA with cHRM. A gAMA of 1/2.2 (45455, give or take
/// 1 %) with sRGB's primaries (or none) is taken as sRGB, as browsers take it.
fn png_profile(c: &png::Colours) -> Option<icc::Profile> {
    // PQ or HLG: made sRGB as it is read (png.rs, hdr.rs), no profile after it
    if c.cicp.is_some_and(|[_, t, m, _]| matches!(t, 16 | 18) && m == 0) {
        return None;
    }
    if let Some([p, t, m, full]) = c.cicp {
        if let Some(p) = icc::Profile::from_code_points(p, t, m, full == 1) {
            return Some(p);
        }
    }
    if let Some(p) = c.icc.as_deref().and_then(icc::Profile::read) {
        return Some(p);
    }
    if c.srgb {
        return None;
    }
    let srgb_primaries = [31270, 32900, 64000, 33000, 30000, 60000, 15000, 6000];
    let chrm = c.chrm.unwrap_or(srgb_primaries);
    let near_srgb = chrm.iter().zip(srgb_primaries).all(|(a, b)| a.abs_diff(b) <= 1000);
    let transfer = match c.gamma {
        Some(g) if near_srgb && (45000..=46000).contains(&g) => return None,
        Some(g) if g > 0 => icc::Transfer::Gamma(100_000.0 / g as f32),
        _ if c.chrm.is_none() || near_srgb => return None,
        // cHRM without gAMA: the primaries, with sRGB's curve
        _ => icc::Transfer::Srgb,
    };
    let f = |i: usize| chrm[i] as f32 / 100_000.0;
    icc::Profile::from_primaries([f(0), f(1)], [[f(2), f(3)], [f(4), f(5)], [f(6), f(7)]], transfer, false)
}

/// [`decode`] within `limits`: its colours in sRGB, by its ICC profile when it carries one
/// (icc.rs), as browsers and picture viewers show it.
pub fn decode_with(bytes: &[u8], limits: &Limits) -> Result<Image, Error> {
    let t = colours(bytes);
    let mut img = decode_as(bytes, limits, t.as_ref())?;
    if let Some(t) = &t {
        t.apply(&mut img.rgba);
    }
    Ok(img)
}

/// [`decode_with`] with the colours as the file stores them: its ICC profile not used (CMYK made
/// RGB plainly).
pub fn decode_stored(bytes: &[u8], limits: &Limits) -> Result<Image, Error> {
    decode_as(bytes, limits, None)
}

fn decode_as(bytes: &[u8], limits: &Limits, t: Option<&icc::Transform>) -> Result<Image, Error> {
    if png::is_png(bytes) {
        png::decode_with(bytes, limits)
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        jpeg::decode_cmyk(bytes, limits.pixels, t)
    } else if gif::is_gif(bytes) {
        frames_as(bytes, limits, None)?.next().ok_or(Error::Short)?.map(|f| f.image)
    } else if webp::is_webp(bytes) {
        webp::decode_with(bytes, limits)
    } else if bmp::is_bmp(bytes) {
        bmp::decode_with(bytes, limits.pixels)
    } else if tiff::is_tiff(bytes) && dng::is_dng(bytes) {
        dng::decode_with(bytes, limits.pixels)
    } else if tiff::is_tiff(bytes) {
        tiff::decode_cmyk(bytes, limits.pixels, t)
    } else if dds::is_dds(bytes) {
        dds::decode_with(bytes, limits.pixels)
    } else if ico::is_ico(bytes) {
        ico::decode_with(bytes, limits.pixels)
    } else if jxr::is_jxr(bytes) {
        jxr::decode_with(bytes, limits.pixels)
    } else if avif::is_avif(bytes) || avif::is_heic(bytes) {
        avif::decode_with(bytes, limits.pixels)
    } else {
        Err(Error::Bad("not a picture read here (PNG, JPEG, GIF, WebP, AVIF, HEIC, BMP, ICO, TIFF, DNG, DDS, JPEG XR)"))
    }
}

enum Source<'a> {
    Still(Option<Image>),
    Png(png::Png<'a>),
    Gif(gif::Gif<'a>),
    Webp(webp::Anim<'a>),
    Avif(Box<avif::Anim<'a>>),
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
    colours: Option<icc::Transform>,
}

impl Frames<'_> {
    pub fn width(&self) -> usize {
        self.canvas.w
    }

    pub fn height(&self) -> usize {
        self.canvas.h
    }
}

/// The frames of a moving picture (GIF, APNG, animated WebP), or a still one's one frame, their
/// colours in sRGB by the picture's ICC profile (as [`decode_with`]).
pub fn frames<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Frames<'a>, Error> {
    frames_as(bytes, limits, colours(bytes))
}

fn frames_as<'a>(bytes: &'a [u8], limits: &Limits, colours: Option<icc::Transform>) -> Result<Frames<'a>, Error> {
    let (source, w, h, loops, count) = if png::is_png(bytes) {
        return png_frames(png::Png::new(bytes, limits)?, limits, colours);
    } else if gif::is_gif(bytes) {
        let g = gif::Gif::new(bytes, limits)?;
        let (w, h, l, n) = (g.width, g.height, g.loops, g.frame_count());
        (Source::Gif(g), w, h, l, n)
    } else if webp::is_webp(bytes) && webp::Anim::new(bytes, limits).is_ok() {
        let a = webp::Anim::new(bytes, limits)?;
        let (w, h, l, n) = (a.width, a.height, a.loops, a.frame_count());
        (Source::Webp(a), w, h, l, n)
    } else if avif::is_avif(bytes) && avif::is_sequence(bytes) {
        let a = avif::Anim::new(bytes, limits)?;
        let (w, h, l, n) = (a.width, a.height, a.loops, a.frame_count());
        (Source::Avif(Box::new(a)), w, h, l, n)
    } else {
        // a still picture: managed as it is decoded
        let img = decode_with(bytes, limits)?;
        let (w, h) = (img.width, img.height);
        let canvas = anim::Canvas::new(w, h, limits)?;
        return Ok(Frames { source: Source::Still(Some(img)), canvas, limits: *limits, loops: 1, count: 1, failed: false, colours: None });
    };
    Ok(Frames { source, canvas: anim::Canvas::new(w, h, limits)?, limits: *limits, loops, count, failed: false, colours })
}

/// A read PNG's frames (its still picture as one frame when it is not animated).
fn png_frames<'a>(p: png::Png<'a>, limits: &Limits, colours: Option<icc::Transform>) -> Result<Frames<'a>, Error> {
    let (w, h, loops, count) = (p.width, p.height, p.loops, p.frame_count());
    Ok(Frames { source: Source::Png(p), canvas: anim::Canvas::new(w, h, limits)?, limits: *limits, loops, count, failed: false, colours })
}

/// A picture as a web browser takes it (Phai Browser's Servo, blueprint-rust ช5): a still one
/// decoded and turned upright by its EXIF orientation (CSS `image-orientation: from-image`, the
/// default); a moving one as its frames, drawn one at a time. Made once a picture and taken
/// apart at once, so its size (the frames' tables, some kB) is not boxed.
#[allow(clippy::large_enum_variant)]
pub enum Picture<'a> {
    Still(Image),
    Moving(Frames<'a>),
}

/// The picture in `bytes`, within `limits`, its colours as the file stores them (no ICC profile
/// used, as [`decode_stored`]), each file read once: a GIF is always moving (even of one frame,
/// as browsers play it), a PNG when its APNG chunks hold (else its still picture), a WebP when it
/// is animated; every other kind is still.
pub fn picture_stored<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Picture<'a>, Error> {
    picture_as(bytes, limits, None)
}

/// [`picture_stored`] with its colours made sRGB as browsers show them (icc.rs, ICC.1:2022): by
/// its ICC profile (matrix and curves, tables, CMYK), PNG's cICP, iCCP, sRGB or gAMA with cHRM,
/// AVIF's nclx; a picture that says nothing, or says sRGB, is left as it is. Every frame of a
/// moving one by the same transform.
pub fn picture<'a>(bytes: &'a [u8], limits: &Limits) -> Result<Picture<'a>, Error> {
    picture_as(bytes, limits, colours(bytes))
}

fn picture_as<'a>(bytes: &'a [u8], limits: &Limits, colours: Option<icc::Transform>) -> Result<Picture<'a>, Error> {
    if gif::is_gif(bytes) {
        return frames_as(bytes, limits, colours).map(Picture::Moving);
    }
    if png::is_png(bytes) {
        let p = png::Png::new(bytes, limits)?;
        if p.is_animated() {
            return png_frames(p, limits, colours).map(Picture::Moving);
        }
        let orientation = p.exif.map_or(1, meta::exif_orientation);
        let mut img = p.still()?;
        if let Some(t) = &colours {
            t.apply(&mut img.rgba);
        }
        return Ok(Picture::Still(upright(img, orientation)));
    }
    if webp::is_webp(bytes) {
        if let Ok(a) = webp::Anim::new(bytes, limits) {
            let (w, h, loops, count) = (a.width, a.height, a.loops, a.frame_count());
            let canvas = anim::Canvas::new(w, h, limits)?;
            return Ok(Picture::Moving(Frames { source: Source::Webp(a), canvas, limits: *limits, loops, count, failed: false, colours }));
        }
    }
    // an AVIF sequence (`avis` its major brand) plays, as browsers play it; else its still item
    if avif::is_avif(bytes) && avif::is_sequence(bytes) {
        return frames_as(bytes, limits, colours).map(Picture::Moving);
    }
    // CMYK is made RGB through the profile itself (jpeg.rs, tiff.rs), then the same transform
    // as every other picture, as decode_with does
    let mut img = decode_as(bytes, limits, colours.as_ref())?;
    if let Some(t) = &colours {
        t.apply(&mut img.rgba);
    }
    Ok(Picture::Still(upright(img, info(bytes).orientation)))
}

/// `img` turned by an EXIF `orientation`, not copied when it is already upright.
fn upright(img: Image, orientation: u8) -> Image {
    if (2..=8).contains(&orientation) { oriented(&img, orientation) } else { img }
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
            Source::Avif(a) => a.next_patch()?,
        };
        Some(match patch {
            Ok(p) => {
                let mut f = self.canvas.draw(&p);
                if let Some(t) = &self.colours {
                    t.apply(&mut f.image.rgba);
                }
                Ok(f)
            }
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
    [".png", ".apng", ".jpg", ".jpeg", ".jpe", ".jfif", ".gif", ".webp", ".bmp", ".dib", ".ico", ".cur", ".tif", ".tiff", ".dds", ".jxr", ".wdp", ".hdp", ".dng", ".avif", ".heic", ".heif", ".hif"].iter().any(|e| n.ends_with(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(name: &str) -> Vec<u8> {
        std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data").join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// A PNG's colours made again for the same chunks (kept) are those made fresh, and no two
    /// sets of chunks have one key.
    #[test]
    fn png_colours_kept_are_made_fresh() {
        for name in ["png_cicp_2020.png", "png_chrm_gama.png", "icc_p3_para.png", "icc_lut16_lab.png"] {
            let b = data(name);
            let fresh = png_profile(&png::colours(&b)).map(|p| icc::Transform::new(&p));
            let (one, two) = (colours(&b), colours(&b));
            let mut px: Vec<u8> = (0..4096u32).flat_map(|i| [(i * 37) as u8, ((i * 101) >> 3) as u8, (i * 7) as u8, 255]).collect();
            let want = fresh.filter(|t| !t.is_same()).map(|t| {
                let mut p = px.clone();
                t.apply(&mut p);
                p
            });
            for t in [one, two] {
                let got = t.map(|t| {
                    let mut p = px.clone();
                    t.apply(&mut p);
                    p
                });
                assert_eq!(got, want, "{name}");
            }
            px.clear();
        }
        let base = png::Colours::default();
        let keys = [
            png_key(&base),
            png_key(&png::Colours { srgb: true, ..Default::default() }),
            png_key(&png::Colours { gamma: Some(45455), ..Default::default() }),
            png_key(&png::Colours { cicp: Some([1, 13, 0, 1]), ..Default::default() }),
            png_key(&png::Colours { chrm: Some([1; 8]), ..Default::default() }),
            png_key(&png::Colours { icc: Some(vec![1, 2, 3]), ..Default::default() }),
            png_key(&png::Colours { icc: Some(vec![]), ..Default::default() }),
        ];
        for (i, a) in keys.iter().enumerate() {
            assert!(keys[i + 1..].iter().all(|b| a != b), "key {i}");
        }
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
        assert_eq!(decode(b"hello"), Err(Error::Bad("not a picture read here (PNG, JPEG, GIF, WebP, AVIF, HEIC, BMP, ICO, TIFF, DNG, DDS, JPEG XR)")));
        // cut before its picture's data: refused; cut inside it: the rows that came (png.rs, PNG 13.4)
        let png = data("rgb8.png");
        let idat = png.windows(4).position(|w| w == b"IDAT").unwrap() + 4;
        assert!(decode(&png[..idat - 8]).is_err(), "cut short");
        assert!(decode(&png[..idat + 20]).is_ok(), "cut inside IDAT");
        assert!(is_picture("รูป.JPG") && !is_picture("note.txt"));
        assert!(["a.bmp", "b.ICO", "c.cur", "d.tif", "e.TIFF", "f.dds", "g.DNG", "h.avif", "i.HEIC", "j.heif"].iter().all(|n| is_picture(n)));
    }
}
