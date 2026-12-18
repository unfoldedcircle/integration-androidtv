# Design

## Context

See proposal.md for why. Constraints: ADR 0003 (the owner of a TV's connections decides
everything that is policy; the protocol clients never reconnect), ADR 0005 (a workspace crate
without the SDK, the wire only, a core without I/O, the stated bounds), ADR 0006 (`aws-lc-rs`,
passed explicitly), ADR 0008 (the parent is recorded, followed and its tests ported), and the
plan of M1 `rust-workspace`, which moves dependency versions into `[workspace.dependencies]`,
adds lints, `cargo deny`, the CI workflow `ci.yml` and the header check.

### Current State Analysis

Measured against `rust` at `027cb47` (#213). Paths are relative to `crates/androidtv-remote/`
unless stated.

**What M2 replaces from the Python driver.** The library `androidtvremote2` 0.3.3 (tag `v0.3.3`,
commit `f95bfb4`, Apache-2.0): `base.py` (framing), `pairing.py`, `remote.py` (session, voice),
`voice_stream.py`, `certificate_generator.py`, and the connection and pairing parts of
`androidtv_remote.py` (`async_connect`, `async_start_pairing`, `async_finish_pairing`,
`send_launch_app_command`, `_parse_name_and_mac`). Its reconnect loop (`_async_reconnect`,
`keep_reconnecting`) is not rebuilt here (D-RP-8; ADR 0003, M3). The Python driver's call sites
(`main` at `7a498bb`: `src/tv.py:207` creates the client, `:434`, `:457` pair, `:531` connects,
`:579` hands reconnecting to the library, `:945-951` keys, `:958` app links, `:1186` voice) are
replaced by M3 to M5.

**The spike crate.** 29 unit tests, 10 tests against a simulated TV
(`tests/fake_tv.rs:296-667`). Nothing has run against a real TV.

| Area | Where | State |
|---|---|---|
| Module layout | `src/lib.rs:21-28` | `framing`, `pairing`, `session`, `tls`, `identity`, `device_cert`, `keycode`, generated `proto`; no separation of protocol decisions from I/O. |
| Framing | `src/framing.rs:18`, `:41-56`, `:62-80` | `tokio-util` codec, 256 KiB limit, varint of at most 5 bytes. It decodes the protobuf body itself: an undecodable body is an error of the stream (`:77-79`). |
| Errors | `src/error.rs:13-61`, `:68-85`, `:96-107` | One `Error` enum. A received alert from a fixed list of certificate alerts becomes `Unauthorized`, in any phase. No classification the owner of a connection can use. |
| TLS | `src/tls.rs:46-85`, `:87-101`, `:115-155` | Accepts any server certificate, verifies the handshake signature; `aws-lc-rs` passed explicitly (`:90`); TLS 1.2 and 1.3 (`:95`); TCP and handshake within one timeout (`:133-135`). Meets ADR 0005 and 0006. |
| Identity | `src/identity.rs:23-27`, `:65-102`, `:111-117`, `:36-43` | RSA 2048, SHA-256, CN and SAN DNS name, serial 1000, CA flag, ten years; loads PKCS#1 and PKCS#8; `Debug` hides the key. A client name that is not ASCII is refused (`:78-81`). |
| TV certificate | `src/device_cert.rs:54-74`, `:108-120` | Name and MAC per spec; RSA key for the secret. |
| Key codes | `src/keycode.rs:44-60` | Name with or without `KEYCODE_`, any case, or number; unknown is an error. Meets the spec. |
| Pairing | `src/pairing.rs:33`, `:61-125`, `:147-159`, `:167-169`, `:176-193`, `:209-240` | Async exchange with 10 s per step; secret and local check per spec. `finish` consumes the pairing (`:147`): a mistyped code passed to it drops the connection, against the spec "A wrong code is found before it is sent". Nothing reads the connection between `start` and `finish`. |
| Session | `src/session.rs:236-287`, `:386-421`, `:424-508` | Negotiation, ping answers, reports in a `watch` channel, keys, app links, 16 s idle (`:37`, `:417-419`), command queue of 16 (`:41`). Gaps below. |
| App links | `src/session.rs:48`, `:526-543` | An identifier without a scheme becomes `market://launch?id=…`, as the parent's facade does; the living spec says "unchanged" (D9). |
| `atv-probe` | `crates/atv-probe/src/commands.rs:8-14`, `:120-147`, `:163`, `:188-190` | Uses `ProtobufCodec`, `tls::connect`, `Pairing`, `Session` directly. |
| Protocol definitions | `proto/NOTICE.md`; `crates/protogen/src/main.rs:15-35` | Taken over unchanged from the parent with their origin; generated with `prost-build` through `protox`, committed. Meets ADR 0005 item 4. |
| Dependencies | `Cargo.toml` of the crate | Own versions; M1 moves them to the workspace. |

**Gaps to the living spec and the ADRs:**

1. No core without I/O (ADR 0005 item 3): pairing and session decide inside async code.
2. No voice transport at all (`src/session.rs:483-506` has no voice branch; no API).
3. An undecodable remote message ends the session (`src/framing.rs:77-79` with
   `src/session.rs:394-399`); the spec says it is ignored.
4. A mistyped code passed to `finish` ends the pairing (`src/pairing.rs:147-148`).
5. An alert after "remote start" is reported as a rejected identity (`src/session.rs:394` with
   `src/error.rs:68-85`); the spec limits that to the handshake and the time before "remote
   start". Which alerts count differs from the spec (D8).
6. A write is awaited inside the `select!` (`src/session.rs:406`, `:445-459`): a TV that stops
   reading blocks the task and its idle timer forever.
7. A message the client does not handle is logged with its whole content
   (`src/session.rs:505`); the spec forbids audio in the log, and the same pattern would log
   voice payloads and the pairing secret once they pass through it (D-RP-7).
8. Errors cannot be classified by the owner of the connection without matching on variants
   that mix causes (`Io`, `Tls`, `ConnectionClosed`, `Timeout` for both phases).
9. No parent manifest, no ported tests with their origin, no version check, no sync skill
   (ADR 0008).

**The SDK.** The crate does not use it and must not depend on it (ADR 0005). Nothing is needed
from it for this change.

## Goals / Non-Goals

**Goals:**
- Every requirement of `androidtv-remote-protocol` is met by the crate and covered by a test
  against the core or the simulated TV.
- The protocol decisions are testable without TLS, a runtime or sleeps.
- The owner of the connection (M3) gets a classified end reason and a snapshot of the TV's state;
  M4 gets a pairing that survives a mistyped code; M5 gets the voice transport.
- The crate follows its parent by the rules of ADR 0008.

**Non-Goals:**
- Reconnecting, retries, the "needs pairing" mark, discovery, Google Cast (ADR 0003, 0004).
- The 2-second voice start of the driver and how audio is buffered (M5; D-VA-2, D-VA-3); the
  crate takes the time limit as a parameter.
- Text input (D-RP-6, D-CM-9).
- Closing the TLS gap of older TVs (D-RP-1); it stays open until `atv-probe` reports arrive.
- Workspace dependencies, lints, `cargo deny`, the CI workflow for format, lint and tests (M1).

## Decisions

### D1 Three layers in one crate

- **Wire, without state:** framing, the generated protocol types, key codes, the client
  identity, the TV's certificate, the pairing secret. Pure functions and types.
- **Core, without I/O:** `core::pairing`, `core::session` (with voice). State machines.
- **Tokio layer:** `tls` (unchanged), and the tasks that own a TLS stream for a pairing or a
  session. They hold no protocol decision.

The public API keeps its shape where it already fits: `Pairing::start`, `Session::connect`,
`Session::state`, `Session::key`, `Session::launch_app`, `Session::closed`. New: the voice calls,
`Pairing::finish` that keeps the pairing on a mistyped code, and `Error::kind`.

*Alternative:* two crates, core and I/O. Rejected: ADR 0005 decides one crate; a module boundary
and a test that the core does not import Tokio are enough.

### D2 The core: inputs and the time in, outputs out

Both machines follow `ucr-ws-client` (`core/mod.rs`, `Machine::on_event`) and the machine of
ADR 0003:

- `handle(input, now) -> Vec<Output>`. Inputs: a received frame, a request of the caller with a
  request number, the time (`Tick`), and that the connection ended. `now` is passed in; the
  core never reads a clock.
- `deadline() -> Option<Instant>`: when the core wants the next `Tick`. One deadline per machine,
  the earliest of its timers (connect, pairing step, idle, voice start). The layer keeps one
  sleep.
- Outputs, in order: a message to send; a report (power, app, volume, ready, code shown);
  the result of a request; close, with the end reason. The layer executes them in order, so the
  result of a request is delivered after the messages before it are written.

*Alternatives:* timers as outputs ("arm timer at T"), as in `ucr-ws-client`. Rejected for this
crate: there is one timer per machine, and a deadline query keeps the layer to one sleep without
bookkeeping. A `poll_output` queue (as `rustls` and `quinn-proto`): equivalent; a returned `Vec`
is what ADR 0003's machine does, so M3 reads one style.

### D3 Framing is a bounded decoder of frames, not of messages

The decoder takes bytes and returns complete frames (the bytes of one message). The protobuf
body is decoded by the core that knows what an undecodable body means: the session ignores it
(spec), the pairing fails (spec: an unexpected message ends the pairing; parent test
`test_undecodable_message_aborts_pairing`). A length prefix longer than 5 bytes or larger than
256 KiB is an error of the stream; the layer closes the connection. `tokio-util` leaves the crate;
`atv-probe` reads frames through the layer.

*Alternative:* keep the codec and catch decode errors in the session. Rejected: it keeps a
protocol decision in the framing and two crates for one loop.

### D4 The pairing core

States: waiting for the request acknowledgement, the options, the configuration
acknowledgement (each with a 10 s step deadline), code shown (no deadline: the user types),
waiting for the secret acknowledgement (10 s), paired, failed.

- A code is checked locally (format, then the first byte of the hash). A wrong code yields
  `InvalidCode`, sends nothing and **stays** in "code shown", so `finish` can be called again
  (spec; fixes gap 4).
- A status other than OK, a message the step does not expect, or an undecodable message ends the
  pairing with an error and closes the connection.
- A repeated acknowledgement of a step that is already done is ignored, as the parent does
  (`test_duplicate_acks_do_not_raise`). It is the same message, not one the exchange does not
  expect.
- The step deadline passing ends the pairing with "the TV does not answer".

The Tokio pairing task reads the connection while the code is shown, so a TV that closes it
(the user dismissed the dialog) ends the pairing at once, and `finish` returns that.

### D5 The session core

- **Negotiation:** answers the configuration with the requested features that the TV supports
  and the device information of D-RP-4; answers "set active" with the same features; becomes
  ready a settle time after "remote start" (`Options::settle`, by default `START_SETTLE`, 200 ms;
  zero is ready at "remote start", as the parent is), and reports the power state of "remote
  start" at once. A later "remote start" does not move it. Connecting, the handshake, the negotiation and the settle time share one 10 s
  deadline (ADR 0005).
  - **Why the settle time (2026-12-18):** a Chromecast HD (remote service 7.1) ignored a key sent
    at once or 7 ms after "remote start", also right after its first volume message, and took
    every key sent 50 ms or more after it. The parent is ready at "remote start" and has the same
    race; its users rarely send that early. The driver does, when a key press connects the TV, so
    the core holds the ready report back rather than every caller waiting. 200 ms leaves a margin
    over the 50 ms seen. It is the caller's setting, because other devices may need more:
    `atv-probe --settle` measures it, and the driver can offer it per TV (like the long-press
    duration) or take it from the device profile once a device needs it.
- **Ready report:** device information, supported and active features, whether key presses and
  app links are missing (the parent logs this as an error; we report it and log a warning).
- **Reports:** power from "remote start", the foreground app from the input-method message with
  app information, the volume with its output device from "set volume level" (D18), the text
  field, its text and the keyboard (D19). The layer keeps the latest state in a `watch` channel
  (the text input in a second one): one value, never a queue.
- **Pings** are answered with the value of the request.
- **Idle:** the deadline is 16 s after the last frame received or written; when it passes, the
  session ends as lost.
- **Ignored:** unknown message types, unknown fields, undecodable bodies. A TV error report is
  logged by its code and the kind of message it names, and reported as an event (D6).
- **Requests:** a key with a direction; an app link (D9), also with the request's other fields
  (D21); the voice requests (D6); the volume
  requests (D18); the text requests (D19). A request is
  answered once its messages are handed to the layer; the protocol has no acknowledgement.

### D6 The voice transport in the session core

Revised on 2026-12-18 after the maintainers' analysis of Android TV Remote Service 7.1
(2026-12-17; nothing of it tested on a TV yet). The first version followed the parent; that way is
kept as the **legacy mode** for comparison on devices. The message definition is D17's.

- **Start with a key:** allowed only when the TV granted voice and no voice session is open or
  starting; otherwise rejected with `VoiceBusy` or `VoiceNotGranted`, and nothing is sent. Sends
  the key (short; `KEYCODE_SEARCH` by default, `KEYCODE_ASSIST` or `KEYCODE_VOICE_ASSIST` on
  request) and waits until the caller's deadline for the TV to ask for a session ("voice begin"
  from the TV). It answers with the client's "voice begin" for that session and returns the
  session identifier. When the deadline passes, the start fails with a timeout and no session is
  left (parent `test_start_voice_times_out_without_a_response`).
