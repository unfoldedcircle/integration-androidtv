# Tasks

One pull request. Dependencies: phase 1 first. Phases 2, 3 and 4 need phase 1 and are
file-disjoint, so they can run in parallel worktrees. Phase 5 records what they built; phase 6 comes
last. Group 7 is for the maintainers on devices.

Every phase that changes code ends with `cargo fmt --all -- --check`, `cargo clippy --locked
--all-targets -- -D warnings` and `cargo test --locked` passing. Paths are relative to
`crates/intg-androidtv/` unless named otherwise.

## 1. The stored support (`src/store/record.rs`, `src/store/mod.rs`, `src/store/python.rs`, `tests/store.rs`, `tests/backup.rs`, `tests/fixtures/`)

- [ ] 1.1 `Tv::supports_voice` with getter and setter beside `supports_push_to_talk`; `Options::voice` removed; `merge` takes it as push-to-talk support; `changed` reports a change of it as `connection` and `entities` (design D1, D2). Unit tests: the default `false`; `merge` keeps the stored value unless the setup changed it; `changed` for a change of support; a change of an option reports `entities` only.
- [ ] 1.2 The member `supports_voice`, written always after `supports_push_to_talk`; `voice` read only when `supports_voice` is absent, taken out of the record either way and not written (design D3, D4). Unit tests: each row of the table of D3; a record with both members follows `supports_voice`; `voice` absent from what is written; `supports_voice` kept next to an unknown member of an older record; a damaged `supports_voice` reads `false`.
- [ ] 1.3 `DeviceInfo::voice` and its handling in `complete_device_info` removed (design D1); the existing tests of `complete_device_info` pass without it.
- [ ] 1.4 The Python import sets `supports_voice` from `use_voice` (`true` supported; `false`, missing or not a boolean not). Unit tests in `src/store/python.rs`: the four cases; the v0.10 fixture with `use_voice: true` imports as supporting voice.
- [ ] 1.5 `tests/store.rs` and `tests/fixtures/own/devices.json`: an older record with `voice: true` and one with `voice: false` round-trip as `supports_voice` `true` and `false`, without `voice`; the Python fixtures `v0.10-voice` as in 1.4. `tests/backup.rs`: a backup with `supports_voice` through a backup and a restore; a backup of an older version with `voice: true` and with `voice: false` is restored as supporting and not supporting voice, and is not refused.

## 2. The setup and the texts (`src/setup/pairing.rs`, `src/setup/settings.rs`, `src/setup/mod.rs`, `src/setup/texts.rs`, `locales/*.json`, `tests/setup_flow.rs`, `tests/setup_pairing.rs`)

Needs phase 1.

- [ ] 2.1 `paired` sets `supports_voice` from the reading and leaves it with no reading; the `info` log of design D8. `voice_supported_is`, `voice_supported` and `no_voice` of `TvSetup` removed. Unit tests: a reading with voice, without voice, and none, for a new TV (`true`, `false`, `false`) and for a TV paired again stored as supporting voice (`true`, `false`, `true`).
- [ ] 2.2 The settings page without the voice field: `field::VOICE`, the parameter `voice_supported` of `settings`, `form` and `apply` removed; `apply` leaves `supports_voice` as it is (design D6). Unit tests: no voice field for a TV stored with or without voice; a page answered with `voice: "true"` changes nothing of the TV's voice support; the existing tests of the other fields pass.
- [ ] 2.3 The key `settings.voice` removed from `src/setup/texts.rs` and from all 15 catalogs of `locales/`; `entity.voice` stays. No new key. Verify `grep -rn '"voice": "Google\|settings.voice\|SETTINGS_VOICE' locales src` finds nothing.
- [ ] 2.4 `tests/setup_flow.rs` with the SDK's test client: the advanced settings page of a TV with voice and of a TV without voice shows no voice field (replaces the check of the label without "Preview"); a new pairing of a simulated TV with voice stores it as supporting voice and the Remote gets its voice-assistant entity with the media-player and remote entities before the setup ends; of a TV without voice, no voice entity; "Pair a TV again" of a TV stored without voice that now offers it adds the entity without a restart, and of a TV stored with voice that no longer offers it removes the entity and keeps the other two (specs `voice-assistant`, `device-pairing`, `driver-setup`). `tests/setup_pairing.rs` keeps its tests of the reading.

## 3. The connection (`src/device/task.rs`, `src/device/machine.rs`, `tests/device_task.rs`)

Needs phase 1.

- [ ] 3.1 `Identities::target` fills `Target::voice` from `supports_voice()`; `session_options` asks for voice and push-to-talk when it is set; the comments name this change (design D2). The machine's `on_configured` is unchanged; its comments and the test `a_changed_voice_option_connects_again` speak of the stored support. Unit tests: `session_options` for a TV with and without voice support; a `Configured` with other support connects again (the existing test, renamed); a connection to a TV that offers voice emits no store effect about voice, and push-to-talk is still stored when it differs (the existing test).
- [ ] 3.2 `tests/device_task.rs` with the scripted network: a TV stored as supporting voice is connected with voice and push-to-talk asked for; a TV stored as not supporting voice that offers voice is connected without them, and its record is not changed; the voice-start tests use a TV stored as supporting voice instead of the option.

