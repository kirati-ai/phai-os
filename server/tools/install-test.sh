#!/bin/sh
# Installs a Phai Server test CD onto a blank virtual disk and boots the disk (milestone ก3,
# docs/blueprint.md section 4). Windows, Git Bash, VirtualBox; VM Phai-OS-Server-Test.
#
#   server/tools/install-test.sh <test iso> bios          install, then boot the disk by BIOS
#   server/tools/install-test.sh <test iso> efi           the same by UEFI
#   server/tools/install-test.sh <test iso> bios cut      cut the power mid-install, then again
#   server/tools/install-test.sh <test iso> bios nonet    no network card at all: typed on the
#                                                         VM's keyboard, checked by pictures
#   server/tools/install-test.sh <test iso> bios web      installed from the admin page with the
#                                                         PIN, as a phone does (milestone ก5)
#
# The internet is never used: the CD's packages only; with SSH the default route is deleted
# before installing. Pictures go to server/out/shots/. VMTYPE=gui shows the VM in a window.
set -eu

server=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$server/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Phai-OS-Server-Test
PORT=2224
WEB=${WEB:-8082}
KEY="$HOME/.ssh/alpine-phai_ed25519"
O="-o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
SSH="ssh -i $KEY -p $PORT $O root@127.0.0.1"

iso=${1:?usage: install-test.sh <iso> <bios|efi> [cut|nonet]}
firmware=${2:-bios}
mode=${3:-plain}
case "$iso" in /*|?:*) ;; *) iso="$PWD/$iso" ;; esac
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
shots="$server/out/shots"
mkdir -p "$shots"
disk="$server/out/install-test.vdi"
fails=0
pass() { echo "PASS  $*"; }
fail() { echo "FAIL  $*"; fails=$((fails + 1)); }
off() { "$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true; sleep 2; }
shot() { "$VB" controlvm "$VM" screenshotpng "$(win "$shots/$1.png")" > /dev/null 2>&1 && echo "      picture: server/out/shots/$1.png"; }
wait_ssh() {
	t=0
	until $SSH true 2> /dev/null; do t=$((t + 1)); [ $t -lt 90 ] || return 1; done
}
# Typed on the VM's keyboard (keyboardputstring), for a VM with no network.
type_line() { "$VB" controlvm "$VM" keyboardputstring "$1"; "$VB" controlvm "$VM" keyboardputscancode 1c 9c; }

"$VB" showvminfo "$VM" > /dev/null 2>&1 || { echo "install-test: run iso-test.sh once first (it makes $VM)" >&2; exit 1; }
off
# A blank 8 GB disk each time
"$VB" storageattach "$VM" --storagectl SATA --port 1 --device 0 --medium none > /dev/null 2>&1 || true
"$VB" closemedium disk "$(win "$disk")" --delete > /dev/null 2>&1 || rm -f "$disk"
"$VB" createmedium disk --filename "$(win "$disk")" --size 8192 --format VDI > /dev/null
"$VB" storageattach "$VM" --storagectl SATA --port 1 --device 0 --type hdd --medium "$(win "$disk")"
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium "$(win "$iso")"
if [ "$mode" = nonet ]; then
	"$VB" modifyvm "$VM" --nic1 none
else
	"$VB" modifyvm "$VM" --nic1 nat --natpf1 delete ssh > /dev/null 2>&1 || true
	"$VB" modifyvm "$VM" --natpf1 "ssh,tcp,,$PORT,,22"
	"$VB" modifyvm "$VM" --natpf1 delete web > /dev/null 2>&1 || true
	"$VB" modifyvm "$VM" --natpf1 "web,tcp,,$WEB,,80"
fi
"$VB" modifyvm "$VM" --memory 2048 --firmware "$firmware" --boot1 dvd --boot2 disk

answers="disk = /dev/sda
erase = yes
hostname = phai-disk
ssh_key = $(cat "$KEY.pub")"

echo ">>> Booting the CD ($firmware, $mode)"
"$VB" startvm "$VM" --type "${VMTYPE:-headless}" > /dev/null
if [ "$mode" = nonet ]; then
	sleep 75
	type_line "root"
	sleep 3
	type_line "printf 'disk = /dev/sda\\nerase = yes\\nhostname = phai-nonet\\n' > /root/a; phai-install disk /root/a"
	sleep 150
	shot "install-nonet-$firmware"
	type_line "poweroff"
	sleep 10
else
	wait_ssh || { fail "the CD did not answer on SSH"; off; exit 1; }
	printf '%s\n' "$answers" | $SSH 'cat > /root/answers.txt; ip route del default 2> /dev/null; ip route | grep -c default' | grep -q '^0$' && pass "no default route: no internet while installing" || fail "a default route is still there"
	if [ "$mode" = cut ]; then
		$SSH 'phai-install disk /root/answers.txt > /root/install.log 2>&1 &' || true
		sleep 25
		echo "      cutting the power 25 s into the install"
		"$VB" controlvm "$VM" poweroff > /dev/null 2>&1 || true
		sleep 3
		"$VB" startvm "$VM" --type "${VMTYPE:-headless}" > /dev/null
		wait_ssh || { fail "the CD did not come back"; off; exit 1; }
		printf '%s\n' "$answers" | $SSH 'cat > /root/answers.txt; ip route del default 2> /dev/null; true'
	fi
	if [ -n "${PHAI_INSTALL:-}" ]; then
		# a newer phai-install than the CD's, tried before a CD is built with it
		scp -i "$KEY" -P $PORT $O "$PHAI_INSTALL" root@127.0.0.1:/usr/local/bin/phai-install && $SSH chmod +x /usr/local/bin/phai-install && echo "      phai-install from $PHAI_INSTALL"
	fi
	start=$(date +%s)
	if [ "$mode" = web ]; then
		# as a phone does: the PIN from the screen, the form, the progress page
		W="http://127.0.0.1:$WEB"
		pin=$($SSH 'phai pin')
		c=$(curl -s -D - -o /dev/null -d "pin=$pin" "$W/phai/login" | tr -d '\r' | sed -n 's/^Set-Cookie: phai_session=\([0-9a-f]*\);.*/\1/p')
		form=$(curl -s -b "phai_session=$c" "$W/phai/install")
		echo "$form" | grep -q 'value="/dev/sda"' && pass "the install page offers /dev/sda" || fail "the install page: $(echo "$form" | head -c 300)"
		curl -s -o /dev/null -b "phai_session=$c" -d "disk=%2Fdev%2Fsda&hostname=phai-web&erase=yes" "$W/phai/install"
		out=""
		while [ $(( $(date +%s) - start )) -le 600 ]; do
			out=$(curl -s -b "phai_session=$c" "$W/phai/install/progress")
			echo "$out" | grep -q -e 'ติดตั้งเสร็จแล้ว' -e 'ติดตั้งไม่สำเร็จ' && break
			sleep 3
		done
		took=$(( $(date +%s) - start ))
		echo "$out" | grep -o 'ใช้เวลา[^<]*' | sed 's/^/      /'
		echo "$out" | grep -q 'ติดตั้งเสร็จแล้ว' && pass "installed from the admin page in $took s (target 10 min)" || fail "the install from the page did not finish: $($SSH 'tail -n 3 /run/phai/install.log')"
	else
		out=$($SSH 'phai-install disk /root/answers.txt 2>&1 | grep -v "^\*"' || true)
		took=$(( $(date +%s) - start ))
		echo "$out" | sed 's/^/      /' | tail -n 6
		echo "$out" | grep -q "is on /dev/sda" && pass "installed in $took s (target 10 min)" || fail "the install did not finish"
	fi
	[ "$took" -le 600 ] || fail "took $took s, over 10 minutes"
	$SSH poweroff > /dev/null 2>&1 || true
	sleep 8
