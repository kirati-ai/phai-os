"""Makes the BMP, ICO, CUR, TIFF, DDS and CMYK JPEG test pictures: the kinds Windows' own imaging
(WIC) opened for Phai Studio's PictureBox before phai-image read them. Pillow 12.3 writes most
(libtiff underneath for TIFF's LZW, Deflate, JPEG and fax); the rest are written byte by byte
here from the formats' documents (BMP's other headers, 16-bit and top-down rows, TIFF's tiles and
planes, DDS's blocks).

What each decodes to is then written by wic_decode.ps1 (Windows' WIC, as PictureBox read it):
NAME_EXT.rgba, RGBA bytes. ICO and CUR are the exception: phai-image takes the largest picture, as
Pillow does, where WIC's PictureBox took the file's first, so their references are Pillow's.
Run from this folder: python -I make_wic.py, then powershell -File wic_decode.ps1"""
import io, struct, random
import math
from PIL import Image, ImageDraw

W, H = 37, 29

# the same pictures as make_more.py (copied: importing it would run it)
def pattern(w=W, h=H, alpha=False, seed=0):
    im = Image.new("RGBA", (w, h))
    px = im.load()
    for y in range(h):
        for x in range(w):
            r = (x * 255 // max(w - 1, 1) + seed * 40) % 256
            g = (y * 255 // max(h - 1, 1) + seed * 70) % 256
            b = ((x ^ y) * 9 + seed * 30) % 256
            a = 255 if not alpha else (0 if (x + y) % 11 == 0 else (x * 7 + y * 3) % 256)
            px[x, y] = (r, g, b, a)
    d = ImageDraw.Draw(im)
    d.ellipse((w // 4, h // 4, w * 3 // 4, h * 3 // 4), fill=(250, 240, 20, 255 if not alpha else 200))
    return im

def photo(w, h):
    # smooth shapes and fine detail, as a photograph has, for the lossy coder
    im = Image.new("RGB", (w, h))
    px = im.load()
    for y in range(h):
        for x in range(w):
            v = math.sin(x / 7.0) * math.cos(y / 11.0)
            px[x, y] = (int(128 + 100 * v), int(128 + 90 * math.sin((x + y) / 13.0)), int((x * y) % 251))
    d = ImageDraw.Draw(im)
    for i in range(12):
        d.rectangle((i * w // 13, i * h // 17, i * w // 13 + 9, i * h // 17 + 25), fill=(i * 20, 255 - i * 20, 90))
        d.line((0, i * 13, w, h - i * 9), fill=(255, 255, 255), width=1)
    return im


rnd = random.Random(16)
W, H = 37, 29
rgb = pattern().convert("RGB")
rgba = pattern(alpha=True)

def save(name, data):
    open(name, "wb").write(data)

# --- BMP: Pillow's (1, 4?, 8, 24, 32 bits; RLE8) -------------------------------------------
rgb.convert("1").save("w_1bit.bmp")
rgb.quantize(16).save("w_4bit.bmp")
rgb.quantize(200).save("w_8bit.bmp")
rgb.save("w_24bit.bmp")
rgb.quantize(200).save("w_rle8.bmp", compression="bmp_rle")

def bmp(header, pixels, table=b"", off=None):
    off = off if off is not None else 14 + len(header) + len(table)
    body = header + table + pixels
    return b"BM" + struct.pack("<IHHI", 14 + len(body), 0, 0, off) + body

def rows(im, bpp, top_down=False, pack=None):
    out = b""
    ys = range(im.height) if top_down else range(im.height - 1, -1, -1)
    px = im.load()
    for y in ys:
        row = b"".join(pack(px[x, y]) for x in range(im.width))
        row += b"\0" * (-len(row) % 4)
        out += row
    return out

# 24 bits, rows top-down (a negative height)
save("w_topdown.bmp", bmp(struct.pack("<IiiHHIIiiII", 40, W, -H, 1, 24, 0, 0, 2835, 2835, 0, 0), rows(rgb, 24, True, lambda p: bytes((p[2], p[1], p[0])))))
# 16 bits 5-5-5 (BI_RGB) and 5-6-5 (BI_BITFIELDS)
p555 = lambda p: struct.pack("<H", (p[0] >> 3) << 10 | (p[1] >> 3) << 5 | p[2] >> 3)
p565 = lambda p: struct.pack("<H", (p[0] >> 3) << 11 | (p[1] >> 2) << 5 | p[2] >> 3)
save("w_555.bmp", bmp(struct.pack("<IiiHHIIiiII", 40, W, H, 1, 16, 0, 0, 0, 0, 0, 0), rows(rgb, 16, pack=p555)))
save("w_565.bmp", bmp(struct.pack("<IiiHHIIiiII", 40, W, H, 1, 16, 3, 0, 0, 0, 0, 0), rows(rgb, 16, pack=p565), struct.pack("<III", 0xF800, 0x07E0, 0x001F)))
# 32 bits with an alpha mask (BITMAPV5HEADER, BI_BITFIELDS)
v5 = struct.pack("<IiiHHIIiiII", 124, W, H, 1, 32, 3, 0, 2835, 2835, 0, 0) + struct.pack("<IIII", 0x00FF0000, 0x0000FF00, 0x000000FF, 0xFF000000) + b"sRGB" + b"\0" * 36 + b"\0" * 12 + struct.pack("<IIII", 4, 0, 0, 0)
assert len(v5) == 124
save("w_v5alpha.bmp", bmp(v5, rows(rgba, 32, pack=lambda p: bytes((p[2], p[1], p[0], p[3])))))
# 32 bits BI_RGB: the fourth byte is unused (Windows shows the picture opaque)
save("w_32rgb.bmp", bmp(struct.pack("<IiiHHIIiiII", 40, W, H, 1, 32, 0, 0, 0, 0, 0, 0), rows(rgba, 32, pack=lambda p: bytes((p[2], p[1], p[0], p[3])))))
# OS/2's BITMAPCOREHEADER: 12 bytes, 3-byte colours
q = rgb.quantize(256)
pal = q.getpalette()[: 256 * 3]
table = b"".join(bytes((pal[i * 3 + 2], pal[i * 3 + 1], pal[i * 3])) for i in range(256))
save("w_core.bmp", bmp(struct.pack("<IHHHH", 12, W, H, 1, 8), rows(q, 8, pack=lambda p: bytes((p,))), table))
# RLE4 by hand: runs and literals of a 16-colour picture
q4 = rgb.quantize(16)
pal4 = q4.getpalette()[:48]
table4 = b"".join(bytes((pal4[i * 3 + 2], pal4[i * 3 + 1], pal4[i * 3], 0)) for i in range(16))
data = b""
px = q4.load()
for y in range(H - 1, -1, -1):
    line = [px[x, y] for x in range(W)]
    x = 0
    while x < W:
        n = 1
        while x + n < W and n < 255 and line[x + n] == line[x]:
            n += 1
        if n >= 3 or W - x < 3:
            data += bytes((n, line[x] << 4 | line[x]))
            x += n
        else:
            k = min(W - x, 12)
            lit = line[x : x + k] + [0] * (k % 2)
            b = bytes(lit[i] << 4 | lit[i + 1] for i in range(0, len(lit), 2))
            data += bytes((0, k)) + b + b"\0" * (len(b) % 2)
            x += k
    data += b"\0\0"
data += b"\0\1"
save("w_rle4.bmp", bmp(struct.pack("<IiiHHIIiiII", 40, W, H, 1, 4, 2, len(data), 0, 0, 16, 0), data, table4))

# --- ICO and CUR -----------------------------------------------------------------------------
icon = pattern(32, 32, alpha=True)
icon.save("w_png.ico", sizes=[(16, 16), (32, 32)])
icon.save("w_bmp.ico", sizes=[(16, 16), (32, 32)], bitmap_format="bmp")
# a 4-bit icon with its AND mask, by hand: the oldest kind
q = icon.convert("RGB").quantize(16)
pal = q.getpalette()[:48]
dib = struct.pack("<IiiHHIIiiII", 40, 32, 64, 1, 4, 0, 0, 0, 0, 16, 0) + b"".join(bytes((pal[i * 3 + 2], pal[i * 3 + 1], pal[i * 3], 0)) for i in range(16))
px, apx = q.load(), icon.load()
for y in range(31, -1, -1):
    dib += bytes(px[x, y] << 4 | px[x + 1, y] for x in range(0, 32, 2))
for y in range(31, -1, -1):
    bits = 0
    for x in range(32):
        bits = bits << 1 | (apx[x, y][3] < 128)
    dib += struct.pack(">I", bits)
save("w_and.ico", struct.pack("<HHH", 0, 1, 1) + struct.pack("<BBBBHHII", 32, 32, 16, 0, 1, 4, len(dib), 22) + dib)
open("w_and_ico.rgba", "wb").write(Image.open("w_and.ico").convert("RGBA").tobytes())
# a cursor: type 2, its hot spot where an icon has planes and bits
png = io.BytesIO()
icon.save(png, "PNG")
png = png.getvalue()
save("w.cur", struct.pack("<HHH", 0, 2, 1) + struct.pack("<BBBBHHII", 32, 32, 0, 0, 5, 7, len(png), 22) + png)
for n in ("w_png.ico", "w_bmp.ico"):
    open(n.replace(".", "_") + ".rgba", "wb").write(Image.open(n).convert("RGBA").tobytes())
open("w_cur.rgba", "wb").write(icon.tobytes())

# --- TIFF: Pillow and libtiff --------------------------------------------------------------
rgb.save("w_none.tif")
rgb.save("w_packbits.tif", compression="packbits")
rgb.save("w_lzw.tif", compression="tiff_lzw")
rgb.save("w_lzw_pred.tif", compression="tiff_lzw", tiffinfo={317: 2})
rgb.save("w_deflate.tif", compression="tiff_adobe_deflate")
photo(64, 48).save("w_jpeg.tif", compression="jpeg")
rgba.save("w_rgba.tif", compression="tiff_lzw")
rgb.convert("L").save("w_grey.tif")
rgba.convert("LA").save("w_greya.tif")
rgb.quantize(64).save("w_pal.tif")
rgb.convert("CMYK").save("w_cmyk.tif")
# 16 bits a sample over the whole range (each 8-bit value times 257, and a little more)
g16 = Image.frombytes("I;16", (W, H), b"".join(struct.pack("<H", min(65535, v * 257 + (v * 31) % 257)) for v in rgb.convert("L").tobytes()))
g16.save("w_16.tif")
page = Image.new("1", (300, 120), 1)
from PIL import ImageDraw
d = ImageDraw.Draw(page)
for i in range(9):
    d.rectangle((i * 31, 5 + i * 3, i * 31 + 17, 60 + i * 5), fill=0)
    d.line((0, i * 13, 299, 119 - i * 11), fill=0, width=1 + i % 3)
d.ellipse((150, 20, 290, 110), outline=0, width=4)
page.save("w_g4.tif", compression="group4")
page.save("w_g3.tif", compression="group3")
page.save("w_ccitt.tif", compression="tiff_ccitt")
page.save("w_1bit.tif")

def tiff(entries, blobs):
    """A little-endian TIFF: entries (tag, type, count, value or blob name), the blobs after."""
    head = 8
    ifd_len = 2 + 12 * len(entries) + 4
    at = head + ifd_len
    place = {}
    tail = b""
    for name, b in blobs.items():
        place[name] = at + len(tail)
        tail += b + b"\0" * (len(b) % 2)
    ifd = struct.pack("<H", len(entries))
    for tag, kind, count, v in sorted(entries):
        if isinstance(v, str):
            ifd += struct.pack("<HHII", tag, kind, count, place[v])
        elif kind == 3 and count == 1:
            ifd += struct.pack("<HHIHH", tag, kind, count, v, 0)
        else:
            ifd += struct.pack("<HHII", tag, kind, count, v)
    ifd += b"\0\0\0\0"
    return b"II*\0" + struct.pack("<I", head) + ifd + tail, place

def tiff2(entries, blobs, offsets_of):
    """tiff(), twice: the second time with the offsets blob giving where the first put the data."""
    _, place = tiff(entries, blobs)
    blobs = dict(blobs, offs=offsets_of(place))
    return tiff(entries, blobs)[0]

# planar: R, G, B each a plane of one strip
planes = [rgb.tobytes()[c::3] for c in range(3)]
blobs = {"r": planes[0], "g": planes[1], "b": planes[2]}
save("w_planar.tif", tiff2([(256, 3, 1, W), (257, 3, 1, H), (258, 3, 3, "bps"), (259, 3, 1, 1), (262, 3, 1, 2), (273, 4, 3, "offs"), (277, 3, 1, 3), (278, 3, 1, H), (279, 4, 3, "counts"), (284, 3, 1, 2)],
                            {"bps": struct.pack("<HHH", 8, 8, 8), "offs": b"\0" * 12, "counts": struct.pack("<III", W * H, W * H, W * H), **blobs},
                            lambda place: struct.pack("<III", place["r"], place["g"], place["b"])))
# tiles of 16 x 16 (the picture 37 x 29: tiles past its edge, as TIFF stores them whole)
tiles = []
px = rgb.load()
for ty in range(0, H, 16):
    for tx in range(0, W, 16):
        t = b""
        for y in range(16):
            for x in range(16):
                t += bytes(px[tx + x, ty + y]) if tx + x < W and ty + y < H else b"\0\0\0"
        tiles.append(t)
n = len(tiles)
blob = b"".join(tiles)
save("w_tiles.tif", tiff2([(256, 3, 1, W), (257, 3, 1, H), (258, 3, 3, "bps"), (259, 3, 1, 1), (262, 3, 1, 2), (277, 3, 1, 3), (322, 3, 1, 16), (323, 3, 1, 16), (324, 4, n, "offs"), (325, 4, n, "counts")],
                           {"bps": struct.pack("<HHH", 8, 8, 8), "offs": b"\0" * (4 * n), "counts": struct.pack("<" + "I" * n, *[768] * n), "tiles": blob},
                           lambda place: struct.pack("<" + "I" * n, *[place["tiles"] + 768 * i for i in range(n)])))

# --- JPEG: CMYK (Pillow writes Adobe's APP14, inverted as Photoshop does) -------------------
photo(40, 24).convert("CMYK").save("w_cmyk.jpg", quality=90)

# --- DDS: every kind of block, random, so each mode is met ---------------------------------
def dds(four, data, w=W, h=H, bits=0, masks=(0, 0, 0, 0), flags=4, dx10=None):
    pf = struct.pack("<II4sIIIII", 32, flags, four, bits, *masks)
    head = struct.pack("<IIIIIII", 124, 0x1007, h, w, 0, 0, 1) + b"\0" * 44 + pf + struct.pack("<IIIII", 0x1000, 0, 0, 0, 0)
    assert len(head) == 124
    return b"DDS " + head + (dx10 or b"") + data

blocks = ((W + 3) // 4) * ((H + 3) // 4)
def rb(n):
    return bytes(rnd.randrange(256) for _ in range(n))
bc1 = b""
for i in range(blocks):
    c0, c1 = rnd.randrange(65536), rnd.randrange(65536)
    if i % 2:
        c0, c1 = min(c0, c1), max(c0, c1)  # three colours and see-through
    else:
        c0, c1 = max(c0, c1), min(c0, c1) + (c0 == c1)
    bc1 += struct.pack("<HH", c0 & 0xFFFF, c1 & 0xFFFF) + rb(4)
save("w_dxt1.dds", dds(b"DXT1", bc1))
save("w_dxt3.dds", dds(b"DXT3", b"".join(rb(8) + bc1[i * 8 : i * 8 + 8] for i in range(blocks))))
bc3 = b""
for i in range(blocks):
    a0, a1 = rnd.randrange(256), rnd.randrange(256)
    if i % 2:
        a0, a1 = min(a0, a1), max(a0, a1)
    bc3 += bytes((a0, a1)) + rb(6) + bc1[i * 8 : i * 8 + 8]
save("w_dxt5.dds", dds(b"DXT5", bc3))
# uncompressed: WIC does not open these (its DDS reader takes only blocks); their reference is
# the pixels written
raw = rgba.tobytes()
bgra = b"".join(bytes((raw[i + 2], raw[i + 1], raw[i], raw[i + 3])) for i in range(0, len(raw), 4))
save("w_bgra.dds", dds(b"\0\0\0\0", bgra, bits=32, masks=(0xFF0000, 0xFF00, 0xFF, 0xFF000000), flags=0x41))
save("w_dx10_rgba.dds", dds(b"DX10", raw, dx10=struct.pack("<IIIII", 28, 3, 0, 1, 0)))
save("w_bgra_dds.rgba", raw)
save("w_dx10_rgba_dds.rgba", raw)
save("w_dx10_bc1.dds", dds(b"DX10", bc1, dx10=struct.pack("<IIIII", 71, 3, 0, 1, 0)))
# Where Windows' reader is not the reference (wic_decode.ps1 leaves these alone): a CCITT
# Modified Huffman TIFF, which WIC shows as its negative where libtiff (the TIFF reference library)
# and Pillow show the page; and CMYK, which WIC turns to RGB through Windows' own CMYK profile where
# phai-image (with no CMYK profile yet) and Pillow work it out plainly.
for n in ("w_ccitt.tif", "w_cmyk.tif", "w_cmyk.jpg"):
    open(n.replace(".", "_") + ".rgba", "wb").write(Image.open(n).convert("RGBA").tobytes())
print("made")
