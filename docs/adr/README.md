# Architecture Decision Records

An **ADR** records _one_ architectural or engineering decision, its context, and its consequences —
so the reasoning survives the people who were in the room. When a future reader asks "why on earth
did we do it this way?", the answer is an ADR, not tribal memory.

These are the project's **durable** decisions. They sit outside `openspec/` on purpose: a change is
transient (it archives), a decision is not. The OpenSpec `spec-driven-with-adr` schema writes and
reviews them here — its `adr` step walks the `Supersedes:` links before each change's design to know
what is currently in force. See [docs/workflow.md](../workflow.md) and
[openspec/README.md](../../openspec/README.md).

## Conventions

- **Path & naming:** `docs/adr/NNNN-short-kebab-slug.md`, `NNNN` zero-padded, monotonic, never
  reused and never renamed after merge (they get linked).
- **One decision per record.** If it needs two decisions, it needs two ADRs.
- **Format:** title, a small status/date/supersedes header table, then Context / Decision /
  Consequences.
- **Amended in place until the first stable release.** While the rewrite is in initial
  development, an accepted ADR that no longer fits is changed in place, and its header gets an
  `Amended` row with the date and what changed. That keeps one clean baseline for the release.
- **Immutable after the first stable release.** From then on, don't edit a decided ADR's
  substance — record a **new** ADR whose `Status` is "accepted, supersedes ADR-NNNN" and whose
  `Supersedes:` field names the prior one; leave the old file frozen. ADRs are history.
- **Keep it short.** An ADR is 10–20 minutes of writing. If it is taking an afternoon, it is
  probably a change, not an ADR.

## Index

| ADR                                             | Title                                                               | Status   |
| ----------------------------------------------- | ------------------------------------------------------------------- | -------- |
| [0001](0001-adopt-openspec.md)                  | Adopt OpenSpec (`spec-driven-with-adr`) as the spec-driven workflow | Accepted |
| [0002](0002-rewrite-in-rust-on-the-uc-sdk.md)   | Rewrite the driver in Rust on the `ucr-integration` SDK with Tokio  | Accepted |
| [0003](0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md) | One state machine without I/O owns the connections of a TV | Accepted |
| [0004](0004-an-own-passive-google-cast-client.md) | An own passive Google Cast client behind an own trait | Accepted |
| [0005](0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md) | The protocol client is a workspace crate with a core without I/O | Accepted |
| [0006](0006-aws-lc-rs-is-the-only-crypto-provider.md) | `aws-lc-rs` is the only crypto provider | Accepted |
| [0007](0007-the-release-is-a-static-musl-executable-built-on-arm64.md) | The release is a glibc executable built natively on arm64 in Debian 12 | Accepted |
| [0008](0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md) | A rebuilt Python library is a crate that tracks its parent | Accepted |
| [0009](0009-the-device-task-sequences-the-key-presses-of-a-tv.md) | The device task sequences the key presses of a TV | Accepted |
| [0010](0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md) | The SHIELD's remote service is an optional second connection in its own crate | Accepted |
| [0011](0011-adb-is-an-optional-further-connection-in-its-own-crate.md) | ADB is an optional further connection of a TV, in its own crate | Accepted |
| [0012](0012-a-helper-program-on-the-tv-only-reads-and-is-a-committed-dex.md) | A helper program on the TV only reads, and is a committed dex built outside `cargo` | Accepted |
