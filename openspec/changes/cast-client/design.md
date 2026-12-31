# Design

## Context

See proposal.md for why. Constraints, all in force (no ADR is superseded):

- **ADR 0004:** an own passive client, its own crate without the SDK or the driver, behind an own
  trait; passive only, enforced by a test; one connection, never a reconnect; the TLS setup of the
  driver with `aws-lc-rs` and no process-wide install; status only from the current session,
  partial status merged, seek keeps the playback state, the volume step from the last receiver
  status; frames of at most 64 KiB, bounded channels, a time limit per request; no payloads in
  the log; `prost` 0.14; `oxicast` as reference code only.
- **ADR 0003:** the owner of a TV's connections (M3a) opens, re-opens and closes the Google Cast
  connection; the client reports how it ended.
- **ADR 0005:** the pattern of the protocol crate: a wire layer, a core without I/O, a thin Tokio
  layer; generated protocol types committed; bounds stated in the crate.
- **ADR 0006:** `aws-lc-rs` is the only crypto provider; own clients pass it explicitly.
- **ADR 0008:** the parent `pychromecast` is recorded, its tests ported where usable, its
  releases checked, the deliberate differences listed.
- **M2** (`protocol-crate`, implementation in review as #216) adds the frame decoder pattern, the
  TLS configuration, `tools/parent-version.py`, the workflow `parent-version.yml` and the skill
  `parent-sync`. This change builds on them and starts after M2 is merged.

### Current State Analysis

Measured against `rust` at `6274256` (#215), the Python driver on `main` at `7a498bb`, the parent
`pychromecast` 14.1.1 (tag `14.1.1`, commit `ef0ac3f`, MIT), and M2's branch
`feat/protocol-crate` at `0e6963c` (#216).

**What M6a replaces from the Python driver.** The parts of `pychromecast` the Python driver uses
(`requirements.txt`: `pychromecast~=14.1.1`):

| Part of `pychromecast` 14.1.1 | Where | What it does |
|---|---|---|
| TLS | `socket_client.py:363-370` | `ssl.SSLContext(PROTOCOL_TLS_CLIENT)`, `check_hostname = False`, `verify_mode = CERT_NONE`, no client certificate, no server name (no SNI) |
| Start of a connection | `socket_client.py:376-388` | reports connected, receiver GET_STATUS, PING |
| Framing | `socket_client.py:779-797`, `:868-893` | 4-byte big-endian length, then `CastMessage`; **no size limit**; payload JSON |
| Virtual connections | `socket_client.py:961-991`, `:993-1014`, `:1028-1055` | CONNECT before the first message to a destination (`origin`, `userAgent`, `senderInfo`); CLOSE; a CLOSE of the receiver is answered with CLOSE and a receiver GET_STATUS |
| Following the app | `socket_client.py:465-499` | new channel when transport or session differ: CLOSE the old, CONNECT the new, media GET_STATUS; waits 1 s before joining the Audible app (`APP_AUDIBLE`, pychromecast#738) |
| Routing | `socket_client.py:657-689` | by namespace only; **the source of a media status is not checked** |
| Heartbeat | `controllers/heartbeat.py:21-22`, `:85-91` | PING when 10 s since the last; expired 20 s after the last PONG; PING answered with PONG |
| Receiver status | `controllers/receiver.py:271-304` | `applications[0]`; level defaults to 1.0, `muted` to false, `isStandBy` to true, `controlType` to `attenuation` when absent |
| Volume | `controllers/receiver.py:246-269`; `__init__.py:469-489` | SET_VOLUME `{level}` clamped to 0..1, or `{muted}`; volume up and down add a delta to the last receiver level |
| Media status | `controllers/media.py:307-339`, `:580-583`, `:727-738` | merges a status into the last one field by field (absent = keep); `media` from `extendedStatus` when absent; reset when the app's channel closes |
| Seek | `controllers/media.py:608-624`, `:654-665` | SEEK with `mediaSessionId`, `sessionId`, `currentTime` and **`resumeState: PLAYBACK_START`** (D-CI-8); refused without a media session |
| Requests | `response_handler.py:33-57`; `const.py` `REQUEST_TIMEOUT = 10.0` | 10 s; **any answer counts as success**, an error answer too |
| Reconnect | `socket_client.py:254-437`, `:623-655` | `tries`, `retry_wait`, mDNS backoff; the driver passes `tries=1` (D-CI-1) |

**The Python driver's use** (`src/tv.py` on `main` at `7a498bb`):

| What | Where |
|---|---|
| Connect, once after the remote connection is up and when the TV reports on; `tries=1`, `timeout=10`, then `cast.wait(timeout=10)` in an executor thread | `:588-589`, `:592-621`, `:805-809`, `CONNECTION_TIMEOUT` `:64` |
| Disconnect | `:623-628`, `:699-710` |
| Listeners: connection, media, cast status, hopping to asyncio with `run_coroutine_threadsafe` | `:607-609`, `:971-983`, `:1068-1079` |
| Media status to attributes; state and type maps | `:108-121`, `:986-1063`, `:1091-1099` |
| App name from the receiver status | `:1081-1089` |
| Seek | `:1101-1110` (blocking call on the event loop, `:1106`) |
| Volume up, down, mute toggle, set | `:1112-1173` (blocking calls on the event loop, `:1123`, `:1141`, `:1154`, `:1169`); mute toggles the driver's own idea of the state (D-PV-3) |
| Volume report | `:385-390`, `:412-413` |
| Dispatch of `volume` and `seek` | `src/media_player.py:78-81` |

The driver-side parts are M6b's. M6a replaces the library underneath.

**The Rust workspace at `6274256`.** No Google Cast code (`crates/` has none). `protogen`
generates only the protocol crate's types (`crates/protogen/src/main.rs:16-24`). The workspace has
`serde_json` (`Cargo.toml:30`), `rustls` and `tokio-rustls` without default features
(`Cargo.toml:28`, `:35`); `cargo deny` bans `ring`, `openssl`, `openssl-sys`, `native-tls`
(`deny.toml:35-40`); the third-party licences ignore the workspace's own crates
(`about.toml:20`).

**M2's branch at `0e6963c`.** `crates/androidtv-remote/src/tls.rs:48-85` is the verifier that
accepts any certificate and checks the handshake signature; `:87-101` builds the configuration
with `aws-lc-rs` passed explicitly and always with the client certificate (`:99`); the verifier is
private. `src/framing.rs:27-72` is a frame decoder (bytes in, frames out, the limit checked before
the body is buffered). `src/core/session.rs:421-478` is the machine (`handle(input, now)`,
`deadline()`); `src/session.rs:38`, `:42`, `:275-279` are the 10 s write limit and the command
queue of 16. `tests/core_has_no_io.rs` keeps the core free of Tokio and clocks.

**The SDK.** The crate does not use it and must not depend on it. Nothing is needed from it.

## Goals / Non-Goals

**Goals:**
- Every requirement of `google-cast-protocol` is met and covered by a test against the core or the
  simulated receiver.
- The client gives M6b what `cast-media-info` and `power-and-volume` need, with no Cast protocol
  knowledge left for the driver.
- The decisions are testable without TLS, a runtime or sleeps.
- The crate follows `pychromecast` by the rules of ADR 0008.

**Non-Goals:**
- What the entity shows: maps of state and type, position reports, artwork, the Plex address, the
  app name as title, volume as a percentage (M6b).
- Opening, re-opening, closing on standby (M3a, ADR 0003); discovery (the driver has the address).
- Any sender feature beyond seek and volume: play, pause, launching, loading, queues, groups.
- Device authentication (`urn:x-cast:com.google.cast.tp.deviceauth`): `pychromecast` does not do
  it and receivers do not require it of a sender.

## Decisions

### D1 One crate `google-cast`, three layers

`crates/google-cast` (library `google_cast`), `publish = false` like the workspace, no dependency
on the SDK, the driver or `androidtv-remote` (normal dependencies).

| Layer | Modules | Content |
|---|---|---|
| Wire, without state | `framing`, `message`, `status`, `proto` (generated) | frame decoder and encoder; `CastMessage` built and read; the JSON payload read into an inbound message (namespace, type, request number, source); receiver and media status parsed, and the merge |
| Core, without I/O | `core` | the connection machine (D2) |
| Tokio layer | `client`, `api` | one task per connection (D11); the traits for M6b (D13) |

`lib.rs` holds the constants (port 8009, the four namespaces, `sender-0`, `receiver-0`), the
bounds table and the parent. `tests/core_has_no_io.rs` is copied from the protocol crate.

*Alternatives:* a module of the driver (rejected by ADR 0004 and ADR 0008: own crate); two crates,
core and I/O (rejected as in ADR 0005: a module boundary and the no-I/O test are enough).

### D2 The core: inputs and the time in, outputs out

As M2's machines (`core/session.rs`) and ADR 0003:

- `Machine::new(options, now)`; `handle(input, now) -> Vec<Output>`; `deadline() -> Option<Instant>`.
- **Inputs:** `Connected` (TLS is up), `Frame(bytes)`, `Request(id, Request)` from the caller,
  `Tick`, `Close` (the caller ends the connection), `Ended(cause)` (the stream ended or failed).
- **Outputs, in order:** `Send(frame)`; `State(CastState)` when the receiver or media status
  changed; `Ready` once; `Reply(id, Result)`; `End(EndReason)`.
- **One deadline**, the earliest of: the connect limit, the next PING, the PONG limit, each
  pending request, a delayed join (D6).

*Alternative:* timers as outputs. Rejected for the same reason as in M2 (D2 there): one sleep in
the layer, one style for M3a to read.

### D3 Framing: a bounded decoder of frames

The decoder takes bytes and returns complete frames; the length (4 bytes, big-endian) is checked
before the body is buffered: 0 or more than 65,536 is an error of the stream and the layer closes
the connection (`Protocol`). The encoder refuses a message over 65,536 bytes; no message the core
builds comes near it. A frame whose protobuf cannot be decoded is passed to the core, which
ignores it (spec "A message the client cannot read is ignored").

65,536 is the limit ADR 0004 decided; it is also the largest message the Cast channel of Chromium
accepts, header included (not verified against a receiver; a receiver that sends more would show
in the device checks as a protocol error).

*Alternative:* `tokio-util`'s length-delimited codec. Rejected: M2 removed it for the same reason
(a decoder of frames is plain and testable without a runtime).

### D4 The protocol definition: taken over unchanged, its licence shipped

- `crates/google-cast/proto/cast_channel.proto`, unchanged from `pychromecast` 14.1.1
  (`chromecast_protobuf/cast_channel.proto`), which imported it from Chromium
  (`extensions/common/api/cast_channel`). Its header: "Copyright 2014 The Chromium Authors. All
  rights reserved. Use of this source code is governed by a BSD-style license". The Chromium
  licence is BSD-3-Clause, already accepted in `deny.toml` and `about.toml`.
- `proto/NOTICE.md` names the origin and carries the BSD-3-Clause text with the Chromium copyright
  line, as `crates/androidtv-remote/proto/NOTICE.md` does for its definitions.
- The whole file is taken, with the messages of device authentication that are not used, so that
  the parent sync compares a file that is identical.
- `protogen` generates `src/proto/cast_channel.rs` from it with `prost-build` 0.14 through `protox`
  and the types are committed (ADR 0005 item 4). `protogen` gets a list of the two crates instead
  of the hard-coded path.
- **The licence reaches the release.** BSD-3-Clause requires the notice in the documentation of a
  binary distribution. `cargo about` ignores the workspace's own crates (`about.toml:20`), so
  `about.hbs` gets a fixed section "Protocol definitions" with this notice; the CI check that the
  file is up to date keeps working, as the section is part of the template.

*Alternatives:* a hand-written `prost::Message` for `CastMessage` (rejected: the protocol crate's
way is to take the definition and generate; one way for both); only the `CastMessage` part of the
file (rejected: a changed file makes the parent sync noisier and is still the same licence).

The same question, whether the release carries the notice of the definitions compiled into it,
applies to M2's `polo.proto` (Apache-2.0) and is not changed here (Open Questions).

### D5 TLS: the caller passes the configuration; the protocol crate builds it

- `google-cast` takes an `Arc<rustls::ClientConfig>` from its caller and enables no crypto
  provider feature of `rustls` or `tokio-rustls`: it cannot choose a provider, and it installs
  none (ADR 0004 item 4, ADR 0006 item 1).
- `androidtv-remote` gains one public function in `tls.rs` that returns its existing
  configuration **without** a client certificate: the same verifier (any certificate, the
  handshake signature checked), `aws-lc-rs` passed explicitly (ADR 0006 item 2), TLS 1.2 and 1.3.
  The driver (M6b) and `atv-probe` call it and hand the result to `google-cast`. Additive; the
  existing `connect` is unchanged.
- The client connects to an IP address, so no server name is sent, as `pychromecast` does.

*Alternatives:*
- **`google-cast` depends on `androidtv-remote`.** Rejected: it couples the crates of two parents,
  compiles `rcgen`, `x509-parser` and `sha2` into a Cast client that needs none of them, and
  extracting either crate (PLAN Q7) would drag the other.
- **A small shared crate** (`device-tls`) with the verifier, used by both. Possible, and the
  cleaner boundary if a third client appears. Rejected for now: a crate for about 40 lines, and a
  change to M2's crate either way.
- **A copy of the verifier in `google-cast`.** Rejected: two copies of a security-relevant
  verifier drift apart.

### D6 Following the running app

The rules of `socket_client.py:465-499`, as a table in the core:

- The **running app** is `applications[0]` of the receiver status, as in the parent (Open
  Questions for TVs that report several).
- **Join** when the app lists the media namespace: CONNECT to its `transportId`, then media
  GET_STATUS. The join counts as done when the answer to that GET_STATUS arrives (D7).
- **Change** when `transportId` or `sessionId` differ from the followed app: CLOSE the old
  transport, forget its media status (the state reports no media), then join the new one.
- **Same app and session:** nothing is sent.
- **No app, or no media namespace:** CLOSE the followed transport if there is one; no media.
- **Audible:** for the app `25456794` the join waits 1 s, as in the parent (pychromecast#738);
  here as a deadline of the core, not a sleep.
- **CLOSE from the receiver** for a virtual connection: answer CLOSE, forget the media status if
  it was the followed transport, send receiver GET_STATUS (which re-opens `receiver-0` with
  CONNECT when it was that one), as in `socket_client.py:1028-1055`.
- **CONNECT first:** the first message to a destination is preceded by CONNECT, in one output
  sequence (`socket_client.py:961-991`). The CONNECT payload is the parent's (`origin`,
  `senderInfo`) with the user agent `integration-androidtv`.

### D7 Media status only from the followed transport (D-CI-3)

`pychromecast` routes by namespace and never checks where a media status came from; a late status
of the app before is merged into the new one. That is the cause of #76 and #149 (D-CI-3). Here:

- A MEDIA_STATUS is taken only when its `source_id` is the followed transport.
- **The first answer gate:** after joining, broadcasts (request number 0) of the transport are
  dropped until the answer to the join's GET_STATUS has been taken. This also covers the case of
  the parent's `test_new_app_on_same_transport`: a new session on the same transport, where the
  source alone cannot tell the sessions apart. If that answer does not come within the request
  limit, broadcasts are taken from then on (and the miss is logged).
- Each media status in the state names the transport and session it came from and the time it
  was taken, so M6b can tell a new session and report the time the position was valid.
- Dropped messages are counted in a debug log line by kind, never by content.

### D8 The merge of a media status (D-CI-7)

`MediaStatus.update` (`controllers/media.py:307-339`) is taken over for the fields the specs
need:

- `status: []` or no `status`: nothing changes; `status: []` in the answer to a question of the core is an
  idle player without media, since the app has no media session (Deviations).
- From `status[0]`: `playerState`, `currentTime`, `playbackRate`, `mediaSessionId`,
  `supportedMediaCommands` keep their value when absent; `idleReason` is cleared when absent.
- `media` is `status[0].media`, or `extendedStatus.media` when that is absent. From it:
  `duration` keeps its value when absent; `metadata` is **replaced as a whole** when present, so
  a new item without an album has no album (spec "Next item without an album"), and kept when
  absent (spec "A report with the position only").
- From `metadata`: `metadataType`, `title`, `artist`, `albumName`, the `url` of each image.
- A value of the wrong JSON type counts as absent. A `playerState` the client does not know is
  kept as text (`Other`); M6b maps it.

Not taken: `contentId`, `contentType`, `customData`, tracks, stream volume; the
specs do not need them, and `contentId` and `customData` can hold tokens.

### D9 Receiver status

From `controllers/receiver.py:271-304`: the running app (`appId`, `displayName`, the names of its
namespaces, `sessionId`, `transportId`, `statusText`), the volume (`level`, `muted`,
`controlType`, `stepInterval`), `isActiveInput`, `isStandBy`. **Absent is no value** (`None`), not
the parent's defaults (level 1.0, not muted, in standby, `attenuation`): a TV whose volume an
audio system controls must not show 100 percent (D-PV-5), and M6b decides what an unknown state
means.

### D10 Requests

- **Commands:** `seek(position in seconds)`, `set_volume(level)`, `set_muted(bool)`, `refresh()`
  (receiver GET_STATUS, and media GET_STATUS when an app is followed).
- **SEEK** goes to the followed transport with `mediaSessionId`, `sessionId` and `currentTime`,
  and **without `resumeState`**: Cast keeps the player state when it is absent (D-CI-8; to be
  confirmed on a device). Without a followed transport or a media session it fails with
  `NoMediaSession` and nothing is sent. A position that is negative or not finite is refused
  (`InvalidRequest`).
- **SET_VOLUME** goes to `receiver-0`: `{level}` clamped to 0..1 (not finite is refused), or
  `{muted}`. The volume step is computed by the caller from the level of the last receiver
  status in the state snapshot, and the mute toggle from its mute state (ADR 0004 item 5,
  D-PV-3); the client offers no step command, so it holds no policy.
- **Request numbers** start at 1, increase, wrap and skip 0 (0 marks a broadcast). At most 16
  requests of the caller are pending (the size of the command queue), plus at most two status
  requests of the core itself (receiver and media GET_STATUS).
- **The answer** is the message on the same namespace with the request number. The status type of
  the namespace (RECEIVER_STATUS, MEDIA_STATUS) is a success and is also taken as status (D7 still
  applies). Any other type with that number, such as INVALID_REQUEST, INVALID_PLAYER_STATE or
  LOAD_FAILED, fails the request as `Refused` with the type and the `reason` field. The parent
  counts any answer as success; the specs say a refusal is an error.
- **No answer within 10 s** fails the request with `Timeout`; the connection stays.
- **The end of the connection** fails every pending request with the end reason.

### D11 The Tokio layer

- `connect(address, port, tls, options)`: TCP, TLS, then the core's `Connected`; returns a
  `Client` when the core reports `Ready` (the first receiver status), all within the connect
  limit (10 s by default, the `cast-media-info` attempt limit). Fails `Unreachable` otherwise.
- **One task per connection**, owning the TLS stream, the decoder, one sleep until the core's
  deadline and the command receiver. Each loop: a frame, a command or the deadline go to the core
  with `Instant::now()`; the outputs are executed in order.
- **Writes have a limit** of 10 s; a write that does not complete ends the connection as `Lost`.
- **Commands** through a bounded channel of 16 with a `oneshot` reply each; the caller waits when
  it is full.
- **State** in a `watch` channel: one snapshot (`CastState`: receiver status and media status),
  never a queue. M6b reads the latest; intermediate snapshots may be skipped, which is harmless
  because each snapshot is complete (the merge happens in the client).
- **Ending:** `closed()` returns the `EndReason`. `close()` lets the core send CLOSE to every open
  virtual connection, in the order they were opened (parent `test_cleanup_closes_all_channels`),
  then shuts the TLS stream down, within 1 s; dropping the `Client` does the same without waiting.

### D12 End reasons and errors

`Error::kind()`, as in M2's D7, by what the owner does with it:

| Kind | Meaning | What M3a / M6b does |
|---|---|---|
| `Unreachable` | before ready: refused, unreachable, TCP or TLS timeout or failure, closed, no receiver status within the limit | the retry policy of `connection-lifecycle` |
| `Lost` | after ready: closed by the receiver, no PONG for 20 s, a stalled write, an I/O error | re-open with the retry policy |
| `Protocol` | a frame of length 0 or over 64 KiB | re-open with the retry policy; logged as a warning |
| `Closed` | the caller closed it | nothing |
| `Refused` | a request answered with an error type | "server error" (M6b) |
| `Timeout` | a request without an answer in 10 s | "server error" (M6b) |
| `NoMediaSession` | seek without a media session | "server error" (M6b; the parent fails the same way) |
| `InvalidRequest` | the caller passed a value that cannot be sent | "bad request" (M6b) |

No TLS alert means a rejected identity here: the client has none. No error text holds a payload.

### D13 The trait for M6b

The driver depends only on these, in `google_cast::api` (ADR 0004 item 1):

```rust
pub trait CastConnector: Send + Sync + 'static {
    type Session: CastSession;
    fn connect(&self, address: IpAddr) -> impl Future<Output = Result<Self::Session, Error>> + Send;
}

pub trait CastSession: Send + Sync + 'static {
    fn state(&self) -> watch::Receiver<CastState>;
    fn seek(&self, position: f64) -> impl Future<Output = Result<(), Error>> + Send;
    fn set_volume(&self, level: f64) -> impl Future<Output = Result<(), Error>> + Send;
    fn set_muted(&self, muted: bool) -> impl Future<Output = Result<(), Error>> + Send;
    fn refresh(&self) -> impl Future<Output = Result<(), Error>> + Send;
    fn closed(&self) -> impl Future<Output = Error> + Send;
    fn close(self) -> impl Future<Output = ()> + Send;
}
```

- `CastState`, `ReceiverStatus`, `MediaStatus`, `Volume`, `PlayerState`, `Error` are plain data of
  the crate; nothing in them is a protocol message.
- `TlsConnector { tls: Arc<ClientConfig>, port, options }` implements `CastConnector` for the real
  client; M6b and M3a use a fake connector in their tests.
- The device task (ADR 0003) is generic over the connector, so no trait object and no new
  dependency (`async-trait`) is needed. Return-position `impl Future + Send` is stable in edition
  2024.
- A later swap to another crate (ADR 0004, "`oxicast` after upstream changes") implements these
  two traits in an adapter.

*Alternatives:* the trait in the driver, the crate implementing nothing (dependency inversion).
Rejected: the types would be duplicated in the driver and mapped in an adapter that M6a cannot
test. `dyn` traits with boxed futures: possible later if the task cannot be generic.

### D14 Nothing of a payload in the log

- The crate logs the namespace, the message type, the request number and the size, at `debug`
  (heartbeat at `trace`); never `payload_utf8`, never a parsed value.
- `Debug` of `MediaStatus` prints image addresses without query and fragment, so M6b's logs do
  not leak a Plex token (`X-Plex-Token`); titles stay readable.
- A test captures the log at `trace` while a media status with a token in its image address, its
  `contentId` and its `customData` passes through the simulated receiver, and fails if the token
  appears.

### D15 The parent manifest

As M2's D12:

- `[package.metadata.parent]` in `crates/google-cast/Cargo.toml`: package `PyChromecast`, index
  `pypi`, repository `https://github.com/home-assistant-libs/pychromecast`, licence `MIT`,
  version `14.1.1`, commit `ef0ac3f`.
- `crates/google-cast/PARENT.md`: the parent; what was taken over (the protocol definition, the
  start of a connection, the rules of D6, the merge of D8, the heartbeat timing, the CONNECT
  payload, the request limit, the Audible wait, the tests below); the ported and not ported
  tests; the deliberate differences. The MIT notice of the parent is named there; no source code
  is copied, ported tests are written anew.

### D16 Ported tests

A ported test carries `/// Ported from PyChromecast 14.1.1, tests/<file>::<test>`, the form
`tools/parent-version.py` finds.

| Parent file | Ported | Not ported (reason) |
|---|---|---|
| `test_new_cast_status.py` | `test_new_app_on_same_transport` (plus: the gate of D7 drops a broadcast before the answer), `test_same_app` | — |
| `test_receiver.py` | `test_response_without_type_is_not_handled`, `test_response_without_type_is_routed` (as: ignored, no error, the connection stays) | — |
| `test_socket_client.py` | `test_read_partial_message`, `test_read_several_messages` (against the decoder), `test_read_message_before_connection_closed`, `test_read_connection_closed` (against the layer), `test_cleanup_closes_all_channels` (against the core's `Close`), `test_channel_not_open_when_connecting` (as: the first message to a destination is preceded by CONNECT) | locking and threads: `test_send_holds_socket_lock`, `test_read_holds_socket_lock`, `test_disconnect_channel_removed_while_waiting`, `test_callback_without_request_id_runs_unlocked`, `test_callback_not_connected_runs_unlocked`, `test_callback_write_error_runs_unlocked`, `test_stopped_during_worker_does_not_log_exception`, `test_stopped_exception_exits_worker` (one task owns the stream); SSL socket and selector glue: `test_read_one_record`, `test_read_retried_when_writable`, `test_connect_wraps_before_registering`, `test_connect_closes_raw_socket_on_failed_wrap` (ownership closes a failed stream); `test_read_pending_data` (glue, and its 70,000-byte message is over the frame limit, a deliberate difference); its logger adapter: `test_log_prefix_with_percent`, `test_log_stacklevel`, `test_log_exception_with_percent`, `test_log_disabled_level_is_skipped`; reconnecting: `test_connection_retry_logging` (ADR 0003) |
| `test_dial.py` | — | all nine: DIAL and zeroconf; the driver connects to the TV's address |
| `test_multizone.py` | — | all eight: groups are not used |
| `test_init.py` | — | `test_import`: Python only |

The parent has no tests of the merge, the heartbeat, the receiver status or the seek. Their tests
are ours, written from the parent's code (D6, D8, D9, D10) and named after the behaviour; the
fixtures follow `oxicast`'s mock receiver (`tests/mock_device.rs`, MIT OR Apache-2.0), which is
credited in `PARENT.md` if its structure is adapted.

### Deliberate differences from the parent

| Difference | Decided by |
|---|---|
| A media status counts only from the followed transport and, after a join, from the answer on; the parent routes by namespace | D-CI-3 (#76, #149); `cast-media-info` "Only the current Google Cast session is reported"; D7 |
| SEEK without `resumeState`; the parent sends `PLAYBACK_START` | D-CI-8; `cast-media-info` "Seeking uses Google Cast" |
| An error answer fails the request; the parent counts any answer as success | `cast-media-info` "Seeking uses Google Cast", `power-and-volume` "A failed Google Cast command is an error" |
| One connection, no `tries`, no mDNS; the crate reports the end | ADR 0003, ADR 0004 item 3, D-CI-1 |
| Frames of 1 to 65,536 bytes; the parent has no limit | ADR 0004 item 6 |
| No payload in the log; the parent logs every message at debug | ADR 0004 item 6 |
| An absent volume level, mute state, standby or control type is no value; the parent fills in defaults | D-PV-5 |
| A write not taken within 10 s ends the connection | this design, D11 |
| Never LAUNCH, LOAD, STOP, queue; no app controllers, no DIAL, no multizone | ADR 0004 item 2 |
| The CONNECT payload names `integration-androidtv` as user agent | this design, D6 |
| An app whose player has media is asked again every 5 s; the parent asks at the join only | #149; Deviations |

### D17 `atv-probe cast` (for the maintainers to confirm)

The device checks need a tool before M6b exists, as M2 added `voice` for M5:

- `atv-probe cast <host> [--seek <seconds>] [--volume <0-100>] [--mute on|off] [--watch <seconds>]`:
  connects with the protocol crate's configuration without identity, prints the TLS version and
  cipher suite, each change of the receiver status (app id and name, whether it lists the media
  namespace, volume level, mute, control type, standby) and of the media status (state, title,
  artist, album, type, duration, position, the first image's host and path), runs the requested
  command with its result, and prints the end reason.
- Tested against the simulated receiver of the crate's tests; documented in its README.
- Version 0.3.0 (M2 sets 0.2.0). A release tag is the maintainers' call.

*Alternative:* device checks only with the driver in M6b. Rejected as the default: a failure
would then mix client and driver, and the open device questions of ADR 0004 would stay open until
M6b.

### D18 A new capability `google-cast-protocol`

`cast-media-info` and `power-and-volume` say what the entity shows and how commands answer; a
Remote observes them. They do not say what goes on the wire: that the client never starts or
stops anything, the frame limit, the heartbeat and its timing, which messages count as status,
how a request fails. Those are what the simulated receiver tests, what `atv-probe cast` reports,
and what a tester compares with a TV. They are stated once, in a capability of their own, as
`androidtv-remote-protocol` does for the remote service.

What is **not** repeated there: the 10 s attempt limit, the merge of partial reports, ignoring the
session before, and that a seek keeps the playback state (all in `cast-media-info`); the volume
step and the mute toggle (`power-and-volume`). The spec only adds the wire rules beneath them,
for example "Media status counts only from the followed transport".

*Alternative:* no new capability, the client tested against `cast-media-info` only. Rejected: the
passive-only rule, the frame limit and the heartbeat would be nowhere a reviewer or a tester can
read them, and they are what the TV sees.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Frame length | 1 to 65,536 bytes | Connection closed, `Protocol`; the client never sends one |
| Read buffer | one frame plus one read of 8 KiB | Cannot be exceeded: the length is checked before the body is buffered |
| Connect (TCP, TLS, first receiver status) | 10 s by default | `Unreachable` |
| PING interval | 10 s after the last PING | — |
| PONG | 20 s after the last PONG (or the start) | Connection closed, `Lost` |
| One write | 10 s | Connection closed, `Lost` |
| Request | 10 s | The request fails, `Timeout`; the connection stays |
| Pending requests and command queue | 16 of the caller, plus at most 2 of the core | The caller waits |
| State | one snapshot (`watch`) | Older snapshots are replaced |
| Join of the Audible app | 1 s delay | — |
| Question for the media status of an app whose player has media | 5 s after its last status and the last question, one at a time | — |
| First answer after a join | the request limit, 10 s | Broadcasts are taken from then on |
| Closing | 1 s for the CLOSE messages and the TLS close | The stream is dropped |
| Request number | 1 to 2^32 − 1, wrapping | Skips 0; at most 18 pending, so no collision |

## Risks / Trade-offs

Failure Mode Analysis (the TV connection, standby, task lifecycle and shutdown):

- [A late media status of the app before is shown (#76, #149)] → Taken only from the followed
  transport, and after a join only from the answer on (D7); tests for a switch to another
  transport and to a new session on the same one.
- [The client disturbs playback] → It never sends LAUNCH, LOAD, STOP or queue messages; a
  property test runs arbitrary inputs through the core and checks every sent message against the
  allowed list of the spec; device check that a playing video keeps playing.
- [A receiver sends a huge or zero length] → Checked before buffering; connection closed.
- [A receiver stops reading] → 10 s write limit, `Lost`.
- [The TV goes to standby and closes port 8009, or stops answering] → `Lost` after at most 20 s
  without PONG or at once on close; the owner (M3a) re-opens per `connection-lifecycle`; the
  remote connection is not affected (`cast-media-info` "Google Cast never blocks the remote
  control"). Device check of the standby behaviour.
- [The TV does not offer Google Cast] → `Unreachable` within 10 s; the driver works as without
  the option (M3a, M6b).
- [The TLS handshake fails on older firmware, for example on the large ClientHello of the
  post-quantum key share] → `Unreachable` with the TLS error; `atv-probe cast` prints it; the
  key exchange groups of the configuration can be limited without changing the provider
  (ADR 0006). Device check.
- [Apps started from the launcher report no media session] → The client reports the app without
  media; M6b shows the app (D-CI-2). How often this happens decides what the feature delivers;
  device check.
- [SET_VOLUME does nothing on a TV (`controlType` `fixed`, or HDMI volume)] → The control type is
  in the state; M6b decides whether to fall back to keys (Open Questions). Device check.
- [A seek without `resumeState` starts or stops playback on some app] → Device check D-CI-8 with
  a paused video in two apps.
- [The receiver never answers the join's GET_STATUS] → Broadcasts are taken after 10 s; no media
  is lost for longer than that.
- [A payload reaches the log, with a token] → No payload is logged; `Debug` hides queries; the
  log test (D14).
- [A pending request outlives the connection] → The end fails every pending request with the end
  reason; tested.
- [Shutdown hangs on a dead receiver] → `close()` waits at most 1 s; drop does not wait.
- [A receiver answers a request with an unknown type] → It fails as `Refused` with that type;
  M6b answers "server error".
- [Several apps in the receiver status] → `applications[0]`, as the parent; Open Questions.
- [`pychromecast` fixes a quirk we miss] → The version check and the skill `parent-sync`.
- [M2 is not merged when this is implemented] → Phase 0 waits for #216; the TLS function and the
  parent tooling come from it.
- Trade-off: about 900 lines of code and 600 of tests to own (ADR 0004). Accepted there.
- Trade-off: the trait is generic (`impl Future`), so the device task is generic over the
  connector; a trait object would need boxed futures.

## Migration Plan

Nothing is migrated: no stored data, no driver use yet. Rollback is reverting the pull request.

Order: #216 (M2) merged; then the phases of `tasks.md`. M6b starts when this is merged; M3a can
plan the Cast connection effect against the trait of D13 meanwhile.

**Verification target:**
- Unit and property tests of the wire layer and the core, with tables of inputs and times:
  framing, merge, receiver status, following the app, the gate of D7, heartbeat, requests,
  passive only.
- A simulated receiver in `tests/` over `tokio::io::duplex` with paused time: connect, follow,
  switch, late status, CLOSE from the receiver, seek, volume, mute, refusals, timeouts, a silent
  receiver, a stalled write, closing; and one run over real TLS with a self-signed certificate
  (`rcgen`) and the protocol crate's configuration without identity.
- The ported parent tests, each with its origin; the log test.
- No SDK test client: the crate has no SDK.
- **Device checks by the maintainers** with `atv-probe cast` on NVIDIA SHIELD, onn and Chromecast
  with Google TV (listed in `tasks.md`). **Nothing in M6a is verified on a device** until they
  run, including the open questions of ADR 0004: which apps report media when started from the
  launcher, whether SET_VOLUME changes the TV's volume, TLS of the Cast endpoint, heartbeat and
  standby.

## Open Questions

- Several apps in the receiver status: the parent takes the first; whether an Android TV ever
  reports more than one, and whether the one with the media namespace should be taken then.
  Recorded by the device checks; a change only with that evidence.
- `controlType` `fixed`: whether M6b falls back to keys for `volume_up` and `volume_down`, or
  answers as today. M6b's decision; the client reports the type.
- The notice of M2's `polo.proto` (Apache-2.0) in the release, as D4 does for
  `cast_channel.proto`: for the maintainers, outside this change.
- Whether a receiver depends on the user agent of CONNECT (D6): the device checks show it; the
  parent's value is the fallback.

## Deviations found while implementing

Recorded with task 9.2; none changes what a user, a Remote or a receiver observes, so the spec
delta stays as it is unless a line says otherwise.

- **Error type:** `Error` is `Clone` (the I/O error in an `Arc`), so every pending request and every
  caller of `closed()` gets the end reason. The kinds of D12 are kept; the variants name the cause
  (`ConnectTimeout`, `NoHeartbeat`, `WriteStalled`, `FrameSize`), and `Error::after_ready` wraps an
  end after ready as `Lost`. The type and reason of a refusal are cut to 64 characters.
- **Generated `Debug` (D14):** `CastMessage` and its two enums are generated without prost's
  `Debug`, which would print the payload; the crate writes its own, which shows the size only.
  `protogen` gained a `skip_debug` list per crate for this.
- **The merge (D8):** a JSON `null` clears a value, as in the parent; any other value of the wrong
  type counts as absent and keeps the value.
- **Image addresses (D14):** `Debug` also drops the user information of an image address, besides
  query and fragment.
- **The notice section** of `about.hbs` says the driver contains the generated code; that is true
  from M6b on, when the driver uses the crate.
- **TLS (D5):** the function is `androidtv_remote::tls::config_without_identity()`; one builder
  serves both configurations of the protocol crate.
- **The core (D6, D7, D10):** an app is followed only when it names a transport and a session (the
  parent needs the transport only; SEEK needs both). PING carries no `requestId` (the parent adds
  one). The PONG limit holds once the connection is ready; before, the connect limit decides. A
  receiver status counts only from `receiver-0`. `Refresh` is answered with the receiver's
  answer; its media GET_STATUS is a request of the core and is skipped while one is pending; a
  new receiver GET_STATUS of the core replaces a pending one. An answer to a request made for an
  earlier app or session is never taken as status, also after the gate of D7 opened. A message
  too large to encode ends the connection with `FrameSize`. The PONG limit ends with
  `NoHeartbeat` itself (kind `Lost`), not wrapped. A request before ready or beyond the 16 fails
  with `InvalidRequest`; the layer reads a command only below the 16, so the caller waits.
- **The layer (D11):** `Client::over(stream, options)` starts the client over a stream that is
  already open, for the tests over an in-memory stream and for a caller with its own transport.
  After a failed write nothing more is written; the outputs the core returned before stay and its
  answer to the failure follows them. A test found the bug this prevents: the end of the core was
  lost and the task waited without a deadline.
- **`atv-probe cast` (D17):** it opens TCP and TLS itself and starts the client with
  `Client::over`, to print what the handshake negotiated; `Client::connect` does not return it.
  The configuration is `config_without_identity()` with one change: its client certificate
  resolver, which has no certificate, is replaced by one that has none either and records whether
  the receiver asked for one, so the report can say so (task 8.1). `--seek` waits up to 10 s for
  the followed app's media status, as the core refuses a seek without one. The report also prints
  the active input and the volume step, and of the receiver's apps the first only: the number of
  apps (task 8.9) is not visible, as `ReceiverStatus` keeps the first app; a maintainer who needs
  it for the open question on several apps has no tool for it yet. The end after the watch is
  printed as `Closed`, the reason `close()` ends with; `close()` consumes the client, so the
  reason is not read back. Open for the maintainers before a tag `atv-probe-v0.3.0`: the release
  archive of `atv-probe` (`.github/workflows/atv-probe.yml`) holds the README and `LICENSE` only;
  from 0.3.0 the binary contains the code generated from `cast_channel.proto` (BSD-3-Clause, D4),
  whose notice a binary release has to carry.
- **Stacked on M2:** the implementation started before #216 was merged, on its branch, as the
  maintainers asked; task 0.1's "after #216 is merged" holds for the merge, not for the start.

- **An app that plays is asked again** (D6, D8; found by a user of a Google TV Streamer, #149, after this
  change). YouTube does not tell that the user left a video with the back button: nothing came for 40 s, and
  a GET_STATUS was answered IDLE at once. The core now asks the followed app 5 s after its last media status
  while its player plays, is paused or loads (`MEDIA_INTERVAL`), and stops with the first idle status. An app
  that reports by itself is not asked. The client still only observes. An answer with an empty `status` ends
  the media as well, and a message without a position no longer renews the time the position was valid (both
  found by the review).
- **`playbackRate` is read** (D8; #324): YouTube plays at rate 0 after a seek until the video has loaded.

## Device results

**Chromecast HD** (Google TV), 2026-12-17, `atv-probe` 0.3.0, with YouTube:

- **8.1:** port 8009 TLS 1.2, `TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384`; the receiver asked for no client certificate and none was sent. The receiver status arrived within 0.1 s.
- **8.2 (YouTube only so far):** the media status shows title, artist, duration and position, type generic; album empty and **no image**. Netflix, Plex, Spotify and a further app are open.
- **8.5:** `--seek 120` while paused: the position moved to 120 s and the video **stayed paused** (D-CI-8 confirmed for YouTube). Seeking while playing, and in a second app, is open.
- **8.6:** the receiver reports control type **`fixed`**, step 0.04. `--volume 30` and `--mute on` were accepted and the receiver then reported level 0.30 and muted, but **the monitor's audio was not muted**: with `fixed`, the receiver echoes level and mute without controlling what is heard (HDMI-CEC volume). This confirms M6b's design D9 (`fixed` falls back to keys).
- Repeated media statuses with the same values arrive in bursts (three within the same 0.1 s); harmless for the client, which reports a whole state each time.
