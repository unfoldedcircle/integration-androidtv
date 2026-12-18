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
  `driver-setup`, `device-configuration`, `command-mapping`, `driver-runtime` ("Every text for a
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
| 1 | **16 kHz.** The entity asks for 1 channel, 16000 Hz, signed 16-bit. The audio goes to the TV unchanged in the session's own format: a rate the TV takes is told to the TV in "voice begin" (push-to-talk: only rates that divide 16000); any other rate, stereo or another sample format is answered "invalid audio". No conversion. | D1 |
| 2 | **Push-to-talk is a per-TV option, on by default where the TV offers it.** Push-to-talk when the option is on and the TV offers `PTT_ASSISTANT`; otherwise the search key. It needs more device testing (it may open the Assistant rather than the plain voice search on some devices), hence the option. | D2, D10 |
| 3 | **No preview flag for voice.** The setup text loses "Preview:" in all 15 languages; the living spec's Purpose loses its preview sentence. The driver itself stays "Android TV (Preview)" until M8. | D10 |
| 4 | **Settle time 100 ms by default, optional per device profile.** The protocol crate's `START_SETTLE` and the `atv-probe --settle` default follow; ADR 0005 item 6 is amended in place in this change. | D11 |
| 5 | **"Invalid audio"** for rates the TV does not take. | D1 |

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
- `ucr-integration-testing` (the SDK's test client): `voice_begin`, `voice_data`, `voice_end`.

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

### D1 The audio format: 16 kHz asked, the session's own format passed on

The entity states `AudioConfig::new(1, 16000, SampleFormat::I16)`. A session's format is
`VoiceSession::audio()`; a pure function decides before anything is sent to the TV:

| Session format | Result |
|---|---|
| 1 channel, I16, 8000, 16000, 24000 or 48000 Hz | accepted; the TV is told the rate in "voice begin" (`RawConfig::new(rate, 200)`) |
| 11025, 22050 or 44100 Hz | "invalid audio", nothing sent to the TV |
| 2 channels, or a sample format other than I16 | "invalid audio", nothing sent to the TV |

12000 Hz, which the TV takes, is not an API rate. The audio is passed unchanged: no resampling, no
mixing, no format change (decision 1). The chunk size is the crate's 200 bytes at every rate, the
size tested on a device; at 48 kHz that is about 480 messages per second, which the device checks
do not cover, since a Remote sends 16 kHz when asked (Risks). The driver always uses the raw mode;
the legacy mode stays for `atv-probe`.

*Alternatives:* 8 kHz as before (the Python driver; the TV's default without a format) — rejected,
the Remote records 16 kHz anyway and the TV takes it; converting other rates — rejected by the
maintainers (decision 1).

### D2 Push-to-talk or the search key, per session

A pure function chooses the trigger of a session from the TV's option `push_to_talk`, whether the
connection granted `PTT_ASSISTANT`, whether push-to-talk was rejected on this connection, and the
session's rate:

- option on, granted, not rejected, rate 8000 or 16000 → push-to-talk;
- otherwise → `VoiceTrigger::Key(KEYCODE_SEARCH)`. A rate of 24000 or 48000 with push-to-talk on
  uses the key for that session (the crate refuses push-to-talk at a rate that does not divide
  16000), as do the sessions after a rejection.

**A rejected push-to-talk** (error code 8, `VoiceEvent::Rejected`) ends the session with "service
unavailable" and a warning in the log that names the TV and suggests switching push-to-talk off;
the TV's task remembers it for the connection, so the next session uses the search key. Falling
back to the key within the same session would need the audio that was already read to be kept
until the TV asks, which is the buffering D3 avoids; the user presses again and it works. A new
connection tries push-to-talk again, since the rejection may be a passing state of the TV.

*Alternatives:* push-to-talk without an option (decision 2 asks for one); the key as the default
with push-to-talk opt-in (rejected by decision 2: push-to-talk was the reliable path on the
Chromecast HD); a fallback to the key inside the rejected session (above).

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

### D6 A start waits for a connection that is being made, up to 3 s

When the Remote wakes, the driver connects again (`connection-lifecycle`); a user who holds the
microphone button at once sends `voice_start` before the connection is ready, and the gate would
answer "not connected" at once: the "first attempt fails, the second works" of D-VA-2 (#133). The
handler therefore waits, before it sends the start, until the TV's connection is ready, at most 3
seconds from `voice_start`; then the start goes through the task as in D4, and the 2 seconds for
the TV follow. The entities learn the connection from the view (`TvView::connected`, `ended`,
`released`); the view's `TvInfo` gains what the connection granted (voice, push-to-talk), which
D2 needs anyway, and the handler waits on a `watch` of it. Not connected after 3 s: "service
unavailable".

3 s covers a reconnect on a home network (TCP, TLS 1.3, the negotiation and the 100 ms settle
time, under a second when the TV is awake) with a margin; the device checks measure it. The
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
| No connection within 3 s, needs pairing, task stopped, queue full | `service_unavailable` | SERVICE_UNAVAILABLE |
| Voice not granted on the connection (checked from `TvInfo` before the start; `VoiceNotGranted` alike) | `service_unavailable` | SERVICE_UNAVAILABLE |
| The TV did not ask within 2 s (`RequestTimedOut`) | `timeout` | TIMEOUT |
| Push-to-talk rejected (D2) | `service_unavailable` | SERVICE_UNAVAILABLE |
| The connection ended during the audio | `unexpected` | UNEXPECTED_ERROR |
| Any other failure of the start or of the audio | `unexpected` | UNEXPECTED_ERROR |
| The Remote ended the audio | `Ok` after `end_voice` | finished |
| The TV ended the session (D7); a tap without audio (D3) | `Ok` | finished |
| Announced format differs | — (the SDK) | INVALID_AUDIO; the guard ends the TV's session |
| The SDK's time limit, the Remote disconnects, the same Remote starts again | — (the SDK drops or aborts) | timeout, nothing, nothing; the guard ends the TV's session |
| Another Remote while a session runs; no session identifier; another command | — (the SDK) | 503, 400, 501 |

### D9 The session options per connection

At every attempt the task builds `Options { voice: option voice, ptt: option voice and option
push_to_talk, settle: the profile's (D11), ..Options::default() }` from the stored TV at that
moment. A change of `voice` or `push_to_talk` counts as a connection change (`Changed::connection`),
so the TV is connected again and the negotiation asks for the new features; a change of the
profile's settle time (a new release) or of manufacturer and model applies at the next attempt.

### D10 The push-to-talk option and the texts

- Stored as `push_to_talk` (bool) in M3b's record, default `true`, read as `true` when absent
  (record, backup, Python import), kept by an older Rust driver as an unknown member.
- On the settings page directly after `voice`, shown only where `voice` is shown (a TV that did not
  report "no voice"), a checkbox, not marked as a preview: key `settings.push_to_talk`, English
  "Push-to-talk for voice commands, when the TV offers it", German "Push-to-Talk für
  Sprachbefehle, wenn der Fernseher es anbietet", and the 13 other catalogs (`da_DK`, `de_CH`,
  `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`,
  `sv_SE`). An unticked box on a page that showed it is off; a page that did not show it keeps
  the stored value (as `voice`).
- `settings.voice` loses its preview word in all 15 catalogs: English "Google voice commands",
  German "Google-Sprachbefehle". The page's note `settings.preview` stays for the other options.
- The entity's name keeps the catalog text for "Voice Command" (D-VA-7).

### D11 The settle time: 100 ms, and per profile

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
| `push_to_talk` | `src/store/record.rs`, `src/store/python.rs`, `src/setup/settings.rs`, `locales/*.json` |
| `settle_ms` | `src/profiles.rs`, `src/device/registry.rs` |

### D14 Logging

No audio and no sample in any log line (D-RP-7). `info`: a session began (TV, trigger, rate, the
time until the TV asked, the recording app) and how it ended (by the Remote, by the TV, error);
`warn`: a rejected push-to-talk, a format refused, a `settle_ms` ignored; `debug`: each chunk count
at the end, declined and ignored requests of the TV.

### D15 Spike S5, closed

S5 asked for the path from the SDK's `VoiceSession` to the protocol's voice transport on SHIELD
and Chromecast, and whether buffering is still needed (#133, PR 120). Answer: on the Chromecast
HD (service 7.1) the transport works with raw 16 kHz audio in 200-byte chunks in real time; the
search key opens the voice search at the first press once the settle time is kept, and
push-to-talk works reliably. Buffering is not needed (D3). SHIELD, Chromecast with Google TV,
Google TV Streamer and a TV with Android TV are device checks of this change (`tasks.md` V).

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Wait for a connection at a start (D6) | 3 s from `voice_start` | "service unavailable" |
| The TV's request after the search key | 2 s (`DEFAULT_START_TIMEOUT`) | "timeout"; no session left on the TV |
| Voice sessions per TV | 1 (the crate; the task ends the open one before a new one) | — |
| Session length | the Remote's limit, 30 s by default (SDK) | the SDK drops the handler; the guard ends the TV's session |
| Chunks waiting for the handler | 64 (SDK) | the SDK ends the session with "unexpected error" |
| Requests waiting in the crate | 16 (shared with keys) | the handler waits; a stalled write ends the connection after 10 s |
| Chunk to the TV | 200 bytes | — |
| Rates | 8000, 16000, 24000, 48000 Hz; push-to-talk 8000, 16000 | "invalid audio"; the search key |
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
- [A start right after a wake] → Waits up to 3 s for the connection (D6); device check V.3.
- [The first search key is ignored by a TV with a longer settle need] → The profile's `settle_ms`
  (D11); the device checks record the value per device; a key ignored shows as "timeout" after 2 s.
- [100 ms is too short on some device] → Tested 3 of 3 on one device, 50 ms also worked; every
  device check runs with 100 ms (V.3) and a profile raises it per model; the old 200 ms is one
  line of a profile away.
- [Push-to-talk opens the Assistant instead of the voice search on a device] → The per-TV option
  (D10); the device checks note what opens (V.1); the option's text tells users where to switch.
- [Push-to-talk is rejected (code 8)] → "service unavailable" for that session, the key for the
  rest of the connection (D2); the connection stays.
- [Granting push-to-talk changes something else on a device] → The option off does not ask for
  it (D9); device checks.
- [A second Remote, or the same Remote starting again] → The SDK answers 503, or aborts the old
  session; the guard ends the old TV session before the task starts the new one (D5).
- [The TV asks for a session nobody started (an app records)] → Declined by the crate; logged.
- [The TV asks again while a session is open] → Ignored by the crate; logged.
- [A Remote sends 48 kHz] → Accepted, 200-byte chunks at 480 per second; untested on a device;
  the entity asks for 16 kHz, which a Remote sends when it cannot provide the request anyway.
- [The voice start holds a key for up to 2 s] → The order a user expects (D4); bounded by the
  crate's 2 s.
- [The task panics during a session] → M3a restarts the task; the session closes with it; the
  handler's link reports "lost".
- [The setup changes voice or push-to-talk while a session runs] → The TV reconnects (D9); the
  running session ends as "lost"; rare and only in the setup.
- [Audio in a log] → No log line carries audio (D14); a test captures the log of a session.
- Trade-off: no fallback to the key inside a rejected push-to-talk session (D2).
- Trade-off: a start waits up to 3 s before "service unavailable" for a TV that cannot be reached,
  where the Python driver answered at once.

## Migration Plan

The stored TV gains `push_to_talk` (D10), default `true` by M3b's rules; an upgrade from the
Python driver or an older Rust build reads `true`; `use_voice`/`voice` keep their value. The
entity identifier is the Python driver's. Profiles without `settle_ms` read as before. Rollback is
reverting the implementation: the entity goes away (a configured one becomes unavailable), the
member is kept unread; a revert of the crate's default brings back 200 ms.

Order: the crate and the probe (phase 1) first; the record and the profiles (phases 2, 3) and the
pure plan (phase 4) in parallel; then the task (phase 5), then the entity (phase 6) and the setup
texts (phase 7). This pull request amends ADR 0005 item 6 already; the code follows in the
implementation.

**Verification target:**

- **Unit tests:** the format check and the trigger choice (D1, D2) as tables; the record's
  `push_to_talk` (default, absent, Python import, unknown-member round trip); `settle_ms`
  (absent, 0, 2000, 2001, a text, a fraction); the session options per stored TV (D9).
- **The task with the scripted network and paused time:** the start as a run behind a queued key;
  a held button ended first; the guard ends the TV's session on drop, before a new start and before
  a stop; `EndedByTv`, `Rejected` and the end of the connection reach the link; the rejection
  turns later sessions to the key; property: no open voice session survives its link while the
  connection is open.
- **The simulated TV** (`fake-tv`, which simulates voice): the key, the TV's request, "voice
  begin" with 16000 Hz, 200-byte chunks in order, "voice end"; push-to-talk with session -1; error
  code 8; the TV's end; the settle time of 100 ms and of a profile.
- **The SDK's test client** with a fake TV: the entity and its `audio_cfg`; `ready` only after the
  TV asked; push-to-talk `ready` at once and nothing on the TV for a tap; "finished" after the
  end and after the TV's end; INVALID_AUDIO for 44100 Hz and stereo without anything on the TV;
  SERVICE_UNAVAILABLE after 3 s without a connection and at once when voice is not granted;
  TIMEOUT after 2 s; a disconnect, a second start and the SDK's time limit end the TV's session.
- **Device checks** (`tasks.md` V): Chromecast HD, NVIDIA SHIELD, Chromecast with Google TV or
  Google TV Streamer, a TV with Android TV.

## Open Questions

None blocks the implementation; each is answered by the device checks and changes at most a
default or a profile:

- Whether push-to-talk opens the plain voice search or the Assistant on SHIELD, Google TV and a TV
  (V.1); if the Assistant, whether the option's default should differ per profile.
- Whether 2 s is enough for the TV's request on SHIELD at the first press (D-VA-2, #133) once the
  settle time is kept (V.2).
- Whether any device needs a settle time over 100 ms (V.3), then its profile gets `settle_ms`.
- Whether the 200-byte chunk suits 8 kHz and 48 kHz on devices; not needed while Remotes send 16
  kHz.
