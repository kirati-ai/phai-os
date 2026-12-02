#!/bin/sh
# Opens each program of the Desktop from the menu with the VM's own keyboard (the Windows key, a
# word, Enter) and takes a picture of each after it had time to start. For a Desktop installed by
# install-test.sh (VM Phai-OS-Desktop-Test, running). Windows, Git Bash.
#
#   desktop/tools/try-programs.sh [seconds to wait for each]
set -u
desktop=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Desktop-Test
wait=${1:-40}
shots="$desktop/out/shots"
mkdir -p "$shots"

# set 1 scan codes of the letters a-z (press; release is +0x80)
code() {
	case $1 in
	a) echo 1e ;; b) echo 30 ;; c) echo 2e ;; d) echo 20 ;; e) echo 12 ;; f) echo 21 ;; g) echo 22 ;;
	h) echo 23 ;; i) echo 17 ;; j) echo 24 ;; k) echo 25 ;; l) echo 26 ;; m) echo 32 ;; n) echo 31 ;;
	o) echo 18 ;; p) echo 19 ;; q) echo 10 ;; r) echo 13 ;; s) echo 1f ;; t) echo 14 ;; u) echo 16 ;;
	v) echo 2f ;; w) echo 11 ;; x) echo 2d ;; y) echo 15 ;; z) echo 2c ;;
	esac
}

open() {
	word=$1
	"$VB" controlvm "$VM" keyboardputscancode e0 5b e0 db
	for ch in $(echo "$word" | sed 's/./& /g'); do
		c=$(code "$ch")
		r=$(printf '%x' $((0x$c + 0x80)))
		"$VB" controlvm "$VM" keyboardputscancode "$c" "$r"
	done
	"$VB" controlvm "$VM" keyboardputscancode 1c 9c
	t0=$(date +%s)
	until [ $(($(date +%s) - t0)) -ge "$wait" ]; do sleep 2; done
	"$VB" controlvm "$VM" screenshotpng "$(cygpath -w "$shots/try-$word.png")" && echo "picture: $shots/try-$word.png"
}

for w in ${PROGRAMS:-thunder files mpv image calc text term wine}; do
	open "$w"
done
