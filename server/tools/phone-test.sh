#!/bin/sh
# The last check of milestone ก5 (docs/blueprint.md section 4), done by a person with a real phone:
# the VM joins this computer's own network (VirtualBox "bridged" over its network card), so a phone
# on the same Wi-Fi reaches it as a machine of the office would be reached. Windows, Git Bash.
#
#   server/tools/phone-test.sh server/out/phai-server-0.1.0-x86_64-test.iso
#   server/tools/phone-test.sh <iso> "Name of the network card"     (from: VBoxManage list bridgedifs)
#
# The VM's window opens. On the phone:
#   1. open http://phai.local/phai/            the status page, found by name (mDNS)
#   2. scan the QR code on the VM's screen     the installer page; type the PIN shown beside it
# A blank 8 GB disk is attached, so the install can be run to the end from the phone.
# Afterwards: VBoxManage controlvm Phai-OS-Server-Test poweroff, then run iso-test.sh once to put
# the VM back on NAT.
set -eu

server=$(cd "$(dirname "$0")/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
iso=${1:?usage: phone-test.sh <iso> [network card]}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
# The first card that is up and has an address, unless one is named
card=${2:-$("$VB" list bridgedifs | awk '/^Name:/ { sub(/^Name: +/, ""); n = $0 } /^IPAddress:/ && $2 != "0.0.0.0" { print n; exit }')}
[ -n "$card" ] || { echo "phone-test: no network card to bridge; name one (VBoxManage list bridgedifs)" >&2; exit 1; }
"$VB" showvminfo "$VM" > /dev/null 2>&1 || { echo "phone-test: run iso-test.sh once first (it makes $VM)" >&2; exit 1; }

"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
sleep 2
disk="$server/out/phone-test.vdi"
"$VB" storageattach "$VM" --storagectl SATA --port 1 --device 0 --medium none > /dev/null 2>&1 || true
"$VB" closemedium disk "$(win "$disk")" --delete > /dev/null 2>&1 || rm -f "$disk"
"$VB" createmedium disk --filename "$(win "$disk")" --size 8192 --format VDI > /dev/null
"$VB" storageattach "$VM" --storagectl SATA --port 1 --device 0 --type hdd --medium "$(win "$disk")"
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium "$(win "$iso")"
"$VB" modifyvm "$VM" --memory 2048 --firmware bios --boot1 dvd --boot2 disk --nic1 bridged --bridgeadapter1 "$card" --nic2 none
"$VB" startvm "$VM" --type gui > /dev/null
echo "The VM is on \"$card\". When its screen shows the QR code:"
echo "  on the phone, open http://phai.local/phai/ and scan the code on the screen."
