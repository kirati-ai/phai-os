# NIST CAVP test vectors (not in git)

From NIST's Cryptographic Algorithm Validation Program (csrc.nist.gov, public domain as works of the US
government), downloaded 2026-12-17 (allowed by the owner 2026-12-16). `get.sh` downloads the five archives,
checks their SHA-256 against those of that day, and keeps here the 20 `.rsp` files `tests/nist_cavp.rs` reads
(about 12 MB, so they stay out of git):

| archive | files | what |
|---|---|---|
| shs/shabytetestvectors.zip | SHA1/256/384/512 ShortMsg, LongMsg, Monte | FIPS 180-4 (SHAVS) |
| mac/hmactestvectors.zip | HMAC.rsp | FIPS 198-1 (HMACVS), tags cut to Tlen |
| mac/gcmtestvectors.zip | gcmEncryptExtIV128/256, gcmDecrypt128/256 | SP 800-38D (GCMVS) |
| dss/186-4ecdsatestvectors.zip | SigVer.rsp | FIPS 186-4 ECDSA signature verification |
| dss/186-3rsatestvectors.zip | SigVer15_186-3, SigVerPSS_186-3 | FIPS 186-3 RSA PKCS #1 v1.5 and PSS verification |

    sh crates/phai-crypto/testdata/nist/get.sh
    cargo test -p phai-crypto --test nist_cavp -- --nocapture

Without the files the test says so and passes; `PHAI_NIST=1` makes their absence a failure (for a certificate run).
