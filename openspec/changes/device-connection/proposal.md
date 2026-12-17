# Proposal

## Why

The connection to a TV was the part of the Python driver that failed most often: three
reconnection mechanisms that did not know of each other (D-CL-16), two retry policies (D-CL-3),
transient TLS errors taken for a lost pairing (D-CL-7), a new address taken from a device of the
same name (D-CL-9) and a reconnection that could end silently (D-CL-10). ADR 0003 decides how the
Rust driver avoids all of that: one state machine without I/O per TV owns its connections and
drives the SDK's device lifecycle. The protocol crate of M2 now reports classified end reasons,
and M3b stores the TVs; M3a is the piece between them, and M3c (entities), M4 (setup), M5 (voice)
and M6b (Google Cast) build on it.

## What Changes

- **The connection state machine of ADR 0003** in the driver crate: one `Machine` per TV, pure
  (`on_event(event, now) -> effects`, a `deadline()` for the next tick, jitter injected), with a
  generation per remote attempt, search, identification and Google Cast attempt. It decides
  when to connect, retry, wait, search and stop, the mark "needs pairing", what the SDK is told
  (`Connecting`, `Connected`, `Unreachable`, `Disconnected`), and whether a command can be sent.
- **One Tokio task per TV** that turns the SDK's `wanted`/`woken` signals, results of attempts,
  reports of the TV, commands and changes of the stored TV into events, and executes the effects.
  It holds no policy. The SDK's `Supervisor` is not used (ADR 0003 item 4).
- **The retry model of the SDK's `Supervisor`, re-implemented in the machine:** at once first,
  then 0.5 s doubling to 30 s, shortened by up to a fifth, at least 50 ms between attempts, at
  once after a wake and after a connection that was up 30 s, a 10 s limit per attempt, no
  attempt after a rejected identity until a Remote starts to use the TV again or it is paired
  again.
- **The end reasons of the protocol crate** (`Error::kind()`) decide what follows: a rejected
  identity stops and marks the TV "needs pairing" (stored through M3b, removed after the next
  success); everything else is retried. Before the mark is set, the certificate of the device at
  the address is read: another device there is not a pairing problem.
- **The search for a new address** after 30 s without success, every 30 s, through the SDK's
  discovery; an address is taken only from the device whose certificate carries the TV's
  identifier (D-CL-9), stored, and tried at once.
- **Commands from entity handlers** go to the TV through the task: a bounded queue with a reply
  per command. The machine answers at once when there is no usable connection ("service
  unavailable") or the TV needs pairing ("conflict"). M3c sends keys and app links through it.
- **A registry of device tasks** that follows the SDK's device store: a task per stored TV, a
  changed record passed on, a removed TV closed and its SDK device removed, all tasks closed at
  shutdown, a task that panics restarted within a bound. Entities are added through a hook that
  M3c fills.
- **Google Cast states in M3a, the connection in M6b** (decided by the maintainers on
  2026-12-17): the machine's Google Cast part (its states,
  events, effects, retry and the rule that it follows the remote connection) is implemented and
  tested here; the Google Cast client, the executor of its effects and the option wiring come
  with M6b. Until then no Google Cast connection is opened.
- **Missing manufacturer and model** of a stored TV are completed from the TV on connection
  (`device-configuration`, "Missing device information is completed from the TV").
- **A small addition to the protocol crate:** a cloneable handle to send requests on a session,
  so that a command does not hold the task while it is written.

Not in M3a: entities, their attributes and the reducer of what the TV reports (M3c); the setup
and pairing (M4); voice (M5); the Google Cast client and media information (M6a, M6b); the store,
the import and the damaged-file handling (M3b).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `connection-lifecycle`:
  - MODIFIED "A short interruption does not make entities unavailable": the immediate attempt
    follows a connection that was up for 30 seconds or more, as in the SDK's supervisor
    (ADR 0003 item 4).
  - ADDED "A connection that ends soon counts as a failed attempt".
  - ADDED "Another device at the address is not a pairing problem".
  - ADDED "An address that was found is tried at once".

  Everything else in this change implements requirements that exist already.

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `b4295f0`, Integration API 0.20.1,
model `uc_api` 0.24.0): the events `connect`, `disconnect`, `enter_standby`, `exit_standby`,
`subscribe_events` and `unsubscribe_events` decide whether a TV is wanted; `entity_change` carries
the state `UNAVAILABLE` and the states the entities had; `entity_command` results use 503
(service unavailable) and 409 (conflict). The driver calls no message directly.

**Stored data and upgrades.** The driver writes three things into the stored TV of M3b, each in
place: the address after a search, the mark "needs pairing", and manufacturer and model when
they were missing. Nothing else is written; identities and entity identifiers are not touched.
An imported TV with the mark of the Python driver (`auth_error`) keeps it and is tried once when
a Remote uses it, as the living spec says. A TV imported without manufacturer gets it at its
first connection.

**New dependencies.** None. Jitter comes from the standard library's `RandomState`, as in the
SDK's supervisor. The driver crate takes `androidtv-remote` (workspace), and as development
dependencies `proptest` (MIT OR Apache-2.0) and `tokio`'s `test-util` feature, both already in
the workspace.

**Code.**
- `crates/intg-androidtv/src/device/`: machine, retry policy, task, network seam, commands,
  registry.
- `crates/intg-androidtv/src/main.rs`: starts the registry on the store of M3b and stops it at
  shutdown.
- `crates/androidtv-remote/src/session.rs`: a cloneable request handle.
- The simulated TV of the protocol crate's tests moves into a workspace crate for tests only, so
  that the driver's tests use it too.

**Dependencies between changes.** M2 (#216) must be merged first. The task and the registry need
the stored TV of M3b (`device-store`, planned in parallel); the machine does not and can start at
once. The interface M3a assumes from M3b is listed in `design.md` (D11).
