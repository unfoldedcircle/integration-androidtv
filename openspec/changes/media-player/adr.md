# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: media-player (M3c)

## In-Force ADR Context Reviewed

No ADR is superseded; all nine are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the entity is the SDK's typed media player;
  per-TV state is kept by the registry and passed by value, not in a map behind a lock (design
  D11); the volume that cannot be cleared is raised with the SDK, not worked around (design D9).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - applied: the reducer
  of the TV's reports is a pure part owned by the device task (item 6, design D9); every command
  still passes the machine's gate, also one that sends nothing (design D6); the task routes and
  executes (item 3). Not reopened.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected; M6b adds the Cast steps to
  the planning and the media fields to the reducer (design D12).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - the crate
  is used as it is: keys with a direction, links, reports; nothing is added to it.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected; no new dependency.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected; the
  archive gains the data file `config/apps.json`.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  no Python library is rebuilt; the profiles and app tables are data of the Python driver itself.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - applied: a `LONG` is a run
  in the device task, never a sleep in a handler (item 5); M3c builds the sequencer's core with
  one run at a time (item 3) and the release of a held key before a close (item 4), which M3d
  extends (design D7).

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

ADR 0009 is applied earlier than M3d's plan assumed: its item 5 binds M3c's `LONG` action, so the
sequencer's core is built here and M3d's phases 2 and 3 keep only its additions (design D7, D12).

Considered and not recorded as an ADR: where the data the driver ships lives (profiles and
`apps.json` as files in the configuration directory, the app tables with a built-in copy; design
D3, D4). It answers the baseline's D-PK-1 and D-AL-2 for this change and is stated by the specs'
"data that ship with the driver"; it binds no later change beyond what the specs say.
