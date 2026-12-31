#!/bin/sh
# Phai Server with a screen (blueprint 7.1 decision 42): its CD installed by the graphical installer,
# as the Desktop's is (this is desktop/tools/install-test.sh for the Server), then the disk booted,
# logged in, and จัดการเซิร์ฟเวอร์ seen. Its own VM and disk: never Phai-OS-Server-Test or
# server/out/install-test.vdi, which the 7-day soak uses. Drives the
# installer window from the VM's keyboard (Space: agree to erase, Enter: next; the only disk is
# already picked; then the person: the name ไผ่ทดสอบ typed in Thai, the login name "tester" and
# the test password "phai-test", for this test VM only). Pictures of the screen go to
# desktop/out/shots/install-*.png. Windows, Git Bash.
#
#   server/tools/gui-test.sh server/out/phai-server-0.1.0-x86_64-test.iso [minutes to wait]
set -eu

desktop=$(cd "$(dirname "$0")/.." && pwd)  # the server folder
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-GUI
iso=${1:?usage: install-test.sh <iso> [minutes]}
wait_min=${2:-12}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
shots="$desktop/out/shots"
disk="$desktop/out/gui-test.vdi"
mkdir -p "$shots"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
shot() { "$VB" controlvm "$VM" screenshotpng "$(win "$shots/gui-$1.png")" && echo "picture: $shots/gui-$1.png"; }
key() { "$VB" controlvm "$VM" keyboardputscancode "$@"; sleep 1; }
at() { while [ $(( $(date +%s) - start )) -lt "$1" ]; do sleep 2; done; }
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
"$VB" modifyvm "$VM" --memory 2048 --firmware bios --boot1 dvd --boot2 disk

echo ">>> Booting the CD"
start=$(date +%s)
"$VB" startvm "$VM" --type "${VMTYPE:-headless}" > /dev/null
at 100
"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
sleep 3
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
for t in 40 80 120; do
	at $t
	"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
	shot "disk-${t}s"
done
echo ">>> Logging in as the person (the login page: the test password, Enter)"
# the curtain lifted first: a key (Shift) that is only that
key 2a aa
sleep 2
type "phai-test"
key 1c 9c
sleep 8
shot "disk-logged-in"
echo ">>> Done; power the VM off with: \"$VB\" controlvm $VM poweroff"
sleep 6
shot "server-manager"
