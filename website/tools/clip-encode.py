# Frames of a real Phai Desktop in QEMU (QMP screendump, PNG, in one folder, f00000.png...) to a moving clip
# public/clips/NAME.webp and its still public/clips/NAME-still.webp (the frame shown with
# prefers-reduced-motion and before the clip comes).
#
#   python tools/clip-encode.py DIR NAME [--from A] [--to B] [--step S] [--fps F] [--width W] [--still I] [--hold H]
#
# --from/--to: the frames used (by index, --to not included); --step: every S-th frame (an install sped up);
# --fps: the clip's speed; --width: the clip's width (height kept in proportion); --still: which frame of the
# clip is the still (default the last); --hold: the last frame held H seconds before the loop starts again.
# Frames whose size differs from the first (the VM's screen changing size) are fitted to the first's.
import argparse, os, sys
from PIL import Image

a = argparse.ArgumentParser()
a.add_argument('dir'); a.add_argument('name')
a.add_argument('--from', dest='a', type=int, default=0); a.add_argument('--to', dest='b', type=int, default=None)
a.add_argument('--step', type=int, default=1); a.add_argument('--fps', type=float, default=10)
a.add_argument('--width', type=int, default=960); a.add_argument('--still', type=int, default=-1)
a.add_argument('--hold', type=float, default=1.0); a.add_argument('--quality', type=int, default=60)
o = a.parse_args()
names = sorted(n for n in os.listdir(o.dir) if n.endswith(('.png', '.ppm')))[o.a:o.b:o.step]
if len(names) < 2:
    sys.exit(f'clip-encode: {len(names)} frames are too few')
first = Image.open(os.path.join(o.dir, names[0]))
w = o.width
h = round(first.height * w / first.width)
frames = []
for n in names:
    im = Image.open(os.path.join(o.dir, n)).convert('RGB')
    frames.append(im.resize((w, h), Image.LANCZOS))
ms = round(1000 / o.fps)
durations = [ms] * len(frames)
durations[-1] = max(ms, round(o.hold * 1000))
os.makedirs('public/clips', exist_ok=True)
out = f'public/clips/{o.name}.webp'
frames[0].save(out, 'WEBP', save_all=True, append_images=frames[1:], duration=durations, loop=0, quality=o.quality, method=6)
frames[o.still].save(f'public/clips/{o.name}-still.webp', 'WEBP', quality=80, method=6)
print(o.name, len(frames), 'frames', f'{w}x{h}', os.path.getsize(out), 'bytes,', round(sum(durations) / 1000, 1), 's')
