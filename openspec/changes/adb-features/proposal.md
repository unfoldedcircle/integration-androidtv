# Proposal

## Why

The Android TV Remote protocol cannot list the installed apps, cannot switch the inputs of most TV
sets, and says nothing about what an app plays (#49, #59, #292). The Android Debug Bridge (ADB) of
the TV can do all three. The client, `adb-client`, and its helper program are built, merged and
checked on a SHIELD TV and an onn 4K Pro (changes `adb-protocol` and `adb-helper`). This change
puts them to use in the driver, as an optional mode for users who accept network debugging on
their TV.

## What Changes

- **Setup.** The menu of the advanced setup gets the action "Set up ADB". It says what network
  debugging means, asks for the port (5555 unless changed), offers the driver's key while the user
  stands at the TV, and checks that the TV keeps it. ADB is off for every TV until then. The
  options page of a TV with ADB can turn it off again. A TV that no longer knows the key is marked
  on the device page.
- **The ADB connection** is a fourth part of the TV's connection machine, next to the Android TV
  Remote connection, Google Cast and the SHIELD's service: open while the remote connection is up,
  retried with patience, never a reason for the entities to be unavailable. It is kept in the TV's
  standby as long as the TV keeps it, and not opened again before the TV is on.
- **The source list** of a TV with ADB holds its inputs and its installed apps, with the names the
  TV shows. The last list is kept, so it is right before ADB answers. On a SHIELD paired for its
  apps, the SHIELD's list stays.
- **Selecting a source** shows the input or opens the app through ADB and answers with the TV's
  result. While ADB is not connected, the driver does what it does today: the key of the input, the
  link of the app.
- **The app in front** also comes from ADB, and the input being shown is reported as the source.
- **What plays locally**: title, artist, album, duration, position, playback state and artwork of
  the app in front, pushed by the helper. Google Cast's media comes first where the user enabled it.
- **The banners** of the apps come from the TV, without the internet.
- **Commands of the user**: a `send_cmd` of the remote entity with `ADB:<shell command>`, and a
  command kind `adb` in the device profiles. The last pull request; it waits for a change in the SDK,
  which today writes the text of a command to the debug log (design "What the SDK does not
  provide").
- New texts for the setup in all 15 languages of the driver.

Not in this change:
- keys, text, volume, power, seek or playback control over ADB (ADR 0011, ADR 0012: the helper only
  reads);
- ADB over TLS with a pairing code, Fire TV, Android 10 and older;
- media information and the app in front on a TV that cannot run the helper (design D4: such a TV
  gets its inputs and the user's commands);
- artwork an app gives only as an internet address (design D8);
- the choice of the audio output as a function of its own (#292): a user's own command can do it;
- profiles a user uploads (PLAN §6).

## Capabilities

### New Capabilities

- `adb-mode`: ADB as an optional part of a TV: what it adds to the source list, the app in front,
  the media information and the images, which source of information comes first, what a TV without
  the helper gets, and what happens while ADB is not connected.

### Modified Capabilities

- `app-launching`: MODIFIED "The entity offers a list of apps as sources", "A selected source is
  resolved in a fixed order", "TV inputs can be selected by name", "The result of a selection tells
  whether it was sent", "The foreground app is named in a fixed order" (each gains ADB as a further
  exception or step, on top of the text of `shield-apps`).
- `app-metadata`: MODIFIED "The icon of the app is shown while there is no artwork" (an image from
  the TV comes before the icon of the store).
- `command-mapping`: MODIFIED "Profile file format" (a mapping has a `keycode` or an `adb`
  command); ADDED the ADB entry of a profile.
- `connection-lifecycle`: ADDED the ADB connection while the remote connection is up, never a
  reason for unavailable entities, retried with patience, its standby, stopped when the TV does not
  know the key.
- `device-configuration`: ADDED what is stored for ADB, and what turning ADB off removes.
- `device-pairing`: ADDED one key per TV, offered only in the setup.
- `driver-setup`: ADDED the menu action, the warning, the port, the dialog on the TV, the reasons of
  a failure, turning ADB off, the mark, the field on the device page.
- `remote-entity`: ADDED the user's own shell command, its bounds and its privacy.

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `4889755`; Integration API 0.20.1):
`entity_change` and `get_entity_states` with `source_list`, `source`, `state`, `media_title`,
`media_artist`, `media_album`, `media_duration`, `media_position` and `media_image_url` of the media
player; `get_available_entities` with four further features for a TV with ADB; `entity_command`
`select_source` of the media player and `send_cmd`, `send_cmd_sequence` of the remote entity;
`setup_driver`, `set_driver_user_data` and `driver_setup_change` for the setup pages; the SDK's
`/artwork/…` for banners and artwork. No new message.

**Stored data and upgrades.** Entity identifiers and the Android TV pairing do not change.
`devices.json` gains, for a TV with ADB, an optional member `adb`: the driver's private key for this
TV (a secret, like the Android TV identity), the port, and the mark that the TV no longer knows the
key. A record without it is a TV without ADB, as every TV is after the upgrade. An older driver keeps
the member as an unknown one (device-store D3), so a downgrade and an upgrade keep it. **The member
is part of a backup**: whoever has the backup and reaches the TV in the network can run commands on
it. New files in the data directory, not in a backup and deletable at any time:
`adb/<tv id>/apps.json`. On the TV: the driver's public key in the TV's list of allowed keys, and the
one file of the helper, which is deleted when ADB is turned off.

**New dependencies.** None for the workspace. The driver links the workspace crate `adb-client`, and
through it `rsa` (MIT OR Apache-2.0) with its number and key encoding crates, which the workspace
already has for the probe. `THIRD-PARTY-LICENSES.md` is regenerated. The executable grows by the
crate, by `rsa` and by the helper's file of 51 KB; the size is measured in the first pull request
that links it.

**Code.**
- `crates/intg-androidtv/src/adb/` (new): the source list, the choice of the media session, the
  keeper of a TV's lists and helper, the setup conversation.
- `src/installed/` (new, moved out of `src/shield/`): the list of installed apps and its file, used
  by the SHIELD and by ADB.
- `src/device/`: the ADB part of the machine, the network seam, the task, the commands, the removal.
- `src/entities/`: sources, state, media, pictures, features; the remote entity's `ADB:` names.
- `src/profiles.rs`, `src/store/`, `src/setup/`, `locales/*.json`.
- `crates/adb-client`: the first word of a caller's shell command is no longer logged (design D10).
- `CHANGELOG.md`, `docs/settings.md`, `docs/command_mapping.md`,
  `docs/specs/rust-migration/PLAN.md`.

**Systems.** Only the TV in the local network: classic ADB over TCP on the configured port, not
encrypted (ADR 0011). Nothing is sent to the internet.

**Dependencies between changes.** Needs `adb-protocol`, `adb-helper`, `shield-apps` and
`app-metadata`, all implemented on `rust`. Their specs are not archived yet; the deltas here build on
their text, so they are archived before this change (design "Order of the archives"). The device
checks of `adb-helper` on TV sets are open and do not block this change (decision of the maintainers,
2026-12-22).
