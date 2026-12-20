# Tasks

One pull request, after the SDK change `retry-policy-settings` is merged on the SDK's `main`.
Dependencies: phase 1 first. Phase 2 then; phases 3 and 4 need phase 2 and are file-disjoint, so
they can run in parallel worktrees (phase 4 also needs phase 1; phase 3 does not use the SDK
change, but the change is not built before it). Phase 5 records what they built; phase 6 comes
last. Group 7 is for the maintainers on devices.

Every phase that changes code ends with `cargo fmt --all -- --check`, `cargo clippy --locked
--all-targets -- -D warnings` and `cargo test --locked` passing.

## 1. The SDK pin (`Cargo.toml`, `Cargo.lock`)

- [x] 1.1 Set `ucr-integration` and `ucr-integration-testing` in the workspace `Cargo.toml` to the SDK revision that contains `retry-policy-settings`, one revision for both, and let Cargo re-lock minimally (no `cargo update`). Read the SDK's `CHANGELOG.md` and `git log 3c871f4..<rev>` and record in the pull request what else the revision brings and what the driver does about it, as `connect-wait` did; a breaking change other than `retry-policy-settings` stops the work and is reported. Check that the SDK still speaks the Integration API 0.20.1, or name the new version in the proposal. Verify that `git diff Cargo.lock` changes only the `source` lines of the SDK crates, the workspace builds, the suite passes, and `cargo deny --locked check licenses sources bans` passes.
- [x] 1.2 Compare `RetryPolicy` at the pin (`factor`, `with_backoff`, `with_factor`, `delay`, the 50 ms floor) with design "What the SDK does not provide" and D1. If its shape differs, amend D1 in place before phase 4 and say so in the pull request. Replace the name of the SDK change in the design's "What the SDK does not provide" with the links of its plan and implementation pull requests; verify with `grep -n "integration-rust-sdk/pull\|integration-rust-sdk#" openspec/changes/reconnect-policy/design.md`.
- [x] 1.3 Regenerate the licence list with `cargo about generate --locked --target aarch64-unknown-linux-musl -m crates/intg-androidtv/Cargo.toml -o THIRD-PARTY-LICENSES.md about.hbs`. Verify `git diff --exit-code -- THIRD-PARTY-LICENSES.md` passes; if not, commit the regenerated file and say why in the pull request.

## 2. The stored options (`src/store/record.rs`, `src/store/python.rs` tests, `tests/backup.rs`, `tests/store.rs`)

- [x] 2.1 The constants of design D4, `Options::reconnect_initial_ms`, `reconnect_max_ms` and `reconnect_factor_tenths` with getters and the setter `set_reconnect` (a value out of range becomes its default, then a maximum below the initial delay becomes the initial delay). Unit tests: the defaults 500, 5000 and 20; the setter with 50, 10000, 300000, 10 and 40 kept; 49, 10001, 300001, 9 and 41 set to the default; 3000 and 2000 give 3000 and 3000.
- [x] 2.2 The members `reconnect_initial_ms`, `reconnect_max_ms` and `reconnect_factor`, written always after `connect_wait_ms`, the factor as a number with one decimal; `take_millis` generic over `u16` and `u32` with unchanged rules, and a reader of the factor in tenths (design D4). Unit tests: a record without the members reads 500, 5000 and 2.0 and writes them; 50, 10000, 300000, `3000.0`, 1.0, 4.0, `1.5` and `2` kept; 49, 10001, 300001, 0.9, 4.1, `1.55`, a text and `null` read as the default; a maximum below the initial delay reads as the initial delay; the members kept next to an unknown member of an older record; the existing `long_press_ms` and `connect_wait_ms` tests pass unchanged.
- [x] 2.3 Unit tests: a TV imported from the Python driver has 500, 5000 and 2.0 (`src/store/python.rs`); `merge` takes the setup's values; `changed` reports a changed value as `entities` only, not as `connection`.
- [x] 2.4 `tests/backup.rs`: 2000, 60000 and 1.5 through a backup and a restore; 900000 and 8 in an edited backup read as 5000 and 2.0, and 3000 with 2000 as 3000 and 3000, and the restore is not refused (spec `device-configuration`). `tests/store.rs`: an older record round-trips with the members added as the defaults.

