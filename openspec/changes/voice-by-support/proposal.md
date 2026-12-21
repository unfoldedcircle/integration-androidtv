# Proposal

## Why

Voice commands of the Rust driver are opt-in: a new TV has the option "Google voice commands" off,
and the option is only on the settings page of the advanced setup. Most users never see it, so most
TVs that could take voice have no voice-assistant entity. `docs/settings.md` still lists voice as
"a recently reverse-engineered feature [that] may not work on all devices". The maintainers tested
voice and decided on 2026-12-21 that it works reliably now and becomes a regular feature: the option
goes, and every TV that supports voice gets its voice-assistant entity.

## What Changes

- **The option "Google voice commands" is removed** from the settings page of the advanced setup,
  with its text in all 15 languages. No other option or setting replaces it; nothing about voice is
  marked as a preview.
- **Whether a TV supports voice is stored with the TV**, as device information beside manufacturer,
  model and push-to-talk support. It is learned **only in the setup**: by the reading of the TV
  after a pairing and after "Pair a TV again", as today for the option. A normal connection does
  not learn it and does not change it.
- **A TV stored as supporting voice has its voice-assistant entity**, without any option. A TV that
  does not support voice has none.
- **A connection uses voice for a TV stored as supporting it**, exactly as it does today for a TV
  with the option on (voice and push-to-talk asked for); a TV not stored as supporting voice is
  connected without voice, as today with the option off.
- **A setup that finds no voice removes the entity.** A TV paired again whose reading finds no
  voice is stored as not supporting it and loses its voice-assistant entity. A reading that fails
  keeps what was stored.
- **TVs stored before this version, backups and the Python import:** a TV whose voice option was
  on counts as supporting voice (the pairing turned the option off for a TV without voice), so it
  keeps its entity. Any other TV counts as not supporting voice until it is paired again.
- **Push-to-talk support is unchanged:** learned at the pairing and at every connection, as the
  change `voice-assistant` decided (its design D17).
- The Python driver (`main`) is not changed.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `voice-assistant`: REMOVED "A TV with voice has a voice-assistant entity" (its scenarios name
  the option, and a MODIFIED block must keep them); ADDED "A TV that supports voice has a
  voice-assistant entity" (same identifier, name and features, no option) and "A TV paired again
  without voice loses its voice-assistant entity".
- `device-configuration`: MODIFIED "The device list of the Python driver has a known form" (the
  import scenario: `use_voice` gives voice support); ADDED "Voice support of a TV stored before
  comes from its voice option".
- `device-pairing`: ADDED "Voice support is learned only in the setup".
- `driver-setup`: ADDED "Voice is not an option of a TV".

Four requirements that name the option are also MODIFIED by open changes: `driver-setup` "A TV has
options in the advanced setup", `device-configuration` "What is stored for a TV" and
`device-pairing` "What the TV supports is determined after pairing" by `voice-assistant`, and
`driver-setup` "Options are off unless the user enables them" by `shield-apps`. Their deltas are
amended in place by the implementation of this change (design D7, tasks 5.1), as `connect-wait`
amended `voice-assistant`; this change's delta does not modify them.

## Impact

- **Integration API.** Unchanged, through the SDK at its pin (Integration API 0.20.1). The messages
  are those of today: `available_entities` with the `voice_assistant` entity of a TV, the
  redefinition and removal of an entity, `setup_driver`, `set_driver_user_data` and
  `driver_setup_change` without the voice field on the settings page, and the voice messages of the
  change `voice-assistant`.
- **Dependencies.** None new.
- **Existing installations.** Entity identifiers and pairings do not change; the voice-assistant
  entity keeps `voice_assistant.<identifier>`. `devices.json` gains the member `supports_voice` for
  each TV and loses `voice`: a record without `supports_voice` reads it from `voice` (`true`
  supported, anything else not), and `voice` is no longer written. A TV whose option was on keeps
  its entity; a TV whose option was off gets no entity until it is paired again, even if it
  supports voice (design D3). A backup of an older version is read the same way. The Python import
  reads `use_voice` the same way. An earlier version of the Rust driver keeps `supports_voice` as
  an unknown member and finds no `voice`: its voice option is off until the user ticks it again. A
  downgrade to the Python driver is not affected (its files are not changed).
- **Code.** `crates/intg-androidtv/src/store/record.rs`, `src/store/mod.rs`, `src/store/python.rs`
  (tests); `src/setup/pairing.rs`, `src/setup/settings.rs`, `src/setup/mod.rs`,
  `src/setup/texts.rs`; `locales/*.json`; `src/device/task.rs`, `src/device/machine.rs`;
  `src/entities/mod.rs`; the tests and their fixtures. The protocol crate does not change.
- **Docs.** `docs/settings.md`, `README.md`, `CHANGELOG.md`, `docs/specs/rust-migration/PLAN.md`;
  the deltas of the open changes `voice-assistant` and `shield-apps` (amended in place). No ADR
  changes.
