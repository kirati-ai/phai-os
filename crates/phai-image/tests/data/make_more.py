"""Makes the GIF, WebP, APNG and metadata test pictures with Pillow 12.3 (its own GIF and
APNG writers and readers, libwebp 1.x underneath for WebP), and what Pillow decodes each to:
NAME.rgba is one picture as RGBA bytes; NAME.frames is every frame of an animation composited on
its canvas, one after another, as RGBA bytes, each after a 4-byte little-endian delay in ms.
Run from this folder: python make_more.py"""
import io, struct, math
from PIL import Image, ImageDraw, ImageCms

W, H = 37, 29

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

def save_rgba(name, im):
    open(name, "wb").write(im.convert("RGBA").tobytes())

def save_frames(name, path):
    im = Image.open(path)
    out = bytearray()
    n = getattr(im, "n_frames", 1)
    for i in range(n):
        im.seek(i)
        rgba = im.convert("RGBA").tobytes()  # loads the frame, which sets its duration
        out += struct.pack("<I", int(im.info.get("duration", 0)))
        out += rgba
    open(name, "wb").write(out)
    return n

# --- GIF ---
pal = pattern().convert("RGB").quantize(64)
pal.save("still.gif", interlace=False)
save_rgba("still_gif.rgba", Image.open("still.gif"))
pal.save("interlaced.gif", interlace=True)
t = pattern().convert("RGB").quantize(32)
t.info["transparency"] = 3
t.save("transparent.gif", transparency=3, interlace=False)
save_rgba("transparent_gif.rgba", Image.open("transparent.gif"))
frames = []
for i in range(4):
    f = pattern(seed=i).convert("RGB")
    d = ImageDraw.Draw(f)
    d.rectangle((i * 6, i * 4, i * 6 + 10, i * 4 + 8), fill=(255, 0, 0))
    frames.append(f)
frames[0].save("anim.gif", save_all=True, append_images=frames[1:], duration=[100, 50, 200, 70], loop=0, disposal=[1, 2, 3, 1], optimize=False)
print("anim.gif", save_frames("anim_gif.frames", "anim.gif"))
# small frames over a smaller patch: Pillow crops each frame to what changed
fr2 = [pattern(seed=0).convert("RGB")]
for i in range(1, 5):
    f = fr2[-1].copy()
    ImageDraw.Draw(f).ellipse((i * 5, 3, i * 5 + 8, 11), fill=(0, 0, 255))
    fr2.append(f)
fr2[0].save("anim_patch.gif", save_all=True, append_images=fr2[1:], duration=40, loop=3, optimize=True)
print("anim_patch.gif", save_frames("anim_patch_gif.frames", "anim_patch.gif"))

# --- WebP ---
pattern(alpha=True).save("lossless.webp", lossless=True, method=6, exact=True)
save_rgba("lossless_webp.rgba", Image.open("lossless.webp"))
pattern().convert("RGB").save("lossless_rgb_m0.webp", lossless=True, method=0)
save_rgba("lossless_rgb_m0_webp.rgba", Image.open("lossless_rgb_m0.webp"))
pal.convert("RGB").save("lossless_pal.webp", lossless=True, method=4)
save_rgba("lossless_pal_webp.rgba", Image.open("lossless_pal.webp"))
photo(301, 203).save("lossless_photo.webp", lossless=True, method=5, quality=100)
save_rgba("lossless_photo_webp.rgba", Image.open("lossless_photo.webp"))
pattern().convert("RGB").save("lossy.webp", quality=80, method=4)
save_rgba("lossy_webp.rgba", Image.open("lossy.webp"))
photo(301, 203).save("lossy_photo.webp", quality=75, method=6)
save_rgba("lossy_photo_webp.rgba", Image.open("lossy_photo.webp"))
photo(160, 96).save("lossy_q10.webp", quality=10, method=2)
save_rgba("lossy_q10_webp.rgba", Image.open("lossy_q10.webp"))
photo(160, 96).save("lossy_q100.webp", quality=100, method=3)
save_rgba("lossy_q100_webp.rgba", Image.open("lossy_q100.webp"))
pattern(alpha=True).save("lossy_alpha.webp", quality=85, exact=True)
save_rgba("lossy_alpha_webp.rgba", Image.open("lossy_alpha.webp"))
pattern(alpha=True).save("lossy_alpha_q.webp", quality=60, alpha_quality=40, method=6)
save_rgba("lossy_alpha_q_webp.rgba", Image.open("lossy_alpha_q.webp"))
af = [pattern(alpha=(i % 2 == 1), seed=i) for i in range(4)]
for i, f in enumerate(af):
    ImageDraw.Draw(f).rectangle((i * 6, i * 4, i * 6 + 10, i * 4 + 8), fill=(255, 0, 0, 255))
af[0].save("anim_lossless.webp", save_all=True, append_images=af[1:], duration=[100, 50, 200, 70], loop=0, lossless=True)
print("anim_lossless.webp", save_frames("anim_lossless_webp.frames", "anim_lossless.webp"))
af[0].save("anim_mixed.webp", save_all=True, append_images=af[1:], duration=80, loop=2, allow_mixed=True, quality=70, minimize_size=True)
print("anim_mixed.webp", save_frames("anim_mixed_webp.frames", "anim_mixed.webp"))

# --- APNG ---
ap = [pattern(alpha=True, seed=i) for i in range(4)]
ap[0].save("anim.png", save_all=True, append_images=ap[1:], duration=[100, 50, 200, 70], loop=0, disposal=[0, 1, 2, 0], blend=[0, 0, 0, 0])
print("anim.png", save_frames("anim_png.frames", "anim.png"))
bp = [pattern(seed=0).convert("RGBA")]
for i in range(1, 4):
    f = bp[-1].copy()
    ImageDraw.Draw(f).ellipse((i * 5, 3, i * 5 + 8, 11), fill=(0, 0, 255, 255))
    bp.append(f)
bp[0].save("anim_patch.png", save_all=True, append_images=bp[1:], duration=30, loop=1, disposal=1, blend=1)
print("anim_patch.png", save_frames("anim_patch_png.frames", "anim_patch.png"))

# --- metadata: EXIF orientation and ICC ---
icc = ImageCms.ImageCmsProfile(ImageCms.createProfile("sRGB")).tobytes()
open("srgb.icc", "wb").write(icc)
ex = Image.Exif(); ex[0x0112] = 6
pattern().convert("RGB").save("orient6.jpg", exif=ex.tobytes(), icc_profile=icc, quality=90)
ex8 = Image.Exif(); ex8[0x0112] = 8
pattern().save("orient8.png", exif=ex8.tobytes(), icc_profile=icc)
ex3 = Image.Exif(); ex3[0x0112] = 3
pattern().convert("RGB").save("orient3.webp", exif=ex3.tobytes(), icc_profile=icc, quality=80)