- **The audio configuration** (`VoiceConfig`): **raw**, the default, sets the sample rate
  (8000, 12000, 16000, 24000 or 48000 Hz, 16000 by default; 44100 and 32000 are refused because
  they probably crash the service), mono (`channel_config` 16) and 16-bit (`audio_format` 2) in
  the client's "voice begin", and sends the audio as raw bytes in field 31, in chunks of a fixed
  even size (200 bytes, 6.25 ms at 16 kHz, by default; 2 to 20,480), without padding. Audio that
  does not fill a chunk waits for more; at the end the rest is sent without an odd last byte.
  **Legacy** sends no audio configuration (the TV assumes 8 kHz) and wraps each piece of audio in
  the parent's `RemoteVoicePayload` of 8,192 to 20,480 bytes of samples, as the parent does; the
  crate declares that wrapper itself (D17). The TV does not know it: it plays the header as audio, which turns the speech into noise for odd
  header lengths.
- **Pacing** belongs to the caller: the crate sends every whole chunk at once. A microphone (the
  Remote in M5) delivers in real time anyway; `atv-probe` paces a file itself.
- **End** by the client sends the pending audio, then "voice end", and closes the session; a
  second end does nothing.
- **End by the TV:** field 31 from the TV is a "voice end" (it stopped listening, or did not
  accept the session). The open session closes, pending audio is dropped, the caller gets the
  event `EndedByTv`, and later audio for it is refused; no "voice end" is sent in reply.
- **A session nobody started** (the TV asks while no start waits, for example because an app on
  the TV records) is declined with "voice end" for it, as the analysis describes; the parent ignored
  it (`test_unexpected_voice_begin_is_ignored`). A request while a session is open is reported
  and not answered. A request for session 0 is not answered: the TV rejects 0.
- **Push-to-talk:** with the feature `PTT_ASSISTANT` (16), asked for only on request and granted
  only when the TV offers it, the client begins a session of its own with a negative identifier
  (-1, -2, …) and without a key; the TV does not confirm it. The sample rate must divide 16000.
  Error code 8 from the TV ends that session (event `Rejected`); the connection stays.
- **Errors of the TV** are read as the code of `RemoteErrorCode`, not as a bool, logged by name
  and reported as an event with the kind of message they name. The TV closes the connection after
  every code but 8.
- **What the TV offers** is reported with the ready information: the features (named, push-to-talk
  included), the voice codecs of its configuration (field 3; LC3 is not used: there is no
  encoder) and its service version (`device_info.app_version`).
- **The end of the connection** ends the voice session; requests after it fail.
- **Not sent:** ping requests (the TV answers them with an error and disconnects); features the TV
  does not offer (the configuration asks for the intersection only).

The time limit for the start is a parameter. Its default, 2 seconds, is the one the
`voice-assistant` spec states; M5 may change it after the device test of D-VA-2. The events go to
the receivers of `Session::events()` (a broadcast of 64; a receiver that falls behind loses the
oldest), as they are not state.

**Messages of each direction** (D17, which replaced the shared `RemoteMessage` of this first
revision): the TV's request is `ServerMessage.remote_voice_begin` (`RemoteVoiceSessionRequest`),
the client's begin `ClientMessage.remote_voice_begin` (`RemoteVoiceBegin` with the audio fields);
the client's audio is `ClientMessage.remote_voice_payload` (raw bytes), the TV's end
`ServerMessage.remote_voice_end` (field 31).

### D7 Errors are classified by what the owner of the connection does with them

