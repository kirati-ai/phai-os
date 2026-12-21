#!/bin/sh
# Builds the Phai Desktop CD (ด7) from Windows (Git Bash), in one command: builds phai and
# phai-display for Alpine, puts desktop/iso/ together with the Server's build-iso.sh (one build
# for both editions), runs it on the build machine (EDITION=desktop), brings the ISO back to
# desktop/out/. Downloads Alpine's packages on the build machine, as the Server's CD does.
#
# The build machine is QEMU's copy of Alpine-Phai (desktop/tools/qemu-build.sh; the owner,
# 2026-12-05: "ต่อไปเราไม่ใช้ vm แล้ว เราจะใข้ qemu"); BUILD_VM=virtualbox uses Alpine-Phai itself.
#
#   desktop/tools/iso-build.sh
#   PHAI_TEST_KEY=1 desktop/tools/iso-build.sh  # a test CD: an SSH server, and this computer's
#                                               # key may log in as root (never for people)
#   PHAI_STAGE=preview, PHAI_OFFLINE=1, PHAI_GPU=1: as server/tools/iso-build.sh says
set -eu

desktop=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$desktop/.." && pwd)
VB="${VBOXMANAGE:-/c/Program Files/Oracle/VirtualBox/VBoxManage.exe}"
VM=Alpine-Phai
KEY="$HOME/.ssh/alpine-phai_ed25519"
BUILD_VM="${BUILD_VM:-qemu}"
if [ "$BUILD_VM" = qemu ]; then
	VM="the QEMU build machine"
	PORT=2227
	OPTS="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR"
else
	PORT=2222
	OPTS=
fi
SSH="ssh -i $KEY -p $PORT -o ConnectTimeout=5 -o BatchMode=yes $OPTS root@127.0.0.1"

die() {
	echo "iso-build: $*" >&2
	exit 1
}

