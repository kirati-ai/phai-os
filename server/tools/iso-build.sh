#!/bin/sh
# Builds the Phai Server ISO from Windows (Git Bash), in one command:
# builds phai for Alpine, sends iso/ to the Alpine-Phai VM, runs build-iso.sh
# there and brings the ISO back to server/out/.
#
#   server/tools/iso-build.sh                  # a CD to give away
#   PHAI_TEST_KEY=1 server/tools/iso-build.sh  # a test CD: this computer's key may
#                                              # log in as root (server/tools/iso-test.sh)
#   ARCH=aarch64 server/tools/iso-build.sh     # for 64-bit ARM boards (milestone ก9; UEFI only)
#   PHAI_STAGE=preview server/tools/iso-build.sh
#                                              # a stage's CD: phai-server-1.0.0-preview-x86_64.iso
#                                              # (preview, alpha, beta, rc; docs/decisions.md 2026-12-21)
#   PHAI_OFFLINE=1 server/tools/iso-build.sh   # with no network: Alpine's packages from the last CD's
#                                              # apks/ kept on the build machine (/var/cache/phai-iso/
#                                              # apks-server), the build machine started with its network
#                                              # closed (qemu-build.sh), so nothing can be fetched
#   PHAI_GPU=1 server/tools/iso-build.sh       # phai-display with the graphics card on a CD for people:
#                                              # not GPL-2.0-fit yet (NOTICE), so off unless a TEST CD
#
# The build machine is QEMU's copy of Alpine-Phai (desktop/tools/qemu-build.sh; the owner,
# 2026-12-05: "ต่อไปเราไม่ใช้ vm แล้ว เราจะใข้ qemu"); BUILD_VM=virtualbox uses Alpine-Phai itself.
# It is started if it is off, and powered off again afterwards.
set -eu

# server/ (iso/, out/) and the workspace root above it (Cargo.toml, target/)
server=$(cd "$(dirname "$0")/.." && pwd)
root=$(cd "$server/.." && pwd)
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

# The one version: [workspace.package] in Cargo.toml
version=$(sed -n '/^\[workspace.package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$root/Cargo.toml")
[ -n "$version" ] || die "no version in Cargo.toml"
test_build=
[ "${PHAI_TEST_KEY:-}" = 1 ] && test_build=1
echo ">>> Phai Server $version${test_build:+ (TEST build)}"

arch=${ARCH:-x86_64}
case "$arch" in x86_64 | aarch64) ;; *) die "ARCH is x86_64 or aarch64" ;; esac
echo ">>> The rules of clean (blueprint 2.8): phai-clean"
cargo run --offline --release -q --manifest-path "$root/Cargo.toml" -p phai-clean -- "$root" || {
	# a test CD (PHAI_TEST_KEY=1) only warns: it is for seeing work in progress, never given away
	# (the owner, 2026-12-12: "test เข้าใจไหม"); a CD for people stops here
	[ "${PHAI_TEST_KEY:-}" = 1 ] || die "a rule of clean does not hold (blueprint 2.8); see above"
	echo "!!! a rule of clean does not hold (see above): a TEST CD goes on, one for people would stop here"
}
echo ">>> Building phai and phaid for Alpine (musl, $arch)"
# phai-fuzz is a development tool, on no CD, and compiles the kernel's crates, which may be in the middle of a change
cargo build --offline --release --target "$arch-unknown-linux-musl" --manifest-path "$root/Cargo.toml" --workspace --exclude phai-fuzz
# สะพานไผ่ is set aside (the owner, 2026-12-14: "ตัดสะพานไผ่ ออกไป", "ยกเลิก แนวทางนี้ แต่ไม่ลบนะ"): no CD
# carries it; PHAI_SAPHAN=1 puts it back (x86_64 only, with ../phai-saphan beside this repository)
rm -f "$server/iso/overlay/usr/local/bin/saphan"
if [ "${PHAI_SAPHAN:-}" = 1 ] && [ "$arch" = x86_64 ] && [ -f "$root/../phai-saphan/Cargo.toml" ]; then
	cargo build --offline --release --target x86_64-unknown-linux-musl --manifest-path "$root/../phai-saphan/Cargo.toml" -p saphan || die "saphan was not built"
	cp "$root/../phai-saphan/target/x86_64-unknown-linux-musl/release/saphan" "$server/iso/overlay/usr/local/bin/saphan"
	chmod 0755 "$server/iso/overlay/usr/local/bin/saphan"
fi
for p in phai phaid phai-install phai-display phai-files phai-calc phai-view phai-help phai-font-manager phai-center phai-users phai-notes phai-win phai-ntp phai-update phai-cron phai-dhcp phai-wifi phai-dns phai-roles phai-web phai-fw phai-ssh phai-keys phai-smb phai-mail-server phai-vpn phai-print phai-init phai-rc phai-initramfs phai-splash phai-luks phai-sound phai-music phai-player phai-bluetooth; do
	cp "$root/target/$arch-unknown-linux-musl/release/$p" "$server/iso/overlay/usr/local/bin/$p"
