Test pictures for phai-image, made with Pillow 12.3 (libpng and libjpeg underneath) from a 37 x 29
pattern (odd sizes, so partial blocks and MCUs are tested). Each `NAME.rgba` is what Pillow
decoded `NAME.png` / `NAME.jpg` to, as RGBA bytes: the reference program's answer.

GIF, WebP, APNG and the metadata samples are made by `make_more.py` (run it here: `python
make_more.py`) with Pillow 12.3: its own GIF and APNG writers and readers, libwebp underneath for
WebP. `NAME_EXT.rgba` is one picture as RGBA bytes; `NAME_EXT.frames` is every frame of an animation
composited on its canvas, each after its delay in ms (4 bytes, little-endian). `srgb.icc` is the
profile the `orient*` files carry (Pillow's sRGB; it holds the day it was made, so those three
files change when the script runs again). Pillow keeps a palette's colour under a GIF's
transparent pixels, browsers 0: the tests compare colour only where alpha is not 0.
