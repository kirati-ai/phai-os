#!/bin/sh
# Installs Phai Desktop from its CD onto an empty virtual disk and boots the disk (ด7), driving the
# installer window from the VM's keyboard (Space: agree to erase, Enter: install; the only disk
# is already picked). Pictures of the screen go to desktop/out/shots/install-*.png. Windows, Git Bash.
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
"$VB" startvm "$VM" --type headless > /dev/null
at 100
"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
sleep 3
shot 1-opened
echo ">>> Agree (Space), install (Enter)"
key 39 b9
shot 2-agreed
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
"$VB" startvm "$VM" --type headless > /dev/null
for t in 40 80 120; do
	at $t
	"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
	shot "disk-${t}s"
done
echo ">>> Done; power the VM off with: \"$VB\" controlvm $VM poweroff"
