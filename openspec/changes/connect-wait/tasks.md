# Tasks

One pull request, after unfoldedcircle/integration-rust-sdk#208 is resolved on the SDK's `main`.
Dependencies: phase 1 first. Phase 2 then; phases 3, 4 and 5 need phase 2 and are file-disjoint,
so they can run in parallel worktrees (phase 4 also needs phase 1; phases 3 and 5 do not use #208,
but the change is not built before it). Phase 6 records what they built; phase 7 comes last.
Group 8 is for the maintainers on devices.

Every phase that changes code ends with `cargo fmt --all -- --check`, `cargo clippy --locked
--all-targets -- -D warnings` and `cargo test --locked` passing.

## 1. The SDK pin (`Cargo.toml`, `Cargo.lock`)

- [ ] 1.1 Set `ucr-integration` and `ucr-integration-testing` in the workspace `Cargo.toml` to the SDK revision that resolves #208, one revision for both, and let Cargo re-lock minimally (no `cargo update`). Read the SDK's `CHANGELOG.md` and `git log c2158c2..<rev>` and record in the pull request what else the revision brings and what the driver does about it, as `sdk-update-2` did; a breaking change other than #208 stops the work and is reported. Check that the SDK still speaks the Integration API 0.20.1, or name the new version in the proposal. Verify that `git diff Cargo.lock` changes only the `source` lines of the SDK crates, the workspace builds, the suite passes, and `cargo deny --locked check licenses sources bans` passes.
- [ ] 1.2 Compare `DeviceHandle::set_connect_wait` at the pin with design D1 and "What the SDK does not provide". If its shape differs, amend D1 in place before phase 4 and say so in the pull request.
- [ ] 1.3 Regenerate the licence list with `cargo about generate --locked --target aarch64-unknown-linux-musl -m crates/intg-androidtv/Cargo.toml -o THIRD-PARTY-LICENSES.md about.hbs`. Verify `git diff --exit-code -- THIRD-PARTY-LICENSES.md` passes; if not, commit the regenerated file and say why in the pull request.

## 2. The stored option (`src/store/record.rs`, `src/store/python.rs` tests)

- [ ] 2.1 `DEFAULT_CONNECT_WAIT_MS` = 1500, `CONNECT_WAIT_MS` = `0..=5000`, `Options::connect_wait_ms` with a getter and a setter that turns a value out of range into the default (design D3). Unit tests: the default, the setter with 0, 5000, 5001.
- [ ] 2.2 The member `connect_wait_ms`, written always after `long_press_ms`, read by a reader of a whole number in a range that replaces `take_long_press_ms` for both members (design D3). Unit tests: a record without the member reads 1500 and writes it; 0, 5000 and `3000.0` kept; 5001, -1, `1.5`, a text and `null` read as 1500; the member kept next to an unknown member of an older record; the existing `long_press_ms` tests pass unchanged.
- [ ] 2.3 Unit tests: a TV imported from the Python driver has 1500 (`src/store/python.rs`); `merge` takes the setup's value; `changed` reports a changed value as `entities` only.
- [ ] 2.4 `tests/backup.rs`: the value 3000 through a backup and a restore; 9000 and -5 in an edited backup read as 1500 and the restore is not refused. `tests/store.rs`: an older record round-trips with the member added as 1500.

## 3. The settings page and the texts (`src/setup/settings.rs`, `src/setup/texts.rs`, `locales/*.json`)

Needs phase 2.

- [ ] 3.1 The field `connect_wait` after the long-press duration and before the SHIELD fields: a number from 0 to 5000, step 1, no decimals, not marked as a preview; `apply` keeps the stored value without the field and refuses a value that is not a whole number or is out of range with `settings.connect_wait_range` (design D4). Unit tests: the field only in the advanced setup, in its place, with the value and the bounds; 0, 1500, 5000 and `3000.0` stored; 5001, -1, `abc` and `1.5` refused with the range text and the TV unchanged; a page without the field keeps the value.
- [ ] 3.2 The keys `settings.connect_wait` and `settings.connect_wait_range` in `texts.rs` and in all 15 catalogs of `locales/` (design D6): English, German and French as in D6, the other 13 as initial translations listed in the pull request for review. No test that counts languages or keys; "Android TV" never translated.
- [ ] 3.3 `tests/setup_flow.rs` with the SDK's test client: the advanced settings page shows the field with 1500 for a new TV; 6000 shows the page again with the message and the store is unchanged; 3000 is stored; a setup without the advanced setup stores 1500 and shows no settings page.

## 4. The registry gives each TV's device its wait (`src/device/registry.rs`, `src/main.rs`)

Needs phases 1 and 2.

