# Phai's own programs from their own repositories, the same on both editions' CDs (the owner, 2026-12-19: "ใน
# desktop จะต้องมี studio และ sql ติดไปด้วยเลย", "ใน server จะต้องมี studio, sql, phs ไปด้วยเลย", "phs ลงทั้งคู่เลย"):
# ฐานข้อมูลไผ่ (phai-sql-server), ภาษาไผ่ (phs, with the source new sites are built on), สตูดิโอฐานข้อมูลไผ่
# (phai-dbstudio), สตูดิโอไผ่ (phai-studio, the released package) and รีโมทไผ่'s console (phai-desk; 2026-12-21: "ใส่ให้เลยทั้ง
# server และ desktop"). Rust itself, which Studio and phs build with, is
# Alpine's package (roles/common.list).
#
# Read (`.`) by server/tools/iso-build.sh and desktop/tools/iso-build.sh, which set first:
#   root      phai-os's folder        overlay     the edition's iso/overlay
#   arch      x86_64 or aarch64       test_build  1 for a TEST CD, else empty
#   die       says why and stops
#
# The repositories are only read, built into phai-os's target folder, each version checked every build (the owner,
# 2026-12-16: "ต้อง import แบบ เช็คเวอร์ชั่นตลอด นะ เพราะจะมีเวอร์ชั่นใหม่ตลอด"; 2026-12-17: phai-phs, phai-sql,
# phai-dbstudio "แบบเช็ค version"): always the repository's newest commit, never its uncommitted changes
# (PHAI_<NAME>_DIRTY=1 for a TEST CD only); its version and commit written on the CD (/usr/share/phai/NAME.version,
# read by `phai versions`) and said beside the last CD's.
versions="$overlay/usr/share/phai"
mkdir -p "$versions" "$overlay/usr/local/bin" "$overlay/usr/share/applications"
musl_build() { # MANIFEST TARGET_DIR ARGS...: a static Linux build with Rust's own linker
	m=$1 t=$2; shift 2
	# the repository's Cargo.lock stays as it is committed: a lock behind its neighbours' crates is brought up to
	# date by cargo for this build alone
	lock=$(dirname "$m")/Cargo.lock
	mkdir -p "$t"
	cp "$lock" "$t/Cargo.lock.was"
	built=0
	CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
		cargo build --offline --release --target "$arch-unknown-linux-musl" --manifest-path "$m" --target-dir "$t" "$@" || built=$?
	cmp -s "$t/Cargo.lock.was" "$lock" || cp "$t/Cargo.lock.was" "$lock"
	return $built
}
checked() { # NAME DIR DIRTY_VALUE [CARGO_TOML]: sets repo_ver and repo_commit, or stops the build; the version is
	# CARGO_TOML's (DIR/Cargo.toml when not given): its [workspace.package] version, else its [package] one
	name=$1 dir=$2 dirty_ok=$3 manifest=${4:-$2/Cargo.toml}
	[ -f "$dir/Cargo.toml" ] || die "no $name at $dir"
	repo_ver=$(sed -n '/^\[workspace.package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$manifest" | head -1)
	[ -n "$repo_ver" ] || repo_ver=$(sed -n '/^\[package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$manifest" | head -1)
	[ -n "$repo_ver" ] || die "no version in $manifest"
	repo_commit=$(git -C "$dir" rev-parse --short=12 HEAD) || die "$name at $dir is not a git repository"
	# examples/ is never built onto a CD (each program is built by --bin or -p alone): a change there is not the CD's
	# (phai-phs's examples/raan-phai/Cargo.lock, another session's, stopped the Preview build on 2026-12-21)
	if [ -n "$(git -C "$dir" status --porcelain --untracked-files=no -- . ':(exclude)examples')" ]; then
		[ "$dirty_ok" = 1 ] && [ -n "$test_build" ] || die "$name has uncommitted changes: a CD carries only what is committed (PHAI_$(echo "$name" | tr 'a-z-' 'A-Z_' | sed 's/^PHAI_//')_DIRTY=1 with a TEST build to try them)"
		repo_commit="$repo_commit+changes"
	fi
	was=$(cat "$versions/$name.version" 2>/dev/null || echo "none")
	echo ">>> $name $repo_ver ($repo_commit) from $dir; the last CD's: $was"
}
stamp() { # NAME: the version file, once the program is in the overlay
	printf '%s %s %s\n' "$1" "$repo_ver" "$repo_commit" > "$versions/$1.version"
}
licence() { # NAME DIR: the program's LICENSE and NOTICE beside it on the CD (/usr/share/licenses/NAME), as its licence asks
	rm -rf "$overlay/usr/share/licenses/$1"
	mkdir -p "$overlay/usr/share/licenses/$1"
	for f in LICENSE NOTICE; do
		[ -f "$2/$f" ] && cp "$2/$f" "$overlay/usr/share/licenses/$1/"
	done
	[ -f "$overlay/usr/share/licenses/$1/LICENSE" ] || die "$1 has no LICENSE at $2"
}
unpacked() { # FILE.tar.gz DIR: its one folder's contents as DIR, whole or not at all
	rm -rf "$2.part" "$2"
	mkdir -p "$2.part"
	tar -xzf "$1" -C "$2.part" --strip-components=1 || die "cannot unpack $1"
	mv "$2.part" "$2"
}

# the database (decision 50, role 4; docs/sql.md): a role on the Server; on the Desktop the program is there and
# nothing starts it (closed by default)
# PHAI_SQL_KEEP=1: the phai-sql-server already in the overlay (from the last build) goes on the CD as it is,
# not built again (the owner, 2026-12-13, for a CD to boot on a friend's machine: "ไม่เอา ฐานข้อมูล")
if [ "${PHAI_SQL_KEEP:-}" = 1 ] && [ -f "$overlay/usr/local/bin/phai-sql-server" ]; then
	echo ">>> phai-sql-server kept from the last build (PHAI_SQL_KEEP=1): $(cat "$versions/phai-sql.version" 2>/dev/null || echo "version not known")"
else
	sql=${PHAI_SQL:-$root/../phai-sql}
	checked phai-sql "$sql" "${PHAI_SQL_DIRTY:-}"
	musl_build "$sql/Cargo.toml" "$root/target/phai-sql" --bin phai-sql-server || die "phai-sql-server was not built"
	cp "$root/target/phai-sql/$arch-unknown-linux-musl/release/phai-sql-server" "$overlay/usr/local/bin/phai-sql-server"
	stamp phai-sql
	licence phai-sql "$sql"
fi

# ภาษาไผ่ · PHS (docs/decisions.md 2026-12-16): every PHS site on the CD is built by this same phs. Its source, with
# every crate it takes, is its release package's src/ (where its install.sh puts it): `phs new` works with no network
phs_dir=${PHAI_PHS:-$root/../phai-phs}
checked phai-phs "$phs_dir" "${PHAI_PHS_DIRTY:-}"
musl_build "$phs_dir/Cargo.toml" "$root/target/phai-phs" -p phs-cli --bin phs || die "phs was not built"
cp "$root/target/phai-phs/$arch-unknown-linux-musl/release/phs" "$overlay/usr/local/bin/phs"
stamp phai-phs
licence phai-phs "$phs_dir"
rm -f "$versions/phs.version"
phs_package="$phs_dir/out/package/phs-$repo_ver-linux-$arch.tar.gz"
[ -f "$phs_package" ] || die "no $phs_package (phai-phs's tools/package.sh makes it): phs new needs its src/"
unpacked "$phs_package" "$root/target/phai-phs/package"
[ -f "$root/target/phai-phs/package/src/crates/phs/Cargo.toml" ] || die "$phs_package has no src/"
rm -rf "$overlay/usr/local/share/phs"
mkdir -p "$overlay/usr/local/share/phs"
cp -R "$root/target/phai-phs/package/src" "$overlay/usr/local/share/phs/src"

# สตูดิโอฐานข้อมูลไผ่ · Phai DB Studio (PHAI_DBSTUDIO: its folder); its icon is phai-sql's brand
dbs=${PHAI_DBSTUDIO:-$root/../phai-database-studio}
icons="$overlay/usr/share/icons/hicolor/256x256/apps"
mkdir -p "$icons"
checked phai-dbstudio "$dbs" "${PHAI_DBSTUDIO_DIRTY:-}"
musl_build "$dbs/Cargo.toml" "$root/target/phai-dbstudio" --bin phai-dbstudio || die "phai-dbstudio was not built"
cp "$root/target/phai-dbstudio/$arch-unknown-linux-musl/release/phai-dbstudio" "$overlay/usr/local/bin/phai-dbstudio"
cp "${PHAI_SQL:-$root/../phai-sql}/docs/brand/phai-dbstudio-icon.png" "$icons/phai-dbstudio.png"
stamp phai-dbstudio
licence phai-dbstudio "$dbs"

# สตูดิโอไผ่ · Phai Studio (PHAI_STUDIO: its folder): the released package of the version its Cargo.toml says, laid out
# as its install.sh lays it for root, so a newer package's install.sh goes over it in place
studio=${PHAI_STUDIO:-$root/../phai-studio}
repo_ver=$(sed -n '/^\[workspace.package\]/,/^\[/ s/^version *= *"\(.*\)"/\1/p' "$studio/Cargo.toml" | head -1)
studio_package="$studio/dist/phai-studio-$repo_ver-linux-$arch.tar.gz"
[ -n "$repo_ver" ] && [ -f "$studio_package" ] || die "no released Phai Studio at $studio_package"
repo_commit=released
# PHAI_STUDIO_SOURCE=1, for a TEST CD only: Studio's newest commit built and packed as its release is (its own
# make_linux_package), apart from its dist/; a CD for people carries what Studio released
if [ "${PHAI_STUDIO_SOURCE:-}" = 1 ]; then
	[ -n "$test_build" ] || die "PHAI_STUDIO_SOURCE=1 is for a TEST CD: one for people takes Phai Studio's release"
	checked phai-studio "$studio" "${PHAI_STUDIO_DIRTY:-}"
	musl_build "$studio/Cargo.toml" "$root/target/phai-studio" -p phai-studio || die "phai-studio was not built"
	mkdir -p "$root/target/phai-studio/package"
	(cd "$studio/apps/setup" && PHAI_STUDIO_BIN="$(cygpath -m "$root/target/phai-studio/$arch-unknown-linux-musl/release/phai-studio")" \
		PHAI_PACK_OUT="$(cygpath -m "$root/target/phai-studio/package")" CARGO_TARGET_DIR="$(cygpath -m "$root/target/phai-studio-pack")" \
		cargo run --offline -q --example make_linux_package -- "$arch") || die "phai-studio was not packed"
	studio_package="$root/target/phai-studio/package/phai-studio-$repo_ver-linux-$arch.tar.gz"
fi
echo ">>> phai-studio $repo_ver ($repo_commit package); the last CD's: $(cat "$versions/phai-studio.version" 2>/dev/null || echo "none")"
mkdir -p "$overlay/opt"
unpacked "$studio_package" "$overlay/opt/phai-studio"
mv "$overlay/opt/phai-studio/phai-studio.png" "$icons/phai-studio.png"
sed -e 's|^Exec=.*|Exec=/usr/local/bin/phai-studio %F|' "$overlay/opt/phai-studio/phai-studio.desktop" > "$overlay/usr/share/applications/phai-studio.desktop"
rm -f "$overlay/opt/phai-studio/phai-studio.desktop"
printf '%s\n' '#!/bin/sh' '# Phai Studio launcher, written by install.sh' "exec '/opt/phai-studio/phai-studio' \"\$@\"" > "$overlay/usr/local/bin/phai-studio"
stamp phai-studio
licence phai-studio "$studio"

# รีโมทไผ่ · Phai Desk (PHAI_DESK: its folder), the technician's side: sees and controls another computer by its ID and
# password, connects out only when Connect is pressed, listens on nothing. On both editions (docs/decisions.md 2026-12-21:
# "ใส่ให้เลยทั้ง server และ desktop"; the Desktop's alone from 2026-12-19). Built here, as Phai DB Studio is, so it has
# today's look; the names are its linux/pack/build.sh's. The Server's relay (ศูนย์รีโมทไผ่) is server/tools/iso-build.sh's.
desk=${PHAI_DESK:-$root/../phai-desk}
checked phai-desk "$desk" "${PHAI_DESK_DIRTY:-}" "$desk/linux/Cargo.toml"
musl_build "$desk/linux/Cargo.toml" "$root/target/phai-desk" -p phai-desk-linux -p phai-desk-linux-host --bin phai-desk --bin phai-desk-agent || die "phai-desk was not built"
cp "$root/target/phai-desk/$arch-unknown-linux-musl/release/phai-desk" "$overlay/usr/local/bin/phai-desk"
# its agent (phai-desk a997fbd, linux/host): this machine's ID and password beside Connect, sharing the screen only when
# the person turns ให้คนอื่นเข้ามาช่วยเครื่องนี้ได้ on; phai-display starts it at sign-in and lets only this exact file,
# root's, use its share socket (docs/share.md), so it goes in /usr/bin and nowhere else
mkdir -p "$overlay/usr/bin"
cp "$root/target/phai-desk/$arch-unknown-linux-musl/release/phai-desk-agent" "$overlay/usr/bin/phai-desk-agent"
chmod 0755 "$overlay/usr/bin/phai-desk-agent"
cp "$desk/linux/pack/phai-desk.desktop" "$overlay/usr/share/applications/phai-desk.desktop"
cp "$desk/linux/pack/phai-desk.png" "$icons/phai-desk.png"
licence phai-desk "$desk"
stamp phai-desk

# the outside crates Studio's and PHS's libraries take, so a new program or site builds with no network, and the
# cargo that gives them (until 2026-12-19 the CDs had the libraries alone: neither built anything without the net)
${PYTHON:-python} "$(cygpath -m "$root/server/tools/crates-offline.py")" "$(cygpath -m "$overlay")" "$(cygpath -m "$root/target/phai-crates")" \
	"$(cygpath -m "$studio/Cargo.lock")" "$(cygpath -m "$phs_dir/crates/phs-db/Cargo.lock")" || die "the crates to build with offline were not put together"
cp "$root/server/tools/cargo-offline.sh" "$overlay/usr/local/bin/cargo"
