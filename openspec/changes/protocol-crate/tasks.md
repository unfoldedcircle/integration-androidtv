# Tasks

Dependencies: phase 0 first. Phases 1, 2 and 7 can then run in parallel. Phases 3 and 4 need 1
and can run in parallel with each other. Phase 5 needs 1 to 4. Phase 6 needs 5. Task 7.6 needs
5. Phase 8 needs 6. Phase 9 comes last.

File ownership, so parallel worktrees do not collide: phase 1 owns `src/error.rs`,
`src/framing.rs` and creates `src/core/mod.rs` and `tests/core_has_no_io.rs`; phase 2 owns `src/identity.rs` and
`src/device_cert.rs`; phase 3 owns `src/core/pairing.rs`; phase 4 owns `src/core/session.rs` and
`src/core/voice.rs`; phase 5 owns `src/lib.rs`, `src/pairing.rs`, `src/session.rs`, `src/tls.rs`
and `tests/fake_tv.rs`; phase 6 owns `crates/atv-probe/`; phase 7 owns `PARENT.md`, `tools/`,
`.github/workflows/parent-version.yml`, `.agents/skills/parent-sync/`, `.gitignore` and `AGENTS.md`. The crate's `Cargo.toml`
is touched by phase 1 (dev-dependencies), phase 5 (removes `tokio-util`) and phase 7
(`[package.metadata.parent]`), each in its own section.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings` and `cargo test --locked` passing. A ported test carries the doc comment `Ported from
androidtvremote2 0.3.3, tests/<file>::<test>` (design D15).

## 0. Start on M1's workspace

- [x] 0.1 Start from `rust` after M1's phase 1 (workspace dependencies) is merged, take the crate's dependencies with `workspace = true`, and verify `cargo build --locked -p androidtv-remote -p atv-probe` passes and `cargo tree -p androidtv-remote` lists no `ucr-integration` (ADR 0005).

## 1. Errors and framing

- [x] 1.1 Add `Error::kind()` with the kinds of design D7 (`IdentityRejected`, `Unreachable`, `Lost`, `PairingRejected`, `InvalidCode`, `Protocol`, `InvalidRequest`) and the voice errors (`VoiceBusy`, `VoiceNotGranted`, no such voice session); verify with a unit test per kind that `kind()` and the `Display` text are as designed and that no `Display` text of `InvalidCode` contains the code passed in.
- [x] 1.2 Turn `src/framing.rs` into a decoder of frames without `tokio-util` (design D3): bytes in, frames out, the 256 KiB and 5-byte limits checked before a body is buffered, plus an encoder of a message; keep the old codec until phase 5 removes its users. Verify with the existing framing tests moved over and these ported from `test_base.py`: `test_single_message`, `test_multiple_messages_in_one_read`, `test_message_split_in_body`, `test_message_split_inside_length_varint`, `test_complete_message_followed_by_partial_varint`, `test_byte_by_byte_and_arbitrary_splits`, `test_one_byte_at_a_time`, `test_empty_data_is_ignored`, `test_corrupt_length_varint_closes_the_connection`, `test_send_message_writes_length_prefixed_bytes`, `test_round_trip_through_both_sides`.
- [x] 1.3 Add `proptest` (MIT OR Apache-2.0) as a dev-dependency and property tests of the decoder: any split of a valid stream yields the same frames; arbitrary bytes never panic and never buffer more than one frame plus one read; verify with `cargo test --locked -p androidtv-remote framing`.
- [x] 1.4 Create `src/core/mod.rs` declaring the modules `pairing`, `session` and `voice` as empty files, and a test `tests/core_has_no_io.rs` that no file under `src/core/` uses `tokio` or `std::time::Instant::now` (design D2: no I/O, no clock); verify the test passes and fails when such a line is added.

## 2. Identity and certificates

- [x] 2.1 Port from `test_certificate_generator.py`: `test_certificate_matches_the_hostname` (CN and SAN DNS name, issuer equals subject), `test_key_is_a_usable_rsa_2048_key`, `test_certificate_is_valid_for_about_ten_years`, `test_modulus_hex_has_an_even_number_of_digits` (as: the modulus has 256 bytes), `test_each_call_generates_a_new_key`; verify with `cargo test --locked -p androidtv-remote identity`.
- [x] 2.2 Port from `test_androidtv_remote.py`: `test_parse_name_and_mac` (the three subjects, on certificates built in the test) and `test_parse_name_and_mac_without_a_common_name`; verify with `cargo test --locked -p androidtv-remote device_cert`.
- [x] 2.3 Give `GeneratedIdentity` a `Debug` that hides the key PEM and test it as `debug_does_not_print_the_key` does; verify the test fails when the key is printed.

## 3. Pairing core

- [x] 3.1 Implement the pairing state machine of design D4 in `src/core/pairing.rs` (inputs: frame, `submit_code`, tick, connection ended; outputs: messages, "code shown", paired with the TV's certificate, end with reason; `deadline()`); verify with table tests of inputs and times.
- [x] 3.2 Port from `test_pairing.py` against the core: `test_start_pairing_completes_the_handshake`, `test_finish_pairing_sends_the_secret`, `test_finish_pairing_handles_odd_hex_length_modulus_and_even_hex_exponent`, `test_duplicate_acks_do_not_raise`, `test_pairing_code_must_be_six_characters`, `test_pairing_code_must_be_hex`, `test_wrong_pairing_code_is_rejected_locally`, `test_start_pairing_times_out`, `test_error_status_aborts_pairing`, `test_unhandled_message_aborts_pairing`, `test_undecodable_message_aborts_pairing`; verify each passes.
- [x] 3.3 Add the tests for the spec's mistyped code: after `InvalidCode` the core is still in "code shown", has sent nothing, and the right code then pairs; verify the test fails against a core that leaves the state.
- [x] 3.4 Add property tests: any sequence of frames and ticks ends in paired or failed or waits, never panics, and never sends the secret before a code passed the check; verify with `cargo test --locked -p androidtv-remote core::pairing`.

## 4. Session core with voice

- [x] 4.1 Implement the session state machine of design D5 in `src/core/session.rs`: negotiation, ready report, reports of power, app and volume, ping answers, the 10 s connect and 16 s idle deadlines, ignored messages, key and app-link requests, the end reasons of D7 (an error alert before "remote start" is `IdentityRejected`, afterwards `Lost`; a clean close with `close_notify` before "remote start" is `Unreachable`, not `IdentityRejected`); verify with table tests.
- [x] 4.2 Port from `test_remote.py` against the core: `test_configure_reports_device_info_and_negotiates_features`, `test_features_are_intersected_with_the_device`, `test_ime_can_be_disabled_by_the_client`, `test_missing_essential_feature_is_logged_as_an_error` (as a report), `test_unknown_feature_bits_do_not_break_negotiation`, `test_set_active_is_answered`, `test_ping_is_answered_with_the_same_value`, `test_remote_start_updates_is_on_and_resolves_the_future`, `test_ime_key_inject_updates_current_app`, `test_volume_level_updates_volume_info`, `test_remote_error_is_logged_as_an_error`, `test_unhandled_message_is_logged_and_ignored`, `test_undecodable_message_does_not_raise`, `test_send_key_command_accepts_ints_and_names`, `test_send_key_command_rejects_unknown_names` (key part), `test_send_launch_app_command`, `test_idle_disconnect_task_is_replaced_on_activity` (as: activity moves the deadline), `test_idle_disconnect_closes_the_connection`; verify each passes.
- [x] 4.3 Add the app-link rule of the spec delta (design D9) and port `test_androidtv_remote.py::test_send_launch_app_command_prefixes_only_app_ids` with its six cases, plus `1app:x` and `:x`; verify with `cargo test --locked -p androidtv-remote app_link`.
- [x] 4.4 Implement the voice transport of design D6 in `src/core/voice.rs` and the session core (start with a deadline, one session, audio split and filled, end, "voice begin" without a start ignored, the end of the connection ends the voice session); verify the spec scenarios "50000 bytes" (20480, 20480, 9040) and "Short audio" (3000 bytes become 8192) as tests.
- [x] 4.5 Port from `test_remote.py`: `test_start_voice_sends_search_then_voice_begin`, `test_start_voice_times_out_without_a_response`, `test_start_voice_rejects_a_second_session`, `test_start_voice_rejects_a_concurrent_session`, `test_losing_the_connection_clears_the_voice_session`, `test_end_voice_sends_the_end_message`, `test_voice_chunks_are_split_and_padded` (all seven sizes), `test_voice_chunk_payloads_carry_the_session_id`, `test_unexpected_voice_begin_is_ignored`; and from `test_voice_stream.py`: `test_send_chunk_forwards_to_the_protocol`, `test_end_sends_voice_end_once`, `test_send_chunk_after_end_is_refused`; verify each passes.
- [x] 4.6 Add property tests of the session core: arbitrary frames and ticks never panic, at most one voice session exists, every voice payload has 8192 to 20480 bytes, and no deadline is later than 16 s after the last activity; verify with `cargo test --locked -p androidtv-remote core::session`.

## 5. Tokio layer

- [x] 5.1 Rewrite `src/pairing.rs` as a task around the pairing core (design D10): it reads while the code is shown, `finish` can be called again after `InvalidCode`, a closed connection ends it; move the existing pairing tests of `tests/fake_tv.rs` to it and add: a mistyped code followed by the right one pairs over one connection; the simulated TV closing while the code is shown makes `finish` return a closed connection. Port `test_pairing_requires_a_connection`, `test_connection_lost_while_pairing`, `test_finish_pairing_after_disconnect_raises`; verify with `cargo test --locked -p androidtv-remote --test fake_tv`.
- [x] 5.2 Rewrite `src/session.rs` as a task around the session core: one sleep at the core's deadline, the 10 s write limit, the command queue of 16, the `watch` state, `closed()` with the end reason, voice calls; move the existing session tests and add with the simulated TV and paused time: an undecodable message keeps the session; an alert after "remote start" ends it as `Lost`; an error alert before it is `IdentityRejected` and carries the alert; a TV that closes with `close_notify` before it is a connection failure; a TV that stops reading ends the session after 10 s; a full voice round trip (port `test_voice_round_trip_through_the_facade`); port `test_start_voice_requires_a_connection`, `test_send_voice_chunk_requires_a_connection`, `test_send_chunk_raises_when_the_connection_is_gone`, `test_commands_after_disconnect_raise`, `test_start_voice_after_disconnect_raises`, `test_cancelling_async_connect_closes_protocol_and_idle_task`; verify with `cargo test --locked -p androidtv-remote --test fake_tv`.
- [x] 5.3 Add the log test of design D11 (dev-dependency `tracing-subscriber`, MIT): capture the log at trace level while pairing and while sending audio with the simulated TV; it fails if the code, the secret in hex or bytes, the key PEM or the audio pattern appears; port `test_send_message_can_suppress_debug_logging` as part of it; verify the test fails when a message's `Debug` output is logged.
- [x] 5.4 Remove the old codec, `tokio-util` from the crate and the spike's session loop; update the crate documentation in `src/lib.rs` (core and layer, bounds, the parent); verify `cargo doc --no-deps -p androidtv-remote` builds without warnings and the test with the Python driver's identity (`an_identity_stored_by_the_python_driver_connects`) still passes.

## 6. atv-probe

- [x] 6.1 Move `atv-probe` to the new API (design D16); verify `cargo build --locked -p atv-probe` and that `discover`, `tls`, `pair`, `connect`, `key` and `app` run against the simulated TV of a test or by hand with unchanged output.
- [x] 6.2 Print the received alert by name in `tls` when the remote service refuses the unknown identity; verify with a test against a simulated TV that rejects the certificate.
- [x] 6.3 Add `voice <host> <file>` (a WAV of PCM, 16-bit, 8 kHz, mono; another format is refused with a message that shows how to convert it) and print the time until "voice begin"; document it in `crates/atv-probe/README.md` with the commands to create such a file; verify with unit tests on WAV data the tests generate (the accepted format; stereo, 16 kHz, 8-bit, compressed and a truncated header refused) and a run against the simulated TV that checks the search key, "voice begin", the payload sizes and "voice end" in that order.
- [x] 6.4 Set the `atv-probe` version to 0.2.0; verify `atv-probe --version`.

## 7. Parent tracking (ADR 0008)

- [x] 7.1 Add `[package.metadata.parent]` to the crate's `Cargo.toml` (package `androidtvremote2`, index `pypi`, repository, licence `Apache-2.0`, version `0.3.3`, commit `f95bfb4`) (design D12); verify `cargo metadata --format-version 1` shows the table.
- [x] 7.2 Write `crates/androidtv-remote/PARENT.md`: the parent, what was taken over, the ported and the not ported tests with reasons (design D15), and the deliberate differences with their dispositions; verify every test name in it matches the parent's tests at `v0.3.3`.
- [x] 7.3 Add `tools/parent-version.py` (MPL-2.0 header): without an option it checks the manifest and that every ported test named in `PARENT.md` exists in the crate; `--latest` fails when PyPI has a newer release; verify it passes on the tree, fails with a version set to `0.3.2`, and fails when a named test is renamed.
- [x] 7.4 Add `.github/workflows/parent-version.yml` with the triggers of design D13 (`--latest` on pull requests as a warning annotation only); verify the pull request runs it green and a manual run of `--latest` passes.
- [x] 7.5 Add the sync skill at `.agents/skills/parent-sync/SKILL.md` with the narrow `.gitignore` exception of design D14, and name it in `AGENTS.md`; verify `git check-ignore` keeps a generated `.agents/skills/openspec-x/` ignored and tracks the skill; verify by a dry run against `v0.3.2` to `v0.3.3` of the parent that it produces a sorted change list and no code change.
- [x] 7.6 After phase 5, run `python3 tools/parent-version.py` and verify every ported test named in `PARENT.md` is found.

## 8. Device checks

Run by a maintainer with `atv-probe` built from the pull request, on **NVIDIA SHIELD**, **onn**
and **Chromecast with Google TV**, each with its Android TV / Google TV version noted in the pull
request. Until then nothing in this change is verified on a real TV.

- [ ] 8.1 `atv-probe tls` on each device: protocol, cipher suite, key size; and the alert the remote service sends for an unknown identity (feeds design D8).
- [ ] 8.2 `atv-probe pair` on each device: the code is shown with the client name; a mistyped code is asked for again without a new code on the TV; the right code pairs.
- [ ] 8.3 `atv-probe connect --cert --key` with an identity the Python driver paired, on each device that has one: connects without pairing.
- [ ] 8.4 `atv-probe connect` on each device: manufacturer, model, granted features; standby with the TV's own remote reports off and the connection stays; an app change and a volume change are reported.
- [ ] 8.5 `atv-probe key` short and `--long`, and `atv-probe app` with a link and with a package identifier (the market prefix of design D9) on each device.
- [ ] 8.6 Disconnect the device from the network during `connect`: the session ends as lost after about 16 seconds.
- [ ] 8.7 `atv-probe voice` 0.5.0 (design D6, D16) with a WAV of a spoken search phrase on SHIELD and Chromecast with Google TV (onn if it grants voice), noting the remote service version and whether push-to-talk is offered (`connect`): A/B with `--repeat 5 --pause 5000`, the default (16 kHz, raw, 200-byte chunks, real time) against `--legacy`; then `--home`, `--tail 8000` (does the TV end the session itself?), `--ptt` where offered, and `--rate 8000` or `--voice-key assist` where the default fails. Note per attempt: begun or not, the time until "voice begin", ended by the TV or the client, errors by name, whether the search ran and the words were recognised; no voice search stays open afterwards (input for D-VA-2, S5 and the sample rate of M5).
- [ ] 8.8 Clear the storage of "Android TV Remote Service" on one device and run `atv-probe connect`: the identity is reported as rejected, with the alert.

## 9. Records

- [x] 9.1 `CHANGELOG.md`: an entry under "Unreleased" for `atv-probe` 0.2.0 (voice command, the alert in the TLS report); verify the entry follows Keep a Changelog.
- [x] 9.2 Feed every deviation found while implementing back into `design.md` and, where behaviour changed, into the spec delta, in the same pull request; record the device results of phase 8 in the pull request; verify `npx @fission-ai/openspec@2.4.1 validate --changes --strict` passes.

## 10. Voice after the analysis of remote service 7.1 (2026-12-18)

The maintainers' analysis of Android TV Remote Service 7.1 (2026-12-17) changed what the crate
knows about voice (design D6, D16). Device check 8.7 verifies it.

- [x] 10.1 Change `remotemessage.proto` minimally (the audio fields of "voice begin", field 31 as bytes, the error code, the TV's voice codecs) and record each change in `proto/NOTICE.md`; regenerate with `cargo run -p protogen`; verify the analysis' bytes of "voice begin" (16 kHz, 48 kHz, legacy) in a test.
- [x] 10.2 Voice in the core and the layer as design D6 revises it: `VoiceConfig` raw (rate, chunk) or legacy, keys, push-to-talk, the TV's end, declining a session nobody started, error codes by name, the events, the TV's codecs and service version; verify with unit tests, a property test of the chunking and the extended property test of the session machine.
- [x] 10.3 Simulate it in `fake-tv` (a request after a voice key, the recorded begin and audio, the TV's end, a request nobody started, push-to-talk started or rejected with code 8, an invalid format rejected with `INVALID_ARGUMENT` and a disconnect) and test the crate against it.
- [x] 10.4 `atv-probe` 0.5.0 with the options of design D16, the WAV conversion, the report per attempt and the summary; README section and `CHANGELOG.md`; verify with unit tests and runs against the simulated TV.
- [x] 10.6 `Session::close`: a graceful close (the TLS close message, then reading until the TV closes, each within one second) used by every `atv-probe` command, so that a command ends without resetting the connection; verify against the simulated TV that the TV reads the last key and sees a clean end.
- [x] 10.7 Ready 200 ms after "remote start" (`START_SETTLE`, design D5), since a Chromecast HD ignores a key sent at once; verify in the core's table tests (not ready before, ready after, the power state at once) and with the driver's tests against the simulated TV.
- [x] 10.8 The settle time is the caller's (`Options::settle`, zero allowed) and `atv-probe --settle <ms>` sets it; ADR 0005 is amended in place (items 4 to 6), as the maintainers decided that ADRs are amended until the first stable release (ADR 0001 item 6 and the rule texts); verify with the core's table test of the settle time and the probe's parsing test.
- [x] 10.5 Records: design D6, D16, bounds, risks, open questions and deviations; the spec delta's voice requirements; `PARENT.md`; verify `openspec validate --changes --strict` and `python3 tools/parent-version.py`.

## 11. The full definition of remote service 7.1 (2026-12-18)

The maintainers replaced the message definition by their full definition of service 7.1, with a
message type for each direction (design D17, ADR 0005 item 4).

- [x] 11.1 Replace `proto/remotemessage.proto` by the maintainers' definition (comments without how it was obtained, every `[?]` kept, package `remote`), move the key code names to `proto/keycodes.proto`, regenerate with `cargo run -p protogen`; verify that the definition without comments equals the maintainers' (every message, enum, field number, type, label and default) and that `src/proto/remote.rs` is what `protogen` writes.
- [x] 11.2 Port the session core, the framing tests, `fake-tv` (a `Wire` with a type for each direction) and the crate's tests to `ClientMessage` and `ServerMessage`; the current app from `remote_ime_start_input`, the TV's field 31 as `RemoteVoiceEnd`, the legacy wrapper as a crate-private message; verify `cargo test --locked` with every existing test passing, adapted to the new types only, the legacy bytes unchanged and the log test of D11 green.
- [x] 11.3 Records: `proto/NOTICE.md` (origin, what the parent's definition has wrong), `PARENT.md`, the licence notice of `about.hbs` and `THIRD-PARTY-LICENSES.md`, ADR 0005 item 4 amended in place, design D17, the spec delta of the message and key code requirements, `CHANGELOG.md`; verify `openspec validate --changes --strict`, `python3 tools/parent-version.py` and the licence check.
- [x] 11.4 Device check: `atv-probe` from this change against a TV, `connect`, `key DPAD_RIGHT`, `app`, `voice`, `voice --ptt` and `voice --legacy`, with the same results as 0.5.0. Done on the Chromecast HD, 2026-12-18 (design, "Device results").

## 12. Volume, keys and text input (2026-12-18)

The full definition of service 7.1 (D17) knows the TV's volume state and the client's volume
requests (design D18), and its text input (design D19). `atv-probe volume`, `keys` and `text`
check on devices what a TV takes before the driver uses them.

- [x] 12.1 Report the full volume state (`Volume`: level, minimum, maximum and mute, each `None` when the TV leaves it out as it does without variable control; output device id, type and name, the volume control) and add the requests "set volume level" (level and/or mute) and "adjust volume level" (raise, lower, toggle mute) to the core, `Session` and `Requests`, naming the output device of the last report and refused without a report or without the volume feature (design D18); the driver adapts to the extended struct and takes a percentage and a mute state only from reported values; verify with the core's table tests, the extended property test (a volume request is sent only after a report and names its device) and `cargo test --locked`.
- [x] 12.2 Simulate it in `fake-tv`: the full volume state, set and adjust applied for the current output device and reported to every session, a request for another device ignored, every request recorded; verify with its unit tests and the crate's tests against the simulated TV.
- [x] 12.3 `atv-probe` 0.7.0 with `volume <host>` (design D16): the full state and its changes, `--set`, `--mute`, `--adjust` with `--times`, the wait for the TV's report, `--watch`; README section "Volume" and `CHANGELOG.md`; verify with unit tests and runs against the simulated TV.
- [x] 12.4 Records: design D5, D16, D18, the spec delta's volume requirements, `PARENT.md`; verify `openspec validate --changes --strict` and `python3 tools/parent-version.py`.
- [ ] 12.5 Device check (maintainers): `atv-probe volume <host>` on the Chromecast HD, and on a TV or streamer whose sound goes through a CEC receiver if one is available: the reported device, type, name, control, minimum and maximum with the TV's speakers, HDMI ARC and the CEC receiver; then `--set` within and outside the range, `--mute on` and `--mute off`, `--adjust up --times 3`, `--adjust down`, `--adjust mute`, and `--watch 30` while using the TV's own remote. Note per action whether the TV (or the receiver) changed and what it reported (input for the driver's native volume).
- [x] 12.6 `atv-probe keys <host>` (design D16): the mapping as a pure function, the legend, raw mode restored on every exit path, the TV's reports printed, `crossterm` as a new dependency of the probe only; README section "Interactive keys" with the table and `CHANGELOG.md`; verify with the table tests of the mapping, runs against the simulated TV (keys in order with Shift held, Ctrl+C ends, the TV's reports printed, a lost connection ends the command), `cargo deny` and the probe's licence list for Linux and Windows.
- [ ] 12.7 Device check (maintainers): `atv-probe keys <host>` on Linux, macOS and Windows terminals: the arrows, Enter, Esc, letters in a search field, upper case and shifted characters (does the TV take Shift held around a key?), F1 to F12 and Shift+F1 to F4; a held arrow key moves on; the terminal works normally after Ctrl+C, Ctrl+D and after the TV was unplugged from the network. *(macOS, 2026-12-18: key input works and the terminal works normally after the exit; Linux, Windows and the details above are open.)*
- [x] 12.8 Text input in the core and the layer (design D19): the report of the focused field (editor id and input type not 0; editor information and text), the keyboard, text changes with `predicted`, the selection, the external key event; the current app as before without the TV's placeholder package; completions logged only; the requests set text (whole text, UTF-16 lengths, the newest ids, the client's own text kept over its echoes), the field's action (`action_id`, else `ime_options & 0xFF`, else `KEYCODE_ENTER`), blind typing (editor 0), the input-method key and show or hide the keyboard, on `Session` and `Requests`, refused with `ImeNotGranted`, `NoTextField` or `InvalidTextRequest` and nothing sent; `Session::text_input()` beside the unchanged `State`; verify with the core's table tests (UTF-16 with `é` and emoji, ids across echoes, the action rule, refusals, no text in debug output), the extended property test and `cargo test --locked`.
- [x] 12.9 Simulate a text field in `fake-tv`: focus with an editor id and text, batch edits applied with matching ids (a new text id, "text changed" predicted only for the editing session), stale ids, other editors and empty batches dropped, blind typing into the field or a record and the external key event, input-method keys, the keyboard shown, hidden and on request; verify with its unit tests and the crate's tests against the simulated TV.
- [x] 12.10 `atv-probe` (design D16): `keys` prints the text field, the keyboard and the TV's text, and types through the input method with `--ime-mode text|type|key|off` and Ctrl+T at run time; `text <host> <TEXT> [--submit] [--wait <s>]`; README section "Text input" and `CHANGELOG.md`; verify with the table tests of `step`, the line tests (a password as dots) and runs against the simulated TV (each mode in a focused field; set, confirm and submit; no field).
- [x] 12.11 Records: design D5, D16, D19; the comments of the text input section of `remotemessage.proto` (regenerated, wire unchanged); the spec delta's text input requirements and the current app; `PARENT.md` and traceability; verify `openspec validate --changes --strict` and `python3 tools/parent-version.py`.
- [ ] 12.12 Device check (maintainers): in a search field (YouTube, the TV's own search) and a login field, `atv-probe keys <host>` in each `--ime-mode` (Ctrl+T): which mode types, whether the TV confirms each text (`this client's edit`), lower and upper case, `é`, `ü` and an emoji, Backspace, Enter (which action, whether the search runs); fast typing; with the keyboard shown but no field reported, whether blind typing works and a key of the TV's own remote prints the key from elsewhere; whether the app line stays when the TV's keyboard reports; `atv-probe text <host> "…" --submit`. Note the device, the app, the field line the probe printed, and per mode what the TV did. *(2026-12-18: text input works in the search of the Android TV home screen; the other apps, fields, modes and details above are open.)*

