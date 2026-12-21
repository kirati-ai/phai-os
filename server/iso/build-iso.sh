#!/bin/sh
# Builds the Phai Server ISO (Phai OS, server edition). Run as root on Alpine
# Linux 3.24 (x86_64) with internet; the finished ISO needs none to boot.
#
#   sh build-iso.sh                 # x86_64
#   ARCH=aarch64 sh build-iso.sh    # aarch64 (milestone ก9; UEFI only)
#   EDITION=desktop sh build-iso.sh # Phai Desktop (ด7): desktop/tools/iso-build.sh puts the
#                                   # desktop's profile, overlay and this script together
#   PHAI_APKS=DIR PHAI_APORTS=DIR sh build-iso.sh
#                                   # with no network: Alpine's packages from DIR (DIR/x86_64 with an
#                                   # APKINDEX signed by this machine's key: the apks/ of an earlier CD)
#                                   # and Alpine's image scripts from DIR, still checked by their pins
#
# STAGE beside VERSION (optional, written by the tools on Windows): the release's stage, "preview",
# "alpha", "beta" or "rc" (docs/decisions.md 2026-12-21: Preview before Alpha); the CD is then
# phai-EDITION-VERSION-STAGE-ARCH.iso and its /etc/phai-release says it.
#
# server/tools/iso-build.sh on Windows runs this for you: it puts the phai program in
# overlay/usr/local/bin/ and the version in VERSION first.
# Output: iso/out/phai-server-<version>-<arch>.iso
# Phai Suite's build-iso.sh was the model, without its web stack and editions.
set -eu

TARGET_ARCH="${ARCH:-x86_64}"
# server or desktop: picks mkimg.phai-EDITION.sh, genapkovl-phai-EDITION.sh, profile phai_EDITION
EDITION="${EDITION:-server}"
ALPINE_BRANCH=v3.24
# Alpine's image scripts: GitLab is the original; GitHub mirrors the same files
APORTS_SCRIPTS="https://gitlab.alpinelinux.org/alpine/aports/-/raw/3.24-stable/scripts https://raw.githubusercontent.com/alpinelinux/aports/3.24-stable/scripts"
# ...and pinned: a file that is not the one read and built with is refused, from either mirror
# (the security audit, item 3). The hashes are of 3.24-stable's files as both mirrors served them
# on 2026-12-11, the same as the build VM's copies of 2026-11-15. When Alpine changes one, read
# the change, build and test with it, then write its new hash here.
APORTS_SHA256="
0a0e27c69ee8a4d9f977cae5cbe898e5c14bd14b7bab05f1d20945717eb13de7  mkimage.sh
88519fc25119d715d20226e4dd02f3a9d5a9fcb94a918e0a188960d20b549737  mkimg.base.sh
0efb4404a69a8cb0a9758b7529f370dd4ee16d46ba38fe00890cd96d31814b67  mkimg.standard.sh
"
MIRROR=https://dl-cdn.alpinelinux.org/alpine
# Alpine's mkimage refuses to run as root, so it runs as this user
BUILD_USER=phaibuild

here=$(cd "$(dirname "$0")" && pwd)
work=/var/tmp/phai-$EDITION-iso
out="$here/out"
# The kernel and its modules (the modloop) kept between builds: squashing them with xz is most of
# a build (about 30 of 50 minutes on 2026-12-09), and they change only when Alpine's kernel or
# firmware packages, the initramfs's features, the build tools or the signing key do: the
# section's id (mkimg.phai-*.sh) says all of those, so a kept one is used only when it fits.
# One place per edition and architecture; only what the last build used is kept.
# PHAI_FRESH_KERNEL=1 makes it again.
kept=/var/cache/phai-iso/$EDITION-$TARGET_ARCH

die() {
	echo "build-iso: $*" >&2
	exit 1
}

