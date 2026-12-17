#!/bin/bash
# phai-tls's answering side (Tls::accept) against the programs people use: OpenSSL's s_client and
# curl (on Windows, Schannel). Each case is one connection to the tls-serve example; printed: what
# the client says it agreed (or why it stopped), then the server's own line for each connection.
# Run from the repository's root after `cargo build -p phai-tls --example tls-serve`:
#   bash crates/phai-tls/tools/serve-clients.sh OUTDIR [PORT]
# --ssl-no-revoke: the test certificate names no CRL, so Schannel cannot ask; the handshake is what
# is tested here (revocation is the office CA's, server/HANDOFF.md).
D=${1:?a folder for ca.pem and what the server says}
P=${2:-8461}
EXE=target/debug/examples/tls-serve
[ -x "$EXE.exe" ] && EXE=$EXE.exe
cases=(
 "openssl 1.3 AES-128 X25519|openssl s_client -connect 127.0.0.1:$P -servername localhost -tls1_3 -ciphersuites TLS_AES_128_GCM_SHA256 -groups X25519 -alpn http/1.1"
 "openssl 1.3 AES-256|openssl s_client -connect 127.0.0.1:$P -servername localhost -tls1_3 -ciphersuites TLS_AES_256_GCM_SHA384 -alpn http/1.1"
 "openssl 1.3 ChaCha20|openssl s_client -connect 127.0.0.1:$P -servername localhost -tls1_3 -ciphersuites TLS_CHACHA20_POLY1305_SHA256"
 "openssl 1.3 P-256|openssl s_client -connect 127.0.0.1:$P -servername localhost -tls1_3 -groups P-256"
 "openssl 1.3 HRR (P-384 share first, X25519 allowed)|openssl s_client -connect 127.0.0.1:$P -servername localhost -tls1_3 -groups P-384:X25519"
 "openssl 1.3 ML-KEM hybrid first (its default)|openssl s_client -connect 127.0.0.1:$P -servername localhost"
 "openssl 1.3 by IP 127.0.0.1|openssl s_client -connect 127.0.0.1:$P -tls1_3 -verify_ip 127.0.0.1"
 "openssl 1.2 only: must be refused|openssl s_client -connect 127.0.0.1:$P -servername localhost -tls1_2"
 "openssl wrong name: must be refused by the client|openssl s_client -connect 127.0.0.1:$P -servername other.example -tls1_3 -verify_hostname other.example"
 "curl (Schannel)|curl -sS --ssl-no-revoke --cacert $D/ca.pem https://localhost:$P/"
 "curl (Schannel) TLS 1.3 only|curl -sS --ssl-no-revoke --tlsv1.3 --cacert $D/ca.pem https://localhost:$P/"
 "curl (Schannel) TLS 1.2 max: must be refused|curl -sS --ssl-no-revoke --tls-max 1.2 --cacert $D/ca.pem https://localhost:$P/"
)
"$EXE" "$D" $P $(( ${#cases[@]} + 2 )) > $D/server.txt 2>&1 &
sleep 2
for c in "${cases[@]}"; do
  name="${c%%|*}"; cmd="${c#*|}"
  vh="-verify_hostname localhost"; case "$cmd" in *verify_hostname*|*verify_ip*) vh="";; esac
  case "$cmd" in
   openssl*) out=$(printf 'GET / HTTP/1.1\r\nHost: localhost\r\n\r\n' | timeout 15 $cmd -CAfile $D/ca.pem -verify_return_error $vh -ign_eof 2>&1);;
   *) out=$(timeout 15 $cmd 2>&1);;
  esac
  echo "=== $name"
  echo "$out" | grep -E "^Protocol|Cipher is|Verify return code|Verification|ALPN|Server Temp Key|Negotiated TLS1.3 group|^TLS 1.3|error|alert|KEYUPDATE|curl:" | sort -u | head -8
done
# key updates (RFC 8446 4.6.3): a line "k" is update_not_requested, "K" update_requested, which
# the server must answer with its own KeyUpdate ("<<<" below); without -ign_eof, which turns them off
for k in k K; do
  echo "=== openssl 1.3 key update $k"
  (sleep 1; printf "$k\n"; sleep 1; printf 'GET / HTTP/1.1\r\nHost: localhost\r\n\r\n'; sleep 3) | timeout 15 openssl s_client -connect 127.0.0.1:$P -servername localhost -tls1_3 -CAfile $D/ca.pem -verify_return_error -verify_hostname localhost -msg 2>&1 | grep -E "KeyUpdate|^TLS 1.3|Verify return|error"
done
wait
echo "=== the server said"; cat $D/server.txt
