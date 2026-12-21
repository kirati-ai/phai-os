"""Makes the colour-managed test pictures: ICC profiles of every kind phai-image reads (written
here from ICC.1:2022, numbers only: matrix and tone curves of gamma, parametric and table curves,
grey, lut16 to CIELAB, lutAToB with and without a CLUT, CMYK by lut8 and by lutAToB), pictures
carrying them (PNG, JPEG, WebP, TIFF; CMYK JPEG and TIFF), and NAME.icc.rgba: what littleCMS 2
(through Pillow 12.3's ImageCms) turns each picture's colours to in sRGB, relative colorimetric.
Run from this folder: python make_icc.py"""
import io, struct, math
from PIL import Image, ImageCms

D50 = (0.9642, 1.0, 0.8249)

def s15(v):
    return struct.pack(">i", int(round(v * 65536)))

def pad4(b):
    return b + b"\0" * (-len(b) % 4)

def curv_gamma(g):
    return b"curv" + b"\0" * 4 + struct.pack(">I", 1) + struct.pack(">H", int(round(g * 256)))

def curv_table(f, n):
    return b"curv" + b"\0" * 4 + struct.pack(">I", n) + b"".join(struct.pack(">H", int(round(f(i / (n - 1)) * 65535))) for i in range(n))

def para(kind, *p):
    return b"para" + b"\0" * 4 + struct.pack(">HH", kind, 0) + b"".join(s15(v) for v in p)

def xyz_tag(x):
    return b"XYZ " + b"\0" * 4 + b"".join(s15(v) for v in x)

def profile(cls, space, pcs, tags, v4=False):
    n = len(tags)
    table, data = b"", b""
    at = 128 + 4 + 12 * n
    for sig, body in tags:
        body = pad4(body)
        table += sig + struct.pack(">II", at + len(data), len(body))
        data += body
    size = at + len(data)
    head = struct.pack(">I", size) + b"\0" * 4 + (b"\x04\x30\0\0" if v4 else b"\x02\x10\0\0") + cls + space + pcs
    head += struct.pack(">6H", 2026, 12, 16, 0, 0, 0) + b"acsp" + b"\0" * 4 + struct.pack(">I", 0) + b"\0" * 4 * 2
    head += b"\0" * 8 + struct.pack(">I", 0) + b"".join(s15(v) for v in D50) + b"\0" * 4
    head += b"\0" * (128 - len(head))
    return head + struct.pack(">I", n) + table + data

