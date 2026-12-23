# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-23
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: glibc-build

## In-Force ADR Context Reviewed

No ADR is superseded; all twelve are in force. Before the first stable release an ADR is amended
in place (docs/adr/README.md).

- docs/adr/0001-adopt-openspec.md - followed: the change is planned before it is implemented,
  ADR 0007 is amended in place with an `Amended` row, and the change is archived after the merge.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - not affected: the SDK does not choose the C
  library, and nothing is worked around.
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - not affected: the
  machine's bounds of an attempt cover the lookup of a name as before (design, Bounds).
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - followed: `aws-lc-sys` builds in the
  Debian 12 image with its gcc; the bans are checked against the gnu graph (design D4). Not
  amended: its context records what spike S3 built, which stays true.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - **amended in place**
  (2026-12-23): the executable is linked to the firmware's glibc and built natively on arm64 in the
  Debian 12 image of the toolchain; static musl becomes a rejected alternative; the file name
  stays, the title changes (design D1 to D3, D5).
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected: the SHIELD's connection resolves a host name through the system as well.
- docs/adr/0011-adb-is-an-optional-further-connection-in-its-own-crate.md - not affected: the same
  for ADB.
- docs/adr/0012-a-helper-program-on-the-tv-only-reads-and-is-a-committed-dex.md - not affected:
  the dex is embedded as before.

## Repository-Level ADRs Created

- None: the decision on the release build is ADR 0007's, amended in place.

## Notes

The amendment keeps the measurements of spike S3 as history and adds those of the gnu build of
`5a11967` (design CSA). integration-home-assistant decided the same for the same reason in its
ADR 0004 (unfoldedcircle/integration-home-assistant#173).
