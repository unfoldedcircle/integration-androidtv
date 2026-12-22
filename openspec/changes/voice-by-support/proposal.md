# Proposal

## Why

Voice commands of the Rust driver are opt-in: a new TV has the option "Google voice commands" off,
and the option is only on the settings page of the advanced setup. Most users never see it, so most
TVs that could take voice have no voice-assistant entity. `docs/settings.md` still lists voice as
"a recently reverse-engineered feature [that] may not work on all devices". The maintainers tested
voice and decided on 2026-12-21 that it works reliably now and becomes a regular feature: the option
goes, and every TV that supports voice gets its voice-assistant entity.

New entities must reach a configured TV without pairing it again and without the driver needing a
connection to the TV to know its entities at a start. Later features, such as sensor entities,
need the same rule. "Configure a device" is offered only in the advanced setup today, and has
nothing to show without it.

## What Changes

- **The option "Google voice commands" is removed** from the settings page of the advanced setup,
  with its text in all 15 languages. No other option replaces it; nothing about voice is marked as
  a preview.
- **The entities of a TV come from the stored TV only.** At a start of the driver no connection to
  the TV is needed to know them: voice now, sensors later.
- **Whether a TV supports voice is stored with the TV**, as device information beside manufacturer,
  model and push-to-talk support, and the voice-assistant entity follows it.
- **A connection may add support, never remove it.** The TV reports its supported features at the
  start of every connection, whatever the driver asked for. When they include voice and the TV is
  stored without it, the driver stores it, as it stores push-to-talk support today; the record
  change adds the entity at runtime, without a restart or a setup step, and the TV is connected
  once more to ask for voice.
- **Removing support only through a setup:** the reading after a pairing or "Pair a TV again" stores
  it in both directions; a TV whose reading finds no voice loses the entity.
- **A connection uses voice for a TV stored as supporting it**, exactly as it does today for a TV
  with the option on; a TV not stored as supporting voice is connected without voice.
- **"Configure a device" is offered in every setup**, also without the advanced setup. Its first
  page, new, shows what is stored for the TV, without a connection: name, identifier, address,
  manufacturer, model, the Android version and the version of its Android TV Remote Service where
  the TV reported them, voice and push-to-talk support, the entities it offers, a SHIELD's apps,
  and why the TV needs the user if it does. A value not known is left out; there is no serial
  number. In the advanced setup the page with the options follows, as today.
- **The versions the TV reports are stored with the TV**, at the pairing and at every connection
  when they differ: the version of its Android TV Remote Service (already read by the protocol
  crate) and its Android version (in the same message of the TV, which the crate keeps from now on;
  whether TVs fill it is checked on devices). No request is added to get them.
- **TVs stored before this version, backups and the Python import:** a TV whose voice option was
  on counts as supporting voice and keeps its entity. Any other TV gets it at its next connection
  that reports voice, with nothing for the user to do.
- **Push-to-talk support keeps its rule** (`voice-assistant` design D17: learned at the pairing and
  at every connection, both directions).
- The Python driver (`main`) is not changed.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `voice-assistant`: REMOVED "A TV with voice has a voice-assistant entity" (its scenarios name
  the option, and a MODIFIED block must keep them); ADDED "A TV that supports voice has a
  voice-assistant entity" (same identifier, name and features, no option) and "The
  voice-assistant entity follows the stored voice support".
- `device-configuration`: MODIFIED "The device list of the Python driver has a known form" (the
  import scenario: `use_voice` gives voice support); ADDED "The entities of a TV come from what is
  stored", "Voice support of a TV stored before comes from its voice option" and "The versions of a
  TV follow its reports".
- `device-pairing`: ADDED "Support is added at a connection and removed only by a setup" and "A
  connection uses voice only where it is supported".
- `driver-setup`: ADDED "Voice is not an option of a TV", "Configuring a TV is offered in every
  setup" and "The device page shows what the driver knows of a TV".

Five requirements that name the option or limit "configure" to the advanced setup are also
MODIFIED by open changes: `driver-setup` "A TV has options in the advanced setup",
`device-configuration` "What is stored for a TV" and `device-pairing` "What the TV supports is
determined after pairing" by `voice-assistant`; `driver-setup` "Options are off unless the user
enables them" by `shield-apps`; `driver-setup` "A reconfiguration offers the available actions" by
`setup-flow`. Their deltas are amended in place by the implementation of this change (design D8,
tasks 6.1), as `connect-wait` amended `voice-assistant`; this change's delta does not modify them.

## Impact

- **Integration API.** Unchanged, through the SDK at its pin `4889755` (Integration API 0.20.1).
  The messages are those of today: `available_entities` with the `voice_assistant` entity of a TV,
  the definition, redefinition and removal of an entity, and `setup_driver`,
  `set_driver_user_data` and `driver_setup_change` with one more settings page (`settings.device`)
  and without the voice field. The SDK needs no change (design "What the SDK does not provide").
- **Dependencies.** None new.
- **Existing installations.** Entity identifiers and pairings do not change; the voice-assistant
  entity keeps `voice_assistant.<identifier>`. `devices.json` gains the members `supports_voice`,
  `remote_service_version` and `os_version` for each TV and loses `voice`: a record without
  `supports_voice` reads it from `voice` (`true` supported, anything else not), and `voice` is no
  longer written; a record without the versions has none until the TV reports them. A TV whose
  option was on keeps its entity; a TV whose option was off gets it at its next connection that
  reports voice, and is connected once more then (design D2, D3). A backup of an older version is
  read the same way. The Python import reads `use_voice` the same way. An earlier version of the
  Rust driver keeps the new members as unknown ones and finds no `voice`: its voice option is off
  until the user ticks it again. A downgrade to the Python driver is not affected (its files are
  not changed).
- **Code.** `crates/intg-androidtv/src/store/record.rs`, `src/store/mod.rs`, `src/store/python.rs`
  (tests); `src/setup/mod.rs`, `src/setup/pairing.rs`, `src/setup/search.rs`,
  `src/setup/settings.rs`, a new `src/setup/device_page.rs`, `src/setup/texts.rs`;
  `locales/*.json`; `src/device/task.rs`, `src/device/machine.rs`, `src/device/network.rs`;
  `src/entities/mod.rs`; the tests and their fixtures; in `crates/androidtv-remote/`,
  `src/core/session.rs` and `PARENT.md` (the TV's Android version kept in `DeviceInfo`, additive).
- **Docs.** `docs/settings.md`, `README.md`, `CHANGELOG.md`, `docs/specs/rust-migration/PLAN.md`;
  the deltas of the open changes `voice-assistant`, `shield-apps` and `setup-flow` (amended in
  place). No ADR changes.
