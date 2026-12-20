# Tasks

Dependencies: phase 1 first; phases 2 to 4 then in any order; phase 5 records what they built;
phase 6 comes last. One pull request.

Every phase that changes code ends with `cargo fmt --all -- --check`, `cargo clippy --locked
--all-targets -- -D warnings` and `cargo test --locked` passing.

## 1. The SDK pin and the test client

- [x] 1.1 Set `ucr-integration` and `ucr-integration-testing` in the workspace `Cargo.toml` to `rev = "c2158c2feb392fba31bab51d3c9fc446db17302e"` and let Cargo re-lock minimally (design CSA, no `cargo update`). Verify that `git diff Cargo.lock` changes only the two `source` lines of the SDK crates, that the workspace builds and the suite passes, and that `cargo deny --locked check licenses sources bans` passes.
- [x] 1.2 Rename `RemoteSimulator` to `TestRemote`, `RemoteSimulatorBuilder` to `TestRemoteBuilder` and `SimulatorError` to `TestRemoteError` in every test and doc comment (design D5). Verify `grep -rn "RemoteSimulator\|SimulatorError" crates` finds nothing and clippy with `-D warnings` passes.
- [x] 1.3 Regenerate the licence list with `cargo about generate --locked --target aarch64-unknown-linux-musl -m crates/intg-androidtv/Cargo.toml -o THIRD-PARTY-LICENSES.md about.hbs`. Verify `git diff --exit-code -- THIRD-PARTY-LICENSES.md` passes; if not, commit the regenerated file and say why in the pull request.

## 2. #108: a key press that wakes the Remote

- [x] 2.1 Keep the SDK's `connect_wait` default and say so with a comment at the builder in `src/main.rs` (design D1). Verify by reading the diff: the builder does not call `connect_wait`.
- [x] 2.2 In `tests/device_task.rs`, with the SDK's test client in standby (design D1, `connection-lifecycle` "A key press that wakes the Remote reaches the TV"): the simulated TV over TLS ready 800 ms after its start, a key press in standby answered 200 after at least 800 ms and the key at the TV; a scripted TV that hangs after the wake, 503 after the 1.5 s and no key later; a scripted TV that refuses, 503 before the 1.5 s. Verify with `cargo test --locked -p intg-androidtv --test device_task`, and once with `connect_wait(Duration::ZERO)` in the test driver (not committed) that the first two fail.

## 3. Voice waits 1.5 s

- [x] 3.1 Set `CONNECT_LIMIT` in `src/entities/voice/mod.rs` to 1.5 s, with a comment that it matches the SDK's wait, which does not cover a voice start (design D2). Verify `tests/voice.rs` "without a connection" answers SERVICE_UNAVAILABLE after 1.5 s (bounds from `CONNECT_LIMIT`) and "a connection that is being made" (800 ms) still starts the session.

## 4. `pair_shield` for SHIELDs only

- [x] 4.1 Implement `DeviceSetup::action_applies` in `src/setup/mod.rs`: `pair_shield` applies to a TV that `is_shield`, every other action to every TV; `menu_actions` returns both actions always (design D3). Verify in `tests/setup_shield.rs`: the menu offers the action only with a SHIELD configured; with two SHIELDs and another TV the device page lists the two SHIELDs; with one SHIELD and another TV the action pairs the SHIELD without a device page and leaves the other TV unchanged; `action_applies` directly; the driver's action given another TV still ends with `error.not_shield`; the marked SHIELD is preselected among two SHIELDs.

## 5. The plans and the records

- [x] 5.1 Amend `openspec/changes/device-connection/design.md` in place: D-CL-1 in "What the SDK does not provide" says that the SDK holds the command since `c2158c2` (#192) and the spec scenario of this change. Verify by reading the diff: no line says D-CL-1 is "answered 503 by the spec".
- [x] 5.2 Amend `openspec/changes/voice-assistant/` in place (design D2): proposal, design D6 with the maintainers' decision of 2026-12-19 and every row that names the 3 s of the connection wait, the spec delta lines of the wait, task 6.2; and `docs/settings.md`. Verify `grep -rn "3 s\b\|3 seconds" openspec/changes/voice-assistant docs/settings.md` finds only the audio of the spec's scenario "for 3 seconds" and what is not the connection wait.
- [x] 5.3 Amend `openspec/changes/shield-apps/` in place (design D3): D8, "What the SDK does not provide" (#194 adopted), the risk line, the Open Questions, traceability, the spec scenario "Not a SHIELD" of `driver-setup` and the requirement's text. Verify by reading the diff.
- [x] 5.4 Rename the test client in `openspec/config.yaml`, ADR 0003 (with an `Amended` row), `docs/specs/rust-migration/PLAN.md` and `shield-apps`' design (design D5).
- [x] 5.5 `CHANGELOG.md` under `## Unreleased`: #108 fixed through the SDK, voice waits 1.5 s, "Pair the apps of a SHIELD" lists only SHIELDs, the SDK update. `docs/specs/rust-migration/PLAN.md` §10: this change.

## 6. Verification

- [x] 6.1 Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` three times, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`, `python3 tools/parent-version.py`, `python3 tools/openspec-version.py`, the licence list check of 1.3 and `npx --yes @fission-ai/openspec@2.4.1 validate --changes --strict --no-interactive`. Verify all pass and report any failure verbatim.

## Device checks

Run by a maintainer on the first pre-release that contains this change, on a TV with Android TV or
Google TV, with the Remote's firmware noted in the pull request; the log at `debug`.

- [x] 7.1 #108: a Remote in standby whose TV was connected; a key press (for example a D-pad key on an activity page) wakes the Remote; the key reaches the TV without a second press, and the log shows the attempt after the wake and the key after the connection.
  Result (2026-12-20, the maintainers): a key press that wakes the Remote reaches the TV. On a SHIELD TV 2019 (P3430), Android 11, SHIELD software 9.2.2 (33.2.0.382), the key of a quick test did not reach the TV and no error was shown, probably because its wake-up takes longer than the 1.5 s; accepted (Risks).
- [ ] 7.2 A TV switched off at the mains, the Remote in standby: a key press that wakes the Remote is answered without a hang on the Remote (within about 2 s), and nothing reaches the TV once it is back.
  Open at the archive (2026-12-20): carried over to the open tasks of `docs/specs/rust-migration/PLAN.md` §10.

## Workflow follow-up

- Archive the change after the implementing pull request has merged, naming that pull request.
  Done on 2026-12-20, after #279 (and #280, which builds on it) merged.
- Close androidtv #108 after the device check 7.1 (the maintainers).