## 13. The pairing definition of service 7.1 (2026-12-18)

The maintainers replaced the pairing definition by their definition of service 7.1, with the same
bytes (design D20, ADR 0005 item 4).

- [x] 13.1 Replace `proto/polo.proto` by the maintainers' definition (the payload as a `oneof`, `protocol_version` an `int32`, `STATUS_UNKNOWN` and the default `STATUS_OK`, comments without how it was obtained, the AOSP copyright kept, package `polo.wire.protobuf`), regenerate with `cargo run -p protogen`; port the pairing core, `fake-tv` and the tests to the `oneof`; verify with a test of the bytes of the client's messages and `cargo test --locked`.
- [x] 13.2 Records: `proto/NOTICE.md`, the licence notice of `about.hbs` and `THIRD-PARTY-LICENSES.md`, `PARENT.md`, ADR 0005 item 4 amended in place, design D20; verify `openspec validate --changes --strict`, `python3 tools/parent-version.py` and `tools/check-headers.sh`.
- [x] 13.3 Device check (maintainers): pair a TV with `atv-probe pair <host>` from this change, then `atv-probe connect <host>`. Done, 2026-12-18 (design, "Device results").

## 14. App links with the request's other fields (2026-12-18)

The TV's "app link launch request" also names the app to open the link in, a Play Store redirect
and the start of playback (design D21). `atv-probe app` sets them, to find out on devices what
they do before the driver uses them.