## 4. The entities (`src/entities/mod.rs`, `tests/voice.rs`, `tests/voice_log.rs`)

Needs phase 1.

- [ ] 4.1 The voice-assistant entity is added at the registration and followed by `follow_voice` with `supports_voice()` instead of the option; the module comment names this change (design D5). Unit or registry tests: an entity for a TV with support, none without; a change of support adds and removes it; a change of the name or of push-to-talk support redefines it as before.
- [ ] 4.2 `tests/voice.rs` and `tests/voice_log.rs`: the record of the simulated TV is stored as supporting voice instead of with the option; a TV stored as not supporting voice has no voice-assistant entity in the available entities; a TV stored as supporting voice that does not offer it any more answers `voice_start` with "service unavailable" and keeps its entity (spec `voice-assistant`, design D5).

## 5. The plans and the records

- [ ] 5.1 Amend the open changes in place, as the table of design D7 says: the `voice-assistant` deltas of `driver-setup` "A TV has options in the advanced setup", `device-configuration` "What is stored for a TV" and `device-pairing` "What the TV supports is determined after pairing", and the `shield-apps` delta of `driver-setup` "Options are off unless the user enables them". If one of these changes was archived before, add the requirement as MODIFIED to this change's delta instead, with the same text. Verify `grep -rn -i 'voice option\|option "voice"\|voice disabled\|and voice,\|voice enabled' openspec/changes/voice-assistant/specs openspec/changes/shield-apps/specs` finds nothing, and `npx --yes @fission-ai/openspec@2.4.1 validate --all --strict --no-interactive` passes.
- [ ] 5.2 `docs/settings.md`: voice leaves the list of options of the advanced setup (with "Options marked *Preview* …" kept for the others); the section "Google voice commands" begins with "A TV that supports voice has a voice-assistant entity: the Remote's microphone button opens the voice search of the TV", says that the setup learns it when it pairs the TV (and when it pairs it again), that a normal connection does not change it, and that there is no option; a paragraph for TVs configured with an earlier version: a TV whose option was on keeps its entity, any other TV gets it with *Pair a TV again* (*Configure a device* does not read the TV), also for a TV imported from the Python driver without voice; a TV paired again without voice loses its entity. The known issue becomes: "Voice commands need a TV whose Android TV Remote Service offers voice; the setup finds out when it pairs the TV. See [Google voice commands](#google-voice-commands)." (no "recently reverse-engineered").
- [ ] 5.3 `README.md`: the voice-assistant entity "is exposed for every Android TV device that supports voice", without the option.
- [ ] 5.4 `CHANGELOG.md` under `## Unreleased`: in the "Added" entry of the voice-assistant entity, "for each TV that supports voice" instead of "with the option "Google voice commands""; under `### Changed`, replace "voice commands are no longer marked as a preview in the setup" with: the option "Google voice commands" is removed; every TV whose setup finds voice has its voice-assistant entity; a TV configured with an earlier preview whose option was off gets it with "Pair a TV again".
- [ ] 5.5 `docs/specs/rust-migration/PLAN.md`: §10, the change `voice-by-support` (the maintainers' decision of 2026-12-21), its plan and implementation pull requests.

## 6. Verification

- [ ] 6.1 Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` three times, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`, `python3 tools/parent-version.py`, `python3 tools/openspec-version.py` and `npx --yes @fission-ai/openspec@2.4.1 validate --all --strict --no-interactive`. Verify all pass and report any failure verbatim.

## 7. Device checks

Run by a maintainer on the first pre-release that contains this change, with the Remote's
firmware noted in the pull request; the log at `debug`.

- [ ] 7.1 A TV with voice paired fresh (Chromecast with Google TV or onn), without the advanced setup: the setup ends with the voice-assistant entity among the TV's entities, without any option; a voice command works with the preferred profile.
- [ ] 7.2 A TV without voice, if one is available (else a device whose remote service does not offer it, as `atv-probe connect` shows): no voice-assistant entity, no voice field in the advanced setup, and the log of the session options shows voice not asked for.
- [ ] 7.3 A TV configured with an earlier preview with the option off: after the update it has no voice-assistant entity; after "Pair a TV again" it has one, and its media-player and remote entities, options and activities are unchanged. A second TV configured with the option on keeps its voice entity through the update without a new setup.
- [ ] 7.4 A Python import: a TV with `use_voice` on keeps its voice-assistant entity with the same identifier; a TV with it off has none until "Pair a TV again".
- [ ] 7.5 An NVIDIA SHIELD paired fresh: the voice entity is offered and a voice command works; the SHIELD's apps pairing is unaffected.
- [ ] 7.6 A Chromecast with Google TV (or the Chromecast HD of the voice tests) with voice active: the TV's own remote, including its voice button, and the Google TV app keep working while the driver is connected; the log shows no voice session the driver did not start, or shows it declined.

## Workflow follow-up

- Archive the change after the implementing pull request has merged, naming that pull request, and
  after the changes `voice-assistant` and `shield-apps`, whose deltas tasks 5.1 amends (and so after
  `remote-entity` and `protocol-crate`, which `voice-assistant` follows).
