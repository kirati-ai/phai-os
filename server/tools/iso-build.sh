#!/bin/sh
# Builds the Phai Server ISO from Windows (Git Bash), in one command:
# builds phai for Alpine, sends iso/ to the Alpine-Phai VM, runs build-iso.sh
# there and brings the ISO back to server/out/.
#
#   server/tools/iso-build.sh                  # a CD to give away
#   PHAI_TEST_KEY=1 server/tools/iso-build.sh  # a test CD: this computer's key may
#                                              # log in as root (server/tools/iso-test.sh)
#   ARCH=aarch64 server/tools/iso-build.sh     # for 64-bit ARM boards (milestone ก9; UEFI only)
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
cargo build --offline --release --target "$arch-unknown-linux-musl" --manifest-path "$root/Cargo.toml"
# สะพานไผ่ is set aside (the owner, 2026-12-14: "ตัดสะพานไผ่ ออกไป", "ยกเลิก แนวทางนี้ แต่ไม่ลบนะ"): no CD
# carries it; PHAI_SAPHAN=1 puts it back (x86_64 only, with ../phai-saphan beside this repository)
rm -f "$server/iso/overlay/usr/local/bin/saphan"
if [ "${PHAI_SAPHAN:-}" = 1 ] && [ "$arch" = x86_64 ] && [ -f "$root/../phai-saphan/Cargo.toml" ]; then
	cargo build --offline --release --target x86_64-unknown-linux-musl --manifest-path "$root/../phai-saphan/Cargo.toml" -p saphan || die "saphan was not built"
	cp "$root/../phai-saphan/target/x86_64-unknown-linux-musl/release/saphan" "$server/iso/overlay/usr/local/bin/saphan"
	chmod 0755 "$server/iso/overlay/usr/local/bin/saphan"
fi
for p in phai phaid phai-install phai-display phai-files phai-calc phai-view phai-help phai-font-manager phai-center phai-users phai-notes phai-win phai-ntp phai-cron phai-dhcp phai-wifi phai-dns phai-roles phai-web phai-fw phai-ssh phai-keys phai-smb phai-mail-server phai-vpn phai-print phai-init phai-rc phai-initramfs phai-splash phai-luks phai-sound phai-music phai-player phai-bluetooth; do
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
fonts="$server/iso/overlay/usr/share/fonts"
rm -rf "$fonts"
mkdir -p "$fonts"
cp -R "$root/assets/fonts/google-thai" "$fonts/google-thai"
cp -R "$root/assets/fonts/office" "$fonts/office"
cp -R "$root/assets/fonts/gpl/th-sarabun-psk" "$fonts/th-sarabun-psk"
rm -f "$fonts"/*/SHA256SUMS "$fonts"/google-thai/*/METADATA.pb
# เสียงของระบบ (phai-sound's chime.rs; the owner chose ลมผ่านป่าไผ่ with the strong bass, 2026-12-13):
# made here from their recipe, by phai-sound built for this computer, never kept in git
rm -rf "$server/iso/overlay/usr/share/sounds/phai"
cargo run --offline --release -q --manifest-path "$root/Cargo.toml" -p phai-sound -- make "$server/iso/overlay/usr/share/sounds/phai" >/dev/null || die "the system sounds were not made"
# phai-display with the graphics card on x86_64 (the login page's grove; the owner, 2026-12-11),
# linked against Alpine's musl to load Mesa's Vulkan; ARM's stays static, drawn by the processor
if [ "$arch" = x86_64 ]; then
	display=$(sh "$root/desktop/tools/display-gpu.sh") || die "phai-display with the graphics card did not build"
	cp "$display" "$server/iso/overlay/usr/local/bin/phai-display"
