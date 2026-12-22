# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-22
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: adb-features

## In-Force ADR Context Reviewed

No ADR is superseded; all twelve are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; archived after its device
  checks and after the changes it builds on (design "Order of the archives").
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - followed: the keeper publishes `watch` snapshots,
  no shared state behind locks. What the SDK lacks for private command texts is named, not worked
  around, and only the last pull request waits for it (design "What the SDK does not provide").
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - followed: ADB is a fourth
  part of the TV's machine, with its own states and generations (design D2). The helper is not a
  connection: its restarts are the keeper's (design D3).
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected; Google Cast keeps its media and its
  seek, and comes before ADB (design D8).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - followed: the
  driver uses `adb-client` as it is, but for one log line (design D10).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected; the exception for `rsa` is ADR
  0011 item 6.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - followed: no new native
  code; the size of the executable is measured (tasks 3.7).
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - followed: showing an input,
  opening an app and a user's command are commands of the device task, one at a time, each with a limit
  below the SDK's 10 s (design D6, D10).
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - followed: a
  SHIELD paired for its apps keeps the SHIELD's list, launch and banners, also with ADB (design D5).
- docs/adr/0011-adb-is-an-optional-further-connection-in-its-own-crate.md - followed: in addition and never
  instead (item 1), off by default in the advanced setup with a text on debugging (item 2), the key a
  secret that is offered only in the setup (item 4), the driver's own commands fixed (item 5), classic
  TCP only (item 7). Item 5, "its text is never logged", is not met by the SDK and by one log line of
  `adb-client` today: design D10 and Open Questions 1.
- docs/adr/0012-a-helper-program-on-the-tv-only-reads-and-is-a-committed-dex.md - followed: the helper only reads, a TV
  without it keeps working (design D4), and its file is deleted when ADB is turned off (design D12).

## Repository-Level ADRs Created

None. ADB as an optional part of a TV is ADR 0011 and ADR 0012; its place in the machine applies ADR
0003. If the maintainers choose (b) or (c) of Open Questions 1, item 5 of ADR 0011 is amended in place
with the last pull request, as `docs/adr/README.md` allows before the first stable release.

## Notes

Tactical choices stay in `design.md`: standby and retries (D2), the restarts of the helper (D3), no
polling without it (D4), the order and the names of the source list (D5), which report of the app in
front counts (D7), which media is shown (D8), the bounds of a user's command (D10), the setup (D11).
