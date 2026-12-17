# Wycheproof test vectors

From Project Wycheproof, https://github.com/C2SP/wycheproof, directory `testvectors_v1`, commit
cb2308fa39a7451e03405ef4796d62dc9924d82d (2026-12-14), copied unchanged on 2026-12-16 (the owner allowed
the download). Licensed under the Apache License 2.0: see LICENSE beside this file.

Only the files for what phai-crypto has are here. `tests/wycheproof.rs` reads them; docs/cert/phai-crypto.md
quotes its results. To take a newer set, copy the same file names from a newer commit and change the commit
above.

2026-12-17 (phai-browser's side session, ช6): 18 more files from the same commit, those TLS certificates use:
ecdsa_secp256r1_sha512 (and _p1363), ecdsa_secp384r1_sha256, ecdsa_secp384r1_sha512 (and _p1363),
rsa_signature_{2048_sha384, 2048_sha512, 3072_sha256, 3072_sha512, 4096_sha256, 4096_sha384, 8192_sha256, 8192_sha384,
8192_sha512}, rsa_pss_{3072_sha256_mgf1_32, 4096_sha256_mgf1_32, 4096_sha384_mgf1_48, misc}.
