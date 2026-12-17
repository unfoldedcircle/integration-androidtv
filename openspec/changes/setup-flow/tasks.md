# Tasks

**Prerequisites.** The maintainers' answers to design "Decisions for the maintainers" (1 changes
task 6.3, 2 changes the constant of 2.1). Phases 1–5 need M3a and M3b (merged) and nothing of
M3c. Phase 6 needs phases 1–5. Phase 7 needs **M3c merged** (a completed setup offers its
media-player entity); if M3d's record member `long_press_ms` is merged by then, task 4.2 adds its
field, otherwise M3d's implementation adds it to this page. Phase 8 (device checks) needs the
preview archive of phase 7. Phase 9 comes last.

File ownership, so parallel worktrees do not collide (paths relative to `crates/intg-androidtv/`
unless stated): phase 1 owns `locales/`, `build.rs` and `src/setup/texts.rs`; phase 2 owns
`src/setup/client_name.rs`; phase 3 owns `crates/fake-tv/`; phase 4 owns `src/setup/settings.rs`;
phase 5 owns `src/setup/search.rs` and `src/setup/pairing.rs` and `tests/setup_pairing.rs`; phase 6
owns `src/setup/mod.rs`, `src/main.rs`, `src/lib.rs`, `driver.json` (repository root) and
`tests/setup_flow.rs`. Phases 1–4 are independent of each other.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo test --locked` and `cargo deny check licenses sources` passing.

## 0. Start

- [ ] 0.1 Record the maintainers' answers to design "Decisions for the maintainers" in `design.md` (D4, D10 and that section) and, if the SDK is to provide the `driver.json` helper, file the SDK issue and name it in D10; verify `design.md` holds the answers.

## 1. The catalog

- [ ] 1.1 Add `locales/en_US.json` with every key of design D10 (ICU MessageFormat, `search.no_answer` as a plural), from the Python texts (`src/setup_flow.py` on `main`) and `driver.json`, and the two library keys `setup.devices.not_found.note` and `setup.devices.address.note` worded for Android TVs; verify by 1.4's test.
- [ ] 1.2 Add a catalog for every other language of the pinned SDK (`da_DK`, `de_CH`, `de_DE`, `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`, `sv_SE` at `3dea021`) with every key of `en_US`, the two library notes included: German and French from the Python texts where they exist (the French "Action" label corrected), every other text an initial translation; list the translated keys in the pull request as "initial, for review in the translation service"; verify by 1.4's test and by a native-language read of German by a maintainer.
- [ ] 1.3 Extend `build.rs` to write the list of every `locales/*.json` into the build (as the SDK's `locales.rs`) with `cargo:rerun-if-changed=locales`, and `src/setup/texts.rs` to build the `Catalog` from it; verify with a test that a document added to a temporary copy of the list is a language of the catalog, without a code change.
- [ ] 1.4 Unit tests in `src/setup/texts.rs`, run by CI: every document reads (`Catalog::builder().build()` succeeds); every language of the pinned SDK's library catalog has a driver catalog; every key the code uses is in `en_US`; every catalog has exactly the keys of `en_US` (missing and extra ones listed); each placeholder of a key is the same in every language; `search.no_answer` formats for one and for three TVs in each language; verify the tests pass, fail when a key is removed from `pl_PL`, and fail when a catalog file is removed (as an SDK bump with a new language would).

## 2. The client name

- [ ] 2.1 Add `src/setup/client_name.rs` (design D4): `UC_CLIENT_NAME` when set and not empty, else `/proc/sys/kernel/hostname` up to the first `.`, else `Unfolded Circle Remote`; the preview suffix ` (Rust preview)` after a host name, not after `UC_CLIENT_NAME`; a name that is not ASCII is an error naming `UC_CLIENT_NAME`; the environment and the file passed in, so tests need neither; verify with unit tests for each case, including `remote-3.local` → `remote-3 (Rust preview)` and `Kitchen Remote` unchanged.

## 3. A simulated TV that pairs

- [ ] 3.1 Extend `crates/fake-tv/src/simulated.rs` with a pairing mode (design D13): the pairing port answers the exchange of the protocol crate, shows a code the test reads (`SimulatedTv::shown_code`), accepts the right secret and then accepts the client's certificate on the remote service, refuses a secret on request (`refuse_next_code`), closes the connection on request as a dismissed dialog (`dismiss`), or never answers (`silent_pairing`); the default stays "never pairs" for the existing tests; verify with tests in `crates/fake-tv` that the protocol crate's `Pairing::start` and `finish` pair against it, that a refused and a dismissed pairing give `PairingRejected` and `ConnectionClosed`, and that the existing tests of the workspace pass unchanged.

## 4. The settings page

- [ ] 4.1 Add `src/setup/settings.rs` (design D7): the form only when `SettingsContext::expert()`, the fields in the order of D7 with the values of the TV, "Preview:" labels from the catalog, `voice` left out for a TV that reported no voice support, `volume_step` 1–50; `apply_settings` parses each field and returns `InvalidInput` naming the field for a value out of range; verify with unit tests: no form in a normal setup, the form of a new TV has the defaults (all off, 10), the form of a configured TV has its values, 70 and 0 for the volume step are refused, unchecked boxes are stored as off.
- [ ] 4.2 If M3b's record has M3d's `long_press_ms`: add the field `long_press_ms` (500–3000, default 800, not a preview) after `voice`; verify with unit tests that 800 is shown for a new TV and 4000 is refused. Otherwise note in `design.md` D7 that M3d's implementation adds it.

## 5. Search and pairing

- [ ] 5.1 Add the trait `PairingNetwork` and its production implementation in `src/setup/search.rs` (design D13): search with the SDK's `Discovery::find` for `_androidtvremote2._tcp` for 10 s, one entry per instance name with `ip_address()`, a failed search empty and logged; identify by TLS to the pairing port; start a pairing; read the device information with `Session::connect` (10 s); the ports injectable for the simulated TV; verify with tests against the SDK's test discovery provider and `SimulatedTv`.
- [ ] 5.2 Implement `discover` (design D2, D3) in `src/setup/search.rs`: the identity generated in `spawn_blocking` while the search runs; identification of at most 20 TVs, 8 at a time, 10 s each; candidates with the certificate's identifier and the label `search.label`; `InvalidInput` with `search.no_answer` when TVs were announced and none identified; the address path with 20 s and `InvalidInput` with `address.no_answer`; verify with `SetupScript` tests: two TVs offered with name and address, a duplicate announcement offered once, a configured TV under another name and address left out when adding, a TV that does not answer named on the "No device found" page, a wrong address shows the address page again after the limit (paused time), no announcement shows the SDK's page.
- [ ] 5.3 Implement `pair` (design D5, D6) in `src/setup/pairing.rs`: the connecting page with `wait_for`, the code page (empty text field, pattern), `ask_again` on `InvalidCode` up to 10 codes, the error mapping of D5, the identifier check, the reading page, the TV built from the stored record when its identifier is configured and from `Tv::new` otherwise, voice off when unsupported; verify with `SetupScript` tests in `tests/setup_pairing.rs` against `SimulatedTv`: a pairing with the shown code returns a TV with the identity, manufacturer and model; a mistyped code is asked again and the right code then pairs; 10 wrong codes end with `AUTHORIZATION_ERROR`; a refused code ends with `AUTHORIZATION_ERROR`; a dismissed dialog with `CONNECTION_REFUSED`; a silent TV with `TIMEOUT` after 20 s (paused time); a failing reading stores the TV without manufacturer; an abort on the code page closes the pairing connection (the simulated TV records the close); the code appears in no log line (captured log).
- [ ] 5.4 Implement `menu_actions` and `action` for `pair_again` (design D8) in `src/setup/pairing.rs`: a new identity, the pairing at the stored address, else a search by identifier and the pairing at the address found, else `TIMEOUT`; the TV returned with the new identity and address, the mark removed, name and options kept; verify with `SetupScript` tests: pair again of a marked TV clears the mark and keeps the options; a TV moved to another address is found and stored with it; a TV not found ends with `TIMEOUT`.

## 6. The flow in the driver

- [ ] 6.1 Add `src/setup/mod.rs` with `TvSetup` (`discover`, `pair`, `settings_form`, `apply_settings`, `menu_actions`, `action`, `attention` mapping `Tv::attention` to the catalog's reasons, `check_restore` mapping `check_backup` to `InvalidInput` with `restore.identity`, `merge` = `Tv::merge`) and the flow of design D1 (`with_texts`, `with_log_level` with the driver's targets); verify with unit tests: `attention` gives the reason for `NotPaired` and `PairingRejected` and `None` otherwise; `check_restore` names the TV and its identifier and contains no PEM text.
- [ ] 6.2 Wire the flow in `src/main.rs` (the log handle of `logging::init`, the store's `devices()`, the catalog) and export the module from `src/lib.rs`; verify the driver starts with `cargo run` and a Remote simulator test sees a setup.
- [ ] 6.3 `driver.json`: add the checkbox `uc.expert` to the introduction and take the texts of the introduction, the description and the checkbox's label from the catalogs as the maintainers decided (design D10, task 0.1); with the proposed answer, a unit test that compares `driver.json` with the catalogs and rewrites it with `UPDATE_DRIVER_JSON=1`; verify the test fails when a catalog text changes and passes after the rewrite, and that `tools/package.sh` still writes identifier, name and version.
- [ ] 6.4 Add `tests/setup_flow.rs` with the Remote simulator, `SimulatedTv`s and the SDK's test discovery provider: a first setup pairs a TV and stores it with the defaults and no settings page; the advanced first setup shows the settings page and stores its values; add hides a configured TV; configure changes the options without a pairing code and the device task gets the change; remove ends the TV's task and its device; reset pairs a third TV and leaves only it; an aborted reset leaves both TVs; the menu offers add, remove, pair again, reset in a normal setup and also configure, back up, restore and the log level in the advanced setup; a marked TV is listed as `! <name> (<id>): <reason>` and preselected for pair again; backup shows the TVs with their identities and changes nothing; restore replaces the TVs and a restored TV connects without pairing; a backup with a broken key is refused naming the TV and changes nothing; a restored TV without an identity is marked "not paired"; the log level page is offered; a setup in `pl_PL` and one in `it_IT` show every page, the driver's pages and texts included, in that language with no English text of the driver.

## 7. With M3c

- [ ] 7.1 After M3c is merged: extend `tests/setup_flow.rs` so that a completed setup offers the media-player entity, a configure of Google Cast reaches the entity without a restart, and pair again of a marked TV makes the entity available again; add M3c's per-device options, if any, to the settings page with their defaults and texts in every catalog; verify the tests pass.
- [ ] 7.2 Build the preview archive with `tools/package.sh` and install it on a Remote next to the Python driver; verify the setup appears with the introduction and the checkbox of the advanced setup.

## 8. Device checks

Run by a maintainer on a **Remote 3** with the preview archive of 7.2, each with the TV's Android
TV / Google TV version and the Remote's firmware noted in the pull request, the log at `debug`.
Nothing of this change is verified on a device until then.

- [ ] 8.1 On **NVIDIA SHIELD**, **onn 4K streamer** and **Chromecast with Google TV**: a first setup finds the TV with its name, pairs it with the code shown on the TV, and the media-player entity works; the TV shows `<host name> (Rust preview)` while pairing.
- [ ] 8.2 With the Python driver paired to the same TV: after pairing the preview, both drivers control the TV (Q14), on SHIELD and Chromecast.
- [ ] 8.3 A mistyped code is asked again while the TV keeps showing it; dismissing the dialog on the TV ends the setup with "connection refused"; on one device.
- [ ] 8.4 Remove the paired remotes on the TV: the TV is marked in the setup with "pair again", pair again restores it with the same entity in an activity; on SHIELD.
- [ ] 8.5 While a pairing of a configured TV shows its code, wake the Remote so the device task verifies a rejection: record whether the TV's dialog closes (design D12); and whether a new pairing under the same client name invalidates the old identity (abort after the code, then check the device task); on SHIELD and Chromecast.
- [ ] 8.6 Set up three TVs one after the other (D-DP-2) and reset to one.
- [ ] 8.7 Run the setup in the web configurator and on the Remote: no page is lost without the Python driver's one-second waits (D-DS-7).
- [ ] 8.8 Back up two TVs, reset, restore: both connect without pairing; paste a damaged backup: refused naming the TV.
- [ ] 8.9 The setup with the Remote's language set to Polish and to German shows every page, the driver's included, in that language.

## 9. Records

- [ ] 9.1 `CHANGELOG.md`: an entry under "Unreleased", "Added": the Rust preview has a setup: search, pairing with the code on the TV, pair again, the options in the advanced setup, backup and restore, the log level, texts in every language of the Remote (#9); "Changed" or "Fixed" for what differs from the Python driver (a first setup no longer deletes the configuration, a search that finds nothing searches again, a mistyped code is asked again); verify the entry follows Keep a Changelog and names no source file.
- [ ] 9.2 `docs/settings.md`: the advanced setup (address, options, backup and restore with the warning that a backup holds the pairing keys, the log level), pair again and the mark, the preview's client name; verify the links resolve.
- [ ] 9.3 `docs/specs/rust-migration/PLAN.md`: M4's progress, D-DS-15 resolved, and M8's task to remove the preview suffix of the client name (design D4); verify the open dispositions list no longer names D-DS-15.
- [ ] 9.4 Feed every deviation found while implementing, and the results of phase 8, back into `design.md` and, where behaviour changed, the spec deltas, in the same pull request; verify `npx @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive` passes.

## Workflow follow-up

- Merge the implementation pull request after review; phase 8 may complete in a later pull
  request of a pre-release and is recorded there if so.
- Archive the change (`openspec archive setup-flow`) in its own pull request after that merge,
  naming the implementation pull request.
- M8 removes the requirement "A preview pairs under a client name of its own" and the suffix.
