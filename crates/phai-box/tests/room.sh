# The machine around phai-room-try, run by crates/phai-tools/tests/side/linux.sh (docs/results/boxes-of-linux-programs-2026-12-30.md):
#   linux.sh run crates/phai-box/tests/room.sh bin/phai-bundle=... bin/phai-room-try=...
export PATH=/bin:/bb HOME=/root; mkdir -p /root /var /opt/box/try/usr/bin /opt/box/try/etc /run/user/1000 /home/me /usr/share/fonts
echo font > /usr/share/fonts/a.ttf; /bb/ifconfig lo 127.0.0.1 up; chmod 1777 /tmp
printf "root:x:0:0:root:/root:/bin/sh\nme:x:1000:1000::/home/me:/bin/sh\n" > /etc/passwd; printf "root:x:0:\nme:x:1000:\n" > /etc/group; echo "other:x:1001:1001::/:/bin/sh" >> /etc/passwd; echo x > /etc/shadow
cp /bin/phai-room-try /opt/box/try/usr/bin/; cp /bin/busybox /opt/box/try/usr/bin/true; mkdir /opt/box/try/lib; cp /lib/ld-musl-x86_64.so.1 /opt/box/try/lib/; ln -s usr/bin /opt/box/try/bin; : > /opt/box/try/.phai-bundle
cd /home/me; mkdir .ssh .config Documents Music; echo key > .ssh/id; echo s > secret; echo p > .config/person; echo rc > .bashrc; echo a > Documents/a.txt; chown -R me:me /home/me /run/user/1000; chmod 700 /run/user/1000
cat > /bin/asme <<'S'
cd /home/me; export SECRET=1 DISPLAY=:0 SSH_AUTH_SOCK=/x XDG_RUNTIME_DIR=/run/user/1000
nc -lk -p 7777 > /dev/null 2>&1 < /dev/null & N=$!
sleep 100 < secret & P=$!
sleep 1
for again in "" again; do phai-bundle run /opt/box/try /usr/bin/phai-room-try $P 7777 $again 5< secret; echo "rc $?"; done
kill -0 $P && echo "the program outside lives"; kill $P $N
echo "== refused"; phai-bundle run /home/me /bin/true; echo "rc $?"; phai-bundle run /opt/box/try /usr/bin/none; echo "rc $?"
phai-bundle run /opt/box/try /home/me/secret; echo "rc $?"
# the folders of work told in the program's own home; a link the program put in their way is not followed to the person's
H=.local/share/phai-boxes/try/home; echo "== the folders of work"; cat $H/.config/user-dirs.dirs; rm -r $H/.config; ln -s /home/me/.config $H/.config
phai-bundle run /opt/box/try /usr/bin/true; echo "rc $?"
echo "== left outside"; ls -A /home/me | sort | tr '\n' ' '; echo; ls -A Documents | tr '\n' ' '; echo; ls -A Music .config .local/share /run/user/1000
S
chmod 755 /bin/asme; su me -c 'sh /bin/asme'
echo "== as root"; phai-bundle run /opt/box/try /usr/bin/true; echo "rc $?"; ls -A /opt/box/try/usr/bin; grep -c box /proc/mounts
