#!/bin/sh
# Tries Phai's own programs (each a Phai Studio form, run by phai-app) on the Desktop installed by
# install-test.sh, from the keyboard alone: the Windows key opens the menu, a name is typed, Enter
# opens it. เครื่องคิดเลข works out 7 x 6; สมุดจด is typed in, in Thai (Kedmanee after ~);
# Print Screen takes the screen; ดูรูป opens รูปภาพ (where the screenshot went); คู่มือ and
# ศูนย์โปรแกรม open. Pictures of each step: desktop/out/shots/apps-*.png. Windows, Git Bash.
#
#   desktop/tools/apps-test.sh            (the VM's disk from install-test.sh; the test login)
set -eu

desktop=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Desktop-Test
shots="$desktop/out/shots"
mkdir -p "$shots"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
shot() { "$VB" controlvm "$VM" screenshotpng "$(win "$shots/apps-$1.png")" && echo "picture: $shots/apps-$1.png"; }
key() { "$VB" controlvm "$VM" keyboardputscancode "$@"; sleep 1; }
# set 1 scan codes, pressed and let go, for US keys (a-z, 0-9, space, -, =, ;, ,, .)
code() {
	case $1 in
	a) c=1e ;; b) c=30 ;; c) c=2e ;; d) c=20 ;; e) c=12 ;; f) c=21 ;; g) c=22 ;; h) c=23 ;; i) c=17 ;;
	j) c=24 ;; k) c=25 ;; l) c=26 ;; m) c=32 ;; n) c=31 ;; o) c=18 ;; p) c=19 ;; q) c=10 ;; r) c=13 ;;
	s) c=1f ;; t) c=14 ;; u) c=16 ;; v) c=2f ;; w) c=11 ;; x) c=2d ;; y) c=15 ;; z) c=2c ;;
	1) c=02 ;; 2) c=03 ;; 3) c=04 ;; 4) c=05 ;; 5) c=06 ;; 6) c=07 ;; 7) c=08 ;; 8) c=09 ;; 9) c=0a ;; 0) c=0b ;;
	-) c=0c ;; =) c=0d ;; ';') c=27 ;; ,) c=33 ;; .) c=34 ;; _) c=39 ;; *) c="" ;;
	esac
	[ -n "$c" ] && echo "$c $(printf '%x' $((0x$c + 0x80)))"
}
type() {
	codes=""
	for ch in $(echo "$1" | sed 's/./& /g'); do codes="$codes $(code "$ch")"; done
	key $codes
}
open_program() { # NAME as the menu knows it in English
	key e0 5b e0 db # the Windows key
	sleep 1
	type "$1"
	key 1c 9c
	sleep 6
}
close_window() { key 38 3e be b8; sleep 2; } # Alt+F4
# waits (at most $1 seconds) until the VM's screen is Phai's green desktop, not a text console:
# typing before it is there sends the keys to the console (seen 2026-12-04 with a slower CD)
wait_green() {
	limit=$1
	waited=0
	while [ "$waited" -lt "$limit" ]; do
		"$VB" controlvm "$VM" screenshotpng "$(win "$shots/.probe.png")" > /dev/null 2>&1 || true
		if python -c "
import sys
from PIL import Image
im = Image.open(sys.argv[1]).convert('RGB').resize((64, 40))
px = list(im.getdata())
green = sum(1 for r, g, b in px if g > 40 and g > r + 10)
sys.exit(0 if green > len(px) // 3 else 1)" "$(win "$shots/.probe.png")" 2> /dev/null; then
			rm -f "$shots/.probe.png"
			return 0
		fi
		sleep 5
		waited=$((waited + 5))
	done
	echo "!!! the screen did not turn green in $limit s"
	return 1
}

if ! "$VB" list runningvms | grep -q "\"$VM\""; then
	"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium emptydrive > /dev/null 2>&1 || true
	"$VB" modifyvm "$VM" --boot1 disk --boot2 none
	"$VB" startvm "$VM" --type "${VMTYPE:-headless}" > /dev/null
	sleep 40
	"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
	wait_green 300
	sleep 5
	echo ">>> Logging in (the test password of install-test.sh)"
	# the curtain lifted first: a key (Shift) that is only that
	key 2a aa
	sleep 2
	type "phai-test"
	key 1c 9c
	sleep 10
fi
shot "0-desktop"

echo ">>> เครื่องคิดเลข: 7 x 6 ="
open_program "calculator"
shot "1-calc"
key 08 88          # 7
key 2a 09 89 aa    # Shift+8: *
key 07 87          # 6
key 1c 9c          # Enter: =
sleep 1
shot "2-calc-42"
close_window

echo ">>> สมุดจด: typed in, English then Thai"
open_program "notes"
type "phai_notes_"
key 29 a9          # ~: Thai (Kedmanee)
sleep 1
type "wzj"         # ไ ผ ่ = ไผ่
key 29 a9          # back to English
sleep 2
shot "3-notes"
close_window

echo ">>> Print Screen"
key e0 2a e0 37 e0 b7 e0 aa
sleep 3
shot "4-printscreen-toast"

echo ">>> ดูรูป: the pictures folder"
open_program "pictures"
shot "5-view"
close_window

echo ">>> คู่มือ"
open_program "guide"
shot "6-help"
close_window

echo ">>> ศูนย์โปรแกรม"
open_program "programs"
shot "7-center"
close_window
shot "8-after"
echo ">>> Done; power the VM off with: \"$VB\" controlvm $VM poweroff"
