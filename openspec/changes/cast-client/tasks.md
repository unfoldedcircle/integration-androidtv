# Tasks

Dependencies: phase 0 first, and only after M2 (#216) is merged into `rust`. Phases 1, 2, 4 and 6
can then run in parallel. Phase 3 needs 1 and 2. Phase 5 needs 3 and 4. Phase 7 needs 5. Task
6.4 needs 3 and 5. Phase 8 needs 7. Phase 9 comes last.

File ownership, so parallel worktrees do not collide: phase 0 creates `crates/google-cast/Cargo.toml`
(its `[package]`, `[dependencies]`, `[dev-dependencies]`, `[lints]`), `src/lib.rs`, `src/error.rs`
and adds the member to the root `Cargo.toml`; phase 1 owns `crates/google-cast/proto/`,
`src/framing.rs`, `src/message.rs`, `src/proto/`, `crates/protogen/` and `about.hbs`; phase 2 owns
`src/status.rs`; phase 3 owns `src/core/` and `tests/core_has_no_io.rs`; phase 4 owns
`crates/androidtv-remote/src/tls.rs`; phase 5 owns `src/client.rs`, `src/api.rs` and
`tests/fake_receiver.rs`, and adds their modules to `src/lib.rs`; phase 6 owns `PARENT.md`, the
`[package.metadata.parent]` table of the crate's `Cargo.toml`,
`.github/workflows/parent-version.yml` and `.agents/skills/parent-sync/SKILL.md`; phase 7 owns
`crates/atv-probe/`.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings` and `cargo test --locked` passing. A ported test carries the doc comment
`/// Ported from PyChromecast 14.1.1, tests/<file>::<test>` (design D16).

## 0. The crate on M2's workspace

- [x] 0.1 Start from `rust` after #216 is merged. Create `crates/google-cast` (library `google_cast`, MPL-2.0 headers) with the dependencies of the proposal taken with `workspace = true`: `rustls` and `tokio-rustls` with `std` only and **no provider feature**, `prost`, `bytes`, `serde_json`, `tokio`, `tracing`, `thiserror`; dev-dependencies `proptest`, `tracing-subscriber`, `rcgen`, `tokio` with `test-util`, and `androidtv-remote`; add it to the workspace members. Verify `cargo build --locked -p google-cast`, that `cargo tree -p google-cast -e normal` lists neither `ucr-integration` nor `androidtv-remote`, and that the crate's own manifest enables no provider feature of `rustls` or `tokio-rustls` (read from `cargo metadata --no-deps --format-version 1`; design D5).
- [x] 0.2 Write `src/lib.rs` with the crate documentation (layers, the parent, the bounds table of the design), the constants (port 8009, the connection, heartbeat, receiver and media namespaces, `sender-0`, `receiver-0`) and `src/error.rs` with `Error`, `Error::kind()` and the kinds of design D12; verify a unit test per kind for `kind()` and that no `Display` text contains a value passed in as payload.

## 1. Wire: definition, framing, messages

- [x] 1.1 Add `proto/cast_channel.proto` unchanged from PyChromecast 14.1.1 (`chromecast_protobuf/cast_channel.proto`) and `proto/NOTICE.md` with its origin (Chromium `extensions/common/api/cast_channel`, via PyChromecast) and the BSD-3-Clause text with the Chromium copyright line (design D4); verify the file is byte-identical to the parent's at commit `ef0ac3f`.
- [x] 1.2 Extend `crates/protogen` to generate both crates (a list of crate, proto files and output names) and generate `src/proto/cast_channel.rs`; verify `cargo run -p protogen` leaves the protocol crate's generated files unchanged and writes the Cast types, and that a round trip of a `CastMessage` through `prost` keeps every field.
- [x] 1.3 Add a fixed section "Protocol definitions" with the Chromium notice to `about.hbs` and regenerate `THIRD-PARTY-LICENSES.md`; verify the CI step `cargo about generate … && git diff --exit-code` passes and the notice is in the file.
- [x] 1.4 Implement the frame decoder and encoder in `src/framing.rs` (design D3): the 4-byte length checked to 1..=65,536 before the body is buffered, the encoder refusing a larger message. Verify with tests: the largest frame is accepted, 0 and 65,537 are errors before any body byte is buffered; and these ported from `tests/test_socket_client.py`: `test_read_partial_message`, `test_read_several_messages`.
- [x] 1.5 Add property tests of the decoder: any split of a valid stream yields the same frames; arbitrary bytes never panic and never buffer more than one frame plus one read; verify with `cargo test --locked -p google-cast framing`.
- [x] 1.6 Implement `src/message.rs`: build a `CastMessage` with a JSON payload (source `sender-0`), and read a received frame into an inbound message (source, namespace, type, request number, the JSON object); a frame that does not decode, a binary payload, a payload that is not a JSON object or has no `type` is reported as ignored with its kind only. Verify with tests for each ignored case, and port from `tests/test_receiver.py`: `test_response_without_type_is_not_handled`.

## 2. Status values and the merge

- [x] 2.1 Implement the receiver status of design D9 in `src/status.rs`: the first application, its namespaces, session and transport; volume level, mute, control type and step interval; standby and active input; an absent or mistyped value is no value. Verify with table tests, including a status without `applications`, a volume without `level` (no level, not 1.0) and the parent's field names.
- [x] 2.2 Implement the media status and its merge of design D8: `status: []` changes nothing; absent fields keep their value; `idleReason` is cleared when absent; `metadata` replaced as a whole when present; `extendedStatus.media` used when `media` is absent; an unknown `playerState` kept as `Other`. Verify with table tests, including the spec scenarios "A report with the position only" and "Next item without an album" of `cast-media-info`.
- [x] 2.3 Give `MediaStatus` a `Debug` that prints image addresses without query and fragment (design D14); verify a test with `X-Plex-Token` in an image address fails when the token is printed.
- [x] 2.4 Add property tests: arbitrary JSON values never panic in either parser, and merging a status into itself changes nothing; verify with `cargo test --locked -p google-cast status`.

## 3. The core

- [x] 3.1 Create `src/core/mod.rs` and `tests/core_has_no_io.rs` (copied from the protocol crate); verify the test passes and fails when a `tokio` line is added under `src/core/`.
- [x] 3.2 Implement the start of a connection, the virtual connections and the heartbeat in `src/core/connection.rs` (design D2, D6): on `Connected` CONNECT to `receiver-0`, GET_STATUS, PING; `Ready` on the first receiver status; the connect deadline; PING 10 s after the last, `Lost` 20 s after the last PONG; PING answered with PONG; CONNECT before the first message to a destination. Verify with table tests of inputs and times, and port from `tests/test_socket_client.py`: `test_channel_not_open_when_connecting` (as: the first message to a destination is preceded by CONNECT).
- [x] 3.3 Implement following the app (design D6): join, change, same app, no media namespace, the 1 s delay for the Audible app, CLOSE from the receiver answered with CLOSE and a receiver GET_STATUS. Verify with table tests and port from `tests/test_new_cast_status.py`: `test_new_app_on_same_transport`, `test_same_app`.
- [x] 3.4 Implement the media status gate of design D7: only from the followed transport; after a join, broadcasts dropped until the answer to its GET_STATUS, or until that request times out; the media status forgotten on a change; the state names transport, session and the time taken. Verify with the spec scenarios "Status of the app before" and "Broadcast before the answer", a late status of a new session on the same transport, and a join whose answer never comes.
- [x] 3.5 Implement the requests of design D10: request numbers (from 1, wrapping, skipping 0), at most 16 pending of the caller, the answer by number and namespace, success on the status type, `Refused` with type and reason on any other type, `Timeout` after 10 s, `NoMediaSession` without sending, `InvalidRequest` for a position or level that is not finite or a negative position, the level clamped to 0..1, SEEK without `resumeState`, every pending request failed with the end reason. Verify with table tests for each, including the spec scenarios "Refused", "No answer", "Nothing plays", "Above the range".
- [x] 3.6 Implement `Close` (CLOSE to every open virtual connection in the order opened, then `End(Closed)`) and `Ended`; verify with a test ported from `tests/test_socket_client.py`: `test_cleanup_closes_all_channels`.
- [x] 3.7 Add the passive-only property test (design, Risks): arbitrary sequences of frames, requests, ticks and closes never panic, and every message the core sends is CONNECT, CLOSE, PING, PONG, GET_STATUS, SET_VOLUME to `receiver-0` or SEEK to the followed transport, never LAUNCH, LOAD, STOP or a queue type; verify it fails when the core is made to send a LAUNCH.
- [x] 3.8 Add the remaining property tests: never more than 16 pending requests of the caller and 2 of the core, no deadline later than 20 s after the last PONG, a media status in the state always comes from the followed transport; verify with `cargo test --locked -p google-cast core`.
- [x] 3.9 The followed app is asked for its media status every 5 s while its player has media, and `playbackRate` is read (Deviations; #149, #324, after the change); unit tests: asked until idle, not while it reports by itself, a refused and an unanswered question.

## 4. The TLS configuration without identity

- [x] 4.1 Add to `crates/androidtv-remote/src/tls.rs` a public function that returns the existing configuration without a client certificate (same verifier, `aws-lc-rs` passed explicitly, TLS 1.2 and 1.3) and document it (design D5); verify with a test against a TLS server with a self-signed certificate that the handshake succeeds and no client certificate is sent, and that the protocol crate's existing tests still pass.

## 5. The Tokio layer and the trait

- [x] 5.1 Implement `src/client.rs` (design D11): `connect(address, port, tls, options)` with the 10 s limit up to `Ready`, one task per connection, one sleep at the core's deadline, the 10 s write limit, the command queue of 16 with a `oneshot` reply, the `watch` state, `closed()`, `close()` within 1 s, drop without waiting. Verify against a simulated receiver in `tests/fake_receiver.rs` over `tokio::io::duplex` with paused time: connect, follow, switch, a late status of the app before, CLOSE from the receiver, seek while playing and while paused (no `resumeState` on the wire), volume, mute, a refusal, a request timeout, a silent receiver (`Lost` after 20 s), a receiver that stops reading (`Lost` after 10 s), a too large frame (`Protocol`), closing, and port from `tests/test_socket_client.py`: `test_read_message_before_connection_closed`, `test_read_connection_closed`; and from `tests/test_receiver.py`: `test_response_without_type_is_routed`.
- [x] 5.2 Implement `src/api.rs` (design D13): the traits `CastConnector` and `CastSession`, `CastState` and the data types, and `TlsConnector` implementing the connector; verify a test that drives the simulated receiver only through the traits, and a test fake connector in the test file compiles against them.
- [x] 5.3 Add one test over real TLS: the simulated receiver with an `rcgen` self-signed certificate behind `tokio-rustls`, the client with the configuration of task 4.1; verify connect, a status and closing.
- [x] 5.4 Add the log test of design D14: capture the log at `trace` while a media status with a token in an image address, in `contentId` and in `customData` and a receiver status pass through the simulated receiver; verify it fails when a payload is logged.
- [x] 5.5 Update the crate documentation in `src/lib.rs` (layers, the trait, the bounds, the parent); verify `cargo doc --no-deps -p google-cast` builds without warnings.

## 6. Parent tracking (ADR 0008)

- [x] 6.1 Add `[package.metadata.parent]` to `crates/google-cast/Cargo.toml` (package `PyChromecast`, index `pypi`, repository `https://github.com/home-assistant-libs/pychromecast`, licence `MIT`, version `14.1.1`, commit `ef0ac3f`) (design D15); verify `cargo metadata --format-version 1` shows the table.
- [x] 6.2 Write `crates/google-cast/PARENT.md`: the parent and its MIT licence, what was taken over, the ported and the not ported tests with reasons (design D16), the deliberate differences with their dispositions, and the credit to `oxicast` (MIT OR Apache-2.0) if its test structure is adapted; verify every test name in it exists in the parent at tag `14.1.1`.
- [x] 6.3 Add `crates/google-cast/**` to the paths of `.github/workflows/parent-version.yml` and name `PyChromecast` for `crates/google-cast` as a second example in the description of `.agents/skills/parent-sync/SKILL.md`; verify the workflow runs on this pull request and `python3 tools/parent-version.py --latest` reports PyChromecast with the latest release on PyPI.
- [x] 6.4 After phases 3 and 5, run `python3 tools/parent-version.py`; verify it finds every ported test named in `PARENT.md` and fails when one of their doc comments is removed.

## 7. atv-probe cast (design D17, if the maintainers confirm it)

- [x] 7.1 Add `atv-probe cast <host>` with `--seek`, `--volume`, `--mute` and `--watch` (design D17), using `google-cast` and the configuration of task 4.1; it prints the TLS version and cipher suite, the changes of receiver and media status (image as host and path only), the result of a command and the end reason. Verify against the simulated receiver of the crate's tests (a test or a documented manual run) and document it with examples in `crates/atv-probe/README.md`.
- [x] 7.2 Set the `atv-probe` version to 0.3.0; verify `atv-probe --version`.

## 8. Device checks

Run by a maintainer with `atv-probe cast` built from the pull request, on **NVIDIA SHIELD**,
**onn** and **Chromecast with Google TV**, each with its Android TV / Google TV version noted in the
pull request. Until then nothing in this change is verified on a device.

- [ ] 8.1 `atv-probe cast <host>` on each device: the TLS version and cipher suite of port 8009; the connection is established without a client certificate; the receiver status shows.
- [ ] 8.2 On each device, start from the launcher at least YouTube, Netflix, Plex and Spotify (and one more streaming app per device), play something, and record whether a media status appears and with which fields (title, artist, album, images, duration, type); compare with a session cast from a phone.
- [ ] 8.3 Connect while a video plays and disconnect again: the video keeps playing and no app is started or stopped (passive only).
- [ ] 8.4 Switch from one playing app to another: after the switch no media of the first app is printed (D-CI-3).
- [ ] 8.5 `--seek` while playing and while paused, in two apps: the position changes and a paused video stays paused (D-CI-8).
- [ ] 8.6 `--volume 30`, `--mute on` and `--mute off`: record whether the TV's volume and mute change (with HDMI-CEC volume where the device has it) and which control type is reported (input for the open question on `fixed`).
- [ ] 8.7 Standby with the device's own remote during `--watch`: record what the receiver reports (standby, app), whether and how the connection ends, and whether port 8009 accepts a connection in standby.
- [ ] 8.8 Disconnect the device from the network during `--watch`: the connection is reported lost after about 20 seconds.
- [ ] 8.9 `--watch 600` with something playing: the connection stays up for 10 minutes (the heartbeat is tolerated) and the number of apps in the receiver status is recorded (open question on several apps).

## 9. Records

- [x] 9.1 `CHANGELOG.md`: an entry under "Unreleased" for `atv-probe` 0.3.0 with the `cast` command (or, if phase 7 is dropped, no entry: the crate has no user-visible effect until M6b); verify the entry follows Keep a Changelog.
- [ ] 9.2 Feed every deviation found while implementing back into `design.md` and, where behaviour changed, into the spec delta, in the same pull request; record the device results of phase 8 in the pull request; verify `npx @fission-ai/openspec@2.4.1 validate --changes --strict --no-interactive` passes.

## Workflow follow-up

- Merge the implementation pull request after review and the device checks.
- Archive the change (`openspec archive cast-client`) in its own pull request after that merge, naming the implementation pull request.
- M6b `cast-media-info` uses the trait of design D13.
- Tag `atv-probe-v0.3.0` only when the maintainers ask for it.
