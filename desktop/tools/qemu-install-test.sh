#!/bin/sh
# Installs Phai Desktop from its CD in QEMU onto an empty disk, then boots the disk and logs in
# (the VirtualBox install-test.sh, moved to QEMU: the owner, 2026-12-05, "ต่อไปเราไม่ใช้ vm แล้ว เราจะใข้
# qemu"). Phai Server's the same way: server/tools/qemu-install-test.sh (QEMU_EDITION=server), as both
# installers take the same keys. The window is shown, so the owner can watch ("แสดงให้ฉันดุด้วย");
# QEMU_DISPLAY=none runs it with none. Keys go through QEMU's monitor (sendkey): Space agrees to erase,
# Enter goes on; the person: the name ไผ่ทดสอบ typed in Thai, the login name "tester" and the test
# password "phai-test", for this test disk only. Pictures (screendump) go to <edition>/out/shots/qinstall/.
# The disk and ports are the edition's (desktop/tools/qemu-edition.sh); QEMU_DISK, QEMU_MONITOR,
# QEMU_SSH... put the test on its own copy beside another VM.
#
#   desktop/tools/qemu-install-test.sh desktop/out/phai-desktop-0.1.0-x86_64.iso [at most minutes to install, 20]
set -eu
. "$(dirname "$0")/qemu-edition.sh"
iso=${1:?usage: qemu-install-test.sh <iso> [minutes]}
wait_min=${2:-$ed_install_min}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
shots=${QEMU_SHOTS:-$ed_out/shots/qinstall}
MONITOR=$monitor
vm="$(dirname "$0")/qemu-vm.sh"
export QEMU_EDITION="$edition" QEMU_DISK="$disk" QEMU_MONITOR="$monitor" QEMU_SSH="$ssh" QEMU_QMP="$qmp"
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
# a word typed on the US keys QEMU knows by name
type() {
	for ch in $(echo "$1" | sed 's/./& /g'); do
		case $ch in
		-) key minus ;;
		*) key "$ch" ;;
		esac
	done
}
up() { (exec 3<> /dev/tcp/127.0.0.1/$MONITOR) 2> /dev/null; }
wait_monitor() {
	t=0
	until up; do
		t=$((t + 1))
		[ $t -lt 100 ] || { echo "qemu-install-test: QEMU's monitor never answered" >&2; exit 1; }
		sleep 0.2
	done
}
# waits (at most $1 seconds) until the screen is mostly Phai's green: typing before it would go
# to a text console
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
		sleep 3
		waited=$((waited + 3))
	done
	echo "!!! the screen did not turn green in $limit s"
	return 1
}

rm -rf "$shots"
mkdir -p "$shots"
echo ">>> Booting the CD onto an empty disk"
sh "$vm" install "$iso" > "$shots/qemu-install.log" 2>&1 &
wait_monitor
booted=$(date +%s)
# the CD to its installer: the Server's 548 MB CD took 132 s to 4 1/2 minutes on a busy machine (2026-12-11)
wait_green 600
echo ">>> The installer's screen after $(( $(date +%s) - booted )) s"
# the installer's window opens a moment after the desktop
sleep 8
shot 1-opened
echo ">>> Agree (Space), next (Enter), the machine as it is (Enter), the person, install (Enter)"
key spc
shot 2-agreed
key ret
# เครื่องนี้ (the language, the machine's name, the time zone, the Thai keys): kept as they are
sleep 1
shot 2-machine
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
shot 3-person
key ret
# the minutes to install count from here
start=$(date +%s)
# a picture each minute, then Enter: while it installs Enter does nothing; on its last page
# (ติดตั้งเสร็จแล้ว) it is เริ่มเครื่องใหม่, which takes the CD out and restarts, and QEMU (-no-reboot)
# ends there, so the test goes on as soon as it is installed (on ติดตั้งไม่สำเร็จ, Enter tries again:
# that minute's picture shows it). At most wait_min minutes, then the CD is taken out by quitting.
n=4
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
	echo "!!! not installed in $wait_min minutes; the CD out, the disk booted"
	mon quit
else
	echo ">>> Installed and restarted after $(( $(date +%s) - start )) s; the disk booted"
fi
sleep 3
sh "$vm" disk > "$shots/qemu-disk.log" 2>&1 &
wait_monitor
# the boot, a picture every half second for 40 s
i=0
end=$(( $(date +%s) + 40 ))
while [ "$(date +%s)" -lt "$end" ]; do
	shot "boot-$(printf %03d $i)" > /dev/null
	i=$((i + 1))
	sleep 0.2
done
wait_green 120 || true
sleep 3
shot disk-curtain
# the login page opens with its curtain down (the time over the grove in the wind); a key lifts it
# and is only that, as Windows' lock screen
echo ">>> A key lifts the curtain"
key shift
sleep 2
shot disk-login
echo ">>> Logging in (the test password, Enter)"
type "phai-test"
key ret
sleep 8
shot disk-logged-in
echo ">>> Done. QEMU is left running for a look; close its window (or: monitor quit) when done."
