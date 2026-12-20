# Design

## Context

See proposal.md for why. Constraints:

- **ADRs.** ADR 0002 (one task per TV, channels, no shared state behind locks; ask, do not work
  around the SDK), ADR 0003 (the task executes, pure parts decide; item 6: what an entity shows is
  a pure function of the reports), ADR 0005 (the protocol crate owns the wire, item 6 the settle
  time), ADR 0009 (every command of a TV passes the sequencer of its task; a started long press is
  ended by the task, never by a handler). Only ADR 0005 item 6 changes (D11), in place as ADR 0001
  item 6 allows until the first stable release.
- **Living specs.** `voice-assistant` (the Python driver's behaviour, with dispositions D-VA-1 to
  D-VA-8 of the baseline), `androidtv-remote-protocol`, `connection-lifecycle` ("A short
  interruption does not make entities unavailable"; a TV is connected while a Remote uses it),
  `driver-setup`, `device-configuration`, `device-pairing` ("What the TV supports is determined
  after pairing"), `command-mapping`, `driver-runtime` ("Every text for a
  user is available in every language of the Remote").
- **Unarchived changes this one builds on.** `protocol-crate` (M2: the voice transport, design D5,
  D6, D16 and "Device results"), `device-connection` (M3a: the task and its machine),
  `device-store` (M3b: the stored TV and its options), `media-player` (M3c: profiles, the entity
  hooks), `remote-entity` (M3d: the sequencer, ADR 0009), `setup-flow` (M4: the settings page and
  the 15 catalogs). Their implementations are merged on `rust`; their archives are pending. This
  change modifies requirements that `remote-entity` ("A TV has options in the advanced setup",
  "What is stored for a TV") and `protocol-crate` ("The remote service starts with a
  negotiation") modify; the blocks are copied from those deltas, and **this change is archived
  after them.**

### Decisions of the maintainers (2026-12-18)

| # | Decision | Where |
|---|---|---|
| 1 | **16 kHz.** The entity asks for 1 channel, 16000 Hz, signed 16-bit. The driver takes exactly this format and tells the TV 16000 Hz in "voice begin"; any other format is answered "invalid audio" (it does not arrive in practice: 16 kHz is also the API default). No conversion. | D1 |
| 2 | **Push-to-talk and the search key are voice profiles of the entity** (replaces the per-TV setup option `push_to_talk` of the first draft, on review, 2026-12-18). Two profiles, id `ptt` named "Push-to-talk" and id `search` named "Voice search", names untranslated; `ptt` preferred. **`ptt` is offered only for a TV that offers push-to-talk** (`PTT_ASSISTANT`); a TV without it gets `search` only. The user chooses per activity or globally on the Remote, which also covers devices where push-to-talk opens the Assistant rather than the plain voice search. | D2, D16 |
| 2a | **Push-to-talk support is stored with the TV's device information**, learned after the pairing and kept up to date at every connection; a change redefines the voice entity. A `ptt` session where push-to-talk is not granted uses the search key and is logged. | D16, D17 |
| 3 | **No preview flag for voice.** The setup text loses "Preview:" in all 15 languages; the living spec's Purpose loses its preview sentence. The driver itself stays "Android TV (Preview)" until M8. | D10 |
| 4 | **Settle time 100 ms by default, optional per device profile.** The protocol crate's `START_SETTLE` and the `atv-probe --settle` default follow; ADR 0005 item 6 is amended in place in this change. | D11 |
| 5 | **"Invalid audio"** for any other format; no other rate is passed on (2026-12-18, on review). | D1 |
| 6 | **A start waits 1.5 s for the connection, not 3 s** (2026-12-19, with the change `sdk-update-2`): as long as the SDK holds an entity command while its device connects (`IntegrationBuilder::connect_wait`, integration-rust-sdk#192); 3 s may show timeouts on the Remote. Since the change `connect-wait` (2026-12-20) both wait the TV's connection wait, 1.5 s by default. | D6 |

### Current State Analysis

Measured against `rust` at `f1038c9` (#255), the SDK at `a27ce7a` (the pin), and the Python driver
on `main` at `7a498bb` (0.10.1).

**The protocol crate** (`crates/androidtv-remote/`, revised for voice in #255):

- `src/core/session.rs:37` `START_SETTLE` = 200 ms; `:164-190` `Options { ime, voice, ptt,
  timeout, settle }`, `voice` and `ptt` off by default; `:61` `Features::PTT_ASSISTANT` (bit 16).
- `src/core/voice.rs:42` `DEFAULT_START_TIMEOUT` 2 s; `:47` `SAMPLE_RATES` 8000, 12000, 16000,
  24000, 48000; `:54` `DEFAULT_CHUNK` 200 bytes; `:64` push-to-talk rates must divide 16000;
  `:196-209` `VoiceTrigger::{Key, PushToTalk}`; `:213-231` `VoiceStart { trigger, config, timeout
  }`; `:235-276` `VoiceEvent::{Began, EndedByTv, Declined, Ignored, Rejected}`.
- `src/session.rs:282-330`: `start_voice_with`, `send_voice`, `end_voice` exist **only on
  `Session`**; the cloneable `Requests` handle (`:119-145`) has `key` and `launch_app` only. The
  requests share one queue of 16 (`:53`). `SessionInfo::active` (`:73-83`) tells whether voice and
  push-to-talk were granted; `Session::events()` (`:243`) carries the voice events.
- Device results (protocol-crate design, "Device results", Chromecast HD, service
  7.1.1035172387, 2026-12-17/18): keys sent 0 or 7 ms after "remote start" ignored; 50, 100, 200 ms
  (3 tries each), 300 ms and 1 s taken. With the 200 ms settle time, `voice` (search key, 16 kHz
  raw, 200-byte chunks in real time) began on the first `KEYCODE_SEARCH` 6 of 6 times, 138 ms after
  the key, recording app `com.google.android.katniss`. Push-to-talk (offered: features 0x27f)
  worked reliably and opened the same app. The TV can end a session itself (field 31); a session
  nobody started is declined by the crate.

**`atv-probe`** (`crates/atv-probe/`, 0.5.0): `--settle` defaults to `START_SETTLE`
(`src/main.rs:277`, test `:467`); `README.md:63-73` says "200 ms" and "the driver waits the same
200 ms".

**The driver** (`crates/intg-androidtv/`):

- No voice entity: `src/entities/mod.rs:4-5` ("the voice entity of M5 joins them in
  `TvEntities`"); the remote entity leaves the voice button unmapped (`src/entities/remote/ui.rs:41-42`).
- `src/device/task.rs:768-776` connects with `Options::default()`: no voice, no push-to-talk,
  the crate's settle time. `:1060-1066` stores device information with `voice: None`.
- `src/device/network.rs:58-78`: `TvRequests` has `key` and `launch_app`; `TvSession` only
  `closed`. `Connection` (`:37-49`) carries no voice events. `machine.rs:107-114` `TvInfo` has
  manufacturer, model and the identifier, not what was granted.
- `src/device/commands.rs:28` a queue of 8 commands per TV, `:33` 12 s reply limit, `:37` one step
  in flight, `:41-77` `Command` without voice; every command is a `Run` for the sequencer.
- `src/store/record.rs:85-96` `Options::voice` (off by default), member `voice` (`:517`);
  `src/store/mod.rs:111-113`, `:258-259` a TV that reports no voice support has the option
  turned off; `src/store/python.rs:193` imports `use_voice`. `Changed::connection` (`:330`) is
  the address or the identity only.
- `src/store/mod.rs:236-262` `complete_device_info` stores manufacturer and model only while the
  stored manufacturer is empty; nothing stores push-to-talk support. `src/setup/pairing.rs:365-376`
  stores what the reading after the pairing learned.
- `src/entities/mod.rs`: the registry's `changed` hook redefines the media-player and remote
  entities when the stored TV changes (`redefine_remote`, `EntityHandle::redefine`).
- `src/setup/settings.rs:85-91` shows the voice option only for a TV that did not report "no voice"
  (`src/setup/mod.rs:46-93`); `src/setup/search.rs:204-210` reads voice support after the pairing.
  `locales/*.json` key `settings.voice`, `en_US.json:61` "Preview: Google voice commands".
- `src/profiles.rs:95` `Profile` without a settle time; `config/profiles/` ships six profiles.

**The SDK** (`crates/ucr-integration/src/` at `a27ce7a`):

- `entity/voice_assistant.rs:57` `with_audio(AudioConfig)`; `:167` the API's rates 8000, 11025,
  16000, 22050, 24000, 44100, 48000. `voice/mod.rs:44-48`: the default `AudioConfig` is 1 channel,
  16000 Hz, I16; a Remote that cannot provide the entity's format sends the default.
- `voice/session.rs`: `VoiceHandler`, `VoiceSession::{audio, ready, next_chunk, aborted,
  session_id, entity_id}`. The Remote records only after `ready` (`:60-63`); a handler that must
  not start an assistant without audio waits for the first chunk; the session's time limit comes
  from the Remote, 30 s by default (`:54-58`, `engine/core.rs:67`); 64 chunks wait for a handler
  (`:20`); a handler has 5 s after an abort (`:22`).
- `engine/core.rs:1109-1184`: `voice_start` is answered "ok" at once; no session identifier → 400;
  another command → 501; a running session of another Remote → 503; the same Remote again → the
  old session is aborted. `:1188-1222`: an announced format other than that of `voice_start` ends
  the session with "invalid audio"; a frame for no session is ignored.
- `entity/voice_assistant.rs:72-97` `with_profiles([VoiceProfile::new(id, name)])` and
  `with_preferred_profile(id)` (the API's entity options `profiles` and `preferred_profile`; a
  name is one text of 1 to 50 characters, `:192`); `VoiceSession::profile_id()` is the profile
  `voice_start` named, `None` without one. The SDK passes it on unchecked (`engine/core.rs:1170`)
  and answers `voice_start` "ok" before the handler runs (`:1180-1183`).
- The Remote chooses the voice assistant and its profile globally (Settings → Voice, set in the
  Web Configurator) and per activity; `voice_start` carries `profile_id` when one is chosen, and
  the core forwards it unchanged without filling in the preferred profile (remote-core
  `actors/voice/voice_client.rs`). The Web Configurator's profile selection is in use for the Home
  Assistant integration, which offers its Assist pipelines as profiles
  (integration-home-assistant `src/client/get_entities.rs`; confirmed by the maintainer,
  2026-12-18).
- `ucr-integration-testing` (the SDK's test client): `voice_begin`, `voice_data`, `voice_end`;
  `voice_start` is an entity command with `profile_id` in its parameters.

**The Python driver** (`main` at `7a498bb`): `src/voice_command.py` — 8 kHz (`:78-100`), the
search key and a 2 s wait (`:160-183`), audio collected and sent at the end with 4096 zero bytes
(`:231-289`); the "Preview feature" label (D-VA-6).

## Goals / Non-Goals

**Goals:** voice that begins at the first press, also right after a wake; audio heard by the TV
while the user speaks; the TV's voice session always ended; push-to-talk where it works and an
escape where it does not; a settle time per device family without a code change.

**Non-Goals:** converting audio (decision 1); a transcript or text answer to the Remote (the
entity has no features: the TV shows the result); the legacy voice mode in the driver; LC3;
a voice start without a Remote session (from the TV).

## Decisions

### D1 The audio format: 16 kHz, nothing else

The entity states `AudioConfig::new(1, 16000, SampleFormat::I16)`. It is also the Integration
API's default, which a Remote sends when it cannot provide the entity's format, so a Remote sends
16 kHz in every case. The driver takes exactly this format: a pure function checks
`VoiceSession::audio()` before anything is sent to the TV; 1 channel, I16, 16000 Hz gives
`RawConfig::new(16000, 200)`, any other format "invalid audio" with nothing sent to the TV. The
check exists because the SDK passes on what a Remote announces; it is not expected to refuse a
session in practice.

The audio is passed unchanged: no resampling, no mixing, no format change (decision 1). The chunk
is the crate's 200 bytes, the size tested on a device. 16000 Hz also meets push-to-talk's own
limit (a rate that divides 16000). The driver always uses the raw mode; the legacy mode stays for
`atv-probe`.

*Alternatives:* 8 kHz as before (the Python driver; the TV's default without a format) — rejected,
the Remote records 16 kHz anyway and the TV takes it; passing on any rate the TV takes (8, 24, 48
kHz) — rejected by the maintainers: the entity asks for 16 kHz and gets it, so other rates would
add cases and tests for audio that never arrives; converting other rates — rejected (decision 1).

### D2 Push-to-talk or the search key, per session

A pure function chooses the trigger of a session from the session's voice profile
(`VoiceSession::profile_id()`), the profiles the entity offers (D16), whether the connection
granted `PTT_ASSISTANT`, and whether push-to-talk was rejected on this connection:

- no profile, or one the entity does not offer → the preferred profile; an unknown id is logged
  as a warning with the id. "Bad request" is not possible: the SDK has answered `voice_start`
  "ok" before the handler sees the profile, and a Remote whose stored choice went stale (the TV
  lost push-to-talk, D17) should still get a voice search, not an error;
- `ptt`, granted, not rejected → push-to-talk;
- `ptt` not granted on this connection (the stored support is stale) →
  `VoiceTrigger::Key(KEYCODE_SEARCH)`, logged at `info`;
- `search` → the search key; so do `ptt` sessions after a rejection.

**A rejected push-to-talk** (error code 8, `VoiceEvent::Rejected`) ends the session with "service
unavailable" and a warning in the log that names the TV and suggests choosing the profile "Voice
search" for it; the TV's task remembers it for the connection, so the next `ptt` session uses the
search key. Falling
back to the key within the same session would need the audio that was already read to be kept
until the TV asks, which is the buffering D3 avoids; the user presses again and it works. A new
connection tries push-to-talk again, since the rejection may be a passing state of the TV.

*Alternatives:* a per-TV setup option `push_to_talk` (the first draft; replaced on review by the
profiles, decision 2: the Remote already offers the choice per activity and globally, and it needs
no setup field); the key as the default (rejected by decision 2: push-to-talk was the reliable path
on the Chromecast HD); a fallback to the key inside the rejected session (above).

### D3 When the TV is asked to listen, and when the Remote records

- **Search key:** the start is sent at `voice_start`; `ready` goes to the Remote only after the
  crate's `start_voice_with` returned, that is after the TV asked for the session (138 ms on the
  Chromecast HD). The Remote records only after `ready` (SDK), so nothing spoken is lost and
  nothing is buffered. **This answers spike S5's buffering question (#133, PR 120): no buffer.**
- **Push-to-talk:** `ready` goes to the Remote at once; the driver waits for the first chunk and
  starts push-to-talk on the TV only then (the SDK's advice). A tap of the microphone button
  without audio ends with "finished" and nothing reaches the TV. The crate returns the session at
  once (the TV does not confirm), so the first chunk follows at once.

*Alternatives:* `ready` at once with the key and the audio buffered until the TV asks (the
Python way, PR 120) — rejected: a buffer, and a Remote that shows "listening" while the TV does
not; the key at the first chunk — rejected: adds the TV's 138 ms or more after the user started
speaking.

### D4 The voice start is a command of the TV's task (ADR 0009)

The start is a new `Command::Voice(VoiceStart)` sent through `DeviceCommands`, a run of one step.
So it passes the sequencer like any key: it waits behind a key of another entity that came first,
a held button is ended before it (ADR 0009 item 3), and the machine's gate answers "not
connected" or "needs pairing" as for a key. The task executes the step with `start_voice_with`
on the connection's `Requests`, which **gain the voice requests** in the protocol crate
(`start_voice_with`, `send_voice`, `end_voice`, delegating to the same request queue; `Session`
keeps its methods). `TvRequests` gains them too, so the scripted network of the task tests covers
them. The step's result returns the TV's session identifier, wrapped in a `VoiceLink` (D5).

While the key waits for the TV (at most 2 s), the next step of the TV waits too (one step in
flight). That is the order a user expects; a key pressed during those 2 s is sent after the
voice search opened.

*Alternatives:* the handler calls the session directly — rejected by ADR 0009 (a voice key could
overtake a queued key; a dropped handler would leave the TV listening); the audio through the
sequencer too — rejected: 10 chunks per second would wait behind keys and hold them up, and the
order between audio and keys does not matter beyond the start.

### D5 The task owns the TV's voice session, the handler owns the audio

- The handler gets a `VoiceLink`: the TV's session identifier, the crate's `Requests` for the
  audio, a receiver of how the session ended, and a guard. It sends each chunk with `send_voice`
  as it arrives, in order, and `finish()` sends `end_voice` and consumes the link.
- The task keeps the one open voice session of the connection: its identifier, the other end of
  the guard and the sender of the end. It sends `end_voice` itself when the guard is dropped
  without `finish()` (the handler returned an error, was dropped by the SDK's time limit or
  aborted), before it starts another voice session, and before it closes a session on purpose
  (ADR 0009 item 4, as for a long press). A lost connection ends the session in the crate.
- The task subscribes to `Session::events()` (a new member of `Connection`) and turns the voice
  events of the open session into the end the link reports: `EndedByTv` → ended by the TV (D7),
  `Rejected` → rejected (D2), the end of the connection → lost. `Began` is logged with the
  recording app; `Declined` and `Ignored` are logged at `debug`.

So no path leaves the TV listening while the connection is open, whatever happens to the handler:
a property test of the task, like the long-press one of M3d.

### D6 A start waits for a connection that is being made, up to the TV's connection wait

When the Remote wakes, the driver connects again (`connection-lifecycle`); a user who holds the
microphone button at once sends `voice_start` before the connection is ready, and the gate would
answer "not connected" at once: the "first attempt fails, the second works" of D-VA-2 (#133). The
handler therefore waits, before it sends the start, until the TV's connection is ready, at most the
TV's connection wait (1.5 seconds by default) from `voice_start`; then the start goes through the
task as in D4, and the 2 seconds for the TV follow. The entities learn the connection from the view (`TvView::connected`, `ended`,
`released`); the view's `TvInfo` gains what the connection granted (voice, push-to-talk), which
D2 needs anyway, and the handler waits on a `watch` of it. Not connected after the wait: "service
unavailable".

1.5 s is the maintainers' decision of 2026-12-19 (decision 6): the time the SDK holds an entity
command while its device connects (`IntegrationBuilder::connect_wait`, integration-rust-sdk#192,
adopted with the change `sdk-update-2`), so that a key press and a voice start after a wake wait
alike; a longer wait may show timeouts on the Remote. Since the change `connect-wait`
(2026-12-20, its D5) the wait is the TV's connection wait, an option of each TV from 0 to 5000 ms,
1.5 s by default, which the SDK also uses for the TV's commands (integration-rust-sdk#208); the
handler reads it at each start, and with 0 it does not wait. The SDK's wait does not cover a voice start,
which is not an entity command but goes to the `VoiceHandler`, so the handler keeps its own. It
covers a reconnect on a home network (TCP, TLS 1.3, the negotiation and the 100 ms settle time,
under a second when the TV is awake); the device checks measure it. The
machine's rule that a command is never kept to be sent later is unchanged: the handler waits, not
the machine.

*Alternatives:* answer at once (the "first attempt fails" of #133); a wait in the machine for every
command (a change of `command-mapping` "The result of a command tells whether it was sent" for all
entities, not asked for).

### D7 The TV ends a session

`EndedByTv` for the open session: the handler returns `Ok`, so the Remote gets "finished"; the SDK
drops the Remote's later audio of that session ("voice frame for no session"); the crate refuses
audio for it anyway. The TV ended it, so nothing is sent back.

### D8 What the Remote is told

| Situation | Handler result | The Remote sees |
|---|---|---|
| Format not taken (D1) | `invalid_audio` | INVALID_AUDIO |
| No connection within the TV's connection wait (1.5 s by default), needs pairing, task stopped, queue full | `service_unavailable` | SERVICE_UNAVAILABLE |
| Voice not granted on the connection (checked from `TvInfo` before the start; `VoiceNotGranted` alike) | `service_unavailable` | SERVICE_UNAVAILABLE |
| The TV did not ask within 2 s (`RequestTimedOut`) | `timeout` | TIMEOUT |
| Push-to-talk rejected (D2) | `service_unavailable` | SERVICE_UNAVAILABLE |
| Unknown voice profile; `ptt` without the grant (D2) | the session runs with the preferred profile, or the key | as for that session |
| The connection ended during the audio | `unexpected` | UNEXPECTED_ERROR |
| Any other failure of the start or of the audio | `unexpected` | UNEXPECTED_ERROR |
| The Remote ended the audio | `Ok` after `end_voice` | finished |
| The TV ended the session (D7); a tap without audio (D3) | `Ok` | finished |
| Announced format differs | — (the SDK) | INVALID_AUDIO; the guard ends the TV's session |
| The SDK's time limit, the Remote disconnects, the same Remote starts again | — (the SDK drops or aborts) | timeout, nothing, nothing; the guard ends the TV's session |
| Another Remote while a session runs; no session identifier; another command | — (the SDK) | 503, 400, 501 |

### D9 The session options per connection

At every attempt the task builds `Options { voice: option voice, ptt: option voice, settle: the
device profile's (D11), ..Options::default() }` from the stored TV at that moment: push-to-talk is
asked for with voice, and the crate asks the TV only for what it offers. A change of `voice`
counts as a connection change (`Changed::connection`), so the TV is connected again and the
negotiation asks for the new features; a change of the device profile's settle time (a new
release) or of manufacturer and model applies at the next attempt. Whether the TV offers
push-to-talk is read from the TV's configuration (`SessionInfo::supported`), also when voice is
off (D17).

### D10 The texts

- `settings.voice` loses its preview word in all 15 catalogs (`da_DK`, `de_CH`, `de_DE`, `en_US`,
  `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`,
  `sv_SE`): English "Google voice commands", German "Google-Sprachbefehle". The page's note
  `settings.preview` stays for the other options. No setup field is added.
- The voice profile names "Push-to-talk" and "Voice search" are not translated: an entity option
  holds one text per profile (the API's `name`, 1–50 characters), as for the Home Assistant
  integration's pipeline names (decision 2).
- The entity's name keeps the catalog text for "Voice Command" (D-VA-7).

### D11 The settle time: 100 ms, and per device profile

- The protocol crate's `START_SETTLE` becomes 100 ms, and with it the `atv-probe --settle`
  default (its README says 100 ms and that the driver uses the profile's value), so the probe
  measures what the driver does. ADR 0005 item 6 says "100 ms by default" (amended in this pull
  request, `Amended` row).
- A profile may hold `settle_ms`, a whole number from 0 to 2000. Absent → 100 ms. Any other value
  → ignored with a warning naming the file, the rest of the profile is used (the "faulty profile
  data" rule). 0 is the parent's behaviour, for a comparison; 2000 is ten times the largest value
  tested and stays well inside the 10 s connect limit, which includes the settle time.
- The task gets the settle time of the TV from the profile selected for the stored manufacturer
  and model (`Profiles::select`), at each attempt; the registry hands the task the shared
  profiles. A TV without stored manufacturer uses the default profile.
- No profile shipped with this change sets `settle_ms`; the device checks decide whether one needs
  it.

Why 100 ms: a faster connection after a wake, where the first key waits for the settle time;
twice the 50 ms that worked, and tested 3 of 3 on one device (Risks).

### D12 Pacing

None in the driver. The Remote streams in real time; the crate cuts 200-byte chunks and sends
each whole chunk at once; the TV gets the audio at the pace it is spoken (protocol-crate D6).

### D13 Where the code goes

| Part | Place |
|---|---|
| Voice requests on `Requests`; `START_SETTLE` | `crates/androidtv-remote/src/session.rs`, `src/core/session.rs` |
| `--settle` default, README | `crates/atv-probe/` |
| The format check and the trigger choice (pure) | `crates/intg-androidtv/src/entities/voice/plan.rs` |
| The entity, its handler, the link's use | `crates/intg-androidtv/src/entities/voice/mod.rs`, `src/entities/mod.rs` |
| `Command::Voice`, `VoiceLink`, the open voice session | `src/device/commands.rs`, `src/device/task.rs`, `src/device/network.rs`, `src/device/machine.rs` (`TvInfo`) |
| `supports_push_to_talk`, learned and kept up to date | `src/store/record.rs`, `src/store/mod.rs`, `src/setup/search.rs`, `src/setup/pairing.rs`, `src/device/machine.rs`, `src/device/task.rs` |
| The voice profiles, the redefine | `src/entities/voice/mod.rs`, `src/entities/mod.rs` (`changed`) |
| The voice label | `locales/*.json` |
| `settle_ms` | `src/profiles.rs`, `src/device/registry.rs` |

### D14 Logging

No audio and no sample in any log line (D-RP-7). `info`: a session began (TV, trigger, rate, the
time until the TV asked, the recording app) and how it ended (by the Remote, by the TV, error);
`warn`: a rejected push-to-talk, an unknown voice profile, a format refused, a `settle_ms`
ignored; `info`: a `ptt` session that uses the search key because push-to-talk is not granted, a
change of the stored push-to-talk support; `debug`: each chunk count
at the end, declined and ignored requests of the TV.

### D15 Spike S5, closed

S5 asked for the path from the SDK's `VoiceSession` to the protocol's voice transport on SHIELD
and Chromecast, and whether buffering is still needed (#133, PR 120). Answer: on the Chromecast
HD (service 7.1) the transport works with raw 16 kHz audio in 200-byte chunks in real time; the
search key opens the voice search at the first press once the settle time is kept, and
push-to-talk works reliably. Buffering is not needed (D3). SHIELD, Chromecast with Google TV,
Google TV Streamer and a TV with Android TV are device checks of this change (`tasks.md` V).

### D16 The voice profiles of the entity

The entity is defined with `with_profiles` and `with_preferred_profile` from the stored TV:

| Stored `supports_push_to_talk` | Profiles | Preferred |
|---|---|---|
| `true` | `ptt` "Push-to-talk", `search` "Voice search" | `ptt` |
| `false` (also when unknown) | `search` "Voice search" | `search` |

The profiles have no `language` and no `features` (the entity has none). When
`supports_push_to_talk` changes, the registry's `changed` hook redefines the voice entity with
`EntityHandle::redefine`, as it does for the media-player and remote entities; a Remote sees the
new profiles when it asks for the available entities again. A Remote that has `ptt` chosen for an
activity of a TV that no longer offers it gets the search key (D2). The user chooses the profile
in the Web Configurator, globally or per activity, as for Home Assistant's profiles.

*Alternatives:* always offer both profiles (rejected by decision 2: a profile that cannot work
should not be offered); one entity per mode (two entities to configure, where the Remote already
has a choice of profile).

### D17 Push-to-talk support with the TV's device information

- Stored as `supports_push_to_talk` (bool) in M3b's record, beside manufacturer and model, default
  `false`, read as `false` when absent (an older record, a backup, the Python import), kept by an
  older Rust driver as an unknown member. It is device information, not an option: the setup does
  not show it.
- Learned by the reading after the pairing (`DeviceRead` gains it from `SessionInfo::supported`,
  `device-pairing`), and **at every connection** from the ready report: `TvInfo` carries it, the
  machine emits a store effect when it differs from the stored value (not only while the
  manufacturer is missing, as for manufacturer and model), and the task writes it. A change of it
  counts as an entity change (`Changed::entities`), which runs the `changed` hook (D16).
- So a TV imported from the Python driver offers "Voice search" until its first connection, then
  both profiles.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Wait for a connection at a start (D6) | the TV's connection wait from `voice_start`, 0 to 5000 ms, 1.5 s by default | "service unavailable" |
| The TV's request after the search key | 2 s (`DEFAULT_START_TIMEOUT`) | "timeout"; no session left on the TV |
| Voice sessions per TV | 1 (the crate; the task ends the open one before a new one) | — |
| Session length | the Remote's limit, 30 s by default (SDK) | the SDK drops the handler; the guard ends the TV's session |
| Chunks waiting for the handler | 64 (SDK) | the SDK ends the session with "unexpected error" |
| Requests waiting in the crate | 16 (shared with keys) | the handler waits; a stalled write ends the connection after 10 s |
| Chunk to the TV | 200 bytes | — |
| Audio format | 1 channel, 16000 Hz, I16 | "invalid audio" |
| Settle time | 100 ms default; profile 0–2000 ms | the member is ignored, 100 ms |
| Commands waiting per TV | 8 (M3a) | the start is "service unavailable" |

### What the SDK does not provide

Nothing this change needs is missing. 16 kHz is the SDK's and the API's default format; the
session's format, `ready`, the first chunk, the abort, the time limit, the answers 400/501/503 and
the check of an announced format are the SDK's. The test client sends voice frames. **The SDK
needs no change.**

## Risks / Trade-offs

Failure Mode Analysis (voice audio, the TV connection, standby and wake, the task lifecycle and
the setup are touched):

- [The TV keeps listening because the handler was dropped (SDK time limit, abort, panic)] → The
  task ends the TV's session when the link's guard drops (D5); a property test of the task.
- [The Remote disconnects mid-sentence] → The SDK aborts the handler; the guard ends the TV's
  session; nothing is sent to the Remote (the spec).
- [The connection is lost during a session] → The crate ends the voice session; the link reports
  "lost"; the Remote gets "unexpected error"; the task reconnects as for any loss.
- [A start right after a wake] → Waits up to the TV's connection wait, 1.5 s by default, for the
  connection (D6); device check V.3.
- [The first search key is ignored by a TV with a longer settle need] → The profile's `settle_ms`
  (D11); the device checks record the value per device; a key ignored shows as "timeout" after 2 s.
- [100 ms is too short on some device] → Tested 3 of 3 on one device, 50 ms also worked; every
  device check runs with 100 ms (V.3) and a profile raises it per model; the old 200 ms is one
  line of a profile away.
- [Push-to-talk opens the Assistant instead of the voice search on a device] → The user chooses
  "Voice search" for the activity or globally (D16); the device checks note what opens (V.1).
- [The stored push-to-talk support is stale] → Kept up to date at every connection (D17); a `ptt`
  session without the grant uses the search key (D2).
- [A Remote's chosen profile disappears after a redefine] → The preferred profile is used for an
  unknown id (D2).
- [Push-to-talk is rejected (code 8)] → "service unavailable" for that session, the key for the
  rest of the connection (D2); the connection stays.
- [Granting push-to-talk changes something else on a device] → Device checks (V.1); if one does,
  a device profile member can stop asking for it in a follow-up.
- [A second Remote, or the same Remote starting again] → The SDK answers 503, or aborts the old
  session; the guard ends the old TV session before the task starts the new one (D5).
- [The TV asks for a session nobody started (an app records)] → Declined by the crate; logged.
- [The TV asks again while a session is open] → Ignored by the crate; logged.
- [The voice start holds a key for up to 2 s] → The order a user expects (D4); bounded by the
  crate's 2 s.
- [The task panics during a session] → M3a restarts the task; the session closes with it; the
  handler's link reports "lost".
- [The setup changes voice while a session runs] → The TV reconnects (D9); the
  running session ends as "lost"; rare and only in the setup.
- [Audio in a log] → No log line carries audio (D14); a test captures the log of a session.
- Trade-off: no fallback to the key inside a rejected push-to-talk session (D2).
- Trade-off: a start waits up to the TV's connection wait, 1.5 s by default, before "service
  unavailable" for a TV that cannot be reached, where the Python driver answered at once.

## Migration Plan

The stored TV gains `supports_push_to_talk` (D17), default `false` by M3b's rules and learned at
the next connection; `use_voice`/`voice` keep their value. The
entity identifier is the Python driver's. Profiles without `settle_ms` read as before. Rollback is
reverting the implementation: the entity goes away (a configured one becomes unavailable), the
member is kept unread; a revert of the crate's default brings back 200 ms.

Order: the crate and the probe (phase 1) first; the record and the profiles (phases 2, 3) and the
pure plan (phase 4) in parallel; then the task (phase 5), then the entity (phase 6) and the setup
texts (phase 7). This pull request amends ADR 0005 item 6 already; the code follows in the
implementation.

**Verification target:**

- **Unit tests:** the format check and the trigger choice (D1, D2) as tables, with every profile
  id (none, `ptt`, `search`, unknown) against granted, not granted and rejected; the profiles of
  the definition (D16); the record's `supports_push_to_talk` (default, absent, Python import,
  unknown-member round trip, an entity change); `settle_ms`
  (absent, 0, 2000, 2001, a text, a fraction); the session options per stored TV (D9).
- **The task with the scripted network and paused time:** the start as a run behind a queued key;
  a held button ended first; the guard ends the TV's session on drop, before a new start and before
  a stop; `EndedByTv`, `Rejected` and the end of the connection reach the link; the rejection
  turns later sessions to the key; property: no open voice session survives its link while the
  connection is open.
- **The simulated TV** (`fake-tv`, which simulates voice): the key, the TV's request, "voice
  begin" with 16000 Hz, 200-byte chunks in order, "voice end"; push-to-talk with session -1; error
  code 8; the TV's end; the settle time of 100 ms and of a profile.
- **The SDK's test client** with a fake TV: the entity with its `audio_cfg`, profiles and
  preferred profile for a TV with and without push-to-talk, and redefined when the support changes;
  `voice_start` with `profile_id` `ptt`, `search`, an unknown id and none; `ready` only after the
  TV asked; push-to-talk `ready` at once and nothing on the TV for a tap; "finished" after the
  end and after the TV's end; INVALID_AUDIO for 8000 Hz and stereo without anything on the TV;
  SERVICE_UNAVAILABLE after 1.5 s by default without a connection and at once when voice is not granted;
  TIMEOUT after 2 s; a disconnect, a second start and the SDK's time limit end the TV's session.
- **Device checks** (`tasks.md` V): Chromecast HD, NVIDIA SHIELD, Chromecast with Google TV or
  Google TV Streamer, a TV with Android TV.

## Open Questions

None blocks the implementation; each is answered by the device checks and changes at most a
default or a profile:

- Whether push-to-talk opens the plain voice search or the Assistant on SHIELD, Google TV and a TV
  (V.1); if the Assistant, whether the preferred profile should be `search` for that device
  family (a device profile member, a follow-up).
- Whether 2 s is enough for the TV's request on SHIELD at the first press (D-VA-2, #133) once the
  settle time is kept (V.2).
- Whether any device needs a settle time over 100 ms (V.3), then its profile gets `settle_ms`.

## Deviations found while implementing

Recorded with task 8.3. None changes what a user, a Remote or a TV observes, so the spec deltas
stay as they are.

- **The voice command (D4, D5):** `Command::Voice { start, ticket }` instead of
  `Command::Voice(VoiceStart)`. `DeviceCommands::voice(start)` gives the command a ticket and
  queues it with a one-shot sender for the link; the task keeps the senders by ticket while the
  start waits in the sequencer and hands the `VoiceLink` over before it answers the command, so a
  `voice` call returns the link or the error of the start. The sequencer hands the start over as
  a step like an app link (route: the remote connection).
- **The link (D5):** `VoiceLink` has `session()`, `send(audio)`, `ended()` (cancel-safe; a later
  call returns the same end) and `finish()`. Its audio goes through the connection's
  `TvRequests`, type-erased behind `VoiceAudio`, so that the scripted network of the task tests
  carries it too. An end the TV reports before the task registered the link is kept with the
  connection and reported when the link is registered.
- **Where the rejection is remembered (D2):** the task reports a rejected push-to-talk to the view
  (`TvView::push_to_talk_rejected`, a new method with an empty default) and logs the warning
  naming the TV; the media player's view keeps it with what the connection granted (D6) until the
  connection ends, and the handler reads both from the same `watch`. So the memory still lasts one
  connection, without a second copy in the task.
- **The profiles for the task (D9, D11):** `DeviceHooks::profiles()` (default: the built-in
  default profile) gives the registry the device profiles of the hooks, and
  `DeviceTask::with_profiles` hands them to each task; `Devices::start` keeps its signature. The
  options of an attempt are built from the stored TV at each `Connect`.
- **A changed option "voice" (D9):** the machine's `Target` carries the option and the stored
  push-to-talk support. A changed option replaces a ready session like a new identity, and a
  running attempt is stopped and started again.
- **The entity's name (D10):** there was no catalog text for "Voice Command" yet; the key
  `entity.voice` (`{name} Voice Command`) is added to all 15 catalogs, the English one as the
  Python driver named the entity.
- **The timing tests (D6, D8):** the 2 s of a TV that does not ask and the 1.5 s by default without a
  connection are measured in real time against the simulated TV over TLS, with a margin, rather
  than with paused time, which does not fit the TLS connection of the simulated TV. The task tests
  with the scripted network use paused time where they need it.
- **The scripted network (D4):** it grants voice and push-to-talk as asked for, push-to-talk only
  where the test lets the TVs offer it, and can hold a TV's request for the session after the key,
  so that a key queued behind a start is seen waiting.
