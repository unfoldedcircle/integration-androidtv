# Traceability

Evidence for the requirements this change modifies and adds. The Python driver is `main` at
`7a498bb` (0.10.1); the SDK is `integration-rust-sdk` at `a27ce7a`; the Rust driver is `rust` at
`f1038c9`. "Device results" are those of the change protocol-crate (design, "Device results":
Chromecast HD, remote service 7.1.1035172387, `atv-probe` 0.5.0, 2026-12-17/18). "The analysis" is
the maintainers' analysis of Android TV Remote Service 7.1 (2026-12-17).

## voice-assistant (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The entity states the audio it takes (MODIFIED) | Python 8 kHz (`src/voice_command.py:78-100`); SDK default 1 channel, 16000 Hz, I16 (`voice/mod.rs:44-48`); device results (16 kHz raw); the analysis (the audio format of "voice begin") | Maintainers' decision 1 (2026-12-18); design D1 |
| Starting a session opens the voice search on the TV (MODIFIED) | SDK: the Remote records only after `ready` (`voice/session.rs:60-63`); device results (TV asks 138 ms after the key); #133, PR 120 (buffering) | Design D3: no buffer, `ready` after the TV asked; answers S5 |
| A start that cannot be served is rejected (MODIFIED) | SDK answers (`engine/core.rs:1109-1184`); D-VA-8; `connection-lifecycle` (reconnect at wake) | The 3-second wait for a connection is new (design D6) |
| A TV that does not get ready ends the session with an error (MODIFIED) | Python 2 s and errors (`src/voice_command.py:160-183`); #133; D-VA-2; crate `VoiceNotGranted`, `RequestTimedOut` | D-VA-2 Fix (settle time, D6); voice not granted named (design D8) |
| Audio in another format is refused (MODIFIED) | SDK and API default 1 channel, 16000 Hz, I16 (`voice/mod.rs:44-48`); the announced-format check (`engine/core.rs:1188-1222`) | Maintainers' decisions 1 and 5; only 16 kHz (review, 2026-12-18); design D1 |
| The audio is passed to the TV (MODIFIED) | Python collects and sends at the end with 4096 zero bytes (`src/voice_command.py:231-289`); device results (real time, 200-byte chunks) | D-VA-3 decided for streaming (design D3, D12) |
| The entity offers the voice modes of the TV as profiles (ADDED) | API/SDK entity options `profiles`, `preferred_profile` (`entity/voice_assistant.rs:72-97`); the Home Assistant integration's pipelines as profiles (integration-home-assistant `src/client/get_entities.rs`); the Web Configurator's profile selection (maintainer, 2026-12-18); the redefine of the `changed` hook (`src/entities/mod.rs`) | Maintainers' decision 2 (replaces the setup option of the first draft, 2026-12-18); design D16 |
| A session uses the profile the Remote chose (ADDED) | `VoiceSession::profile_id()`; the SDK passes it unchecked and answers "ok" first (`engine/core.rs:1170-1183`); the core forwards `profile_id` without the preferred one (remote-core `actors/voice/voice_client.rs`) | New; design D2 (unknown id → preferred profile) |
| Push-to-talk begins at the first audio (ADDED) | Device results (push-to-talk reliable, features 0x27f); the analysis (`PTT_ASSISTANT`); SDK advice on the first chunk (`voice/session.rs:60-63`) | New; design D3 |
| A rejected push-to-talk session ends with an error (ADDED) | The analysis (error code 8); crate `VoiceEvent::Rejected` | New; design D2 |
| The TV can end a session (ADDED) | The analysis (field 31 from the TV); crate `VoiceEvent::EndedByTv`; `androidtv-remote-protocol` "The TV can end the voice session" | New; design D7 |

## driver-setup (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| A TV has options in the advanced setup (MODIFIED, from the change remote-entity) | D-VA-6 (preview until the device tests of M5); `locales/en_US.json:61` | Maintainers' decision 3; design D10 |

## device-configuration (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| What is stored for a TV (MODIFIED, from the change remote-entity) | `src/store/record.rs:505-560` (members); M3b's rules for a new member | `supports_push_to_talk`, default `false` (design D17) |
| Push-to-talk support follows the TV (ADDED) | `src/store/mod.rs:236-262` (manufacturer and model only while missing); decision 2a | New; design D17 |

## device-pairing (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| What the TV supports is determined after pairing (MODIFIED) | `src/setup/search.rs:204-210` (the reading asks for voice), `src/setup/pairing.rs:365-376` | Push-to-talk support learned with voice support (design D17) |

## command-mapping (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| Profile file format (MODIFIED) | `src/profiles.rs:95`; `config/profiles/` | Optional `settle_ms` (decision 4; design D11) |
| A profile can set how long the driver waits after connecting (ADDED) | Device results (0 and 7 ms ignored; 50 ms to 1 s taken); protocol-crate design D5 ("the driver can … take it from the device profile once a device needs it") | Decision 4: 100 ms default, per profile; design D11 |

## androidtv-remote-protocol (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The remote service starts with a negotiation (MODIFIED, from the change protocol-crate) | `crates/androidtv-remote/src/core/session.rs:37` (200 ms); device results; ADR 0005 item 6 | Decision 4: 100 ms (design D11; ADR 0005 amended) |

## Unchanged requirements of `voice-assistant`, as the Rust driver implements them

| Requirement | Covered by |
|---|---|
| A TV with voice has a voice-assistant entity | design D13; task 6.1 |
| The state follows the TV | task 6.1 |
| Audio without a session is ignored | the SDK (`engine/core.rs:1196-1199`); task 6.2 |
| An interrupted audio stream ends the session | design D5, D8; task 6.2 |
| A new start of the same Remote replaces the running session | the SDK aborts the old session; design D5 ends it on the TV; task 6.2 |
