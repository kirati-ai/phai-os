# Phai's own programs from their own repositories, the same on both editions' CDs: ภาษาไผ่ (phs, with the source new
# sites are built on). Phai Desk, Phai Studio, Phai DB Studio, Phai SQL's server and Rust's compiler are on no CD since
# 2026-12-23 (docs/decisions.md): people take them from their own releases. A clone of phai-os alone has no phai-phs
# beside it (vendor/ has only the crates of it that Phai OS compiles): its CD is then built without phs, said here.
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

# what the CDs carried until 2026-12-23, left in the overlay by an earlier build: never on a CD again
for old in usr/local/bin/phai-sql-server usr/local/bin/phai-dbstudio usr/local/bin/phai-studio usr/local/bin/phai-desk \
	usr/local/bin/phai-desk-relay usr/local/bin/cargo usr/bin/phai-desk-agent opt/phai-studio usr/local/share/phai-crates \
	usr/share/applications/phai-studio.desktop usr/share/applications/phai-dbstudio.desktop usr/share/applications/phai-desk.desktop \
	usr/share/icons/hicolor/256x256/apps/phai-studio.png usr/share/icons/hicolor/256x256/apps/phai-dbstudio.png \
	usr/share/icons/hicolor/256x256/apps/phai-desk.png usr/share/licenses/phai-studio usr/share/licenses/phai-dbstudio \
	usr/share/licenses/phai-desk usr/share/licenses/phai-sql usr/share/phai/phai-sql.version usr/share/phai/phai-dbstudio.version \
	usr/share/phai/phai-studio.version usr/share/phai/phai-desk.version usr/share/phai/phai-desk-relay.version; do
	rm -rf "${overlay:?}/$old"
done

# ภาษาไผ่ · PHS (docs/decisions.md 2026-12-16): every PHS site on the CD is built by this same phs. Its source, with
# every crate it takes, is its release package's src/ (where its install.sh puts it): `phs new` works with no network
phs_dir=${PHAI_PHS:-$root/../phai-phs}
if [ ! -f "$phs_dir/Cargo.toml" ] || [ -f "$phs_dir/.phai-vendor-copy" ]; then
	echo ">>> phai-phs: no repository at $phs_dir: this CD has no phs (websites in PHP and plain files still work)"
	rm -rf "$overlay/usr/local/bin/phs" "$overlay/usr/local/share/phs" "$overlay/usr/share/licenses/phai-phs" "$versions/phai-phs.version" "$versions/phs.version"
else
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
fi