done
# What the Desktop has, the Server has too, as far as it fits a server (the owner, 2026-12-19: "ใน desktop
# มีอะไร server ก็ต้องมีด้วย เท่าที่ควรจะเป็น"): others' programs in Phai's look, what opens each file, Bluetooth's
# service and the fonts. The Desktop's own files, copied at each build, so the two never drift apart
for p in etc/profile.d/phai-look.sh etc/skel etc/xdg etc/fonts etc/firefox usr/share/applications etc/init.d/phai-bluetooth; do
	rm -rf "$server/iso/overlay/$p"
	mkdir -p "$(dirname "$server/iso/overlay/$p")"
	cp -R "$root/desktop/iso/overlay/$p" "$server/iso/overlay/$p"
done
# รีโมทไผ่'s console is on this disc too since 2026-12-21 (family.sh puts it and its menu entry in, below)
fonts="$server/iso/overlay/usr/share/fonts"
rm -rf "$fonts"
mkdir -p "$fonts"
cp -R "$root/assets/fonts/google-thai" "$fonts/google-thai"
cp -R "$root/assets/fonts/office" "$fonts/office"
cp -R "$root/assets/fonts/gpl/th-sarabun-psk" "$fonts/th-sarabun-psk"
rm -f "$fonts"/*/SHA256SUMS "$fonts"/google-thai/*/METADATA.pb
# เสียงของระบบ (phai-sound's chime.rs; the startup and shutdown are the ระนาดเอก the owner chose, 2026-12-21):
# made here from their recipe, by phai-sound built for this computer, never kept in git
rm -rf "$server/iso/overlay/usr/share/sounds/phai"
cargo run --offline --release -q --manifest-path "$root/Cargo.toml" -p phai-sound -- make "$server/iso/overlay/usr/share/sounds/phai" >/dev/null || die "the system sounds were not made"
# phai-display with the graphics card on x86_64 (the login page's grove; the owner, 2026-12-11),
# linked against Alpine's musl to load Mesa's Vulkan; ARM's stays static, drawn by the processor
# A CD for people leaves the card's feature off (NOTICE, "Not yet fit for GPL-2.0": wgpu's naga takes
# codespan-reporting and spirv, Apache-2.0 only): phai-display then draws with the processor alone
if [ "$arch" = x86_64 ] && { [ -n "$test_build" ] || [ "${PHAI_GPU:-}" = 1 ]; }; then
	display=$(sh "$root/desktop/tools/display-gpu.sh") || die "phai-display with the graphics card did not build"
	cp "$display" "$server/iso/overlay/usr/local/bin/phai-display"
else
	echo ">>> phai-display draws with the processor (no gpu feature: GPL-2.0, NOTICE)"
fi
# Phai's own programs from their own repositories, the same on both editions
overlay="$server/iso/overlay"
. "$server/tools/family.sh"
# ศูนย์รีโมทไผ่ · Phai Desk Centre (docs/decisions.md 2026-12-21): Phai Desk's relay from phai-desk's relay-rs (its own Cargo
# project, read as family.sh reads the rest), the Server's role `desk`, run by phaid as the user phai-desk
# (etc/phai/services/phai-desk-relay); its licence is phai-desk's, put beside it by family.sh
checked phai-desk-relay "$desk" "${PHAI_DESK_DIRTY:-}" "$desk/relay-rs/Cargo.toml"
musl_build "$desk/relay-rs/Cargo.toml" "$root/target/phai-desk-relay" --bin phai-desk-relay || die "phai-desk-relay was not built"
cp "$root/target/phai-desk-relay/$arch-unknown-linux-musl/release/phai-desk-relay" "$overlay/usr/local/bin/phai-desk-relay"
chmod 0755 "$overlay/usr/local/bin/phai-desk-relay"
stamp phai-desk-relay
# เบราว์เซอร์ไผ่ · Phai Browser (decision 50: in the Server's dock) waits for its Linux build (the owner, 2026-12-17:
# "ทำ phai จะรันได้ 2 os แต่ยังไม่ใช่ตอนนี้ รอ phai studio แก้อยู่"); until then a CD takes one only when asked:
#   PHAI_BROWSER_BIN=FILE    phai-browser's Linux program, built by phai-browser's own tools (PHAI_BROWSER: its folder)
# Without it the CD has none, said here, and the dock leaves it out (shell.rs `present`).
rm -f "$server/iso/overlay/usr/local/bin/phai-browser" "$versions/phai-browser.version"
if [ -n "${PHAI_BROWSER_BIN:-}" ]; then
	br=${PHAI_BROWSER:-$root/../phai-browser}
	checked phai-browser "$br" "${PHAI_BROWSER_DIRTY:-}" "$br/crates/phai-browser/Cargo.toml"
	[ -f "$PHAI_BROWSER_BIN" ] || die "no Phai Browser at $PHAI_BROWSER_BIN"
	head -c 4 "$PHAI_BROWSER_BIN" | grep -q "ELF" || die "$PHAI_BROWSER_BIN is not a Linux program"
	cp "$PHAI_BROWSER_BIN" "$server/iso/overlay/usr/local/bin/phai-browser"
	chmod 0755 "$server/iso/overlay/usr/local/bin/phai-browser"
	stamp phai-browser
