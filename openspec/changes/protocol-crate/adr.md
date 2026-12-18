# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: protocol-crate (M2)

## In-Force ADR Context Reviewed

No ADR is superseded; all eight are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the protocol client is our own crate without
  the SDK; sends have results (design D7, D10).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - the crate never
  reconnects and reports a classified end reason for the machine of M3 (design D7); the core
  follows the same input/output style (design D2).
- docs/adr/0004-an-own-passive-google-cast-client.md - not part of this crate; the Cast client
  may reuse its TLS setup (design D10).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - implemented:
  scope, core without I/O, Tokio layer, bounds, typed errors, no secrets in the log
  (design D1 to D11). Amended on 2026-12-18 (items 4 to 6): the changes of `remotemessage.proto`,
  the analysis of remote service 7.1 as a reference, the settle time (design D5, D6). Amended
  again on 2026-12-18 (item 4): the full definition of service 7.1 with separate client and TV
  messages (design D17).
- docs/adr/0001-adopt-openspec.md - amended on 2026-12-18 (item 6): ADRs are amended in place
  until the first stable release.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - unchanged: the TLS setup passes
  `aws-lc-rs` explicitly (design D10).
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - implemented for
  `androidtvremote2`: manifest, ported tests, version check, agent skill (design D12 to D15).

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

The choices of this change are tactical and stay in `design.md`: the module layout, the shape of
the core's inputs and outputs, the error classification, the write limit, the manifest format,
the workflow triggers and the skill location. Two decisions are left to the maintainers and do
not need an ADR either way: which TLS alerts mean a rejected identity (D8; the spec decides) and
the app link prefix (D9; the spec delta decides).
