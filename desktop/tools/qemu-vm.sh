#!/bin/sh
# Phai Desktop in QEMU on Windows (Git Bash): the screen through virtio-gpu, so the VM's screen is
# the window's size and Phai follows it when the window changes (phai-display listens for the
# kernel's hotplug), sharp at any size; QEMU on Windows' own hypervisor (WHPX), 4 CPUs, 4 GB.
# QEMU is free software (GPL), installed from qemu.weilnetz.de (the owner, 2026-12-05).
#
#   desktop/tools/qemu-vm.sh install desktop/out/phai-desktop-0.1.0-x86_64.iso   the CD, a new empty disk
#   desktop/tools/qemu-vm.sh                                                     the disk
#   desktop/tools/qemu-vm.sh live desktop/out/phai-desktop-0.1.0-x86_64.iso      the CD alone
#   desktop/tools/qemu-vm.sh usb desktop/out/phai-desktop-0.1.0-x86_64.iso       the ISO as a USB stick
#                                                     (as Rufus's DD mode writes it), with UEFI
#   desktop/tools/qemu-vm.sh usb-install desktop/out/phai-desktop-0.1.0-x86_64.iso
#                                                     the laptop's way: the stick and a new empty disk, UEFI
#   QEMU_UEFI=1 ...                                   UEFI (QEMU's edk2) in place of the BIOS
#
# The disk is desktop/out/qemu-disk.qcow2 (20 GB, grows as it fills). SSH to the VM: port 2226.
# QEMU's monitor on 127.0.0.1:4445 (a picture of the screen: "screendump FILE.ppm").
# QEMU_DISPLAY=none runs it with no window (desktop/tools/boot-shots.sh).
set -eu
desktop=$(cd "$(dirname "$0")/.." && pwd)
Q="${QEMU:-/c/Program Files/qemu}"
disk="$desktop/out/qemu-disk.qcow2"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
mode=${1:-disk}
iso=${2:-}
case "$mode" in
	install|usb-install)
		[ -f "$iso" ] || { echo "qemu-vm: no CD $iso" >&2; exit 1; }
		rm -f "$disk"
		# a new disk is a new machine: UEFI's saved boot entries were the old disk's, and with them
		# edk2 tried the old disk, then its shell, before the CD (2026-12-06)
		rm -f "$desktop/out/qemu-uefi-vars.fd"
		"$Q/qemu-img.exe" create -f qcow2 "$(win "$disk")" 20G > /dev/null
		[ "$mode" = usb-install ] && QEMU_UEFI=1
		;;
	live) [ -f "$iso" ] || { echo "qemu-vm: no CD $iso" >&2; exit 1; } ;;
	usb)
		[ -f "$iso" ] || { echo "qemu-vm: no ISO $iso" >&2; exit 1; }
		# a live stick needs no saved boot entries, and old ones hung edk2 on TianoCore's logo
		# twice (2026-12-06): fresh variables each time
		rm -f "$desktop/out/qemu-uefi-vars.fd"
		QEMU_UEFI=1
		;;
	disk) [ -f "$disk" ] || { echo "qemu-vm: no disk yet: qemu-vm.sh install CD.iso" >&2; exit 1; } ;;
	*) echo "usage: qemu-vm.sh [install CD.iso | live CD.iso | usb CD.iso | usb-install CD.iso]" >&2; exit 2 ;;
esac
# the VM's screen: 800 x 600 from the CD (the owner, 2026-12-05: "หน้าจอความกว้างน่าจะสัก 800 ก็พอตอน
# ติดตั้งนะ"; the installer's window is 560 x 360), 1280 x 800 from the disk; QEMU_SCREEN=WxH to choose;
# from the CD the VM's screen stays 800 x 600 whatever the window (no EDID, so the screen does
# not follow it) and QEMU zooms it to fill the window (the owner: "นี่ 800x600 รึ?", the window
# maximized had made it 2000 x 1120); from the disk it follows the window
case "$mode" in
	disk) screen=${QEMU_SCREEN:-1280x800}; edid=on; zoom=off ;;
	*) screen=${QEMU_SCREEN:-800x600}; edid=off; zoom=on ;;
esac
set -- -name "Phai Desktop" -accel whpx,kernel-irqchip=off -accel tcg -machine q35 -smp 4 -m 4096 \
	-device "virtio-vga,xres=${screen%x*},yres=${screen#*x},edid=$edid" -display "${QEMU_DISPLAY:-gtk,gl=off,zoom-to-fit=$zoom}" \
	-device virtio-tablet-pci -device virtio-keyboard-pci \
	-nic user,model=e1000,hostfwd=tcp:127.0.0.1:2226-:22 \
	-audiodev dsound,id=snd -device intel-hda -device hda-duplex,audiodev=snd \
	-device ahci,id=ahci \
	-monitor tcp:127.0.0.1:4445,server,nowait
# UEFI: QEMU's own edk2 (its code read-only; the variables a copy in out/, kept between boots)
if [ "${QEMU_UEFI:-}" = 1 ]; then
	vars="$desktop/out/qemu-uefi-vars.fd"
	[ -f "$vars" ] || cp "$Q/share/edk2-i386-vars.fd" "$vars"
	set -- "$@" -drive "if=pflash,format=raw,unit=0,readonly=on,file=$(win "$Q/share/edk2-x86_64-code.fd")" -drive "if=pflash,format=raw,unit=1,file=$(win "$vars")"
fi
# the ISO as a USB stick (read-only: QEMU does not write the ISO)
{ [ "$mode" = usb ] || [ "$mode" = usb-install ]; } && set -- "$@" -device qemu-xhci -drive "if=none,id=stick,format=raw,readonly=on,file=$(win "$iso")" -device usb-storage,drive=stick,bootindex=0
[ "$mode" != live ] && [ "$mode" != usb ] && set -- "$@" -drive "if=none,id=d0,format=qcow2,file=$(win "$disk")" -device ide-hd,drive=d0,bus=ahci.0
[ "$mode" = live ] || [ "$mode" = install ] && set -- "$@" -drive "if=none,id=cd,media=cdrom,readonly=on,file=$(win "$iso")" -device ide-cd,drive=cd,bus=ahci.1 -boot d
# GTK on Windows scales its window by Windows' own scaling (200 % on a 2880 x 1800 laptop), which
# would draw each of Phai's pixels as 2 x 2 and make everything twice as large (the owner: "ทำไม
# windows มันใหญ่เบ้อเร่อ"): one of Phai's pixels is one of the screen's
export GDK_SCALE=1 GDK_DPI_SCALE=1
exec "$Q/qemu-system-x86_64.exe" "$@"
