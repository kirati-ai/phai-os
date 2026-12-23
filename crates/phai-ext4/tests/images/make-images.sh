#!/bin/sh
# ค5.7: the reference images, made by Alpine's own tools (the reference programs), not by Phai's writers.
# Run as root on Phai Server (Alpine 3.24, e2fsprogs 1.47.4 and dosfstools 4.2 from the CD's own apks,
# `apk add --no-network e2fsprogs e2fsprogs-extra dosfstools`). It writes, in OUT (default /root/c57):
#
#   ext4.img.gz   64 MiB, `mkfs.ext4` with its defaults (64 MiB is mke2fs.conf's "small": 1 KiB blocks)
#   ext4.dumpe2fs dumpe2fs -h of it
#   ext4.files    every file's SHA-256 (the manifest below)
#   fat.img.gz    64 MiB, `mkfs.vfat -F 32`
#   fat.mkfs      mkfs.vfat -v's own words, fsck.vfat -n's
#   fat.files     the manifest
#
# The file set: a Thai directory with Thai names (one long), an empty file, a 20 MiB file, a 16 MiB file with
# holes (ext4 keeps the holes; FAT has none, so the same bytes are written), a directory of 50,000 names; on
# ext4 also a fast and a slow symbolic link and hard links. 64 MiB of ext4 has 16,384 inodes, so the 50,000
# names there are hard links of one file (its link count 50,001); on FAT they are 50,000 empty files named in
# upper case (N00000..N49999), so each takes one 8.3 entry: lower-case names take a long-name entry too, and
# 2 x 50,000 entries pass FAT's 65,536 a directory (Linux said ENOSPC at the 32,767th). Linux's vfat looks
# through the whole directory at each create, so the FAT half takes about half an hour.
#
#   make-images.sh [OUT] [ext4|fat|both]
# The data is made to compress (each 4 KiB block of the big file says its number), so each image's gzip
# stays under 1 MiB.
#
# Manifest lines (sorted by path, `many/` given as one line):
#   f SHA256 SIZE NLINK INODE-GROUP PATH   a regular file (INODE-GROUP: names sharing it share the number)
#   d - - - - PATH                         a directory
#   l TARGET - - - PATH                    a symbolic link
#   m SHA256 SIZE COUNT FIRST..LAST PATH   COUNT names FIRST..LAST in PATH, each a file of SHA256, SIZE
set -eu
out=${1:-/root/c57}
which=${2:-both}
mkdir -p "$out"
cd "$out"
rm -rf mnt
mkdir mnt

big() {
	awk 'BEGIN {
		pad = ""
		while (length(pad) < 4096) pad = pad "phai c5.7 reference 0123456789abcdef\n"
		for (i = 0; i < 5120; i++) {
			h = sprintf("block %06d of big20m.bin\n", i)
			printf "%s%s", h, substr(pad, 1, 4096 - length(h))
		}
	}' > "$1"
}

sparse() {
	dd if=/dev/zero of="$1" bs=1 count=0 seek=16777216 2> /dev/null
	printf 'sparse: the first block\n' | dd of="$1" bs=4096 seek=0 conv=notrunc 2> /dev/null
	printf 'sparse: 8 MiB in\n' | dd of="$1" bs=4096 seek=2048 conv=notrunc 2> /dev/null
	printf 'sparse: the last block\n' | dd of="$1" bs=4096 seek=4095 conv=notrunc 2> /dev/null
}

