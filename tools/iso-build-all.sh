#!/bin/sh
# Both CDs in one build (the owner, 2026-12-21: "จัดเลย", one build for both editions): the build machine
# started once, Phai Desktop's CD then Phai Server's in the same session, one after the other (they share
# one cargo target folder and one build machine, so never two at once), the machine powered off once at
# the end, even when a step fails. Each edition's own script does its part as it always has
# (desktop/tools/iso-build.sh, server/tools/iso-build.sh, both still work alone): this one only holds
# the build machine for them, so neither starts or stops it. The programs are compiled by the first;
# the second's cargo finds them built (a check of seconds, nothing compiled again).
#
#   tools/iso-build-all.sh
#   PHAI_STAGE=preview PHAI_OFFLINE=1 tools/iso-build-all.sh   the Preview CDs, with no network
#   EDITIONS=server tools/iso-build-all.sh                     one edition (desktop, server, or both: the default)
#   ARCH=aarch64 PHAI_STAGE=preview PHAI_OFFLINE=1 tools/iso-build-all.sh
#                                                              Phai Server's ARM64 Preview CD with no network (the
#                                                              Server alone: the Desktop has no ARM CD yet), from the
#                                                              build machine's /var/cache/phai-iso/apks-server/aarch64
#
#   PHAI_BUILD_HOST=ADDRESS PHAI_BUILD_KEY=FILE tools/iso-build-all.sh
#                                                              on any Alpine 3.24 machine (tools/build-machine.sh)
#
# PHAI_STAGE, PHAI_OFFLINE, PHAI_GPU and PHAI_TEST_KEY go through to both, as each script reads them.
# Out: desktop/out/phai-desktop-*.iso, server/out/phai-server-*.iso, and a SHA256SUMS beside each
# (in its out/ folder, listing the CDs of that folder made by this run).
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
editions=${EDITIONS:-"desktop server"}
die() {
	echo "iso-build-all: $*" >&2
	exit 1
}
for e in $editions; do
	case "$e" in desktop | server) ;; *) die "EDITIONS are desktop and server, not $e" ;; esac
done
# ARM64 is the Server's alone (milestone ก9): ARCH=aarch64 with no EDITIONS means the Server
case "${ARCH:-x86_64}" in
x86_64) ;;
aarch64)
	[ -z "${EDITIONS:-}" ] && editions=server
	for e in $editions; do
		[ "$e" = server ] || die "ARCH=aarch64 is for the Server alone, not $e"
	done
	;;
*) die "ARCH is x86_64 or aarch64" ;;
esac

. "$root/tools/build-machine.sh"
machine_ready || die "no build machine"

started=
stop_vm() {
	if [ -n "$started" ]; then
		echo ">>> Powering off the build machine"
		sh "$root/desktop/tools/qemu-build.sh" stop || true
	fi
}
trap stop_vm EXIT INT TERM

if [ "$BUILD_VM" != qemu ]; then
	echo ">>> Building on $VM"
elif sh "$root/desktop/tools/qemu-build.sh" status | grep -q "not running"; then
	echo ">>> Starting the build machine${PHAI_OFFLINE:+ (its network closed)}"
	PHAI_BUILD_OFFLINE=${PHAI_OFFLINE:-} sh "$root/desktop/tools/qemu-build.sh" start
	started=1
else
	echo ">>> The build machine is running already: left running at the end"
fi

t0=$(date +%s)
for e in $editions; do
	echo
	echo "=== Phai $e"
	before=$(date +%s)
	sh "$root/$e/tools/iso-build.sh" || die "Phai $e's CD was not built (see $e/out/build.log)"
	# the CD this run made: the newest ISO in the edition's out/, not older than this step
	iso=$(ls -t "$root/$e/out"/phai-$e-*.iso 2> /dev/null | head -n 1)
	[ -n "$iso" ] && [ "$(date -r "$iso" +%s)" -ge "$before" ] || die "no new ISO in $e/out"
	# this CD's line in SHA256SUMS replaced, the other CDs' lines (the other architecture's) kept
	(
		cd "$root/$e/out"
		b=$(basename "$iso")
		{ [ -f SHA256SUMS ] && awk -v f="$b" '$2 != f && $2 != "*" f' SHA256SUMS; sha256sum "$b"; } > SHA256SUMS.new
		mv SHA256SUMS.new SHA256SUMS
		grep -F "$b" SHA256SUMS
	) | sed 's/^/>>> /'
done
echo
echo ">>> Done in $(( ($(date +%s) - t0) / 60 )) min: $editions"
