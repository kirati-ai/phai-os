#!/bin/sh
# Phai Desktop (or Phai Server: QEMU_EDITION=server, as server/tools/qemu-vm.sh runs it) in QEMU on
# Windows (Git Bash): the screen through virtio-gpu, so the VM's screen is the window's size and Phai
# follows it when the window changes (phai-display listens for the kernel's hotplug), sharp at any
# size; QEMU on Windows' own hypervisor (WHPX). QEMU is free software (GPL), installed from
# qemu.weilnetz.de (the owner, 2026-12-05). What differs between the editions (the disk, the ports,
# the machine, the firmware): desktop/tools/qemu-edition.sh.
#
#   desktop/tools/qemu-vm.sh install desktop/out/phai-desktop-0.1.0-x86_64.iso   the CD, a new empty disk
#   desktop/tools/qemu-vm.sh                                                     the disk
#   desktop/tools/qemu-vm.sh live desktop/out/phai-desktop-0.1.0-x86_64.iso      the CD alone
#   desktop/tools/qemu-vm.sh usb desktop/out/phai-desktop-0.1.0-x86_64.iso       the ISO as a USB stick
#                                                     (as Rufus's DD mode writes it), with UEFI
#   desktop/tools/qemu-vm.sh usb-install desktop/out/phai-desktop-0.1.0-x86_64.iso
#                                                     the laptop's way: the stick and a new empty disk, UEFI
#   QEMU_UEFI=1 ...                                   UEFI (QEMU's edk2) in place of the BIOS (0: the BIOS)
#   QEMU_DISK=FILE QEMU_SSH=P QEMU_MONITOR=P ...      another disk and ports (a test's own copy)
#   QEMU_ACCEL=tcg ...                                QEMU's own CPU (slow): sleep wakes, as it cannot on WHPX
#   QEMU_LAN=PORT ...                                 a second network card, an office LAN that
#                                                     listens on 127.0.0.1:PORT (a client joins it)
#   QEMU_EXTRA="-rtc base=localtime" ...              more QEMU options (here a clock kept as Windows keeps it)
#
# The Desktop's disk is desktop/out/qemu-disk.qcow2 (20 GB, grows as it fills). SSH to the VM: port
# 2226. QEMU's monitor on 127.0.0.1:4445 (a picture of the screen: "screendump FILE.ppm"), QMP on 4465.
# QEMU_DISPLAY=none runs it with no window (desktop/tools/boot-shots.sh).
set -eu
. "$(dirname "$0")/qemu-edition.sh"
mode=${1:-disk}
iso=${2:-}
case "$mode" in
	install|usb-install)
		[ -f "$iso" ] || { echo "qemu-vm: no CD $iso" >&2; exit 1; }
		rm -f "$disk"
		# a new disk is a new machine: UEFI's saved boot entries were the old disk's, and with them
		# edk2 tried the old disk, then its shell, before the CD (2026-12-06)
		rm -f "$vars"
		"$Q/qemu-img.exe" create -f qcow2 "$(win "$disk")" 20G > /dev/null
		[ "$mode" = usb-install ] && uefi=1
		;;
	live) [ -f "$iso" ] || { echo "qemu-vm: no CD $iso" >&2; exit 1; } ;;
	usb)
		[ -f "$iso" ] || { echo "qemu-vm: no ISO $iso" >&2; exit 1; }
		# a live stick needs no saved boot entries, and old ones hung edk2 on TianoCore's logo
		# twice (2026-12-06): fresh variables each time
		rm -f "$vars"
		uefi=1
		;;
	disk) [ -f "$disk" ] || { echo "qemu-vm: no disk yet: qemu-vm.sh install CD.iso" >&2; exit 1; } ;;
	*) echo "usage: qemu-vm.sh [install CD.iso | live CD.iso | usb CD.iso | usb-install CD.iso]" >&2; exit 2 ;;
esac
# the VM's screen: Desktop's CD 800 x 600 (the owner, 2026-12-05: "หน้าจอความกว้างน่าจะสัก 800 ก็พอตอน
# ติดตั้งนะ"; the installer's window is 560 x 360), the Server's 1280 x 800, 1280 x 800 from the disk;
# QEMU_SCREEN=WxH to choose; from the CD the VM's screen stays its size whatever the window (no EDID,
# so the screen does not follow it) and QEMU zooms it to fill the window (the owner: "นี่ 800x600 รึ?",
# the window maximized had made it 2000 x 1120); from the disk it follows the window
case "$mode" in
	disk) screen=${QEMU_SCREEN:-1280x800}; edid=on; zoom=off ;;
	*) screen=${QEMU_SCREEN:-$ed_cd_screen}; edid=off; zoom=on ;;
esac
display=${QEMU_DISPLAY:-gtk,gl=off,zoom-to-fit=$zoom}
nic="user,model=e1000,hostfwd=tcp:127.0.0.1:$ssh-:22"
[ -n "$web" ] && nic="$nic,hostfwd=tcp:127.0.0.1:$web-:80"
# QEMU_ACCEL=tcg: QEMU's own CPU in place of WHPX, slower, but sleep (S3) wakes, which WHPX cannot
# ("Unexpected VP exit code 4" on the wake, as on a reboot; 2026-12-11)
case "${QEMU_ACCEL:-whpx}" in
	tcg) accel="-accel tcg" ;;
	*) accel="-accel whpx,kernel-irqchip=off -accel tcg" ;;
