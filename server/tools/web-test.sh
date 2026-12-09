#!/bin/sh
# phai-web on the Server (docs/web.md), asked with raw HTTP through nc: each line says what was asked and
# what came back. Run as root on a Server whose web role is on, named office-srv, with 192.168.50.1 on its LAN,
# and two sites made in Phai Web: intranet (its own name) and wiki (the path /wiki). 2026-12-09: 34 of 34 on QEMU.
ask() { printf "$1" | nc -w 15 "${2:-127.0.0.1}" 80; }
status() { ask "$1" "$2" | head -1 | tr -d '\r'; }
field() { ask "$1" | tr -d '\r' | grep -i "^$2:" | head -1; }
n=0; bad=0
check() { n=$((n + 1)); if [ "$2" = "$3" ]; then echo "ok   $1: $2"; else echo "FAIL $1: got [$2] want [$3]"; bad=$((bad + 1)); fi; }

H='HTTP/1.1\r\nConnection: close\r\n'
check "intranet by its short name" "$(status "GET / $H""Host: intranet\r\n\r\n")" "HTTP/1.1 200 OK"
check "intranet by its whole name" "$(status "GET / $H""Host: intranet.home.arpa\r\n\r\n")" "HTTP/1.1 200 OK"
check "its first page is Phai Web's" "$(ask "GET / $H""Host: intranet.home.arpa\r\n\r\n" | grep -c 'เว็บนี้พร้อมแล้ว')" "1"
check "the server's own name: the list" "$(ask "GET / $H""Host: office-srv\r\n\r\n" | grep -c 'http://intranet.home.arpa/')" "1"
check "an address: the list too" "$(status "GET / $H""Host: 192.168.50.1\r\n\r\n")" "HTTP/1.1 200 OK"
check "a path without its slash" "$(field "GET /wiki?a=1 $H""Host: office-srv\r\n\r\n" location)" "Location: /wiki/?a=1"
check "the path's site" "$(status "GET /wiki/ $H""Host: office-srv\r\n\r\n")" "HTTP/1.1 200 OK"
check "a page that is not there" "$(status "GET /nope.html $H""Host: intranet\r\n\r\n")" "HTTP/1.1 404 Not Found"
check "the server's own name, no such path" "$(status "GET /nope $H""Host: office-srv\r\n\r\n")" "HTTP/1.1 404 Not Found"
check "/phai/ on a site's name goes to phaid" "$(ask "GET /phai/ $H""Host: intranet\r\n\r\n" | grep -c 'สถานะ office-srv')" "1"
check "/phai/ status" "$(status "GET /phai/ $H""Host: office-srv\r\n\r\n")" "HTTP/1.1 200 OK"
check "the office CA through /phai/" "$(field "GET /phai/phai-ca.crt $H""Host: office-srv\r\n\r\n" content-type)" "Content-Type: application/x-x509-ca-cert"
check "out of the folder" "$(status "GET /../../etc/passwd $H""Host: intranet\r\n\r\n")" "HTTP/1.1 400 Bad Request"
check "out of the folder, encoded" "$(status "GET /%%2e%%2e/%%2e%%2e/etc/passwd $H""Host: intranet\r\n\r\n")" "HTTP/1.1 400 Bad Request"
ln -sf /etc/shadow /srv/web/intranet/shadow.txt
check "a link out of the folder" "$(status "GET /shadow.txt $H""Host: intranet\r\n\r\n")" "HTTP/1.1 404 Not Found"
rm -f /srv/web/intranet/shadow.txt
mkdir -p /srv/web/intranet/.git && echo secret > /srv/web/intranet/.git/config && chmod -R a+rX /srv/web/intranet/.git
check "a hidden file" "$(status "GET /.git/config $H""Host: intranet\r\n\r\n")" "HTTP/1.1 404 Not Found"
rm -rf /srv/web/intranet/.git
echo private > /srv/web/intranet/private.txt && chmod 600 /srv/web/intranet/private.txt
check "a file nobody may read" "$(status "GET /private.txt $H""Host: intranet\r\n\r\n")" "HTTP/1.1 403 Forbidden"
rm -f /srv/web/intranet/private.txt
check "a POST to a site" "$(status "POST / $H""Host: intranet\r\nContent-Length: 2\r\n\r\nab")" "HTTP/1.1 405 Method Not Allowed"
check "a bad request line" "$(status "NONSENSE\r\n\r\n")" "HTTP/1.1 400 Bad Request"