## 3. The settings page and the texts (`src/setup/settings.rs`, `src/setup/texts.rs`, `locales/*.json`, `tests/setup_flow.rs`)

Needs phase 2.

- [x] 3.1 `Value::Number` holds `u32`, and a kind for a number with one decimal; the fields `reconnect_initial`, `reconnect_max` and `reconnect_factor` after the connection wait and before the SHIELD fields, with the bounds, steps and decimals of design D5, not marked as a preview; `apply` keeps a stored value without its field, refuses a value that is not a whole number (or whole tenths for the factor) or is out of range with its range text, refuses a maximum below the initial delay with `settings.reconnect_max_range`, and reads the factor with a decimal point or comma. Unit tests: the fields only in the advanced setup, in their place, with the values, bounds, steps and decimals; 50, 10000, 300000, `3000.0`, 1.0, 4.0, `1.5` and `1,5` stored; 49, 300001, `abc`, `1.55` and 4.1 refused with the range text and the TV unchanged; 3000 with 2000 refused with the maximum's text; a page without the fields keeps the values.
- [x] 3.2 The keys of design D6 in `texts.rs` and in all 15 catalogs of `locales/`: English, German and French as in D6, the other 12 as initial translations listed in the pull request for review. No test that counts languages or keys; "Android TV" never translated.
- [x] 3.3 `tests/setup_flow.rs` with the SDK's test client: the advanced settings page shows the three fields with 500, 5000 and 2.0 for a new TV; an initial delay of 3000 with a maximum of 2000 shows the page again with the message and the store is unchanged; 60000 is stored; a setup without the advanced setup stores the defaults and shows no settings page (spec `driver-setup`).

## 4. The machine takes the TV's policy (`src/device/machine.rs`, `src/device/task.rs`, `src/device/retry.rs`, `tests/device_task.rs`)

Needs phases 1 and 2.

