# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-19
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: sdk-update-2

## In-Force ADR Context Reviewed

No ADR is superseded; all ten are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; ADR 0003 and the open changes
  `device-connection`, `voice-assistant` and `shield-apps` are amended in place before the first
  release (item 6); the change is archived after the merge.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - followed: what the SDK lacked for #108 (D-CL-1)
  and for `pair_shield` was asked of the SDK and is now used, not worked around (design D1, D3).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - unchanged: the machine
  reports its states as before and keeps its injected random sample (design D6); the SDK holds a
  command before the driver sees it, so the machine's rule that a command is never kept to be sent
  later stands. Amended only in the name of the SDK's test client (design D5).
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected: no crate is added.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected: the SDK keeps
  the order of the commands it holds, and the task's sequencer gets them as before.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected; `pair_shield` is listed for SHIELDs only (design D3).

## Repository-Level ADRs Created

- None: the change follows the SDK and adopts what it provides.

## Notes

The wait of a command for its device's connection is the SDK's decision (its change
`command-waits-for-connection`); the driver keeps its default (design D1).
