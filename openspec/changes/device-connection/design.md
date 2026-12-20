# Design

## Context

See proposal.md for why. Constraints: ADR 0003 (one machine without I/O per TV owns the remote
service and Google Cast connections, a generation per attempt, a Tokio task executes the effects,
the SDK's device lifecycle is driven directly without its `Supervisor`, plain enums), ADR 0002
(one task per device, channels, no shared state behind locks), ADR 0004 (the Google Cast client
never reconnects; its owner opens and closes it), ADR 0005 (the protocol crate never reconnects
and reports classified end reasons), ADR 0006 (one crypto provider; nothing new here). The living
spec `connection-lifecycle` is the contract; `media-player-entity` ("The state is known as soon
as the Remote uses the entity"), `command-mapping` ("The result of a command tells whether it was
sent"), `cast-media-info` ("Google Cast follows the remote connection", "never blocks"),
`device-configuration` ("Changes are stored when they happen", "Missing device information is
completed from the TV") and `device-pairing` ("A TV is identified by the address in its
certificate") constrain it too.

### Current State Analysis

Measured against `rust` at `6274256` (#215), the protocol crate of M2 at `feat/protocol-crate`
`0e6963c` (PR #216, in review), the SDK at `b4295f0`, and the Python driver on `main` at
`7a498bb`.

**What M3a replaces from the Python driver** (`src/tv.py`, `src/driver.py`) and its library
`androidtvremote2` 0.3.3 (`androidtv_remote.py`):

| Python | Where | What it does | In M3a |
|---|---|---|---|
| Connect loop | `tv.py:490-590` | A lock against parallel calls, 10 s per attempt (`:64`), retries until success; `InvalidAuth` ends it | The machine's attempts (D3, D4) |
| First-connection backoff | `tv.py:66-69`, `:416-422`, `:631-646` | 0.5 s × 1.5 up to 30 s, attempt time deducted (D-CL-3) | One policy, the SDK's (D4) |
| Reconnect after a loss | `androidtv_remote.py:294-329`, called at `tv.py:579` | The library's own task, 0.1 s × 2 up to 30 s; `InvalidAuth` ends it silently except a callback (D-CL-3, D-CL-10, D-RP-8) | The same machine (D3); the crate never reconnects (ADR 0005) |
| Search by name | `tv.py:647-675` (every 10th failed first attempt), `:677-697` and `:834-845` (after a loss: after 30 s, every 30 s) | Takes the address of a device with the same name (D-CL-8, D-CL-9, #109) | Search after 30 s, every 30 s, by certificate identifier (D6) |
| Name and identifier from the certificate | `tv.py:247-317`, `androidtv_remote.py:344-361` | Opens TLS to the pairing port and reads the TV's certificate; the identifier is the MAC without colons | The same read, for the search and before the mark (D5, D6) |
| Google Cast | `tv.py:592-622`, `:699-713` | `pychromecast` on an executor thread, opened after each connect, with its own threads and retries (D-CL-16) | Designed into the machine; executed by M6b (D8) |
| Auth error mark | `driver.py:184-194` | Sets `auth_error`, stores it, entities unavailable; cleared only in a loop over entities (D-CL-6) | Mark stored and removed by the machine (D5) |
| Address change | `driver.py:196-203` | Stores the address the search found | Store effect (D11) |
| Who connects | `driver.py:46-89` (`connect`, `disconnect`, standby), `:91-147` (subscribe, unsubscribe) | Every configured TV on connect and wake; disconnect on standby and on unsubscribe (D-CL-14, D-CL-15) | The SDK's `wanted`/`woken` (D3, D10) |
| Entities on connect/disconnect | `driver.py:150-182` | `UNAVAILABLE` on every disconnect, also on standby (D-CL-5, D-CL-14) | `set_connection` and the SDK's entity rules (D7) |
| Command results | `tv.py:129-170` | 503 while not connected, 409 after an auth error, 400 for an unknown key | The machine answers 503/409 at once (D9) |
| Device per configuration | `driver.py:277-318`, `:392-436` | Creates a device object per stored TV; connects on events | The registry (D12) |

**The Rust driver today.** `crates/intg-androidtv/src/main.rs:10-27` starts the integration with
the metadata and installs the crypto provider; `src/lib.rs:10-29` has the metadata only. No
devices, no store, no entities. Dependencies (`Cargo.toml:12-16`): `rustls`, `tokio`, `tracing`,
`ucr-integration` (default features).

**The protocol crate after M2** (`crates/androidtv-remote`, PR #216):

- `Session::connect(host, port, identity, options)` (`src/session.rs:106`) returns a ready
  session or an `Error`; TCP and TLS within `options.timeout`, then "remote start" within the
  core's 10 s (`src/core/session.rs:32`).
- `Session::info()` (`:153`): device info (manufacturer, model) and the TLS info with the TV's
  certificate. `Session::state()` (`:160`): a `watch` of power, current app and volume.
- `Session::key`, `Session::launch_app` (`:169`, `:181`) take `&self`; `Session::closed`
  (`:228`) takes `&mut self` and returns the end reason. **Gap:** the session is not cloneable,
  so a command in flight and the wait for the end cannot be held by different futures of one
  task without a lock. D10 adds a cloneable request handle.
- `Error::kind()` (`src/error.rs:114`, enum at `:91`): `IdentityRejected`, `Unreachable`, `Lost`,
  `Protocol`, `InvalidRequest`, `RequestTimedOut` (and the pairing kinds).
- `tls::connect` (`src/tls.rs:115`) and `DeviceCertificate::parse`/`device_id`
  (`src/device_cert.rs:54`, `:78`) read a TV's certificate; `atv-probe` already does this on the
  pairing port.
- Bounds of the crate: command queue 16 (`src/session.rs:42`), write limit 10 s (`:38`), close
  limit 1 s (`:403`), 16 s idle (`src/core/session.rs:29`).
- The simulated TV is an integration-test file of the crate (`tests/fake_tv.rs`), not usable from
  the driver's tests.

**The SDK** (`b4295f0`):

- `DeviceConnection` (`device.rs:26`): `Connected`, `Connecting`, `Disconnected`, `Unreachable`;
  `hides_entities` (`:43`): `Unreachable` hides, `Connecting` keeps what was shown,
  `Connected`/`Disconnected` show the kept attributes.
- `DeviceHandle::set_connection` (`:217`, async through the engine's bounded channel),
  `wanted()` (`:242`), `Wanted::changed` (`:331`), `Wanted::woken` (`:361`); a wake and the
  change to wanted arrive together; a removed device ends both with `Error::Stopped`.
- `Supervisor` (`supervisor.rs`): constants `:102-112` (0.5 s, 50 ms, 30 s, stable 30 s,
  jitter 0.2), the loop `:204`, the delay from the attempt's start or the connection's end
  (`:291`), `settled` that keeps `Unreachable` when a Remote leaves during a delay (`:305`),
  `delay()` (`:342`), jitter from `RandomState` (`:349`).
- Device store (`config/devices.rs`): `DeviceConfig` (`:38`), `DeviceChange` (`:72`),
  `update(id, change)` in place (`:251`), `changes()` starting with `Added` for every stored
  device (`:437`).
- Discovery: `IntegrationHandle::discovery()` (`integration.rs:813`), `Discovery::find`
  (`discovery/mod.rs:346`), a test provider via `mdns_discovery` (`integration.rs:407`).
- `RemoteSimulator` (`ucr-integration-testing/src/lib.rs:245`); paused time only around a wait.

## Goals / Non-Goals

**Goals:**

- Every requirement of `connection-lifecycle` (with this change's delta) is decided by the machine
  and covered by a test against the machine, or against the task with the SDK's test client.
- The invariants of ADR 0003 hold by construction and are property-tested.
- M3c, M4, M5 and M6b get stable seams: commands, a view of what the TV reports, hooks for
  entities, Google Cast in the machine.

**Non-Goals:**

- Entities, their attributes, the reducer of TV reports (M3c); profiles, command mapping.
- Setup and pairing (M4); voice (M5); the Google Cast client and its I/O (M6a, M6b).
- The stored record, the import, the damaged file (M3b).
- A "reconnecting" indication (D-CL-5a, deferred); giving up after a time (D-CL-11, keep).

## Decisions

### D1 Modules and one seam to the network

`crates/intg-androidtv/src/device/`:

- `machine.rs`: `Machine`, `Event`, `Effect`, the states. No Tokio, no SDK, no protocol crate
  types except plain data; a test checks the imports, as M2's `core_has_no_io`.
- `retry.rs`: the retry policy (D4) and the jitter source; since the change `sdk-update` the
  jitter source only, the policy being the SDK's.
- `network.rs`: the trait the task uses for all I/O towards TVs, and its production
  implementation on the protocol crate and the SDK's discovery:
  - `connect(address, identity, options) -> Result<(SessionInfo, Requests, SessionEvents), Error>`
  - `identify(address, identity) -> Result<String, Error>`: TLS to the pairing port, the
    identifier from the certificate, closed again (as `async_get_name_and_mac`)
  - `search() -> Result<Vec<String>, DiscoveryError>`: the addresses of
    `_androidtvremote2._tcp` services, one per service, IPv4 preferred (`device-discovery`).
- `task.rs`: the device task (D10). `commands.rs`: the command handle (D9). `registry.rs`: the
  tasks of all TVs (D12). `view.rs`: the seam to the entities (D13).

The trait is generic (`DeviceTask<N: Network>`), not `dyn`, so it needs no `async-trait`.
Tests use a scripted network (in memory, deterministic with paused time) and the production
network against the simulated TV.

*Alternative:* the task calls the protocol crate directly and tests always use the simulated TV.
Rejected: every timing test would run TLS handshakes, which do not mix with paused time; the
scripted network makes the task's tests exact.

### D2 The machine: events and the time in, effects out

As `ucr-ws-client` (`core::Machine`, `driver.rs`) named in ADR 0003, and the cores of M2 (M2
design D2):

- `on_event(event, now) -> Vec<Effect>`; `deadline() -> Option<Instant>` for the next `Tick`.
  One deadline, the earliest of: attempt limit, end of the delay, verification limit, next
  search, Google Cast attempt limit and delay. The task keeps one sleep. Timers therefore never
  outlive a state: the machine re-derives them, so no stale timer event can exist.
- `now` is `std::time::Instant`; the task passes `tokio::time::Instant::now().into_std()`, so
  paused time in tests moves the machine's clock too (as M2's layer does).
- Jitter comes from an injected `FnMut() -> f64`; production uses `RandomState` hashing as the
  SDK (`supervisor.rs:349`), so there is no new dependency.
- One generation counter per machine, increased for every remote attempt, verification,
  search, and Google Cast attempt. An event carries the generation of the I/O it comes from; an
  event whose generation is not the current one of its part is dropped without an effect.

**Events:**

| Event | From |
|---|---|
| `Use { wanted, woken }` | the SDK's `Wanted` (D10 coalesces a wake with the change to wanted) |
| `Configured(Target)` | the stored TV at the start and on every change: address, own identifier, an identity fingerprint, Google Cast option, mark "needs pairing", whether manufacturer is known |
| `AttemptSucceeded { generation, info }` | `connect` returned a ready session: manufacturer, model, identifier in the TV's certificate |
| `AttemptFailed { generation, end }` | `connect` failed; `end` is the class of `Error::kind()` (D5) |
| `ConnectionEnded { generation, end }` | the session of a connection ended |
| `Report { generation, report }` | power, app, volume of the current session |
| `Identified { generation, address, id }` | `identify` returned an identifier or failed (`None`) |
| `SearchFinished { generation, addresses }` | `search` returned addresses, or failed |
| `Command { id }` | a command of an entity handler; the payload stays in the task |
| `CastConnected { generation }`, `CastEnded { generation }` | the Google Cast client (M6b) |
| `Tick` | the deadline passed |
| `Shutdown` | the registry ends the task |

**Effects:**

| Effect | The task does |
|---|---|
| `Link(Connecting / Connected / Unreachable / Disconnected)` | `DeviceHandle::set_connection` |
| `Connect { generation, address }` | starts an attempt with the current identity and options |
| `Stop { generation }` | ends all I/O of that generation: aborts an attempt, identification or search; closes a session or Google Cast connection; aborts the commands in flight on it |
| `Identify { generation, address }` | reads the certificate at the address |
| `Search { generation }` | starts a search |
| `Store(NeedsPairing(bool) / Address(String) / DeviceInfo { manufacturer, model })` | `TvStore`'s in-place methods (D11) |
| `Present(Connected(info) / Report(report) / Ended / Released)` | passes it to the view of M3c (D13) |
| `Execute { generation, id }` | sends the command on the session of that generation |
| `Answer { id, rejection }` | replies at once: not connected, needs pairing, stopping |
| `OpenCast { generation, address }` | opens Google Cast (M6b) |
| `Notice(…)` | writes a log line (D16) |

Effects are returned in the order they are to be executed; the task executes them in that order
before it takes the next event.

### D3 The remote connection: states and transitions

| State | Means | What the SDK is told |
|---|---|---|
| `Idle` | not wanted | what it was told last when it settled: `Disconnected`, or `Unreachable` after a failure (D7) |
| `Connecting { generation, started, retry_at_once }` | an attempt runs | `Connecting` |
| `Verifying { generation, started, retry_at_once }` | the identity was rejected; the certificate at the address is read (D5) | `Unreachable` |
| `Connected { generation, since }` | a ready session | `Connected` |
| `Waiting { until }` | the delay before the next attempt | `Unreachable`, or `Connecting` in the 50 ms after a stable connection ended |
| `Stopped` | the identity was rejected; no attempt until a wake or a new identity | `Unreachable` |

Besides the state the machine keeps: `wanted`; the failures in a row (`failed`); when the last
attempt ended (for the 50 ms gap); since when the TV is without success (for the search); the
search (D6); the mark "needs pairing"; the Google Cast part (D8); the target of the stored TV.

Transitions (A = "make an attempt": `Connect` with a new generation and `Link(Connecting)`, or,
if the last attempt ended less than 50 ms ago, `Waiting` until then):

| Event | State | Next | Effects |
|---|---|---|---|
| `Use { wanted: true }` | `Idle` | A, `failed = 0` | |
| `Use { woken: true }` | `Waiting`, `Stopped` | A, `failed = 0` | |
| `Use { woken: true }` | `Connecting`, `Verifying` | unchanged, `retry_at_once` | |
| `Use { woken: true }` | `Connected` | unchanged | none (the view reads nothing again; the SDK keeps the attributes) |
| `Use { wanted: false }` | any but `Idle` | `Idle` | `Stop` of all generations; `Link(settled)` if it differs; `Present(Released)` if it was connected |
| `AttemptSucceeded` | `Connecting` | `Connected` | `Link(Connected)`; `Present(Connected)`; `Store(NeedsPairing(false))` if marked; `Store(DeviceInfo)` if the target has no manufacturer and the TV reported one; `Stop` of a running search; `OpenCast` (D8) |
| `AttemptFailed { IdentityRejected }` | `Connecting` | `Verifying` | `Identify` at the address; `Link(Unreachable)` |
| `AttemptFailed { other }` | `Connecting` | `Waiting` (D4) or A if `retry_at_once` | `Link(Unreachable)` |
| `Tick` past `started + 10 s` | `Connecting` | as `AttemptFailed { Unreachable }` | `Stop` of the attempt first |
| `Identified { own id }` or `{ None }`, or `Tick` past 10 s | `Verifying` | `Stopped`, then A if `retry_at_once` | `Store(NeedsPairing(true))` if not marked; `Notice` |
| `Identified { other id }` | `Verifying` | `Waiting` (as a failure) | search due now (D6) |
| `ConnectionEnded` | `Connected` | `Waiting` | stable (up ≥ 30 s): `failed = 0`, `Link(Connecting)`, wait 50 ms; else `failed += 1`, `Link(Unreachable)`, wait the delay from now (D4); `Present(Ended)`; `Stop` of Google Cast |
| `Tick` past `until` | `Waiting` | A | |
| `Configured` with a new identity fingerprint | `Stopped`, `Waiting` | A, `failed = 0` | |
| `Configured` with a new identity fingerprint | `Connected` | A | `Stop` of the session; `Link(Connecting)` keeps the states |
| `Configured` with a new identity fingerprint | `Connecting`, `Verifying` | unchanged, `retry_at_once` | |
| `Configured` with a new address | `Waiting` | A, `failed = 0` | |
| `Configured` with a new address | other | unchanged; the next attempt uses it | |
| `Report` | `Connected` | unchanged | `Present(Report)`; power goes to the Google Cast part (D8) |
| `Command { id }` | `Connected` | unchanged | `Execute` with the connection's generation |
| `Command { id }` | `Stopped`, or marked and not connected | unchanged | `Answer` needs pairing |
| `Command { id }` | other | unchanged | `Answer` not connected |
| any event of another generation | any | unchanged | none |
| `Shutdown` | any | terminal | `Stop` of all generations; every later event gives no effect |

A new address from the setup while connected does not end the working connection. A changed
Google Cast option opens or closes Google Cast (D8).

### D4 The retry policy: the SDK's supervisor's

Exactly the model of `supervisor.rs` (ADR 0003 item 4). Built first as a pure function and a few
fields; since the change `sdk-update` (D2 there) the machine takes the numbers and the formula from
the SDK's `supervisor::RetryPolicy` (integration-rust-sdk#169) instead of that copy:

- `delay(failed) = min(0.5 s × 2^(failed−1), 30 s) × (1 − jitter × 0.2)`, `jitter` in `0..1`.
- After a failed attempt the next starts at `started + delay(failed)`, so the time of the attempt
  counts (spec example: 16 s delay after a 10 s attempt → about 6 s).
- After a connection that ended, from its end: stable (up ≥ 30 s) → `failed = 0` and at once;
  not stable → `failed += 1` and `delay(failed)`. This is the SDK's rule; the living spec said
  "at once" after any loss, which would reconnect a TV that drops each connection after a moment
  without a pause. The spec delta states the SDK's rule ("A short interruption…" MODIFIED, "A
  connection that ends soon counts as a failed attempt" ADDED).
- Always at least 50 ms between the end of an attempt and the start of the next, also after a
  wake, a stable connection or a found address.
- A wake, a new identity, a found address: `failed = 0` and at once; while an attempt runs, the
  attempt is completed and the next one follows at once if it fails (`retry_at_once`), as the
  supervisor does.
- No attempt in `Stopped` until a wake or a new identity.

The tests take the supervisor's documented numbers and scenarios as a table, so a change in the
SDK shows as a difference to review; a test compares the SDK's policy with the numbers of the
spec.

Since the change `reconnect-policy` (D1 there) the initial delay, the maximum delay and the growth
factor are the TV's options (0.5 s, 5 s and 2 by default), applied with the SDK's `RetryPolicy`
and its formula; the jitter, the stable uptime and the 50 ms gap stay the SDK's.

*Alternative:* the living spec as written, immediate after every loss. Rejected: no bound for a
TV that drops connections; it would also differ from every other SDK driver.

### D5 End reasons decide what follows; a rejection is verified before the mark

| `Error::kind()` (M2 D7) | Class (`end`) | Then |
|---|---|---|
| `IdentityRejected` | rejected | verify, then mark and stop (below) |
| `Unreachable`, `Protocol`, `RequestTimedOut` | failed | retry (D4) |
| `Lost` | ended (after ready) | D4 |
| `InvalidRequest` (an identity that cannot be loaded) | failed | retry; logged as an error once per target |
| anything new (`#[non_exhaustive]`) | failed | retry; logged |

Before the mark is set, the task reads the identifier in the certificate of the device at the
address (pairing port, 10 s). The TV's own identifier, or no answer: the identity counts as
rejected (mark stored, `Stopped`). Another identifier: another device took the address; the
attempt counts as failed and the search starts at once (ADDED "Another device at the address is
not a pairing problem"). Reason: with one identity per TV (`device-pairing`), two TVs that swap
addresses would otherwise mark a working TV as needing pairing, which stops its attempts.

The mark: set and stored on a rejection; removed and stored at the next success; read from the
target at the start, so it survives a restart; it never stops the attempt that follows a wake
(the living spec's "Another try after wake-up"). An imported `auth_error` behaves the same.

*Alternatives:* mark without verifying (the Python driver). Rejected for the case above.
Verifying on the remote port's certificate: the protocol crate drops the certificate with the
error, and a rejection under TLS 1.3 shows only after the handshake; the pairing port is what the
Python driver reads.

### D6 The search for a new address

- Due while the TV is used and without success for 30 s (since the first failed attempt in a row
  or the loss of the connection), and then 30 s after the start of the previous search; one at a
  time; not in `Stopped`, `Connected` or `Idle`.
- `Search` → `SearchFinished` with addresses. Candidates: addresses other than the current one,
  without duplicates, at most 8. `Identify` each, in parallel, with the search's generation.
- An identifier equal to the TV's own: take the address, `Store(Address)`, `Notice`, and make the
  next attempt at once (`failed = 0`; ADDED "An address that was found is tried at once"); an
  attempt that runs is completed first (`retry_at_once`).
- A failed search is an empty result (`device-discovery`); the attempts continue.
- A success, a release or a shutdown stops the search; late results of it are of an old
  generation.

The mDNS name is not used to choose: it is not unique (#109). No cache of identified addresses:
a TV that takes the address of another must be found, and 8 reads of at most 10 s every 30 s
are cheap.

*Alternatives:* a browser that follows the services all the time (the SDK has `browse`). Rejected:
it keeps a browse of the SDK running for every TV, also when all are connected; the spec defines a
search after 30 s. Matching on the TXT record: the `bt` entry is the Bluetooth address, not the
certificate's.

### D7 What the SDK is told

- `Connecting` at each attempt; `Connected` with the ready session; `Unreachable` after a failed
  attempt, a rejection and while waiting after one; `Connecting` (not `Unreachable`) in the
  50 ms after a stable connection ended, so the entities keep their state through the immediate
  attempt (`hides_entities` keeps what was shown).
- On release (`Use { wanted: false }`) the machine sets what it settled on: `Disconnected` when the
  last connection was up and nothing failed since (entities keep their state, "A disconnect
  nobody needs keeps the states"); otherwise it stays `Unreachable` and sends nothing, as the
  supervisor's `settled` (`supervisor.rs:305`). Showing an unreachable TV's old states while
  nobody uses it would show stale states at the next wake.
- A `Link` equal to the last one is not sent.
- Google Cast never changes the `Link` ("Google Cast never blocks the remote control").

### D8 Google Cast in the machine: implemented in M3a, executed from M6b

The machine has a second part with its own states, `Off`, `Connecting { generation, started }`,
`Connected { generation, since }`, `Waiting { until }`, `Asleep`, its own failure count, the same
policy (D4) and the same 10 s attempt limit (`cast-media-info` "Attempt limited in time"):

- Google Cast is wanted while the option is enabled, the remote connection is `Connected`, and the
  TV has not reported that it is off.
- Opened (`OpenCast`) when the remote connection is ready, and at once (`failed = 0`) when the TV
  reports that it is on while Google Cast is not up.
- A lost or failed Google Cast connection is retried by D4 while it is wanted; while the TV is
  off it goes to `Asleep` and waits for "on".
- `Stop` of Google Cast whenever the remote connection ends, is released, or the option is
  turned off.
- Never a `Link` effect; a command that needs Google Cast is answered at once when it is not up.

**M3a implements** these states, events, effects and transitions in the machine with their unit
and property tests (Google Cast never up without the remote connection, at most one Google Cast
attempt, its generations independent of the remote ones). The task of M3a passes the option as
off to the machine, so no `OpenCast` is ever produced in the M3a build.

**M6b adds:** a second network seam for the client of M6a (open, events, commands), the
execution of `OpenCast`, `Stop` and `Execute` for Google Cast generations, the mapping of the
client's events to `CastConnected`, `CastEnded` and `Report`, the `Present` effects for media
information, the Google Cast commands (seek, volume), and passing the option through.

*Alternative:* leave all of Google Cast to M6b. Rejected: the rules that bind it to the remote
connection are the machine's, and testing them now keeps M6b from reopening the machine. Kept
small: connection level only, which ADR 0004 item 3 fixes.

### D9 Commands: the interface for M3c

```rust
#[derive(Clone)]
pub struct DeviceCommands { /* bounded mpsc::Sender<(Command, oneshot::Sender<…>)> */ }

#[non_exhaustive]
pub enum Command {
    Key { key: KeyCode, direction: Direction },
    LaunchApp(String),
}

#[non_exhaustive]
pub enum CommandError {
    NotConnected,      // M3c: 503 SERVICE_UNAVAILABLE
    NeedsPairing,      // M3c: 409 CONFLICT
    Busy,              // M3c: 503
    Failed(ErrorKind), // M3c: 400 for InvalidRequest, else 503
    Stopped,           // the device task ended; M3c: 503
}

impl DeviceCommands {
    pub async fn send(&self, command: Command) -> Result<(), CommandError>;
}
```

- `send` puts the command into the task's queue with `try_send` (full: `Busy`) and waits for the
  reply at most 12 s (the 10 s write limit of the session plus a margin; then `NotConnected`).
- The task gives the command an id and passes `Command { id }` to the machine. `Execute` sends it
  through the session's request handle of that generation in a future of the task; `Answer`
  replies at once. When the generation is stopped, its futures are dropped and the waiting
  `send` gets `NotConnected`.
- "OK" means the key was handed to the session, as `command-mapping` defines; nothing is kept to
  be sent later.
- The SDK runs a device's commands one at a time (`device-lifecycle` "Commands of a device run in
  order"), so the queue rarely holds more than one.
- M5 adds voice requests and M6b Google Cast requests as new variants.

### D10 The device task

One task per TV owns: the machine, the `DeviceHandle`, two clones of `Wanted`, the receiver of
the target (a `watch` from the registry), the command receiver, and the I/O keyed by generation:
the attempt (a boxed future in a slot, dropped to abort), the session (`Session`, its request
handle and its state `watch`), the identification futures and the search (a `JoinSet`), the
command futures (a `JoinSet`), later the Google Cast client.

- **Inputs to events.** One `select!` over: the target `watch` → `Configured`; the two `Wanted`
  clones → `Use` (when the `changed` clone reports `true`, the `woken` clone is polled once
  without waiting, and both go into one `Use`; the SDK changes them in one step, so the wake
  that came with the change is not counted twice); the attempt → `AttemptSucceeded` /
  `AttemptFailed`; the session's state `watch` → `Report` (only the changed fields); its end →
  `ConnectionEnded` with `closed()`'s reason; identifications and the search → `Identified` /
  `SearchFinished`; commands → `Command`; the sleep until `deadline()` → `Tick`. `Wanted` ending
  with `Stopped` (device removed, SDK stopped) → `Shutdown`.
- **Effects.** Executed in order, each by one call: `Link` awaits `set_connection` (an error
  `Stopped` ends the task); `Store` awaits `update` with a 5 s limit, and a failure is logged and
  does not stop anything; `Present` calls the view synchronously (no I/O there, ADR 0003 item 6).
- **No policy.** The task never decides on its own; it does not branch on states. A test checks
  that every `Effect` variant is executed and every input produces an event.
- **The request handle.** `Session::requests()` (added to the protocol crate in phase 1 of
  `tasks.md`) returns a cloneable handle with `key` and `launch_app`; the task holds the
  `Session` for `closed()` and gives clones to the command futures.

### D11 The stored TV: the interface of M3b (dependency)

M3b (`device-store`, #218) offers the interface below in its design D9; M3a uses it as it is.
The two plans were aligned on 2026-12-17.

1. **The record `Tv`** implements the SDK's `DeviceConfig`, with `id()` (the certificate MAC
   without separators, as `device-pairing` defines), `name()`, `address()` (IP address or host
   name; empty means "search by identifier"), `manufacturer()` and `model()` (empty when
   unknown), `needs_pairing()`, `options()` (among them "Google Cast media information") and
   `identity() -> Option<&StoredIdentity>`. `StoredIdentity::load()` gives the
   `androidtv_remote::Identity`; a missing or unloadable identity means "needs pairing" and no
   attempt. Its `Debug` does not print the key.
2. **The store** is M3b's `TvStore`, a clone of the SDK's `DeviceStore<Tv>`, opened by M3b (with
   the import done) before the registry starts, and shared by cloning.
3. **M3a writes only through `TvStore`'s in-place methods**, so a setup change stored meanwhile is
   never overwritten with an old copy:
   - `set_address(id, address)` after a search found the TV elsewhere;
   - `mark_needs_pairing(id, used)` and `clear_needs_pairing(id, used)`, which apply only while
     the stored identity is still the one the attempt `used`: a TV paired again meanwhile is
     never marked;
   - `complete_device_info(id, info)` on connection, which fills in manufacturer and model only
     while they are empty.
4. **M3a's registry is the one reader of `TvStore::changes()`** that adds and removes SDK devices;
   M3b does not add devices itself. M3c adds entities through the registry's hooks (D12). `Tv::
   changed(&old)` tells a connection change (address, identity) from a mark, device-info or
   entity change.
5. **A new pairing** shows as a changed `StoredIdentity` in `Configured`; the identity fingerprint
   of D3 is computed by M3a from it (a hash, never logged), so M3b needs to offer nothing more.

### D12 The registry of device tasks

- `Devices::start(integration, store, hooks)` follows `store.changes()`:
  - `Added(tv)` → `integration.add_device(id)`, `hooks.added(&device, &tv, commands)` (M3c adds
    its entities), spawn the task with the target `watch`.
  - `Updated { old, new }` → `send` the new target; `hooks.updated(…)` (names, options for M3c).
  - `Removed(tv)` → `Shutdown` to the task, wait for it at most 2 s, `device.remove()`,
    `hooks.removed(…)`. Its connections close ("The TV is removed").
- **Tasks are supervised:** a task that ends by a panic is logged with the TV's identifier and
  started again with a fresh machine from the current record, at most 3 times in 10 minutes per
  TV; after that the device is set `Unreachable` and left until its record changes or the driver
  restarts ("Connection failures never stop the driver"). A task never ends by a returned error
  except at shutdown or removal.
- **Shutdown:** `main` runs the integration until the stop signal, then `devices.stop()`:
  `Shutdown` to every task; each stops its I/O (a session closes within the crate's 1 s); the
  registry waits at most 2 s in total and aborts what is left ("The driver SHALL end when it is
  asked to and SHALL then close its connections").
- **Hooks** (`DeviceHooks`, a trait): `added`, `updated`, `removed`, and `view(&tv)` that returns
  the `TvView` of the TV (D13). M3a's production hooks add nothing; the tests' hooks add test
  entities (D15).

### D13 What M3a offers to the other changes

- **M3c:** `DeviceHooks`; `DeviceCommands` (D9); `TvView` (`connected(&info)`,
  `report(&report)`, `ended()`, `released()`), called in order from the task, synchronous, where
  M3c's reducer turns reports into attribute changes (ADR 0003 item 6). What the entity shows at
  a subscription is the SDK's (kept attributes).
- **M4:** re-pairing writes a new identity into the record; the task reconnects at once (D3). A
  new TV from the setup is an `Added` change. The mark is in the record for the setup to show:
  the SDK can mark a device since `54b7799` (`DeviceSetup::attention`, integration-rust-sdk#166),
  and the store's `Tv::attention` gives the reason (change `sdk-update` D3); M4 shows it and
  carries the spec delta of D-DS-15.
- **M5:** a new `Command` variant for voice; the session's request handle gains voice calls in
  the protocol crate.
- **M6b:** D8.

### D14 Plain enums, no state machine crate (Q3c)

ADR 0003 item 7 decided plain `enum` and `match`; nothing found here reopens it. The transitions
of D3 need the time, the jitter, the target and the generation, and emit a list of effects;
`rust-fsm`'s transition and output functions have no context and one output each. Not reopened.

### D15 Testing without M3c's entity

M3a ships no entity. Tests add their own through the hooks: a `Sensor` per TV (no commands) to
make the device wanted by subscribing, and a `Button` whose press sends a key through
`DeviceCommands`, so the SDK's test client sees the command results (200, 503, 409) and the
entity states (`UNAVAILABLE` or the kept state). They exist only under `#[cfg(test)]` and in
`tests/`.

Consequence: the M3a build connects to no TV on a Remote, because nothing makes a TV wanted. The
run on a Remote that ADR 0003 asks for, and the device checks, run on the first build with M3c's
entity; they are tasks of this change that stay open until then.

*Alternative:* a placeholder media-player entity with only its state in M3a, replaced by M3c.
Rejected: two changes would own the same entity and its identifier.

### D16 Logging

`Notice` effects carry what is worth a line; the task maps them to levels:

- `info`: a TV that cannot be reached (first failure in a row, with the reason), reachable again,
  a new address found.
- `warn`: the identity was rejected (with the alert), the certificate of a connected TV carries
  another identifier than the stored one (connection kept; a diagnosis for support).
- `debug`: every attempt, delay, search and identification.
- `error`: an identity that cannot be loaded; a task restarted after a panic.

Never logged: the identity, the key, the certificate content, the fingerprint. The TV's
identifier and address are logged, as the Python driver does.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| One attempt | 10 s (machine); the crate also bounds TLS and "remote start" by 10 s | the attempt is stopped and counts as failed |
| Delays | 0.5 s doubling to 30 s, shortened by up to 20 %; since the change `reconnect-policy` the TV's options, 0.5 s doubling to 5 s by default | — |
| Gap between attempts | ≥ 50 ms | the attempt waits |
| Stable connection | 30 s | a shorter one counts as a failure |
| Verification of a rejection | 10 s | counts as rejected |
| Search | after 30 s without success, then every 30 s from the start of the last; one at a time; 10 s browse; ≤ 8 candidates, each read ≤ 10 s, in parallel | more candidates are ignored for this search; a slow read counts as "not this TV" |
| Commands | queue of 8 per TV; reply within 12 s; at most 8 in flight | `Busy`; `NotConnected` |
| Store write | 5 s | logged; the machine keeps its value; the next change writes again |
| Task restarts | 3 per 10 min per TV | the TV stays `Unreachable` until its record changes or the driver restarts |
| Shutdown | 2 s for all tasks | the rest is aborted |
| Google Cast attempt | 10 s, same delays | as for the remote connection |
| From the crate and the SDK | session command queue 16, write 10 s, close 1 s, idle 16 s; 32 discovery events | as defined there |

### What the SDK does not provide

- **The retry policy as a type.** Filed as integration-rust-sdk#169; resolved in the SDK at
  `54b7799` by `supervisor::RetryPolicy`, which the machine uses since the change `sdk-update`
  (D4).
- **A per-device mark for "needs pairing".** integration-rust-sdk#166 (D-DS-15); resolved in the
  SDK at `54b7799` by `DeviceSetup::attention`. The mark is stored and drives the 409 answer; the
  setup of M4 shows it on the device page (D13).
- **mDNS discovery is the SDK's** (decided by the maintainers on 2026-12-17): the driver only
  calls `Discovery::find`. Whether `avahi-browse` works in the sandbox of a custom integration is
  an open question of the SDK, which provides a fallback if it does not; M3a neither checks nor
  chooses the mechanism.
- **A command that ends standby before the TV is connected** (D-CL-1, #108, "Fix, in the SDK").
  The SDK makes the device wanted, so the driver connects; since `c2158c2`
  (integration-rust-sdk#192, adopted by the change `sdk-update-2`) it also holds the command while
  the TV connects, up to its `connect_wait` of 1.5 s, which the driver keeps. The command is carried
  out once the TV is connected, and answered 503 when the attempt fails or the wait runs out
  (`connection-lifecycle` "A key press that wakes the Remote reaches the TV"). The machine still
  answers a command it gets while not connected at once (D9); the SDK waits before it hands it over.
- Nothing else: `wanted`/`woken`, `set_connection`, the device store with in-place updates,
  discovery with a test provider, and the SDK's test client cover the rest.

## Risks / Trade-offs

Failure Mode Analysis (the TV connection and reconnect, standby and wake, task lifecycle and
shutdown, identities):

- [Two attempts run at once after overlapping wakes and losses] → One remote state; `Connect`
  only from `Idle`, `Waiting` or `Stopped`; a property test over random event sequences.
- [An attempt hangs (TV accepts TCP, never answers TLS)] → 10 s in the machine and in the crate;
  the slot is dropped.
- [A late result, report or end of an old connection changes the state] → Generations; property
  test that an old generation's event gives no effect; task test with a scripted session that
  reports after its loss.
- [A TV that drops every connection makes a tight loop] → A connection under 30 s is a failure
  (D4, spec delta); 50 ms minimum gap; property test.
- [Standby during an attempt keeps trying] → `Use { wanted: false }` stops every generation;
  task test with the test client's `enter_standby` during an attempt.
- [Entities flicker on a short loss] → `Connecting` in the 50 ms after a stable connection; the
  SDK keeps the states; a test with the test client that no `UNAVAILABLE` is sent.
- [Stale states shown after a release of an unreachable TV] → `settled` (D7); a test with the test client.
- [A transient TLS failure marks the TV "needs pairing"] → Only `IdentityRejected` (M2 D8: an
  error alert before "remote start") leads to the mark; everything else is retried.
- [A working TV is marked because another device took its address] → Verification (D5); task test
  with the scripted network.
- [A TV whose pairing screen is open makes the read hang] → 10 s per read (the Python driver saw
  minutes, `tv.py:279-281`).
- [A TV rejects without an alert (resets the handshake)] → Retried forever, not marked (M2 D8
  "Not covered"); device checks record what TVs send.
- [The search takes the address of an identical TV] → Only the certificate identifier counts;
  test with two TVs of one name.
- [The search finds nothing] → A failed or empty search is an empty result; the attempts
  continue. How the SDK searches, and its fallback, is the SDK's (2026-12-17).
- [Searches every 30 s cost battery when a TV is unplugged for hours] → Only while a Remote uses
  the TV (not in standby); 10 s browse; ≤ 8 reads.
- [The store cannot be written] → Logged; the machine keeps the value; the mark and the address
  are written again at their next change; a stale address is found again by the search, a stale
  mark is removed at the next success.
- [A setup changes the identity while an attempt runs] → `retry_at_once`; the next attempt uses
  the new identity; test.
- [A command waits on a stalled TV and holds the SDK's command lane] → 12 s at most (the session
  ends a write stalled for 10 s).
- [The engine's command channel is full and `set_connection` waits] → Backpressure by design; the
  task does not take new events meanwhile; the SDK bounds its channel.
- [A device task panics] → Restarted with a fresh machine, bounded (D12); other TVs are
  unaffected (one task each).
- [A task does not end at shutdown] → 2 s, then aborted; sessions close within 1 s each.
- [A dropped `connect` future leaves the session's internal task running] → M2's ported test
  `test_cancelling_async_connect_closes_protocol_and_idle_task` covers the crate; the session's own
  10 s bound ends it otherwise.
- [M2's API changes before it merges] → M3a starts after #216 is merged; the `network.rs` seam
  is the only place that calls the crate.
- [M3b's record differs from D11] → Only the target conversion, the `Store` effect and the
  registry touch it; the machine does not.
- [The SDK changes the supervisor's policy] → The machine follows the SDK's `RetryPolicy` (D4,
  since `sdk-update`); the test that compares it with the numbers of the spec fails on purpose,
  and an SDK pin bump is one change at a time (Q1).
- Trade-off: more types than an async loop (events, effects, generations) and a re-implemented
  policy; accepted by ADR 0003.
- Trade-off: Google Cast transitions are written before the client exists (D8); kept to the
  connection level that ADR 0004 fixes.

## Migration Plan

Nothing stored is migrated. An imported TV with `auth_error` behaves as a TV marked "needs
pairing"; one without manufacturer gets it at its first connection. Rollback is reverting the
pull request; the store keeps the same fields.

Order: M2 (#216) merged; phase 1 (the machine) can start at once; the task and registry phases
need M3b's record type merged (D11). The device checks run on the first build with M3c's entity.

**Verification target:**

- **Unit tests of the machine** with tables of events and times: every row of D3, the retry
  numbers of D4 as a table taken from the supervisor, the search (D6), verification (D5), the
  Google Cast part (D8), commands (D9).
- **Property tests** (`proptest`) over random sequences of events and time steps: never two
  remote attempts at once and never two Google Cast attempts at once; at least 50 ms between the
  end of an attempt and the next `Connect`; `Present(Connected)` balanced by `Ended` or
  `Released`, and `Link(Connected)` by a later other `Link` before the next `Connected`; an event
  of an old generation gives no effect; no `Connect` while not wanted; no `Connect` in `Stopped`
  without a wake or a new identity; Google Cast only while the remote connection is up; after
  `Shutdown` nothing; `deadline()` never in the past after an event.
- **The task with the scripted network and the SDK's test client, paused time around the waits:**
  connect at subscription; loss and immediate reconnect without `UNAVAILABLE`; loss soon after
  connecting; unreachable TV and the delays; standby during an attempt; standby while connected
  keeps the state; rejected identity → mark stored, no retry, one attempt after `exit_standby`;
  another device at the address; search after 30 s and a new address stored and tried at once;
  a late report of an old session; two TVs, one unreachable; command results 200/503/409; a new
  identity in the record; a removed TV; shutdown within 2 s; a panicking task restarted.
- **The task against the simulated TV over TLS** (no paused time, short real waits): connect, a key
  arrives, the TV closes and the task reconnects, the TV rejects the identity and the mark is set.
- **Device checks by the maintainers** on NVIDIA SHIELD, onn and Chromecast with Google TV, on the
  first build with M3c's entity (listed in `tasks.md`): standby and wake of the Remote, the TV
  switched off at the mains, network loss, a new IP address, pairing reset on the TV, a run on a
  Remote (ADR 0003's run). The multi-day soak is part of gate G2.

## Deviations found while implementing

Found while implementing phases 3 to 8 (branches `impl/m3a-machine`, `impl/m3a-task`), against
the SDK at `b4295f0`. Where one changes what a Remote or a user can observe, the spec delta says
so; the rest stays within the design.

**The machine (phases 3 and 4):**

1. **Deadlines that passed act before every event**, not only on `Tick` (D2). A late `Tick` can
   no longer let an event act on a state whose deadline is over; `deadline()` is never in the
   past after an event.
2. **Without an identity the TV is `Stopped` and `Unreachable`, and commands get 409** (D3, D9).
   A TV without a stored identity, or with one that does not load, makes no attempt until it is
   paired again. Spec delta: ADDED "A TV without a usable identity is not connected".
3. **With an empty address the TV is `Unreachable` and searched at once, then every 30 s** (D3,
   D6, D11 item 1), instead of an attempt that cannot be made. Spec delta: ADDED "A TV without an
   address is searched at once".
4. **A search still running at its next due time is stopped and started again**, so one never
   lasts over 30 s (D6). Not observable: a search is 10 s and the reads 10 s.
5. **After `Shutdown` nothing is returned**, no "stopping" rejection (D2, D9): the task ends and
   the commands still waiting get `NotConnected` from their dropped reply, the queue `Stopped`.
6. **A TV paired again during a verification is not marked**; the new identity is tried at once
   (D5): the rejection belonged to the old identity.
7. **The 50 ms gap applies also to a wake right after a release**, and `Link(Connecting)` goes out
   together with the `Connect` it belongs to (D3, D4, D7).
8. **The TV reporting that it is off does not close a working Google Cast connection**; it only
   pauses the retries of a lost one until the TV reports that it is on (D8). No spec requires the
   driver to close it in standby (`cast-media-info` "TV switched on" starts from a connection the
   TV closed); executed from M6b on.

**The protocol crate and the simulated TV (phases 1 and 2):**

- `Session::requests()` returns a handle that **does not keep the connection open**: dropping the
  `Session` ends it, and every request through a handle then fails with a lost connection.
- `fake-tv` exposes two forms: `SimulatedTv`, which serves by itself (the driver's tests), and the
  step-wise `FakeTv` with its `Wire` (the protocol crate's tests).

**The network, the commands, the task and the registry (phases 5 to 8):**

- **The network trait** (D1) returns a `Connection { info, requests, state, session }`. `Requests`
  and `Session` are associated types: the scripted network of the tests cannot build the
  protocol crate's.
  The identity is an `Arc<Identity>` and every argument is owned, so each future is `'static`
  and lives in a slot of the task. `search()` returns the addresses only: a failing search is
  logged at `debug` by the network and finds nothing (`device-discovery`), so there is no error
  for the task to map.
- **`Session::closed` was not cancel-safe**: fixed in the protocol crate; the task waits on it.
- **`DeviceCommands` survives a restart of the task** (D9, D12): it reads the current queue from a
  `watch` the registry fills for each task it starts, so the clones the entities hold go on
  working. Between a panic and the restart a command gets `Stopped` (503), as after the fourth
  panic.
- **A request that fails with a lost connection answers `NotConnected`**, not `Failed(Lost)`: the
  connection ended before the key was handed over. Both are 503.
- **The first report of a session carries what the TV reported while it started** (D10, D13):
  `Session::connect` marks that state as seen, so the task marks it changed and the view gets
  power, app and volume right after `connected`. A report of an ended session cannot even arrive:
  the task drops the session's state with the session, besides the generations.
- **The hooks are asynchronous and the view is not** (D12, D13): `added`, `updated` and `removed`
  return futures (entities are added with `await`); `TvView` stays synchronous, so M3c hands its
  updates of the SDK (`EntityHandle::update` is `async`) to a task of its own, in order.
  `removed` is called after the device was removed, in the order of D12.
- **An identity that does not load is treated as none** (D5 against D11): no attempt, 409, and an
  `error` line once per change of the record. D5's `InvalidRequest` row applies only when the
  crate refuses a loaded identity while connecting.
- **The registry ends a task by dropping its record's channel** (D12): that is the task's
  `Shutdown`. A removal waits for the task inside the registry's loop, at most 2 s; changes of
  other TVs wait meanwhile.
- **The task gives `Configured` only for a target that differs** from the last one: its own
  writes (mark, device information) come back as store changes and would otherwise reach the
  machine as no-op events.
- **`OpenCast` writes a `debug` line and does nothing** in this build; the option is passed as off,
  so the machine never asks for it (D8).
- **Tokio's timers round up to the millisecond under a paused clock**: each attempt of a chain of
  delays starts up to 1 ms late, and the timing tests allow 2 ms.
- **The test that the driver starts with two stored TVs and no network runs the program** with
  `UC_CONFIG_HOME`, a free port and `SIGTERM` (`tests/registry.rs`, Unix only).

## Open Questions

- An SDK type for the retry policy:
  [integration-rust-sdk#169](https://github.com/unfoldedcircle/integration-rust-sdk/issues/169).
  Answered: the SDK at `54b7799` has `supervisor::RetryPolicy`, and D4 uses it since the change
  `sdk-update`; nothing else changed.
