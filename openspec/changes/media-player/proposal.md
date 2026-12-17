# Proposal

## Why

After M3a and M3b the Rust driver stores TVs and can connect to them, but it offers no entity, so
no Remote ever uses a TV and nothing is connected (M3a design D15). M3c adds the media-player
entity of a TV, the one entity every activity and page built with the Python driver refers to, and
with it the first build a user can try: power, keys, volume keys, apps and sources.

## What Changes

- **A media-player entity per configured TV** with the identifier of the Python driver (the TV's
  identifier without a prefix), the TV's name and device class `tv`. Activities, pages and button
  mappings of an upgraded Remote keep working.
- **Features from the TV's device profile**, plus the seven features of the option "Google Cast
  media information" and the feature `volume` exactly when the option "Google Cast volume" is
  enabled, per TV (D-MP-1, D-PV-4). Simple commands from the profile.
- **Attributes from what the TV reports**: the state from the power report and the foreground app
  (home screen `ON`, screensaver `STANDBY`, any other app `PLAYING`, off `OFF`), at once after a
  power-on (D-MP-4); `source` and `media_title` from the app's name; `volume` as a percentage of
  the TV's range and `muted` (D-PV-5); `source_list` from the start (D-AL-1). Values without a
  value are cleared, not sent as empty text or `0` (D-MP-10).
- **Commands**: the command mapping of `command-mapping` (profile, built-in mapping ignoring case,
  `KEYCODE_…` names, numbers), the key press actions, `on`/`off` only when needed and `toggle`
  always (`power-and-volume`), the volume keys, `select_source` with the built-in apps, the TV
  inputs and any link or package (`app-launching`). `volume` and `seek` need Google Cast and are
  answered "service unavailable" until M6b brings it.
- **Device profiles** read at start from the profile files that ship with the driver, with the
  built-in default profile; the most specific match wins (D-CM-1, D-CM-2). **The app tables** become
  a data file that ships with the driver (D-AL-2) and get the names of the source list (D-AL-4).
- **Every command of a TV passes the sequencer of ADR 0009** in the TV's device task. M3c builds its
  core: one run at a time in arrival order, waits planned before anything is sent, a `LONG` press
  ended by the task and never by a handler. M3d adds repeat mode and held buttons to it.
- **A long press is never left held** when the driver closes the connection on purpose (standby of
  the Remote, removal of the TV, shutdown): a `LONG` cut short and a key started with `BEGIN` are
  ended first (ADR 0009 item 4). New, and a spec delta.
- **A simple command whose name the Remote does not accept** (lower case, a space) is left out of
  the entity and reported in the log, instead of making the Remote refuse the entity. New, and a
  spec delta.
- **What M3d needs** (its design D4): one pure command resolution for both entities, the planning
  of a resolved command into a run, the names of the built-in mapping, the profile and the hooks
  for both entities, and the media-player state, all offered by M3c. The long-press duration of
  D15 is an input of the planning; M3d wires the stored value.

Not in this change: Google Cast media information, volume and seek (M6b); app names and icons
from the internet and the Android TV image (M7, D-AM-5, D-AM-7); the remote entity (M3d); voice
(M5); the setup (M4); **custom profiles a user uploads**, a planned feature for after the
cutover, for which the design leaves room (where they live, which one wins, validation, reload;
decided by the maintainers 2026-12-17). M3c adds no text for users: the entity is named after the
TV, so no key in the catalogs (in all languages the SDK offers) is needed.

A known limitation, not an SDK gap: the Integration API has no value for "no volume" once a volume
was sent, so a TV whose volume range disappears while connected keeps showing its last volume
(SDK change `media-clear-and-command-log`, Non-Goals).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `command-mapping`: ADDED "A long press is ended before the driver disconnects" and ADDED "A
  simple command with a name the Remote does not accept is left out".

`media-player-entity`, `power-and-volume` and `app-launching` are implemented as they stand
(parity with the baseline, which already carries the dispositions D-MP-*, D-PV-*, D-AL-*).

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `3dea021`, to which a parallel pull
request moves the pin; Integration API 0.20.1, model `uc_api` 0.24.0): `available_entities`
with a `media_player` entity, its features, device class and the option `simple_commands`;
`entity_command` with the media-player commands and simple commands; `entity_change` and
`get_entity_states` with `state`, `source`, `source_list`, `media_title`, `volume`, `muted` and
cleared media attributes; results 200, 400, 409 and 503, and the SDK's 408 for a command
that waited too long.

**Stored data and upgrades.** Nothing new is stored. The entity identifier is the TV identifier
M3b keeps unchanged, as the Python driver did (`src/config.py:23-28` on `main`), so an upgraded
Remote finds every configured media-player entity. The profile and app files are read, never
written. A downgrade to the Python driver is unaffected.

**New dependencies.** None.

**Code.**
- `crates/intg-androidtv/src/entities/` (new): the media-player entity, its handler, the per-TV
  hooks, the reducer of the TV's reports, the shared command resolution and planning.
- `crates/intg-androidtv/src/profiles.rs`, `src/apps.rs` (new): profiles and app tables.
- `crates/intg-androidtv/src/device/` (M3a's): the sequencer (`sequencer.rs`, new), the run
  command, routing through the sequencer in the task, release before a close, and hooks that keep
  a value per TV (no lock, ADR 0002).
- `src/main.rs`: the media-player hooks instead of `NoEntities`.
- `config/apps.json` (new) and `tools/package.sh` (checks it is packed).
- `openspec/changes/remote-entity/tasks.md`: phases 2 and 3 name the sequencer core M3c builds.
- `docs/specs/rust-migration/PLAN.md`: custom profiles uploaded by a user named as later work.
- `CHANGELOG.md`.

**Dependencies between changes.** M3a and M3b are merged. The SDK pin moves to `3dea021` in a
parallel pull request; M3c needs nothing of that revision beyond `54b7799`. M3d builds on D4 of the
design. M3c's build is the first that connects to a TV on a Remote: its device checks also
unblock M3a's device checks (its phase 9) and M3b's D.1.