`Error::kind()` returns one of:

| Kind | Meaning | What M3 / M4 does |
|---|---|---|
| `IdentityRejected` | A TLS alert received from the TV on the remote service, during the handshake or before "remote start" (D8). Carries the alert. | Stop, mark "needs pairing" |
| `Unreachable` | Before the session was ready: refused, unreachable, TCP or TLS timeout, a TLS failure without a received alert, closed without an alert, no "remote start" in time | Retry |
| `Lost` | After the session was ready: closed by the TV, idle, a stalled write, an I/O error or an alert | Retry at once |
| `PairingRejected` | The TV answered a pairing message with a status other than OK | Setup: "authorization error" |
| `InvalidCode` | A code with a wrong form or check characters; the pairing stays open | Setup: ask again |
| `Protocol` | The TV broke the protocol: corrupt framing, an unexpected pairing message | Retry / setup error |
| `InvalidRequest` | Caller error: unknown key, voice busy, voice not granted, no such voice session | Command error |
| `RequestTimedOut` | The TV did not answer a request in time, so far only a voice start without "voice begin"; the session stays open. Added while implementing: the table had no kind for a request that fails on a working connection | Voice: the error "timeout" (M5) |

The variants keep their detail for logs and `atv-probe`. No error text contains a code, a secret
or a key.

### D8 Which TLS alerts mean a rejected identity — decided: any alert before "remote start"

Decided with the maintainers (2026-12-17), after a look at what the Python driver does:

- **The Python driver** (`androidtvremote2` 0.3.3, `androidtv_remote.py:270-273` and `:288-291`)
  treats every TLS error as "needs pairing": an `ssl.SSLError` during the handshake, and one that
  ends the connection before "remote start". That includes an unexpected end of the stream and a
  damaged record, which is how a short network failure became a terminal "needs pairing"
  (D-CL-7, D-RP-5).
- **The rule here** follows the living spec: any error alert the TV sends on the remote service
  during the handshake or before "remote start" is a rejected identity; every other failure, and
  an alert after "remote start", is a failed or lost connection. The alert is kept in the error.
- **Error alert, not a clean close:** `close_notify` is also a TLS alert, but the TV ends the
  connection cleanly with it, so it is a failed connection. This change makes that explicit with
  a MODIFIED requirement "A TV that rejects the identity is told apart" (decided with the
  maintainers, 2026-12-17).
- **Not covered:** a TV that rejects an identity without any alert, by closing or resetting the
  connection during the handshake, would be retried without end. The Python driver happens to
  report that as "needs pairing", because it surfaces as an `ssl.SSLError`. No TV is known to do
  this; device check 8.8 and testers' reports show it. If one does, the answer is a spec delta,
  for example the same rejection on several attempts in a row, not a guess now.
- **Why not only the certificate alerts (the spike):** the two mistakes do not cost the same. A
  wrong "needs pairing" stops the attempts until a Remote uses the TV again, and a success clears
  the mark (ADR 0003). A missed rejection, from a TV that answers an unknown identity with
  `handshake_failure` or `access_denied`, retries forever and never tells the user to pair again.
- **What it costs:** a TV that cannot negotiate a cipher with us (the D-RP-1 case) is reported as
  "needs pairing"; pairing it fails in the same way, so the user does not lose a working TV, and
  `atv-probe tls` tells the cases apart. The device checks and testers' reports record which
  alert each TV sends; a narrower rule needs that evidence and a spec delta.

### D9 App links keep the market prefix of the Python driver — decided: keep

The Python driver calls the library's facade, which sends an identifier without a URI scheme as
`market://launch?id=<identifier>` (`androidtv_remote.py` `send_launch_app_command`; parent test
`test_send_launch_app_command_prefixes_only_app_ids`; Python driver `src/tv.py:958`). The baseline
traced the requirement to the protocol layer (`remote.py`), which sends unchanged, and missed the
facade. The spike already does what the Python driver does; a scheme is a letter followed by
letters, digits, `+`, `-` or `.` and a colon, as Python's `urlparse` reads it.

**Decided** with the maintainers (2026-12-17): keep it, and correct the spec with this change's
MODIFIED requirement, so that a button with a package identifier keeps working after the upgrade.

*Alternative:* send identifiers unchanged as the spec says. Rejected as the default: it changes
what every TV receives for such a button, and no TV is known to open a bare package identifier.

`app-launching` "Any link or package identifier can be opened" says the source is passed to the
TV unchanged; read with this delta it means the driver does not alter the source before the
protocol client. M3 implements app launching and may restate it.

### D10 The Tokio layer

- **One task per pairing and per session**, owning the TLS stream, a read buffer, one sleep
  until the core's deadline and the command receiver. Each loop: wait for a frame, a command, or
  the deadline; hand it to the core with `Instant::now()`; execute the outputs.
- **Writes have a limit:** a write that is not taken by the TV within 10 s ends the session as
  lost (fixes gap 6). The parent has no such limit; its transport buffers without bound.
- **Commands** go through a bounded channel of 16 with a reply each, so a caller waits when the
  connection stalls instead of queueing without limit. Audio is passed as `Bytes` and sliced;
  the crate holds at most the queued calls.
- **The end:** `closed()` returns the end reason (D7). Dropping the `Session` or the `Pairing`
  ends the task and closes the connection; a dropped `connect` closes what it opened (parent
  `test_cancelling_async_connect_closes_protocol_and_idle_task`).
- **TLS** stays as it is (`src/tls.rs`): accept any certificate, check the handshake
  signature, `aws-lc-rs` passed explicitly (ADR 0006).

### D11 Nothing secret and no audio in the log (D-RP-7)

- Logs name message kinds and sizes (`"sent": "secret"`, `"voice_payload", 20480`), never the
  content of a protobuf message, of the code, of the secret, of a key or of audio samples.
  A message the core does not handle is logged by its kind only.
- `Identity` keeps its `Debug` without the key; `Pairing` gets a `Debug` that prints the TV's
  name and the step only.
- A test captures the log at the most detailed level while pairing with the simulated TV and
  while sending audio, and fails if the code, the secret (hex or bytes), the private key PEM or
  the audio pattern appears.

### D12 The parent manifest: machine-readable in `Cargo.toml`, readable in `PARENT.md`

- `[package.metadata.parent]` in the crate's `Cargo.toml`: package `androidtvremote2`, index
  `pypi`, repository `https://github.com/tronikos/androidtvremote2`, licence `Apache-2.0`,
  version `0.3.3`, commit `f95bfb4`. Cargo ignores the table; the version check reads it.
- `crates/androidtv-remote/PARENT.md`: what was taken over (the protocol definitions, the
  pairing secret, the feature bits, the device information of D-RP-4, the voice sizes, the
  tests below), the ported and the not ported tests with reasons, and the deliberate
  differences (table below).

A later rebuilt library (M6, M7) adds the same two entries to its own crate.

*Alternatives:* one `PARENTS.md` at the root (a parser for a Markdown table in CI); a root
`parents.toml` (a second place to keep in step with the crates).

### D13 The parent version check

- `tools/parent-version.py`, in the style of `tools/openspec-version.py`, finds every crate with
  `[package.metadata.parent]`.
  - Without an option it checks the manifest: the fields are present, `PARENT.md` exists, and
    every ported test that `PARENT.md` names exists in the crate.
  - `--latest` reads the PyPI JSON API and fails when the parent has a newer release than the
    synced version. The job summary names the skill of D14 as the next step.
- `.github/workflows/parent-version.yml`:
  - the manifest check on pull requests that touch a crate with a parent, the script or the
    workflow;
  - `--latest` weekly and by hand. The scheduled run only fires on the default branch
    (ADR 0008), so until the cutover it runs on `rust` by hand and on pull requests.
  - `--latest` also on pull requests that touch a crate with a parent, as a **warning
    annotation only**; it does not fail the pull request (decided with the maintainers,
    2026-12-17).

### D14 The tracked agent skill — decided: `.agents/skills/parent-sync/`

Decided with the maintainers (2026-12-17): `.agents/skills/parent-sync/SKILL.md` (Agent Skills
format: name and description in the front matter, then the steps of ADR 0008 item 3), named in
`AGENTS.md`.

`.gitignore` ignores `/.agents` for the OpenSpec skills each developer generates there, so the
exception is narrow and keeps those ignored:

```
/.agents/*
!/.agents/skills/
/.agents/skills/*
!/.agents/skills/parent-sync/
```

