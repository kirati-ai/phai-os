#!/bin/sh
# Runs ON Alpine-Phai (copy it there): Phai Server's ARM CD, made by
# `ARCH=aarch64 iso-build.sh`, and a 4 GB disk in qemu-system-aarch64 (milestone ก9). The
# firmware is qemu's own /usr/share/qemu/edk2-aarch64-code.fd. Give the VM 3 GB first (keep its
# one CPU: with four it panicked at boot on 2026-12-02) and forward host 2231 -> VM 2230 for SSH
# and 8091 -> 8090 for the pages; put both back afterwards. The CD reaches the login prompt in
# about 2.5 min; an install takes about 46 min emulated.
#   arm-vm.sh cd+disk    boot the CD, with a fresh disk attached
#   arm-vm.sh disk       boot the disk alone (the CD out)
#   arm-vm.sh stop
iso=/root/phai-server/iso/out/phai-server-0.1.0-aarch64.iso
disk=/root/arm-disk.qcow2
killall qemu-system-aarch64 2> /dev/null
i=0
while pidof qemu-system-aarch64 > /dev/null && [ $i -lt 20 ]; do sleep 1; i=$((i + 1)); done
[ "$1" = stop ] && exit 0
set -- "$1"
args="-M virt -cpu cortex-a57 -smp 1 -m 1536
	-drive if=pflash,format=raw,readonly=on,file=/usr/share/qemu/edk2-aarch64-code.fd
	-device virtio-scsi-pci
	-netdev user,id=n0,hostfwd=tcp::2230-:22,hostfwd=tcp::8090-:80 -device virtio-net-pci,netdev=n0
	-display none -monitor none -serial file:/root/arm-serial.log"
case "$1" in
cd+disk)
	rm -f "$disk"
	qemu-img create -f qcow2 "$disk" 4G > /dev/null
	args="$args -drive if=none,id=cd,file=$iso,media=cdrom,readonly=on -device scsi-cd,drive=cd,bootindex=0
		-drive if=none,id=hd,file=$disk,format=qcow2 -device virtio-blk-pci,drive=hd,bootindex=1"
	;;
disk)
	args="$args -drive if=none,id=hd,file=$disk,format=qcow2 -device virtio-blk-pci,drive=hd,bootindex=0"
	;;
esac
rm -f /root/arm-serial.log
setsid nohup qemu-system-aarch64 $args > /root/qemu.out 2>&1 < /dev/null &
sleep 3
pidof qemu-system-aarch64 > /dev/null && echo "qemu started ($1)" || cat /root/qemu.out
