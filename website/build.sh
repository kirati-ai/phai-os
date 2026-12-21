#!/bin/sh
# Builds Phai OS's Rust for the browser (wasm/: phai-font, phai-qr, phai-crypto from D:/Project.Rust/phai-os)
# into public/phai.wasm, then exports the site to html/ (phs in PATH or PHS=...), for the web server.
set -eu
cd "$(dirname "$0")"
PHS=${PHS:-D:/Project.Rust/phai-phs/target/debug/phs}
( cd wasm && cargo test --offline -q && cargo build --offline -q --release --target wasm32-unknown-unknown )
cp wasm/target/wasm32-unknown-unknown/release/phai_os_web_demo.wasm public/phai.wasm
"$PHS" export
echo "phai-os website: html/ ready"