[ "$(id -u)" = 0 ] || die "run this as root"
[ "$(apk --print-arch)" = x86_64 ] || die "this machine is not x86_64"
case "$(cat /etc/alpine-release)" in
3.24.*) ;;
*) die "build on Alpine 3.24, this is $(cat /etc/alpine-release)" ;;
esac
[ -s "$here/VERSION" ] || die "missing $here/VERSION (server/tools/iso-build.sh writes it)"
[ -s "$here/overlay/usr/local/bin/phai" ] || die "missing overlay/usr/local/bin/phai (server/tools/iso-build.sh puts it there)"
PHAI_VERSION=$(tr -d ' \r\n' < "$here/VERSION")
PHAI_STAGE=
[ -s "$here/STAGE" ] && PHAI_STAGE=$(tr -d ' \r\n' < "$here/STAGE")
case "$PHAI_STAGE" in
"" | preview | alpha | beta | rc) ;;
*) die "STAGE is preview, alpha, beta or rc, not $PHAI_STAGE" ;;
esac
# the tag mkimage names the CD by: 1.0.0, or 1.0.0-preview
PHAI_TAG=$PHAI_VERSION${PHAI_STAGE:+-$PHAI_STAGE}
offline=
if [ -n "${PHAI_APKS:-}" ]; then
	[ -s "$PHAI_APKS/$TARGET_ARCH/APKINDEX.tar.gz" ] || die "no $PHAI_APKS/$TARGET_ARCH/APKINDEX.tar.gz"
	[ -n "${PHAI_APORTS:-}" ] && [ -d "$PHAI_APORTS" ] || die "PHAI_APKS needs PHAI_APORTS, a folder with Alpine's image scripts"
	offline=1
	echo ">>> No network: Alpine's packages from $PHAI_APKS, the image scripts from $PHAI_APORTS"
fi

echo ">>> Installing build tools"
tools="abuild alpine-conf apk-tools busybox fakeroot grub mkinitfs \
	mtools squashfs-tools xorriso"
case "$TARGET_ARCH" in
x86*|i?86) tools="$tools syslinux" ;;
esac
if [ -n "$offline" ]; then
	# with no network the tools must be here already: apk only checks
	apk add --quiet --no-network $tools || die "a build tool is missing and there is no network to fetch it"
else
	apk add --quiet $tools
fi
# An ARM CD built here runs ARM programs while it is made (mkinitfs, apk's scripts): through
# qemu-aarch64 and the kernel's binfmt_misc (Phai Suite learned this)
case "$TARGET_ARCH" in
aarch64)
	apk add --quiet qemu-aarch64
	modprobe binfmt_misc 2> /dev/null || true
	mountpoint -q /proc/sys/fs/binfmt_misc || mount -t binfmt_misc binfmt_misc /proc/sys/fs/binfmt_misc
	rc-service binfmt restart > /dev/null 2>&1 || true
	[ -e /proc/sys/fs/binfmt_misc/qemu-aarch64 ] || die "binfmt has no qemu-aarch64 entry"
	;;
esac

if ! id "$BUILD_USER" > /dev/null 2>&1; then
	echo ">>> Creating build user $BUILD_USER"
	adduser -D "$BUILD_USER"
fi
addgroup "$BUILD_USER" abuild 2> /dev/null || true
# the build user takes the kept packages by hard link (apk fetch --link), so they are its own
[ -z "$offline" ] || chown -R "$BUILD_USER" "$PHAI_APKS"
home=$(getent passwd "$BUILD_USER" | cut -d: -f6)

# The CD's package list is signed with this key, and the key goes on the CD
key=$(ls "$home"/.abuild/*.rsa 2> /dev/null | head -n 1)
if [ -z "$key" ]; then
	echo ">>> Creating a signing key"
	su "$BUILD_USER" -s /bin/sh -c "abuild-keygen -n"
	key=$(ls "$home"/.abuild/*.rsa | head -n 1)
fi
cp "$key.pub" /etc/apk/keys/

# A build that stopped part way left its finished kernel sections in its work folder: kept too
# (one still being made ends in .work and is not)
mkdir -p "$kept"
for d in "$work"/mk/phai_kernel_*; do
	[ -d "$d" ] || continue
	case "$d" in *.work) continue ;; esac
	rm -rf "$kept/${d##*/}"
	mv "$d" "$kept/"
done
[ "${PHAI_FRESH_KERNEL:-}" = 1 ] && rm -rf "${kept:?}"/*

echo ">>> Downloading Alpine's image scripts"
rm -rf "$work"
mkdir -p "$work/bin" "$work/scripts" "$work/src" "$work/out" "$work/mk"
# Alpine's mkimage makes a section only when its folder is not in the work folder yet
for d in "$kept"/phai_kernel_*; do
	[ -d "$d" ] || continue
	mv "$d" "$work/mk/"
	echo ">>> Kept from an earlier build: ${d##*/}"
