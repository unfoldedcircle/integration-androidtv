# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: sdk-update

## In-Force ADR Context Reviewed

No ADR is superseded; all nine are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it carries no spec delta
  (`skip_specs: true`) because nothing observable changes, and it is archived after the merge.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the SDK pinned to a revision; what the plans
  asked of the SDK (#166 to #169) is now used instead of being worked around (design D2 to D5).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - unchanged: the machine
  still drives the device lifecycle without the `Supervisor` and implements its retry model; it now
  reads the numbers and the formula from the SDK's pure `RetryPolicy` (design D2), which the ADR's
  consequences anticipated ("the SDK could expose its policy as a pure type").
- docs/adr/0004-an-own-passive-google-cast-client.md - unchanged: the Google Cast delays of the
  machine use the same policy (design D2).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected;
  the restore check uses the crate's `Identity::from_pem` through `StoredIdentity::load`.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected: the SDK's new TLS
  dependency (`reqwest` without a provider) belongs to `artwork-download`, which is not enabled.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected; the
  binary grows by 16 KB (design D1).
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  no rebuilt library changes.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

Using the SDK's retry policy applies ADR 0003; it does not revisit it. The typed attention reason
and the backup check are tactical helpers for M4 and stay in `design.md`. SDK ADR 0011 (artwork)
is the SDK's decision; M7 decides how the driver uses it (disposition D-AM-7).
