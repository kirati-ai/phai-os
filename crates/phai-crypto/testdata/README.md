# Test data

`openssl-signatures.txt`: made on the test VM with OpenSSL 3.5.9 (2026-12-02): a throwaway RSA-2048
key (PKCS#1 v1.5 and PSS, SHA-256), P-256 (SHA-256) and P-384 (SHA-384) keys, all signing the
same message. Only public keys and signatures are kept; the private keys were deleted.