fi
off

echo ">>> The CD out, booting the disk ($firmware)"
"$VB" storageattach "$VM" --storagectl SATA --port 0 --device 0 --type dvddrive --medium emptydrive
"$VB" modifyvm "$VM" --boot1 disk --boot2 none
"$VB" startvm "$VM" --type "${VMTYPE:-headless}" > /dev/null
if [ "$mode" = nonet ]; then
	sleep 60
	type_line "root"
	sleep 3
	type_line "clear; phai status; cat /proc/cmdline"
	sleep 4
	shot "disk-nonet-$firmware"
	echo "      read the picture: 'Disk      installed on /dev/sda' and root=LABEL=phai-root"
else
	if wait_ssh; then
		# idle a minute after boot, as T10 measures
		until $SSH '[ $(cut -d. -f1 /proc/uptime) -ge 60 ]' 2> /dev/null; do sleep 3; done
		s=$($SSH 'phai status; [ -d /sys/firmware/efi ] && echo "firmware efi" || echo "firmware bios"; df / | tail -n 1; rc-status --crashed | wc -l' 2>&1)
		echo "$s" | sed 's/^/      /'
		echo "$s" | grep -q "^Disk      installed on /dev/sda" && pass "phai status: installed on /dev/sda" || fail "phai status does not say installed"
		echo "$s" | grep -q "firmware $firmware" && pass "booted from the disk by $firmware" || fail "not booted by $firmware"
		echo "$s" | grep -q "^/dev/sda2" && pass "the root is /dev/sda2" || fail "the root is not on the disk"
		echo "$s" | tail -n 1 | grep -q '^0$' && pass "no crashed service" || fail "a service crashed"
		if [ "$firmware" = efi ]; then
			# ร5: on UEFI the firmware starts the kernel itself; and the removable path holds the way for a
			# firmware that keeps no entries (2026-12-25)
			e=$($SSH '[ -e /boot/EFI/BOOT/BOOTX64.EFI ] && echo "grub there" || echo "no grub"; cat /proc/cmdline' 2>&1)
			echo "$e" | sed 's/^/      /'
			echo "$e" | grep -q "initrd=" && pass "booted with no boot loader (the kernel's EFI stub, ร5)" || echo "      (by the removable path)"
			echo "$e" | grep -q "^grub there" && pass "the removable path can start it too" || fail "nothing on EFI/BOOT: a firmware that loses its entries finds no system"
		fi
		m=$($SSH 'awk "/^MemTotal/ {t=\$2} /^MemFree/ {f=\$2} /^Buffers/ {b=\$2} /^Cached/ {c=\$2} /^SReclaimable/ {r=\$2} /^Shmem:/ {s=\$2} END {print int((t-f-b-c-r+s)/1024)}" /proc/meminfo' 2>&1)
		[ "$m" -le 120 ] 2> /dev/null && pass "$m MiB in use on the disk with the pages and mDNS (ก5: 120)" || fail "$m MiB in use on the disk (ก5: 120)"
		p=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$WEB/phai/")
		[ "$p" = 200 ] && pass "the disk answers its admin page" || fail "the disk's admin page: $p"
	else
		fail "the installed disk did not answer on SSH"
	fi
	shot "disk-$firmware-$mode"
fi
off
"$VB" modifyvm "$VM" --nic1 nat --boot1 dvd --boot2 none > /dev/null 2>&1 || true
"$VB" modifyvm "$VM" --natpf1 delete ssh > /dev/null 2>&1 || true
"$VB" modifyvm "$VM" --natpf1 "ssh,tcp,,$PORT,,22" > /dev/null 2>&1 || true
echo ">>> $fails failed"
[ $fails -eq 0 ]
