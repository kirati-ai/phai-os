Test pictures for phai-image, made with Pillow 12.3 (libpng and libjpeg underneath) from a 37 x 29
pattern (odd sizes, so partial blocks and MCUs are tested). Each `NAME.rgba` is what Pillow
decoded `NAME.png` / `NAME.jpg` to, as RGBA bytes: the reference program's answer.

BMP, ICO, CUR, TIFF, DDS and CMYK JPEG (`w_*`, `w.cur`) are made by `make_wic.py` (`python -I
make_wic.py`: Pillow 12.3 with libtiff, and byte by byte from the formats' documents for the
kinds Pillow does not write), and `wic_decode.ps1` (`powershell -NoProfile -File wic_decode.ps1`)
writes what Windows' own imaging (WIC) decodes each to, `NAME_EXT.rgba`: the pixels Phai Studio's
PictureBox showed before it read pictures with phai-image. The exceptions, with Pillow's pixels:
ICO and CUR (phai-image takes the largest picture, WIC the file's first), CCITT Modified Huffman
TIFF (WIC shows it as its negative; libtiff and Pillow the page) and CMYK (WIC goes through
Windows' own CMYK profile; phai-image has none yet and works it out plainly, as Pillow does).

GIF, WebP, APNG and the metadata samples are made by `make_more.py` (run it here: `python
make_more.py`) with Pillow 12.3: its own GIF and APNG writers and readers, libwebp underneath for
WebP. `NAME_EXT.rgba` is one picture as RGBA bytes; `NAME_EXT.frames` is every frame of an animation
composited on its canvas, each after its delay in ms (4 bytes, little-endian). `srgb.icc` is the
profile the `orient*` files carry (Pillow's sRGB; it holds the day it was made, so those three
files change when the script runs again). Pillow keeps a palette's colour under a GIF's
transparent pixels, browsers 0: the tests compare colour only where alpha is not 0.

JPEG XR (`w_*.jxr`) is written by Windows' own JPEG XR encoder: `make_jxr.ps1` (`powershell
-NoProfile -File make_jxr.ps1`, after `make_wic.py`) saves the pattern, the photo and the alpha
picture with every setting it offers, `w_float.jxr` (floating point) among them, and copies `w_lossless.jxr` with SPATIAL_XFRM_PRIMARY 1..7 (`w_xfrm1..7.jxr`).
`wic_decode.ps1` writes WIC's RGBA of each; `wic_raw.ps1` writes WIC's own samples before any
conversion: `NAME_jxr.raw16` (16-bit, little-endian) and `w_cmyk_jxr.raw` (C, M, Y, K), so the
16-bit and CMYK files are checked sample by sample (tests/jxr.rs; Phai Studio's docs/jpeg-xr.md).
`make_jxr_hdr.ps1` writes the kinds WPF's encoder does not take through WIC itself
(`wic_native.cs`): high dynamic range (`w_hdr_*.jxr`: half, float, 16- and 32-bit fixed point,
RGBE) and n channels (`w_nc*.jxr`: 3 to 8, with alpha and without), each with `NAME_jxr.raw`
(WIC's samples in its own format) and `NAME_jxr.rgba` (WIC's 8-bit RGBA).
`w_ycc420.jxr` and `w_ycc444_alpha.jxr` are `w_ss1.jxr` and `w_alpha_q.jxr` with one byte changed:
OUTPUT_CLR_FMT (IMAGE_HEADER's eleventh byte, high half) from RGB to YUV 4:2:0 and 4:4:4, so the
planes come out as YCC; no encoder writes YCC output, Windows' neither (tests/jxr.rs makes the same
change to check it against Windows' RGB).

Colour management (`icc_*`, `png_*`) is made by `make_icc.py` (`python -I make_icc.py`): ICC profiles of
every kind phai-image reads, written there byte by byte from ICC.1:2022 (matrix and tone curves of
gamma, parametric and table curves; grey; lut16 to CIELAB; lutAToB with and without a CLUT; CMYK by
lut8 and by lutAToB), pictures carrying them (PNG, JPEG, WebP, TIFF; CMYK JPEG and TIFF), PNGs with
cICP, gAMA and cHRM, and `NAME_EXT.icc.rgba`: what littleCMS 2.19 (Pillow's ImageCms) turns each
picture's colours to in sRGB, relative colorimetric, through a profile of the same numbers.
`icc_wide_gamma.jpg.stored.rgba` is Pillow's decoding of that JPEG as stored, so the test compares
only where the two JPEG decoders agree (tests/icc.rs; Phai Studio's docs/colour.md).

DNG (`dng_*.dng`, `ljpeg_*`) is made by `make_dng.py` (`python -I make_dng.py`): a 48 × 36 scene of
smooth colours (`dng_*.dng.rgba`, the sRGB the files must give back) taken back through Adobe's
DNG 1.7.1.0 pipeline - sRGB to XYZ (D50), through invented colour matrices (one illuminant and two,
with AsShotNeutral or AsShotWhiteXY, with a ForwardMatrix and without) to the camera's values,
divided by BaselineExposure, mosaicked in all four Bayer phases (or left whole as LinearRaw, or
grey), raised by the black level (per repeat pattern, per row) and stored in each way a DNG keeps
its raw: 16 bits, 12 bits packed big-endian through a linearization table, lossless JPEG (T.81
Annex H, all seven predictors, two components, tiles, restart intervals, written here), deflate
with predictors 34892 and 3 (16-bit floats), with OpcodeList2's GainMap and FixVignetteRadial and
an optional unknown opcode, with an identity hue/saturation map and tone curve, and one whose raw
is in a compression phai-image does not read beside a JPEG preview turned by orientation 6. The
`ljpeg_*` files are lossless JPEG on its own with the samples written (`.u16`): category 16 both
as T.81 says and as DNG 1.0's writers wrote it. tests/dng.rs reads each back within 8 steps inside
the picture and 12 at its edge (Phai Studio's docs/dng.md).

AVIF (`avif_grid_alpha.avif`) is made by tests/avif.rs (`cargo test -p phai-image --test avif -- --ignored
write_`) around the first frame of libaom's 16 × 16 conformance vector (BSD, kept in phai-av1's tests): a 2 × 2
grid in idat cut to 30 × 28, its alpha a grid of the same frame, premultiplied, turned a quarter. AOMedia's own
AVIF test files are under CC licences (some forbid changes or sale), so none is kept here: tests/avif.rs reads
them from `D:\Project.Rust\specs-dl\avif\testFiles` when it is there.

HEIC (`heic_grid_alpha.heic`) is made by tests/heic.rs (`cargo test -p phai-image --test heic -- --ignored
write_`) from pictures of PCM blocks that phai-hevc's own writer makes: nothing in it is anyone else's. Nokia's HEIF
conformance files (github.com/nokiatech/heif_conformance) are read from `D:\Project.Rust\specs-dl\heif\nokia` by
`every_conformance_file` (ignored), not kept here.