esac
# QEMU_VGA=std: QEMU's standard VGA (the kernel's bochs driver) in virtio-gpu's place; after a hibernate
# or a sleep virtio-gpu wedges in the kernel (2026-12-11), so the screen after a wake is checked on this one
gpu=virtio-vga; [ "${QEMU_VGA:-}" = std ] && gpu=VGA
# shellcheck disable=SC2086
set -- -name "$ed_name" $accel -machine q35 -smp "$ed_smp" -m "$ed_mem" \
	-device "$gpu,xres=${screen%x*},yres=${screen#*x},edid=$edid" -display "$display" \
	-device virtio-tablet-pci -device virtio-keyboard-pci \
	-nic "$nic" \
	-device ahci,id=ahci \
	-monitor "tcp:127.0.0.1:$monitor,server,nowait" -qmp "tcp:127.0.0.1:$qmp,server,nowait"
# q35's ICH9 watchdog (iTCO) starts counting by itself after a wake from sleep (S3) in QEMU and
# resets the machine 30-60 s later, with no program holding it (2026-12-11): its no-reboot strap on
set -- "$@" -global ICH9-LPC.noreboot=true
# QEMU_SOUND_FILE=out.wav: the guest's sound written to a file (proof that a program played), not to the speakers
if [ -n "${QEMU_SOUND_FILE:-}" ]; then sound="wav,id=snd,path=$(win "$QEMU_SOUND_FILE")"; else sound="dsound,id=snd"; fi
# both editions: the Server has Phai's sounds too (signing in, shutting down)
set -- "$@" -audiodev "$sound" -device intel-hda -device hda-duplex,audiodev=snd
# QEMU_EXTRA: more of QEMU's own options, as words (a test's: "-rtc base=localtime", a second disk)
# shellcheck disable=SC2086
[ -n "${QEMU_EXTRA:-}" ] && set -- "$@" $QEMU_EXTRA
[ -n "${QEMU_LAN:-}" ] && set -- "$@" -netdev "socket,id=lan,listen=127.0.0.1:$QEMU_LAN" -device e1000,netdev=lan,mac=52:54:00:50:00:01
# installing: the installer's เริ่มเครื่องใหม่ ends QEMU, and the disk is started with qemu-vm.sh (as the
# install tests do), instead of the CD's machine going on
{ [ "$mode" = install ] || [ "$mode" = usb-install ]; } && set -- "$@" -no-reboot
# UEFI: QEMU's own edk2 (its code read-only; the variables a copy beside the disk, kept between boots)
if [ "$uefi" = 1 ]; then
	[ -f "$vars" ] || cp "$Q/share/edk2-i386-vars.fd" "$vars"
	set -- "$@" -drive "if=pflash,format=raw,unit=0,readonly=on,file=$(win "$Q/share/edk2-x86_64-code.fd")" -drive "if=pflash,format=raw,unit=1,file=$(win "$vars")"
fi
# the ISO as a USB stick (read-only: QEMU does not write the ISO)
{ [ "$mode" = usb ] || [ "$mode" = usb-install ]; } && set -- "$@" -device qemu-xhci -drive "if=none,id=stick,format=raw,readonly=on,file=$(win "$iso")" -device usb-storage,drive=stick,bootindex=0
[ "$mode" != live ] && [ "$mode" != usb ] && set -- "$@" -drive "if=none,id=d0,format=qcow2,file=$(win "$disk")" -device ide-hd,drive=d0,bus=ahci.0,bootindex=1
{ [ "$mode" = live ] || [ "$mode" = install ]; } && set -- "$@" -drive "if=none,id=cd,media=cdrom,readonly=on,file=$(win "$iso")" -device ide-cd,drive=cd,bus=ahci.1,bootindex=0
# GTK on Windows scales its window by Windows' own scaling (200 % on a 2880 x 1800 laptop), which
# would draw each of Phai's pixels as 2 x 2 and make everything twice as large (the owner: "ทำไม
# windows มันใหญ่เบ้อเร่อ"): one of Phai's pixels is one of the screen's
export GDK_SCALE=1 GDK_DPI_SCALE=1
# The VM takes the window's size when its screen's driver starts (from the disk it follows the window
# after that too), but QEMU's window opens at the size of what the VM shows first (640 x 480, then the
# BIOS's 720 x 400 text): the disk came up at 720 x 400 and both CDs at 640 x 480 (2026-12-11).
# qemu-window.py gives the window the screen's size from the start, until the VM is at it
case "$display" in
	gtk*) helper=1 ;;
	*) helper= ;;
esac
if [ -z "$helper" ] || ! command -v python > /dev/null 2>&1; then
	[ -n "$helper" ] && echo "qemu-vm: no python: the window keeps QEMU's first size" >&2
	exec "$Q/qemu-system-x86_64.exe" "$@"
fi
"$Q/qemu-system-x86_64.exe" "$@" &
qemu=$!
trap 'kill $qemu 2> /dev/null' INT TERM HUP
python "$(win "$(dirname "$0")/qemu-window.py")" "$(cat /proc/$qemu/winpid)" "$qmp" "$screen" &
wait $qemu
