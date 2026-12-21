#!/bin/sh
# The grove behind the welcome, one clip per Phai OS theme (the twelve of look::PRESETS), drawn by phai-display's
# own code: 200 frames of 1920x1080 at 20 fps piped straight into the encoder (nothing written but the pictures),
# the last second blended into the first so it loops, to public/shots/grove-THEME.webp (about 4 MB) and
# grove-THEME-still.webp (about 55 KB). `sh tools/grove-themes.sh [THEME...]`, all twelve when none is named.
# Needs: cargo build --offline --release -p phai-display --example grove_frames (in phai-os), Python with Pillow.
set -e
cd "$(dirname "$0")/.."
frames=../target/release/examples/grove_frames.exe
[ -x "$frames" ] || frames=../target/release/examples/grove_frames
for t in ${*:-grove morning ocean sky sunset dawn royal queen graphite mist lotus bloom}; do
    "$frames" 1920 1080 20 10 - "$t" | python -I tools/grove-encode.py - "$t"
done
