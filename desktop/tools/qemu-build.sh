#!/bin/sh
# Phai's build machine in QEMU (the owner, 2026-12-05: "ต่อไปเราไม่ใช้ vm แล้ว เราจะใข้ qemu"): a copy of
# Alpine-Phai's VirtualBox disk, run by QEMU on Windows' own hypervisor (WHPX) with no window.
# VirtualBox on this computer goes through the same hypervisor and was too slow (a Desktop CD's
# modloop at about 3 % a minute). Alpine-Phai's own disk is Phai Suite's too: it is copied, never
# moved or changed.
#
#   desktop/tools/qemu-build.sh make     the copy (once; 9.5 GB, heavy disk work: when nothing else runs)
#   desktop/tools/qemu-build.sh start    the machine, waited for on SSH (port 2227)
#   desktop/tools/qemu-build.sh stop     powered off (ssh poweroff, else QEMU's monitor quits it)
#   desktop/tools/qemu-build.sh status   running or not
#   PHAI_BUILD_OFFLINE=1 ... start       with its network closed (QEMU's restrict=on): only SSH from this
#                                        computer reaches it, nothing it asks for goes out (a build with no download)
#
# The disk: $PHAI_BUILD_DISK, default ~/qemu/phai-build.qcow2 (outside every repository).
# It is 20 GB since 2026-12-09: the Desktop's firmware (2042743) needed more than the 10 GB
# copied from the VDI had free ("No space left on device"). A new copy is 10 GB again: grow it as
# it was grown then - qemu-img resize DISK 20G; in the VM fdisk /dev/sda: d 3, n p 3 at the same
# start sector, to the end, w; power off and start (a reboot hangs under WHPX); resize2fs /dev/sda3.
# SSH: root@127.0.0.1 -p 2227 with ~/.ssh/alpine-phai_ed25519 (the copy keeps Alpine-Phai's key).
# QEMU's monitor: 127.0.0.1:4446.
set -eu
Q="${QEMU:-/c/Program Files/qemu}"
VDI="${ALPINE_PHAI_VDI:-$HOME/VirtualBox VMs/Alpine-Phai/Alpine-Phai.vdi}"
disk="${PHAI_BUILD_DISK:-$HOME/qemu/phai-build.qcow2}"
PORT=2227
MONITOR=4446
KEY="$HOME/.ssh/alpine-phai_ed25519"
SSH="ssh -i $KEY -p $PORT -o ConnectTimeout=5 -o BatchMode=yes -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR root@127.0.0.1"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
die() {
	echo "qemu-build: $*" >&2
	exit 1
}
up() { $SSH true 2> /dev/null; }
monitor() { printf '%s\n' "$1" | (exec 3<> /dev/tcp/127.0.0.1/$MONITOR && cat >&3 && sleep 1) 2> /dev/null || true; }

case "${1:-status}" in
	make)
		[ -f "$disk" ] && die "$disk is there already (remove it to make it again)"
		[ -f "$VDI" ] || die "no Alpine-Phai disk at $VDI"
		if "/c/Program Files/Oracle/VirtualBox/VBoxManage.exe" list runningvms 2> /dev/null | grep -q '"Alpine-Phai"'; then
			die "Alpine-Phai is running in VirtualBox: power it off first, so its disk is copied whole"
		fi
		mkdir -p "$(dirname "$disk")"
		t=$(date +%s)
		"$Q/qemu-img.exe" convert -p -O qcow2 "$(win "$VDI")" "$(win "$disk")"
		echo "qemu-build: $disk made in $(( $(date +%s) - t )) s ($(du -h "$disk" | cut -f1))"
		;;
	start)
		[ -f "$disk" ] || die "no build disk yet: qemu-build.sh make"
		if up; then
			echo "qemu-build: running already"
			exit 0
		fi
		# the disk on AHCI as VirtualBox had it (sda), e1000 as the network (eth0); 6 CPUs, 4 GB
		"$Q/qemu-system-x86_64.exe" -name "Phai build" -accel whpx,kernel-irqchip=off -accel tcg \
			-machine q35 -smp 6 -m 4096 -display none \
			-device ahci,id=ahci -drive "if=none,id=d0,format=qcow2,file=$(win "$disk")" -device ide-hd,drive=d0,bus=ahci.0 \
			-nic "user,model=e1000${PHAI_BUILD_OFFLINE:+,restrict=on},hostfwd=tcp:127.0.0.1:$PORT-:22" \
			-monitor "tcp:127.0.0.1:$MONITOR,server,nowait" > "$(dirname "$disk")/phai-build.log" 2>&1 &
		t=$(date +%s)
		until up; do
			[ $(( $(date +%s) - t )) -lt 300 ] || die "no SSH after 5 minutes (see $(dirname "$disk")/phai-build.log)"
			sleep 2
		done
		echo "qemu-build: up in $(( $(date +%s) - t )) s, ssh -p $PORT root@127.0.0.1"
		;;
	stop)
		if up; then
			$SSH poweroff || true
			t=$(date +%s)
			while up && [ $(( $(date +%s) - t )) -lt 60 ]; do sleep 2; done
		fi
		# QEMU itself ends when the machine powers off; if not, its monitor quits it
		sleep 3
		monitor quit
		echo "qemu-build: stopped"
		;;
	status)
		if up; then echo "qemu-build: running (ssh -p $PORT root@127.0.0.1)"; else echo "qemu-build: not running"; fi
		;;
	*) die "usage: qemu-build.sh make | start | stop | status" ;;
esac
