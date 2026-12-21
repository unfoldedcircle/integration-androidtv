# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-21
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: voice-by-support

## In-Force ADR Context Reviewed

No ADR is superseded; all eleven are in force. None names the voice option, so none is amended.

- docs/adr/0001-adopt-openspec.md - followed: the open changes `voice-assistant` and `shield-apps`
  are amended in place by the implementation (design D7, tasks 5.1); this change is archived after
  them.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - followed: the SDK already adds, redefines and
  removes an entity of a running device; nothing is asked of it.
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - followed, not amended:
  the machine still takes whether to ask for voice from a plain value of its `Target`, now the
  stored support instead of the option, and still connects again when it changes (design D2). A
  setup's hold is a new event of the machine, `Held`; the machine decides from it and the SDK's
  `Wanted` whether the TV is connected, still with one remote connection per TV (design D13). The
  task only publishes the TV's report in memory; nothing new is stored.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - followed: the
  crate keeps one more field of a message it already reads, the TV's Android version, in its core
  without I/O (design D12); it asks a TV only for the features the TV offers (design CSA).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - followed: the
  field the parent does not read is listed among the deliberate differences of the protocol
  crate's `PARENT.md` (tasks 1.2).
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected: voice starts
  pass the sequencer as before; the setup's hold and the report do not pass it, as they send
  nothing to the TV.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected.
- docs/adr/0011-adb-is-an-optional-further-connection-in-its-own-crate.md - not affected.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change. Where what a TV
  supports is learned, how its entities follow it, the device page of "Configure a device", how the
  setup takes the TV's report from the running driver and how stored TVs are read are decisions of
  this change's design (D1 to D13).

## Notes

What a TV supports is device information stored only by a setup: from the reading after a pairing
or a pairing again, and from what the TV reported on the driver's existing connection when the user
configures it (the maintainers' decisions of 2026-12-21).
Push-to-talk support keeps the rule of `voice-assistant` D17 (learned at the pairing and at every
connection).
