# Traceability

Evidence for the requirements this change adds. The Python driver is `main` at `7a498bb`;
PR 90 is at `ba37423`; the SDK is `integration-rust-sdk` at `b4295f0`; the API draft is core-api
branch `feat/remote-press-and-hold` (last commit 2025-09-04); the press-and-hold interface is
integration-rust-sdk#170 and its comment (core 0.88.2, UI 0.89.0). Rows marked **Needs SDK #170**
move to a follow-up change if #170 is not available when M3d is implemented (design D9). Both Apple TV integrations are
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
| A remote command is answered when it has started | API draft ("acknowledge the `send_cmd` request quickly when it contains a `repeat_count > 2`"); PR 90's 4.5 s background continuation | New (design D7) |
| The commands of a TV are sent in the order they arrive | SDK `device-lifecycle` "Commands of a device run in order"; activities send the next step on the answer | New (design D7, ADR 0009) |
| The same command again replaces what is left of it | PR 90 review problem 1 (volume after-run of about 6 s); API draft ("the repeat count should automatically be reset …"); Apple TV `repeat == 4` hack (`remote.py:218`) | New (design D7) |
| A started long press is always ended | API draft (mandatory stop conditions); PR 90 review (`@retry` on the release); ADR 0003 (the task owns the session) | New (design D7, ADR 0009) |
| A remote command does not outlive the connection | `command-mapping` "The result of a command tells whether it was sent" (nothing is stored to be sent later) | New (design D7) |
| The remote entity proposes a button mapping | PR 90 `src/const.py` `REMOTE_BUTTONS_MAPPING`; Apple TV `remote.py:27-46`; SDK `PhysicalButton` | New (design D10) |
| The remote entity proposes pages without words | PR 90 `REMOTE_UI_PAGES` (digits; invalid `remote.send` command); `driver-runtime` (texts in every language); SDK `entity/ui.rs:250` (one text) | New (design D11) |
| A held button holds the key on the TV | #91, #98, #23; core 0.88.2 and UI 0.89.0 (`press: true` from the remote screen and page buttons; comment on integration-rust-sdk#170); SDK #170 `Hold` | **Needs SDK #170**; new (design D9) |
| A hold ends when nobody keeps it | API draft (mandatory stop conditions: `stop_send`, WebSocket closed, standby, 300 ms); SDK #170 `Release` reasons; ADR 0009 item 3 (another command of the TV) | **Needs SDK #170**; new (design D7, D9) |
| A held command that is not one key is sent once | Profile actions of `command-mapping` "Key press actions"; design D8 | **Needs SDK #170**; new (design D9) |
| A release stops a repeated command | UI 0.89.0 sends `stop_send` without parameters at every release, also from the activity screen; comment on #170 (consequence 1, 2) | **Needs SDK #170** and an answer on #170 that `stop_send` without a `Hold` reaches the driver (design D9); new |
