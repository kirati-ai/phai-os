#!/bin/sh
# What the screen shows while Phai Desktop boots: QEMU with no window (qemu-vm.sh), a picture of
# the screen every half second through QEMU's monitor, for SECONDS seconds, then QEMU quit. The
# test of the boot screen and the quiet boot (desktop/HANDOFF.md: no text from power on to the
# login page, the bar never going back).
#
#   desktop/tools/boot-shots.sh live CD.iso [SECONDS] [OUT_DIR]    the CD
#   desktop/tools/boot-shots.sh disk "" [SECONDS] [OUT_DIR]        the installed disk
#
# Pictures: OUT_DIR/shot-NNN.ppm (default desktop/out/shots/boot), NNN in half seconds.
set -eu
desktop=$(cd "$(dirname "$0")/.." && pwd)
mode=${1:-live}
iso=${2:-}
secs=${3:-90}
out=${4:-$desktop/out/shots/boot}
MONITOR=4445
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
mon() { printf '%s\n' "$1" | (exec 3<> /dev/tcp/127.0.0.1/$MONITOR && cat >&3 && sleep 0.2) 2> /dev/null || true; }
rm -rf "$out"
mkdir -p "$out"
QEMU_DISPLAY=none sh "$desktop/tools/qemu-vm.sh" "$mode" $iso > "$out/qemu.log" 2>&1 &
# the monitor answers once QEMU has started
t=0
until (exec 3<> /dev/tcp/127.0.0.1/$MONITOR) 2> /dev/null; do
	t=$((t + 1))
	[ $t -lt 100 ] || { echo "boot-shots: QEMU's monitor never answered (see $out/qemu.log)" >&2; exit 1; }
	sleep 0.1
done
n=0
end=$(( $(date +%s) + secs ))
while [ "$(date +%s)" -lt "$end" ]; do
	mon "screendump $(win "$out")\\shot-$(printf %03d $n).ppm"
	n=$((n + 1))
	sleep 0.3
done
mon quit
echo "boot-shots: $n pictures in $out"
