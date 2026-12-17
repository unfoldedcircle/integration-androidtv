# Tasks

**Prerequisite of the implementation: integration-rust-sdk#170 is in the SDK** (`Hold`, `Release`
and the typed stop of a remote entity; decided by the maintainers on 2026-12-17, design D9).
Phase 1 does not need it and can be done at once. Phases 2–5 need **M3a merged** (phase 2, 3),
**M3c merged** (phase 4: its resolution and planning of a command, design D4) and **M3b's record**
(phase 5); they need no SDK change and may be prepared before #170. Phase 6 needs **the SDK pin
bumped to a revision with #170** and phases 3–5. Phase 7 (device checks) needs 1 for its first
checks and 6 for the rest. Phase 8 comes last.

File ownership, so parallel worktrees do not collide: phase 1 owns `crates/atv-probe/`; phase 2
owns `crates/intg-androidtv/src/device/sequencer.rs`, the new variants in `src/device/commands.rs`
and `tests/sequencer_has_no_io.rs`; phase 3 owns `src/device/task.rs` and the new cases in
`tests/device_task.rs`; phase 4 owns `src/entities/remote/plan.rs`; phase 5 owns the member in M3b's
`src/store/record.rs` and its tests; phase 6 owns the SDK pin in the workspace `Cargo.toml`, the
rest of `src/entities/remote/`, its registration in M3c's hooks and `tests/remote_entity.rs`. Paths
are relative to `crates/intg-androidtv/` unless stated.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo test --locked` and `cargo deny check licenses sources` passing.

## 0. Start

- [x] 0.1 Record the maintainers' decisions on the plan (2026-12-17) in the pull request and set ADR 0009 to "Accepted" in `docs/adr/0009-…md` and `docs/adr/README.md`; verified in this plan's pull request.
- [x] 0.2 Before phase 6: confirm that #170 is released in the SDK and name the revision in `design.md` D9; verify the revision is in the design.

## 1. `atv-probe key --hold`

- [ ] 1.1 Add `--hold <ms>` (1 to 10 000) to `atv-probe key` in `crates/atv-probe/src/main.rs` and `src/commands.rs` (design D12): `START_LONG`, the wait, `END_LONG`, the two times printed; `--long` becomes `--hold 800`; `--hold` and `--long` together are refused by the argument parser; verify with a test against `fake-tv` that the TV receives `START_LONG` and `END_LONG` of the key about the given time apart, and that `--hold 0` and `--hold 10001` are refused.
- [ ] 1.2 Bump `atv-probe` to 0.4.0, document `--hold` and a check for the after-run and #98 in `crates/atv-probe/README.md` (hold `MEDIA_FAST_FORWARD` in YouTube for 1, 3 and 6 s; hold `VOLUME_DOWN` and note how long the volume keeps falling after the end), and add the `CHANGELOG.md` entry under "Unreleased"; verify `cargo run -p atv-probe -- key --help` shows the option.

## 2. The sequencer (pure)

M3c (`media-player`, design D7) builds the core of the sequencer before this change: `Command::Run`,
`Run` (through `Run::new`), `Step::{Send, Wait, Check}`, `AnswerWhen::Done`, one active run in
arrival order with at most 8 waiting, `submit`, `sent`, `tick`, `abandoned`, `connection_ended`,
the held key of a `LONG` or `BEGIN` and its `release()`, with their table and property tests and the
import test in `tests/machine_has_no_io.rs`. The tasks of this phase add what M3c's design D7 lists
under "What M3d adds"; a check M3c's tests already cover is not repeated.

- [ ] 2.1 Add `Command::Run(Run)`, `Command::Hold(Run)` and `Command::Release(EntityId)` with `Run`, `Step`, `AnswerWhen` and `SameKey` to `src/device/commands.rs` (design D6, D7); verify `cargo doc --no-deps -p intg-androidtv` builds without warnings and the existing command tests pass unchanged.
- [ ] 2.2 Create `src/device/sequencer.rs` with the sequencer of design D7 (submit, hold, release, sent, tick, abandoned, connection ended, release at stop, deadline; one active run, at most 8 waiting); verify with table tests over events and times: arrival order; `Started` answered after the first step and `Done` after the last; a failed step ends the run and answers it if not answered; reset by an identical `send_cmd` keeps the pace and releases a held key first; another command waits behind a planned run; `release` during a hold sends `EndLong`; another command of the TV during a hold sends `EndLong` first; `release` before the hold's `StartLong` was sent drops it; `release` without a hold drops the rest of the entity's run and does nothing when nothing runs; nothing sent after `connection_ended`; an abandoned waiting run is never sent; the ninth waiting run is answered `Busy`.
- [ ] 2.3 Add property tests (`proptest`) of the sequencer over random runs, holds, releases, results and time steps: never two steps in flight; every `StartLong` followed by its `EndLong` or a connection end; every hold ended by its `release`, another command or a connection end; no step of a run after its connection ended; no key of a planned run held longer than 8 s plus one tick; `deadline()` never in the past after an event; add `tests/sequencer_has_no_io.rs` (no Tokio, no SDK); verify both pass.

## 3. The sequencer in the device task

M3c routes every command through the sequencer in the task and sends the release before a close
(its design D7, tasks 6.1 to 6.3). This phase adds the routing of `Hold` and `Release` and the
checks of holds and of commands of both entities.

- [ ] 3.1 Route every command of `src/device/task.rs` through the sequencer, its `Send` effects to the machine as `Command { id }`, its deadline into the task's `select!`; watch the replies of waiting runs and feed `abandoned`; in the executor of `Stop` for the session's generation, send the sequencer's release first, at most 1 s (design D7); verify the M3a test that every `Effect` is executed still passes and a new one that every sequencer effect is executed.
- [ ] 3.2 Add to `tests/device_task.rs`, with the scripted network and paused time: the steps of a run reach the session at the planned times; a media-player key sent during a remote run arrives after its last step, and during a hold after the hold's `END_LONG`; `enter_standby` during a hold sends `END_LONG` before the session is closed; removal and `stop()` during a hold do the same within the 2 s shutdown bound; a lost connection during a sequence sends nothing more, also after the reconnect; a waiting command whose reply was dropped is not sent.
- [ ] 3.3 Add to `tests/device_task.rs`, against `fake-tv` over TLS: a hold arrives as `START_LONG` then `END_LONG` of the same key; a release at stop arrives before the TV sees the connection close.

## 4. The planner (pure)

- [ ] 4.1 Create `src/entities/remote/plan.rs` (design D4, D6, D15): resolution in the order of the spec with M3c's resolution, including `<name>_LONG`; `hold` for one short press as start, wait, end, ignored for anything else; the TV's long-press duration for `LONG` actions and `_LONG` names; the 200 ms default pause and an explicit 0; the sequence repeated as a whole; `AnswerWhen::Started` for a `send_cmd` with `repeat` over 2, `Done` otherwise; the bounds 50 names, 100 presses, 8 s, each refused with "bad request" and a message naming the bound; verify with table tests: `CONTEXT_MENU` on the Chromecast profile is a long press of `DPAD_CENTER`; `CURSOR_ENTER_LONG` on the SHIELD profile is a long press of the duration; `CURSOR_UP`, `KEYCODE_F12`, `243`; `MAKE_COFFEE` in a sequence refuses the whole sequence; `HOME_LONG` with `hold: 3000` lasts the duration (800 ms and 1500 ms); `CURSOR_ENTER` with `hold: 2000` lasts 2 s whatever the duration; `VOLUME_DOWN` `repeat: 50` without a delay refused (9.8 s) and with `delay: 100` accepted (4.9 s); 30 names with `repeat: 4` refused; 51 names refused, 50 accepted; `repeat: 3` is `Started`, `repeat: 2` and a sequence are `Done`.

## 5. The long-press duration in the stored TV

- [ ] 5.1 Add the member `long_press_ms` to M3b's record (design D15): default 800, a value outside 500–3000 read as 800 in the own file, a backup and a restore, 800 for a TV imported from the Python driver, reported by `Tv::changed` under `entities`; verify with unit tests: a record without the member reads 800; 1500 is kept through a write, a backup and a restore; 4000 and 100 read as 800; an older record with an unknown member keeps it next to the new one.
- [ ] 5.2 Pass the duration to M3c's planning of `LONG` actions (design D4 item 6) if M3c does not take it from the record already; verify with an M3c test that a media-player command mapped to `LONG` lasts 1500 ms for a TV with 1500.
- [ ] 5.3 Ask M4 (or, if M4 is merged, add to its expert page) the field "long-press duration", 500–3000 ms, refused out of range on the same page (`driver-setup` delta); verify the field and its refusal with M4's `SetupScript` test, or record the hand-over in M4's plan.

## 6. The remote entity (needs SDK #170)

- [ ] 6.1 Bump the SDK pin to a revision with #170; verify `cargo build --locked` and the existing tests pass, and record the revision and the SDK's changelog entry in `design.md`.
- [ ] 6.2 Create `src/entities/remote/mod.rs` and `ui.rs` (design D1, D3, D5, D10, D11): identifier `remote.<id>`, the name with the catalog text for "Remote" (English until M4's catalog exists), features `send_cmd`, `on_off`, `toggle`, the opt-in to press-and-hold (the entity advertises `stop_send`), the simple commands, the button mapping and the two pages; register it in M3c's hooks for `added`, `updated` and `removed`; verify with unit tests that the SDK accepts the entity for every profile in `config/profiles/` and for the built-in default, that the simple commands of the SHIELD profile include `CURSOR_UP`, `DIGIT_5`, `CURSOR_ENTER_LONG`, `APPS`, `APP_SWITCHER` and not `ON`, that `HOME` and `DPAD_MIDDLE` long map to `HOME_LONG` and `CURSOR_ENTER_LONG`, and that the pages contain no item with a word.
- [ ] 6.3 Add the handler: `on`, `off`, `toggle` through M3c's power execution; `Send` and `SendSequence` planned (phase 4) and sent as one `Command::Run`; `Hold` planned like a `send_cmd` with a hold and sent as `Command::Hold`; `Release` of any reason and the typed stop as `Command::Release`, the reason logged at `debug`; errors mapped as M3a's D9 (`NotConnected`, `Busy`, `Stopped` → 503, `NeedsPairing` → 409, bad request → 400); verify with unit tests of the mapping of every `CommandError` and every `ReleaseReason`.
- [ ] 6.4 Add the state of the remote entity from the media-player state (design D3), sent only on a change of the mapped value; verify with a reducer test: `PLAYING` → `STANDBY` sends nothing, `OFF` and `UNAVAILABLE` pass through.
- [ ] 6.5 Add `tests/remote_entity.rs` with the Remote simulator, `fake-tv` and paused time where it waits: `available_entities` holds `remote.<id>` with its options and the feature `stop_send` next to the media-player entity; `send_cmd` `CURSOR_UP` 200 and the key at the TV; `send_cmd` `CURSOR_ENTER` with `hold: 1000` arrives as start and end one second apart; `send_cmd_sequence` with an unknown name 400 and nothing at the TV; `send_cmd` `CURSOR_DOWN` `repeat: 10` answered before the second press; a repeated `VOLUME_DOWN` with `repeat: 4` sent five times 100 ms apart ends no later than 0.8 s after the last, and `stop_send` after the third ends it at once; `send_cmd` with `press: true` and five keep-alives 150 ms apart give one `START_LONG`, `stop_send` without parameters one `END_LONG`; 300 ms without a keep-alive, a closed simulator and `enter_standby` each give one `END_LONG`; `cursor_up` to the media-player entity during a hold arrives after the `END_LONG`; a hold of `HOME_LONG` is one long press of the TV's duration; `stop_send` with nothing running is 200; 503 while connecting (and its release sends nothing), 409 while marked; the state follows the media-player entity through on, off and unavailable.

## 7. Device checks

Run by a maintainer, each with the TV's Android TV / Google TV version and the Remote's firmware
noted in the pull request, the log at `debug` level. 7.1 and 7.2 run with `atv-probe` 0.4.0 and
need no driver; the rest run on the first pre-release with phase 6.

- [ ] 7.1 With `atv-probe key --hold` on **NVIDIA SHIELD**, **onn** and **Chromecast with Google TV**: `DPAD_CENTER` held 1 s opens the long-press menu of a tile; `VOLUME_DOWN` held 1, 3 and 6 s (with and without an AVR over HDMI-CEC): record how long the volume keeps falling after the end (the after-run of PR 90).
- [ ] 7.2 With `atv-probe key --hold` in YouTube on the same three devices, and on a **Philips/TPV TV** through a community tester if one volunteers: `MEDIA_FAST_FORWARD` held 1, 3 and 6 s; record whether the seek speeds up (#98). Not claimed if no Philips TV is tested.
- [ ] 7.3 On **Remote 3** and **Remote Two** with the three devices: add the remote entity, check the proposed button mapping (the Remote ignores the buttons it does not have, colours on Remote 3 and `STOP`, `RECORD`, `MENU` on Remote Two) and both pages (icons shown, no missing icon, digits in keypad order).
- [ ] 7.4 Hold a physical volume button mapped to the remote entity for 2 s, on the remote screen and on the activity screen, with and without an AVR over HDMI-CEC, on SHIELD: the volume stops changing within a second of letting go (the show stopper of PR 90); note what the Remote sends and how often (log).
- [ ] 7.5 The default long presses: `HOME` and `DPAD_MIDDLE` long on each device do what the TV's own remote does when held, with the default long-press duration.
- [ ] 7.6 Put the Remote into standby while a page button with `hold: 5000` runs: the TV's long press ends (no key stuck after the wake), on SHIELD and Chromecast.
- [ ] 7.7 A macro of the Remote with `send_cmd` `VOLUME_DOWN` `repeat: 10` followed by `HOME`: all ten steps, then home; a `send_cmd_sequence` of digits to change a channel on a TV with a tuner if available.
- [ ] 7.8 Choose the default pause: record whether 200 ms between repetitions is too fast for an HDMI-CEC volume chain or too slow for cursor moves; a change of the value is fed back into the spec and the design.
- [ ] 7.9 On **Remote 3** with **NVIDIA SHIELD** and **Chromecast with Google TV**: hold `DPAD_DOWN` and `DPAD_MIDDLE` on the **remote screen** for 3 s: one long press at the TV (log: one `START_LONG`, one `END_LONG`), the list scrolls as with the TV's own remote and stops at the release; hold `FAST_FORWARD` there in YouTube for 3 and 10 s and record whether the seek speeds up (#98); unplug the Remote's Wi-Fi during a hold and check the hold ends (keep-alive).
- [ ] 7.10 The same holds on the **activity screen** (repeat mode, no `press`): the log shows repeated `send_cmd` with `repeat: 4` and a `stop_send` at the release; the scrolling or the seek stops at the release.
- [ ] 7.11 The long-press duration on a **Google TV Streamer** if one is available (#165), else on **Chromecast with Google TV**: a long press of OK (`DPAD_MIDDLE` long, `CURSOR_ENTER_LONG`) opens the context menu of a tile with the default 800 ms; if not, raise the duration in the expert setup in steps of 200 ms until it does and record the value; check that the value is used at once and kept after a restart of the driver.

## 8. Records

- [ ] 8.1 `CHANGELOG.md`: an entry under "Unreleased", "Added": the Rust preview offers a remote entity per TV with the TV's keys as simple commands, a default button mapping and pages, repeat and delay, and holds as a native long press; credit PR 90 (albaintor) for the first remote entity; verify the entry follows Keep a Changelog.
- [ ] 8.2 `README.md`, `docs/command_mapping.md` and `docs/settings.md`: the remote entity, its command names (upper-case media-player names, `_LONG` names, profile commands, `KEYCODE_…`, numbers), hold, repeat and delay, the long-press duration, the bounds and that a long sequence belongs in a macro of the Remote; verify the links resolve.
- [ ] 8.3 Align `design.md` D9 with the names #170 released (types and variants) and record the maintainers' answer about texts per language for page names (design D11); verify `design.md` holds both.
- [ ] 8.4 Feed every deviation found while implementing, and the results of phase 7 (the after-run, #98, the pause, the holds), back into `design.md` and, where behaviour changed, into the spec delta, in the same pull request; verify `npx @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive` passes.

## Workflow follow-up

- Merge the implementation pull request after review; phase 7 may complete in a later pull
  request of a pre-release and is recorded there if so.
- Archive the change (`openspec archive remote-entity`) in its own pull request after that merge,
  naming the implementation pull request.
- If 7.1 confirms the after-run on a device, plan the follow-up of design "Open Questions".
