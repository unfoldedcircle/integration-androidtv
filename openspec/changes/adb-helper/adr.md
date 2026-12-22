# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-21
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: adb-helper

## In-Force ADR Context Reviewed

No ADR is superseded; all eleven are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; archived after its device
  checks.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - not affected: the crate does not use the SDK,
  and the driver is not changed.
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - the client never
  starts the helper again and never repeats a query; it classifies how the helper ends for its
  owner (design D15, D16). When the driver starts the helper, and how often it asks the shell, is
  change `adb-features`.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - followed:
  the parsers of the queries and the helper's protocol are parts without I/O under the crate's
  core, with a thin layer on the client, stated bounds and typed errors (design D1, D2, D15).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - the hash that names the dex and an
  image is SHA-256 of `aws-lc-rs`, which the crate already depends on; no crate is added.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - the dex is embedded
  as bytes; the release build needs no JDK (design D14). Its size, at most 256 KiB, adds to the
  executable once the driver links the crate (`adb-features`).
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  no Python library is rebuilt.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - relevant to
  `adb-features`, where a switch of an input or an app is one command among the key presses.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected. On a SHIELD both the SHIELD's service and the helper can list apps; which list the
  driver uses is decided in `adb-features`.
- docs/adr/0011-adb-is-an-optional-further-connection-in-its-own-crate.md - amended: item 5 names
  the helper's file as the one file the driver writes on a TV and points to ADR 0012. Its rule
  "fixed and read-only, apart from what the user asks for" is what the queries, the switches
  (design D2, D7) and the helper (design D8) are built to. Amended again on 2026-12-22: item 1 said
  that keys stay with the Android TV Remote protocol; the keys of HDMI 1 to 4 are now sent over ADB
  on a TV that needs them, and no other (design D7).

## Repository-Level ADRs Created

- docs/adr/0012-a-helper-program-on-the-tv-only-reads-and-is-a-committed-dex.md - a helper
  program of the project may run on a TV over ADB; it only reads, leaves nothing but one file, is
  never required, and is a committed dex built outside `cargo` by a pinned, verified build that
  CI repeats.

## Notes

Tactical choices stay in `design.md`: the commands and print forms of the queries (D2 to D6), the
command lines of the switches (D7), stubs instead of reflection (D9), the format of the lines
(D10), the limits of images (D11), the check of the foreground on the TV (D13), the pins of the
build (D14), the error kinds (D16), the probe commands (D19).

ADR 0012 item 2 keeps the helper read-only. The open question of the design, whether the helper
may later seek or send play and pause to a session, would change that item. The maintainers
decided on 2026-12-22 that the helper stays read-only in this version; item 2 is unchanged.

ADR 0012 was amended in place on 2026-12-22, before its first release, to say what was built:
item 3 (the helper also exits when Android's system process is gone), item 4 (for what API that
is not public is used) and its costs (what Android's own code does in the helper's process).
ADR 0011's amendment and the index rows of both were checked against the code and are unchanged.
Later that day item 1 of ADR 0011 was amended for the keys of the HDMI ports, as said above.
