#!/bin/sh
# The site's screenshots, one for each of Phai OS's twelve looks, drawn by Phai OS's own code wearing that look (the
# real theme packs, not a filter on a green picture): public/shots/SHOT-LOOK.webp at the size the pages show.
# The desktop's screens by phai-display's preview (theme=LOOK and its lightness), a program's window by the program's
# own `--picture` with PHAI_LOOK, put on the desktop by the preview (program=). Run again after a theme or a screen
# changes: `sh tools/shots.sh [LOOK...]`, all twelve when none is named. The grove's clips: tools/grove-themes.sh.
# Needs (in phai-os): cargo build --offline -p phai-display --example preview -p phai-center -p phai-help -p phai-calc,
# and Python with Pillow. console-qr stays one picture: the text console is the same in every look.
set -eu
cd "$(dirname "$0")/.."
bin=../target/debug
ext=; [ -x "$bin/examples/preview.exe" ] && ext=.exe
preview="$bin/examples/preview$ext"
for p in "$preview" "$bin/phai-center$ext" "$bin/phai-help$ext" "$bin/phai-calc$ext"; do
    [ -x "$p" ] || { echo "shots.sh: $p is missing (cargo build --offline -p phai-display --example preview -p phai-center -p phai-help -p phai-calc)" >&2; exit 1; }
done
# a folder of its own, so several can run at once, each with other looks
w=.render/shots-$$
mkdir -p "$w"
command -v cygpath >/dev/null && wn=$(cygpath -m "$(pwd)/$w") || wn=$(pwd)/$w
# the look's family (its file's `theme`) and whether it is the light one, as themes.js lists them
family() { case $1 in grove|morning) echo grove;; ocean|sky) echo ocean;; sunset|dawn) echo sunset;; royal|queen) echo royal;; graphite|mist) echo graphite;; lotus|bloom) echo lotus;; *) return 1;; esac; }
mode() { case $1 in morning|sky|dawn|queen|mist|bloom) echo light;; *) echo dark;; esac; }
webp() { python -I tools/shot-webp.py "$@"; }
for t in ${*:-grove morning ocean sky sunset dawn royal queen graphite mist lotus bloom}; do
    f=$(family "$t") || { echo "shots.sh: no look $t" >&2; exit 1; }
    m=$(mode "$t")
    printf 'theme = %s\nmode = %s\n' "$f" "$m" > "$w/look"
    look="theme=$t $m"
    # the Server: จัดการเซิร์ฟเวอร์'s overview, performance and เพิ่มบริการ
    "$preview" "$wn/server0.png" 1280 800 server0 $look 2>/dev/null
    "$preview" "$wn/server1.png" 1280 800 server1 $look 2>/dev/null
    "$preview" "$wn/server2.png" 1280 800 server2 $look 2>/dev/null
    # the Desktop: switching windows, the program panel, the installer (and its progress, the window alone)
    "$preview" "$wn/alttab.png" 1280 800 alttab hover $look 2>/dev/null
    "$preview" "$wn/programs.png" 1280 800 menu $look 2>/dev/null
    "$preview" "$wn/setup.png" 800 600 setup0 $look 2>/dev/null
    "$preview" "$wn/progress.png" 1280 800 setup1 $look 2>/dev/null
    # programs in their own windows, wearing the look as they do on the machine
    PHAI_LOOK="$wn/look" "$bin/phai-center$ext" --picture "$wn/center-win.png" --edition desktop
    PHAI_LOOK="$wn/look" "$bin/phai-help$ext" --picture "$wn/help-win.png"
    PHAI_LOOK="$wn/look" "$bin/phai-calc$ext" --picture "$wn/calc.png"
    "$preview" "$wn/center.png" 1280 800 $look "program=$wn/center-win.png,phai-center,ศูนย์โปรแกรมไผ่ · Phai Software" 2>/dev/null
    "$preview" "$wn/help.png" 1280 800 $look "program=$wn/help-win.png,phai-help,คู่มือไผ่ · Phai Help" 2>/dev/null
    webp "$w/server0.png" "public/shots/server-overview-$t.webp"
    webp "$w/server1.png" "public/shots/server-performance-$t.webp"
    webp "$w/server2.png" "public/shots/server-roles-$t.webp"
    webp "$w/alttab.png" "public/shots/desktop-alttab-$t.webp"
    webp "$w/programs.png" "public/shots/desktop-programs-$t.webp"
    webp "$w/setup.png" "public/shots/desktop-setup-$t.webp"
    # the installer's window at 1280 x 800: shell::SETUP_W x SETUP_H (560 x 360) and its title bar (28), in the middle
    webp "$w/progress.png" "public/shots/install-progress-$t.webp" 360 206 560 388
    webp "$w/center.png" "public/shots/desktop-center-$t.webp"
    webp "$w/help.png" "public/shots/desktop-help-$t.webp"
    webp "$w/calc.png" "public/shots/calc-$t.webp"
    echo "$t"
done
rm -rf "$w"
# what the screenshots weigh together (the grove's clips are counted by grove-themes.sh)
python -I -c "import glob,os,re;f=[p for p in glob.glob('public/shots/*.webp') if re.search(r'-(grove|morning|ocean|sky|sunset|dawn|royal|queen|graphite|mist|lotus|bloom)\.webp$',p) and not os.path.basename(p).startswith('grove-')];print(len(f),'pictures,',round(sum(map(os.path.getsize,f))/1e6,1),'MB')"