- [x] 4.1 `Target` gains `reconnect: Reconnect` (initial and maximum as `Duration`, the factor in tenths), filled by `Identities::target` from the record; `Machine::new` builds the policy with `RetryPolicy::default().with_backoff(..).with_factor(..)`; `on_configured` builds it anew when `reconnect` changed, with nothing else (design D1, D2); the `debug` line of design D7. Unit tests in `machine.rs`: `policy()` of the tests is the policy of the default options; the tables of "The TV is switched off at the mains" and the jitter with 500, 1000, 2000, 4000, 5000, 5000 …; "Other reconnection settings" with 2000, 60000 and 1.5 (2000, 3000, 4500, 6750 …, then 60000); "An attempt that timed out" with a maximum of 30 s; "Wake-up while waiting" with the TV's maximum; Google Cast and the SHIELD wait the delays of a target with 2000, 60000 and 1.5; a `Configured` with other values during a wait keeps the wait's end, returns no effect, and the next delay is the new policy's; the property test that no two attempts are less than 50 ms apart also with 50, 50 and 1.0.
- [x] 4.2 `src/device/retry.rs`: the test of the numbers checks the policy of the default options against the spec (500 ms, 5 s, factor 2.0, the SDK's 50 ms, 30 s stable and 0.2 jitter; the delays 500, 1000, 2000, 4000, 5000, 5000) and keeps its note that a difference is a change to review against the spec; the module comment names this change.
- [x] 4.3 `tests/device_task.rs` with the scripted network and the SDK's test client, paused time: "an unreachable TV is tried with growing delays" expects 0.5, 1, 2, 4, 5, 5 … s and the search still after 30 s and every 30 s; a TV stored with 2000, 60000 and 1.5 is tried at 2, 3, 4.5, 6.75 … s; a TV that cannot be reached and whose maximum changes from 5000 to 60000 in the store waits the longer delays from the next failed attempt, without a restart and without an attempt of its own (spec `driver-setup` "A longer maximum"); two TVs, one with 60000 and one with the defaults, are each tried with their own delays ("Only that TV"). `tests/machine_has_no_io.rs` passes unchanged.

## 5. The plans and the records

- [x] 5.1 Amend the open change `device-connection` in place: in its delta of `connection-lifecycle`, the scenario "A TV that drops every connection at once" ("up to the TV's maximum delay" instead of "up to 30 seconds") and "Found while waiting" ("the driver waits for the next attempt" instead of "waits 30 seconds"); in its design D4 and its bounds row of the delays, a line that the numbers are the TV's options since this change. If `device-connection` was archived before, add the two requirements as MODIFIED to this change's delta instead. Verify `grep -rn "30 seconds" openspec/changes/device-connection/specs` finds only the stable uptime and the search, and `npx --yes @fission-ai/openspec@2.4.1 validate --all --strict --no-interactive` passes.
- [x] 5.2 `docs/settings.md`: in the advanced setup list, after the connection wait, the reconnection settings (initial delay 50 to 10000 ms, 500 by default; maximum delay 50 to 300000 ms, 5000 by default, not less than the initial delay; growth factor 1.0 to 4.0, 2.0 by default; for every connection of the TV; what they do, with the default delays 0.5, 1, 2, 4, 5, 5 … s; the defaults suit most TVs, short values cost the Remote's battery and network while a TV cannot be reached; they apply from the next delay).
- [x] 5.3 `CHANGELOG.md` under `## Unreleased`: in the entry of the Rust preview that "reconnects with one retry policy", "up to 5 seconds by default" instead of "up to 30 seconds"; under `### Added` the reconnection settings per TV in the advanced setup with their ranges and defaults; the SDK update for `retry-policy-settings`.
- [x] 5.4 `docs/specs/rust-migration/PLAN.md`: §10 this change, its pull requests and the SDK change; the paragraph of the SDK pins in Stage 4 the revision of this change.

## 6. Verification

- [ ] 6.1 Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` three times, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`, `python3 tools/parent-version.py`, `python3 tools/openspec-version.py`, the licence list check of 1.3 and `npx --yes @fission-ai/openspec@2.4.1 validate --all --strict --no-interactive`. Verify all pass and report any failure verbatim.

## 7. Device checks

Run by a maintainer on the first pre-release that contains this change, with the Remote's
firmware noted in the pull request; the log at `debug`.

- [ ] 7.1 Any TV with the default settings, switched off at the mains while the Remote is awake and uses it: the log shows attempts at about 0.5, 1, 2, 4, 5, 5 … s ("the next attempt waits", each up to a fifth shorter); switched on again, the TV is connected within about 5 s of being reachable; the settings page shows 500, 5000 and 2.0 for this TV after the upgrade.
- [ ] 7.2 The same TV with an initial delay of 2000, a maximum of 60000 and a factor of 1.5, set in the advanced setup while it is switched off: from the next failed attempt the log shows about 2, 3, 4.5, 6.75 … s up to 60 s, without a restart of the driver.
- [ ] 7.3 An NVIDIA SHIELD paired for its apps, with the defaults: its network cable unplugged for 60 s and plugged in again: the remote connection and the SHIELD's app service are both back within about 5 s of the SHIELD being reachable, and the log shows the attempts of both at the TV's delays ("the next attempt waits" for the remote connection, "the SHIELD's app service cannot be reached" at `debug`).
- [ ] 7.4 A Chromecast with Google Cast media information, with the defaults: its Wi-Fi or network lost for 60 s: the remote connection and Google Cast are both back within about 5 s of the device being reachable.

## Workflow follow-up

- Archive the change after the implementing pull request has merged, naming that pull request.
