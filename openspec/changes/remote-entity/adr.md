# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: remote-entity (M3d)

## In-Force ADR Context Reviewed

No ADR is superseded; all eight are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the entity is built on the SDK's `remote`
  kind; runs live in the TV's task, reached through its channel (design D7); what the SDK lacks
  (press-and-hold: SDK #170) is raised, not worked around (design D9); pages have no
  translations by the maintainers' decision (design D11).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - applied: the
  sequencer is a pure part owned by the device task, next to the machine and the reducer; every
  key still passes the machine's gate (item 1); the task routes and executes and holds no policy
  (item 3); the remote entity's state comes from the reducer (item 6). Not reopened: the
  sequencer stays outside the machine (design D7, alternatives).
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected; Google Cast volume reaches a
  remote command only through M3c's and M6b's shared path (design D4).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - the crate
  already sends a key with a direction (`START_LONG`, `END_LONG`); nothing is added to it.
  `atv-probe` gets a `--hold` option (design D12).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected; no new dependency.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  no Python library is rebuilt.

## Repository-Level ADRs Created

- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - every command of a TV
  passes one pure sequencer in its device task; one run at a time in arrival order, an identical
  `send_cmd` resets the rest of the active one and a `stop_send` without a hold ends it (the
  API's repeat mode), a command during a held button ends the hold first; the SDK's `Hold`/`Release` (integration-rust-sdk#170) are inputs of the same sequencer;
  a started long press is ended by the task, never by a handler. Accepted by the maintainers
  on 2026-12-17.

## Notes

ADR 0009 binds beyond this change: M3c's `LONG` and `DOUBLE_CLICK` actions (recommended to become
runs), M5's voice commands (they pass the same sequencer as a run of one step), and press-and-hold
through the SDK's `Hold` and `Release` (#170), a prerequisite of this change's implementation.

Its number assumes no other open plan claims 0009 first; at
the time of writing none does (`gh pr list`, 2026-12-17).

Tactical choices stay in `design.md`: the bounds (50 names, 100 presses, 8 s), the default pause
of 200 ms, the button mapping, the pages, the planner's types.
