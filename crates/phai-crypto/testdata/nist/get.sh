#!/bin/sh
# Downloads NIST CAVP's test vectors that tests/nist_cavp.rs reads, checks each archive's SHA-256,
# and keeps only the files the test reads, here. Run from anywhere: sh crates/phai-crypto/testdata/nist/get.sh
set -eu
here=$(cd "$(dirname "$0")" && pwd)
base=https://csrc.nist.gov/CSRC/media/Projects/Cryptographic-Algorithm-Validation-Program/documents
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
get() { # url sha256
    name=$(basename "$1")
    curl -sSfL -o "$tmp/$name" "$1"
    echo "$2  $tmp/$name" | sha256sum -c - >/dev/null || { echo "$name: SHA-256 differs from 2026-12-17's" >&2; exit 1; }
    mkdir -p "$tmp/x"
    # unzip (Alpine, Linux), else Windows' bsdtar, else Python's zipfile
    if command -v unzip >/dev/null; then unzip -q -o "$tmp/$name" -d "$tmp/x"
    elif [ -x /c/Windows/System32/tar.exe ]; then /c/Windows/System32/tar.exe -xf "$tmp/$name" -C "$tmp/x"
    else python3 -I -c 'import sys,zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])' "$tmp/$name" "$tmp/x"; fi
}
get $base/shs/shabytetestvectors.zip 929ef80b7b3418aca026643f6f248815913b60e01741a44bba9e118067f4c9b8
get $base/mac/hmactestvectors.zip 418c3837d38f249d6668146bd0090db24dd3c02d2e6797e3de33860a387ae4bd
get $base/mac/gcmtestvectors.zip f9fc479e134cde2980b3bb7cddbcb567b2cd96fd753835243ed067699f26a023
get $base/dss/186-4ecdsatestvectors.zip fe47cc92b4cee418236125c9ffbcd9bb01c8c34e74a4ba195d954bcb72824752
get $base/dss/186-3rsatestvectors.zip 8405aeb3572a4f98ed4b1a3ccb3f2f49e725462dd28ec4759d6a15d88855d19c
for f in SHA1ShortMsg SHA1LongMsg SHA1Monte SHA256ShortMsg SHA256LongMsg SHA256Monte SHA384ShortMsg SHA384LongMsg SHA384Monte \
         SHA512ShortMsg SHA512LongMsg SHA512Monte HMAC gcmEncryptExtIV128 gcmEncryptExtIV256 gcmDecrypt128 gcmDecrypt256 \
         SigVer SigVer15_186-3 SigVerPSS_186-3; do
    src=$(find "$tmp/x" -name "$f.rsp" | head -1)
    [ -n "$src" ] || { echo "$f.rsp not in the archives" >&2; exit 1; }
    cp "$src" "$here/$f.rsp"
done
echo "NIST CAVP: $(ls "$here"/*.rsp | wc -l) files in $here"
