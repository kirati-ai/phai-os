# The grove's frames (from grove_frames, raw B G R A, 1920x1080) to public/shots/grove-THEME.webp, its last second
# blended into its first so it loops, and grove-THEME-still.webp (its first frame).
# `grove-encode.py RAW THEME` reads a file; `grove-encode.py - THEME` reads standard output of grove_frames as it comes.
import sys, os
from PIL import Image
raw, name = sys.argv[1], sys.argv[2]
w, h = 1920, 1080
size = w * h * 4
L = 20  # the frames blended: one second at 20 fps
src = sys.stdin.buffer if raw == '-' else open(raw, 'rb')
frames = []
while True:
    b = src.read(size)
    if len(b) < size:
        break
    frames.append(Image.frombuffer('RGBA', (w, h), b, 'raw', 'BGRA', 0, 1).convert('RGB'))
n = len(frames)
if n <= 2 * L:
    sys.exit(f'grove-encode: {n} frames are too few for a loop (more than {2 * L})')
body = []
for i in range(n - L):
    im = frames[i]
    if i < L:
        im = Image.blend(frames[n - L + i], im, (i + 1) / (L + 1))
    body.append(im)
frames = None
body[0].save(f'public/shots/grove-{name}-still.webp', 'WEBP', quality=82)
body[0].save(f'public/shots/grove-{name}.webp', 'WEBP', save_all=True, append_images=body[1:], duration=50, loop=0, quality=55, method=4)
print(name, os.path.getsize(f'public/shots/grove-{name}.webp'), os.path.getsize(f'public/shots/grove-{name}-still.webp'))
