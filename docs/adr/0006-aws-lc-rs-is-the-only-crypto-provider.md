# ADR 0006 — `aws-lc-rs` is the only crypto provider

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-16                                                                          |
| **Amended**    | 2026-12-20: item 5, the signature of classic ADB is made with the crate `rsa` (change `adb-protocol`, design D4; ADR 0011); 2026-12-21: item 5, `rsa` also reads and writes the key's PKCS#1 and PKCS#8 forms, and the signature is blinded with random numbers of `aws-lc-rs` (change `adb-protocol`, design D3, D4) |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0004, ADR 0005; [migration plan](../specs/rust-migration/PLAN.md) §6, spikes S1 and S3; baseline disposition D-RP-1; SDK ADR 0007 (the driver installs the crypto provider) and SDK change `media-artwork` |

## Context

The driver speaks TLS to the remote service and the pairing service of a TV, to Google Cast
(ADR 0004), and optionally to the internet: the Play Store lookup, and images through the SDK.
All of it uses `rustls`. `rustls` needs a crypto provider, and exactly one should be in the tree:
- With two providers compiled in, `rustls` cannot pick a default from its features, and every
  configuration built without an explicit provider depends on which one was installed first.
- Two providers also mean two cryptographic libraries to build, audit and keep current.

The candidates are `aws-lc-rs` and `ring`.

- **`ring`.** `rustls` 0.23.48 deprecated its provider: `crypto::ring::default_provider()`
  carries `#[deprecated(since = "0.23.48", note = "no support for post-quantum algorithms")]`
  (`rustls` 0.23.49, `src/crypto/ring/mod.rs:32`).
- **`aws-lc-rs`.** It is the default provider of `rustls` and the one `rcgen` needs to generate
  RSA keys, which the client identity is (2048 bits). It builds C code (`aws-lc-sys`).
- **The SDK** leaves the choice to the driver: with its `tls` feature the driver installs the
  provider (SDK ADR 0007). Its planned artwork download uses `reqwest` with
  `rustls-no-provider`.

Spike S1 used `aws-lc-rs` for the client, the simulated TV and `rcgen`. Spike S3 cross-built a
skeleton driver (the SDK at `b4295f0` with the protocol crate) for `aarch64-unknown-linux-musl`
natively in an Alpine container: `aws-lc-sys` built without changes (gcc 15.2). The static,
stripped executable is 9.2 MB, or 7.8 MB with LTO and one codegen unit. The build with the
Remote's Buildroot toolchain (gcc 10.3, glibc 2.33) is not tried yet.

## Decision

1. **`aws-lc-rs` is the only crypto provider in the driver and its tools.** Every dependency that
   uses `rustls` is taken with `default-features = false` and either `aws_lc_rs` or no provider.
2. **The driver installs `aws-lc-rs` as the process default** at the start of `main`, before the
   SDK or an HTTP client builds a TLS configuration. Its own clients (the protocol crate, the
   Google Cast client) also pass the provider explicitly, so a test or a tool does not depend on
   the process default.
3. **CI checks the dependency graph that is built,** not the lock file. A check (for example
   `cargo deny` with `ring`, `openssl-sys` and `native-tls` banned, or `cargo tree -i` per target)
   fails when one of them is built for the Remote or for `atv-probe`. The lock file lists `ring`
   today as an optional dependency of `rustls-webpki` that nothing activates; it is not compiled.
4. **A dependency that cannot do without `ring` or OpenSSL is not taken.** For example
   `oxicast`, which ADR 0004 rejects for this reason.
5. **One signature is made outside the provider.** Classic ADB authorises a client by an RSA
   PKCS#1 v1.5 signature with the SHA-1 prefix, which `aws-lc-rs` does not create. The crate
   `adb-client` makes it with the crate `rsa`, 0.10 or later (ADR 0011), blinded with random
   numbers of `aws-lc-rs`. `rsa` is not a `rustls` provider; besides the signature it only reads
   and writes the key's PKCS#1 and PKCS#8 forms. Keys are generated, random numbers drawn and TLS
   is done with `aws-lc-rs`.

### Alternatives considered

- **`ring`.** Rejected: deprecated as a `rustls` provider, and no RSA key generation through
  `rcgen`.
- **Both, each where a crate wants it.** Rejected: an undefined process default, two
  cryptographic libraries, and more to build for the Remote.
- **OpenSSL through `native-tls`.** Rejected: a second TLS stack and a C library that has to
  match the firmware.
- **The FIPS variant of `aws-lc-rs`.** Not needed; it adds build requirements.

## Consequences

**Positive**

- One TLS stack and one cryptographic library, which the SDK, `rcgen`, the protocol client and
  the Cast client agree on.
- New dependencies are checked against the rule in CI, not by reading.

**Negative / costs**

- `aws-lc-sys` needs a C compiler for the target in every build. It works natively on arm64;
  the cross-build with the Buildroot toolchain is part of spike S3.
- **Post-quantum key exchange.** `aws-lc-rs` offers it, and `rustls` puts a hybrid key share in
  the TLS 1.3 ClientHello by default, which makes the ClientHello larger. Android's TLS stack
  (BoringSSL) is expected to accept it; that is not verified on a TV. A TV that cannot handle a large ClientHello would show up in the `atv-probe` reports
  of D-RP-1. If one does, the key exchange groups of our own clients can be limited without
  changing the provider.
