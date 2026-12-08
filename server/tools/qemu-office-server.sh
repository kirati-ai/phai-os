#!/bin/sh
# The QEMU office rig, the Server side: the installed Phai Server (the fresh ส6 disk, server/out/qemu-server-fresh.qcow2),
# UEFI; SSH on 127.0.0.1:2229; monitor 4446; the office network (eth1) listens on 127.0.0.1:12345.
# Start this first, then qemu-office-client.sh. Restarting it breaks the office link: start the client again.
cd /d/Project.Rust/phai-os
Q="/c/Program Files/qemu"
w() { cygpath -w "$1"; }
export GDK_SCALE=1 GDK_DPI_SCALE=1
exec "$Q/qemu-system-x86_64.exe" -name "Phai Server" -accel whpx,kernel-irqchip=off -accel tcg -machine q35 -smp 2 -m 2048 \
  -device virtio-vga,xres=1280,yres=800 -display gtk,gl=off \
  -device virtio-tablet-pci -device virtio-keyboard-pci \
  -nic user,model=e1000,hostfwd=tcp:127.0.0.1:2229-:22 \
  -netdev socket,id=office,listen=127.0.0.1:12345 -device e1000,netdev=office,mac=52:54:00:0a:09:01 \
  -drive "if=pflash,format=raw,unit=0,readonly=on,file=$(w "$Q/share/edk2-x86_64-code.fd")" \
  -drive "if=pflash,format=raw,unit=1,file=$(w server/out/qemu-server-fresh-vars.fd)" \
  -device ahci,id=ahci -drive "if=none,id=d0,format=qcow2,file=$(w server/out/qemu-server-fresh.qcow2)" -device ide-hd,drive=d0,bus=ahci.0 \
  -monitor tcp:127.0.0.1:4446,server,nowait
