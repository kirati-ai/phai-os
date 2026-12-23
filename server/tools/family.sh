# What Phai's own programs from their own repositories need of a CD's build, the same on both editions. No CD carries
# any of them since 2026-12-23 (docs/decisions.md): Phai Desk, Phai Studio, Phai DB Studio, Phai SQL's server, PHS and
# Rust's compiler are taken by people from their own releases, so a clone of phai-os alone builds the whole CD. Phai
# Browser will come this way (server/tools/iso-build.sh).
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

# what the CDs carried until 2026-12-23, left in the overlay by an earlier build: never on a CD again
for old in usr/local/bin/phai-sql-server usr/local/bin/phai-dbstudio usr/local/bin/phai-studio usr/local/bin/phai-desk \
	usr/local/bin/phai-desk-relay usr/local/bin/phs usr/local/bin/phai-win usr/local/bin/cargo usr/bin/phai-desk-agent opt/phai-studio usr/local/share/phai-crates usr/local/share/phs \
	usr/share/applications/phai-studio.desktop usr/share/applications/phai-dbstudio.desktop usr/share/applications/phai-desk.desktop \
	usr/share/icons/hicolor/256x256/apps/phai-studio.png usr/share/icons/hicolor/256x256/apps/phai-dbstudio.png \
	usr/share/icons/hicolor/256x256/apps/phai-desk.png usr/share/licenses/phai-studio usr/share/licenses/phai-dbstudio \
	usr/share/licenses/phai-desk usr/share/licenses/phai-sql usr/share/licenses/phai-phs usr/share/applications/phai-exe.desktop usr/share/phai/phai-sql.version usr/share/phai/phai-dbstudio.version \
	usr/share/phai/phai-studio.version usr/share/phai/phai-desk.version usr/share/phai/phai-desk-relay.version usr/share/phai/phai-phs.version usr/share/phai/phs.version; do
	rm -rf "${overlay:?}/$old"
done