- [x] 14.1 `AppLaunch` and `Request::LaunchAppWith` in the core, `launch_app_with` on `Session` and `Requests` through the request queue; the link as D9 makes it, a field not asked for left out; `launch_app` unchanged; verify with the core's table tests (the fields sent, the frame's bytes, a launch without the fields equal to `LaunchApp`), the extended property test and `cargo test --locked`.
- [x] 14.2 `fake-tv` records the request with its four fields (`Record::app_launches`); verify with its test against the crate.
- [x] 14.3 `atv-probe app` (design D16): `--package`, `--play-store` (needs `--package`), `--start-playback`, `--dpad-up`, `--full`, `--wait <s>`; prints every field sent, then the app the TV reports and its changes; README section "App launch" with "What to report", `CHANGELOG.md`; verify with the parsing tests and runs against the simulated TV (the D-pad press before the full request, the app printed, a plain link alone, no wait).
- [x] 14.4 Records: design D5, D16, D21, the spec delta's app link requirement, `PARENT.md` and traceability; verify `openspec validate --changes --strict` and `python3 tools/parent-version.py`.
- [x] 14.5 Device check (maintainers): on the Chromecast HD and any other device, `atv-probe app <host>` with a YouTube video link alone and with `--package com.google.android.youtube.tv --start-playback`, a package identifier alone, with `--package` (the same identifier) and with `--full` (app or store page: the TV's Play Store handles `market://launch?id=`, and the maintainers saw the store page there, 2026-12-18), and `--play-store` with a package that is not installed (and without it). Per case: which app opened and on which screen, whether playback started, what the Play Store redirect did, and with the screensaver running whether `--dpad-up` changes anything. *(2026-12-18: passed, the maintainers' report.)*

## Workflow follow-up

- Merge the implementation pull request after review and the device checks.
- Archive the change (`openspec archive protocol-crate`) in its own pull request after that merge, naming the implementation pull request.
- Tag a release of `atv-probe` (`atv-probe-v<version>`) only when the maintainers ask for it.
