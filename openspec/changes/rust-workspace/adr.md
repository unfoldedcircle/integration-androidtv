# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-16
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: rust-workspace (M1)

## In-Force ADR Context Reviewed

No ADR is superseded; all eight are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow: proposal, specs, design,
  ADR review, tasks; archived after the implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - Tokio and the `ucr-integration` SDK at a
  pinned revision; the Rust driver on the `rust` branch; pre-releases next to the Python driver.
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - not implemented here
  (M3); nothing in M1 constrains it.
- docs/adr/0004-an-own-passive-google-cast-client.md - not implemented here (M6).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - the
  protocol crate stays a separate workspace crate; M1 only moves its dependency versions into
  the workspace.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - implemented by the provider install
  in the driver's `main` and by the `cargo deny` bans (design D1, D6).
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - implemented by the
  release profile, the `cortex-a55` target setting and the arm64 build job (design D3, D5).
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not
  implemented here (M2).

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

The design's choices are tactical and stay in `design.md`:
- the crate name;
- one `driver.json` rewritten by the packaging;
- the version derivation;
- `cargo deny` and `cargo-about` configuration;
- the header check;
- the workflow split.