else
	echo ">>> phai-browser: waits for its Linux build and Phai Studio's Linux work (PHAI_BROWSER_BIN takes one): this CD has none"
fi
# the update keys a machine trusts (docs/update-format.md 3, docs/security.md rule 10): a CD for people only the
# release key (server/keys/phai-release.pub; its secret is kept off this computer), a TEST CD the developer's too
# (the owner, 2026-12-15: "ทำกุญแจออกรุ่น"); made fresh each build, never kept in the overlay in git
rm -rf "$server/iso/overlay/etc/phai/update-keys"
mkdir -p "$server/iso/overlay/etc/phai/update-keys"
[ -s "$root/server/keys/phai-release.pub" ] || die "no release key at server/keys/phai-release.pub"
cp "$root/server/keys/phai-release.pub" "$server/iso/overlay/etc/phai/update-keys/phai-release.pub"
[ "${PHAI_TEST_KEY:-}" = 1 ] && cp "$root/server/keys/phai-dev.pub" "$server/iso/overlay/etc/phai/update-keys/phai-dev.pub"
printf '%s\n' "$version" > "$server/iso/VERSION"
# the stage (docs/decisions.md 2026-12-21: Preview before Alpha), beside VERSION
stage=${PHAI_STAGE:-}
case "$stage" in "" | preview | alpha | beta | rc) ;; *) die "PHAI_STAGE is preview, alpha, beta or rc" ;; esac
rm -f "$server/iso/STAGE"
[ -n "$stage" ] && printf '%s\n' "$stage" > "$server/iso/STAGE"
# Phai OS's licence (GPL-2.0-only), its NOTICE, the written offer for the source (GPL-2.0 section 3) and the commit the
# CD is built from, made fresh each build
lic="$server/iso/overlay/usr/share/licenses/phai-os"
rm -rf "$lic"
mkdir -p "$lic"
cp "$root/LICENSE" "$root/NOTICE" "$lic/"
cp "$root/docs/source-offer.txt" "$lic/SOURCE-OFFER.txt"
commit=$(git -C "$root" rev-parse HEAD)
[ -z "$(git -C "$root" status --porcelain --untracked-files=no -- crates server desktop assets Cargo.toml)" ] || commit="$commit (with changes not yet committed)"
printf '%s\n' "$commit" > "$lic/SOURCE-COMMIT"
rm -f "$server/iso/test-key.pub"
[ -n "$test_build" ] && cp "$KEY.pub" "$server/iso/test-key.pub"

started=
if [ "$BUILD_VM" = qemu ]; then
	if ! $SSH true 2> /dev/null; then
		echo ">>> Starting $VM"
		PHAI_BUILD_OFFLINE=${PHAI_OFFLINE:-} sh "$root/desktop/tools/qemu-build.sh" start
		started=1
	fi
elif ! "$VB" list runningvms | grep -q "\"$VM\""; then
	echo ">>> Starting $VM"
	"$VB" startvm "$VM" --type headless > /dev/null
	started=1
fi
# Alpine-Phai has twice taken over 5 minutes to boot (2026-12-02): wait up to 15
tries=0
until $SSH true 2> /dev/null; do
	tries=$((tries + 1))
	[ $tries -lt 180 ] || die "$VM does not answer on SSH after 15 minutes"
	sleep 3
done

echo ">>> Sending iso/ to $VM"
$SSH 'rm -rf /root/phai-server && mkdir -p /root/phai-server'
tar -C "$server" --exclude=iso/out -cf - iso | $SSH 'tar -C /root/phai-server -xf -'

mkdir -p "$server/out"
start=$(date +%s)
offline_env=
[ "${PHAI_OFFLINE:-}" = 1 ] && offline_env="PHAI_APKS=/var/cache/phai-iso/apks-server PHAI_APORTS=/var/cache/phai-iso/aports"
$SSH "$offline_env ARCH=$arch sh /root/phai-server/iso/build-iso.sh" 2>&1 | tee "$server/out/build.log"
[ "$(tail -n 1 "$server/out/build.log" | cut -c1-12)" = ">>> Done: /r" ] || die "the build failed: see server/out/build.log"
took=$(( $(date +%s) - start ))

name="phai-server-$version${stage:+-$stage}-$arch"
dest="$server/out/$name${test_build:+-test}.iso"
scp -i "$KEY" -P $PORT -o BatchMode=yes $OPTS "root@127.0.0.1:/root/phai-server/iso/out/$name.iso" "$dest"
rm -f "$server/iso/test-key.pub" "$server/iso/STAGE"

if [ -n "$started" ]; then
	echo ">>> Powering off $VM"
	if [ "$BUILD_VM" = qemu ]; then
		sh "$root/desktop/tools/qemu-build.sh" stop
	else
		$SSH poweroff || true
	fi
fi
echo ">>> Done: $dest ($(du -h "$dest" | cut -f1), built in $((took / 60)) min $((took % 60)) s)"
