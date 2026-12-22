# The countdown's moving grove, 1280x720, from the site's own clip (tools/grove-themes.sh grove):
# `python tools/countdown-clip.py public/shots/grove-grove.webp countdown/public/grove.webp`
import sys
from PIL import Image, ImageSequence
im=Image.open(sys.argv[1]); fr=[]
for f in ImageSequence.Iterator(im): fr.append(f.convert('RGB').resize((1280,720),Image.LANCZOS))
fr[0].save(sys.argv[2],save_all=True,append_images=fr[1:],duration=50,loop=0,quality=52,method=3)
print(len(fr))
