"""Makes the DNG test files: a known sRGB scene taken back through DNG 1.7.1.0's processing model
(chapters 5 and 6, written here again from the specification, numbers only) to what a camera
would have stored, then written as DNG of every kind phai-image reads: each Bayer phase, 16 and
12 bits, both byte orders, LinearizationTable, black levels by pattern and by row, ActiveArea and
DefaultCrop, lossless JPEG (ITU-T T.81 Annex H, encoded here: one and two components, every
predictor, restart intervals), Deflate with its predictors, 16-bit floats, LinearRaw, monochrome,
ForwardMatrix, two calibrations weighed by temperature, AsShotWhiteXY, GainMap and
FixVignetteRadial opcodes, an identity hue/saturation map and tone curve, and a raw that cannot
be read (JPEG XL) beside a JPEG preview.

NAME.dng.rgba is the scene each file should give (the preview's file: the preview as Pillow
decodes it). Run from this folder: python make_dng.py"""
import io, math, struct, zlib, heapq
from PIL import Image

W, H = 48, 36

# ---- the scene: smooth colours, inside sRGB

def scene():
    px = []
    for y in range(H):
        for x in range(W):
            u, v = x / (W - 1), y / (H - 1)
            r = 0.15 + 0.7 * u
            g = 0.2 + 0.5 * (0.5 + 0.5 * math.sin(2.2 * v + 1.3 * u))
            b = 0.1 + 0.75 * (1 - u) * v + 0.1 * (1 - v)
            px.append([round(255 * min(max(c, 0), 1)) for c in (r, g, b)])
    return px

def dec(s):
    s /= 255
    return s / 12.92 if s <= 0.04045 else ((s + 0.055) / 1.055) ** 2.4

def enc(l):
    l = min(max(l, 0.0), 1.0)
    return round(255 * (l * 12.92 if l <= 0.0031308 else 1.055 * l ** (1 / 2.4) - 0.055))

# ---- 3 x 3 matrices

def mul(a, b):
    return [[sum(a[r][k] * b[k][c] for k in range(3)) for c in range(3)] for r in range(3)]

def app(m, v):
    return [sum(m[r][k] * v[k] for k in range(3)) for r in range(3)]

def inv(m):
    a, b, c = m[0]; d, e, f = m[1]; g, h, i = m[2]
    det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g)
    return [[(e * i - f * h) / det, (c * h - b * i) / det, (b * f - c * e) / det],
            [(f * g - d * i) / det, (a * i - c * g) / det, (c * d - a * f) / det],
            [(d * h - e * g) / det, (b * g - a * h) / det, (a * e - b * d) / det]]

def diag(v):
    return [[v[0], 0, 0], [0, v[1], 0], [0, 0, v[2]]]

def xyz(x, y):
    return [x / y, 1.0, (1 - x - y) / y]

D50 = [0.9642, 1.0, 0.8249]
D65 = xyz(0.3127, 0.3290)
A = xyz(0.44757, 0.40745)

def bradford(src, dst):
    B = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]]
    s, d = app(B, src), app(B, dst)
    return mul(mul(inv(B), diag([d[i] / s[i] for i in range(3)])), B)

def rgb_xyz(prims, white):
    cols = [xyz(*p) for p in prims]
    m = [[cols[c][r] for c in range(3)] for r in range(3)]
    s = app(inv(m), xyz(*white))
    return mul(m, diag(s))

SRGB_TO_D50 = mul(bradford(D65, D50), rgb_xyz([(0.64, 0.33), (0.30, 0.60), (0.15, 0.06)], (0.3127, 0.3290)))

# an invented camera: XYZ -> camera under D65, and a warmer one for illuminant A
CM_D65 = [[0.6722, -0.0635, -0.0963], [-0.4287, 1.2460, 0.2028], [-0.0908, 0.2162, 0.5668]]
CM_A = [[0.7300, -0.1100, -0.0700], [-0.4000, 1.2000, 0.2400], [-0.0400, 0.1500, 0.6400]]

def mccamy(x, y):
    n = (x - 0.3320) / (0.1858 - y)
    return 449 * n ** 3 + 3525 * n ** 2 + 6823.3 * n + 5520.33

