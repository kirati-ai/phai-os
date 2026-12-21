#!/bin/sh
# Phai Server's ARM64 CD (milestone ก9) tried in QEMU on Windows, in a window the owner can watch: the
# CD booted, root refused on the live CD, installed onto an empty disk, the disk booted to the Thai login
# page, /phai/ answering, nothing on port 22, and the machine's memory and boot time written down. The
# machine is server/tools/qemu-arm.sh (qemu-system-aarch64, `virt`, edk2 for aarch64, TCG: emulated,
# so minutes where x86_64 takes seconds), on its own disk and ports (SSH 2261, web 8061, monitor 4491),
# beside any other VM. The keys are desktop/tools/qemu-install-test.sh's, lifted (both installers take
# the same: Space agrees to erase, Enter, the person ไผ่ทดสอบ / tester / the test password phai-test, for
# this test disk only). Pictures in server/out/shots/arm/, the findings in server/out/shots/arm/result.txt.
#
#   server/tools/qemu-arm-test.sh server/out/phai-server-1.0.0-preview-aarch64.iso [at most minutes to install, 90]
#   QEMU_DISPLAY=none ...      no window
# QEMU is quit at the end (every VM off after a test); its window stays open while the test runs.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
iso=${1:?usage: qemu-arm-test.sh <aarch64 iso> [minutes to install]}
wait_min=${2:-90}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
[ -f "$iso" ] || { echo "qemu-arm-test: no CD $iso" >&2; exit 1; }
shots="$here/../out/shots/arm"
export QEMU_DISK="${QEMU_DISK:-$here/../out/qemu-arm-disk.qcow2}"
export QEMU_SSH=${QEMU_SSH:-2261} QEMU_WEB=${QEMU_WEB:-8061} QEMU_MONITOR=${QEMU_MONITOR:-4491}
MONITOR=$QEMU_MONITOR
vm="$here/qemu-arm.sh"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
result="$shots/result.txt"
say() { echo "$*" | tee -a "$result"; }
mon() { printf '%s\n' "$1" | (exec 3<> /dev/tcp/127.0.0.1/$MONITOR && cat >&3 && sleep 0.3) 2> /dev/null || true; }
shot() {
	mon "screendump $(win "$shots")\\$1.ppm"
	echo "picture: $shots/$1.ppm"
}
key() {
	for k in "$@"; do
		mon "sendkey $k"
		sleep 0.25
	done
	sleep 0.5
}
# a line typed on the US keys QEMU knows by name
type() {
	printf '%s' "$1" | sed 's/./&\n/g' | while IFS= read -r ch; do
		case $ch in
		'') ;;
		' ') key spc ;;
		-) key minus ;;
		/) key slash ;;
		.) key dot ;;
		'|') key shift-backslash ;;
		';') key semicolon ;;
		*) key "$ch" ;;
		esac
	done
}
up() { (exec 3<> /dev/tcp/127.0.0.1/$MONITOR) 2> /dev/null; }
wait_monitor() {
	t=0
	until up; do
		t=$((t + 1))
		[ $t -lt 100 ] || { echo "qemu-arm-test: QEMU's monitor never answered" >&2; exit 1; }
		sleep 0.2
	done
}
# waits (at most $1 seconds) until the screen is mostly Phai's green (desktop/tools/qemu-install-test.sh's)
wait_green() {
	limit=$1
	waited=0
	while [ "$waited" -lt "$limit" ]; do
		mon "screendump $(win "$shots")\\.probe.ppm"
		if python -c "
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert('RGB').resize((64, 40))
px = list(im.getdata())
green = sum(1 for r, g, b in px if g > 40 and g > r + 10)
sys.exit(0 if green > len(px) // 3 else 1)" "$(win "$shots/.probe.ppm")" 2> /dev/null; then
			rm -f "$shots/.probe.ppm"
			return 0
		fi
		sleep 5
		waited=$((waited + 5))
	done
	return 1
}
# port 22 from outside: QEMU's forward always takes the connection, so "open" means the VM's SSH greets
ssh_greets() {
	b=$(timeout 8 sh -c "exec 3<> /dev/tcp/127.0.0.1/$QEMU_SSH; head -c 4 <&3" 2> /dev/null || true)
	[ "$b" = "SSH-" ]
}
# a text console (Ctrl+Alt+F2), logged in as LOGIN with PASSWORD ('' for none), a command typed, its picture
console() { # NAME LOGIN PASSWORD COMMAND
	key ctrl-alt-f2
	sleep 3
	type "$2"
	key ret
	sleep 3
	[ -n "$3" ] && type "$3"
	key ret
	sleep 5
	[ -n "$4" ] && { type "$4"; key ret; sleep 8; }
	shot "$1"
}

rm -rf "$shots"
mkdir -p "$shots"
: > "$result"
say "Phai Server ARM64 in QEMU: $(basename "$iso") ($(date '+%Y-%m-%d %H:%M'))"

echo ">>> 1. The live CD"
t0=$(date +%s)
sh "$vm" install "$iso" > "$shots/qemu-install.log" 2>&1 &
wait_monitor
if wait_green 1200; then
	say "CD to the installer's screen: $(( $(date +%s) - t0 )) s"
else
	say "!!! the CD's screen did not turn green in 1200 s (see shots, and the serial log out/qemu-arm-disk-serial.log)"
fi
sleep 10
shot 1-cd
# root on the live CD with an empty password: refused (Preview, decision 2026-12-21: root locked)
console 2-cd-root root "" "id"
say "live CD, root with an empty password: see 2-cd-root.ppm (refused = Login incorrect, no # prompt)"
key ctrl-alt-f1
sleep 3
if ssh_greets; then say "!!! live CD: something answers SSH on 22"; else say "live CD: no SSH on 22"; fi

echo ">>> 2. Installing"
sleep 2
shot 3-opened
key spc
key ret
sleep 1
key ret
sleep 1
# ไผ่ทดสอบ on the Kedmanee keys (w z j m f l v [), the Grave key to switch to Thai and back
key grave_accent
type "wzjmflv"
key bracket_left
key grave_accent
key tab
type "tester"
key tab
type "phai-test"
key tab
type "phai-test"
shot 4-person
key ret
start=$(date +%s)
# a picture each minute, then Enter: while it installs Enter does nothing; on its last page เริ่มเครื่องใหม่
# ends QEMU (-no-reboot)
n=5
t=60
while [ $t -le $((wait_min * 60)) ] && up; do
	while [ $(( $(date +%s) - start )) -lt $t ] && up; do sleep 2; done
	up || break
	shot "$n-$((t / 60))min"
	key ret
	n=$((n + 1))
	t=$((t + 60))
done
if up; then
	say "!!! not installed in $wait_min minutes; the CD out, the disk booted"
	mon quit
	sleep 5
else
	say "installed in $(( $(date +%s) - start )) s"
fi

echo ">>> 3. The disk"
t0=$(date +%s)
sh "$vm" disk > "$shots/qemu-disk.log" 2>&1 &
wait_monitor
if wait_green 1200; then
	boot=$(( $(date +%s) - t0 ))
	say "disk to the login page (green): $boot s (QEMU started to the picture, TCG)"
else
	say "!!! the disk's screen did not turn green in 1200 s: the Thai login page not reached (see disk-*.ppm, serial log)"
fi
sleep 10
shot disk-curtain
key shift
sleep 3
shot disk-login
code=$(curl -s -o "$shots/phai.html" -w '%{http_code}' --max-time 30 "http://127.0.0.1:$QEMU_WEB/phai/" || echo none)
say "/phai/ from outside: HTTP $code ($(wc -c < "$shots/phai.html" 2> /dev/null || echo 0) bytes)"
if ssh_greets; then say "!!! the disk: something answers SSH on 22"; else say "the disk: no SSH on 22"; fi
# inside, as the person made at the install: the firewall's 22 and the memory when idle (2 min after the login page)
sleep 120
console disk-inside tester phai-test "phai-fw show | grep -n 22; free -m; cut -d. -f1 /proc/uptime"
say "inside (disk-inside.ppm): phai-fw's lines with 22 (none, or 'closed'), free -m when idle, uptime in s"
key ctrl-alt-f1
sleep 2
shot disk-end

echo ">>> Off"
mon quit
sleep 3
say "QEMU quit"
echo ">>> Done: $result"
cat "$result"
