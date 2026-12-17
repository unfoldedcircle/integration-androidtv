# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: cast-media-info (M6b)

## In-Force ADR Context Reviewed

No ADR is superseded, so all nine are in force. The highest number in use is 0009.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md
  - one task per TV and no shared state behind locks: the Cast session lives in the TV's task
    (design D2);
  - nothing worked around in the SDK: what the SDK lacks is listed in the design, and there is
    no gap (design "What the SDK does not provide").
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md
  - applied: the machine decides on which connection a command runs, including the fallback of
    a volume step to a key (design D3);
  - the task executes the Cast effects and holds no policy (design D2);
  - what the entity shows of Google Cast is a pure reducer (design D6 to D10);
  - late events are dropped by generation.
- docs/adr/0004-an-own-passive-google-cast-client.md
  - used through its trait only (design D1);
  - the volume step is computed from the last receiver status at the moment the step is sent
    (design D4);
  - the client's passive rule and session filter are relied on, not repeated (design D7).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not
  affected; the protocol crate gives the TLS configuration without identity (M6a).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - kept: the Cast connector gets the
  protocol crate's configuration with `aws-lc-rs` (design D1), and `fake-tv` already uses
  `aws-lc-rs`.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected; no
  native dependency.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not affected;
  `google-cast` keeps its parent record, and M6b changes nothing in the crate.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md
  - applied: seek, volume and the volume steps are runs of one step through the sequencer
    (design D4, D5);
  - the next volume step starts from the status the step before brought back;
  - a Cast request is bounded at 5 s, within the sequencer's bound.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

These choices apply ADR 0003, 0004 and 0009 and stay in `design.md`:

- the connector in the `Network` trait;
- the Cast routes of the gate;
- the binding of a Cast session to the foreground app;
- the position rules;
- the Cast volume condition;
- the simulated receiver in `fake-tv`.

The artwork through the SDK (design D11) follows the maintainers' decision of 2026-12-17 and
SDK ADR 0011. The size rules belong to the SDK (integration-rust-sdk#180), not to the driver. It
replaces a disposition (D-CI-5), not an ADR, so it needs no ADR here.

The binding of a session to an app (design D7) is behaviour and is stated in the spec delta of
`cast-media-info`. It needs no ADR.
