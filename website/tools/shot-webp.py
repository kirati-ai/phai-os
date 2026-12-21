# One screenshot to WebP for the site: `shot-webp.py IN.png OUT.webp [X Y W H]`, cut to that rectangle when given.
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert('RGB')
if len(sys.argv) == 7:
    x, y, w, h = map(int, sys.argv[3:7])
    im = im.crop((x, y, x + w, y + h))
im.save(sys.argv[2], 'WEBP', quality=80, method=6)