version=$(sed -n '/^\[workspace.package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml")
[ -n "$version" ] || die "no version in Cargo.toml"
echo ">>> Phai Desktop $version"
echo ">>> The rules of clean (blueprint 2.8): phai-clean"
cargo run --offline --release -q --manifest-path "$root/Cargo.toml" -p phai-clean -- "$root" || {
	# a test CD (PHAI_TEST_KEY=1) only warns: it is for seeing work in progress, never given away
	# (the owner, 2026-12-12: "test เข้าใจไหม"); a CD for people stops here
	[ "${PHAI_TEST_KEY:-}" = 1 ] || die "a rule of clean does not hold (blueprint 2.8); see above"
	echo "!!! a rule of clean does not hold (see above): a TEST CD goes on, one for people would stop here"
}
echo ">>> Building phai and phai-display for Alpine (musl, x86_64)"
cargo build --offline --release --target x86_64-unknown-linux-musl --manifest-path "$root/Cargo.toml" -p phai -p phai-display -p phai-install -p phai-calc -p phai-notes -p phai-files -p phai-view -p phai-font-manager -p phai-help -p phai-center -p phai-win -p phai-users -p phai-keys -p phai-init -p phai-rc -p phai-initramfs -p phai-splash -p phai-luks -p phai-wifi -p phai-ssh -p phai-music -p phai-player -p phai-bluetooth -p phai-ntp -p phai-update -p phai-cron -p phai-dhcp -p phai-print -p phai-sound
mkdir -p "$desktop/iso/overlay/usr/local/bin"
# Google's Thai fonts (OFL, assets/fonts/google-thai): every family, with its licence
rm -rf "$desktop/iso/overlay/usr/share/fonts/google-thai"
mkdir -p "$desktop/iso/overlay/usr/share/fonts"
cp -R "$root/assets/fonts/google-thai" "$desktop/iso/overlay/usr/share/fonts/google-thai"
rm -f "$desktop/iso/overlay/usr/share/fonts/google-thai/SHA256SUMS" "$desktop/iso/overlay/usr/share/fonts/google-thai"/*/METADATA.pb
# Fonts as wide as Microsoft's (OFL, assets/fonts/office): Carlito, Caladea, Liberation, with their licences,
# so documents that name Calibri, Arial, Times New Roman or Courier New keep their lines (phai-font substitute)
rm -rf "$desktop/iso/overlay/usr/share/fonts/office"
cp -R "$root/assets/fonts/office" "$desktop/iso/overlay/usr/share/fonts/office"
rm -f "$desktop/iso/overlay/usr/share/fonts/office/SHA256SUMS"
# TH Sarabun PSK (GPL v2+ with the font exception, assets/fonts/gpl): its own files with the GPL's text, never
# read into Phai's code (the owner, 2026-12-09: "Put it on the CD"); Thai government documents name it
rm -rf "$desktop/iso/overlay/usr/share/fonts/th-sarabun-psk"
cp -R "$root/assets/fonts/gpl/th-sarabun-psk" "$desktop/iso/overlay/usr/share/fonts/th-sarabun-psk"
rm -f "$desktop/iso/overlay/usr/share/fonts/th-sarabun-psk/SHA256SUMS"
# สะพานไผ่ (D:\Project.Rust\phai-saphan) is set aside (the owner, 2026-12-14: "ตัดสะพานไผ่ ออกไป", "ยกเลิก แนวทางนี้
# แต่ไม่ลบนะ ถ้ามีเวลาจะกลับมาทำอีก"): no CD carries it; PHAI_SAPHAN=1 puts it back, the day the work comes back
rm -f "$desktop/iso/overlay/usr/local/bin/saphan"
if [ "${PHAI_SAPHAN:-}" = 1 ] && [ -f "$root/../phai-saphan/Cargo.toml" ]; then
	cargo build --offline --release --target x86_64-unknown-linux-musl --manifest-path "$root/../phai-saphan/Cargo.toml" -p saphan || die "saphan was not built"
	cp "$root/../phai-saphan/target/x86_64-unknown-linux-musl/release/saphan" "$desktop/iso/overlay/usr/local/bin/saphan"
fi
for p in phai phai-display phai-install phai-calc phai-notes phai-files phai-view phai-font-manager phai-help phai-center phai-ntp phai-update phai-cron phai-dhcp phai-print phai-win phai-users phai-keys phai-init phai-rc phai-initramfs phai-splash phai-luks phai-wifi phai-ssh phai-music phai-player phai-bluetooth phai-sound; do
	cp "$root/target/x86_64-unknown-linux-musl/release/$p" "$desktop/iso/overlay/usr/local/bin/$p"
done
# เสียงของระบบ (phai-sound's chime.rs; the owner chose ลมผ่านป่าไผ่ with the strong bass, 2026-12-13):
# made here from their recipe, by phai-sound built for this computer, never kept in git
rm -rf "$desktop/iso/overlay/usr/share/sounds/phai"
cargo run --offline --release -q --manifest-path "$root/Cargo.toml" -p phai-sound -- make "$desktop/iso/overlay/usr/share/sounds/phai" >/dev/null || die "the system sounds were not made"
# phai-display with the graphics card (the login page's grove; the owner, 2026-12-11), linked
# against Alpine's musl to load Mesa's Vulkan
# A CD for people leaves the card's feature off (NOTICE, "Not yet fit for GPL-2.0": wgpu's naga takes
# codespan-reporting and spirv, Apache-2.0 only): phai-display then draws with the processor alone
if [ "${PHAI_TEST_KEY:-}" = 1 ] || [ "${PHAI_GPU:-}" = 1 ]; then
	display=$(sh "$desktop/tools/display-gpu.sh") || die "phai-display with the graphics card did not build"
	cp "$display" "$desktop/iso/overlay/usr/local/bin/phai-display"
else
	echo ">>> phai-display draws with the processor (no gpu feature: GPL-2.0, NOTICE)"
fi
# Phai's own programs from their own repositories, the same on both editions
arch=x86_64
test_build=
[ "${PHAI_TEST_KEY:-}" = 1 ] && test_build=1
overlay="$desktop/iso/overlay"
. "$root/server/tools/family.sh"
# รีโมทไผ่ · Phai Desk (PHAI_DESK: its folder), the technician's side: sees and controls another computer by its ID and
# password, connects out only when Connect is pressed, listens on nothing. The Desktop's alone (docs/decisions.md
# 2026-12-19). Built here, as Phai DB Studio is, so it has today's look; the names are its linux/pack/build.sh's
desk=${PHAI_DESK:-$root/../phai-desk}
checked phai-desk "$desk" "${PHAI_DESK_DIRTY:-}" "$desk/linux/Cargo.toml"
musl_build "$desk/linux/Cargo.toml" "$root/target/phai-desk" --bin phai-desk || die "phai-desk was not built"
cp "$root/target/phai-desk/$arch-unknown-linux-musl/release/phai-desk" "$overlay/usr/local/bin/phai-desk"
cp "$desk/linux/pack/phai-desk.desktop" "$overlay/usr/share/applications/phai-desk.desktop"
cp "$desk/linux/pack/phai-desk.png" "$icons/phai-desk.png"
rm -rf "$overlay/usr/share/licenses/phai-desk"
mkdir -p "$overlay/usr/share/licenses/phai-desk"
cp "$desk/LICENSE" "$desk/NOTICE" "$overlay/usr/share/licenses/phai-desk/"
stamp phai-desk
# the update keys a machine trusts (docs/update-format.md 3, docs/security.md rule 10): a CD for people only the
# release key (server/keys/phai-release.pub; its secret is kept off this computer), a TEST CD the developer's too
# (the owner, 2026-12-15: "ทำกุญแจออกรุ่น"); made fresh each build, never kept in the overlay in git
rm -rf "$desktop/iso/overlay/etc/phai/update-keys"
mkdir -p "$desktop/iso/overlay/etc/phai/update-keys"
[ -s "$root/server/keys/phai-release.pub" ] || die "no release key at server/keys/phai-release.pub"
cp "$root/server/keys/phai-release.pub" "$desktop/iso/overlay/etc/phai/update-keys/phai-release.pub"
[ "${PHAI_TEST_KEY:-}" = 1 ] && cp "$root/server/keys/phai-dev.pub" "$desktop/iso/overlay/etc/phai/update-keys/phai-dev.pub"
printf '%s\n' "$version" > "$desktop/iso/VERSION"
# the stage (docs/decisions.md 2026-12-21: Preview before Alpha), beside VERSION
stage=${PHAI_STAGE:-}
case "$stage" in "" | preview | alpha | beta | rc) ;; *) die "PHAI_STAGE is preview, alpha, beta or rc" ;; esac
rm -f "$desktop/iso/STAGE"
[ -n "$stage" ] && printf '%s\n' "$stage" > "$desktop/iso/STAGE"
# Phai OS's licence (GPL-2.0-only), its NOTICE, the written offer for the source (GPL-2.0 section 3) and the commit the
# CD is built from, made fresh each build
lic="$desktop/iso/overlay/usr/share/licenses/phai-os"
rm -rf "$lic"
mkdir -p "$lic"
cp "$root/LICENSE" "$root/NOTICE" "$lic/"
cp "$root/docs/source-offer.txt" "$lic/SOURCE-OFFER.txt"
commit=$(git -C "$root" rev-parse HEAD)
[ -z "$(git -C "$root" status --porcelain --untracked-files=no -- crates server desktop assets Cargo.toml)" ] || commit="$commit (with changes not yet committed)"
printf '%s\n' "$commit" > "$lic/SOURCE-COMMIT"
rm -f "$desktop/iso/test-key.pub"
if [ "${PHAI_TEST_KEY:-}" = 1 ]; then
	echo ">>> A TEST CD: SSH with this computer's key"
	cp "$KEY.pub" "$desktop/iso/test-key.pub"
	trap 'rm -f "$desktop/iso/test-key.pub"' EXIT
fi

started=
if [ "$BUILD_VM" = qemu ]; then
	if ! $SSH true 2> /dev/null; then
		echo ">>> Starting $VM"
		PHAI_BUILD_OFFLINE=${PHAI_OFFLINE:-} sh "$desktop/tools/qemu-build.sh" start
		started=1
	fi
elif ! "$VB" list runningvms | grep -q "\"$VM\""; then
	echo ">>> Starting $VM"
	"$VB" startvm "$VM" --type headless > /dev/null
	started=1
fi
tries=0
until $SSH true 2> /dev/null; do
	tries=$((tries + 1))
	[ $tries -lt 180 ] || die "$VM does not answer on SSH after 15 minutes"
	sleep 3
done

echo ">>> Sending the desktop's iso/ and build-iso.sh to $VM"
$SSH 'rm -rf /root/phai-desktop && mkdir -p /root/phai-desktop/iso'
tar -C "$desktop" --exclude=iso/out -cf - iso | $SSH 'tar -C /root/phai-desktop -xf -'
$SSH 'cat > /root/phai-desktop/iso/build-iso.sh' < "$root/server/iso/build-iso.sh"
# build-iso.sh checks for the phai program in overlay/usr/local/bin: it is there

mkdir -p "$desktop/out"
start=$(date +%s)
offline_env=
[ "${PHAI_OFFLINE:-}" = 1 ] && offline_env="PHAI_APKS=/var/cache/phai-iso/apks-desktop PHAI_APORTS=/var/cache/phai-iso/aports"
$SSH "$offline_env EDITION=desktop sh /root/phai-desktop/iso/build-iso.sh" 2>&1 | tee "$desktop/out/build.log"
[ "$(tail -n 1 "$desktop/out/build.log" | cut -c1-12)" = ">>> Done: /r" ] || die "the build failed: see desktop/out/build.log"
took=$(( $(date +%s) - start ))

name="phai-desktop-$version${stage:+-$stage}-x86_64"
# a TEST disc has a name of its own, as the Server's has: it never takes the place of the one for people
test_name=${test_build:+-test}
scp -i "$KEY" -P $PORT -o BatchMode=yes $OPTS "root@127.0.0.1:/root/phai-desktop/iso/out/$name.iso" "$desktop/out/$name$test_name.iso"
if [ -n "$started" ]; then
	echo ">>> Powering off $VM"
	if [ "$BUILD_VM" = qemu ]; then
		sh "$desktop/tools/qemu-build.sh" stop
	else
		$SSH poweroff || true
	fi
fi
rm -f "$desktop/iso/STAGE"
echo ">>> Done: $desktop/out/$name$test_name.iso ($(du -h "$desktop/out/$name$test_name.iso" | cut -f1), built in $((took / 60)) min $((took % 60)) s)"
