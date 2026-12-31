#!/bin/sh
# Installs Phai Desktop from its CD onto an empty virtual disk and boots the disk (ด7), driving the
# installer window from the VM's keyboard (Space: agree to erase, Enter: next; the only disk is
# already picked; then the person: the name ไผ่ทดสอบ typed in Thai, the login name "tester" and
# the test password "phai-test", for this test VM only). Pictures of the screen go to
# desktop/out/shots/install-*.png. Windows, Git Bash.
#
#   desktop/tools/install-test.sh desktop/out/phai-desktop-0.1.0-x86_64.iso [minutes to wait]
set -eu

desktop=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Desktop-Test
iso=${1:?usage: install-test.sh <iso> [minutes]}
wait_min=${2:-12}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
shots="$desktop/out/shots"
disk="$desktop/out/install-test.vdi"
mkdir -p "$shots"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
shot() { "$VB" controlvm "$VM" screenshotpng "$(win "$shots/install-$1.png")" && echo "picture: $shots/install-$1.png"; }
key() { "$VB" controlvm "$VM" keyboardputscancode "$@"; sleep 1; }
at() { while [ $(( $(date +%s) - start )) -lt "$1" ]; do sleep 2; done; }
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
# types US keys (a-z, 0-9, -, ;) with set 1 scan codes
type() {
	codes=""
	for ch in $(echo "$1" | sed 's/./& /g'); do
		case $ch in
		a) c=1e ;; b) c=30 ;; c) c=2e ;; d) c=20 ;; e) c=12 ;; f) c=21 ;; g) c=22 ;; h) c=23 ;; i) c=17 ;;
		j) c=24 ;; k) c=25 ;; l) c=26 ;; m) c=32 ;; n) c=31 ;; o) c=18 ;; p) c=19 ;; q) c=10 ;; r) c=13 ;;
		s) c=1f ;; t) c=14 ;; u) c=16 ;; v) c=2f ;; w) c=11 ;; x) c=2d ;; y) c=15 ;; z) c=2c ;;
		-) c=0c ;; ';') c=27 ;; *) continue ;;
		esac
		codes="$codes $c $(printf '%x' $((0x$c + 0x80)))"
	done
	key $codes
}

if ! "$VB" showvminfo "$VM" > /dev/null 2>&1; then
	"$VB" createvm --name "$VM" --ostype Linux_64 --register > /dev/null
	"$VB" storagectl "$VM" --name SATA --add sata --portcount 2
	"$VB" modifyvm "$VM" --cpus 2 --nic1 nat --graphicscontroller vmsvga --vram 32 --audio-enabled off --mouse usbtablet --usb on
fi
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
sleep 3
# an empty disk every time: the install starts from nothing
"$VB" storageattach "$VM" --storagectl SATA --port 1 --device 0 --medium none > /dev/null 2>&1 || true
"$VB" closemedium disk "$(win "$disk")" --delete > /dev/null 2>&1 || rm -f "$disk"
"$VB" createmedium disk --filename "$(win "$disk")" --size 8192 --format VDI > /dev/null
"$VB" storageattach "$VM" --storagectl SATA --port 1 --device 0 --type hdd --medium "$(win "$disk")"
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium "$(win "$iso")"
"$VB" modifyvm "$VM" --memory 1536 --firmware bios --boot1 dvd --boot2 disk

echo ">>> Booting the CD"
start=$(date +%s)
"$VB" startvm "$VM" --type "${VMTYPE:-headless}" > /dev/null
at 60
"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
wait_green 300
# the installer's window opens a moment after the desktop
sleep 12
shot 1-opened
echo ">>> The language, the network (its cable is in), the person, the disk, install: Enter each time"
key 1c 9c
sleep 2
shot 2-network
key 1c 9c
sleep 1
# ไผ่ทดสอบ on the Kedmanee keys (w z j m f l v [), Grave to switch to Thai and back
key 29 a9
type "wzjmflv"
key 1a 9a
key 29 a9
key 0f 8f
type "tester"
key 0f 8f
type "phai-test"
key 0f 8f
type "phai-test"
shot 2-person
# the machine's name is filled in; then the disk's page, its button, install
key 1c 9c
key 1c 9c
sleep 1
key 1c 9c
shot 3-disk
key 1c 9c
at 130
shot 3-installing
end=$((wait_min * 60))
n=4
t=190
while [ $t -le $end ]; do
	at $t
	shot "$n-$((t / 60))min"
	n=$((n + 1))
	t=$((t + 60))
done
echo ">>> Taking the CD out and booting the disk"
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
sleep 4
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium emptydrive
"$VB" modifyvm "$VM" --boot1 disk --boot2 none
start=$(date +%s)
"$VB" startvm "$VM" --type "${VMTYPE:-headless}" > /dev/null
for t in 40 80; do
	at $t
	"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
	shot "disk-${t}s"
done
wait_green 300
sleep 5
shot "disk-login"
echo ">>> Logging in as the person (the login page: the test password, Enter)"
# the curtain lifted first: a key (Shift) that is only that
key 2a aa
sleep 2
type "phai-test"
key 1c 9c
sleep 8
shot "disk-logged-in"
echo ">>> Done; power the VM off with: \"$VB\" controlvm $VM poweroff"