fi
# Phai's own programs from their own repositories (only read, built into phai-os's target folder), each version
# checked every build (the owner, 2026-12-16: "ต้อง import แบบ เช็คเวอร์ชั่นตลอด นะ เพราะจะมีเวอร์ชั่นใหม่ตลอด";
# 2026-12-17: phai-phs, phai-sql, phai-dbstudio "แบบเช็ค version", "และ phai-browser ด้วย"): always the repository's
# newest commit, never its uncommitted changes (PHAI_<NAME>_DIRTY=1 for a TEST CD only); its version and commit written
# on the CD (/usr/share/phai/NAME.version, read by `phai versions`) and said beside the last CD's.
versions="$server/iso/overlay/usr/share/phai"
mkdir -p "$versions"
musl_build() { # MANIFEST TARGET_DIR ARGS...: a static Linux build with Rust's own linker
	m=$1 t=$2; shift 2
	CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
		cargo build --offline --release --target "$arch-unknown-linux-musl" --manifest-path "$m" --target-dir "$t" "$@"
}
checked() { # NAME DIR DIRTY_VALUE [CARGO_TOML]: sets repo_ver and repo_commit, or stops the build; the version is
	# CARGO_TOML's (DIR/Cargo.toml when not given): its [workspace.package] version, else its [package] one
	name=$1 dir=$2 dirty_ok=$3 manifest=${4:-$2/Cargo.toml}
	[ -f "$dir/Cargo.toml" ] || die "no $name at $dir"
	repo_ver=$(sed -n '/^\[workspace.package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$manifest" | head -1)
	[ -n "$repo_ver" ] || repo_ver=$(sed -n '/^\[package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$manifest" | head -1)
	[ -n "$repo_ver" ] || die "no version in $manifest"
	repo_commit=$(git -C "$dir" rev-parse --short=12 HEAD) || die "$name at $dir is not a git repository"
	if [ -n "$(git -C "$dir" status --porcelain --untracked-files=no)" ]; then
		[ "$dirty_ok" = 1 ] && [ -n "$test_build" ] || die "$name has uncommitted changes: a CD carries only what is committed (PHAI_$(echo "$name" | tr 'a-z-' 'A-Z_' | sed 's/^PHAI_//')_DIRTY=1 with a TEST build to try them)"
		repo_commit="$repo_commit+changes"
	fi
	was=$(cat "$versions/$name.version" 2>/dev/null || echo "none")
	echo ">>> $name $repo_ver ($repo_commit) from $dir; the last CD's: $was"
}
stamp() { # NAME: the version file, once the program is in the overlay
	printf '%s %s %s\n' "$1" "$repo_ver" "$repo_commit" > "$versions/$1.version"
}
# the database role (decision 50, role 4; docs/sql.md): phai-sql's own server
# PHAI_SQL_KEEP=1: the phai-sql-server already in the overlay (from the last build) goes on the CD as it is,
# not built again (the owner, 2026-12-13, for a CD to boot on a friend's machine: "ไม่เอา ฐานข้อมูล")
if [ "${PHAI_SQL_KEEP:-}" = 1 ] && [ -f "$server/iso/overlay/usr/local/bin/phai-sql-server" ]; then
	echo ">>> phai-sql-server kept from the last build (PHAI_SQL_KEEP=1): $(cat "$versions/phai-sql.version" 2>/dev/null || echo "version not known")"
else
	sql=${PHAI_SQL:-$root/../phai-sql}
	checked phai-sql "$sql" "${PHAI_SQL_DIRTY:-}"
	musl_build "$sql/Cargo.toml" "$root/target/phai-sql" --bin phai-sql-server || die "phai-sql-server was not built"
	cp "$root/target/phai-sql/$arch-unknown-linux-musl/release/phai-sql-server" "$server/iso/overlay/usr/local/bin/phai-sql-server"
	stamp phai-sql
fi
# ภาษาไผ่ · PHS (docs/decisions.md 2026-12-16): every PHS site on the CD is built by this same phs
phs_dir=${PHAI_PHS:-$root/../phai-phs}
checked phai-phs "$phs_dir" "${PHAI_PHS_DIRTY:-}"
musl_build "$phs_dir/Cargo.toml" "$root/target/phai-phs" -p phs-cli --bin phs || die "phs was not built"
cp "$root/target/phai-phs/$arch-unknown-linux-musl/release/phs" "$server/iso/overlay/usr/local/bin/phs"
chmod 0755 "$server/iso/overlay/usr/local/bin/phs"
stamp phai-phs
rm -f "$versions/phs.version"
# Phai's programs with windows on the Server's desktop: สตูดิโอฐานข้อมูลไผ่ · Phai DB Studio and เบราว์เซอร์ไผ่ · Phai
# Browser (decision 50: the browser in the Server's dock). Each will run on both systems, Windows and Linux, from one
# source, but not yet: they wait for Phai Studio's Linux work (the owner, 2026-12-17: "ทำ phai จะรันได้ 2 os แต่ยังไม่ใช่
# ตอนนี้ รอ phai studio แก้อยู่"). Until then a CD takes one only when asked, its version checked as the others':
#   PHAI_DBSTUDIO_BUILD=1    phai-dbstudio built here from its repository (PHAI_DBSTUDIO: its folder)
#   PHAI_BROWSER_BIN=FILE    phai-browser's Linux program, built by phai-browser's own tools (PHAI_BROWSER: its folder)
# Without one, the CD has no such program, said here, and the dock leaves it out (shell.rs `present`).
rm -f "$server/iso/overlay/usr/local/bin/phai-dbstudio" "$versions/phai-dbstudio.version" \
	"$server/iso/overlay/usr/local/bin/phai-browser" "$versions/phai-browser.version"
if [ "${PHAI_DBSTUDIO_BUILD:-}" = 1 ]; then
	dbs=${PHAI_DBSTUDIO:-$root/../phai-database-studio}
	checked phai-dbstudio "$dbs" "${PHAI_DBSTUDIO_DIRTY:-}"
	musl_build "$dbs/Cargo.toml" "$root/target/phai-dbstudio" --bin phai-dbstudio || die "phai-dbstudio was not built"
	cp "$root/target/phai-dbstudio/$arch-unknown-linux-musl/release/phai-dbstudio" "$server/iso/overlay/usr/local/bin/phai-dbstudio"
	chmod 0755 "$server/iso/overlay/usr/local/bin/phai-dbstudio"
	stamp phai-dbstudio
else
	echo ">>> phai-dbstudio: waits for Phai Studio's Linux work (PHAI_DBSTUDIO_BUILD=1 takes it): this CD has none"
fi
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
rm -f "$server/iso/test-key.pub"
[ -n "$test_build" ] && cp "$KEY.pub" "$server/iso/test-key.pub"

started=
if [ "$BUILD_VM" = qemu ]; then
	if ! $SSH true 2> /dev/null; then
		echo ">>> Starting $VM"
		sh "$root/desktop/tools/qemu-build.sh" start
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
$SSH "ARCH=$arch sh /root/phai-server/iso/build-iso.sh" 2>&1 | tee "$server/out/build.log"
[ "$(tail -n 1 "$server/out/build.log" | cut -c1-12)" = ">>> Done: /r" ] || die "the build failed: see server/out/build.log"
took=$(( $(date +%s) - start ))

name="phai-server-$version-$arch"
dest="$server/out/$name${test_build:+-test}.iso"
scp -i "$KEY" -P $PORT -o BatchMode=yes $OPTS "root@127.0.0.1:/root/phai-server/iso/out/$name.iso" "$dest"
rm -f "$server/iso/test-key.pub"

if [ -n "$started" ]; then
	echo ">>> Powering off $VM"
	if [ "$BUILD_VM" = qemu ]; then
		sh "$root/desktop/tools/qemu-build.sh" stop
	else
		$SSH poweroff || true
	fi
fi
echo ">>> Done: $dest ($(du -h "$dest" | cut -f1), built in $((took / 60)) min $((took % 60)) s)"
