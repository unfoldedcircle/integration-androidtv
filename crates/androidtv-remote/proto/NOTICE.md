# Origin of the protocol definitions

The Android TV Remote Service v2 protocol is not published.

| File | Origin |
|---|---|
| `remotemessage.proto` | The remote (command) channel as Android TV Remote Service 7.1 implements it, from the maintainers' analysis of Android TV Remote Service 7.1 (2026-12-17). Names follow [androidtvremote2](https://github.com/tronikos/androidtvremote2) (Apache-2.0), which has many of them from louis49/androidtv-remote (MIT), where the meaning is the same. `[?]` marks what is not confirmed. |
| `keycodes.proto` | The enum `RemoteKeyCode` of androidtvremote2 0.3.3 (`src/androidtvremote2/remotemessage.proto`), unchanged: the names of the Android key codes, which androidtvremote2 took from [louis49/androidtv-remote](https://github.com/louis49/androidtv-remote) (`src/remote/remotemessage.proto`, MIT) with the key code comments of the Android Open Source Project (`keycodes.h`). Not a message of the protocol: the crate parses and prints key names with it. |
| `polo.proto` | The pairing channel as Android TV Remote Service 7.1 implements it, with comments from the maintainers' analysis of Android TV Remote Service 7.1 (2026-12-18). Its message names and structure are those of `polo.proto` of the Android Open Source Project, `platform/external/google-tv-pairing-protocol`, Copyright 2009 Google Inc., Apache-2.0. The same bytes as androidtvremote2 0.3.3 (`src/androidtvremote2/polo.proto`); it differs in the definition: the payload is a `oneof`, `protocol_version` is an `int32` without a default (the client sends 2), and `Status` has `STATUS_UNKNOWN` (0) and the default `STATUS_OK`. |

## `remotemessage.proto` and androidtvremote2

The messages androidtvremote2 knows keep their field numbers. Each direction has its own envelope:
the client sends `ClientMessage` and reads `ServerMessage`. androidtvremote2 has one
`RemoteMessage` for both, although the TV's messages differ from the client's under the numbers
1, 2, 20, 21, 22, 30, 31, 50, 60 and 70. What androidtvremote2's definition (0.3.3) has wrong:

| Field | androidtvremote2 | Here |
|---|---|---|
| Syntax | proto3: no presence, so a value of 0 is never sent and the defaults are lost | proto2, with the defaults: `RemoteSetActive.active_features` -1, `RemoteVoiceBegin.sample_rate` 8000 |
| 31 | `RemoteVoicePayload` (session id and samples) both ways | From the client the raw audio, not a message; from the TV a `RemoteVoiceEnd` |
| 32 | `RemoteVoiceEnd` both ways | From the client only; the TV never sends it |
| 20 from the TV | `remote_ime_key_inject`, with the app in `app_info.app_package` | `remote_ime_start_input`: an input field got or lost the focus; the app is `editor_info.package_name` |
| 21 from the TV | `remote_ime_batch_edit` | `remote_ime_visibility`: the keyboard was shown or hidden |
| 22 from the TV | `remote_ime_show_request` | `remote_ime_text_changed` |
| 30 | One `RemoteVoiceBegin` both ways | From the TV `RemoteVoiceSessionRequest` (session id, packages, repeated); from the client `RemoteVoiceBegin` with the audio configuration (fields 10 to 12, codec 20) |
| 1 from the TV | `RemoteConfigure` (`code1`, device info) | `RemoteServerConfigure`: features, device info and the voice codecs (field 3) |
| 2 from the TV | `RemoteSetActive` (`active`) | `RemoteConfigureDone`, empty |
| 50 | One `RemoteSetVolumeLevel` both ways, with fields `unknown1`, `unknown2`, `player_model`, `unknown4`, `unknown5` | From the TV `RemoteVolumeState` (device id, type and name, volume control, min, max, level, muted); from the client `RemoteSetVolumeLevel` (device id, level, muted) |
| `RemoteError.code` (1) | `bool value` | The error code, `RemoteErrorCode` |
| `RemoteDeviceInfo` 3 and 4 | `unknown1` (int32), `unknown2` (string) | `os` (enum) and `os_version` |
| `RemotePingRequest` 2 | `val2`, int32 | `uptime_millis`, int64 |
| `RemoteImeBatchEdit.edits` (3) | `edit_info` with `insert` (1) and `text_field_status` (2) | `RemoteImeEdit`, one of `set_selection` (1), `replace_text` (2), `editor_action` (5) |

Messages that androidtvremote2 has empty or in part (`RemoteAdjustVolumeLevel`,
`RemoteSetPreferredAudioDevice`, `RemoteAppLinkLaunchRequest`, …) are complete here, and the
messages it does not know (motion, find my remote, keyboard completions, …) are added.

The legacy voice mode of the crate still sends androidtvremote2's `RemoteVoicePayload` wrapper in
field 31, for comparison. That wrapper is not in the definition; the crate declares it itself
(`src/core/voice.rs`).

The Rust types in `../src/proto/` are generated from these files with `cargo run -p protogen` and
are committed. Do not edit them by hand.
