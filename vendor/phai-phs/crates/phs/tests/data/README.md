# Test data for phs::php::openssl (2026-12-14)

Made by PHP 8.2's openssl (OpenSSL 3) as the ERP's tests/e2e/08-accounting.php makes its e-Tax certificate: a throwaway
RSA-2048 key, a self-signed certificate (C=TH, O=บริษัท ทดสอบ จำกัด, CN=E2E Test Co, serial 777, 30 days), exported with
`openssl_pkcs12_export(..., 'p12-pass')` (PBES2: PBKDF2-HMAC-SHA256 + AES-256-CBC, MAC SHA-256).

- `test.p12`: the file
- `test-p12-read.json`: what `openssl_pkcs12_read($p12, $certs, 'p12-pass')` gave (`cert` and `pkey` PEM)
- `test-x509-parse.json`: `openssl_x509_parse($certs['cert'])`
- `test-sign-sha512.hex`: `openssl_sign('<x>ไผ่</x>', $sig, $pkey, OPENSSL_ALGO_SHA512)`

With the wrong password PHP gives false; `openssl_verify` of the signature with the certificate gives 1.
The key signs nothing else and is kept only here, for the tests.

Older files of the same key and certificate, made with OpenSSL 3.5.4 (Git for Windows' `openssl pkcs12 -export`):
- `test-3des.p12`: `-keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1` (both under 3-key 3DES, MAC SHA-1)
- `test-legacy.p12`: `-legacy` (certificates under pbeWithSHA1And40BitRC2-CBC, the key under 3DES): what Windows exports
