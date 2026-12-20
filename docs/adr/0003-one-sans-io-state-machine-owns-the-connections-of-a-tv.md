# ADR 0003 — One state machine without I/O owns the connections of a TV

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-16                                                                          |
| **Amended**    | 2026-12-19: the SDK's test client is named `TestRemote` (change `sdk-update-2`); 2026-12-20: item 4 and its cost, the machine applies the SDK's retry policy with the TV's initial delay, maximum delay and growth factor instead of the library's default (change `reconnect-policy`) |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0002; [migration plan](../specs/rust-migration/PLAN.md) Q3, Q3c, Q3d, spike S2; baseline `connection-lifecycle`, disposition D-CL-16; SDK ADR 0010 and its `connection-supervisor` and `device-lifecycle` specs (`b4295f0`); SDK change `retry-policy-settings`; `ucr-ws-client` (`5d44b6b`) |

## Context

The connection to a TV was the biggest problem of the Python driver. Three mechanisms reconnected
independently: the driver's own connect loop, the reconnect task of `androidtvremote2`, and
`pychromecast` with its own threads. None knew what the others did. Spurious pairing errors,
reconnection that ended silently, entities that flickered and states left over from an old
connection all came from that (#40, spec 001 F10 and F11, D-CL-3, D-CL-16).

A TV can have two connections. The remote service decides whether the TV can be used. Google
Cast is optional and must never block the remote service. The baseline asks for one owner of
both, one retry policy, attempts at once after a wake, a stop after a rejected identity, a search
for a new address after 30 seconds without success, and that a late event of an ended
connection changes nothing.

The SDK offers two levels:

- **The device lifecycle:** `DeviceHandle::wanted()` (whether a Remote uses the device, and
  `woken` when a Remote starts to use it) and `DeviceHandle::set_connection` (connecting,
  connected, unreachable, disconnected). What a Remote sees follows from these, in one place
  (SDK ADR 0010).
- **The `Supervisor`:** it runs one connect function of the driver while the device is wanted,
  reports the phases and retries with its own policy.

`ucr-ws-client` solved the same class of problem for a WebSocket client with a pure state machine
(`core::Machine`) and a thin Tokio driver around it.

## Decision

1. **One `Machine` per TV, without I/O.** It owns no socket, task, timer or clock. Its whole
   surface is `on_event(event, now) -> effects`. It decides everything that is policy:
   - when to connect, retry, wait or give up;
   - the state of the Google Cast connection within the remote connection;
   - the search for a new address;
   - the mark "needs pairing";
   - whether a command can be sent or is answered at once.

   Time is passed in, and the jitter of the delays comes from an injected source.
2. **A generation per attempt.** Every attempt of the remote connection and of the Google Cast
   connection gets a new, increasing generation. Each result, message and timer carries it back,
   and the machine drops every event that is not of the current generation. A late event of an
   ended connection cannot change anything, by construction.
3. **One Tokio task per TV executes the effects and holds no policy.** It owns the I/O resources,
   keyed by generation: the protocol session, the Google Cast client, timers and searches. Its
   inputs become events: the SDK's `wanted` and `woken` signals, results of attempts, reports of
   the TV, commands of the entity handlers (bounded `mpsc`, with a `oneshot` reply), and changes
   of the stored device. Then it executes the effects the machine returns. It does not branch on
   anything else.
4. **The machine drives the SDK's device lifecycle directly and does not use the `Supervisor`.**
   - `wanted` and `woken` are events; `set_connection` is an effect.
   - The machine reports every phase, `Connecting` included (SDK ADR 0010), so Remotes see what
     they see with any other SDK driver.
   - It follows the retry model of the `Supervisor`, which the baseline requires in its own
     words, with the SDK's `RetryPolicy`:
     - at once first, then the delays from the initial one, multiplied by the growth factor up
       to the maximum, with the SDK's jitter;
     - at once after a wake, and after a connection that was stable;
     - at least 50 ms between attempts, the SDK's floor;
     - no attempt after a rejected identity until a Remote starts to use the TV again.
   - The initial delay, the maximum delay and the growth factor are the TV's options, 500 ms, 5 s
     and 2 by default (the maintainers' decision of 2026-12-20). The machine builds the policy
     from them instead of using the library's default, and builds it anew when they change; the
     jitter and the time after which a connection counts as stable stay the SDK's. A driver that
     makes its connections itself chooses its retry parameters; the SDK provides the formula and
     the floor.
5. **The protocol clients never reconnect.** The session of the remote service and the Google
   Cast client do the protocol work of one connection: handshake, answers to pings, idle timeout,
   framing limits. They report that the connection ended and why, and nothing else.
6. **What the entity shows is a second pure function.** The reports of the TV and of Google Cast
   become attribute changes of the media-player entity in a reducer without I/O, owned by the
   same task. It is tested in the same way.
7. **Plain Rust enums and `match`, no state machine crate.** States carry data (generations,
   attempt counts, times), and transitions need the configuration, the time and the jitter.
   `rust-fsm`, which the SDK uses for its setup route, has transition and output functions
   without context or data. This is the case Q3c returns to the maintainers.

### Alternatives considered

- **The SDK's `Supervisor` for the remote service, Google Cast inside its connect function.**
  Rejected: the retries of the remote service would be the `Supervisor`'s and those of Google
  Cast ours. That makes two owners with two policies again, and state such as the time without
  success, which the search for a new address needs, would have to survive outside the function
  between attempts.
- **Our machine inside the connect function of the `Supervisor`.** Rejected: the policy would be
  split between the two, and the machine could not decide when the next attempt is made.
- **One `Supervisor` per connection.** Rejected: two supervisors on one device would report
  conflicting phases through one `set_connection`.
- **Async code with `select!` loops, without a pure core.** Rejected: that is how the Python
  driver was built. Timing and ordering bugs can then only be tested with sleeps and a network.
- **`rust-fsm` for the phases, with the data and effects in a wrapper.** Possible, and the same
  crate as the SDK. Rejected for now: every transition would be written twice, once in the table
  and once where the effects are computed. To reconsider if the maintainers prefer the declared
  table (Q3c).

## Consequences

**Positive**

- One place for every decision about the connections of a TV. That is the cause of the
  dominant defect class of the Python driver, removed by design.
- The policy is tested without a network, without a runtime and without sleeps, with tables of
  events and times. Late events, overlapping requests, standby during an attempt and a refused
  identity during a reconnect become plain unit tests. Property tests can check invariants:
  never two attempts at once, never an attempt sooner than 50 ms, every connected balanced by a
  disconnected.
- The Tokio task stays small and is tested against the simulated TV and the SDK's
  `TestRemote` with paused time.

**Negative / costs**

- The driver applies the retry model of the `Supervisor` itself: when to use a delay, from when
  it counts, when the delays start over. The formula and the numbers come from the SDK's
  `RetryPolicy`, a pure type, with the TV's values; a change of the SDK's formula is reviewed
  against the spec `connection-lifecycle`.
- More types than an async loop: events, effects, generations. Simple cases read longer.
- Spike S2 asks to see this on a real Remote, together with the use of `avahi-browse` in the
  sandbox of a custom integration. That is verified in M3. A gap found there is an SDK issue or a
  new ADR that supersedes this one.

### Verification in M3

A skeleton on the `rust` branch:
- the machine with unit and property tests;
- the Tokio task against the simulated TV and the SDK's `TestRemote` with paused time,
  covering connect, loss and immediate reconnect, standby during an attempt, rejected identity,
  and a late event of an old generation;
- one run on a Remote by a maintainer.
