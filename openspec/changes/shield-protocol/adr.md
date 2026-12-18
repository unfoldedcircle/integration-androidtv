# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-19
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: shield-protocol

## In-Force ADR Context Reviewed

No ADR is superseded; all nine are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; archived after its device
  checks.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - not affected: the crate does not use the SDK.
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - the crate never
  reconnects and classifies how a connection ends for the owner (design D9); the driver's
  supervision of the second connection is change `shield-apps`.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - its pattern
  is followed by the new crate (design D1); its scope stays the Android TV Remote wire.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - followed: the TLS setup passes
  `aws-lc-rs` explicitly (tasks 4.1).
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected: no new
  dependency.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  the crate rebuilds no Python library. The openHAB binding is a reference, not a parent.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - relevant to `shield-apps`,
  where launches go through the device task; the crate allows one launch at a time (design D6).

## Repository-Level ADRs Created

- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - the
  SHIELD's remote service is used next to the Android TV Remote protocol, never instead of it,
  through a crate of its own, with the project's own message definitions.

## Notes

Tactical choices stay in `design.md`: the framing decoder (D3), the client identifier (D5), the
bounds, the probe commands (D13).
