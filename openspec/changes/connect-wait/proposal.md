# Proposal

## Why

Since the change `sdk-update-2` (#279) the SDK holds a command that wakes the Remote while its TV
connects, at most 1.5 seconds (`IntegrationBuilder::connect_wait`), one value for every TV of the
driver. The device check of 2026-12-20 showed that this is enough for a Chromecast, but not for a
SHIELD TV 2019 (P3430): the key of a quick test was lost without an error, probably because the
SHIELD takes longer to wake up. A longer wait for every TV would hold the commands of every other
TV longer too. The maintainers decided on 2026-12-20 to make the wait an option of each TV.

## What Changes

- **A connection wait per TV in the advanced setup**, next to the long-press duration: how long a
  key press that wakes the Remote waits for the TV's connection, a whole number of milliseconds
  from 0 to 5000, 1500 by default; 0 turns the wait off for that TV. A value outside the range is
  refused on the same page. A changed value applies at once, without a restart.
- **The SDK holds the commands of each TV by that TV's wait.** The driver gives the SDK the value
  of each TV with `DeviceHandle::set_connect_wait` when the TV is added, at the start and when the
  option changes. The SDK did not offer a wait per device: the maintainers asked for it in
  unfoldedcircle/integration-rust-sdk#208 (2026-12-20), resolved by its PR #210; the
  implementation pins the SDK at `3c871f4`, which has it. The driver does not wait on its own
  (ADR 0002).
- **A voice command waits as long as a key press** for the TV's connection: the TV's connection
  wait instead of the fixed 1.5 seconds; with 0 it does not wait.
- **Stored with the TV** as the member `connect_wait_ms`, part of a backup.
- New texts for the settings page in all 15 languages of the driver.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `connection-lifecycle`: MODIFIED "A key press that wakes the Remote reaches the TV" (the TV's
  connection wait, 1.5 seconds by default; a longer wait; no wait).
- `driver-setup`: ADDED "The connection wait of a TV is set in the advanced setup".
- `device-configuration`: ADDED "The connection wait of a TV is stored with the TV".

The voice wait changes the delta of the open change `voice-assistant` ("A start that cannot be
served is rejected"), which is edited in place before the first release, as the change
`sdk-update-2` did.

## Impact

- **Integration API.** Unchanged: the SDK at `c2158c2` speaks the Integration API 0.20.1, and so
  does the SDK at `3c871f4`, which resolves #208 (`INTEGRATION_API_VERSION`, tasks 1.1). The messages the driver uses do not change:
  `setup_driver`, `set_driver_user_data` and `driver_setup_change` carry the new field of the
  settings page; an `entity_command` sent in standby is answered after the TV's wait instead of
  after 1.5 seconds; `voice_start` as before.
- **Dependencies.** No new dependency. The SDK's revision changes; its licence (MIT OR
  Apache-2.0) does not.
- **Existing installations.** Entity identifiers and pairings do not change. `devices.json` gains
  the member `connect_wait_ms` for each TV. A record without it, or with a value outside 0 to 5000,
  reads as 1500, which is what every TV waits today, so an upgrade changes nothing a user sees. A
  TV imported from the Python driver gets 1500. An earlier version of the driver keeps the member
  as an unknown one (`device-store` D3), so a downgrade and an upgrade keep the value; the earlier
  version waits the SDK's 1.5 seconds meanwhile.
- **Code.** `Cargo.toml`, `Cargo.lock` (the pin); `crates/intg-androidtv/src/store/record.rs`,
  `src/setup/settings.rs`, `src/setup/texts.rs`, `src/device/registry.rs`, `src/entities/mod.rs`,
  `src/entities/voice/mod.rs`, a comment in `src/main.rs`; `locales/*.json`; the tests.
- **Docs.** `docs/settings.md`, `CHANGELOG.md`, `docs/specs/rust-migration/PLAN.md` §10, the open
  change `voice-assistant` (proposal, design D6 and D8, bounds, spec delta).
