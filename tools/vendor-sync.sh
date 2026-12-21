#!/bin/sh
# tools/vendor-sync.sh: copies into vendor/ the crates of Phai's other repositories that Phai OS builds with, so a
# fresh clone of phai-os alone compiles (the owner, 2026-12-21: "ทำเลย ให้คนที่ fork ไป compile ผ่าน").
#
#   sh tools/vendor-sync.sh           copy again from the mother repositories (their committed HEAD), write vendor/SOURCES
#   sh tools/vendor-sync.sh --check   exit 1 when a mother repository's HEAD holds another version of a crate copied
#                                     here (vendor/TREES, git's tree ids: a second), or when a manifest of phai-os or of
#                                     vendor/ reaches a crate that is neither in phai-os nor in vendor/
#   sh tools/vendor-sync.sh --check-full   the same, and vendor/ copied again into a scratch folder and compared file
#                                     by file (catches a hand edit here; about a minute on Windows)
#
# The mother repositories are the source of truth (Phai Studio is the eldest): vendor/ is never edited by hand; change
# the mother, commit there, run this again, commit vendor/ here. They are found beside phai-os (as on the owner's
# machine, D:\Project.Rust), or where PHAI_STUDIO, PHAI_PHS, PHAI_SQL say. Without them (a fork) there is nothing to
# copy from and the script says so: a fork builds from the vendor/ it cloned (tools/fork-setup.sh).
#
# Why phai-os's manifests keep their paths to ../phai-studio, ../phai-phs, ../phai-sql, and vendor/ is put there by
# tools/fork-setup.sh on a fork, instead of the manifests pointing into vendor/: the other repositories (phai-phs,
# phai-studio, phai-browser, phai-desk, phai-office) read phai-os's crates by path. Had phai-http read phai-gzip from
# phai-os/vendor while phai-phs reads it from ../phai-studio, one build would hold two phai-gzip and cargo refuses it
# ("package collision in the lockfile", 2026-12-21). Cargo's [patch] cannot replace a path dependency, so the one way
# that keeps one copy per build in every repository, with none of them changed, is the one layout: a sibling folder.
#
# Each crate is copied whole from `git archive HEAD` (no target/, nothing uncommitted), keeping the mother's own layout
# (vendor/phai-studio/crates/phai-ui as phai-studio/crates/phai-ui), so the crates' paths to each other, to files beside
# them (phai-gpu's ../../phai-3d/src/scene.wgsl) and to phai-os (../../../phai-os/crates/phai-http) stay right once
# fork-setup puts vendor/phai-studio at ../phai-studio. Their Cargo.toml is made to stand alone: what it took from its
# workspace (version.workspace, windows = { workspace = true }) is written out, as its workspace root is not copied.
#
# The list is what `cargo metadata` of every workspace in phai-os reaches, optional dependencies too (2026-12-21);
# --check fails, naming it, when a manifest reaches a crate that is not here, so a new one is added below.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
garden=$(dirname "$root")
studio=${PHAI_STUDIO:-$garden/phai-studio}
phs=${PHAI_PHS:-$garden/phai-phs}
sql=${PHAI_SQL:-$garden/phai-sql}

studio_crates="phai-av1 phai-chart phai-counter phai-data phai-gpu phai-gzip phai-hevc phai-icon phai-image phai-surface phai-theme phai-ui phai-webview"
# Files beside the crates that a crate's code takes in from outside its own folder (include_str!, and phai-ui's #[path] mod of phai-web's events.rs).
studio_extra="crates/phai-3d/src/scene.wgsl crates/phai-web/src/events.rs"
phs_crates="phai-alloc phs phs-db phs-form phs-keep"
# PHS's runtime exception, which Phai OS's NOTICE names for the crates above.
phs_extra="LICENSES/PHS-runtime-exception.txt"
# phai-sql is its repository's root: the crate is these (its tests, examples, docs and site stay at home).
sql_paths="Cargo.toml src LICENSE LICENSES NOTICE README.md"

check=0
case "${1:-}" in
	--check) check=1 ;;
	--check-full) check=2 ;;
	"") ;;
	*) echo "usage: sh tools/vendor-sync.sh [--check | --check-full]" >&2; exit 2 ;;
esac

