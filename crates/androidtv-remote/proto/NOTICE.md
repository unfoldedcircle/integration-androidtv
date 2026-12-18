# Origin of the protocol definitions

The Android TV Remote Service v2 protocol is not published. The two files in this directory are
taken from [androidtvremote2](https://github.com/tronikos/androidtvremote2) 0.3.3
(`src/androidtvremote2/`), which is licensed under the Apache License 2.0. `polo.proto` is
unchanged; `remotemessage.proto` is changed as listed below.

| File | Origin, as stated in its header |
|---|---|
| `remotemessage.proto` | Copied from [louis49/androidtv-remote](https://github.com/louis49/androidtv-remote) (`src/remote/remotemessage.proto`), with the key code comments of the Android Open Source Project (`keycodes.h`) and the voice messages added by androidtvremote2. |
| `polo.proto` | Copyright 2009 Google Inc. From the Android Open Source Project, `platform/external/google-tv-pairing-protocol`, with a change to `OuterMessage` based on louis49/androidtv-remote. |

## Changed in this repository

From the maintainers' analysis of Android TV Remote Service 7.1, 2026-12-17. Not tested on a TV
yet. Everything else of the wire format is unchanged; field names were kept.

| Message | Change |
|---|---|
| `RemoteVoiceBegin` | New fields `sample_rate` (10), `channel_config` (11) and `audio_format` (12): the audio configuration the client sends. `package_name` (2) is `repeated`: the TV may name several packages. |
| `RemoteVoicePayload` | Comment only: the TV does not know this message. It is kept to reproduce androidtvremote2 for comparison. |
| `RemoteMessage` | Field 31 `remote_voice_payload` is `optional bytes`: from the client the raw audio, from the TV an encoded `RemoteVoiceEnd` (the TV stopped listening). |
| `RemoteError` | Field 1 is the error code `code` of the new enum `RemoteErrorCode`, not the bool `value`; the wire type is the same. The name of code 8 is a guess. |
| `RemoteConfigure` | New field `supported_voice_codecs` (3) of the new enum `RemoteVoiceCodec`, sent by the TV only. |

The one `RemoteMessage` still serves both directions, although the TV's messages differ from the
client's under some field numbers (1, 2, 20, 21, 22, 30, 31, 50, 60, 70). For voice the
difference is expressed by the comments above and handled in the session core.

The Rust types in `../src/proto/` are generated from these files with `cargo run -p protogen` and
are committed. Do not edit them by hand.
