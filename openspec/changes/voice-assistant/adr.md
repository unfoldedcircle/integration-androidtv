# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-18
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: voice-assistant (M5)

## In-Force ADR Context Reviewed

No ADR is superseded; all nine are in force. Until the first stable release an ADR is amended in
place (ADR 0001 item 6, `docs/adr/README.md`).

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged, and after the unarchived changes whose requirements it modifies.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the entity, the session, the abort and the time
  limit are the SDK's, used as they are; the SDK needs no change for 16 kHz (design "What the SDK
  does not provide"); the task's voice session is reached through its channel and a `watch`, no
  shared state behind a lock (design D4–D6).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - applied: the format
  check and the trigger choice are pure (design D1, D2); the task executes the start and holds the
  open voice session (item 3); the machine's gate answers a voice start as any command; the wait
  for a connection is in the handler, not in the machine (design D6); the machine decides when the
  TV's push-to-talk support is stored, the task writes it, and the hooks redefine the entity
  (design D16, D17). Not reopened.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - **amended in
  place in this change, item 6:** the settle time is 100 ms by default (was 200 ms), and the driver
  takes it from the TV's device profile (maintainers' decision 4 of 2026-12-18; design D11). The
  `Amended` row names the change. The crate's `Requests` handle gains the voice requests it
  already has on `Session` (design D4); the scope of item 2 is unchanged.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected; no new dependency.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not affected: the
  driver uses the crate's raw voice mode, which differs from the parent on purpose (listed in
  `PARENT.md` by the change protocol-crate); nothing new differs.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - applied as its Notes
  foresaw: the voice start is a run of one step through the sequencer (design D4); as item 4 does
  for a long press, the task, not the handler, ends the TV's voice session (design D5). The audio
  does not pass the sequencer: it is not a key press and its order with keys does not matter
  after the start (design D4, alternatives).

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

Considered and not recorded as a new ADR: "the task owns the TV's voice session" (design D5). It
applies ADR 0009 item 4 to the voice session rather than deciding something new, and it binds only
the voice entity. The settle time per profile is tactical data (design D11); its default is the
fact ADR 0005 item 6 states, amended here.