# a film-sized file: a range, the whole length, 304, and it is not held in memory
dd if=/dev/urandom of=/srv/web/intranet/big.bin bs=1M count=200 2>/dev/null; chmod 644 /srv/web/intranet/big.bin
check "a range of it" "$(status "GET /big.bin $H""Host: intranet\r\nRange: bytes=100-199\r\n\r\n")" "HTTP/1.1 206 Partial Content"
check "the range's bytes" "$(ask "GET /big.bin $H""Host: intranet\r\nRange: bytes=100-199\r\n\r\n" | tr -d '\r' | sed '1,/^$/d' | wc -c | tr -d ' ')" "100"
check "the same bytes as the file" "$(ask "GET /big.bin $H""Host: intranet\r\nRange: bytes=100-199\r\n\r\n" | tr -d '\r' | sed '1,/^$/d' | md5sum | cut -c1-32)" "$(dd if=/srv/web/intranet/big.bin bs=1 skip=100 count=100 2>/dev/null | tr -d '\r' | md5sum | cut -c1-32)"
check "past its end" "$(status "GET /big.bin $H""Host: intranet\r\nRange: bytes=999999999-\r\n\r\n")" "HTTP/1.1 416 Range Not Satisfiable"
etag=$(field "HEAD /big.bin $H""Host: intranet\r\n\r\n" etag | cut -d' ' -f2)
check "HEAD says its length" "$(field "HEAD /big.bin $H""Host: intranet\r\n\r\n" content-length)" "Content-Length: 209715200"
check "the asker has it already" "$(status "GET /big.bin $H""Host: intranet\r\nIf-None-Match: $etag\r\n\r\n")" "HTTP/1.1 304 Not Modified"
rss_before=$(grep VmRSS /proc/$(pgrep -f 'phai-web serve')/status | awk '{print $2}')
start=$(date +%s)
got=$(ask "GET /big.bin $H""Host: intranet\r\n\r\n" | wc -c | tr -d ' ')
took=$(( $(date +%s) - start ))
rss_after=$(grep VmRSS /proc/$(pgrep -f 'phai-web serve')/status | awk '{print $2}')
echo "     the whole 200 MiB: $got bytes in ${took}s; phai-web's memory ${rss_before} KiB before, ${rss_after} KiB after"
check "all of it came" "$([ "$got" -gt 209715200 ] && echo yes)" "yes"
check "not held in memory" "$([ "$rss_after" -lt 20000 ] && echo yes)" "yes"
rm -f /srv/web/intranet/big.bin

# many at once, and one that sends a byte now and then
start=$(date +%s)
for i in $(seq 1 300); do (status "GET / $H""Host: intranet\r\n\r\n" > /tmp/many.$i) & done; wait
okc=$(cat /tmp/many.* | grep -c '200 OK'); rm -f /tmp/many.*
echo "     300 at once: $okc answered 200 in $(( $(date +%s) - start ))s"
check "300 at once" "$okc" "300"
# a byte now and then: the server ends it 10 s after it began (its side of the connection gone)
(printf 'GET / HTTP/1.1\r\n'; sleep 4; printf 'Host: x\r\n'; sleep 3; printf 'A: b\r\n'; sleep 30) | nc -w 40 127.0.0.1 80 >/dev/null &
sleep 2
check "a slow sender is held while it is sending (both ends)" "$(netstat -tn 2>/dev/null | grep -c '127.0.0.1:80 .*ESTABLISHED')" "2"
sleep 10
check "a slow sender is cut after 10 s" "$(netstat -tn 2>/dev/null | grep -c '127.0.0.1:80 .*ESTABLISHED')" "0"
kill %1 2>/dev/null

# the log, the numbers, the names for Phai DNS
check "the log has a line a request" "$(tail -1 /var/log/phai-web/intranet.log | awk '{print $4, $6}')" "GET 200"
sleep 3
check "today's numbers written" "$(grep -c '"intranet"' /run/phai-web/stats.json)" "1"
check "the name for Phai DNS" "$(cat /run/phai-web/names)" "intranet"
check "Phai DNS answers it with the LAN's address" "$(nslookup intranet.home.arpa 192.168.50.1 2>/dev/null | grep -A1 'Name:' | grep Address | awk '{print $2}')" "192.168.50.1"
echo "$n checked, $bad failed"
