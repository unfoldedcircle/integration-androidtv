# Traceability

Evidence for the requirements this change adds. The Python driver is `main` at `7a498bb`;
PR 90 is at `ba37423`; the SDK is `integration-rust-sdk` at `b4295f0`; the API draft is core-api
branch `feat/remote-press-and-hold` (last commit 2025-09-04); the press-and-hold interface is
integration-rust-sdk#170 and its comments (core 0.88.2, UI 0.89.0; a typed stop for a `stop_send`
without a hold). Rows marked **SDK #170** use its interface; #170 is a prerequisite of the
implementation (decided 2026-12-17, design D9). Both Apple TV integrations are
reference only (MPL-2.0; see `design.md`, Current State Analysis).

## remote-entity

| Requirement | Evidence | Disposition |
|---|---|---|
| Every configured TV has one remote entity | Maintainer requirement 2026-12-17; prepared in Python `src/driver.py:223`, `:242`, `:330` (commented out) and `src/config.py:23-28` (`remote.<id>`); PR 90 `src/remote.py`; Apple TV `remote.py:129` (`<name> Remote`); voice-assistant naming in `voice-assistant` | New in the Rust driver (design D1, D2) |
| The remote entity can switch the TV | PR 90 (`on_off`, power through the media player's path); Apple TV (`on_off`, `toggle`); `power-and-volume` | New (design D3) |
| The state of the remote entity follows the TV | PR 90 `REMOTE_STATE_MAPPING`; Apple TV `state_from_media_player_state`; `voice-assistant` "The state follows the TV" | New (design D3) |
| The remote entity offers the keys of the TV as simple commands | PR 90 (profile simple commands only); core-api `entity_remote.md` "Command name patterns"; profiles in `config/profiles/` | New (design D5) |
| A remote command does what the media-player command does | PR 90 `send_media_player_command`; Apple TV `remote.py:228` and the Rust rewrite's "Commands use the media player mapping"; `command-mapping` resolution order; D-CM-4 (case of names) | New; one resolution with M3c (design D4) |
| A command is checked before anything is sent | `command-mapping` "An unknown command is rejected"; PR 90 sent the valid names of a sequence and reported the invalid one afterwards | New (design D6) |
| Repetitions and sequences keep a pause | core-api `entity_remote.md` (`delay` default "driver-specific"); SDK `RemoteCommand` (`A B A B`); PR 90 review problem 1 (back-to-back presses) | New (design D6) |
| A held command is a native long press | #91, #23; PR 90 review (`START_LONG`/`END_LONG`); protocol `RemoteDirection`; D-CM-5a (deferred in the baseline, taken up here for `hold`) | New (design D8) |
| A remote command is bounded | SDK limits (repeat 100, 10 s); SDK `entity-commands` "Commands have a deadline"; maintainer in PR 90 ("for shorter sequences … anything else requires a macro") | New (design D6) |
| A long repetition is answered when it has started | The Integration API's repeat mode (core-api `entity_remote.md`, "Repeat Mode": "acknowledge the `send_cmd` request quickly when it contains a `repeat_count > 2`"); SDK #21, #95; PR 90's 4.5 s background continuation | The API's rule (design D6) |
| The commands of a TV are sent in the order they arrive | SDK `device-lifecycle` "Commands of a device run in order"; activities send the next step on the answer | New (design D7, ADR 0009) |
| The same command again replaces what is left of it | The Integration API's repeat mode ("The repeat count should automatically be reset in the integration driver if a new `send_cmd` request for the same `command` is received"); PR 90 review problem 1 (volume after-run of about 6 s); Apple TV `repeat == 4` hack (`remote.py:218`) | New (design D7) |
| A started long press is always ended | API draft (mandatory stop conditions); PR 90 review (`@retry` on the release); ADR 0003 (the task owns the session) | New (design D7, ADR 0009) |
| A remote command does not outlive the connection | `command-mapping` "The result of a command tells whether it was sent" (nothing is stored to be sent later) | New (design D7) |
| The remote entity proposes a button mapping | PR 90 `src/const.py` `REMOTE_BUTTONS_MAPPING`; Apple TV `remote.py:27-46`; SDK `PhysicalButton` | New (design D10) |
| The remote entity proposes pages without words | PR 90 `REMOTE_UI_PAGES` (digits; invalid `remote.send` command); `driver-runtime` (texts in every language); SDK `entity/ui.rs:250` (one text) | New (design D11) |
| A held button holds the key on the TV | #91, #98, #23; core 0.88.2 and UI 0.89.0 (`press: true` from the remote screen and page buttons; comment on integration-rust-sdk#170); SDK #170 `Hold` | **SDK #170**; new (design D9) |
| A hold ends when nobody keeps it | API draft (mandatory stop conditions: `stop_send`, WebSocket closed, standby, 300 ms); SDK #170 `Release` reasons; ADR 0009 item 3 (another command of the TV) | **SDK #170**; new (design D7, D9) |
| A held command that is not one key is sent once | Profile actions of `command-mapping` "Key press actions"; design D8 | **SDK #170**; new (design D9) |
| A release stops a repeated command | UI 0.89.0 sends `stop_send` without parameters at every release, also from the activity screen; comment on #170 (consequence 1, 2) | **SDK #170** (its second comment: a typed stop); the API's repeat mode ("Stop an active `send_cmd` that is using the repeat or press options"); new (design D7, D9) |
| A long press the driver times lasts the long-press duration of the TV | #165 (OK long press not recognised on a Google TV Streamer); Python `LONG_PRESS_DELAY` 0.8 s (`src/tv.py:74`, `:950`); maintainer decision 2026-12-17 | New (design D15) |

## command-mapping

| Requirement | Evidence | Disposition |
|---|---|---|
| Key press actions (MODIFIED) | Python `LONG_PRESS_DELAY` 0.8 s (`src/tv.py:74`, `:950`); #165 | `LONG` lasts the TV's long-press duration, default 0.8 s (design D15) |

## driver-setup

| Requirement | Evidence | Disposition |
|---|---|---|
| A TV has options in the advanced setup (MODIFIED) | The new field of design D15 | Scenario lists the field |
| The long-press duration of a TV is set in the advanced setup (ADDED) | #165; maintainer decision 2026-12-17 (expert option); Android's default long-press timeout 500 ms and "touch & hold delay" up to 1.5 s for the range | New (design D15); page and texts in M4 |

## device-configuration

| Requirement | Evidence | Disposition |
|---|---|---|
| What is stored for a TV (MODIFIED) | M3b's record rules (members only added, unknown kept, backups carry them; `device-store` design D3) | One member added (design D15) |
