# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: device-connection (M3a)

## In-Force ADR Context Reviewed

No ADR is superseded; all eight are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - one task per TV owns its state and talks
  through channels (design D10, D12); the explicit state machine of item 4 is built here (D2,
  D3); what the SDK lacks is raised, not worked around (design "What the SDK does not provide").
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - implemented: the
  `Machine` without I/O (D2), generations (D2, D3), the Tokio task without policy (D10), the
  SDK's device lifecycle without its `Supervisor` (D3, D7), its retry model (D4), Google Cast in
  the same machine (D8), plain enums (D14). Its verification in M3 is the verification target of
  this change; the run on a Remote waits for the first build with M3c's entity (D15).
- docs/adr/0004-an-own-passive-google-cast-client.md - the client never reconnects; the machine
  owns opening, re-opening and closing it (D8). The client itself is M6a, its use M6b.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - the crate's
  classified end reasons decide what the machine does (D5); a small cloneable request handle is
  added to the crate's Tokio layer, no policy (D10); the simulated TV moves to a test crate.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - unchanged: the reads of a TV's
  certificate go through the crate's TLS setup.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected; no new
  dependency in the archive.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  the device task rebuilds no Python library. The reconnect loop of `androidtvremote2` is
  deliberately not rebuilt (D-RP-8); that difference is recorded in the protocol crate's parent
  manifest by M2.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

ADR 0003 already carries the durable decision; this change applies it. The choices made here are
tactical and stay in `design.md`: the event and effect types, the deadline query instead of timer
effects, the network seam, the verification before the mark, the search's candidate limit, the
command interface and the registry. The rule that a connection under 30 seconds counts as a
failure is the SDK supervisor's, which ADR 0003 item 4 already adopts; the spec delta states it.

ADR 0003 item 7 (plain enums, Q3c) was checked and is not reopened (D14).
