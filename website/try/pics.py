# The guide's pictures: python website/try/pics.py SHOTS_DIR OUT_DIR
# SHOTS_DIR holds the installer's own screens (1280 x 800, taken as a CD was tried): lang, disk, person, progress, end,
# login, desktop (the program panel open), manager .png. Each is cut to its part and what a person must choose is underlined.
import os, sys
from PIL import Image, ImageDraw

here = os.path.dirname(os.path.abspath(__file__))
shots, out = sys.argv[1], sys.argv[2]
old = os.path.join(here, "..", "public", "shots")
LINE = (255, 59, 48)
CARD = (280, 190, 1000, 640)
# name: (file, the part shown, underlines (x0, x1, y) in the whole picture)
PICS = {
    "rufus": (os.path.join(old, "install-a2-rufus.webp"), None, [(42, 276, 220), (750, 830, 307), (564, 634, 1034)]),
    "dd": (os.path.join(old, "install-a2-dd.webp"), None, [(159, 427, 445), (712, 750, 535)]),
    "secureboot": (os.path.join(old, "install-a3-secureboot.webp"), None, [(240, 304, 117)]),
    "bootmenu": (os.path.join(old, "install-a4-bootmenu.webp"), None, [(22, 386, 156)]),
    "lang": ("lang.png", CARD, [(561, 594, 340), (552, 605, 395), (855, 895, 609)]),
    "disk": ("disk.png", CARD, [(362, 656, 371), (350, 680, 552), (855, 895, 609)]),
    "person": ("person.png", CARD, [(852, 898, 609)]),
    "progress": ("progress.png", CARD, []),
    "end": ("end.png", CARD, [(832, 918, 609)]),
    "login": ("login.png", None, []),
    "desktop": ("desktop.png", None, []),
    "manager": ("manager.png", None, []),
}
os.makedirs(out, exist_ok=True)
for name, (src, part, lines) in PICS.items():
    im = Image.open(os.path.join(shots, src)).convert("RGB")
    d = ImageDraw.Draw(im)
    for x0, x1, y in lines:
        d.rounded_rectangle((x0, y, x1, y + 4), 2, fill=LINE)
    if part:
        im = im.crop(part)
    im.save(os.path.join(out, name + ".webp"), quality=86, method=6)
