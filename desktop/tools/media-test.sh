#!/bin/sh
# Tries, on the Desktop installed by install-test.sh, from the keyboard alone:
# - Wine's own menus in Thai (phai wine-prepare's font substitutes): the menu's แอป Windows opens
#   Wine's file manager; its menu bar should be Thai letters, not boxes;
# - YouTube in Firefox with sound: a video's address typed in, K starts it (a key press lets
#   Firefox play sound), and `wpctl status` in a terminal shows Firefox's stream.
# Pictures: desktop/out/shots/media-*.png. Windows, Git Bash. The VM needs its sound card
# (modifyvm --audio-enabled on --audio-driver null --audio-controller hda, set on 2026-12-03).
#
#   desktop/tools/media-test.sh
set -eu
set -f # '?' in an address is typed, not matched against files

desktop=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Desktop-Test
shots="$desktop/out/shots"
mkdir -p "$shots"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
shot() { "$VB" controlvm "$VM" screenshotpng "$(win "$shots/media-$1.png")" && echo "picture: $shots/media-$1.png"; }
key() { "$VB" controlvm "$VM" keyboardputscancode "$@"; sleep 1; }
# set 1 scan codes, pressed and let go: US keys; capitals and ? with Shift; _ types a space
code() {
	ch=$1
	shift=""
	case $ch in
	[A-Z]) shift=1; ch=$(echo "$ch" | tr 'A-Z' 'a-z') ;;
	'?') shift=1; ch=/ ;;
	esac
	case $ch in
	a) c=1e ;; b) c=30 ;; c) c=2e ;; d) c=20 ;; e) c=12 ;; f) c=21 ;; g) c=22 ;; h) c=23 ;; i) c=17 ;;
	j) c=24 ;; k) c=25 ;; l) c=26 ;; m) c=32 ;; n) c=31 ;; o) c=18 ;; p) c=19 ;; q) c=10 ;; r) c=13 ;;
	s) c=1f ;; t) c=14 ;; u) c=16 ;; v) c=2f ;; w) c=11 ;; x) c=2d ;; y) c=15 ;; z) c=2c ;;
	1) c=02 ;; 2) c=03 ;; 3) c=04 ;; 4) c=05 ;; 5) c=06 ;; 6) c=07 ;; 7) c=08 ;; 8) c=09 ;; 9) c=0a ;; 0) c=0b ;;
	-) c=0c ;; =) c=0d ;; ';') c=27 ;; ,) c=33 ;; .) c=34 ;; /) c=35 ;; _) c=39 ;; *) c="" ;;
	esac
	[ -n "$c" ] || return 0
	up=$(printf '%x' $((0x$c + 0x80)))
	if [ -n "$shift" ]; then echo "2a $c $up aa"; else echo "$c $up"; fi
}
type() { # all in one call: a call a letter is slow enough for the VM's key repeat (wpcttttttl)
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

if [ -z "${SKIP_WINE:-}" ]; then
	echo ">>> แอป Windows: Wine's file manager, its menus in Thai"
	open_program "wine"
	sleep 90 # the first time, Wine makes its prefix (23 s on Alpine-Phai, more than 46 s here)
	shot "1-wine-menus"
	close_window
fi

echo ">>> YouTube in Firefox"
open_program "fire"
sleep 15
key 01 81 # Escape: a popup Firefox may show
key 1d 26 a6 9d # Ctrl+L: the address bar
type "youtube.com/watch?v=jNQXAC9IVRw"
key 1c 9c
sleep 25
shot "2-youtube-loaded"
sleep 10 # the player ready
key 25 a5 # K: play (a key press: Firefox lets the page play sound); the video is 19 s
sleep 2
shot "3-youtube-playing"

echo ">>> wpctl status: the streams PipeWire has, while the video plays"
open_program "terminal"
type "wpctl_status"
key 1c 9c
sleep 4
shot "4-wpctl"
key 1d 2e ae 9d # Ctrl+C
echo ">>> Done; power the VM off with: \"$VB\" controlvm $VM poweroff"
