# Test data of `adb-client`

Keys in this directory are test keys, made for these tests only. They are not used by any TV,
program or person; do not use them for anything else.

| File | Origin | Used by |
|---|---|---|
| `rsa-1024-test-key.pem` | `openssl genrsa -traditional 1024` (OpenSSL 3.6.0), PKCS#1 PEM | `src/key.rs`: a key of 1024 bits is refused |
| `rsa-2048-exponent-3-test-key.pem` | `openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -pkeyopt rsa_keygen_pubexp:3 \| openssl pkey -traditional` (OpenSSL 3.6.0), PKCS#1 PEM | `src/key.rs`: a key whose public exponent is not 65537 is refused |
