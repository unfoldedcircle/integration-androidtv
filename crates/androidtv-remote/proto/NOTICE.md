# Origin of the protocol definitions

The Android TV Remote Service v2 protocol is not published. The two files in this directory are
taken unchanged from [androidtvremote2](https://github.com/tronikos/androidtvremote2) 0.3.3
(`src/androidtvremote2/`), which is licensed under the Apache License 2.0.

| File | Origin, as stated in its header |
|---|---|
| `remotemessage.proto` | Copied from [louis49/androidtv-remote](https://github.com/louis49/androidtv-remote) (`src/remote/remotemessage.proto`), with the key code comments of the Android Open Source Project (`keycodes.h`) and the voice messages added by androidtvremote2. |
| `polo.proto` | Copyright 2009 Google Inc. From the Android Open Source Project, `platform/external/google-tv-pairing-protocol`, with a change to `OuterMessage` based on louis49/androidtv-remote. |

The Rust types in `../src/proto/` are generated from these files with `cargo run -p protogen` and
are committed. Do not edit them by hand.
