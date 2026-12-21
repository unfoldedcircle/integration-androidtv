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
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - not affected: the
  machine still takes whether to ask for voice from a plain value of its `Target`, now the stored
  support instead of the option, and still connects again when it changes (design D2). It learns
  nothing about voice.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected:
  the crate is unchanged; it asks a TV only for the features the TV offers (design CSA).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected: voice starts
  pass the sequencer as before.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected.
- docs/adr/0011-adb-is-an-optional-further-connection-in-its-own-crate.md - not affected.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change. Where voice
  support is learned and how stored TVs are read are decisions of this change's design (D1 to D5).

## Notes

Voice support is device information learned only in the setup (the maintainers' decision of
2026-12-21); push-to-talk support keeps the rule of `voice-assistant` D17 (learned at the pairing
and at every connection).