def bradford(src_white):
    # the Bradford adaptation from src_white to D50
    B = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]]
    def mul(m, v):
        return [sum(m[r][k] * v[k] for k in range(3)) for r in range(3)]
    def inv(m):
        a, b, c = m[0]; d, e, f = m[1]; g, h, i = m[2]
        det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
        return [[(e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det],
                [(f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det],
                [(d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det]]
    s, d = mul(B, src_white), mul(B, D50)
    D = [[d[0] / s[0], 0, 0], [0, d[1] / s[1], 0], [0, 0, d[2] / s[2]]]
    Bi = inv(B)
    def mm(x, y):
        return [[sum(x[r][k] * y[k][c] for k in range(3)) for c in range(3)] for r in range(3)]
    return mm(Bi, mm(D, B)), mul, inv

def colorants(prims, white):
    # the RGB to XYZ matrix of primaries (x, y) and a white (x, y), adapted to D50: its columns
    xyz = lambda x, y: [x / y, 1.0, (1 - x - y) / y]
    W = xyz(*white)
    P = [xyz(*p) for p in prims]
    M = [[P[k][r] for k in range(3)] for r in range(3)]
    A, mul, inv = bradford(W)
    S = mul(inv(M), W)
    M = [[M[r][k] * S[k] for k in range(3)] for r in range(3)]
    MA = [[sum(A[r][j] * M[j][c] for j in range(3)) for c in range(3)] for r in range(3)]
    return [[MA[r][k] for r in range(3)] for k in range(3)]

D65 = (0.3127, 0.3290)
WIDE = colorants([(0.64, 0.33), (0.21, 0.71), (0.15, 0.06)], D65)
P3 = colorants([(0.680, 0.320), (0.265, 0.690), (0.150, 0.060)], D65)
BT2020 = colorants([(0.708, 0.292), (0.170, 0.797), (0.131, 0.046)], D65)
ROMM = [[0.7977, 0.2880, 0.0], [0.1352, 0.7119, 0.0], [0.0313, 0.0001, 0.8249]]

def matrix_profile(cols, trcs):
    tags = [(b"wtpt", xyz_tag(D50))]
    for sig, c in zip((b"rXYZ", b"gXYZ", b"bXYZ"), cols):
        tags.append((sig, xyz_tag(c)))
    for sig, t in zip((b"rTRC", b"gTRC", b"bTRC"), trcs):
        tags.append((sig, t))
    return profile(b"mntr", b"RGB ", b"XYZ ", tags)

def srgb_curve(v):
    return v / 12.92 if v <= 0.04045 else ((v + 0.055) / 1.055) ** 2.4

def bt709_inv(v):
    return v / 4.5 if v < 0.081 else ((v + 0.099) / 1.099) ** (1 / 0.45)

def model_xyz(rgb):
    # a device of P3's colorants with a gamma of 2.0, a little crosstalk: what the tables hold
    l = [c ** 2.0 for c in rgb]
    l = [0.9 * l[0] + 0.1 * l[1], 0.95 * l[1] + 0.05 * l[2], l[2]]
    return [sum(P3[k][r] * l[k] for k in range(3)) for r in range(3)]

def lab(xyz):
    f = lambda t: t ** (1 / 3) if t > (6 / 29) ** 3 else t / (3 * (6 / 29) ** 2) + 4 / 29
    fx, fy, fz = (f(xyz[i] / D50[i]) for i in range(3))
    return 116 * fy - 16, 500 * (fx - fy), 200 * (fy - fz)

def cmyk_xyz(c, m, y, k):
    # a plain CMYK press: each ink takes its share of its light, black of all, a little dot gain
    g = lambda v: v ** 0.85
    r, gg, b = (1 - g(c)) * (1 - g(k)), (1 - g(m)) * (1 - 0.9 * g(k)), (1 - g(y)) * (1 - g(k))
    # the paper itself is the PCS's white (relative colorimetric, ICC.1 6.3.4.3)
    r, gg, b = (0.05 + 0.9 * r) / 0.95, (0.05 + 0.9 * gg) / 0.95, (0.05 + 0.9 * b) / 0.95
    return [sum(WIDE[i][j] * v for i, v in enumerate((r, gg, b))) for j in range(3)]

def grid(n, dims):
    for i in range(n ** dims):
        idx, r = [], i
        for _ in range(dims):
            idx.append(r % n)
            r //= n
        yield [v / (n - 1) for v in reversed(idx)]

def lab16_legacy(L, a, b):
    q = lambda v: max(0, min(65535, int(round(v))))
    return struct.pack(">3H", q(L * 65280 / 100), q((a + 128) * 256), q((b + 128) * 256))

def mft2_rgb_lab():
    g, n, m = 9, 256, 2
    body = b"mft2" + b"\0" * 4 + bytes([3, 3, g, 0])
    for e in (1, 0, 0, 0, 1, 0, 0, 0, 1):
        body += s15(e)
    body += struct.pack(">HH", n, m)
    # input tables: a gentle curve; the CLUT takes what is left of the model
    inc = lambda v: v ** 1.1
    for _ in range(3):
        body += b"".join(struct.pack(">H", int(round(inc(i / (n - 1)) * 65535))) for i in range(n))
    for p in grid(g, 3):
        body += lab16_legacy(*lab(model_xyz([v ** (1 / 1.1) for v in p])))
    for _ in range(3):
        body += struct.pack(">HH", 0, 65535)
    return profile(b"mntr", b"RGB ", b"Lab ", [(b"wtpt", xyz_tag(D50)), (b"A2B0", body)])

def mab(inputs, curves_a, clut, curves_m, matrix, curves_b, outputs=3):
    head_len = 32
    parts, offs = b"", {}
    def put(name, data):
        nonlocal parts
        offs[name] = head_len + len(parts)
        parts += pad4(data)
    put("b", b"".join(pad4(c) for c in curves_b))
    if matrix is not None:
        put("mat", b"".join(s15(v) for v in matrix))
    if curves_m is not None:
        put("m", b"".join(pad4(c) for c in curves_m))
    if clut is not None:
        put("clut", clut)
    if curves_a is not None:
        put("a", b"".join(pad4(c) for c in curves_a))
    body = b"mAB " + b"\0" * 4 + bytes([inputs, outputs, 0, 0])
    for name in ("b", "mat", "m", "clut", "a"):
        body += struct.pack(">I", offs.get(name, 0))
    return body + parts

def clut_bytes(points, dims, f, precision):
    out = bytes([points] * dims + [0] * (16 - dims)) + bytes([precision, 0, 0, 0])
    for p in grid(points, dims):
        for v in f(p):
            v = max(0.0, min(1.0, v))
            out += struct.pack(">H", int(round(v * 65535))) if precision == 2 else bytes([int(round(v * 255))])
    return out

def mab_rgb_xyz():
    # A curves (para 3, sRGB's), an 11-point 16-bit CLUT to XYZ (u1Fixed15 over 0..1), B identity
    sa = para(3, 2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045)
    def f(p):
        lin = [c ** 0.5 for c in p]  # the CLUT's input is linear light; the model wants gamma 2
        return [v * 32768 / 65535 for v in model_xyz(lin)]
    body = mab(3, [sa] * 3, clut_bytes(11, 3, f, 2), None, None, [curv_gamma(1.0)] * 3)
    return profile(b"mntr", b"RGB ", b"XYZ ", [(b"wtpt", xyz_tag(D50)), (b"A2B0", body)], v4=True)

def mab_rgb_matrix():
    # no CLUT: M curves (gamma 2.2 by para 0), the matrix (BT.2020's colorants, over 0..1 of
    # u1Fixed15, with a small offset), B curves (a table)
    s = 32768 / 65535
    mat = [BT2020[c][r] * s for r in range(3) for c in range(3)] + [0.002, 0.002, 0.002]
    body = mab(3, None, None, [para(0, 2.2)] * 3, mat, [curv_table(lambda v: v, 2)] * 3)
    return profile(b"mntr", b"RGB ", b"XYZ ", [(b"wtpt", xyz_tag(D50)), (b"A2B0", body)], v4=True)

def mft1_cmyk_lab():
    g = 9
    body = b"mft1" + b"\0" * 4 + bytes([4, 3, g, 0])
    for e in (1, 0, 0, 0, 1, 0, 0, 0, 1):
        body += s15(e)
    for _ in range(4):
        body += bytes(range(256))
    for p in grid(g, 4):
        L, a, b = lab(cmyk_xyz(*p))
        q = lambda v: max(0, min(255, int(round(v))))
        body += bytes([q(L * 255 / 100), q(a + 128), q(b + 128)])
    for _ in range(3):
        body += bytes(range(256))
    return profile(b"prtr", b"CMYK", b"Lab ", [(b"wtpt", xyz_tag(D50)), (b"A2B0", body)])

def mab_cmyk_lab():
    def f(p):
        L, a, b = lab(cmyk_xyz(*p))
        return [L / 100, (a + 128) / 255, (b + 128) / 255]
    body = mab(4, [para(0, 1.0)] * 4, clut_bytes(9, 4, f, 1), None, None, [curv_gamma(1.0)] * 3)
    return profile(b"prtr", b"CMYK", b"Lab ", [(b"wtpt", xyz_tag(D50)), (b"A2B0", body)], v4=True)

def photo(w=64, h=48):
    im = Image.new("RGB", (w, h))
    px = im.load()
    for y in range(h):
        for x in range(w):
            px[x, y] = ((x * 255) // (w - 1), (y * 255) // (h - 1), ((x * 7 + y * 13) * 3) % 256)
    return im

def cmyk_photo(w=48, h=40):
    im = Image.new("CMYK", (w, h))
    px = im.load()
    for y in range(h):
        for x in range(w):
            px[x, y] = ((x * 255) // (w - 1), (y * 255) // (h - 1), (x * y) % 256, ((x + y) * 5) % 256)
    return im

SRGB = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB"))

def reference(name, im, icc):
    src = ImageCms.ImageCmsProfile(io.BytesIO(icc))
    out = ImageCms.profileToProfile(im, src, SRGB, renderingIntent=ImageCms.Intent.RELATIVE_COLORIMETRIC, outputMode="RGB")
    open(name + ".icc.rgba", "wb").write(out.convert("RGBA").tobytes())

profiles = {
    "wide_gamma": matrix_profile(WIDE, [curv_gamma(563 / 256)] * 3),
    "p3_para": matrix_profile(P3, [para(3, 2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045)] * 3),
    "romm_para": matrix_profile(ROMM, [para(0, 1.8)] * 3),
    "bt2020_table": matrix_profile(BT2020, [curv_table(bt709_inv, 1024)] * 3),
    "lut16_lab": mft2_rgb_lab(),
    "mab_clut": mab_rgb_xyz(),
    "mab_matrix": mab_rgb_matrix(),
}
for key, icc in profiles.items():
    name = "icc_" + key + ".png"
    photo().save(name, icc_profile=icc)
    reference(name, photo(), icc)
# the same picture in the other kinds that carry a profile (lossless, so the colours in are known)
icc = profiles["p3_para"]
photo().save("icc_p3_para.webp", lossless=True, icc_profile=icc)
reference("icc_p3_para.webp", photo(), icc)
photo().save("icc_p3_para.tif", icc_profile=icc)
reference("icc_p3_para.tif", photo(), icc)
# a JPEG: what Pillow decodes it to, then turned
photo().save("icc_wide_gamma.jpg", icc_profile=profiles["wide_gamma"], quality=95)
reference("icc_wide_gamma.jpg", Image.open("icc_wide_gamma.jpg").convert("RGB"), profiles["wide_gamma"])
# and Pillow's decoding of it as stored, to tell where the two JPEG decoders already differ
open("icc_wide_gamma.jpg.stored.rgba", "wb").write(Image.open("icc_wide_gamma.jpg").convert("RGBA").tobytes())
# grey
grey = profile(b"mntr", b"GRAY", b"XYZ ", [(b"wtpt", xyz_tag(D50)), (b"kTRC", curv_gamma(1.8))])
g = photo().convert("L")
g.save("icc_gray.png", icc_profile=grey)
src = ImageCms.ImageCmsProfile(io.BytesIO(grey))
out = ImageCms.profileToProfile(g, src, SRGB, renderingIntent=ImageCms.Intent.RELATIVE_COLORIMETRIC, outputMode="RGB")
open("icc_gray.png.icc.rgba", "wb").write(out.convert("RGBA").tobytes())
# CMYK
for key, icc in (("cmyk_lut8", mft1_cmyk_lab()), ("cmyk_mab", mab_cmyk_lab())):
    c = cmyk_photo()
    c.save("icc_" + key + ".tif", icc_profile=icc)
    reference("icc_" + key + ".tif", c, icc)
    c.save("icc_" + key + ".jpg", icc_profile=icc, quality=95)
    reference("icc_" + key + ".jpg", Image.open("icc_" + key + ".jpg"), icc)
print("made", len(profiles) + 10, "pictures")

# PNG's other colour chunks (PNG Third Edition 11.3.2): each against littleCMS through a profile
# of the same numbers (written here as above)
from PIL import PngImagePlugin

def chunks(name, extra, icc, narrow=False, embed=None):
    info = PngImagePlugin.PngInfo()
    for kind, body in extra:
        info.add(kind, body)
    if embed:
        photo().save(name, pnginfo=info, icc_profile=embed)
    else:
        photo().save(name, pnginfo=info)
    src = photo()
    if narrow:
        src = src.point(lambda v: max(0, min(255, round((v - 16) * 255 / 219))))
    reference(name, src, icc)

SRGB_CURVE = para(3, 2.4, 1 / 1.055, 0.055 / 1.055, 1 / 12.92, 0.04045)
BT709_CURVE = para(3, 1 / 0.45, 1 / 1.099, 0.099 / 1.099, 1 / 4.5, 0.081)
# gAMA alone (1/1.8): sRGB's primaries, a power of 1.8
SRGB_COLS = colorants([(0.64, 0.33), (0.30, 0.60), (0.15, 0.06)], D65)
chunks("png_gama18.png", [(b"gAMA", struct.pack(">I", 55556))], matrix_profile(SRGB_COLS, [curv_gamma(100000 / 55556)] * 3))
# gAMA and cHRM of the wide primaries
chrm = struct.pack(">8I", 31270, 32900, 64000, 33000, 21000, 71000, 15000, 6000)
chunks("png_chrm_gama.png", [(b"gAMA", struct.pack(">I", 45455)), (b"cHRM", chrm)], matrix_profile(WIDE, [curv_gamma(100000 / 45455)] * 3))
# cICP: Display P3 with sRGB's curve, BT.2020 with BT.709's, and BT.709 in narrow range
chunks("png_cicp_p3.png", [(b"cICP", bytes([12, 13, 0, 1]))], matrix_profile(P3, [SRGB_CURVE] * 3))
chunks("png_cicp_2020.png", [(b"cICP", bytes([9, 1, 0, 1]))], matrix_profile(BT2020, [BT709_CURVE] * 3))
chunks("png_cicp_narrow.png", [(b"cICP", bytes([1, 13, 0, 0]))], matrix_profile(SRGB_COLS, [SRGB_CURVE] * 3), narrow=True)
# cICP first: it wins over an iCCP of other colours (PQ too: once it gave way to the iCCP, before
# phai-image read PQ; its .icc.rgba is what the profile would give, now not used)
chunks("png_cicp_over_iccp.png", [(b"cICP", bytes([12, 13, 0, 1]))], matrix_profile(P3, [SRGB_CURVE] * 3), embed=profiles["romm_para"])
chunks("png_pq_gives_way.png", [(b"cICP", bytes([9, 16, 0, 1]))], profiles["romm_para"], embed=profiles["romm_para"])
# gAMA 1/2.2 alone: sRGB as browsers take it (no reference: its colours stay)
info = PngImagePlugin.PngInfo()
info.add(b"gAMA", struct.pack(">I", 45455))
photo().save("png_gama22.png", pnginfo=info)
print("and 8 with PNG's colour chunks")