done
for f in mkimage.sh mkimg.base.sh mkimg.standard.sh; do
	got=
	for base in $APORTS_SCRIPTS; do
		want=$(echo "$APORTS_SHA256" | awk -v f="$f" '$2 == f { print $1 }')
		[ -n "$want" ] || die "no pinned hash for $f"
		if [ -n "$offline" ]; then
			[ "$base" = "${APORTS_SCRIPTS%% *}" ] || continue
			cp "$PHAI_APORTS/$f" "$work/scripts/$f" 2> /dev/null && ok=1 || ok=
		else
			wget -q -T 20 -O "$work/scripts/$f" "$base/$f" && ok=1 || ok=
		fi
		if [ -n "$ok" ]; then
			have=$(sha256sum "$work/scripts/$f" | cut -d' ' -f1)
			[ "$have" = "$want" ] && got=1 && break
			echo "build-iso: $base/$f is not the pinned file (sha256 $have), trying the next mirror" >&2
		else
			echo "build-iso: $base/$f failed, trying the next mirror" >&2
		fi
		rm -f "$work/scripts/$f"
	done
	[ -n "$got" ] || die "no mirror gave the pinned $f (sha256 $want): if Alpine changed it, read the change, then pin its new hash in APORTS_SHA256"
done
# A private copy of update-kernel without the whole linux-firmware, so the
# build machine's own is not changed
cp /usr/sbin/update-kernel "$work/bin/update-kernel"
sed -i 's/ linux-firmware//' "$work/bin/update-kernel"
sed -i 's/install -pD "$_btfw"/[ -e "$_btfw" ] \&\& &/' "$work/bin/update-kernel"
chmod +x "$work/bin/update-kernel"
cp "$here/mkimg.phai-$EDITION.sh" "$here/genapkovl-phai-$EDITION.sh" "$work/scripts/"
chmod +x "$work/scripts/genapkovl-phai-$EDITION.sh"
# The build user cannot read /root, so it gets its own copy of the sources
mkdir -p "$work/src/iso"
cp -R "$here/overlay" "$work/src/iso/"
[ -s "$here/test-key.pub" ] && cp "$here/test-key.pub" "$work/src/iso/"
chown -R "$BUILD_USER" "$work"

echo ">>> Building the ISO, Phai $EDITION $PHAI_TAG $TARGET_ARCH"
if [ -n "$offline" ]; then
	# the earlier CD's folder, readable by the build user (mkimage runs as it)
	repos="--repository '$PHAI_APKS'"
else
	repos="--repository '$MIRROR/$ALPINE_BRANCH/main' --repository '$MIRROR/$ALPINE_BRANCH/community'"
fi
# TMPDIR on disk: /tmp is often RAM, too small for the kernel firmware
mkdir -p "$work/tmp"
chown "$BUILD_USER" "$work/tmp"
su "$BUILD_USER" -s /bin/sh -c "
	set -e
	export PATH='$work/bin:'\"\$PATH\"
	export PACKAGER_PRIVKEY='$key' PHAI_SRC='$work/src/iso' PHAI_VERSION='$PHAI_VERSION' PHAI_STAGE='$PHAI_STAGE'
	export TMPDIR='$work/tmp'
	cd '$work/scripts'
	sh mkimage.sh \
		--tag '$PHAI_TAG' \
		--arch '$TARGET_ARCH' \
		--profile phai_$EDITION \
		--workdir '$work/mk' \
		--outdir '$work/out' \
		$repos
"

# The kernel sections this build used are kept for the next; others (an older kernel) go
if [ -s "$work/mk/phai-kernel-used" ]; then
	while read -r d; do
		[ -d "$work/mk/$d" ] && mv "$work/mk/$d" "$kept/"
	done < "$work/mk/phai-kernel-used"
fi
echo ">>> Kept for the next build: $(du -sh "$kept" | cut -f1)"

iso="phai-$EDITION-$PHAI_TAG-$TARGET_ARCH.iso"
mkdir -p "$out"
# moved, not copied, the old one taken away first: two CDs of 1.2 GB side by side filled the
# build VM's 7.6 GB disk (build15 of the Desktop, 2026-12-04)
rm -f "$out/$iso"
mv "$work/out/$iso" "$out/$iso"
rm -rf "$work"
echo
echo ">>> Done: $out/$iso ($(du -h "$out/$iso" | cut -f1))"
