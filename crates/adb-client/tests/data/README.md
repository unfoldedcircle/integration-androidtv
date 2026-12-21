# Test data of `adb-client`

Keys in this directory are test keys, made for these tests only. They are not used by any TV,
program or person; do not use them for anything else.

| File | Origin | Used by |
|---|---|---|
| `rsa-1024-test-key.pem` | `openssl genrsa -traditional 1024` (OpenSSL 3.6.0), PKCS#1 PEM | `src/key/mod.rs`: a key of 1024 bits is refused |
| `rsa-2048-exponent-3-test-key.pem` | `openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -pkeyopt rsa_keygen_pubexp:3 \| openssl pkey -traditional` (OpenSSL 3.6.0), PKCS#1 PEM | `src/key/mod.rs`: a key whose public exponent is not 65537 is refused |
| `rsa-2048-test-key.pem` | `openssl genrsa -traditional 2048` (OpenSSL 3.6.0), PKCS#1 PEM. Not the form the `adb` program writes its `adbkey` in, which is PKCS#8 (`PEM_write_PrivateKey` in AOSP's `client/auth.cpp`), but one it reads (`PEM_read_RSAPrivateKey`); the crate reads both | `src/key/public_form.rs`, `src/key/signature.rs`: the key of the two files below |
| `rsa-2048-test-key.pub` | The public form of `rsa-2048-test-key.pem` with the name `adb-client-test`, calculated with Python 3.11 integers (`n0inv = -pow(n, -1, 2**32) % 2**32`, `rr = pow(2, 4096, n)`) and `base64.b64encode` from the modulus that `openssl rsa -noout -modulus` prints. Not written by the `adb` program | `src/key/public_form.rs`: the public form of a PKCS#1 key, with its Base64 and its name |
| `rsa-2048-test-key.token-signature.bin` | The 256 bytes of `openssl pkeyutl -sign -inkey rsa-2048-test-key.pem -pkeyopt digest:sha1` (OpenSSL 3.6.0) over the 20 bytes `10 11 … 23` as the digest: the operation the `adb` program does with its library (`RSA_sign` with `NID_sha1` over the token). Not created by the `adb` program | `src/key/signature.rs`: the signature of a token |
| `aosp-rsa-2048-public-key.bin` | See below | `src/key/public_form.rs`: Android's RSA public key structure has the exact bytes of AOSP |

## `aosp-rsa-2048-public-key.bin`

The 524 bytes of the array `kKey2048` ("2048 RSA test key") of the Android Open Source Project:
`libcrypto_utils/tests/android_pubkey_test.cpp` in `platform/system/core`, branch `main` at commit
`a3b721a32242006b59cb12bd62c9133632af3a2d`, taken on 2026-12-21 from
<https://android.googlesource.com/platform/system/core/+/refs/heads/main/libcrypto_utils/tests/android_pubkey_test.cpp>.
Copyright (C) 2016 The Android Open Source Project, licensed under the Apache License, Version 2.0
(<http://www.apache.org/licenses/LICENSE-2.0>). The bytes are unchanged; only the form changed,
from a C array to a binary file.

It is Android's RSA public key structure of a public key, as AOSP's `android_pubkey_encode`
writes it: that test encodes the key and compares the result with this array. The `adb` program
writes the Base64 text of the same structure to its `adbkey.pub`. AOSP has no private key for it;
the test here takes the modulus from the structure and calculates the rest.
