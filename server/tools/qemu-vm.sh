#!/bin/sh
# Phai Server in a QEMU window on Windows (Git Bash): Desktop's qemu-vm.sh with the Server's machine
# (desktop/tools/qemu-edition.sh: server/out/qemu-disk.qcow2, UEFI, 2 CPUs, 2 GB, SSH 2231, its web
# pages on 8031, monitor 4451, QMP 4471; the CD's screen and the disk's both 1280 x 800).
#
#   server/tools/qemu-vm.sh install server/out/phai-server-0.1.0-x86_64-test.iso   the CD, a new empty disk
#   server/tools/qemu-vm.sh                                                        the disk
#   server/tools/qemu-vm.sh live server/out/phai-server-0.1.0-x86_64-test.iso      the CD alone
#   QEMU_LAN=4470 server/tools/qemu-vm.sh                                          with the office LAN (eth1)
#
# The office rig (a Server and a Desktop client on one LAN, with their own disks) is
# qemu-office-server.sh and qemu-office-client.sh.
QEMU_EDITION=server exec sh "$(dirname "$0")/../../desktop/tools/qemu-vm.sh" "$@"
