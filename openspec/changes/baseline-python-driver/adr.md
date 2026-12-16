# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-15
- Reviewer: integration-androidtv maintainers (drafted with Claude)
- Change: baseline-python-driver

## In-Force ADR Context Reviewed

- docs/adr/0001-adopt-openspec.md - the living specs describe the product, not an implementation; `docs/specs/` is frozen and spec 001 is carried into `connection-lifecycle`.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - the baseline is what the Rust driver is built against; library behaviour has to be specified because the Rust driver provides it itself.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

- Decisions about single behaviours are in `dispositions.md`. One that binds future changes beyond the migration becomes an ADR in the migration change that implements it.
