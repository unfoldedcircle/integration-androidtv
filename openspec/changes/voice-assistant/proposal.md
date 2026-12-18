# Proposal

## Why

M5 of the migration plan: the voice-assistant entity and its transport (spike S5). The Rust
driver has no voice entity yet, and the living spec `voice-assistant` describes the Python
driver: 8 kHz audio, the search key, collected audio sent at the end, a preview. On
2026-12-18 voice worked on a Chromecast HD with `atv-probe` 0.5.0, after the maintainers'
analysis of Android TV Remote Service 7.1 (2026-12-17): raw 16 kHz audio in real time, the
first search key of a connection taken 6 of 6 times once the driver waits a settle time after
"remote start", and push-to-talk reliable where the TV offers it. The maintainers decided the
rules for M5 on 2026-12-18 (design, Context). This change plans them.

## What Changes

- **A voice-assistant entity per TV with the option "voice"**, `voice_assistant.<identifier>`,
  as in the living spec; its state follows the media-player entity.
- **16 kHz.** The entity asks the Remote for one channel, 16000 Hz, signed 16-bit. The audio of a
  session goes to the TV unchanged and in the session's own format: a rate the TV takes (8000,
  16000, 24000, 48000 Hz of the rates the Remote can send) is told to the TV when the session
  begins; any other rate (11025, 22050, 44100), stereo or another sample format is answered with
  the error "invalid audio". **No conversion.**
- **Audio as it arrives.** The audio is passed to the TV while the user speaks, in chunks of 200
  bytes, not collected and sent at the end as the Python driver did.
- **Push-to-talk, a per-TV option, on by default.** Where the option is on and the TV offers
  push-to-talk, a session begins without a key at the first audio; otherwise the search key
  opens the voice search. The option is shown with the voice option in the advanced setup, in all
  15 languages. It exists because push-to-talk needs more device testing: on some devices it may
  open the Assistant rather than the plain voice search.
- **The Remote records only when the TV listens.** With the search key, "ready" goes to the
  Remote only after the TV asked for the session; no audio is buffered. With push-to-talk,
  "ready" comes at once and the TV is asked at the first audio, so a tap without speech opens
  nothing.
- **The TV may end a session** before the Remote does: the Remote is told "finished".
- **A start right after a wake works:** a start while the driver connects to the TV waits for
  the connection, up to 3 seconds.
- **The voice start keeps the order of the TV's commands** (ADR 0009): it never overtakes a key
  that waits, and the driver, not the handler, ends the TV's voice session.
- **No preview mark for voice.** The setup text "Preview: Google voice commands" loses
  "Preview:" in all 15 languages. The driver's own name stays "Android TV (Preview)" until M8.
- **Settle time 100 ms by default, per device profile.** The driver, the protocol crate and
  `atv-probe` wait 100 ms after "remote start" before the first message (200 ms so far), which
  makes the reconnect after a wake faster. A device profile may set its own value, `settle_ms`,
  0 to 2000. ADR 0005 item 6 is amended in place.

Not in this change: converting audio; the legacy voice mode of the protocol crate (kept for
`atv-probe` comparisons); LC3 audio; text answers or a transcript to the Remote (the TV shows the
result); a user setting for the settle time.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `voice-assistant`: MODIFIED "The entity states the audio it takes" (16 kHz), "Starting a
  session opens the voice search on the TV" (ready after the TV asked), "A start that cannot be
  served is rejected" (waits up to 3 s for a connection), "A TV that does not get ready ends the
  session with an error" (voice not granted), "Audio in another format is refused" (the rates
  the TV takes), "The audio is passed to the TV" (as it arrives, in the session's rate); ADDED
  "Push-to-talk is used where the TV offers it", "A rejected push-to-talk session ends with an
  error", "The TV can end a session". The Purpose loses its preview sentence at the archive
  (a delta cannot change a Purpose; `tasks.md`, Workflow follow-up).
- `driver-setup`: MODIFIED "A TV has options in the advanced setup" (voice not a preview;
  push-to-talk), "Options are off unless the user enables them" (push-to-talk on); ADDED
  "Push-to-talk is an option of a TV with voice".
- `device-configuration`: MODIFIED "What is stored for a TV" (push-to-talk).
- `command-mapping`: MODIFIED "Profile file format" (`settle_ms`); ADDED "A profile can set how
  long the driver waits after connecting".
- `androidtv-remote-protocol`: MODIFIED "The remote service starts with a negotiation" (100 ms).

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `a27ce7a`; Integration API 0.20.1,
model `uc_api` 0.24.0), no new SDK feature: `available_entities` with a `voice_assistant` entity
and its option `audio_cfg`; `entity_command` `voice_start` (answered by the SDK); the binary
voice frames (begin with an announced format, data, end); the `assistant_event`s `ready`,
`finished` and `error` with the codes `SERVICE_UNAVAILABLE`, `INVALID_AUDIO`, `TIMEOUT` and
`UNEXPECTED_ERROR`; `entity_change` with `state`. The SDK's default audio is already 1 channel,
16000 Hz, I16; **the SDK needs no change for 16 kHz.**

**Stored data and upgrades.** The stored TV gains one member, `push_to_talk`, added with the
default `true` by M3b's rules: a TV stored or backed up before reads `true`, the Python import
sets `true`, an older Rust driver keeps it as an unknown member. The voice option keeps its
member and its value; `use_voice` of the Python driver is imported as before. The identifier
`voice_assistant.<identifier>` is the Python driver's, so a Remote that configured the entity
keeps it. Profiles gain an optional member; a profile without it reads as before. A downgrade to
the Python driver brings back 8 kHz and its preview label; it ignores `push_to_talk`.

**New dependencies.** None.

**Code.**
- `crates/androidtv-remote/`: the voice requests on the `Requests` handle; `START_SETTLE` 100 ms.
- `crates/atv-probe/`: the `--settle` default 100 ms and its README text.
- `crates/intg-androidtv/src/entities/`: the voice-assistant entity, its handler and the pure
  choice of the trigger.
- `crates/intg-androidtv/src/device/`: the voice start as a command of the task, the TV's voice
  session in the task, the session options per connection.
- `crates/intg-androidtv/src/store/`, `src/setup/`, `locales/*.json`: the option `push_to_talk`,
  the setup texts.
- `crates/intg-androidtv/src/profiles.rs`: `settle_ms`.
- `docs/adr/0005-…md` item 6 (in this pull request), `docs/specs/rust-migration/PLAN.md` (M5,
  S5), `CHANGELOG.md`.

**Dependencies between changes.** Builds on the merged implementations of M2 (`protocol-crate`),
M3a–M3d (`device-connection`, `device-store`, `media-player`, `remote-entity`) and M4
(`setup-flow`). It modifies requirements those unarchived changes modify (design, Context), so it
is archived after them.
