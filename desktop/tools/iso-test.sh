#!/bin/sh
# Boots a Phai Desktop CD in a VirtualBox VM of its own (Phai-OS-Desktop-Test, VMSVGA screen) and
# takes pictures of its screen as it comes up (ด7). Windows, Git Bash.
#
#   desktop/tools/iso-test.sh desktop/out/phai-desktop-0.1.0-x86_64.iso [memory MB] [bios|efi]
set -eu

desktop=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Desktop-Test
iso=${1:?usage: iso-test.sh <iso> [memory MB] [bios|efi]}
memory=${2:-1024}
firmware=${3:-bios}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
[ -f "$iso" ] || { echo "iso-test: no file $iso" >&2; exit 1; }
shots="$desktop/out/shots"
mkdir -p "$shots"

if ! "$VB" showvminfo "$VM" > /dev/null 2>&1; then
	echo ">>> Making VM $VM"
	"$VB" createvm --name "$VM" --ostype Linux_64 --register > /dev/null
	"$VB" storagectl "$VM" --name SATA --add sata --portcount 2
	"$VB" modifyvm "$VM" --cpus 2 --nic1 nat --graphicscontroller vmsvga --vram 32 --audio-enabled off --mouse usbtablet --usb on
fi
"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
sleep 2
"$VB" modifyvm "$VM" --memory "$memory" --firmware "$firmware" --boot1 dvd --boot2 none
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium "$(cygpath -w "$iso" 2> /dev/null || echo "$iso")"
echo ">>> Booting $(basename "$iso") ($firmware, $memory MB)"
start=$(date +%s)
"$VB" startvm "$VM" --type headless > /dev/null
for t in 30 60 90 120 180; do
	while [ $(( $(date +%s) - start )) -lt $t ]; do sleep 2; done
	"$VB" controlvm "$VM" setvideomodehint 1280 800 32 > /dev/null 2>&1 || true
	"$VB" controlvm "$VM" screenshotpng "$(cygpath -w "$shots/boot-${t}s.png")" && echo "picture at ${t} s: $shots/boot-${t}s.png"
done
echo ">>> Leaving $VM running for a look; power it off with:"
echo "    \"$VB\" controlvm $VM poweroff"
