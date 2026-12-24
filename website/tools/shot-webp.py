# One screenshot to WebP for the site: `shot-webp.py IN.png OUT.webp [X Y W H]`, cut to that rectangle when given.
# Windows can hold a picture another program is reading for a moment, so it is written beside and put in its place, tried for half a minute.
import io, os, sys, time
from PIL import Image
im = Image.open(sys.argv[1]).convert('RGB')
if len(sys.argv) == 7:
    x, y, w, h = map(int, sys.argv[3:7])
    im = im.crop((x, y, x + w, y + h))
out = io.BytesIO()
im.save(out, 'WEBP', quality=80, method=6)
new = sys.argv[2] + '.new'
with open(new, 'wb') as f:
    f.write(out.getvalue())
for left in range(59, -1, -1):
    try:
        os.replace(new, sys.argv[2])
        break
    except OSError:
        if not left:
            os.remove(new)
            raise
        time.sleep(0.5)
