# Traceability

Evidence for the requirements this change modifies and adds. `androidtvremote2` 0.3.3 is tag `v0.3.3`
(commit `f95bfb4`, Apache-2.0); the Python driver is `main` at `7a498bb`.

## androidtv-remote-protocol

| Requirement | Evidence | Disposition |
|---|---|---|
| Apps are opened by a link | `androidtv_remote.py` `send_launch_app_command` (the prefix for an identifier without a scheme); `remote.py` `send_launch_app_command` (the request); parent tests `test_androidtv_remote.py::test_send_launch_app_command_prefixes_only_app_ids`, `test_remote.py::test_send_launch_app_command`; Python driver `src/tv.py:958` (calls the facade) | — (parity; design D9 corrects the baseline, which traced only `remote.py`) |
| The remote service starts with a negotiation | device results of 2026-12-18 on a Chromecast HD: a key sent 0 or 7 ms after "remote start" is ignored, every key 50, 100, 200, 300 or 1000 ms after it is taken (three tries each for 50 to 200 ms); `remote.py` resolves `on_remote_started` at "remote start" | changed: ready a settle time after "remote start", 200 ms by default, the caller's (design D5) |
| Features are a bit set | the maintainers' analysis of Android TV Remote Service 7.1 (2026-12-17, not tested on a TV): feature 16 is `PTT_ASSISTANT`; a feature the TV does not offer is answered with `FEATURE_NOT_AVAILABLE` and a disconnect; `remote.py` (the parent's bits, 16 as `UNKNOWN_1`) | changed: push-to-talk on request, only what the TV offers (design D6) |
| A voice session is opened by the search key | the analysis (the TV asks for a session after the key; `KEYCODE_ASSIST` and `KEYCODE_VOICE_ASSIST` also reach the assistant); `remote.py` `start_voice` | changed: another key on request (design D6) |
| Audio is sent in pieces of limited size | the analysis (raw bytes in field 31, 200 bytes in real time, no minimum, no padding; the wrapper is played as audio); `remote.py` `send_voice_chunk` and `VOICE_CHUNK_SIZE` (the legacy mode) | changed (design D6) |
| The audio format is stated when the session begins | the analysis (`sample_rate` 10, `channel_config` 11, `audio_format` 12; rates that divide 48000; 44100 and 32000 crash the service) | added (design D6) |
| The TV can end the voice session | the analysis (field 31 from the TV is `RemoteVoiceEnd`; the TV never sends field 32) | added; the parent ignores it (design D6) |
| A voice session nobody started is declined | the analysis (such a request is answered with field 32; 0 is rejected) | added; the parent ignores it (design D6) |
| Push-to-talk begins a session without a key | the analysis (negative identifier, rate divides 16000, error 8 keeps the connection) | added, experimental (design D6) |
| Errors of the TV are read by their code | the analysis (`RemoteError.code` is an enum; codes 0 to 8; ping requests are answered with `UNKNOWN_CLIENT_MESSAGE`); `remote.py` reads a bool | added (design D6) |
| The TV reports power, app and volume | the maintainers' full definition of service 7.1 (`RemoteVolumeState`: device id, type and name, volume control, minimum; not tested on a TV); the maintainers' analysis of Android TV Remote Service 7.1 (the placeholder package `com.google.android.tv.remote.service` of the TV's keyboard app); `remote.py` reads level, maximum and mute (fields 1 to 5 as unknown) and takes every package | changed: the full volume state (design D18); the placeholder is not an app (design D19) |
| The TV's text field is reported | the maintainers' analysis of Android TV Remote Service 7.1 (`RemoteImeStartInput`: focus with editor id and input type not 0; visibility, text changed with `is_predicted`, selection, external key event; UTF-16 positions; not tested on a TV); `remote.py` reads field 20 for the app only and field 21 as a batch edit | added (design D19); device check 12.12 |
| Text is set through the input method | the analysis (`RemoteImeBatchEdit` dropped without an answer for an empty batch, another editor or an older text id unless the client made the last change; replace text as `setComposingRegion` and `commitText`; the editor action rule with `KEYCODE_ENTER`; editor 0 typed as key events); `remote.py` `send_text` (one batch with counters from misread messages) | added (design D19); device check 12.12 |
| Volume requests name the TV's output device | the definition (`RemoteSetVolumeLevel`, `RemoteAdjustVolumeLevel`; a request for another device than the current state's is ignored); the parent sends none | added (design D18); device check 12.5 |