# fill DIR KIND: the file set (KIND ext4 or fat)
fill() {
	d=$1
	mkdir "$d/ภาษาไทย"
	printf 'สวัสดีชาวโลก ภาษาไทยในระบบไฟล์ของไผ่\n' > "$d/ภาษาไทย/สวัสดีชาวโลก.txt"
	printf 'ชื่อยาวภาษาไทย ผ่านชื่อยาวของระบบไฟล์\n' > "$d/ภาษาไทย/ไฟล์ที่มีชื่อยาวมากเป็นภาษาไทยเพื่อทดสอบชื่อยาวของระบบไฟล์ไผ่.txt"
	mkdir "$d/ภาษาไทย/ลึก"
	printf 'ข้างใน\n' > "$d/ภาษาไทย/ลึก/ใน.txt"
	: > "$d/empty"
	big "$d/big20m.bin"
	sparse "$d/sparse16m.bin"
	printf 'one file, many names\n' > "$d/one.txt"
	mkdir "$d/many"
	if [ "$2" = ext4 ]; then
		ln -s big20m.bin "$d/fast-link"
		ln -s "ภาษาไทย/สวัสดีชาวโลก.txt" "$d/thai-slow-link"
		ln "$d/ภาษาไทย/สวัสดีชาวโลก.txt" "$d/hard-thai.txt"
		seq -w 0 49999 | while read -r i; do ln "$d/one.txt" "$d/many/n$i"; done
	else
		seq -w 0 49999 | while read -r i; do : > "$d/many/N$i"; done
	fi
}

manifest() {
	(
		cd "$1"
		find . -mindepth 1 ! -path './many/*' ! -path './lost+found' ! -path './lost+found/*' | sed 's|^\./||' | LC_ALL=C sort |
			while IFS= read -r p; do
				if [ -L "$p" ]; then
					printf 'l %s - - - %s\n' "$(readlink "$p")" "$p"
				elif [ -d "$p" ]; then
					printf 'd - - - - %s\n' "$p"
				else
					printf 'f %s %s %s %s %s\n' "$(sha256sum "$p" | cut -d' ' -f1)" "$(stat -c %s "$p")" \
						"$(stat -c %h "$p")" "$(stat -c %i "$p")" "$p"
				fi
			done
		n=$(ls many | wc -l)
		first=$(ls many | LC_ALL=C sort | head -1)
		last=$(ls many | LC_ALL=C sort | tail -1)
		sums=$(cd many && sha256sum -- * | cut -d' ' -f1 | sort -u)
		sizes=$(cd many && stat -c %s -- * | sort -u)
		[ "$(echo "$sums" | wc -l)" = 1 ] && [ "$(echo "$sizes" | wc -l)" = 1 ] || { echo "many/ is not one content" >&2; exit 1; }
		printf 'm %s %s %s %s..%s many\n' "$sums" "$sizes" "$n" "$first" "$last"
	)
}

# inode numbers are local: the manifest's 5th field is turned into a group (the first path's number in order)
groups() {
	awk '$1 == "f" { if (!($5 in g)) g[$5] = ++n; $5 = g[$5] } { print }'
}

if [ "$which" != fat ]; then
rm -f ext4.img
dd if=/dev/zero of=ext4.img bs=1M count=0 seek=64 2> /dev/null
mkfs.ext4 -q -F ext4.img
# one journal transaction for the whole fill (commit=600): every 5 s commit would log the hashed directory's
# blocks again and again, and the 4 MiB journal's stale copies alone gzip to 1.3 MB
mount -o loop,commit=600 ext4.img mnt
fill mnt ext4
manifest mnt | groups > ext4.files
umount mnt
e2fsck -fn ext4.img > ext4.e2fsck 2>&1
dumpe2fs -h ext4.img > ext4.dumpe2fs 2> /dev/null
gzip -9 -c ext4.img > ext4.img.gz
fi

if [ "$which" != ext4 ]; then
rm -f fat.img
dd if=/dev/zero of=fat.img bs=1M count=0 seek=64 2> /dev/null
mkfs.vfat -F 32 -v fat.img > fat.mkfs 2>&1
mount -o loop,iocharset=utf8,shortname=mixed fat.img mnt
fill mnt fat
manifest mnt | groups > fat.files
umount mnt
echo '--- fsck.vfat -n' >> fat.mkfs
fsck.vfat -n fat.img >> fat.mkfs 2>&1
gzip -9 -c fat.img > fat.img.gz
fi

rmdir mnt
sha256sum ./*.img > images.sha256
ls -l ./*.img.gz
