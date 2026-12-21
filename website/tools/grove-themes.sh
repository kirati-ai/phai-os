#!/bin/sh
# The grove behind the welcome, one clip per Phai OS theme (look::PRESETS), drawn by phai-display's own code:
# 200 raw frames of 1920x1080 at 20 fps (1.6 GB each, deleted once encoded), the last second blended into the
# first so it loops, to public/shots/grove-THEME.webp (about 4 MB) and grove-THEME-still.webp (about 55 KB).
# Needs: cargo build --release -p phai-display --example grove_frames (in phai-os), Python with Pillow.
set -e
cd "$(dirname "$0")/.."
mkdir -p .render
for t in ${*:-grove morning ocean sunset royal graphite}; do
    /d/Project.Rust/phai-os/target/release/examples/grove_frames.exe 1920 1080 20 10 .render/$t.raw $t
    python -I tools/grove-encode.py .render/$t.raw $t
    rm .render/$t.raw
done