The skill takes a parent and a new version, reads the changelog and the diff of source,
protocol definitions and tests between the synced and the new version, sorts each change (bug
fix, device quirk, feature, protocol definition, not relevant), checks our crate with a failing
test first where possible, proposes an issue or an OpenSpec change for each relevant change, and
updates the synced version in a pull request. It copies no code without review and keeps the
parent's attribution.

### D15 Ported tests name their origin

A ported test is written anew in Rust against our core or the simulated TV and carries a doc
comment `Ported from androidtvremote2 0.3.3, tests/<file>::<test>`. The parent is Apache-2.0
without a NOTICE file; the comment and `PARENT.md` are its attribution. Our own tests keep
their names.

| Parent file | Ported | Not ported (reason) |
|---|---|---|
| `test_base.py` | `test_single_message`, `test_multiple_messages_in_one_read`, `test_message_split_in_body`, `test_message_split_inside_length_varint`, `test_complete_message_followed_by_partial_varint`, `test_byte_by_byte_and_arbitrary_splits`, `test_one_byte_at_a_time`, `test_empty_data_is_ignored`, `test_corrupt_length_varint_closes_the_connection`, `test_send_message_writes_length_prefixed_bytes`, `test_round_trip_through_both_sides`; `test_send_message_can_suppress_debug_logging` as the log test of D11 | `test_connection_lost_sets_on_con_lost`, `test_send_message_without_transport_does_not_raise` (asyncio glue); `test_send_message_is_a_noop_when_closing` (deliberate difference: a send after the end is an error) |
| `test_pairing.py` | all 13: `test_start_pairing_completes_the_handshake`, `test_finish_pairing_sends_the_secret`, `test_finish_pairing_handles_odd_hex_length_modulus_and_even_hex_exponent`, `test_duplicate_acks_do_not_raise`, `test_pairing_code_must_be_six_characters`, `test_pairing_code_must_be_hex`, `test_wrong_pairing_code_is_rejected_locally` (plus: the pairing stays open), `test_pairing_requires_a_connection`, `test_start_pairing_times_out`, `test_connection_lost_while_pairing`, `test_error_status_aborts_pairing`, `test_unhandled_message_aborts_pairing`, `test_undecodable_message_aborts_pairing` | — |
| `test_remote.py` | negotiation: `test_configure_reports_device_info_and_negotiates_features`, `test_features_are_intersected_with_the_device`, `test_ime_can_be_disabled_by_the_client`, `test_missing_essential_feature_is_logged_as_an_error` (as a report), `test_unknown_feature_bits_do_not_break_negotiation`, `test_set_active_is_answered`; messages: `test_ping_is_answered_with_the_same_value`, `test_remote_start_updates_is_on_and_resolves_the_future`, `test_ime_key_inject_updates_current_app`, `test_volume_level_updates_volume_info`, `test_remote_error_is_logged_as_an_error`, `test_unhandled_message_is_logged_and_ignored`, `test_undecodable_message_does_not_raise`; commands: `test_send_key_command_accepts_ints_and_names`, `test_send_key_command_rejects_unknown_names` (key part), `test_send_launch_app_command`; voice: `test_start_voice_sends_search_then_voice_begin`, `test_start_voice_times_out_without_a_response`, `test_start_voice_requires_a_connection`, `test_start_voice_rejects_a_second_session`, `test_start_voice_rejects_a_concurrent_session`, `test_losing_the_connection_clears_the_voice_session`, `test_end_voice_sends_the_end_message`, `test_voice_chunks_are_split_and_padded` and `test_voice_chunk_payloads_carry_the_session_id` (in the legacy mode since the revision of D6), `test_send_voice_chunk_requires_a_connection`; idle: `test_idle_disconnect_task_is_replaced_on_activity` (as: activity moves the deadline), `test_idle_disconnect_closes_the_connection` | text input: `test_send_text_uses_the_focused_fields_counters`, `test_ime_show_request_updates_the_field_counter`, `test_ime_batch_edit_is_used_when_key_inject_has_no_counters`, `test_send_key_command_dispatches_the_text_prefix`, `test_send_text_builds_the_batch_edit`, `test_send_text_rejects_empty_text` (D-RP-6, deferred); `test_send_key_command_accepts_directions` and the direction part of `…rejects_unknown_names` (our API takes a typed direction); `test_connection_lost_cancels_the_idle_disconnect_task`, `test_close_cancels_the_idle_disconnect_task`, `test_no_new_idle_task_once_the_transport_is_closing` (asyncio task glue; our timer belongs to the task); `test_unexpected_voice_begin_is_ignored` (ported first; since the revision of D6 a session nobody started is declined) |
| `test_voice_stream.py` | `test_send_chunk_forwards_to_the_protocol`, `test_end_sends_voice_end_once`, `test_send_chunk_after_end_is_refused`, `test_send_chunk_raises_when_the_connection_is_gone` | `test_context_manager_ends_the_session`, `test_context_manager_ends_the_session_on_error` (Python context manager; M5 ends sessions explicitly) |
| `test_androidtv_remote.py` | `test_send_launch_app_command_prefixes_only_app_ids` (D9), `test_commands_after_disconnect_raise`, `test_start_voice_after_disconnect_raises`, `test_finish_pairing_after_disconnect_raises`, `test_cancelling_async_connect_closes_protocol_and_idle_task`, `test_parse_name_and_mac`, `test_parse_name_and_mac_without_a_common_name`, `test_voice_round_trip_through_the_facade` | facade API: `test_send_key_command_forwards`, `test_send_text_forwards`, `test_start_voice_returns_a_stream`, `test_properties_are_none_before_connecting`, `test_properties_follow_the_protocol`, `test_callbacks_are_notified_until_removed`, `test_removing_an_unknown_callback_raises`, `test_disconnect_closes_the_protocol_and_stops_the_timer`, `test_disconnect_is_idempotent`; reconnecting (D-RP-8): `test_disconnect_cancels_the_reconnect_task`, `test_keep_reconnecting_cancels_previous_reconnect_task`; files (the driver stores identities, M3/M4): `test_generate_cert_if_missing_creates_both_files`, `test_generating_a_new_cert_invalidates_the_cached_context`, `test_missing_certificate_raises_invalid_auth` |
| `test_certificate_generator.py` | `test_certificate_matches_the_hostname`, `test_key_is_a_usable_rsa_2048_key`, `test_certificate_is_valid_for_about_ten_years`, `test_modulus_hex_has_an_even_number_of_digits` (as: the modulus has 256 bytes), `test_each_call_generates_a_new_key` | `test_generation_does_not_emit_deprecation_warnings` (Python only) |

The existing 29 unit and 10 simulated-TV tests stay, moved to the new API.

### Deliberate differences from the parent

| Difference | Decided by |
|---|---|
| No reconnect loop; the crate reports the end and its reason | D-RP-8, ADR 0003, ADR 0005 |
| Only a TLS alert of the TV before "remote start" means a rejected identity; the parent treats every `ssl.SSLError` as `InvalidAuth` | D-RP-5, D-CL-7 (and D8) |
| Frames of at most 256 KiB, a length prefix of at most 5 bytes; the parent has no limit | D-RP-3 |
| No secret and no audio in the log; the parent logs every sent message, the pairing secret included | D-RP-7 |
| Sends have results: a request after the end is an error; the parent drops it silently | ADR 0002 (Consequences), ADR 0005 |
| A wrong code (`InvalidCode`), a code the TV refuses (`PairingRejected`) and a lost connection are told apart; the parent raises `InvalidAuth` or `ConnectionClosed` for several of them | D-DP-3 |
| A write the TV does not take within 10 s ends the connection | this design, D10 |
| Connecting has a 10 s limit up to "remote start" | ADR 0005 item 6 |
| A new identity's key is stored as PKCS#8; the parent writes PKCS#1. Both are read | D-RP-2 |
| No text input | D-RP-6 |
| Voice by default as the analysis describes: the audio format in "voice begin", raw audio in 200-byte chunks, no padding; the parent's way is the legacy mode | D6, after the maintainers' analysis of service 7.1 |
| The TV's field 31 ends the voice session; the parent reads it as audio and ignores it | D6 |
| A voice session nobody started is declined with "voice end"; the parent ignores it | D6 |
| Push-to-talk, where the TV offers it | D6 |
| The TV's error is read as a code; the parent reads a bool | D6 |
| `remotemessage.proto` is the maintainers' full definition of service 7.1, with a message type for each direction (`proto/NOTICE.md`) | D17 |
| An app link with the request's other fields on request (package, Play Store redirect, start of playback); the parent sends only the link | D21 |

