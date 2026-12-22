# Android TV integration for Remote Two/3

> **This is the `rust` branch: the rewrite of the driver in Rust, in progress.**
> It does not contain a working driver yet. The released driver is the Python one on the
> [`main` branch](https://github.com/unfoldedcircle/integration-androidtv/tree/main), which is also
> where issues are fixed for now. Why and how the driver is rewritten is described in the migration
> plan on `main` (`docs/specs/rust-migration/PLAN.md`).

Integration driver for Android TV devices, using the Android TV Remote Service v2 protocol and,
optionally, Google Cast for media information.

Button control and ON/OFF states are supported. With the optional Google Cast support, media playing information can be
retrieved from supported apps.
The application source list is limited to a predefined list, as retrieving the installed apps is not possible, except
on an NVIDIA SHIELD, whose own service lists its installed apps (preview of the Rust rewrite, see below).

This integration is included in the Remote Two and Remote 3 firmware, and no external service must be run to connect
with Android TV devices.

‼️ Do not install this integration as a custom integration on the Remote, or it can interfere with the included version.  
Included integrations cannot be updated manually. The integration can be run as an external integration for testing and 
development.


- [Requirements and setting](docs/settings.md).
- Multiple Android TV devices are supported with version 0.5.0 and newer.
- A [media-player entity](https://unfoldedcircle.github.io/core-api/entities/entity_media_player.html)
  is exposed per Android TV device to the Remote.
- A [remote entity](https://unfoldedcircle.github.io/core-api/entities/entity_remote.html) is exposed per Android TV
  device by the preview of the Rust rewrite: the keys of the TV as simple commands, repeat, delay and hold, a held
  button as one long press, and a proposed button mapping and pages.
  See [the remote entity](docs/command_mapping.md#remote-entity) for its command names.
- A [voice-assistant entity](https://unfoldedcircle.github.io/core-api/entities/entity_voice_assistant.html)
  is exposed for every Android TV device that supports voice. The driver adds it when a TV reports voice, at the
  pairing or at a later connection, without a setup. What is said is streamed to the TV's voice search at 16 kHz while the microphone button is held. The
  entity offers the voice profiles *Push-to-talk* (only where the TV offers it) and *Voice search*, chosen on the Remote
  in the Web Configurator. See [Google voice commands](docs/settings.md#google-voice-commands).
- Device profiles allow device-specific support and custom key bindings, for example, double-click or long-press actions.  
  See [command mappings](docs/command_mapping.md) for more information.
- The installed apps of an NVIDIA SHIELD as its source list, started directly by the SHIELD, in the preview of the Rust
  rewrite. The setup pairs them with a second code the SHIELD shows; a SHIELD configured before gets them with the
  menu action *Pair the apps of a SHIELD*. See [Installed apps of an NVIDIA SHIELD](docs/settings.md#installed-apps-of-an-nvidia-shield).

Preview features:
- Optional external metadata lookup using the Google Play Store for friendly application name and icon.
- Google Cast support to retrieve media-playing information.
- Google Cast volume control with configurable volume step.

The preview features are not enabled by default. They can be enabled in the device configuration of the setup flow.

## Development

The driver is built on the [Unfolded Circle Rust integration SDK](https://github.com/unfoldedcircle/integration-rust-sdk).
The Rust toolchain is pinned in `rust-toolchain.toml`; a C compiler is needed for the TLS library.

```shell
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

What exists so far:

- `crates/androidtv-remote` — client for the Android TV Remote Service v2 protocol.
- `crates/atv-probe` — command line tool to test a TV with that client, see its
  [README](crates/atv-probe/README.md).

## Versioning

We use [SemVer](http://semver.org/) for versioning. For the versions available, see the
[tags and releases in this repository](https://github.com/unfoldedcircle/integration-androidtv/releases).

## Changelog

The major changes found in each new release are listed in the [changelog](CHANGELOG.md)
and under the GitHub [releases](https://github.com/unfoldedcircle/integration-androidtv/releases).

## Contributions

Please read our [contribution guidelines](CONTRIBUTING.md) before opening a pull request.

## License

This project is licensed under the [**Mozilla Public License 2.0**](https://choosealicense.com/licenses/mpl-2.0/).
See the [LICENSE](LICENSE) file for details.
