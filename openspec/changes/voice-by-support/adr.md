# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-21
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: voice-by-support

## In-Force ADR Context Reviewed

No ADR is superseded; all eleven are in force. None names the voice option, so none is amended.

- docs/adr/0001-adopt-openspec.md - followed: the open changes `voice-assistant`, `shield-apps` and
  `setup-flow` are amended in place by the implementation (design D8, tasks 6.1); this change is
  archived after them.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - followed: the SDK already offers several settings
  pages and adds, redefines and removes an entity of a running device; nothing is asked of it.
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - followed, not amended:
  the machine still takes whether to ask for voice from a plain value of its `Target`, now the
  stored support instead of the option, and still connects again when it changes (design D2). It
  compares the TV's report with its `Target` and emits store effects, as it does for push-to-talk
  support (design D1); the task writes them.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - followed: the
  crate keeps one more field of a message it already reads, the TV's Android version, in its core
  without I/O (design D9); it asks a TV only for the features the TV offers (design CSA).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - followed: the
  field the parent does not read is listed among the deliberate differences of the protocol
  crate's `PARENT.md` (tasks 1.2).
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected: voice starts
  pass the sequencer as before.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected.
- docs/adr/0011-adb-is-an-optional-further-connection-in-its-own-crate.md - not affected.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change. That the entities
  of a TV come from its record, that a connection only adds support and a setup's reading also
  removes it, the device page of "Configure a device" and how stored TVs are read are decisions of
  this change's design (D1 to D9).

## Notes

The entities of a TV follow its stored record alone, so a start needs no connection to the TV. A
connection stores what the TV reports: voice support only when it is added, push-to-talk support in
both directions (`voice-assistant` D17), the versions when they differ. Only the reading after a
pairing or a pairing again removes support (the maintainers' decisions of 2026-12-21).
