# What a QEMU VM of each edition is (sourced by qemu-vm.sh and qemu-install-test.sh; the Server's
# server/tools/qemu-vm.sh and qemu-install-test.sh set QEMU_EDITION=server and run Desktop's, so one
# script serves both editions). Each value can be given from outside (QEMU_DISK=..., QEMU_MONITOR=...),
# so a test can run on its own disk copy and ports beside another session's VM.
#
#                desktop                           server
#   window       เดสก์ท็อปไผ่ · Phai Desktop          เซิร์ฟเวอร์ไผ่ · Phai Server
#   disk         desktop/out/qemu-disk.qcow2       server/out/qemu-disk.qcow2
#   SSH          2226                              2231 (its web pages on 8031)
#   monitor      4445 (QMP 4465)                   4451 (QMP 4471)
#   machine      4 CPUs, 4 GB, sound               2 CPUs, 2 GB, sound
#   firmware     BIOS (QEMU_UEFI=1: UEFI)          UEFI (QEMU_UEFI=0: BIOS)
#   from the CD  800 x 600 (the installer)         1280 x 800
#   from disk    1280 x 800, following the window  1280 x 800, following the window
phai_os=$(cd "$(dirname "$0")/../.." && pwd)
edition=${QEMU_EDITION:-desktop}
case "$edition" in
	desktop)
		ed_name="เดสก์ท็อปไผ่ · Phai Desktop"
		ed_out="$phai_os/desktop/out"
		ed_ssh=2226 ed_monitor=4445 ed_smp=4 ed_mem=4096 ed_uefi=0 ed_cd_screen=800x600 ed_web=
		ed_install_min=20
		;;
	server)
		ed_name="เซิร์ฟเวอร์ไผ่ · Phai Server"
		ed_out="$phai_os/server/out"
		ed_ssh=2231 ed_monitor=4451 ed_smp=2 ed_mem=2048 ed_uefi=1 ed_cd_screen=1280x800 ed_web=8031
		ed_install_min=15
		;;
	*) echo "qemu: QEMU_EDITION is desktop or server, not $edition" >&2; exit 2 ;;
esac
disk=${QEMU_DISK:-$ed_out/qemu-disk.qcow2}
# UEFI's saved boot entries belong to the disk: kept beside it
vars=${QEMU_VARS:-${disk%.qcow2}-uefi-vars.fd}
ssh=${QEMU_SSH:-$ed_ssh}
monitor=${QEMU_MONITOR:-$ed_monitor}
qmp=${QEMU_QMP:-$((monitor + 20))}
web=${QEMU_WEB:-$ed_web}
uefi=${QEMU_UEFI:-$ed_uefi}
Q="${QEMU:-/c/Program Files/qemu}"
win() { cygpath -w "$1" 2> /dev/null || echo "$1"; }