# What a manifest took from its workspace, written out from the mother's [workspace.package] and
# [workspace.dependencies]. $1 the mother's Cargo.toml, $2 the crate's (rewritten in place), $3 unused, $4 its source.
standalone() {
	awk -v src="$4" '
		FNR == NR {
			if ($0 ~ /^\[/) { sec = $0; next }
			if (sec == "[workspace.package]" && match($0, /^[a-z-]+[ \t]*=/)) {
				k = $0; sub(/[ \t]*=.*/, "", k); v = $0; sub(/^[^=]*=[ \t]*/, "", v); pkg[k] = v
			}
			if (sec == "[workspace.dependencies]" && match($0, /^[A-Za-z0-9_-]+[ \t]*=[ \t]*"/)) {
				k = $0; sub(/[ \t]*=.*/, "", k); v = $0; sub(/^[^"]*"/, "", v); sub(/".*/, "", v); dep[k] = v
			}
			next
		}
		FNR == 1 { print "# Copied from " src " by tools/vendor-sync.sh: never edit here; change the mother repository and run it again." }
		{
			line = $0
			if (match(line, /^[a-z-]+\.workspace[ \t]*=[ \t]*true[ \t]*$/)) {
				k = line; sub(/\..*/, "", k)
				if (!(k in pkg)) { print "vendor-sync: " FILENAME ": " k ".workspace has no value in the mother workspace" > "/dev/stderr"; exit 3 }
				line = k " = " pkg[k]
			} else if (match(line, /^[A-Za-z0-9_-]+[ \t]*=[ \t]*\{[ \t]*workspace[ \t]*=[ \t]*true/)) {
				k = line; sub(/[ \t]*=.*/, "", k)
				if (!(k in dep)) { print "vendor-sync: " FILENAME ": " k " has no version in the mother workspace" > "/dev/stderr"; exit 3 }
				sub(/workspace[ \t]*=[ \t]*true/, "version = \"" dep[k] "\"", line)
			}
			print line
		}
	' "$1" "$2" > "$2.new"
	mv "$2.new" "$2"
}

# $1 the mother repository, $2 where its copy goes, then the paths in it.
archive() {
	repo=$1 dest=$2
	shift 2
	mkdir -p "$dest"
	git -C "$repo" -c core.autocrlf=false archive --format=tar HEAD -- "$@" | tar -xf - -C "$dest"
}

note() {
	# $1 folder, $2 repository's name, $3 commit
	cat > "$1/README.md" <<EOF
# $2 (copied)

Copied from $2@$3 by \`tools/vendor-sync.sh\`. **Never edit here**: change the mother repository
($2), commit there, run \`sh tools/vendor-sync.sh\` in phai-os and commit \`vendor/\`.
Inside Phai OS these crates are taken under Phai OS's own licence (SOURCES names each one's).
A fork puts this folder beside phai-os as ../$2 with \`sh tools/fork-setup.sh\`.
EOF
}

# Copies everything into $1 (vendor/ itself, or a scratch folder for --check).
sync() {
	out=$1
	need_mothers
	mkdir -p "$out"
	sc=$(git -C "$studio" rev-parse --short HEAD)
	pc=$(git -C "$phs" rev-parse --short HEAD)
	qc=$(git -C "$sql" rev-parse --short HEAD)
	{
		echo "# What vendor/ holds and where it came from: repository commit crate licence (tools/vendor-sync.sh writes it)."
		echo "# Inside Phai OS every crate here is taken under Phai OS's own licence (LICENSE, NOTICE)."
	} > "$out/SOURCES"
	: > "$out/TREES"
	for p in $(studio_paths); do echo "phai-studio $p $(git -C "$studio" rev-parse "HEAD:$p")" >> "$out/TREES"; done
	for p in $(phs_paths); do echo "phai-phs $p $(git -C "$phs" rev-parse "HEAD:$p")" >> "$out/TREES"; done
	for p in $sql_paths; do echo "phai-sql $p $(git -C "$sql" rev-parse "HEAD:$p")" >> "$out/TREES"; done

	archive "$studio" "$out/phai-studio" $(studio_paths)
	for c in $studio_crates; do
		standalone "$studio/Cargo.toml" "$out/phai-studio/crates/$c/Cargo.toml" "../../../.." "phai-studio@$sc crates/$c"
		echo "phai-studio $sc crates/$c $(lic "$out/phai-studio/crates/$c/Cargo.toml")" >> "$out/SOURCES"
	done
	note "$out/phai-studio" phai-studio "$sc"

	archive "$phs" "$out/phai-phs" $(phs_paths)
	for c in $phs_crates; do
		standalone "$phs/Cargo.toml" "$out/phai-phs/crates/$c/Cargo.toml" "../../../.." "phai-phs@$pc crates/$c"
		echo "phai-phs $pc crates/$c $(lic "$out/phai-phs/crates/$c/Cargo.toml")" >> "$out/SOURCES"
	done
	note "$out/phai-phs" phai-phs "$pc"

	# phai-sql: the crate is its repository's root, so vendor/phai-sql is the crate, its README its own.
	archive "$sql" "$out/phai-sql" $sql_paths
	standalone "$sql/Cargo.toml" "$out/phai-sql/Cargo.toml" "../.." "phai-sql@$qc"
	echo "phai-sql $qc . $(lic "$out/phai-sql/Cargo.toml")" >> "$out/SOURCES"
	{
		echo
		echo "<!-- vendor: copied from phai-sql@$qc by tools/vendor-sync.sh; never edit here: change phai-sql and run it again. -->"
	} >> "$out/phai-sql/README.md"
}

studio_paths() {
	for c in $studio_crates; do echo "crates/$c"; done
	for p in $studio_extra; do echo "$p"; done
}

phs_paths() {
	for c in $phs_crates; do echo "crates/$c"; done
	for p in $phs_extra; do echo "$p"; done
}

need_mothers() {
	for repo in "$studio" "$phs" "$sql"; do
		if [ ! -d "$repo/.git" ] && [ ! -f "$repo/.git" ]; then
			echo "vendor-sync: $repo is not here: a fork builds from the vendor/ it cloned; this script needs Phai's other repositories beside phai-os" >&2
			exit 2
		fi
	done
}

lic() {
	sed -n 's/^license[ \t]*=[ \t]*"\(.*\)".*/\1/p' "$1" | head -1
}

# Every path dependency of phai-os's manifests and of vendor/'s must be a crate that a fork has: one awk over them all,
# each path joined to its manifest's folder and its ".." taken away. A path above phai-os into a sister repository
# (../phai-studio/crates/phai-ui) must be in vendor/ (vendor/phai-studio/crates/phai-ui); a path from vendor/ back
# into phai-os (vendor/phai-studio/crates/phai-ui's ../../../phai-os/crates/phai-display) must be phai-os's own.
paths_inside() {
	(
		cd "$root"
		# website/ is the project's web site (PHS, paths to the owner's machine), not a part of Phai OS that a fork builds.
		{ git ls-files '*Cargo.toml' | grep -v '^server/iso/overlay/\|^desktop/iso/overlay/\|^website/'; find vendor -name Cargo.toml; } |
			sort -u > "${TMPDIR:-/tmp}/phai-vendor-manifests.$$"
		awk '
			FNR == NR { d = $0; sub(/\/?Cargo\.toml$/, "", d); crate[d] = 1; next }
			/^[ \t]*#/ { next }
			match($0, /[{ ,][ \t]*path[ \t]*=[ \t]*"[^"]*"/) {
				p = substr($0, RSTART, RLENGTH); sub(/^[^"]*"/, "", p); sub(/"$/, "", p)
				if (p ~ /\.rs$/) next
				d = FILENAME; sub(/\/?Cargo\.toml$/, "", d)
				# phai-os stands at "phai-os" among its sisters: a path above it lands on "../NAME/...", which a fork
				# has as vendor/NAME/...; vendor/NAME/... is itself a sister at ../NAME, so its "../phai-os/" is the root.
				full = (d == "" ? "" : d "/") p
				if (full ~ /^vendor\/phai-(studio|phs|sql)(\/|$)/) full = "../" substr(full, 8)
				n = split("phai-os/" full, part, "/"); k = 0; out = 0
				for (i = 1; i <= n; i++) {
					if (part[i] == "" || part[i] == ".") continue
					if (part[i] == "..") { if (k == 0) { out = 1; break } k--; continue }
					seg[++k] = part[i]
				}
				r = ""; for (i = 1; i <= k; i++) r = r (i > 1 ? "/" : "") seg[i]
				if (r == "phai-os") r = ""
				else if (substr(r, 1, 8) == "phai-os/") r = substr(r, 9)
				else r = "vendor/" r
				if (out || !(r in crate)) {
					print "vendor-sync: " FILENAME ": path \"" p "\" is a crate neither in phai-os nor in vendor/ (add it to tools/vendor-sync.sh)" > "/dev/stderr"
					bad = 1
				}
			}
			END { exit bad }
		' "${TMPDIR:-/tmp}/phai-vendor-manifests.$$" $(cat "${TMPDIR:-/tmp}/phai-vendor-manifests.$$")
		status=$?
		rm -f "${TMPDIR:-/tmp}/phai-vendor-manifests.$$"
		exit $status
	)
}

if [ "$check" != 0 ]; then
	need_mothers
	status=0
	# Each copied path's tree (or file) id at the mother's HEAD, against the one vendor/TREES recorded.
	while read -r repo p id; do
		case "$repo" in phai-studio) m=$studio ;; phai-phs) m=$phs ;; phai-sql) m=$sql ;; *) continue ;; esac
		now=$(git -C "$m" rev-parse "HEAD:$p" 2>/dev/null || echo gone)
		if [ "$now" != "$id" ]; then
			echo "vendor-sync: $repo $p changed at the mother (vendor/ has $id, HEAD $now)" >&2
			status=1
		fi
	done < "$root/vendor/TREES"
	[ "$status" = 0 ] || echo "vendor-sync: vendor/ is behind the mother repositories: run sh tools/vendor-sync.sh and commit vendor/" >&2
fi
if [ "$check" = 2 ]; then
	scratch=$(mktemp -d)
	trap 'rm -rf "$scratch"' EXIT
	sync "$scratch/vendor"
	cp "$root/vendor/README.md" "$scratch/vendor/README.md" 2>/dev/null || true
	if ! diff -r -q --strip-trailing-cr -x crates-io -x CRATES-IO.txt "$scratch/vendor" "$root/vendor" >&2; then
		echo "vendor-sync: vendor/ is not what the mother repositories hold now: run sh tools/vendor-sync.sh and commit vendor/" >&2
		status=1
	fi
fi
if [ "$check" != 0 ]; then
	paths_inside || status=1
	# Changes not committed in what is copied: vendor/ follows HEAD, so say so (not an error).
	for d in "$(git -C "$studio" status --porcelain -- $(studio_paths))" "$(git -C "$phs" status --porcelain -- $(phs_paths))" "$(git -C "$sql" status --porcelain -- $sql_paths)"; do
		[ -z "$d" ] || echo "vendor-sync: note: not committed at the mother, so not in vendor/: $(echo "$d" | head -3 | tr '\n' ' ')" >&2
	done
	[ "$status" = 0 ] && echo "vendor-sync: vendor/ is in step with phai-studio, phai-phs and phai-sql"
	exit $status
fi

# A new copy: everything but vendor/README.md (phai-os's own) and vendor/crates-io is written again.
mkdir -p "$root/vendor"
rm -rf "$root/vendor/phai-studio" "$root/vendor/phai-phs" "$root/vendor/phai-sql" "$root/vendor/SOURCES" "$root/vendor/TREES"
sync "$root/vendor"
# The outside crates (crates.io) that Phai OS's programs compile in, each with its own licence, for NOTICE: what the
# lock holds now (cargo tree reads, never writes, the lock). --check does not compare it: a newer lock is not drift.
{
	echo "# crates.io crates compiled into Phai OS's programs (root workspace, every target, normal and build dependencies),"
	echo "# each under its own licence. Written by tools/vendor-sync.sh from Cargo.lock; not vendored: cargo fetches them."
	(cd "$root" && cargo tree --frozen --workspace --target all -e normal,build --prefix none --format '{p}|{l}') |
		grep -v '(' | grep -v '^$' | sort -u | sed 's/|/  /'
} > "$root/vendor/CRATES-IO.txt"
echo "vendor-sync: copied $(grep -vc '^#' "$root/vendor/SOURCES") crates into vendor/ ($(du -sh "$root/vendor" | cut -f1)); commit vendor/"
