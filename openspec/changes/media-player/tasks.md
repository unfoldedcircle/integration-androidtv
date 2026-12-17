# Tasks

Order and dependencies. Phases 1, 2 and 3 are independent and can run in parallel worktrees.
Phase 4 needs 1 and 3; phase 5 needs 2; phase 6 needs 3; phase 7 needs 1 to 6; phase 8 needs 7.
Phase 9 (device checks) needs a pre-release with phase 7. Phase 10 comes last, except 10.2, which
can be done at once.

File ownership, so parallel worktrees do not collide (paths relative to `crates/intg-androidtv/`
unless stated): phase 1 owns `src/profiles.rs`; phase 2 owns `src/apps.rs`, `config/apps.json`
and `tools/package.sh` (repository root); phase 3 owns the new types in `src/device/commands.rs`
and `src/device/sequencer.rs`; phase 4 owns `src/entities/resolve.rs` and `src/entities/plan.rs`;
phase 5 owns `src/entities/state.rs`; phase 6 owns `src/device/task.rs` and the new cases in
`tests/device_task.rs`; phase 7 owns `src/device/view.rs`, `src/device/registry.rs`,
`src/entities/mod.rs`, `src/entities/media_player.rs`, `src/main.rs`, `src/lib.rs` and the hooks
in `tests/support/devices.rs`; phase 8 owns `tests/media_player.rs`. `tests/machine_has_no_io.rs`
is extended by each phase that adds a pure module, one line per module.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo test --locked` and `cargo deny check licenses sources` passing.

## 1. Profiles

- [ ] 1.1 Create `src/profiles.rs` with the profile format of `command-mapping` (design D3): `manufacturer`, `model`, `features` (names ignoring case, unknown ones ignored, `search` among them), `simple_commands` (names the SDK refuses left out with a `warn`, spec delta), `command_map` (key code as a JSON string read as a name with `KEYCODE_` prefixed when missing, or a JSON number; action `SHORT`, `LONG`, `DOUBLE_CLICK`, `BEGIN`, `END`; an entry with an unknown key code or action skipped with an `error`); the built-in default profile of `src/profiles.py:162-195` on `main`; verify with unit tests: every file in `config/profiles/` loads with the features, simple commands and entries it holds; `"keycode": "3"` is `KEYCODE_3` and `"keycode": 3` is `KEYCODE_HOME`; `ON_OFF` and `on_off` give the same feature; the spec's complete profile example; an unknown action, an unknown key code and a lower-case simple command are skipped and the rest is kept.
- [ ] 1.2 Add the loading of `profiles/*.json` from a directory with the bounds of design D3 (64 files in file-name order, 64 KiB per file, 256 entries and 256 simple commands per profile), a file whose `manufacturer` is `default` replacing the built-in default, and an `info` line with the count and the skipped files; verify with tests on a temporary directory: two files, one not JSON (the other is loaded, the log names the skipped one); a file without `manufacturer`; a missing directory and an empty one give the built-in default only; a 65th file and a file over 64 KiB are skipped; a `default` file replaces the built-in default.
- [ ] 1.3 Add the selection by manufacturer and model (design D3; D-CM-1, D-CM-2); verify with table tests of every scenario of `command-mapping` "A device profile is selected by manufacturer and model" and "The default profile is used when no profile matches", an empty manufacturer (the default), and the shipped files (`NVIDIA`/`SHIELD Android TV`, `Google`/`Chromecast HD`, `onn`/`onn. Streaming Device 4K pro`, `TPV`/`2023 Philips`, `SEI Robotics`/`Box R 4K Plus`).
- [ ] 1.4 Add `src/profiles.rs` to `tests/machine_has_no_io.rs` for its pure part (parsing, selection); verify the test passes.

## 2. App tables

- [ ] 2.1 Create `config/apps.json` with the tables of `app-launching` as they stand (sources in the spec's order, packages, name parts in the spec's order, home screens, screensavers; the names of D-AL-4) and add it to the check of `tools/package.sh:43`; verify `tools/package.sh` on a built executable lists `./config/apps.json` in the archive, and a unit test that every row of the spec's tables is in the file.
- [ ] 2.2 Create `src/apps.rs` (design D4): loading from the configuration directory with the bounds (256 KiB, 1000 entries per table), the built-in copy (`include_str!` of the same file) when the file is missing or not valid with a `warn`; the inputs table; `select`, `name`, `kind`; verify with unit tests: every scenario of `app-launching` (every source, input and known package; `Disney+`, `HDMI 2`, `netflix`, `Youtube`, `Satellite`, `org.jellyfin.androidtv`, a deep link; `com.plexapp.android` → `Plex`; `com.teamsmart.videomanager.tv` → `SmartTube`; `com.example.unknown` stays; `com.spocky.projengmenu` is a home screen; the two screensavers); a missing and a damaged file use the built-in copy; an over-long table is cut at 1000.

## 3. The sequencer core (pure)

- [ ] 3.1 Add `Command::Run(Run)`, `Run` (built with `Run::new(steps)`), `Step::{Send, Wait, Check}` and `AnswerWhen::Done` (`#[non_exhaustive]`) to `src/device/commands.rs` (design D7); verify `cargo doc --no-deps -p intg-androidtv` builds without warnings and the existing tests of `commands.rs` pass unchanged.
- [ ] 3.2 Create `src/device/sequencer.rs` with the core of design D7 (submit, sent, tick, abandoned, connection ended, release; one active run, at most 8 waiting, one step in flight; the held key of a `LONG` and of a `BEGIN` until its `END`); verify with table tests over events and times: arrival order; the answer after the last step; a `Wait` delays the next step by its time; a failed step ends its run and answers it; `connection_ended` sends nothing more and answers the active run 503; an abandoned waiting run is never sent; the ninth waiting run is answered `Busy`; a `Check` run is answered by the gate; `release()` returns the `EndLong` during a `LONG`'s wait and after a `BEGIN`, and nothing after its `END`.
- [ ] 3.3 Add property tests (`proptest`) over random runs, results and time steps: never two steps in flight; every `StartLong` followed by its `EndLong`, a `release()` or a connection end; no step of a run after its connection ended; `deadline()` never in the past after an event; add `src/device/sequencer.rs` to `tests/machine_has_no_io.rs`; verify both pass.

## 4. Resolution and planning (pure)

- [ ] 4.1 Create `src/entities/resolve.rs` (design D5): the built-in mapping of `command-mapping` (every table, `on`/`off`/`toggle`, the volume keys, `search`, digits to `KEYCODE_0`…`KEYCODE_9`), `BUILT_IN_NAMES`, `resolve(profile, name) -> Option<Resolved>` with `Resolved::{Key, Power, Volume}`; verify with table tests: every row of the built-in tables; the profile first (`settings` on SHIELD is `BACK` `LONG`, `context_menu` on Chromecast is `DPAD_CENTER` `LONG`); `PLAY_PAUSE` and `search` by the built-in mapping; `apps` not resolved by a profile entry `APPS`; `KEYCODE_F12`, `142`; `KEYCODE_DOES_NOT_EXIST` and `make_coffee` not resolved; `on` with a profile entry `on` is `Power(On)` with that key; `digit_0` is `KEYCODE_0` (7).
- [ ] 4.2 Create `src/entities/plan.rs` (design D6): the table of design D6, the `Check` run when nothing is sent, the long-press duration from `EntityConfig::long_press` (800 ms default), `select_source` targets; verify with table tests: each action's steps and waits (`LONG` with 800 ms and with 1500 ms); `on` against on, off and not reported; `off` against the same; `toggle` always; volume keys one press each; `HDMI 2` is one short press of `KEYCODE_TV_INPUT_HDMI_2`; add both modules to `tests/machine_has_no_io.rs`.

## 5. The reducer (pure)

- [ ] 5.1 Create `src/entities/state.rs` (design D9): `PlayerState` with `report`, the derived state, source, title, volume percentage and mute, and its conversion into a `MediaPlayerUpdate` (`clear_media()` before the title); verify with table tests of every scenario of `media-player-entity` "The state follows the TV", "The title shows the app when nothing else is known" (without the image), "Media information does not outlive what it describes", `power-and-volume` "Volume and mute are reported" (10 of 25 → 40), "A TV without a volume range reports no volume" (0 of 0 never sets `volume`), `app-launching` naming and the source-list names; `UNKNOWN` before any power report; a power-on with Netflix in front is `PLAYING` at once (D-MP-4); `connected`, `ended`, `released` keep the state; the same app twice gives the same update; add the module to `tests/machine_has_no_io.rs`.

## 6. The sequencer in the device task

- [ ] 6.1 Route every command of `src/device/task.rs` through the sequencer (design D7): its `Send` effects to the machine as `Event::Command`, `Execute` of a `Check` answered at once, its deadline in the task's `select!`, the reply of a waiting run watched for `abandoned`, `connection_ended` at the `Stop` and the loss of the session's generation; in the executor of `Stop` for the session's generation, send `release()`'s `EndLong` first, at most 1 s; verify the M3a test that every `Effect` is executed still passes and a new one that every sequencer effect is executed.
- [ ] 6.2 Add to `tests/device_task.rs`, with the scripted network and paused time: a `LONG` run reaches the session as `StartLong`, then `EndLong` 800 ms later, and is answered after it; a second command waits for the end of the first; `enter_standby` during a `LONG` and after a `BEGIN` sends `EndLong` before the session is closed; removal and `stop()` the same within the 2 s shutdown bound; a lost connection during a `LONG` sends nothing more, also after the reconnect; a waiting command whose reply was dropped is not sent.
- [ ] 6.3 Add to `tests/device_task.rs`, against `fake-tv` over TLS: the directions on the wire for `LONG`, `DOUBLE_CLICK`, `BEGIN` then `END`, and a release before the close arrives before the TV sees the connection close.

## 7. The entity and its hooks

- [ ] 7.1 Change `DeviceHooks` in `src/device/view.rs` to the form of design D11 (`type Entities`, `added` returns it, `updated` and `removed` and `view` take it) and keep it per TV in `src/device/registry.rs`; adapt `NoEntities` and the test hooks of `tests/support/devices.rs`; verify every existing test of `tests/registry.rs` and `tests/device_task.rs` passes unchanged in what it asserts.
- [ ] 7.2 Create `src/entities/media_player.rs` with the definition (design D2: identifier, name, class, features per profile and per option, simple commands, initial attributes), the handler (design D8) and the view with its updater (design D10); verify with unit tests: the definition for every shipped profile and the built-in default is accepted by the SDK's checks; the seven Cast features only for a TV with the option, `volume` exactly with "Google Cast volume", two TVs with one profile and the option for one only (D-MP-1); no simple commands option for the onn profile; the handler with a test `EntityHandle` and a fake `DeviceCommands`: each `CommandError` → 503, 409, 400; `volume` and `seek` → 503; an unknown command → 400 and nothing sent.
- [ ] 7.3 Create `src/entities/mod.rs` with the production hooks `MediaPlayers` and `TvEntities` (design D11): `added` adds the entity and starts the updater; `updated` selects the profile again on `entities` or `device_info` and redefines when the definition changed; `removed` stops the updater; `view` starts from the current snapshot; use them in `src/main.rs` with the profiles and app tables loaded from the configuration directory at start (before the registry); verify with a unit test that a TV whose manufacturer becomes known gets the matching profile's features, and that the driver still starts with an empty configuration directory (`tests/registry.rs` start test).
- [ ] 7.4 When the SDK can clear `volume` (task 10.2), report a vanished volume range as no value (design D9); until then, verify a unit test documents the gap (`#[ignore]` with the issue link) and the pre-release's `CHANGELOG.md` entry names it.

## 8. The driver with the Remote simulator

- [ ] 8.1 Add `tests/media_player.rs` with the Remote simulator, `fake-tv` and paused time where it waits: `available_entities` holds the entity with the TV's identifier (no prefix), name, class `tv`, the Chromecast profile's features and simple command `SCREENSAVER`, and `source_list` starting with `YouTube`, `Prime Video`, `Plex`, `Netflix`; the state `UNKNOWN` after a start, then `ON` on the home screen, `PLAYING` with Netflix (source and title `Netflix`), `STANDBY` with the screensaver, `OFF` when the TV reports off, kept through the Remote's standby and back; `volume` 40 for 10 of 25 and `muted`; nothing sent for the same app twice.
- [ ] 8.2 Add to `tests/media_player.rs`: `cursor_up` 200 and `KEYCODE_DPAD_UP` at the TV; `context_menu` on the Chromecast profile a long press of `DPAD_CENTER` answered after its end; `PLAY_PAUSE` 200 and `KEYCODE_MEDIA_PLAY_PAUSE`; `make_coffee` 400 and nothing at the TV; `on` while on 200 and nothing at the TV, `off` sends `KEYCODE_POWER`; `toggle` sends it always; `select_source` `Netflix` opens `netflix://`, `HDMI 2` sends the key, `org.jellyfin.androidtv` opens `market://launch?id=org.jellyfin.androidtv`; `select_source` without `source` 400; `volume` 503; 503 while connecting, 409 while the TV needs pairing; a rename in the store redefines the entity with the new name.

## 9. Device checks

Not automated. Run by a maintainer on the first pre-release that contains this change, on
**Remote 3** (and **Remote Two** where noted), with **NVIDIA SHIELD**, **onn**, **Chromecast with
Google TV** and a **Google TV Streamer** if one is available, each with its Android TV / Google TV
version and the Remote's firmware noted in the pull request, the log at `debug`. Nothing of this
change has been verified on a device. This build is also the one M3a's device checks (its phase
9) and M3b's D.1 wait for; they are run with it and recorded in their changes.

- [ ] 9.1 Install the archive next to the Python driver: the driver starts, the log shows six profiles and the app tables loaded from the configuration directory (where the archive's `config/` lands), not the built-in copy; record the directory.
- [ ] 9.2 With each device: pair, add the media-player entity to an activity: its identifier is the TV's identifier, its name the TV's, its features those of the device's profile; the state follows the TV switched on and off with its own remote, home screen `ON`, an app `PLAYING` with its name as source and title, the screensaver `STANDBY`.
- [ ] 9.3 With each device: D-pad, enter, back, home, play/pause, volume up/down and mute, digits where the device has a use for them, and `context_menu` (long press of OK) and, on SHIELD, `settings` (long press of back) and `APP_SWITCHER` (double home): each does what the device's own remote does; on the Google TV Streamer (#165) the long press of OK opens the context menu of a tile at 800 ms, or record that it does not.
- [ ] 9.4 With each device: `on` while on and `off` while off change nothing; `off` while on and `on` while off switch; `toggle` switches; switching on with an app in front shows `PLAYING` at once.
- [ ] 9.5 With each device: select `YouTube`, `Netflix` and an installed app by its package name from the activity; the app starts and `source` shows the same name as `source_list`, so the Remote marks it.
- [ ] 9.6 With SHIELD and an AV receiver over HDMI-CEC if available: change the volume with the device's own remote: `volume` is a percentage; with the sound on the receiver (0 of 0) `volume` has no value after a fresh connection.
- [ ] 9.7 With SHIELD and a custom archive whose SHIELD profile maps `FF_HOLD` to `MEDIA_FAST_FORWARD` `BEGIN` and `FF_RELEASE` to `END`: send `FF_HOLD` in a video, put the Remote into standby: the seek stops when the connection closes (the log shows `END_LONG` before the close).
- [ ] 9.8 On Remote Two with one device: the entity, a command and the state, as a smoke test of the other model.

## 10. Records

- [ ] 10.1 `CHANGELOG.md`: an entry under "Unreleased", "Added": the Rust preview offers a media-player entity for each TV, with the identifier of the Python driver, power, keys, volume keys, apps and inputs, the TV's state, app, volume and mute, and the source list from the start; "Known issues": Google Cast media information, volume and seek, app icons and the Android TV image come later, and a volume range that disappears while connected stays shown; verify the entry follows Keep a Changelog and names no file of the source tree.
- [ ] 10.2 Ask the SDK maintainers for a way to clear `volume`, `source` and `muted` of a media player (design "What the SDK does not provide"), and record the issue link in `design.md`; verify the link is in the design.
- [ ] 10.3 Feed every deviation found while implementing back into `design.md` and, where behaviour changed, into the spec delta, in the same pull request; record the results of phase 9 in the pull request; verify `npx @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive` passes.

## Workflow follow-up

- Merge the implementation pull request after review; the device checks of phase 9 may complete
  after the merge and are recorded in a follow-up if so.
- Archive the change (`openspec archive media-player`) in its own pull request after that merge,
  naming the implementation pull request.