### D16 `atv-probe`

- Moves to the new API; behaviour of its commands unchanged.
- `tls` prints the received alert by name when the TV refuses the unknown identity, so testers'
  reports answer D8.
- New `voice <host> <file>` (accepted by the maintainers): starts a voice session, sends the
  audio of a WAV file, ends the session, and prints the time until "voice begin". It lets the
  device checks verify the transport before M5.
- **Revised for 0.5.0 (2026-12-18)** with the voice rules of D6, to find out on devices what makes
  voice reliable: by default the new way (16 kHz, raw, 200-byte chunks in real time); `--rate`,
  `--chunk`, `--pace realtime|fast`, `--legacy` (the parent's way, for an A/B comparison),
  `--voice-key search|assist|voice-assist` (not `--key`, which is the identity's key file),
  `--ptt`, `--home` (HOME and 2 s before the key), `--wait`, `--repeat` with `--pause` (attempts
  on one connection and a summary), `--tail` (silence in real time until the TV ends the session).
  Per attempt it prints what was sent (rate, chunk, messages, bytes, duration), when the TV began
  (after the key), whether and when the TV ended the session, the recording app, sessions it
  declined, and errors by name. `connect` and `voice` print whether the TV offers push-to-talk,
  its voice codecs and its service version; `connect --ptt` asks for push-to-talk.
- The file must be PCM with 16-bit samples, mono or stereo; stereo is mixed to mono and a rate an
  integer factor away from the chosen one is converted (averaging down, linear interpolation up),
  without a new dependency. Anything else is refused with a message that shows how to convert it.
- How it is tested:
  - **Unit tests** on WAV data the tests generate (a tone): the accepted formats, the conversions,
    each refused format and a truncated header; the options and their refusals; the pacing.
  - **Against the simulated TV** (`fake-tv`, which simulates voice as D6 describes): attempts in
    real time, the tail stopped by the TV's end, a rejected push-to-talk, a TV that does not ask,
    and the legacy mode.
  - **On a device:** a WAV of a spoken search phrase that the tester creates, for example
    `say -o search.wav --data-format=LEI16@16000 "YouTube"` on macOS. No recording is committed.
- Its version becomes 0.2.0 (0.5.0 with the revision); a release tag is the maintainers' call.
- `--settle <ms>` (0 to 5000, default 200) on `connect`, `key`, `app` and `voice`: the settle time
  of D5, to find on a device the smallest one at which the first key arrives.
- **`volume <host>` (0.7.0, 2026-12-18)**, to find out on devices what a TV takes before the
  driver uses the volume requests of D18: prints the full volume state as the TV reports it
  (output device id, type with Android's name, name, control, minimum, maximum, level, mute) and
  every change; `--set <level>` and `--mute on|off` in one "set volume level", `--adjust
  up|down|mute` with `--times <n>` (1 to 50, 0.3 s apart) for "adjust volume level"; after each
  request it waits up to 3 s for the TV's next volume state and prints it, or says that the TV
  reported no change. A level outside the reported range, or a control that is not variable, is
  noted and the level sent anyway: what the TV does with it is the question. `--watch <s>` prints
  changes afterwards. Tested with unit tests (options, lines, notes) and runs against the
  simulated TV, which applies the requests as D18 describes.
- **`keys <host>` (0.7.0, 2026-12-18)**, the maintainers' request for an interactive key mode:
  connects once, prints a legend, then sends every key typed on the keyboard as a short press
  until Ctrl+C or Ctrl+D (`q` is a letter), echoes each key sent (`→ DPAD_UP`) and prints what the
  TV reports meanwhile (power, app, volume, its errors and voice events). Named `keys`, the plural
  of `key`, which sends one. The mapping is a pure, table-tested function from a key event of the
  terminal to the TV's key code (README "Interactive keys"): arrows to the D-pad, Enter
  `DPAD_CENTER`, Esc `BACK`, letters, digits and punctuation with a code of their own one to one,
  upper case and the other shifted characters with `SHIFT_LEFT` held around the key (start and
  end of a long press; not tested on a TV), Home `HOME`, End `MENU`, Insert `CAPTIONS`, Page Up and
  Down the channel, F1 to F12 the remote's other buttons in the order of a laptop's media row (F4
  search and F5 dictation as on a Mac), Shift+F1 to F4 the colour keys, Shift+F7 to F9 rewind,
  stop and fast forward; anything else is printed as "not mapped" and nothing is sent. A held key
  sends the terminal's repeats, each a short press. The terminal runs in raw mode, restored on
  every exit path (the end keys, an error, a lost connection, a panic). **New dependency
  `crossterm`** (MIT; raw mode and key events on Linux, macOS and Windows), only in `atv-probe`,
  without default features (`events`, `windows`); the probe's archive lists it in its generated
  `THIRD-PARTY-LICENSES.md`, the driver's list does not change.
- **Text input (0.7.0, 2026-12-18)**, after the first device test of `keys`, where the TV's
  on-screen keyboard took the key events in a text field (D19). `keys` prints the focused field
  (hint, label, input type, enter action, text, app; a password as dots), the keyboard, the
  text the TV confirms (`this client's edit` or `changed on the TV`) and a key from elsewhere.
  `--ime-mode` chooses how characters reach the TV's text input: `text` (default: in a focused
  field the probe keeps the text, starting from the TV's, and sets the whole text after each
  key, Backspace deletes, Enter runs the field's action; with the keyboard shown and no field
  known it types blind; otherwise key presses), `type` (always blind typing, Backspace the
  input-method `DEL`), `key` (input-method keys in a field or with the keyboard shown; no Shift),
  `off` (key presses). **Ctrl+T** cycles the modes while the command runs and prints the mode:
  raw mode turns off the terminal's signals and its line editing on Linux and macOS (no
  `SIGINFO` from Ctrl+T on macOS), and Windows consoles deliver Ctrl+T as a key event; no common
  terminal binds it (new tabs are Ctrl+Shift+T or Cmd+T). Arrows, Esc and the function keys stay
  key presses in every mode. What a key does is a pure function (`step`), table-tested; the
  loop stays thin. `text <host> <TEXT> [--submit] [--wait <s>]` waits (10 s by default) for a
  focused field, sets the text, prints what the TV confirms within 3 s, and with `--submit` runs
  the field's action and prints what the TV reports within 3 s; without a field it says to open
  a search field on the TV first. Both run against the simulated TV in tests.
- **`app <host> <app>` (0.7.0, 2026-12-18)** with the request's other fields (D21), to find out
  on devices what they do before the driver uses them: `--package <pkg>`, `--play-store` (needs
  `--package`, a clap error otherwise), `--start-playback`, `--dpad-up` (a short `DPAD_UP` press
  right before the link; the settle time applies to the first message as before), and
  `--full` for all of them (the package is `<app>` itself
  when it is a package identifier; a link needs `--package`, refused otherwise). It prints the
  app before, every field of the request (`not sent` for one left out), then the app the TV
  reports and every change for `--wait <s>` (5 by default, 0 to 600) with the seconds since the
  link. Tested with the parsing tests and runs against the simulated TV, which records the
  request with every field (`Record::app_launches`) and whose app the test changes.
- Every command ends its session with `Session::close` (2026-12-18): the TLS close message, then
  what the TV still sends is read until it closes its side, each within one second. Dropping the
  session would end the connection with a reset when the TV's last messages are unread. It was
  added while keys had no effect on a Chromecast HD; the cause was the key sent right at "remote
  start" (D5), so the close is a clean ending, not that fix.

### D17 The full definition of service 7.1; separate client and TV messages

Decided by the maintainers on 2026-12-18. `remotemessage.proto` is replaced by the maintainers'
definition of the remote channel of Android TV Remote Service 7.1 (from their analysis of
2026-12-17), no longer the parent's file with changes:

- **Every message of service 7.1,** proto2 (presence, closed enums, the defaults of
  `RemoteSetActive` and `RemoteVoiceBegin`). Comments say what a field means and what the TV
  rejects; `[?]` marks what is not confirmed. Names follow the parent where the meaning is the
  same, and the field numbers of the messages the parent knows are the same. Package `remote`, so
  the generated module stays `proto::remote`.
- **One envelope for each direction:** the client encodes only `ClientMessage` and decodes only
  `ServerMessage`; the simulated TV does the opposite (its `Wire` has a type for each direction).
  The TV's messages differ from the client's under ten numbers (1, 2, 20, 21, 22, 30, 31, 50, 60,
  70). This removes the special case of field 31 in the session core: the TV's end decodes as a
  `RemoteVoiceEnd`; a field 31 that is not one makes the whole message undecodable, which is
  ignored as before.
- **The current app** comes from the TV's field 20 as `remote_ime_start_input` with
  `editor_info.package_name` (the same bytes the parent reads as `app_info.app_package`).
- **The key code names** (`RemoteKeyCode`, the parent's enum with the AOSP comments) move to their
  own file `keycodes.proto` in the same package: `RemoteKeyInject.key_code` is a plain `int32`
  in the definition, and `KeyCode` keeps parsing and printing names with the enum.
- **The legacy voice mode** keeps sending the parent's `RemoteVoicePayload` wrapper byte for byte:
  a crate-private `LegacyVoicePayload` in `core/voice.rs`, not part of the definition, without
  audio in its `Debug` output (D11).
- Behaviour is unchanged. The configuration and "set active" carry their feature mask always,
  also 0, where proto3 left a 0 out (the TV read the default -1 for "set active" then).

Alternative rejected: **one shared envelope, as the parent has.** It needs workarounds where the
directions differ (field 31 as bytes decoded by hand in the session core) and reads the TV's
messages 20 to 22 wrongly; text input and volume would add more.

### D18 The full volume state and volume requests

Added on 2026-12-18 with the full definition of service 7.1 (D17), which knows what the parent
read as unknown fields of "set volume level":

- **The report** (`Volume`) keeps level, maximum and mute and their meaning, and adds what the TV
  reports besides: the output device's id (Android's `AudioDeviceInfo.getId()`), type
  (`getType()`) and name, the volume control (none; incremental: up and down only; variable; an
  unknown number kept as it is) and the minimum. The TV sends level, minimum, maximum and mute
  only with variable control (the maintainers' analysis of Android TV Remote Service 7.1): the
  report keeps them optional, `None` when left out, and a negative level counts as left out, so
  a receiver over HDMI-CEC is not reported as "level 0, not muted". Another field the TV leaves
  out has the default of the definition; the device id keeps whether it was there, since a
  request repeats it. The driver takes a percentage and a mute state only from reported values
  and keeps the last ones otherwise, as for a range that disappears (media-player D9).
- **The requests:** "set volume level" with the level, mute or both (only what is given is set;
  neither is refused), and "adjust volume level" with raise, lower or toggle mute, the step
  always set. Both go through the request queue as keys do, on `Session` and `Requests`.
- **The output device:** the TV silently ignores a volume request that does not name the device
  of its current volume state. The core keeps the last volume it reported and names that device,
  unchanged (also left out when the TV left it out). Before the TV reported a volume it refuses
  the request (`NoVolumeState`) rather than guess; without the volume feature granted it refuses
  it too (`VolumeNotGranted`). Both are `InvalidRequest`, and nothing is sent. The level is not
  checked against the range: the TV decides.
- **Not answered:** the TV sends no acknowledgement; it reports the new volume state when it
  applied a request. A request answers `Sent`, as a key does.
- The driver does not use the requests yet: native volume, mute and unmute, and the minimum in
  the percentage are a later change, after the device checks of `atv-probe volume` (D16).

Alternative rejected: **the caller names the device.** Every caller would keep the last report
and race with it the same way; the core already sees every report in order with the requests.

### D19 Text input through the input method

Added on 2026-12-18: in a text field the TV's on-screen keyboard takes the key events of
`atv-probe keys`, so text has to go through the input method (feature IME). The rules follow the
maintainers' analysis of Android TV Remote Service 7.1 (two rounds, 2026-12-17 and 2026-12-18);
the comments of the "Text input" section of `remotemessage.proto` state them. Each rule is one
function of the core, so that a device result changes one place.

- **The focused field** (`TextField`, reported as `Report::TextField`): "start input" comes when a
  field gets or loses the focus and when another app gets the input focus. A field the user can
  type in has an editor id and an input type, both not 0 (the id is new for every focused
  field); otherwise no field has the focus and only the package is set. The report carries the
  editor id, input type, IME options, action label and id, hint, label, package, field id and
  name, and the text (`FieldText`: id, text, selection) when the TV sent it.
- **The current app** is reported from the same message as before, except for the placeholder
  `com.google.android.tv.remote.service`, which the TV names when its own keyboard app reports:
  not an app the user opened, so the current app stays. A fix for the driver as well.
- **The keyboard** shown or hidden (`Report::Keyboard`), **text changes** (`Report::Text`, with
  `predicted`: the TV's echo of this client's own edit), **the selection** (`Report::Selection`).
  The layer keeps them in a second `watch` channel, `Session::text_input()`, so the driver's
  `State` and its change loop are untouched. A key from elsewhere after blind typing (field 24)
  is `Event::ExternalKey`: the text on the TV may have changed.
- **Completions** are logged with their count and not reported: nothing uses them, and their
  text repeats what was typed (D11).
- **The ids:** every version of the text has a new id, a counter without meaning. A batch edit
  is dropped without an answer when it has no edits, names another editor, or names an older
  text id; the TV skips the text id check while this client made the last change. The core
  sends the editor id and the newest text id it received. After its own edit it keeps its own
  text (the TV's text may lag behind a later edit on its way) and takes the id of the TV's
  predicted echo; a change the TV does not mark as predicted is the TV's text.
- **Set text** (`Request::SetText`, `set_text`): one "replace text" from 0 to the length of the
  current text, the robust way, as the TV runs `setComposingRegion` and `commitText`. Lengths and
  positions are UTF-16 code units, as Android's `String` counts (`text_len`: `é` 1, `😀` 2).
  Refused without IME granted (`ImeNotGranted`), without a focused field (`NoTextField`), or
  before the TV reported the field's text (`InvalidTextRequest`); nothing is sent then.
- **The field's action** (`Request::EditorAction`, `editor_action`): `action_id` when it is not 0,
  otherwise `ime_options & 0xFF`; if that is 0 or 1, or the options have
  `IME_FLAG_NO_ENTER_ACTION` (`0x40000000`), the field has no action and a short press of
  `KEYCODE_ENTER` is sent instead.
- **Blind typing** (`Request::TypeText`, `type_text`): a batch edit for the editor 0 with one
  "replace text" that carries only the text. The TV checks no ids and types the text as key
  events (after `end - start` deletions, none here). The fallback while no field is known, for
  example when the keyboard shows but no field information arrived; delete with the
  input-method key `KEYCODE_DEL`. Needs IME only.
- **Input-method key** (`Request::ImeKey`, `ime_key`) and **show or hide the keyboard**
  (`Request::ShowKeyboard`, `show_keyboard`): need IME only; the TV decides what they do without
  a field. While no input method is registered on the TV (right after IME was activated) the
  three IME requests do nothing, without an error.
- **Passwords:** the TV's text of a password field is not reliable. The crate says so
  (`TextField::is_password`); `atv-probe` prints a password's text as dots, and requests and
  `FieldText` never print a text (D11), only its length.
- **`fake-tv`** simulates a field: focus with an editor id and text, the batch edit applied with
  matching ids (a new text id, "text changed" predicted only for the editing session), stale ids
  and empty batches dropped, blind typing into the field or a record, the external key event,
  input-method keys, the keyboard; the crate is tested against it.
- The driver does not use text input: the Integration API has no text entry on the media player
  (issue #13); a later change.

**Open, for the device check 12.12:** which way types text on which device (set text, blind
typing, input-method keys); whether a fast typist outruns the TV's echoes; what a password
field's text is; whether the placeholder package and the external key event appear as
described.

Alternatives rejected: **the parent's way** (one batch with counters it reads from messages it
misreads, `PARENT.md`); **text in `State`**, which would change the driver's state and wake its
change loop on every key; **inserting at the cursor**, which depends on where the cursor is.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Frame length | 256 KiB | Connection closed, `Protocol` |
| Length prefix | 5 bytes | Connection closed, `Protocol` |
| Read buffer | one frame plus one read of 8 KiB | Cannot be exceeded: the length check runs before the body is buffered |
| Connect (TCP, TLS, negotiation up to "remote start") | 10 s | `Unreachable` |
| Pairing: connect, and each answer of the TV | 10 s each | Pairing ends, connection closed |
| Pairing: code shown | none; the TV decides | Ends when the TV closes the connection |
| Silence (nothing received or written) | 16 s | Session ends, `Lost` |
| One write | 10 s | Session ends, `Lost` |
| Command queue | 16 requests | The caller waits |
| State | one snapshot (`watch`) | Older values are replaced |
| Voice sessions per connection | 1 | `InvalidRequest` (`VoiceBusy`) |
| Voice start | caller's limit, default 2 s | Start fails with a timeout, no session left |
| Settle after "remote start" | caller's choice, default 200 ms | Within the connect limit; the session is ready after it |
| Voice payload | raw: the chunk size, 200 bytes by default, even, at most 20,480; legacy: 20,480 bytes, last piece filled to 8,192 | Cut; legacy: split and filled |
| Voice sample rate | 8000, 12000, 16000, 24000 or 48000 Hz; push-to-talk 8000 or 16000 | `InvalidRequest` (`InvalidVoiceConfig`), nothing sent |
| Events for a receiver | 64 | The oldest are dropped for that receiver |
| Closing the connection | 1 s for the graceful TLS close | The connection is dropped. Added while implementing: a TV that stopped reading kept the task forever in the graceful close |

### D20 The pairing definition of service 7.1

Decided by the maintainers on 2026-12-18. `polo.proto` is replaced by the maintainers' definition
of the pairing channel of service 7.1 (from their analysis of 2026-12-18), with the same bytes:

- **The payload is a `oneof`,** as the envelopes of `remotemessage.proto`: a message carries
  exactly one step. The core matches the payload; a message of the client's side from the TV
  (pairing request, configuration, secret) is no answer, as before.
- **`protocol_version` is an `int32` without a default;** the client sends 2 (the TV accepts 2
  to 9), as before. `Status` gains `STATUS_UNKNOWN` (0) and the default `STATUS_OK`.
- **Comments** say what the TV accepts: hexadecimal with 6 symbols and the input role only, the
  secret and the local check of its first byte, one pairing at a time, the wait after failed
  attempts, the error statuses ending the session. Package `polo.wire.protobuf`, so the module
  stays `proto::polo`; the Java options are gone.
- The message names and structure stay those of the Android Open Source Project's `polo.proto`
  (Apache-2.0): its copyright stays in the file, `proto/NOTICE.md` and the licence notice.
- A test pins the bytes of the client's pairing request, options, configuration and secret.

### D21 App links with the request's other fields

Added on 2026-12-18. The TV's "app link launch request" (client field 90, needs `APP_LINK`) has
four fields in the maintainers' analysis of Android TV Remote Service 7.1: `app_link` (1, required,
else `INVALID_ARGUMENT`), `package_name` (2: open the link in this app; ignored when it is not
installed), `redirect_to_play_store` (3: when that app is not installed, open its Play Store page
instead; otherwise nothing happens) and `start_playback` (4: passed to the app as
`android.intent.extra.START_PLAYBACK`). A client may send all four, both flags true, after a
`KEYCODE_DPAD_UP` press right before the link. The crate sent only `app_link` (D9).

- **Additive:** `AppLaunch { link, package, redirect_to_play_store, start_playback }`, a plain
  struct with `AppLaunch::new(link)`, and `Request::LaunchAppWith(AppLaunch)` with
  `Session::launch_app_with` and `Requests::launch_app_with`, through the request queue as
  `LaunchApp`. `launch_app(&str)` and `Request::LaunchApp` are unchanged, byte for byte (a test
  compares the frames), and the driver keeps using them.
- **The link** follows D9 (`app_link()`): a package identifier becomes
  `market://launch?id=<package>`, a link with a scheme is sent unchanged.
- **Only what is asked for is sent:** a package of `None` and a flag of `false` are left out of the
  message, not sent as empty or false, so a launch without them is the plain request. The core
  does not refuse `redirect_to_play_store` without a package (the TV decides, it means nothing
  then); `atv-probe` does.
- **The D-pad press is not part of the request:** the caller sends it as a key before the link,
  in the same queue, so it reaches the TV first. Whether it helps (to wake the TV or dismiss a
  screensaver) is a question for the device check, as is what each field does.
- **The driver is not changed:** whether it sends the package, the playback flag or the D-pad
  press for an app button is a later change, after device check 14.5.
- `fake-tv` records every request with its four fields as sent (`AppLaunchRequest`, `None` for a
  field left out); the simulated TV opens nothing.

Alternatives rejected: **a builder**, for three optional fields a struct with `Default` reads as
well; **changing `launch_app` to send Google's fields**, which would change what every TV gets for
an app button before a device showed that it helps; **sending the flags as false**, which differs
from the plain request for no gain.

## Risks / Trade-offs

Failure Mode Analysis (pairing and identities, the TV connection, voice audio):

- [A TV sends an alert for a reason other than the identity before "remote start" (D8)] → The
  alert is kept in the error and logged; device checks and `atv-probe` reports record which
  alerts TVs send; narrowing the rule is a spec change with evidence.
- [The refactor changes what goes on the wire] → The existing 10 simulated-TV tests and the
  ported parent tests run against the new core before the old session code is removed; the
  pairing secret test against the reference values stays.
- [An existing pairing stops working] → The test with the identity written by the Python
  driver (`tests/data/python_driver_*.pem`) stays; device check 3.
- [A TV stops reading and a write blocks] → 10 s write limit, then `Lost` (D10).
- [A TV keeps the connection open without pings] → 16 s idle; sending counts as activity, as the
  spec states.
- [A corrupt length makes the client buffer] → The length is checked before the body is
  buffered; at most 256 KiB plus one read.
- [A late "voice begin" after the start timed out leaves the TV in voice search] → Declined with
  "voice end", as a session nobody started is (D6, revised
  2026-12-18); the device checks show whether that closes the TV's voice search.
- [The analysis of service 7.1 is wrong for a device or an older service version] → The legacy
  mode stays, and `atv-probe voice --legacy` compares both ways on the device; the rate and the
  chunk size can be changed; the report names the service version.
- [Raw audio at 48 kHz in 200-byte chunks means 240 messages a second] → Each is a small write;
  the chunk size is the caller's choice.
- [Audio reaches the log] → Logs name kinds and sizes only; the log test of D11.
- [The pairing code or secret reaches the log or an error text] → Same test; `InvalidCode`
  carries a fixed text, never the code.
- [The user cancels on the TV while the Remote shows the code entry] → The pairing task keeps
  reading and reports the closed connection; `finish` returns it (M4: "connection refused").
- [A client name that is not ASCII (`UC_CLIENT_NAME`)] → Identity generation fails with
  `Identity`; the certificate's DNS name has to be ASCII. M4 decides how the setup handles it;
  not checked whether the Python driver accepts such a name.
- [The parent releases a fix we miss] → The version check (D13) and the skill (D14).
- [M1 and M2 both change the crate's `Cargo.toml`] → M2's implementation starts after M1's
  phase 1 (workspace dependencies) is merged, and takes its dependencies with
  `workspace = true` (tasks phase 0).
- Trade-off: a core plus a layer is more code than the spike's loop, and the API of `atv-probe`
  changes. Accepted by ADR 0005.

## Migration Plan

Nothing is migrated: no stored data, no driver yet. Rollback is reverting the pull request.

Order: M1 phase 1 merged; then the phases of `tasks.md`. The old session and pairing code is
removed only when the new core passes the existing tests.

**Verification target:**
- Unit and property tests of the wire layer and both cores, with tables of inputs and times.
- The simulated TV in `tests/` (TLS, a real Tokio runtime, paused time for 16 s and 10 s):
  the existing 10 tests plus voice, an undecodable message, an alert after "remote start", a
  stalled write, a mistyped code followed by the right one, a cancelled pairing, and the log
  test.
- The ported parent tests, each with its origin.
- No SDK test client: the crate has no SDK.
- **Device checks by the maintainers** on NVIDIA SHIELD, onn and Chromecast with Google TV, with
  `atv-probe` (listed in `tasks.md`). **Nothing in M2 is verified on a real TV** until they run.

## Open Questions

- Which alert each TV sends for an unknown identity (D8, decided as "any alert"): recorded by
  the device checks and `atv-probe` reports; a narrower rule only with that evidence.
- A late "voice begin" after a timed-out start (FMA above): now declined; the device checks
  confirm it.
- Whether the new voice rules (D6, after the analysis of service 7.1) hold on devices, older
  service versions included: device check 8.7. Whether the TV's request after push-to-talk also
  comes as a "voice begin" (then the open session leaves it unanswered): the same check.
- The sample rate for M5: the `voice-assistant` spec states 8 kHz from the Remote and no
  conversion; the crate takes 8 kHz in either mode, its default is 16 kHz. M5 decides.
- ~~Whether to split `RemoteMessage` into a client and a server message, as the analysis
  recommends.~~ **Decided by the maintainers on 2026-12-18:** split, with the full definition of
  service 7.1 (D17).
- ~~ADR 0005 item 4 says both protocol definitions are "kept unchanged", and item 5 makes
  androidtvremote2 the reference.~~ **Decided by the maintainers on 2026-12-18:** until the first
  stable release, ADRs are amended in place (ADR 0001 item 6, `docs/adr/README.md`). ADR 0005 items
  4 to 6 now allow the listed changes of `remotemessage.proto`, name the analysis as a reference
  beside the parent, and state the settle time.
- D-RP-1 stays open: whether any TV needs CBC suites, finite-field DHE, renegotiation or an RSA
  key under 2048 bits.

## Deviations found while implementing

Recorded with task 9.2; none changes behaviour a user, a Remote or a TV observes, so the spec
delta stays as it is.

- **Error kind `RequestTimedOut`** for a voice start the TV does not answer (D7 table).
- **Closing has a limit of 1 s** (bounds table): the graceful TLS close of a connection the TV no
  longer reads hung the task. The stalled-write test found it.
- **An alert after "remote start" is tested in the core only.** A simulated TV built on `rustls`
  cannot be made to send a fatal alert on demand once the session runs; the core's table tests
  cover the classification, and the layer passes the error it reads through unchanged. Before
  "remote start" the simulated TV refuses the client certificate, which makes `rustls` send a
  real alert, and the layer test checks it.
- **The pairing core** reports `Paired` without the TV's certificate: the layer already holds it.
  A code given while the pairing does not wait for one is refused as `InvalidCode`.
- **The session core** counts a message as written when it emits it, as the parent does; the
  layer reports nothing extra. A second end of a voice session answers `Ok` and sends nothing.
  Silence before "remote start" ends as `Timeout` (Unreachable), not `Idle`. Requests after the
  end fail as `Lost`.
- **Loading an identity checks the key against the certificate** (asked for in the review of
  #216): `Identity::from_pem` refuses a key whose public key differs from the certificate's.
  Otherwise the mismatch would only show in the TLS handshake, as a TV that refuses the identity,
  and the driver would mark the TV "needs pairing" for a fault of the stored files.
- **`futures-util` left the crate** with the codec, besides `tokio-util`. `Error::from_io` is
  public, so `atv-probe` can name an alert.
- **`atv-probe` has no simulated TV of its own.** Its own logic is unit-tested (the WAV reader, the
  text of a refusal); the voice transport it uses is checked in order against the crate's
  simulated TV (`a_voice_search_reaches_the_tv_in_order_and_in_pieces`).
- **The log test installs a process-wide subscriber**: a subscriber for one thread missed events
  whose call sites other tests registered first.
- **The no-I/O check of the core stops at the `#[cfg(test)]` line**: tests may read the clock.

- **Voice after the analysis of service 7.1 (2026-12-18):** D6 and D16 were revised in place; the
  spec delta modifies the voice requirements. `remotemessage.proto` is no longer the parent's file
  unchanged (`proto/NOTICE.md`), and `PARENT.md` lists the differences. The parent tests of the
  former voice sizes run against the legacy mode; `test_unexpected_voice_begin_is_ignored` is no
  longer ported, since the behaviour differs on purpose. The test of the write limit uses the
  legacy mode: its 20 KB messages fill the socket buffers at once, 200-byte messages take longer
  than the test's pause before it stops the clock.
- **The full definition of service 7.1 (2026-12-18):** D17. The tests are adapted to the new
  types only. The parent's `test_unhandled_message_is_logged_and_ignored` now uses a message of
  the TV the client does not follow (since D19 the audio devices, field 60, which service 7.1
  never sends), since the parent's example, an app link from the TV, is no message of the TV. A test of the TV's field 31 that is not a "voice end"
  sends the raw bytes. The client's "voice begin" can no longer carry package names, so that
  assertion went. The spec delta names the new message types and `keycodes.proto` in the
  requirements on messages and keys; their behaviour is the same.

## Device results

**Chromecast HD** (Google TV, remote service 7.1.1035172387), 2026-12-17, `atv-probe` 0.3.0:

- **8.1 `tls`:** ports 6466 and 6467 both TLS 1.3, `TLS13_AES_256_GCM_SHA384`, RSA 2048-bit certificate signed with SHA-256 RSA; an unknown identity is refused with the alert `CertificateUnknown` (the class design D8 takes as "pairing needed").
- **8.2 `pair`:** found and paired.
- **8.4 `connect`:** manufacturer Google, model Chromecast HD; supported features ping, key, IME, voice, power, volume, app link and the unknown bit 0x10 (0x27f); granted without `--voice`: ping, key, IME, power, volume, app link. Power off and on with the TV's remote were reported, and the foreground app (`com.google.android.apps.tv.launcherx`, `net.init7.tv`). Volume is reported `0/0` while on and `25/25` around standby: this device reports no volume of its own while it plays (HDMI-CEC); input for M3c's volume handling.
- **8.5:** `app` with `https://www.youtube.com` launched YouTube. `key` panicked at its start (two arguments named `key`); with the fix of #245 keys work.
- **8.7 `voice`:** the voice session did not begin, neither within 2 s nor within 5 s ("no answer from the TV … while waiting for the TV to begin voice"), although the device reports voice as supported and grants it. The crate starts a session exactly as the parent does (`KEYCODE_SEARCH`, then waiting for "voice begin", `remote.py` `start_voice`), so the parent most likely fails on this device too. Open: whether the Python driver's voice works on this device, whether the Android TV Remote Service needs the microphone permission on Google TV, and the result on SHIELD; a run with `-v` shows whether the TV answers anything.

**Chromecast HD**, 2026-12-18, `atv-probe` 0.5.0 (a short test of about five attempts):

- **`connect`:** push-to-talk is offered (supported 0x27f, the bit 0x10 is `ptt_assistant`), voice codecs `LC3`, remote service 7.1.1035172387.
- **8.7 `voice`, default (16 kHz, raw, 200-byte chunks):** the TV asked for a voice session only after the third `KEYCODE_SEARCH` of a connection, then 138 ms after the key (app `com.google.android.katniss`); the first two keys got no request within 2 s. A later single attempt with `--wait 6000` got no request either. The first search key of a connection was sent right at "remote start" and was likely ignored (below); the results are to be repeated with the settle time, with `--legacy`, `--home` and `--voice-key assist`.
- **8.7 `voice --ptt`:** works reliably (the maintainers' report); 1.3 s of 16 kHz audio sent in session -1.
- **8.7 `voice` with the settle time (200 ms):** 6 of 6 attempts began on the first `KEYCODE_SEARCH` (the maintainers' report).
- **`key`:** no key had any effect, without an error, with 0.5.0 and with 0.4.0 alike (a day before 0.4.0 worked), while the driver's keys worked. `atv-probe key` sends its key right at "remote start". With a fresh pairing and a diagnostic client that sends DPAD_RIGHT after a delay: 0 ms and 7 ms (right after the first volume message) were ignored, 50, 100, 200 ms (three tries each), 300 ms and 1 s were taken; closing at once after the key made no difference. Hence the settle time of D5. Every `voice` attempt with a key was the first message after "remote start" too, so those results are to be repeated with the settle time.

**Chromecast HD**, 2026-12-18, `atv-probe` from the full message definition of service 7.1 (task
11.4, the maintainers' report): `connect`, `key DPAD_RIGHT`, `app`, `voice`, `voice --ptt` and
`voice --legacy` all work, with the same results as 0.5.0.

`atv-probe` 0.7.0 `keys` in a macOS terminal, 2026-12-18 (task 12.7, the maintainers' report): the
key input works, and the terminal works normally after the exit.

`atv-probe` 0.7.0 text input, 2026-12-18 (task 12.12, the maintainers' report): text input works
in the search of the Android TV home screen, where the key events of `keys` were taken by the
on-screen keyboard before. Other apps and fields are not tested yet.

`atv-probe` built from the pairing definition of D20, 2026-12-18 (task 13.3, the maintainers'
report): `pair` pairs a TV, and `connect` connects with the new pairing.

`atv-probe app` with the request's other fields (D21), 2026-12-18 (task 14.5, the maintainers'
report): the device check passed. A package identifier alone, sent as
`market://launch?id=<package>`, opens the app's Play Store page on the tested device; the
driver's built-in apps open by the links the apps handle.
