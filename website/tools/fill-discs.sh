#!/bin/sh
# Fills src/discs.txt (what /download says of Alpha 1.5.6's four discs) from the real files.
#   sh tools/fill-discs.sh FOLDER... [desktop-linux=virtual] [server-phai=real] ...
# Each disc is looked for by its full name in the folders given, its size and SHA-256 read from the file itself. One that is
# not there is written as not ready, so the page says ยังทำอยู่ ไม่เสร็จ. NAME=no|virtual|real says how far that very file
# was tried (installed and started in a virtual machine, on a real one); left out it is `no`, and the page says so.
# Last it prints the lines for the release's SHA256SUMS. Nothing is sent anywhere.
set -eu
site=$(cd "$(dirname "$0")/.." && pwd)
out=$site/src/discs.txt
least=${LEAST:-300000000}      # smaller is a file cut short; LEAST=1 is for trying the script
most=2147483647                # GitHub takes files under 2 GiB
[ $# -gt 0 ] || { echo "usage: sh tools/fill-discs.sh FOLDER... [desktop-linux=virtual|real]..." >&2; exit 2; }
for a; do
    case $a in
        desktop-linux=*|desktop-phai=*|server-linux=*|server-phai=*)
            case ${a#*=} in no|virtual|real) ;; *) echo "fill-discs: $a: say no, virtual or real" >&2; exit 2 ;; esac ;;
        *) [ -d "$a" ] || { echo "fill-discs: no folder $a" >&2; exit 2; } ;;
    esac
done
new=$(mktemp); sums=$(mktemp); trap 'rm -f "$new" "$sums"' EXIT
sed -n '/^#/p' "$out" > "$new"
for d in desktop-linux desktop-phai server-linux server-phai; do
    file=phai-${d%-*}-1.5.6-alpha-${d#*-}-kernel-x86_64.iso
    tried=no; at=
    for a; do
        case $a in
            "$d"=*) tried=${a#*=} ;;
            *=*) ;;
            *) [ -f "$a/$file" ] || continue
               [ -z "$at" ] || { echo "fill-discs: $file is in two of the folders: give one" >&2; exit 1; }
               at=$a/$file ;;
        esac
    done
    if [ -z "$at" ]; then
        [ "$tried" = no ] || { echo "fill-discs: $d=$tried, but $file is in none of the folders" >&2; exit 1; }
        echo "$file - - no" >> "$new"; echo "not there: $file" >&2; continue
    fi
    size=$(wc -c < "$at" | tr -d ' ')
    [ "$size" -ge "$least" ] || { echo "fill-discs: $at is only $size bytes" >&2; exit 1; }
    [ "$size" -le "$most" ] || { echo "fill-discs: $at is $size bytes, more than GitHub takes for one file" >&2; exit 1; }
    sha=$(sha256sum < "$at" | cut -c1-64)
    [ "$size" = "$(wc -c < "$at" | tr -d ' ')" ] || { echo "fill-discs: $at is still being written" >&2; exit 1; }
    echo "$file $size $sha $tried" >> "$new"; echo "$sha  $file" >> "$sums"
done
cat "$new" > "$out"
grep -v '^#' "$out"
echo "--- SHA256SUMS"; cat "$sums"
