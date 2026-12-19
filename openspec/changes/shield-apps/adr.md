# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-19
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: shield-apps

## In-Force ADR Context Reviewed

No ADR is superseded; all ten are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; archived after its device
  checks.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - followed: the keeper publishes a `watch`
  snapshot, no shared state behind locks; what the SDK lacks for kept images is
  unfoldedcircle/integration-rust-sdk#193, and the banners wait for it instead of a workaround
  (design D6, "What the SDK does not provide").
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - followed: the SHIELD's
  connection is a third part of the TV's machine, with its own generations (design D2).
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected; the SHIELD part is modelled on
  the Cast part.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected:
  the crate `shield-remote` is used as it is.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected: the TLS of the crate and
  the SDK's download already use `aws-lc-rs`; no dependency is new.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - followed: a launch through
  the SHIELD is a command of the device task, one at a time (design D5).
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - followed:
  used only for the apps and the launch, optional, the Android TV Remote connection unaffected;
  the identity stored as a secret with a client identifier per TV pairing (design D9).

## Repository-Level ADRs Created

None. The SHIELD's connection in the TV's machine applies ADR 0003 and ADR 0010; the source list,
the update strategy, the launch fallbacks and the use of the SDK's kept images are decisions of
this change's design.

## Notes

Tactical choices stay in `design.md`: the update strategy (D4, analysis A), the launch fallbacks
(D5), the banners kept by the SDK (D6, analysis B), the setup pages and the menu action (D7, D8), the stored member (D9).
