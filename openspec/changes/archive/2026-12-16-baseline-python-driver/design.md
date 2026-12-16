# Design

## Context

Current State Analysis, measured against commit `bb230c3` (`main`, driver 0.10.1 plus dependency
updates):

- 13 Python modules in `src/`, 4,214 lines. The largest are `src/tv.py` (1,186 lines, the device),
  `src/setup_flow.py` (692) and `src/driver.py` (436).
- 5 test modules in `tests/`. They cover entity-id parsing, the connection state machine table,
  the artwork URL rewrite, profiles and two helpers. Nothing covers `src/tv.py`, `src/driver.py`,
  the setup flow, persistence, discovery or voice.
- `src/connection_fsm.py` (200 lines, 33 tests) is not used by the driver: nothing in `src/`
  imports it. `docs/specs/001-connection-lifecycle-state-machine.md` phases 2 and 3 are open
  (PR 155).
- Device behaviour that is not in this repository: `androidtvremote2` 0.3.3 (about 1,470 lines:
  pairing, framing, keep-alive, reconnection, voice), `pychromecast` 14.1 and
  `google_play_scraper` 1.2.7.
- 58 issues and 74 pull requests that are not dependency updates; the findings are summarised in
  `docs/specs/rust-migration/research.md` section 2.

There are no living specs and no ADR other than 0001 and 0002.

## Goals / Non-Goals

**Goals:**

- One spec per capability of the proposal, in terms a user, a Remote or a TV can observe.
- Every requirement traceable to code, an issue, a pull request or a test.
- Every known defect and open request decided, so the baseline neither turns a defect into a
  requirement nor loses it.
- Requirements precise enough to be turned into tests of the Rust driver.

**Non-Goals:**

- Changing the Python driver. Defects marked "Fix" are fixed in the Rust driver.
- Describing how the Rust driver is built. That is the design of the migration changes.
- Specifying the SDK. What the Remote sees of the Integration API itself (authentication,
  message framing, driver metadata requests) is specified in integration-rust-sdk.

## Decisions

**One baseline change, written in batches.** The capabilities belong together and are archived
together, so the living specs appear complete. Review happens per batch; the batches are commits
of one pull request. Alternative: one change per capability; rejected, because fifteen
changes with a design and tasks each add nothing.

**Intended behaviour, not bug-for-bug.** Where the Python driver has a known defect that the
migration fixes, the requirement states the intended behaviour and `dispositions.md` records what
Python does. Alternative: specify Python exactly and fix defects by later MODIFIED deltas;
rejected, because it turns defects into requirements for a while and doubles the review.

**Library behaviour is specified at the wire.** What `androidtvremote2` does becomes the
`androidtv-remote-protocol` capability, written as what is exchanged with the TV. Its tests are
the reference for scenarios. Timings that the library hard-codes are named with their values and
marked in the dispositions where they are to change.

**Data is not specified.** The app list, the contents of the shipped profiles and the translated
texts are data. A spec states that they exist, their format, and one or two scenarios as examples.

**Two companion files.** `traceability.md` and `dispositions.md` sit next to the artifacts of the
schema. They are working documents of this change and are archived with it; the living specs do
not refer to them.

**Batches.**

| Batch | Capabilities |
|---|---|
| 1 | `command-mapping` |
| 2 | `connection-lifecycle`, `device-pairing`, `device-discovery` |
| 3 | `driver-setup`, `device-configuration` |
| 4 | `media-player-entity`, `app-launching`, `power-and-volume` |
| 5 | `cast-media-info`, `app-metadata`, `voice-assistant` |
| 6 | `androidtv-remote-protocol` |
| 7 | `driver-runtime`, `packaging-release` |

## Risks / Trade-offs

- [A requirement describes what the code looks like, not what it does] → Requirements are checked
  against the rule "could the implementation change without this changing?"; source locations
  appear only in `traceability.md`.
- [Behaviour inside a library is missed] → Batch 6 is written from the library's source and tests,
  not from how the driver calls it.
- [A defect is specified as intended behaviour by accident] → Every requirement that differs from
  Python has a disposition, and the review of a batch reads the dispositions first.
- [The baseline misses a fix made to the Python driver] → `main` gets bug fixes and, at most,
  small additions. A fix there that matters for the Rust driver is recorded on `rust` as an issue
  or a disposition, and a spec delta where it changes intended behaviour.
- [Device-specific behaviour cannot be verified] → A requirement that rests on one report names it
  in the traceability; it is confirmed on the test devices (SHIELD, onn, Chromecast) or through the
  diagnostic CLI when the Rust driver is tested.

## Migration Plan

Nothing is deployed. Verification of this change is `openspec validate --strict` and the review of
each batch by a maintainer. The requirements are verified against an implementation in the
migration changes.
