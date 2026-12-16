#!/bin/sh
# ข1 and ข2 against the reference program (docs/disk-encryption.md): run as root on a test VM that
# has Alpine's cryptsetup (a reference only, never on a CD), with an empty disk DEV to destroy.
#
#   sh interop.sh /dev/sdb /root/phai-luks
#
# A. cryptsetup formats; phai-luks opens it (Argon2id as cryptsetup measured it), and dm-crypt's
#    table phai-luks loads is the one cryptsetup loads, key and all.
# B. phai-luks formats; cryptsetup reads the header, opens it with phai-luks's passphrase and
#    Phai's recovery keyslot, and reads what was written through phai-luks's mapping.
# C. phai-crypto's XTS gives the bytes dm-crypt wrote on the disk, sector for sector, and
#    phai-luks loads cryptsetup's table, at sector sizes 512 and 4096 (the IV counts 512-byte
#    sectors at 4096 too).
# D. a keyslot removed by phai-luks no longer opens under cryptsetup; one cryptsetup adds opens
#    under phai-luks.
set -u
DEV=${1:?the disk to destroy}
PL=${2:-/root/phai-luks}
# never the system's disk: disks' names change between boots (sda and sdb swapped on the VM)
name=${DEV#/dev/}
if grep -q "^/dev/$name" /proc/mounts || grep -q "^/dev/$name" /proc/swaps || ls /sys/class/block/"$name"/holders/* >/dev/null 2>&1 \
	|| [ "$(ls -d /sys/class/block/"$name"/"$name"* 2>/dev/null)" ]; then
	echo "$DEV is in use or has partitions: not a test disk"; exit 2
fi
pass=0 fail=0
ok() { echo "PASS $*"; pass=$((pass + 1)); }
no() { echo "FAIL $*"; fail=$((fail + 1)); }
close_all() { cryptsetup close cs 2>/dev/null; "$PL" close pl 2>/dev/null; true; }
keyhex() { dmsetup table --showkeys "$1" | awk '{print $5}'; }
modprobe dm-crypt 2>/dev/null
close_all

echo "== A. cryptsetup formats, phai-luks opens"
printf 'cryptsetup pass' | cryptsetup luksFormat --type luks2 --batch-mode "$DEV" - || no "A format"
cryptsetup luksDump "$DEV" | grep -E 'PBKDF|Memory|Time cost|Threads|Cipher:|Sector size' | head -8
t0=$(date +%s)
if printf 'cryptsetup pass\n' | "$PL" check "$DEV"; then ok "A phai-luks opens cryptsetup's keyslot ($(($(date +%s) - t0)) s)"; else no "A check"; fi
printf 'wrong\n' | "$PL" check "$DEV" >/dev/null 2>&1; [ $? = 2 ] && ok "A a wrong passphrase is refused" || no "A wrong passphrase"
printf 'cryptsetup pass' | cryptsetup open --disable-keyring "$DEV" cs --key-file - || no "A cryptsetup open"
want=$(dmsetup table --showkeys cs | awk '{$4=""; print}')
cryptsetup close cs
printf 'cryptsetup pass\n' | "$PL" open "$DEV" pl || no "A phai-luks open"
have=$(dmsetup table --showkeys pl | awk '{$4=""; print}')
[ -n "$want" ] && [ "$want" = "$have" ] && ok "A the same dm-crypt table (key, cipher, offset)" || { no "A tables differ"; echo " cryptsetup: $want" | cut -c1-60; echo " phai-luks:  $have" | cut -c1-60; }
[ -L /dev/mapper/pl ] && ok "A /dev/mapper/pl is there" || no "A no /dev/mapper/pl"
dd if=/dev/urandom of=/root/data.bin bs=1M count=4 2>/dev/null
dd if=/root/data.bin of=/dev/mapper/pl bs=1M conv=fsync 2>/dev/null
"$PL" close pl || no "A close"
[ -e /dev/mapper/pl ] && no "A node left behind" || ok "A closed, nothing left"
printf 'cryptsetup pass' | cryptsetup open "$DEV" cs --key-file -
cmp -n 4194304 /root/data.bin /dev/mapper/cs && ok "A cryptsetup reads what phai-luks wrote" || no "A data differs"
cryptsetup close cs

echo "== B. phai-luks formats, cryptsetup opens"
printf 'phai pass\n' | "$PL" format "$DEV" --yes --label phai-test || no "B format"
cryptsetup isLuks "$DEV" && ok "B cryptsetup sees LUKS" || no "B isLuks"
cryptsetup luksDump "$DEV" > /root/dump.txt 2>&1 && ok "B luksDump reads the header" || { no "B luksDump"; cat /root/dump.txt; }
grep -E 'Label|Keyslots:|argon2id|PBKDF:|Cipher:|Memory|Time cost' /root/dump.txt | head -8
printf 'phai pass' | cryptsetup open --test-passphrase "$DEV" --key-file - && ok "B cryptsetup opens phai-luks's keyslot" || no "B test-passphrase"
printf 'phai pass\nphai recovery 1234\n' | "$PL" add-key "$DEV" --recovery >/dev/null && ok "B recovery keyslot added" || no "B add-key"
printf 'phai recovery 1234' | cryptsetup open --test-passphrase "$DEV" --key-file - && ok "B cryptsetup opens the recovery keyslot" || no "B recovery under cryptsetup"
printf 'phai pass\n' | "$PL" open "$DEV" pl
dd if=/root/data.bin of=/dev/mapper/pl bs=1M conv=fsync 2>/dev/null
"$PL" close pl
printf 'phai pass' | cryptsetup open "$DEV" cs --key-file -
cmp -n 4194304 /root/data.bin /dev/mapper/cs && ok "B cryptsetup reads what phai-luks wrote on phai-luks's device" || no "B data differs"
cryptsetup close cs

echo "== C. XTS sector for sector, as dm-crypt wrote it"
for ss in 512 4096; do
	printf 'x' | cryptsetup luksFormat --type luks2 --batch-mode --sector-size "$ss" --pbkdf pbkdf2 --pbkdf-force-iterations 1000 "$DEV" - >/dev/null
	printf 'x' | cryptsetup open --disable-keyring "$DEV" cs --key-file -
	k=$(keyhex cs)
	off=$(dmsetup table cs | awk '{print $8}')
	want=$(dmsetup table --showkeys cs | awk '{$4=""; print}')
	dd if=/root/data.bin of=/dev/mapper/cs bs=1M count=1 conv=fsync 2>/dev/null
	cryptsetup close cs
	printf 'x\n' | "$PL" open "$DEV" pl >/dev/null
	have=$(dmsetup table --showkeys pl | awk '{$4=""; print}')
	"$PL" close pl
	[ "$want" = "$have" ] && ok "C the same dm-crypt table at sector size $ss" || { no "C tables differ at $ss"; echo " $want" | cut -c1-40,130-; echo " $have" | cut -c1-40,130-; }
	dd if="$DEV" of=/root/raw.bin bs=512 skip="$off" count=2048 2>/dev/null
	head -c 1048576 /root/data.bin | "$PL" xts "$k" 0 "$ss" > /root/mine.bin
	cmp /root/raw.bin /root/mine.bin && ok "C phai-crypto's XTS = dm-crypt's bytes, sector size $ss" || no "C XTS differs at $ss"
done

echo "== D. keyslots both ways"
printf 'one' | cryptsetup luksFormat --type luks2 --batch-mode --pbkdf argon2id --pbkdf-memory 65536 --iter-time 200 "$DEV" -
printf 'one\ntwo\n' | "$PL" add-key "$DEV" --argon2 2,64,2 >/dev/null || no "D add-key"
printf 'two' | cryptsetup open --test-passphrase "$DEV" --key-file - && ok "D cryptsetup opens phai-luks's added keyslot" || no "D added"
printf 'three' > /root/k3
printf 'one' | cryptsetup luksAddKey --batch-mode --pbkdf pbkdf2 --pbkdf-force-iterations 50000 "$DEV" /root/k3 --key-file -
printf 'three\n' | "$PL" check "$DEV" >/dev/null && ok "D phai-luks opens cryptsetup's added pbkdf2 keyslot" || no "D cryptsetup's added"
"$PL" remove-key "$DEV" 0 >/dev/null && ok "D keyslot 0 removed" || no "D remove"
printf 'one' | cryptsetup open --test-passphrase "$DEV" --key-file - 2>/dev/null && no "D removed keyslot still opens" || ok "D cryptsetup: the removed keyslot opens nothing"
printf 'two' | cryptsetup open --test-passphrase "$DEV" --key-file - && ok "D the others still open" || no "D others"
cryptsetup luksDump "$DEV" >/dev/null && ok "D the header after phai-luks's change is valid to cryptsetup" || no "D dump"

close_all
rm -f /root/data.bin /root/raw.bin /root/mine.bin /root/k3 /root/dump.txt
echo "== $pass passed, $fail failed"
[ "$fail" = 0 ]
