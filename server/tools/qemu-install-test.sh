#!/bin/sh
# Installs Phai Server from its CD in a QEMU window onto an empty disk (server/out/qemu-disk.qcow2,
# UEFI), then boots the disk and logs in to จัดการเซิร์ฟเวอร์: Desktop's qemu-install-test.sh with
# QEMU_EDITION=server (the two installers take the same keys: Space agrees to erase, Enter, the
# person ไผ่ทดสอบ / tester / the test password phai-test, for this test disk only). Pictures in
# server/out/shots/qinstall/. It replaces gui-test.sh (VirtualBox, before the move to QEMU on
# 2026-12-05), which is kept for VirtualBox only.
#
#   server/tools/qemu-install-test.sh server/out/phai-server-0.1.0-x86_64-test.iso [at most minutes to install, 15]
#   QEMU_DISK=... QEMU_MONITOR=... QEMU_SSH=... server/tools/qemu-install-test.sh ...   beside another VM
QEMU_EDITION=server exec sh "$(dirname "$0")/../../desktop/tools/qemu-install-test.sh" "$@"
