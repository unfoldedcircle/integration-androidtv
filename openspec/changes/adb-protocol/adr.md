# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-20
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: adb-protocol

## In-Force ADR Context Reviewed

No ADR is superseded; all ten are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; archived after its device
  checks.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - not affected: the crate does not use the SDK.
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - the crate never
  reconnects and classifies how a connection ends for the owner (design D10); the driver's
  supervision of the further connection is change `adb-features`.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - its pattern
  is followed by the new crate (design D1); its scope stays the Android TV Remote wire.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - amended with item 5: the signature of
  classic ADB is made with the crate `rsa` (design D4). Keys are generated with `aws-lc-rs`;
  `ring` and OpenSSL stay banned.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - `rsa` and its
  dependencies are pure Rust and need nothing from the build; the size of the executable is
  measured in `adb-features`, when the driver links the crate.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  the crate is written from the protocol description of AOSP and rebuilds no Python library
  (design D1).
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - relevant to
  `adb-features`, where ADB commands of a sequence go through the device task.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - the
  pattern ADR 0011 follows for ADB.

## Repository-Level ADRs Created

- docs/adr/0011-adb-is-an-optional-further-connection-in-its-own-crate.md - ADB is used next to
  the Android TV Remote protocol, never instead of it; optional and off by default; a crate of
  its own without an ADB server; the key is a secret; `rsa` for the one signature; TLS later.

## Notes

Tactical choices stay in `design.md`: the messages (D2), the stream limit (D6), how a file is
written (D8), the liveness round trip (D9), the bounds, the probe commands (D13).

The helper program on the TV (change `adb-helper`) will need an ADR of its own: a part that is
not Rust, built outside `cargo` and run on the TV.
