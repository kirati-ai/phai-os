#!/bin/sh
# The QEMU office rig, the client side: the installed Phai Desktop (desktop/out/qemu-client.qcow2), BIOS;
# SSH on 127.0.0.1:2228; monitor 4447; the office network (eth1) connects to the Server on 127.0.0.1:12345.
# eth1 is brought up by hand on both (10.9.0.1/24 Server, 10.9.0.2/24 client); IPv4 multicast on the client
# needs: ip route add 224.0.0.251/32 dev eth1; ip route add 239.255.255.250/32 dev eth1. IPv6 needs nothing.
cd /d/Project.Rust/phai-os
Q="/c/Program Files/qemu"
w() { cygpath -w "$1"; }
export GDK_SCALE=1 GDK_DPI_SCALE=1
exec "$Q/qemu-system-x86_64.exe" -name "Phai Desktop (client)" -accel whpx,kernel-irqchip=off -accel tcg -machine q35 -smp 2 -m 2048 \
  -device virtio-vga,xres=1280,yres=800 -display gtk,gl=off \
  -device virtio-tablet-pci -device virtio-keyboard-pci \
  -nic user,model=e1000,hostfwd=tcp:127.0.0.1:2228-:22 \
  -netdev socket,id=office,connect=127.0.0.1:12345 -device e1000,netdev=office,mac=52:54:00:0a:09:02 \
  -device ahci,id=ahci -drive "if=none,id=d0,format=qcow2,file=$(w desktop/out/qemu-client.qcow2)" -device ide-hd,drive=d0,bus=ahci.0 \
  -monitor tcp:127.0.0.1:4447,server,nowait
