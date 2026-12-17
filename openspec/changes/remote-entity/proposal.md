# Proposal

## Why

A media-player entity cannot hold a key, cannot repeat one at a pace, and cannot be given its own
buttons and pages, so users have asked for a remote entity since 2025 (PR 90, #91, #98, #23). The
migration plan had put it out of scope; on 2026-12-17 the maintainers made it a requirement of the
Rust driver: every Android TV gets a remote entity in addition to its media-player entity.

## What Changes

- **A remote entity per configured TV**, `remote.<identifier of the TV>`, named after the TV with
  the text for "Remote" in the language of the Remote. It is always offered; there is no setup
  option. Its features are `send_cmd`, `on_off` and `toggle`; its state follows the
  media-player entity of the TV (`ON`, `OFF`, `UNAVAILABLE`, `UNKNOWN`).
- **One command mapping for both entities.** A remote command that names a media-player command,
  in any case (`CURSOR_UP`, `VOLUME_UP`, `CONTEXT_MENU`), does exactly what that command does on
  the media-player entity, with the TV's profile, Google Cast volume and the power rules. Profile
  commands, `KEYCODE_…` names and key code numbers work as they do there.
- **Simple commands**: the upper-case names of the built-in mapping, the digits, and the simple
  commands of the TV's profile.
- **`send_cmd` and `send_cmd_sequence` with `repeat`, `delay` and `hold`**:
  - a held command (`hold` > 0) is a **native long press** of the protocol (start, then end after
    the hold time), not a series of short presses (#91);
  - repetitions and the commands of a sequence are 200 ms apart unless the Remote gives a delay;
  - a command is answered once its first key press is on its way to the TV, and the rest of it
    is carried out by the driver, in order with the TV's other commands;
  - the same `send_cmd` sent again while it is still repeating replaces what is left of it, so a
    held button of the Remote no longer keeps changing the volume for seconds after it is let go
    (the defect that stopped PR 90);
  - a started long press is always ended by the driver while the connection is open, also when
    the command is ended early (standby of the Remote, removal of the TV, shutdown);
  - bounds: at most 50 commands in a sequence, 100 key presses and 8 seconds per command; a
    command over a bound is answered "bad request" and nothing is sent.
- **Press-and-hold of a button, on the SDK's `Hold` and `Release`** (integration-rust-sdk#170):
  a button held on the remote screen or a page holds the key on the TV as one native long press
  until it is released; the hold ends at the release, after 300 ms without a keep-alive, when the
  Remote goes away, when another command for the TV arrives, and at shutdown. The entity
  advertises `stop_send` once the SDK offers it. Until then, and on the activity screen, which
  sends no `press`, a held button is the old repeat mode handled by the replacement rule above.
  If #170 is not available when M3d is implemented, M3d ships without it and these requirements
  move to a follow-up change (design D9).
- **A default button mapping and two default pages** (navigation and functions with icons; the
  digits), which the user can change on the Remote, as for any remote entity.
- **`atv-probe key --hold <ms>`**, so that testers without the driver can check how a TV handles a
  native long press of a given length (the SHIELD after-run seen in PR 90, the accelerated seek
  of #98).
- **The migration plan** gets the row M3d `remote-entity` after M3c and no longer lists the remote
  entity and press-and-hold as out of scope.

Not in this change: guessing a held button from the `repeat: 4` stream; starting apps by remote
commands; text input.

## Capabilities

### New Capabilities

- `remote-entity`: the remote entity of a TV — its identifier, name, features and state, its
  simple commands, default button mapping and pages, how `on`, `off`, `toggle`, `send_cmd` and
  `send_cmd_sequence` are carried out (repeat, delay, native hold), press-and-hold of a button and
  its release, the order of a TV's commands, and the bounds and results of a command.

### Modified Capabilities

None. The remote entity reuses `command-mapping`, `power-and-volume` and `connection-lifecycle`
as they are; where it refers to them, its own requirements say so. `connection-lifecycle`'s
"every entity of that TV" already covers it.

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `b4295f0`, Integration API 0.20.1,
model `uc_api` 0.24.0): `available_entities` with a `remote` entity and its options
`simple_commands`, `button_mapping` and `user_interface`; `entity_command` with `on`, `off`,
`toggle`, `send_cmd` and `send_cmd_sequence` and their parameters `command`, `sequence`,
`repeat`, `delay`, `hold`; `entity_change` with `state`. Results 200, 400, 409 and 503 as the
media-player entity uses them; the SDK's 408 for a command that waited too long. Press-and-hold:
the feature `stop_send`, `send_cmd` with `press: true` and `stop_send` without parameters, which
core 0.88.2 forwards to an entity with that feature (allowed since core 0.63) and UI 0.89.0 sends
from the remote screen and page buttons; received through the SDK's `Hold` and `Release` of
integration-rust-sdk#170 (core-api draft `feat/remote-press-and-hold`).

**Stored data and upgrades.** Nothing new is stored: no option, no member in the stored TV. The
identifier is new: the Python driver never offered a remote entity (`src/driver.py:223`, `:242`,
`:330` on `main` have it commented out; PR 90 was never merged), so no Remote holds one. After an
upgrade every TV offers one more entity; nothing is configured on the Remote until the user adds
it. The identifiers of the media-player and voice-assistant entities do not change. A downgrade to
the Python driver leaves a configured remote entity unavailable on the Remote.

**New dependencies.** None.

**Code.**
- `crates/intg-androidtv/src/device/`: a pure sequencer of the TV's commands (a "run" of key
  presses with times), driven by the device task of M3a; a new `Command::Run` variant; a waiting
  command whose answer is no longer awaited is dropped.
- `crates/intg-androidtv/src/entities/`: the remote entity, its definition, its handler and its
  state; it uses M3c's command resolution and power and volume execution.
- `crates/atv-probe/`: the `--hold` option of `key`.
- `docs/specs/rust-migration/PLAN.md`: row M3d, out-of-scope line, decision date.

**Dependencies between changes.** SDK #170 and an SDK pin that contains it, for press-and-hold
only. M3a (#220, device task, `DeviceCommands`, hooks) and M3c
(`media-player`, not yet planned: profiles, the command resolution, power and volume, the
reducer) come first. M4 needs nothing from this change. M5 does not map the voice button here.
M6b's Google Cast volume reaches remote commands through M3c's shared path.
