# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: device-store (M3b)

## In-Force ADR Context Reviewed

No ADR supersedes another; all eight are in force.

- docs/adr/0001-adopt-openspec.md - the change follows the workflow; the stored form's
  compatibility is a spec requirement, not only a design note.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the SDK's device store at the pinned
  revision; no workaround where it falls short (design "What the SDK does not provide"); the
  upgrade keeps configuration and pairings (design D5, D6).
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - the task of a TV
  receives the changes of the stored device as events and owns the policy of the mark; M3b
  offers the changes, the `Changed` flags and in-place updates tied to the identity, and
  decides no policy (design D9, D11).
- docs/adr/0004-an-own-passive-google-cast-client.md - not implemented here; M3b only stores
  the Google Cast options.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - the
  identities are checked and loaded with the protocol crate's `Identity::from_pem`, which reads
  the PKCS#1 form of the Python driver (design D4, D6).
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - no new crypto dependency; PEM
  parsing goes through the protocol crate.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not
  applicable: the store rebuilds the Python driver's own `config.py`, not a library.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

- The identity as part of the stored TV is decided already (PLAN Q6, disposition D-DC-1) and
  stated in the living spec `device-configuration`.
- The rules for the stored form (members only added, never changed in type or meaning, unknown
  members kept; design D3) bind later changes. Their observable part is the ADDED requirement
  "A backup of another version of the driver can be restored", which binds every later change
  through the specs; the rules themselves are the design of that requirement and stay in
  `design.md`.
- The file name, the set-aside naming, the import's bounds, `merge` and the API for M3a are
  tactical and stay in `design.md`.
