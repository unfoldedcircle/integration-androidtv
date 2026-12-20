# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-20
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: connect-wait

## In-Force ADR Context Reviewed

No ADR is superseded; all ten are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; the open change
  `voice-assistant` is amended in place before the first release (design D5); the change is
  archived after the merge.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - followed: a wait per device is asked of the SDK
  (unfoldedcircle/integration-rust-sdk#208) and the implementation waits for it; no wait of the
  driver's own meanwhile (design D1, "What the SDK does not provide").
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - not affected: the
  machine reports its states as before; the SDK holds a command before the driver sees it, so the
  rule that a command is never kept to be sent later stands.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected: no crate is added.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected: the SDK keeps
  the order of the commands it holds, and the task's sequencer gets them as before.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected: the wait is for the Android TV Remote connection of every TV; a SHIELD is only the
  device that showed the need.

## Repository-Level ADRs Created

- None: a per-TV option and the use of the SDK's wait per device are decisions of this change's
  design (D1 to D5).

## Notes

The wait of a command for its device's connection is the SDK's (its change
`command-waits-for-connection`, #192, and #208 for a value per device); the driver chooses the value
of each TV from the user's option (design D1).
