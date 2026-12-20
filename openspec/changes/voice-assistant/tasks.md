# Tasks

Order and dependencies. The implementations of M2, M3a–M3d and M4 are merged on `rust`; nothing
else is a prerequisite, and **the SDK needs no change** (design "What the SDK does not provide").
Phase 1 comes first: phases 5 and 6 use the crate's voice requests. Phases 2, 3 and 4 are
independent of each other and of phase 1. Phase 5 needs 1, 2 and 3. Phase 6 needs 2, 4 and 5.
Phase 7 is independent of all others. The device checks (V) need a pre-release with
phases 1–7. Phase 8 comes last.

File ownership (paths relative to `crates/intg-androidtv/` unless stated): phase 1 owns
`crates/androidtv-remote/src/session.rs`, `crates/androidtv-remote/src/core/session.rs` and
`crates/atv-probe/`; phase 2 owns `src/store/record.rs`, `src/store/mod.rs`, `src/store/python.rs`,
`src/setup/search.rs`, `src/setup/pairing.rs` and their tests;
phase 3 owns `src/profiles.rs`, `src/profiles/load.rs`; phase 4 owns `src/entities/voice/plan.rs`;
phase 5 owns `src/device/commands.rs`, `src/device/task.rs`, `src/device/network.rs`,
`src/device/machine.rs` (`TvInfo`), `src/device/registry.rs` and `tests/device_task.rs`; phase 6
owns `src/entities/voice/mod.rs`, `src/entities/mod.rs` and `tests/voice.rs`; phase 7 owns
`locales/*.json`, `docs/settings.md` and `README.md`. `tests/machine_has_no_io.rs`
gets one line per new pure module, from the phase that adds it.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo test --locked` and `cargo deny check licenses sources` passing. No test logs
or compares audio in a log line.

## 0. Start

- [x] 0.1 Record the maintainers' decisions of 2026-12-18 in `design.md` (Context) and amend ADR 0005 item 6 in place with its `Amended` row (design D11); verified in this plan's pull request.

## 1. The protocol crate and `atv-probe`

- [x] 1.1 Add `start_voice_with`, `send_voice` and `end_voice` to `Requests` in `crates/androidtv-remote/src/session.rs`, on the same request queue; `Session`'s methods delegate to them (design D4); verify with a test against the crate's simulated TV that a voice session started, fed and ended through a `Requests` clone reaches the TV in order between two keys sent on the same handle, and that the requests fail with `Lost` after the session ended.
- [x] 1.2 Set `START_SETTLE` to 100 ms in `crates/androidtv-remote/src/core/session.rs` (design D11) and its documentation; verify the core's table tests of the settle time pass with the new value (ready at 100 ms, not at 99 ms) and the default `Options` carry 100 ms.
- [x] 1.3 `atv-probe`: the `--settle` default follows `START_SETTLE` (100 ms); `README.md` says 100 ms and that the driver takes the value from the TV's device profile, 100 ms without one; bump to 0.6.0 (a changed default; a release tag is the maintainers' call); verify the test at `src/main.rs:467` passes and `cargo run -p atv-probe -- key --help` shows the default.

## 2. Push-to-talk support in the stored TV

- [x] 2.1 Add `supports_push_to_talk: bool` to the device information of `Tv` in `src/store/record.rs`, member `supports_push_to_talk`, default `false`, read as `false` when absent; a change of it is `Changed::entities`; a `TvStore` method stores it when it differs, whatever the manufacturer (design D17); verify with tests: a record, a backup and a Python import without the member read `false`; the round trip keeps `true`; an older record's unknown member is kept next to it; storing the same value writes nothing; a change marks an entity change and not a connection change.
- [x] 2.2 The reading after the pairing (`src/setup/search.rs` `DeviceRead`, `src/setup/pairing.rs`) learns push-to-talk support from `SessionInfo::supported` and stores it with the TV (`device-pairing`); verify with the setup tests against `fake-tv` that a TV offering push-to-talk is stored with `true` and one without with `false`, and a failed reading leaves `false`.

## 3. The settle time in the profiles

- [x] 3.1 Read `settle_ms` in `src/profiles.rs` (design D11): a whole number from 0 to 2000, otherwise ignored with a `warn` that names the file, the rest of the profile kept; `Profile::settle()` returns it or 100 ms; verify with table tests: absent → 100 ms; 0, 400, 2000 kept; 2001, -1, 2.5, `"fast"`, `null` → 100 ms with one warning each, and the profile's commands still loaded; the shipped profiles load unchanged (none sets the member).
- [x] 3.2 Document `settle_ms` in `docs/command_mapping.md` (what it does, the range, the default, when to raise it, how `atv-probe --settle` finds the value); verify the documented example is a profile that the test loader accepts.

## 4. The format check and the trigger (pure)

- [x] 4.1 Create `src/entities/voice/plan.rs` with `check(audio) -> Result<RawConfig, Refused>` (design D1) and `trigger(profile_id, offered, granted, rejected) -> (VoiceTrigger, Note)` (design D2); add it to `tests/machine_has_no_io.rs`; verify with table tests: 1 channel I16 at 16000 Hz accepted with 16000 Hz and 200-byte chunks; every other API rate (8000, 11025, 22050, 24000, 44100, 48000), 2 channels, U8, I32, F32 refused; the profile: none and an unknown id take the preferred profile (an unknown id noted for the log); push-to-talk only for `ptt` (named or preferred) × granted × not rejected; `ptt` not granted gives the search key with a note; `search` and every other combination give the search key.

## 5. The voice start in the TV's task

- [x] 5.1 `TvRequests` gains the voice requests and `Connection` the voice events of the session (`src/device/network.rs`); `TvInfo` gains what the connection granted (voice, push-to-talk) and whether the TV offers push-to-talk; the machine emits a store effect when the offer differs from the stored value, at every connection, and the task writes it with phase 2's method (design D17); the scripted network of the task tests supports them; verify the existing task tests pass, a new one sees `TvInfo` with voice and push-to-talk granted, and a TV stored with `false` that offers push-to-talk is stored with `true` at its connection (and `true` to `false` the other way), once.
- [x] 5.2 The session options per attempt (design D9): voice and push-to-talk with the option `voice`, the settle time of the device profile selected for the stored manufacturer and model (the registry hands the task the device profiles); verify with the scripted network that a TV with voice connects with both asked for, one with voice off asks for neither, a TV whose device profile has `settle_ms` 400 connects with 400 ms, and a changed `voice` reconnects.
- [x] 5.3 `Command::Voice(VoiceStart)` and `DeviceCommands::voice` returning a `VoiceLink` (design D4, D5): one step through the sequencer, executed with `start_voice_with`; verify with the scripted network and paused time: a start queued behind a key is sent after it; a held button is ended before the start; not connected and needs pairing answer at once; a key queued behind the start waits for the TV's request.
- [x] 5.4 The open voice session in the task (design D5): `end_voice` when the link's guard drops without `finish`, before another start, and before a stop; `EndedByTv`, `Rejected` and the end of the connection reported to the link; the rejection remembered for the connection; verify with tests for each path, a property test that no voice session stays open on the TV after its link is gone while the connection is open, and a test against `fake-tv` that a dropped link sends "voice end" and a standby during a session sends "voice end" before the close.

## 6. The voice-assistant entity

- [x] 6.1 Create `src/entities/voice/mod.rs` and register the entity in the hooks for a TV with the option `voice`: `voice_assistant.<identifier>`, the catalog name, `with_audio(1, 16000, I16)`, no features, the voice profiles of design D16 from `supports_push_to_talk` (`ptt` "Push-to-talk" and `search` "Voice search", preferred `ptt`; or `search` alone, preferred), the state following the media-player entity, added and removed when the option changes, redefined in the `changed` hook when `supports_push_to_talk` changes; verify with the SDK's test client: the entity with its `audio_cfg`, profiles and preferred profile in `available_entities` for a TV with and without push-to-talk, none without voice; after the stored support changes, `available_entities` shows the new profiles; the state `ON`, `OFF`, `UNAVAILABLE` with the media player.
- [x] 6.2 The handler (design D1–D3, D6–D8): the format check, the wait for a connection up to the TV's connection wait, 1.5 s by default (3 s until the change `sdk-update-2`, a fixed 1.5 s until the change `connect-wait`), the trigger, `ready` after the TV asked (key) or at once (push-to-talk), the first chunk before push-to-talk, the audio through the link, `finish` at the end, the results of the D8 table; verify in `tests/voice.rs` with the SDK's test client (sending `voice_start` with and without `profile_id`) and `fake-tv`: `profile_id` `search` on a TV with push-to-talk (the key); none on a TV with push-to-talk (push-to-talk); an unknown `profile_id` (the preferred profile, a `warn` naming it); `ptt` on a connection where the TV did not grant push-to-talk (the key); a session with the key (ready only after the TV's request, the audio at 16000 Hz in 200-byte chunks in order, "voice end", "finished"); push-to-talk (ready at once, session -1, no key); a tap without audio (nothing at the TV, "finished"); 8000 Hz and stereo (INVALID_AUDIO, nothing at the TV); a TV that does not ask (TIMEOUT after 2 s, paused time); voice not granted (SERVICE_UNAVAILABLE, nothing at the TV); no connection (SERVICE_UNAVAILABLE after 1.5 s, the default wait); a connection ready after 800 ms (the session starts); error code 8 (SERVICE_UNAVAILABLE, the next `ptt` session with the key, the connection open); the TV's end (finished, no audio after it at the TV); an announced 8000 Hz after a 16000 Hz start (INVALID_AUDIO, "voice end" at the TV); the test client disconnecting and starting again (one "voice end" each, the second session begins).
- [x] 6.3 Logging (design D14); verify with a test that captures the log of a session that no line holds audio bytes and that a rejected push-to-talk is a `warn` naming the TV.

## 7. The texts and the documentation

- [x] 7.1 The catalogs: `settings.voice` without the preview word in all 15 (`da_DK`, `de_CH`, `de_DE`, `en_US`, `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`, `sv_SE`), English and German as in design D10; verify with M4's catalog test (every document parses, every key in every document) and a `SetupScript` test that the settings page shows the voice label without "Preview" / "Vorschau" in English and German, and no other new field.
- [x] 7.2 `docs/settings.md` and `README.md`: voice is no longer a preview feature; the audio is streamed while speaking at 16 kHz (the buffering note goes); the voice profiles "Push-to-talk" and "Voice search", that "Push-to-talk" is offered only where the TV offers it, how to choose a profile globally or per activity in the Web Configurator, and when to choose "Voice search"; verify the links resolve and no text says voice is buffered.

## 8. Records

- [x] 8.1 `CHANGELOG.md`: entries under "Unreleased": "Added" — the Rust preview offers the voice-assistant entity with 16 kHz audio streamed while speaking, the voice profiles "Push-to-talk" (where the TV offers it, preferred) and "Voice search", chosen on the Remote per activity or globally; "Changed" — voice commands are no longer marked as a preview in the setup, and the driver waits 100 ms instead of 200 ms after connecting before the first key (per device profile); verify the entries follow Keep a Changelog and name no file of the source tree.
- [x] 8.2 `docs/specs/rust-migration/PLAN.md`: S5 answered (design D15), M5 row; verify by reading the diff.
- [x] 8.3 Feed every deviation found while implementing, and the results of V, back into `design.md` and, where behaviour changed, into the spec deltas, in the same pull request; verify `npx @fission-ai/openspec@2.4.1 validate --changes --strict --no-interactive` passes.

## V. Device checks

Not automated. Run by a maintainer on the first pre-release with phases 1–7, on a **Remote 3**
(firmware noted), the log at `debug`, each device with its Android TV / Google TV version and its
remote service version (`atv-probe connect`). Devices: **Chromecast HD** (the device of the
results so far), **NVIDIA SHIELD**, **Chromecast with Google TV** or **Google TV Streamer**
(whichever is available), and **a TV with Android TV** (Philips/TPV or Sony, through a community
tester if needed). A device not tested is listed as not tested.

- [ ] V.1 The profile "Push-to-talk" (where offered) and the profile "Voice search" on each device, each chosen per activity in the Web Configurator, and once without a choice (the preferred profile): hold the microphone button, say "YouTube", release: the search runs; note what opens on the TV (the plain voice search or the Assistant, the recording app from the log), whether push-to-talk is offered, and that the entity shows only "Voice search" on a device without it; 5 attempts each, all at the first press.
- [ ] V.2 16 kHz from a real Remote: the log shows the session's format 1 channel, 16000 Hz, I16 and "voice begin" with 16000 Hz; the words are recognised; on SHIELD, the first press of the day works (D-VA-2, #133).
- [ ] V.3 The first press after a wake with the 100 ms settle time: put the Remote into standby for a minute, wake it and hold the microphone button at once; 5 times per device; note the time from `voice_start` to the connection and to "ready" (log). A device that misses the first key gets a profile `settle_ms` raised in steps of 50 ms until it does not, and the value is recorded.
- [ ] V.4 A tap of the microphone button without speaking, with push-to-talk and with the key: no voice search stays open on the TV (push-to-talk: nothing opens).
- [ ] V.5 The TV ending a session: keep holding after the TV's voice search closed by itself (silence for 8 s): the Remote shows the end, no error; the TV runs no second search.
- [ ] V.6 A second Remote (Remote Two or a second Remote 3) holds its microphone button while the first one speaks: the second gets an error, the first session continues.
- [ ] V.7 Push-to-talk rejected, if a device shows it (error code 8 in the log): the Remote shows an error, the next press opens the voice search with the key, the connection stays.

## Workflow follow-up

- Merge the implementation pull request after review; the device checks may complete in a later
  pull request of a pre-release and are recorded there if so.
- Archive the change (`openspec archive voice-assistant`) in its own pull request after that
  merge, naming the implementation pull request, and **after** the changes `protocol-crate` and
  `remote-entity`, whose deltas this change's MODIFIED blocks build on.
- At the archive, remove the sentence "The feature is marked as a preview in the setup." from the
  Purpose of `openspec/specs/voice-assistant/spec.md` by hand (a delta does not change a Purpose;
  decision 3 of 2026-12-18).
- If V.1 shows that push-to-talk opens the Assistant on a device family, plan the follow-up of
  design "Open Questions" (a preferred voice profile per device profile).
