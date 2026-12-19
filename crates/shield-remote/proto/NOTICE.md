# Origin of the message definitions

| File | Origin |
|---|---|
| `shield.proto` | The project's own definitions, licensed under MPL-2.0 like the rest of the repository. Written by hand, with names and comments chosen by the project, and only the messages the crate uses. The wire format is the one the openHAB `androidtv` binding (`bundles/org.openhab.binding.androidtv` of [openhab-addons](https://github.com/openhab/openhab-addons) at commit `c4b5f93e`, EPL-2.0) exchanges with an NVIDIA SHIELD; none of its code is copied. |

The Rust types in `../src/proto/` are generated from this file with `cargo run -p protogen` and
are committed. Do not edit them by hand.
