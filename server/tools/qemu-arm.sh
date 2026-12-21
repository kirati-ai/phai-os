#!/bin/sh
# Phai Server for ARM64 (milestone ก9) in QEMU on Windows (Git Bash), in a window: qemu-system-aarch64's
# `virt` machine with QEMU's own edk2 for aarch64 (UEFI only, as the ARM CD is), virtio-gpu for the
# screen, virtio keyboard and tablet, the disk on virtio-blk. Windows' hypervisor cannot run ARM, so
# it is QEMU's own CPU (TCG, emulated: minutes where x86_64 takes seconds). Its own disk and ports, so
# it runs beside phai-os's x86_64 Server VM (2231/8031/4451) and phai-phs's (2241/8041/4461):
# SSH 2261, the web 8061, the monitor 4491 ("screendump FILE.ppm", "sendkey ret"), QMP 4511.
#
#   server/tools/qemu-arm.sh install server/out/phai-server-1.0.0-preview-aarch64.iso   the CD, a new empty disk
#   server/tools/qemu-arm.sh live    server/out/phai-server-1.0.0-preview-aarch64.iso   the CD alone
#   server/tools/qemu-arm.sh                                                            the disk
#   QEMU_DISK=FILE QEMU_SSH=P QEMU_WEB=P QEMU_MONITOR=P ...   another disk and ports
#   QEMU_DISPLAY=none ...                                     no window
#   QEMU_SMP=N QEMU_MEM=MB ...                                CPUs (default 2) and memory (default 2048)
# The serial port (ttyAMA0) is written to <disk>-serial.log beside the disk.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
Q="${QEMU:-/c/Program Files/qemu}"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
disk=${QEMU_DISK:-$here/../out/qemu-arm-disk.qcow2}
vars=${disk%.qcow2}-uefi-vars.fd
serial=${disk%.qcow2}-serial.log
ssh=${QEMU_SSH:-2261}
web=${QEMU_WEB:-8061}
monitor=${QEMU_MONITOR:-4491}
qmp=${QEMU_QMP:-$((monitor + 20))}
mode=${1:-disk}
iso=${2:-}
case "$mode" in
	install)
		[ -f "$iso" ] || { echo "qemu-arm: no CD $iso" >&2; exit 1; }
		# a new disk is a new machine: the old disk's saved boot entries go with it
		rm -f "$disk" "$vars"
		"$Q/qemu-img.exe" create -f qcow2 "$(win "$disk")" 20G > /dev/null
		;;
	live) [ -f "$iso" ] || { echo "qemu-arm: no CD $iso" >&2; exit 1; } ;;
	disk) [ -f "$disk" ] || { echo "qemu-arm: no disk yet: qemu-arm.sh install CD.iso" >&2; exit 1; } ;;
	*) echo "usage: qemu-arm.sh [install CD.iso | live CD.iso]" >&2; exit 2 ;;
esac
# UEFI's variables: a copy beside the disk, kept between boots (the code read-only)
[ -f "$vars" ] || cp "$Q/share/edk2-arm-vars.fd" "$vars"
screen=${QEMU_SCREEN:-1280x800}
display=${QEMU_DISPLAY:-gtk,gl=off}
set -- -name "เซิร์ฟเวอร์ไผ่ ARM64 · Phai Server" -machine virt -accel tcg,thread=multi -cpu max \
	-smp "${QEMU_SMP:-2}" -m "${QEMU_MEM:-2048}" \
	-drive "if=pflash,format=raw,unit=0,readonly=on,file=$(win "$Q/share/edk2-aarch64-code.fd")" \
	-drive "if=pflash,format=raw,unit=1,file=$(win "$vars")" \
	-device "virtio-gpu-pci,xres=${screen%x*},yres=${screen#*x}" -display "$display" \
	-device qemu-xhci -device usb-kbd -device virtio-tablet-pci -device virtio-keyboard-pci \
	-nic "user,model=virtio-net-pci,hostfwd=tcp:127.0.0.1:$ssh-:22,hostfwd=tcp:127.0.0.1:$web-:80" \
	-serial "file:$(win "$serial")" \
	-monitor "tcp:127.0.0.1:$monitor,server,nowait" -qmp "tcp:127.0.0.1:$qmp,server,nowait"
# installing: the installer's เริ่มเครื่องใหม่ ends QEMU; the disk is started again with qemu-arm.sh
[ "$mode" = install ] && set -- "$@" -no-reboot
[ "$mode" != live ] && set -- "$@" -drive "if=none,id=d0,format=qcow2,file=$(win "$disk")" -device virtio-blk-pci,drive=d0,bootindex=1
[ "$mode" != disk ] && set -- "$@" -device virtio-scsi-pci -drive "if=none,id=cd,media=cdrom,readonly=on,file=$(win "$iso")" -device scsi-cd,drive=cd,bootindex=0
# one of Phai's pixels is one of the screen's (GTK on Windows would scale by Windows' own scaling)
export GDK_SCALE=1 GDK_DPI_SCALE=1
exec "$Q/qemu-system-aarch64.exe" "$@"
