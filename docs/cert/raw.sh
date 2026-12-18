#!/bin/sh
# Runs one test suite a certificate counts and keeps its whole output, raw, beside the certificate:
# docs/cert/<crate>-<suite>-<date>.txt, its head saying the commit, the command, the machine, the
# profile and how long it took (docs/cert/README.md: "ผ่าน" needs the raw file of the round counted).
#
#   sh docs/cert/raw.sh CRATE SUITE [test arguments...]
#
# SUITE is a file of the crate's tests/ (wycheproof, nist_cavp, fuzz...) or `lib`. Environment
# variables pass through (PHAI_FUZZ_ROUNDS=1000000 sh docs/cert/raw.sh phai-crypto fuzz). The
# arguments after SUITE go to the test binary (--test-threads=1 for timing tests); --nocapture is
# always given, so what a test prints (counts, t values) is kept. RAW_PROFILE=release builds the
# tests with --release (long fuzz rounds; the file's head says so).
set -u
[ $# -ge 2 ] || { echo "usage: sh docs/cert/raw.sh CRATE SUITE [test arguments...]" >&2; exit 2; }
crate=$1
suite=$2
shift 2
root=$(cd "$(dirname "$0")/../.." && pwd)
cd "$root" || exit 2
day=$(date +%Y-%m-%d)
out="docs/cert/$crate-$suite-$day.txt"
# a raw file is never written over: a second round the same day is -2, then -3...
n=2
while [ -e "$out" ]; do
    out="docs/cert/$crate-$suite-$day-$n.txt"
    n=$((n + 1))
done
if [ "$suite" = lib ]; then
    which="--lib"
else
    which="--test $suite"
fi
profile=${RAW_PROFILE:-debug}
case "$profile" in
    debug) release="" ;;
    release) release="--release" ;;
    *) echo "RAW_PROFILE is debug or release" >&2; exit 2 ;;
esac
which="$which${release:+ $release}"
cmd="cargo test --offline -p $crate $which -- --nocapture $*"
envs=$(env | grep -E '^PHAI_' | sort | tr '\n' ' ')
commit=$(git rev-parse --short HEAD)
# what of the crate is not in that commit (a raw file of uncommitted code says so)
changed=$(git status --short -- "crates/$crate" | tr '\n' ' ')
cpu=$( (grep -m1 'model name' /proc/cpuinfo 2>/dev/null | cut -d: -f2) || true)
[ -n "$cpu" ] || cpu=$(powershell -NoProfile -Command "(Get-CimInstance Win32_Processor).Name" 2>/dev/null | tr -d '\r')
os=$(uname -s)
[ "$os" = Linux ] || os=$(powershell -NoProfile -Command "(Get-CimInstance Win32_OperatingSystem).Caption" 2>/dev/null | tr -d '\r')
# built first, so "took" is the tests' time alone
# shellcheck disable=SC2086
cargo test --offline -q -p "$crate" $which --no-run 2>&1 | grep -E '^error' && exit 2
start=$(date +%s)
{
    echo "# $crate $suite, $(date '+%Y-%m-%d %H:%M:%S %z')"
    echo "# commit: $commit${changed:+ (changed and not committed: $changed)}"
    echo "# command: ${envs}$cmd"
    echo "# machine: $os, $cpu, $(nproc 2>/dev/null || echo '?') threads"
    echo "# profile: $profile (test)"
    echo
} > "$out"
# shellcheck disable=SC2086
$cmd >> "$out" 2>&1
code=$?
end=$(date +%s)
{
    echo
    echo "# exit code: $code"
    echo "# took: $((end - start)) s"
} >> "$out"
grep -E '^test result' "$out" | tail -3
echo "$out ($((end - start)) s, exit $code)"
exit $code
