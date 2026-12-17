# Tasks

Dependencies: phase 1 can start at once. Phase 2 needs **M3a merged** (`Command`, the device
task). Phase 3 needs 2. Phase 4 needs **M3c's resolution and planning of a command** (design D4,
items 1–3) and phase 2's `Run` types. Phase 5 needs 3, 4 and **M3c's entity hooks and reducer**
(design D4, items 4–5). Phase 6 (press-and-hold) needs 5 **and integration-rust-sdk#170 released,
with the SDK pin bumped to it**; if #170 is not available when phase 5 is done, phase 6 and the
requirements marked "Needs SDK #170" in `traceability.md` move to a follow-up change (design D9)
and M3d ships the old repeat mode. Phase 7 (device checks) needs 1 for its first checks and 5 (and
6, for 7.9 and 7.10) for the rest. Phase 8 comes last.

File ownership, so parallel worktrees do not collide: phase 1 owns `crates/atv-probe/`; phase 2
owns `crates/intg-androidtv/src/device/sequencer.rs`, the `Run` types in `src/device/commands.rs`
and `tests/sequencer_has_no_io.rs`; phase 3 owns `src/device/task.rs` and the new cases in
`tests/device_task.rs`; phase 4 owns `src/entities/remote/plan.rs`; phase 5 owns the rest of
`src/entities/remote/`, its registration in M3c's hooks and `tests/remote_entity.rs`; phase 6
owns the SDK pin in the workspace `Cargo.toml`, `tests/remote_hold.rs` and the hold parts of the
files of phases 2, 3 and 5, after those phases are merged. Paths are
relative to `crates/intg-androidtv/` unless stated.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo test --locked` and `cargo deny check licenses sources` passing.

## 0. Start

- [ ] 0.1 Record in the pull request the maintainers' approval of the plan (2026-12-17) and whether SDK #170 is released; set ADR 0009's status to "Accepted" in `docs/adr/0009-…md` and `docs/adr/README.md` before phase 2 starts; verify both files show the status.

## 1. `atv-probe key --hold`

- [ ] 1.1 Add `--hold <ms>` (1 to 10 000) to `atv-probe key` in `crates/atv-probe/src/main.rs` and `src/commands.rs` (design D12): `START_LONG`, the wait, `END_LONG`, the two times printed; `--long` becomes `--hold 800`; `--hold` and `--long` together are refused by the argument parser; verify with a test against `fake-tv` that the TV receives `START_LONG` and `END_LONG` of the key about the given time apart, and that `--hold 0` and `--hold 10001` are refused.
- [ ] 1.2 Bump `atv-probe` to 0.4.0, document `--hold` and a check for the after-run and #98 in `crates/atv-probe/README.md` (hold `MEDIA_FAST_FORWARD` in YouTube for 1, 3 and 6 s; hold `VOLUME_DOWN` and note how long the volume keeps falling after the end), and add the `CHANGELOG.md` entry under "Unreleased"; verify `cargo run -p atv-probe -- key --help` shows the option.

## 2. The sequencer (pure)

- [ ] 2.1 Add `Command::Run(Run)` with `Run`, `Step`, `AnswerWhen` and `SameKey` to `src/device/commands.rs` (design D6, D7); verify `cargo doc --no-deps -p intg-androidtv` builds without warnings and the existing command tests pass unchanged.
- [ ] 2.2 Create `src/device/sequencer.rs` with the sequencer of design D7 (submit, sent, tick, abandoned, connection ended, release, deadline; one active run, at most 8 waiting); verify with table tests over events and times: arrival order; `Started` answered after the first step and `Done` after the last; a failed step ends the run and answers it if not answered; replacement by an identical `send_cmd` keeps the pace and releases a held key first; another command waits; nothing sent after `connection_ended`; an abandoned waiting run is never sent; the ninth waiting run is answered `Busy`.
- [ ] 2.3 Add property tests (`proptest`) of the sequencer over random runs, results and time steps: never two steps in flight; every `StartLong` followed by its `EndLong` or a connection end; no step of a run after its connection ended; no key held longer than 8 s plus one tick; `deadline()` never in the past after an event; add `tests/sequencer_has_no_io.rs` (no Tokio, no SDK); verify both pass.

## 3. The sequencer in the device task

- [ ] 3.1 Route every command of `src/device/task.rs` through the sequencer, its `Send` effects to the machine as `Command { id }`, its deadline into the task's `select!`; watch the replies of waiting runs and feed `abandoned`; in the executor of `Stop` for the session's generation, send the sequencer's release first, at most 1 s (design D7); verify the M3a test that every `Effect` is executed still passes and a new one that every sequencer effect is executed.
- [ ] 3.2 Add to `tests/device_task.rs`, with the scripted network and paused time: the steps of a run reach the session at the planned times; a media-player key sent during a remote run arrives after its last step; `enter_standby` during a 5 s hold sends `END_LONG` before the session is closed; removal and `stop()` during a hold do the same within the 2 s shutdown bound; a lost connection during a sequence sends nothing more, also after the reconnect; a waiting command whose reply was dropped is not sent.
- [ ] 3.3 Add to `tests/device_task.rs`, against `fake-tv` over TLS: a hold arrives as `START_LONG` then `END_LONG` of the same key; a release at stop arrives before the TV sees the connection close.

## 4. The planner (pure)

- [ ] 4.1 Create `src/entities/remote/plan.rs` (design D4, D6): resolution in the order of the spec with M3c's resolution; `hold` for one short press as start, wait, end, ignored for anything else; the 200 ms default pause and an explicit 0; the sequence repeated as a whole; the bounds 50 names, 100 presses, 8 s, each refused with "bad request" and a message naming the bound; verify with table tests: `CONTEXT_MENU` on the Chromecast profile is a long press of `DPAD_CENTER`; `CURSOR_UP`, `KEYCODE_F12`, `243`; `MAKE_COFFEE` in a sequence refuses the whole sequence; `HOME_LONG` with `hold: 3000` is 0.8 s; `VOLUME_DOWN` `repeat: 50` without a delay refused (9.8 s) and with `delay: 100` accepted (4.9 s); 30 names with `repeat: 4` refused; 51 names refused, 50 accepted.

## 5. The remote entity

- [ ] 5.1 Create `src/entities/remote/mod.rs` and `ui.rs` (design D1, D3, D5, D10, D11): identifier `remote.<id>`, the name with the catalog text for "Remote" (English until M4's catalog exists), features `send_cmd`, `on_off`, `toggle`, the simple commands, the button mapping and the two pages; register it in M3c's hooks for `added`, `updated` and `removed`; verify with unit tests that the SDK accepts the entity for every profile in `config/profiles/` and for the built-in default, that the simple commands of the SHIELD profile include `CURSOR_UP`, `DIGIT_5`, `APPS`, `APP_SWITCHER` and not `ON`, and that the pages contain no item with a word.
- [ ] 5.2 Add the handler: `on`, `off`, `toggle` through M3c's power execution; `Send` and `SendSequence` planned (phase 4) and sent as one `Command::Run` with `AnswerWhen::Started` and, for `Send`, its `SameKey`; errors mapped as M3a's D9 (`NotConnected`, `Busy`, `Stopped` → 503, `NeedsPairing` → 409, bad request → 400); verify with unit tests of the mapping of every `CommandError`.
- [ ] 5.3 Add the state of the remote entity from the media-player state (design D3), sent only on a change of the mapped value; verify with a reducer test: `PLAYING` → `STANDBY` sends nothing, `OFF` and `UNAVAILABLE` pass through.
- [ ] 5.4 Add `tests/remote_entity.rs` with the Remote simulator, `fake-tv` and paused time where it waits: `available_entities` holds `remote.<id>` with its options next to the media-player entity; `send_cmd` `CURSOR_UP` 200 and the key at the TV; a held `CURSOR_ENTER` arrives as start and end one second apart; `send_cmd_sequence` with an unknown name 400 and nothing at the TV; a repeated `VOLUME_DOWN` with `repeat: 4` sent five times 100 ms apart ends no later than 0.8 s after the last; 503 while connecting, 409 while marked; `stop_send` 501 (before phase 6); standby during a hold releases the key; the state follows the media-player entity through on, off and unavailable.

## 6. Press-and-hold on the SDK's `Hold` and `Release` (needs SDK #170)

- [ ] 6.1 Bump the SDK pin to a revision with #170; verify `cargo build --locked` and the existing tests pass, and record the revision and the SDK's changelog entry in `design.md`.
- [ ] 6.2 Add `hold` and `release(entity)` to the sequencer and `Command::Hold`, `Command::Release` to `src/device/commands.rs` (design D7, D9); verify with table tests: a hold answered at its `StartLong`, ended by `release`; another command of the TV during a hold sends `EndLong` first; a `release` before the `StartLong` was sent drops it; a `release` with nothing held sends nothing; `release` while a `send_cmd` of the entity repeats drops the rest; and with property tests: every hold ended by `release`, another command or a connection end.
- [ ] 6.3 Opt the remote entity in to press-and-hold (it advertises `stop_send`); plan `Hold` like a `send_cmd` with a hold, `Release` of any reason as `Command::Release`, the reason logged at `debug`; verify in `tests/remote_hold.rs` with the Remote simulator, `fake-tv` and paused time: `send_cmd` with `press: true` and five keep-alives 150 ms apart give one `START_LONG`; `stop_send` without parameters gives one `END_LONG`; 300 ms without a keep-alive, a closed simulator and `enter_standby` each give one `END_LONG`; `cursor_up` to the media-player entity during a hold arrives after the `END_LONG`; a hold of `HOME_LONG` is one 0.8 s long press; `stop_send` with nothing held is 200; a hold while connecting is 503 and its release sends nothing.

## 7. Device checks

Run by a maintainer, each with the TV's Android TV / Google TV version and the Remote's firmware
noted in the pull request, the log at `debug` level. 7.1 and 7.2 run with `atv-probe` 0.4.0 and
need no driver; the rest run on the first pre-release with phase 5, 7.9 and 7.10 with phase 6.

- [ ] 7.1 With `atv-probe key --hold` on **NVIDIA SHIELD**, **onn** and **Chromecast with Google TV**: `DPAD_CENTER` held 1 s opens the long-press menu of a tile; `VOLUME_DOWN` held 1, 3 and 6 s (with and without an AVR over HDMI-CEC): record how long the volume keeps falling after the end (the after-run of PR 90).
- [ ] 7.2 With `atv-probe key --hold` in YouTube on the same three devices, and on a **Philips/TPV TV** through a community tester if one volunteers: `MEDIA_FAST_FORWARD` held 1, 3 and 6 s; record whether the seek speeds up (#98). Not claimed if no Philips TV is tested.
- [ ] 7.3 On **Remote 3** and **Remote Two** with the three devices: add the remote entity, check the proposed button mapping (the Remote ignores the buttons it does not have, colours on Remote 3 and `STOP`, `RECORD`, `MENU` on Remote Two) and both pages (icons shown, no missing icon, digits in keypad order).
- [ ] 7.4 Hold a physical volume button mapped to the remote entity for 2 s, with and without an AVR over HDMI-CEC, on SHIELD: the volume stops changing within a second of letting go (the show stopper of PR 90); note the `repeat` the Remote sends and how often (log).
- [ ] 7.5 The default long presses: `HOME` and `DPAD_MIDDLE` held on each device do what the TV's own remote does when held.
- [ ] 7.6 Put the Remote into standby while a page button with `hold: 5000` runs: the TV's long press ends (no key stuck after the wake), on SHIELD and Chromecast.
- [ ] 7.7 A macro of the Remote with `send_cmd` `VOLUME_DOWN` `repeat: 10` followed by `HOME`: all ten steps, then home; a `send_cmd_sequence` of digits to change a channel on a TV with a tuner if available.
- [ ] 7.8 Choose the default pause: record whether 200 ms between repetitions is too fast for an HDMI-CEC volume chain or too slow for cursor moves; a change of the value is fed back into the spec and the design.
- [ ] 7.9 With phase 6, on **Remote 3** with **NVIDIA SHIELD** and **Chromecast with Google TV**: hold `DPAD_DOWN` and `DPAD_MIDDLE` on the **remote screen** for 3 s: one long press at the TV (log: one `START_LONG`, one `END_LONG`), the list scrolls as with the TV's own remote and stops at the release; hold `FAST_FORWARD` there in YouTube for 3 and 10 s and record whether the seek speeds up (#98); unplug the Remote's Wi-Fi during a hold and check the hold ends (keep-alive).
- [ ] 7.10 The same holds on the **activity screen** (old repeat mode, no `press`): the log shows repeated `send_cmd` with `repeat: 4`; the scrolling or seek stops within 0.8 s of the release, or at once if `stop_send` reaches the driver (#170 question); record which.

## 8. Records

- [ ] 8.1 `CHANGELOG.md`: an entry under "Unreleased", "Added": the Rust preview offers a remote entity per TV with the TV's keys as simple commands, a default button mapping and pages, repeat and delay, and holds as a native long press; credit PR 90 (albaintor) for the first remote entity; verify the entry follows Keep a Changelog.
- [ ] 8.2 `README.md` and `docs/command_mapping.md`: the remote entity, its command names (upper-case media-player names, profile commands, `KEYCODE_…`, numbers), hold, repeat and delay, the bounds and that a long sequence belongs in a macro of the Remote; verify the links resolve.
- [ ] 8.3 Record in `design.md` the answer on integration-rust-sdk#170 about a `stop_send` without a `Hold` (design D9) and the maintainers' answer about texts per language for page names (design D11); if phase 6 moved to a follow-up change, name it in `design.md` and reduce the spec delta by the requirements marked "Needs SDK #170"; verify `design.md` holds the answers.
- [ ] 8.4 Feed every deviation found while implementing, and the results of phase 7 (the after-run, #98, the pause, the holds), back into `design.md` and, where behaviour changed, into the spec delta, in the same pull request; verify `npx @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive` passes.

## Workflow follow-up

- Merge the implementation pull request after review; phase 7 may complete in a later pull
  request of a pre-release and is recorded there if so.
- Archive the change (`openspec archive remote-entity`) in its own pull request after that merge,
  naming the implementation pull request.
- If 7.1 confirms the after-run on a device, plan the follow-up of design "Open Questions".
- If phase 6 moved out, plan the follow-up change for press-and-hold once #170 is released.
