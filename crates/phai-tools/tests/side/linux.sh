#!/bin/sh
# Phai's commands beside BusyBox's, on Linux in QEMU (Git Bash on Windows):
#   linux.sh side CASES...   every case of tests/side/CASES.cases (or a file by its path) by both (default: all): SIDE total=... different=0
#   linux.sh observe CASES.. what BusyBox does in each case
#   linux.sh ours CASES...   what ours does in each case: run on Linux and on Phai Kernel (PHAI=), then diff the two
#   linux.sh hard            tests/side/hard.sh: stopped at each step, 5,000 deep, 200,000 names, a full disk...
#   linux.sh unit            the crate's and phai-sys's own tests on Linux
#   linux.sh run SCRIPT      SCRIPT by BusyBox's sh; /bb BusyBox's names, /pt ours
# Env: WORDS (more on Phai Kernel's line, as wide=off), MEM (the machine's memory, 1024M), OUT (where it works, default target/phai-tools-linux), KERNEL (a bzImage), PACK (phai-kernel's phai-pack), BB (a folder with
# Alpine's busybox and ld-musl-x86_64.so.1), CARGO_TARGET_DIR, T (seconds until QEMU is stopped), TAG, TELL=1 (accepted differences in full).
set -e
R=$(cd "$(dirname "$0")/../../../.." && pwd); S=$R/crates/phai-tools/tests/side; w() { cygpath -m "$1"; }
K=${K:-$R/../phai-kernel/kernel}; KERNEL=${KERNEL:-$K/target/asterinas/linux-6.18.39.bzImage}; PACK=${PACK:-$K/tools/pack/target/release/phai-pack.exe}
OUT=${OUT:-$R/target/phai-tools-linux}; mkdir -p "$OUT"; OUT=$(cd "$OUT" && pwd); BB=${BB:-$OUT/bin}
export CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$(w "$R/target")}
D=$(cygpath -u "$CARGO_TARGET_DIR"); L=x86_64-unknown-linux-musl; MINE=$D/$L/release/phai-tools
if [ ! -f "$BB/busybox" ]; then # out of the disc's own root
	mkdir -p "$BB"; for f in bin/busybox lib/ld-musl-x86_64.so.1; do tar --force-local -xOf "$(cygpath -u "$K/target/lserver/root.tar")" ./$f > "$BB/$(basename $f)" 2>/dev/null || tar --force-local -xOf "$(cygpath -u "$K/target/lserver/root.tar")" $f > "$BB/$(basename $f)"; done
fi
build() { ( cd "$R" && cargo build --offline -j 4 --release --target $L -p phai-tools --color never 2>&1 | grep -E '^error' -A8 ) || true; }

boot() { # SCRIPT [MORE...]: run in the machine; what its serial port said
	s=$1; shift; o=$OUT/${TAG:-run}; mkdir -p "$o"
	cat > "$o/init" <<'I'
#!/bin/busybox sh
/bin/busybox mkdir -p /bb /pt /proc /sys /tmp /dev /w
/bin/busybox --install -s /bb
export PATH=/bb
mount -t proc proc /proc; mount -t sysfs sys /sys; mount -t devtmpfs dev /dev 2>/dev/null; mount -t tmpfs -o mode=1777 tmp /tmp
/bin/phai-tools --install /pt >/dev/null 2>&1
stty -F /dev/ttyS0 raw -echo 2>/dev/null
hostname phai
sh /script.sh 2>&1
echo "=END="
poweroff -f
I
	tr -d '\r' < "$s" > "$o/script"
	MSYS_NO_PATHCONV=1 "$PACK" --gzip -o "$(w "$o/root.cpio.gz")" dir:bin dir:lib dir:etc dir:proc dir:sys dir:pts dir:tmp:1777 dir:dev chardev:dev/console:5:1:0600 chardev:dev/null:1:3:0666 \
		"bin/busybox=$(w "$BB/busybox")@0755" "lib/ld-musl-x86_64.so.1=$(w "$BB/ld-musl-x86_64.so.1")@0755" sym:bin/sh=/bin/busybox \
		"text:etc/passwd=root:x:0:0:root:/root:/bin/sh\nsomchai:x:1000:1000:Somchai:/home/somchai:/bin/sh\nmalee:x:1001:1001::/home/malee:/bin/sh\n" "text:etc/group=root:x:0:root\nwheel:x:10:root,somchai\nsomchai:x:1000:\nmalee:x:1001:\nstaff:x:50:somchai,malee\n" \
		"init=$(w "$o/init")@0755" "script.sh=$(w "$o/script")" "bin/phai-tools=$(w "$MINE")@0755" "$@" > /dev/null
	: > "$o/log"
	if [ -n "$PHAI" ]; then # Phai Kernel instead of Linux: from a disk with UEFI, as every PC starts it
		rm -rf "$o/esp"; mkdir -p "$o/esp/EFI/BOOT" "$o/esp/EFI/PHAI"
		cp "$PHAI" "$o/esp/EFI/BOOT/BOOTX64.EFI"; gzip -dc "$o/root.cpio.gz" > "$o/esp/EFI/PHAI/initrd.cpio"
		printf 'init=/bin/busybox sh /init gate=open checks=off %s then=off\n' "$WORDS" > "$o/esp/EFI/PHAI/cmdline"
		q=$(w "/c/Program Files/qemu/share/edk2-x86_64-code.fd")
		set -- -drive "if=pflash,format=raw,readonly=on,file=$q" -drive "format=raw,file=fat:rw:$(w "$o/esp")" -device isa-debug-exit,iobase=0xf4,iosize=0x04
	else
		set -- -kernel "$(w "$KERNEL")" -initrd "$(w "$o/root.cpio.gz")" -append "console=ttyS0 quiet panic=-1 rdinit=/init"
	fi
	r=0; MSYS2_ARG_CONV_EXCL='*' timeout ${T:-100} "/c/Program Files/qemu/qemu-system-x86_64.exe" -machine q35 -cpu max -smp 4 -m "${MEM:-1024M}" -accel whpx,kernel-irqchip=off -display none -no-reboot \
		"$@" -serial "file:$(w "$o/log")" -monitor none 2>/dev/null || r=$?
	[ $r != 124 ] || echo "stopped after ${T:-100} s"
	# there the console names who says it, and writes a line's end inside as \x0a
	[ -z "$PHAI" ] || sed -n "1,/^keyboard ready/d; /^program '[^']*' \\(exited\\|loaded\\|stopped\\)/d; s/^program '[^']*': //; s/\\\\x0a/\n/g; s/\\\\x09/\t/g; /^$/d; p" "$o/log" > "$o/said"
	tr -d '\r' < "$o/$([ -n "$PHAI" ] && echo said || echo log)" | grep -v 'reboot: Power down'
}

