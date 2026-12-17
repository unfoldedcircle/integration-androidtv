# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: cast-client (M6a)

## In-Force ADR Context Reviewed

No ADR is superseded; all eight are in force. The highest number in use is 0008.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the client is an own crate without the SDK;
  requests have results (design D10, D12).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - the client never
  reconnects and reports a classified end reason (design D12); the core follows the same input
  and output style (design D2); the trait lets the device task be tested with a fake (design D13).
- docs/adr/0004-an-own-passive-google-cast-client.md - implemented: own crate, own trait, passive
  only with a test, one connection, the driver's TLS without a process-wide install, status only
  from the current session, merge, seek keeps the state, the volume step from the last status,
  64 KiB frames, bounded channels, request limits, no payloads in the log, `prost` 0.14, `oxicast`
  as reference (design D1 to D14). Its "Not verified" list becomes the device checks.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - its pattern
  is applied: wire layer, core without I/O, Tokio layer, the definition taken over and generated,
  bounds in the crate (design D1 to D4, D11). Its scope stays: Google Cast is not in the protocol
  crate; the protocol crate only gains a TLS configuration without identity (design D5).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - kept by construction: `google-cast`
  enables no provider feature and takes its configuration from the caller; the configuration
  passes `aws-lc-rs` explicitly (design D5).
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected; no new
  native dependency.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - implemented for
  `pychromecast` 14.1.1: manifest, `PARENT.md`, ported tests, the existing version check and
  skill (design D15, D16).

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

The choices of this change apply ADR 0004, 0005, 0006 and 0008 and stay in `design.md`: the
module layout, the first-answer gate of D7, the shape of the trait, the error kinds, the bounds,
the manifest entries and `atv-probe cast`. The way the Cast client gets its TLS configuration
(design D5: from its caller, built by the protocol crate) is the narrowest reading of ADR 0004
item 4 and needs no ADR. A shared TLS crate for the clients of the workspace would be one, if a
third client appears.