- [ ] 4.1 In `added`, right after `add_device` and before the task starts, call `set_connect_wait(Some(the TV's wait))`; in `updated`, call it when the stored value differs from the one before; an error logged at `debug` (design D1, D7). Replace the comment at the builder in `src/main.rs`: the builder keeps the SDK's default, which applies to no TV, since the registry sets each TV's wait.
- [ ] 4.2 With the SDK's test client, the registry and the simulated TV over TLS (`tests/device_task.rs` next to the #108 tests, or `tests/registry.rs`), in standby: a TV with 3000 whose simulated TV is ready 2500 ms after its start answers a waking key press 200 after at least 2.5 s with the key at the TV; next to it a scripted TV with the default that hangs is answered 503 after 1.5 s (`connection-lifecycle` "A TV that wakes up slowly", `driver-setup` "Only that TV"); a TV with 0 is answered 503 at once and gets no key later ("No wait"). Verify once with the call in `added` left out (not committed) that the first test fails.
- [ ] 4.3 A changed value in the store reaches the SDK without a restart: a TV stored with the default, then 3000 through the store; the next waking key press for a TV ready after 2500 ms is answered 200. A restore that sets 3000 the same way.
- [ ] 4.4 The #108 tests of `sdk-update-2` (`tests/device_task.rs` "a key press that wakes the Remote …") pass unchanged; their comment names the default of the TV's wait.

## 5. Voice waits the TV's wait (`src/entities/mod.rs`, `src/entities/voice/mod.rs`, `tests/voice.rs`)

Needs phase 2.

- [ ] 5.1 `VoiceSessions` gets the entities' configuration and waits at each start up to the TV's `connect_wait_ms` for a ready connection; with 0 it does not wait; `CONNECT_LIMIT` goes (design D5). Verify in `tests/voice.rs`: "without a connection" answers SERVICE_UNAVAILABLE after 1.5 s for a TV with the default; a TV with 3000 and a connection ready after 2500 ms starts the session; a TV with 0 ends it with SERVICE_UNAVAILABLE at once; a changed value applies to the next start without a restart.

## 6. The plans and the records

- [ ] 6.1 Amend the open change `voice-assistant` in place (design D5): proposal, design D6 (with this change and its date) and every row of D8 and the bounds that names the 1.5 s of the connection wait, the spec delta of "A start that cannot be served is rejected" (the TV's connection wait, 1.5 seconds by default), task 6.2's note. Verify `grep -rn "1\.5 s\|1\.5 seconds" openspec/changes/voice-assistant` finds only lines that say "by default" or name the history.
- [ ] 6.2 `docs/settings.md`: in the advanced setup list, after the long-press duration, the connection wait (0 to 5000 ms, 1500 by default, 0 for none; raise it for a TV that misses the key press that wakes the Remote, for example a SHIELD; over 1500 the Remote may show a timeout while the key still reaches the TV; it applies at once); the voice paragraph (`:102`) says the voice command waits the TV's connection wait.
- [ ] 6.3 `CHANGELOG.md` under `## Unreleased`, `### Added`: the connection wait per TV in the advanced setup, 0 to 5000 ms, 1500 by default, for TVs such as a SHIELD that miss the key press that wakes the Remote; voice waits as long; the SDK update for #208.
- [ ] 6.4 `docs/specs/rust-migration/PLAN.md` §10: this change, its pull requests and #208.

## 7. Verification

- [ ] 7.1 Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` three times, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps --workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`, `python3 tools/parent-version.py`, `python3 tools/openspec-version.py`, the licence list check of 1.3 and `npx --yes @fission-ai/openspec@2.4.1 validate --all --strict --no-interactive`. Verify all pass and report any failure verbatim.

## 8. Device checks

Run by a maintainer on the first pre-release that contains this change, with the Remote's
firmware noted in the pull request; the log at `debug`.

- [ ] 8.1 SHIELD TV 2019 (P3430), the TV of `sdk-update-2` 7.1, with a connection wait of 3000: a Remote in standby whose SHIELD was connected; a key press that wakes the Remote reaches the SHIELD without a second press. Note the time from the press to the key in the log and whether the Remote showed a timeout. If 3000 is not enough, note the value that is.
- [ ] 8.2 The Chromecast of `sdk-update-2` 7.1 with the default 1500: a key press that wakes the Remote still reaches it; the settings page shows 1500 for this TV after the upgrade.
- [ ] 8.3 Any TV with 0: a key press that wakes the Remote is answered at once without a hang and does not reach the TV later; the next press reaches it.
- [ ] 8.4 Where the SHIELD offers voice, with 3000: a voice command right after a wake reaches the SHIELD's voice search.

## Workflow follow-up

- Archive the change after the implementing pull request has merged, naming that pull request.