do=${1:-side}; [ $# -gt 0 ] && shift
case $do in
side | observe | ours)
	[ $do = observe ] || build; [ -f "$MINE" ] || build
	[ $# -gt 0 ] || set -- $(cd "$S" && ls *.cases | sed 's/\.cases$//')
	TAG=${TAG:-$do-$(basename "$1" .cases)}; mkdir -p "$OUT/$TAG"; for c in "$@"; do case $c in */*) cat "$c" ;; *) cat "$S/$c.cases" ;; esac; done > "$OUT/$TAG/cases"
	{ [ $do = side ] || echo "export OBSERVE=1 WHO=$([ $do = ours ] && echo pt || echo bb)"; [ -n "$TELL" ] && echo 'export TELL=1'; echo 'sh /side.sh'; } > "$OUT/$TAG/go" || true
	boot "$OUT/$TAG/go" "side.sh=$(w "$S/run.sh")" "tree.sh=$(w "$S/tree.sh")" "cases=$(w "$OUT/$TAG/cases")" "accepted=$(w "$S/accepted")"
	;;
hard)
	build; ( cd "$R" && CARGO_TARGET_DIR=$CARGO_TARGET_DIR/steps cargo build --offline -j 4 --target $L -p phai-tools --features test-steps --color never 2>&1 | grep -E '^error' -A8 ) || true
	TAG=${TAG:-hard}; mkdir -p "$OUT/$TAG"; printf '/bin/pt-steps --install /pts\nsh /hard.sh\n' > "$OUT/$TAG/go"
	T=${T:-400} boot "$OUT/$TAG/go" "hard.sh=$(w "$S/hard.sh")" "bin/pt-steps=$(w "$D/steps/$L/debug/phai-tools")@0755"
	;;
unit)
	build; b=$(cd "$R" && cargo test --offline -j 4 --target $L -p phai-tools -p phai-sys --no-run --color never 2>&1 | grep 'Executable unittests' | sed 's/.*(//; s/)$//' | tr '\\' '/')
	set --; for f in $b; do case $f in *phai_tools*) n=tools ;; *) n=sys ;; esac; case $f in /*|?:*) ;; *) f=$R/$f ;; esac; set -- "$@" "bin/t-$n=$(w "$f")@0755"; done
	TAG=${TAG:-unit}; mkdir -p "$OUT/$TAG"
	printf 'cd /tmp\n/bin/t-tools --test-threads=2 2>/dev/null | grep -v " ok$"\n/bin/t-sys at:: procs:: signal:: 2>&1 | grep -v " ok$"\n' > "$OUT/$TAG/go"
	boot "$OUT/$TAG/go" "$@"
	;;
run) build; f=$1; shift; boot "$f" "$@" ;;
*) echo "linux.sh side|observe|ours|hard|unit|run" >&2; exit 2 ;;
esac
