#!/bin/sh
# Builds phai-display with the graphics card (the feature gpu: the login curtain's grove laid by the
# card, the owner, 2026-12-11: "Both editions") for Alpine x86_64, on Windows (Git Bash), and says
# where it is. Every other Phai program is static; this one is linked against Alpine's musl
# (/lib/ld-musl-x86_64.so.1), because a static program cannot load the card's driver (Mesa's Vulkan,
# loaded by libvulkan.so.1 when it runs). With no card, or PHAI_GPU=off, it draws as before.
#
# What it links against, kept in target/musl-dyn/x86_64 (never in the repository):
#   libc.so     musl's loader and C library (MIT), taken once from the build machine's Alpine
#   libgcc_s.so a linker script naming Rust's own unwinder (libunwind.a, from Rust's musl target):
#               no GCC library is linked
#   libdl.a     empty: musl's dlopen is in its libc
#
#   desktop/tools/display-gpu.sh            # prints the program's path
set -eu

tools=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$tools/../.." && pwd)
KEY="$HOME/.ssh/alpine-phai_ed25519"
OPTS="-o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=5 -o BatchMode=yes"
dir="$root/target/musl-dyn/x86_64"
mkdir -p "$dir"
if [ ! -s "$dir/libc.so" ]; then
	if ! ssh -i "$KEY" -p 2227 $OPTS root@127.0.0.1 true 2> /dev/null; then
		echo ">>> Starting the build machine for musl's library" >&2
		sh "$root/desktop/tools/qemu-build.sh" start >&2
	fi
	scp -i "$KEY" -P 2227 $OPTS root@127.0.0.1:/lib/ld-musl-x86_64.so.1 "$dir/libc.so.part" >&2
	mv "$dir/libc.so.part" "$dir/libc.so"
fi
sc="$(rustc --print sysroot)/lib/rustlib/x86_64-unknown-linux-musl/lib/self-contained"
[ -f "$sc/libunwind.a" ] && [ -f "$sc/Scrt1.o" ] || { echo "display-gpu: Rust's musl target has no libunwind.a or Scrt1.o" >&2; exit 1; }
printf 'INPUT(%s)\n' "$(cygpath -m "$sc/libunwind.a")" > "$dir/libgcc_s.so"
printf '!<arch>\n' > "$dir/libdl.a"
echo ">>> phai-display with the graphics card (dynamic musl)" >&2
RUSTFLAGS="-C target-feature=-crt-static -L $(cygpath -m "$dir") -C link-arg=--dynamic-linker=/lib/ld-musl-x86_64.so.1 -C link-arg=$(cygpath -m "$sc/Scrt1.o")" \
	cargo build --offline --release --target x86_64-unknown-linux-musl --target-dir "$root/target/dyn" \
	--manifest-path "$root/Cargo.toml" -p phai-display --features gpu ${DISPLAY_GPU_EXAMPLE:+--example "$DISPLAY_GPU_EXAMPLE"} >&2
echo "$root/target/dyn/x86_64-unknown-linux-musl/release/${DISPLAY_GPU_EXAMPLE:+examples/}${DISPLAY_GPU_EXAMPLE:-phai-display}"
