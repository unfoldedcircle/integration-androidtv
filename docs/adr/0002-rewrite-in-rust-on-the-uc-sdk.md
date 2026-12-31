# ADR 0002 — Rewrite the driver in Rust on the `ucr-integration` SDK with Tokio

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-15                                                                          |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | [migration plan](../specs/rust-migration/PLAN.md), [research](../specs/rust-migration/research.md) |

## Context

The driver is written in Python 3.11 on the `ucapi` library and ships as a PyInstaller bundle of
20 to 30 MiB on a battery-powered device whose memory is shared with the Remote's own services.

Most of its device behaviour comes from third-party libraries: `androidtvremote2` (pairing,
framing, keep-alive, reconnection, voice), `pychromecast` (thread-based, blocking) and
`google_play_scraper`. Reconnection is the dominant class of defects in the issue history, and
several of its causes sit inside those libraries where the driver cannot fix them: sends without
a result, a cached power state that is never reset, a reconnect loop that can end silently, fixed
timeouts.

Unfolded Circle now has a Rust SDK for integration drivers,
[integration-rust-sdk](https://github.com/unfoldedcircle/integration-rust-sdk) (`ucr-integration`),
built on Tokio. At the time of this decision it is unreleased (0.1.0, no tag) and its API still
changes.

## Decision

Rewrite the driver in **Rust** on **`ucr-integration`**, with **Tokio** as the only runtime.
**Actix is not used.**

1. **A rewrite, not a translation.** The behaviour of the Python driver is captured as living
   specs first; the Rust driver is built against them, and every intended difference is a spec
   delta in a change.
2. **The Android TV Remote v2 client is our own crate** in this repository's workspace, without a
   dependency on the SDK. No published Rust crate covers pairing, remote control and voice.
3. **One task per device owns that device's state**; tasks communicate through channels. Shared
   state behind locks and a re-created actor framework are not used. A lock is allowed for private
   bookkeeping of one object that is not device state and is never held across an `await`, such as the last
   refused command of an entity, which only decides a log level.
4. **The connection lifecycle is an explicit state machine**, carrying the invariants of spec 001.
   If a state machine crate is used, it is the one the SDK uses.
5. **The SDK is a pinned revision** while it is unreleased. Where it does not fit, the SDK is
   changed or its maintainers decide; the driver does not work around it. The final release waits
   for a tagged SDK release.
6. **The Rust driver lives on the long-lived `rust` branch** until it replaces the Python driver.
   The branch shares its history with `main`; the Python code is removed from it at the start.
   At the cutover `rust` is merged into `main`, and the Python driver continues on a
   maintenance branch.
   `main` stays the Python driver. It gets bug fixes and, at most, small additions. Specs, ADRs
   and the migration plan live on `rust` with the code they describe, and reach `main` at the
   cutover.
7. **Pre-releases install next to the Python driver** under their own driver id and client name.
   The final release takes over the Python driver's id, configuration and pairings, and requires
   full feature parity.

Alternatives considered:

- **Stay on Python.** Rejected: the footprint stays, and the defects that originate in the
  libraries stay out of reach.
- **Rust on Actix, as integration-home-assistant.** Rejected: the SDK is Tokio only, and an actor
  framework next to it adds a second set of runtime conventions.
- **Rust on a third-party Android TV crate.** Rejected: the candidates are unpublished or cover
  neither voice nor text input, and have single maintainers.
- **Wait for a released SDK.** Rejected: the specs, the protocol crate and the device tests do not
  depend on it, and building on the SDK early finds what it lacks while it can still change.

## Consequences

**Positive**

- One native binary; no interpreter and no bundled runtime.
- The protocol client is ours: sends have results, timeouts are ours to set, reconnection has one
  owner, and all of it is testable against a fake TV without a device.
- The driver shares runtime, logging, setup flow and test tooling with the other SDK drivers.

**Negative / costs**

- We now maintain a client for a reverse-engineered protocol, including the device quirks
  `androidtvremote2` handled over years. Its tests are ported as the reference, and a diagnostic
  CLI lets community members test devices we do not have.
- `rustls` has no legacy TLS. A TV that offers nothing newer cannot connect, and there is no
  fallback. This is tested on real devices before the design is fixed.
- Two code bases until the cutover, and a long-lived branch that has to follow `main`. A Python
  fix on `main` conflicts with its deletion on `rust` at every merge; the resolution is fixed.
- The SDK may change under us; every revision bump is deliberate work.
- Existing installations must upgrade without pairing again. The import of the Python driver's
  configuration and identities is part of the release gate.
