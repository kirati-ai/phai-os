# The shared folders' door knocked on by Linux's own SMB client: names in other letters, guessing, a forged log line
# (docs/name-rules.md). Run as root on a test machine with the kernel's cifs, never on one people use:
#   scp phai-smb smb-names-test.sh root@VM: ; ssh root@VM sh smb-names-test.sh ./phai-smb       (about half a minute)
# It serves on port 4450 with one made-up person, in /root/nt, and prints what phai-smb said to each; nothing is judged.
p=$1; d=/root/nt; rm -rf $d; mkdir -p $d/m; cd $d; modprobe cifs
printf 'kirati:%s\n' "$(printf 'right-one' | $p --hash)" > u
$p --users $d/u --port 4450 --no-wsd > log 2>&1 & sleep 1
kill -0 $! || { cat log; exit 1; }
# into IPC$: signed in, or the password refused
go() { mount -t cifs "//127.0.0.1/IPC\$" $d/m -o "ip=127.0.0.1,port=4450,vers=3.1.1,sec=ntlmssp,iocharset=utf8,user=$1,pass=$2" 2> err; r=$?; [ $r = 0 ] && umount $d/m; return $r; }
said() { grep -v connected log | grep -v gone | tail -1; }
for n in kirati Kirati "$(printf '\342\204\252irati')" "$(printf 'k\304\261rati')"; do go "$n" right-one; echo "name '$n' right password: $(said)"; done
s=$(date +%s); i=0; while [ $i -lt 9 ]; do go kirati "wrong$i"; i=$((i+1)); done; e=$(date +%s)
echo "9 mounts (each tries twice): $((e-s)) s, looked at: $(grep -c WrongPassword log), held: $(grep -c 'sign-in held' log)"
go kirati right-one; echo "then the right password: $(said)"
go "$(printf 'x\nphai-smb: forged line')" a; echo "forged lines in the log: $(grep -c '^phai-smb: forged line' log)"
kill %1
