# Tasks

Each batch: write the specs, add the rows to `traceability.md` and `dispositions.md`, run
`npx @fission-ai/openspec@2.3.0 validate baseline-python-driver --strict`, review by a maintainer,
decide every disposition marked "Open".

## 1. Batch 1 — form

- [x] 1.1 `proposal.md`, `design.md`, `adr.md`
- [x] 1.2 Spec `command-mapping`
- [x] 1.3 Traceability and dispositions for `command-mapping`
- [x] 1.4 Review: the form of specs, traceability and dispositions is agreed
- [x] 1.5 Dispositions D-CM-1 and D-CM-2 decided

## 2. Batch 2 — connection

- [x] 2.1 Spec `connection-lifecycle`, from spec 001 (invariants INV-1 to INV-7, failure modes F1 to F11) and `src/tv.py`
- [x] 2.2 Spec `device-pairing`
- [x] 2.3 Spec `device-discovery`
- [x] 2.4 Traceability and dispositions
- [x] 2.5 Review; D-CL-1, D-CL-3, D-DP-2, D-DD-1 decided

## 3. Batch 3 — setup and stored data

- [x] 3.1 Spec `driver-setup`
- [x] 3.2 Spec `device-configuration`, with every stored format an upgrade must read
- [x] 3.3 Traceability and dispositions
- [x] 3.4 Review (D-DS-2 decided 2026-12-15; revised with the SDK on 2026-12-16)

## 4. Batch 4 — entity

- [x] 4.1 Spec `media-player-entity`
- [x] 4.2 Spec `app-launching`
- [x] 4.3 Spec `power-and-volume`
- [x] 4.4 Traceability and dispositions
- [x] 4.5 Review (D-MP-3, D-AL-4, D-PV-4 decided 2026-12-15; revised 2026-12-16)

## 5. Batch 5 — optional features

- [x] 5.1 Spec `cast-media-info`
- [x] 5.2 Spec `app-metadata`
- [x] 5.3 Spec `voice-assistant`
- [x] 5.4 Traceability and dispositions
- [x] 5.5 Review (D-CI-2, D-VA-2 decided 2026-12-15; revised 2026-12-16)

## 6. Batch 6 — protocol

- [x] 6.1 Spec `androidtv-remote-protocol`, from the source and tests of `androidtvremote2` 0.3.3
- [x] 6.2 Traceability and dispositions
- [x] 6.3 Review; D-RP-1 stays open until the device tests (narrowed 2026-12-16)

## 7. Batch 7 — runtime and release

- [x] 7.1 Spec `driver-runtime`
- [x] 7.2 Spec `packaging-release`
- [x] 7.3 Traceability and dispositions
- [x] 7.4 Review (D-DR-3 decided, D-PK-3 answered 2026-12-15; revised 2026-12-16)

## 8. Completion

- [x] 8.1 Every disposition is decided, except D-RP-1 (waits for device tests) and D-DS-15 (waits for integration-rust-sdk#166), which stay open with the maintainers' approval of 2026-12-16
- [x] 8.2 Every open issue and open pull request of the repository appears in `dispositions.md` (checked 2026-12-15; #198 and #199 are this work)
- [x] 8.3 `validate --changes --strict` passes
- [x] 8.4 `CHANGELOG.md`: no entry, nothing a user notices
- [x] 8.5 Merged to `rust` (#199), then archived (gate G1 of the migration plan)