def camera_matrix(white_xy, two):
    """XYZ (D50) -> camera, as chapter 6 builds CameraToXYZ_D50 and Phai scales it (the white
    as shot, its camera neutral at most 1, gives D50 with Y = 1): the inverse."""
    if two:
        t, t1, t2 = mccamy(*white_xy), 2856.0, 6504.0
        w = 1.0 if t <= t1 else 0.0 if t >= t2 else (1 / t - 1 / t2) / (1 / t1 - 1 / t2)
        cm = [[CM_A[r][c] * w + CM_D65[r][c] * (1 - w) for c in range(3)] for r in range(3)]
    else:
        cm = CM_D65
    white = xyz(*white_xy)
    neutral = app(cm, white)
    k = max(neutral)
    neutral = [v / k for v in neutral]
    cam_to_xyz = mul(bradford(white, D50), inv(cm))
    y = app(cam_to_xyz, neutral)[1]
    cam_to_xyz = [[v / y for v in row] for row in cam_to_xyz]
    return inv(cam_to_xyz), neutral, cm

FM = [[0.7, 0.2, 0.0642], [0.25, 0.8, -0.05], [0.0, -0.1, 0.9249]]  # rows of D50 sums: FM . (1,1,1) = D50

# ---- TIFF writing

class Tiff:
    def __init__(self, big=False):
        self.e = ">" if big else "<"
        self.b = bytearray(b"MM\0*" if big else b"II*\0") + b"\0\0\0\0"

    def blob(self, data):
        if len(self.b) % 2:
            self.b += b"\0"
        at = len(self.b)
        self.b += data
        return at

    def ifd(self, tags):
        """tags: {tag: (type, values)} or (type, bytes) for UNDEFINED; returns its offset."""
        e = self.e
        sizes = {1: 1, 2: 1, 3: 2, 4: 4, 5: 8, 7: 1, 10: 8, 11: 4, 12: 8, 13: 4}
        packed = {}
        for tag, (kind, vals) in tags.items():
            if kind in (1, 7) and isinstance(vals, (bytes, bytearray)):
                data = bytes(vals)
            elif kind == 2:
                data = vals.encode() + b"\0"
            elif kind == 3:
                data = b"".join(struct.pack(e + "H", v) for v in vals)
            elif kind in (4, 13):
                data = b"".join(struct.pack(e + "I", v) for v in vals)
            elif kind == 5:
                data = b"".join(struct.pack(e + "II", *frac(v, False)) for v in vals)
            elif kind == 10:
                data = b"".join(struct.pack(e + "ii", *frac(v, True)) for v in vals)
            elif kind == 11:
                data = b"".join(struct.pack(e + "f", v) for v in vals)
            elif kind == 12:
                data = b"".join(struct.pack(e + "d", v) for v in vals)
            else:
                data = bytes(vals)
            packed[tag] = (kind, len(data) // sizes[kind], data)
        # values longer than 4 bytes first, then the IFD
        where = {}
        for tag, (kind, count, data) in packed.items():
            if len(data) > 4:
                where[tag] = self.blob(data)
        at = self.blob(struct.pack(e + "H", len(packed)))
        for tag in sorted(packed):
            kind, count, data = packed[tag]
            self.b += struct.pack(e + "HHI", tag, kind, count)
            self.b += struct.pack(e + "I", where[tag]) if tag in where else data + b"\0" * (4 - len(data))
        self.b += b"\0\0\0\0"
        return at

    def first(self, at):
        self.b[4:8] = struct.pack(self.e + "I", at)

def frac(v, signed):
    d = 10000
    return (int(round(v * d)), d)

# ---- lossless JPEG (T.81 Annex H), written here

def huffman(freq):
    """BITS and HUFFVAL for these symbol counts (T.81 K.2: a reserved code point, lengths 16 at most)."""
    freq = dict(freq)
    freq[256] = 1  # reserved: no code of all ones
    heap = [(f, i, [s]) for i, (s, f) in enumerate(freq.items())]
    heapq.heapify(heap)
    size = {s: 0 for s in freq}
    k = len(heap)
    while len(heap) > 1:
        f1, _, s1 = heapq.heappop(heap)
        f2, _, s2 = heapq.heappop(heap)
        for s in s1 + s2:
            size[s] += 1
        k += 1
        heapq.heappush(heap, (f1 + f2, k, s1 + s2))
    bits = [0] * 40
    for s, l in size.items():
        bits[l] += 1
    i = 39
    while i > 16:
        while bits[i] > 0:
            j = i - 2
            while bits[j] == 0:
                j -= 1
            bits[i] -= 2
            bits[i - 1] += 1
            bits[j + 1] += 2
            bits[j] -= 1
        i -= 1
    while bits[i] == 0:
        i -= 1
    bits[i] -= 1
    order = sorted((s for s in freq if s != 256), key=lambda s: (size[s], s))
    # lengths as adjusted: the most frequent symbols take the shortest codes
    order = sorted((s for s in freq if s != 256), key=lambda s: -freq[s])
    vals, lens = [], []
    for l in range(1, 17):
        for _ in range(bits[l]):
            lens.append(l)
    vals = order[:len(lens)]
    return bits[1:17], vals

def ljpeg(samples, w, h, n, pred, precision=16, restart_rows=0, dng10=False):
    """Samples (row by row, n components a pixel) as a lossless JPEG."""
    def predict(s, x, y, c, fresh):
        i = (y * w + x) * n + c
        if fresh and x == 0:
            return 1 << (precision - 1)
        if fresh or y == 0:
            return s[i - n]
        if x == 0:
            return s[i - w * n]
        a, b, cc = s[i - n], s[i - w * n], s[i - w * n - n]
        return [None, a, b, cc, a + b - cc, a + ((b - cc) >> 1), b + ((a - cc) >> 1), (a + b) >> 1][pred]
    diffs = []
    for y in range(h):
        fresh = y == 0 or (restart_rows and y % restart_rows == 0)
        for x in range(w):
            for c in range(n):
                d = (samples[(y * w + x) * n + c] - predict(samples, x, y, c, fresh)) & 0xFFFF
                if d >= 0x8000:
                    d -= 0x10000
                diffs.append(d)
    def cat(d):
        return 16 if d == -32768 else (abs(d).bit_length())
    freq = {}
    for d in diffs:
        freq[cat(d)] = freq.get(cat(d), 0) + 1
    bits, vals = huffman(freq)
    codes, code, k = {}, 0, 0
    for l in range(1, 17):
        for _ in range(bits[l - 1]):
            codes[vals[k]] = (code, l)
            code += 1
            k += 1
        code <<= 1
    out = bytearray()
    acc, nacc = 0, 0
    def put(v, l):
        nonlocal acc, nacc
        acc = acc << l | v
        nacc += l
        while nacc >= 8:
            byte = (acc >> (nacc - 8)) & 255
            out.append(byte)
            if byte == 255:
                out.append(0)
            nacc -= 8
    def flush():
        nonlocal acc, nacc
        if nacc:
            put((1 << (8 - nacc)) - 1, 8 - nacc)
    i = 0
    marker = 0
    for y in range(h):
        if restart_rows and y and y % restart_rows == 0:
            flush()
            out.extend([0xFF, 0xD0 + marker % 8])
            marker += 1
        for x in range(w):
            for c in range(n):
                d = diffs[i]
                i += 1
                s = cat(d)
                put(*codes[s])
                if 0 < s < 16:
                    put(d if d >= 0 else d - 1 + (1 << s), s)
                elif s == 16 and dng10:
                    # DNG 1.0's writers (appendix A, issue 2): 16 bits after category 16 too
                    put((d - 1 + (1 << 16)) & 0xFFFF, 16)
    flush()
    seg = lambda m, body: bytes([0xFF, m]) + struct.pack(">H", len(body) + 2) + body
    head = b"\xFF\xD8"
    head += seg(0xC4, bytes([0x00]) + bytes(bits) + bytes(vals))
    if restart_rows:
        head += seg(0xDD, struct.pack(">H", restart_rows * w))
    head += seg(0xC3, bytes([precision]) + struct.pack(">HHB", h, w, n) + b"".join(bytes([c + 1, 0x11, 0]) for c in range(n)))
    head += seg(0xDA, bytes([n]) + b"".join(bytes([c + 1, 0x00]) for c in range(n)) + bytes([pred, 0, 0]))
    return head + bytes(out) + b"\xFF\xD9"

# ---- the raw values

def camera_scene(src, white_xy=(0.3127, 0.3290), two=False, forward=False):
    """Each pixel's camera values (linear, 1.0 at the white level) and the white balance."""
    to_cam, neutral, cm = camera_matrix(white_xy, two)
    if forward:
        # chapter 6 with ForwardMatrix: XYZ = FM . diag(1 / neutral) . camera
        to_cam = inv(mul(FM, diag([1 / v for v in neutral])))
    cams = []
    for p in src:
        lin = [dec(v) for v in p]
        cams.append(app(to_cam, app(SRGB_TO_D50, lin)))
    peak = max(max(c) for c in cams)
    # stored at half the white level at most, BaselineExposure bringing it back (as cameras keep
    # headroom: the hue/saturation map, before the exposure, then sees values under 1)
    exposure = math.log2(peak / 0.5)
    k = 2 ** exposure
    return [[v / k for v in c] for c in cams], neutral, exposure, cm

def mosaic(cams, phase):
    """A Bayer mosaic: phase 0 RGGB, 1 GRBG, 2 GBRG, 3 BGGR."""
    pat = [[0, 1, 1, 2], [1, 0, 2, 1], [1, 2, 0, 1], [2, 1, 1, 0]][phase]
    return [cams[y * W + x][pat[(y % 2) * 2 + x % 2]] for y in range(H) for x in range(W)], pat

def colour_tags(neutral, exposure, cm, two=False, forward=False, white_xy=None):
    t = {50706: (1, bytes([1, 4, 0, 0])), 50707: (1, bytes([1, 1, 0, 0])), 50708: (2, "Phai Test Camera"),
         50721: (10, sum(CM_D65 if not two else CM_A, [])), 50778: (3, [21 if not two else 17]),
         50730: (10, [exposure]), 274: (3, [1])}
    if two:
        t[50722] = (10, sum(CM_D65, []))
        t[50779] = (3, [21])
    if forward:
        t[50964] = (10, sum(FM, []))
    if white_xy:
        t[50729] = (5, list(white_xy))
    else:
        t[50728] = (5, neutral)
    return t

def write(name, ifd0_tags, raw_tags, big=False, preview=None):
    f = Tiff(big)
    subs = []
    if preview is not None:
        subs.append(f.ifd(preview(f)))
    raw_at = f.ifd(raw_tags(f))
    tags = dict(ifd0_tags)
    tags[254] = (4, [1])
    tags[256] = (4, [8]); tags[257] = (4, [8]); tags[258] = (3, [8, 8, 8]); tags[262] = (3, [2]); tags[277] = (3, [3])
    thumb = f.blob(bytes([128] * 8 * 8 * 3))
    tags[273] = (4, [thumb]); tags[279] = (4, [8 * 8 * 3]); tags[259] = (3, [1]); tags[278] = (4, [8])
    tags[330] = (4, [raw_at] + subs)
    f.first(f.ifd(tags))
    open(name, "wb").write(f.b)

def strips(values, bps, big):
    if bps == 16:
        return b"".join(struct.pack((">" if big else "<") + "H", v) for v in values)
    if bps == 8:
        return bytes(values)
    # packed, most significant bit first, each row from a byte
    out = bytearray()
    per_row = len(values) // H
    for y in range(H):
        acc, n = 0, 0
        for v in values[y * per_row:(y + 1) * per_row]:
            acc = acc << bps | v
            n += bps
            while n >= 8:
                out.append((acc >> (n - 8)) & 255)
                n -= 8
        if n:
            out.append((acc << (8 - n)) & 255)
    return bytes(out)

def raw_ifd(data, w, h, bps, spp, photometric, compression=1, extra=None, tiles=None):
    def make(f):
        t = {254: (4, [0]), 256: (4, [w]), 257: (4, [h]), 258: (3, [bps] * spp), 259: (3, [compression]),
             262: (3, [photometric]), 277: (3, [spp]), 284: (3, [1])}
        if tiles:
            tw, th, pieces = tiles
            offs = [f.blob(p) for p in pieces]
            t[322] = (4, [tw]); t[323] = (4, [th]); t[324] = (4, offs); t[325] = (4, [len(p) for p in pieces])
        else:
            t[273] = (4, [f.blob(data)]); t[279] = (4, [len(data)]); t[278] = (4, [h])
        t.update(extra or {})
        return t
    return make

def store(lin, black, white, table=None):
    """Linear values (0 to 1) as stored integers: through the inverse of LinearizationTable."""
    out = []
    for v in lin:
        s = black + v * (white - black)
        if table:
            # the stored code whose table entry is nearest
            lo, hi = 0, len(table) - 1
            while lo < hi:
                mid = (lo + hi) // 2
                if table[mid] < s:
                    lo = mid + 1
                else:
                    hi = mid
            if lo > 0 and abs(table[lo - 1] - s) <= abs(table[lo] - s):
                lo -= 1
            out.append(lo)
        else:
            out.append(int(round(min(max(s, 0), 65535))))
    return out

CFA = {33421: (3, [2, 2]), 50711: (3, [1])}

def main():
    src = scene()
    expect = bytes(v for p in src for v in p + [255])
    made = []

    def done(name, want=expect):
        open(name + ".rgba", "wb").write(want)
        made.append(name)

    # 1. RGGB, 16 bits, masked border (ActiveArea), DefaultCrop, a black level per colour
    cams, neutral, ex, cm = camera_scene(src)
    m, pat = mosaic(cams, 0)
    black = [512, 530, 520, 540]
    full_w, full_h = W + 4, H + 2  # 4 columns and 2 rows masked at the top-left... and a crop margin
    # the active area is W x H at (2, 4); its outer 2 pixels are cropped away by DefaultCrop
    vals = []
    for y in range(full_h):
        for x in range(full_w):
            ay, ax = y - 2, x - 4
            if ay < 0 or ax < 0:
                vals.append(500)  # masked
            else:
                b = black[(ay % 2) * 2 + ax % 2]
                vals.append(int(round(b + m[ay * W + ax] * (60000 - b))))
    extra = dict(CFA)
    extra.update({33422: (1, bytes(pat)), 50829: (4, [2, 4, 2 + H, 4 + W]), 50713: (3, [2, 2]), 50714: (4, black),
                  50717: (4, [60000]), 50719: (4, [2, 2]), 50720: (4, [W - 4, H - 4])})
    write("dng_rggb16.dng", colour_tags(neutral, ex, cm), raw_ifd(strips(vals, 16, False), full_w, full_h, 16, 1, 32803, extra=extra))
    crop = bytes(v for y in range(2, H - 2) for x in range(2, W - 2) for v in src[y * W + x] + [255])
    done("dng_rggb16.dng", crop)

    # 2. BGGR, 12 bits packed, big-endian, LinearizationTable, BlackLevelDeltaV
    m, pat = mosaic(cams, 3)
    table = [int(round(65535 * (i / 4095) ** 2.0)) for i in range(4096)]
    dv = [3.0 * math.sin(y) for y in range(H)]
    lin = []
    for y in range(H):
        for x in range(W):
            lin.append(m[y * W + x])
    stored = []
    for y in range(H):
        row = store(lin[y * W:(y + 1) * W], 1024 + dv[y], 65000, table)
        stored += row
    extra = dict(CFA)
    extra.update({33422: (1, bytes(pat)), 50712: (3, table), 50714: (3, [1024]), 50716: (10, dv), 50717: (3, [65000])})
    write("dng_bggr12_be.dng", colour_tags(neutral, ex, cm), raw_ifd(strips(stored, 12, True), W, H, 12, 1, 32803, extra=extra), big=True)
    done("dng_bggr12_be.dng")

    # 3. GRBG, lossless JPEG of two components (half the width), 16 x 16 tiles, ForwardMatrix
    cams_f, neutral_f, ex_f, cm_f = camera_scene(src, forward=True)
    m, pat = mosaic(cams_f, 1)
    vals = store(m, 0, 65535)
    pieces = []
    for ty in range(0, H, 16):
        for tx in range(0, W, 16):
            tile = [vals[min(ty + y, H - 1) * W + min(tx + x, W - 1)] for y in range(16) for x in range(16)]
            pieces.append(ljpeg(tile, 8, 16, 2, 1))
    extra = dict(CFA)
    extra[33422] = (1, bytes(pat))
    write("dng_grbg_ljpeg.dng", colour_tags(neutral_f, ex_f, cm_f, forward=True), raw_ifd(None, W, H, 16, 1, 32803, 7, extra, tiles=(16, 16, pieces)))
    done("dng_grbg_ljpeg.dng")

    # 4. GBRG, lossless JPEG of one component, each predictor, restart intervals; two
    #    calibrations (A and D65) and the white as xy
    white_xy = (0.3800, 0.3800)
    cams2, neutral2, ex2, cm2 = camera_scene(src, white_xy=white_xy, two=True)
    m, pat = mosaic(cams2, 2)
    vals = store(m, 256, 16383)
    for pred in range(1, 8):
        data = ljpeg(vals, W, H, 1, pred, precision=14, restart_rows=6 if pred % 2 else 0)
        extra = dict(CFA)
        extra.update({33422: (1, bytes(pat)), 50714: (3, [256]), 50717: (3, [16383])})
        name = f"dng_gbrg_ljpeg{pred}.dng"
        write(name, colour_tags(neutral2, ex2, cm2, two=True, white_xy=white_xy), raw_ifd(data, W, H, 16, 1, 32803, 7, extra))
        done(name)

    # 5. LinearRaw, three samples, Deflate with the horizontal predictor two pixels apart
    vals = [int(round(v * 65535)) for c in cams for v in c]
    rows = []
    for y in range(H):
        row = vals[y * W * 3:(y + 1) * W * 3]
        d = row[:]
        for i in range(len(row) - 1, 5, -1):
            d[i] = (row[i] - row[i - 6]) & 0xFFFF
        rows.append(b"".join(struct.pack("<H", v) for v in d))
    data = zlib.compress(b"".join(rows))
    write("dng_linear_deflate.dng", colour_tags(neutral, ex, cm), raw_ifd(data, W, H, 16, 3, 34892, 8, {317: (3, [34892])}))
    done("dng_linear_deflate.dng")

    # 6. LinearRaw of 16-bit floats, Deflate with the floating-point predictor (TN3)
    rows = []
    for y in range(H):
        vals = [v for c in cams[y * W:(y + 1) * W] for v in c]
        b = b"".join(struct.pack(">e", v) for v in vals)
        n = len(vals)
        planes = bytearray(2 * n)
        for i in range(n):
            planes[i] = b[2 * i]
            planes[n + i] = b[2 * i + 1]
        for i in range(len(planes) - 1, 2, -1):
            planes[i] = (planes[i] - planes[i - 3]) & 255
        rows.append(bytes(planes))
    data = zlib.compress(b"".join(rows))
    write("dng_float16.dng", colour_tags(neutral, ex, cm), raw_ifd(data, W, H, 16, 3, 34892, 8, {317: (3, [3]), 339: (3, [3, 3, 3])}))
    done("dng_float16.dng")

    # 7. monochrome LinearRaw: the scene's luminance
    lum = [sum(SRGB_TO_D50[1][k] * dec(p[k]) for k in range(3)) for p in src]
    vals = [int(round(v * 65535)) for v in lum]
    t0 = {50706: (1, bytes([1, 4, 0, 0])), 50708: (2, "Phai Test Mono"), 274: (3, [1])}
    write("dng_mono.dng", t0, raw_ifd(strips(vals, 16, False), W, H, 16, 1, 34892))
    done("dng_mono.dng", bytes(v for l in lum for v in [enc(l)] * 3 + [255]))

    # 8. GainMap (OpcodeList2, the mosaic darkened toward the corners) and FixVignetteRadial
    #    (OpcodeList3): the stored values are the scene divided by both gains
    m, pat = mosaic(cams, 0)
    gpv, gph = 5, 6
    gains = [1.0 + 0.6 * ((i / (gpv - 1) - 0.5) ** 2 + (j / (gph - 1) - 0.5) ** 2) for i in range(gpv) for j in range(gph)]
    def gain_at(y, x):
        fy = min(max((y + 0.5) / H / (1 / (gpv - 1)), 0), gpv - 1)
        fx = min(max((x + 0.5) / W / (1 / (gph - 1)), 0), gph - 1)
        y0, x0 = min(int(fy), gpv - 2), min(int(fx), gph - 2)
        ty, tx = fy - y0, fx - x0
        g = lambda a, b: gains[a * gph + b]
        return (g(y0, x0) * (1 - tx) + g(y0, x0 + 1) * tx) * (1 - ty) + (g(y0 + 1, x0) * (1 - tx) + g(y0 + 1, x0 + 1) * tx) * ty
    k = [0.25, 0.0, 0.0, 0.0, 0.0]
    cx, cy = 0.5 * (W - 1), 0.5 * (H - 1)
    mm = math.hypot(cx, cy)
    def vig(y, x):
        r2 = ((x - cx) ** 2 + (y - cy) ** 2) / mm ** 2
        return 1 + k[0] * r2
    vals = [int(round(m[y * W + x] / gain_at(y, x) / vig(y, x) * 65535)) for y in range(H) for x in range(W)]
    gm = struct.pack(">IIIIIIII", 0, 0, H, W, 0, 1, 1, 1) + struct.pack(">II", gpv, gph) + struct.pack(">dddd", 1 / (gpv - 1), 1 / (gph - 1), 0, 0) + struct.pack(">I", 1) + b"".join(struct.pack(">f", g) for g in gains)
    list2 = struct.pack(">I", 1) + struct.pack(">IIII", 9, 0x01030000, 0, len(gm)) + gm
    vr = struct.pack(">ddddddd", *k, 0.5, 0.5)
    list3 = struct.pack(">I", 2) + struct.pack(">IIII", 3, 0x01030000, 0, len(vr)) + vr
    # and an opcode not read here, marked optional: skipped
    list3 += struct.pack(">IIII", 999, 0x01030000, 1, 4) + b"\0\0\0\0"
    extra = dict(CFA)
    extra.update({33422: (1, bytes(pat)), 51009: (7, list2), 51022: (7, list3)})
    write("dng_opcodes.dng", colour_tags(neutral, ex, cm), raw_ifd(strips(vals, 16, False), W, H, 16, 1, 32803, extra=extra))
    done("dng_opcodes.dng")

    # 9. an identity hue/saturation map and tone curve change nothing
    m, pat = mosaic(cams, 0)
    vals = store(m, 0, 65535)
    t0 = colour_tags(neutral, ex, cm)
    t0[50937] = (4, [6, 2, 1])
    t0[50938] = (11, [0.0, 1.0, 1.0] * 12)
    t0[50940] = (11, [0.0, 0.0, 0.5, 0.5, 1.0, 1.0])
    extra = dict(CFA)
    extra[33422] = (1, bytes(pat))
    write("dng_identity_profile.dng", t0, raw_ifd(strips(vals, 16, False), W, H, 16, 1, 32803, extra=extra))
    done("dng_identity_profile.dng")

    # 10. a raw that cannot be read here (JPEG XL), a JPEG preview beside it, turned (orientation 6)
    buf = io.BytesIO()
    Image.frombytes("RGB", (W, H), bytes(v for p in src for v in p)).save(buf, "JPEG", quality=95)
    jpeg = buf.getvalue()
    def preview(f):
        return {254: (4, [1]), 256: (4, [W]), 257: (4, [H]), 258: (3, [8, 8, 8]), 259: (3, [7]), 262: (3, [6]),
                277: (3, [3]), 273: (4, [f.blob(jpeg)]), 279: (4, [len(jpeg)]), 278: (4, [H]), 50970: (4, [2])}
    t0 = colour_tags(neutral, ex, cm)
    t0[274] = (3, [6])
    write("dng_preview.dng", t0, raw_ifd(b"\xFF\x0A" + b"\0" * 64, W, H, 16, 1, 32803, 52546, {**CFA, 33422: (1, bytes([0, 1, 1, 2]))}), preview=preview)
    done("dng_preview.dng", Image.open(io.BytesIO(jpeg)).convert("RGBA").tobytes())

    # lossless JPEG on its own: differences of 32768 (category 16, no bits after it; and as DNG
    # 1.0's writers stored it), and three components of 12 bits by predictor 7 with restarts
    samples = [0, 32768, 0, 65535, 1, 40000, 3, 32770] * 2 + list(range(0, 65535, 4096))
    open("ljpeg_cat16.u16", "wb").write(b"".join(struct.pack("<H", v) for v in samples))
    open("ljpeg_cat16.ljpg", "wb").write(ljpeg(samples, 16, 2, 1, 1))
    open("ljpeg_cat16_dng10.ljpg", "wb").write(ljpeg(samples, 16, 2, 1, 1, dng10=True))
    samples = [(x * 37 + y * 91 + c * 1000 + (x * y) % 17) % 4096 for y in range(10) for x in range(9) for c in range(3)]
    open("ljpeg_3c12.u16", "wb").write(b"".join(struct.pack("<H", v) for v in samples))
    open("ljpeg_3c12.ljpg", "wb").write(ljpeg(samples, 9, 10, 3, 7, precision=12, restart_rows=3))
    print("made", len(made), "DNG files:", " ".join(made), "and 3 lossless JPEGs")

main()
