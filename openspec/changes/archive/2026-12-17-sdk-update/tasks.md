# Tasks

Dependencies: phase 1 first. Phases 2 and 3 can then run in parallel. Phase 4 needs 2 and 3
(it records what they built). Phase 5 comes last.

File ownership, so parallel worktrees do not collide (paths under `crates/intg-androidtv/`
unless stated): phase 1 owns the workspace `Cargo.toml`, `Cargo.lock` and
`THIRD-PARTY-LICENSES.md`; phase 2 owns `src/device/retry.rs` and `src/device/machine.rs`; phase 3
owns a new `src/store/checks.rs`, `src/store/mod.rs` and `tests/backup.rs`; phase 4 owns
`openspec/changes/device-store/design.md`, `openspec/changes/device-connection/design.md`,
`docs/specs/rust-migration/PLAN.md` and `CHANGELOG.md`. No phase touches
`crates/androidtv-remote/src/session.rs` or `src/device/network.rs` (the `Session::closed()` fix
runs in parallel).

Every phase that changes code ends with `cargo fmt --all -- --check`, `cargo clippy --locked
--all-targets -- -D warnings` and `cargo test --locked` passing.

## 1. The SDK pin

- [x] 1.1 Set `ucr-integration` and `ucr-integration-testing` in the workspace `Cargo.toml` to `rev = "54b77991690138f7e8b0ccf85e8af7e0a827c6f1"` and let Cargo re-lock minimally (design D1, no `cargo update`). Verify that `git diff Cargo.lock` changes only the two `source` lines of the SDK crates, that the workspace builds and the suite passes without any other change, and that `cargo deny --locked check licenses sources bans` passes.
- [x] 1.2 Regenerate the licence list with `cargo about generate --locked --target aarch64-unknown-linux-musl -m crates/intg-androidtv/Cargo.toml -o THIRD-PARTY-LICENSES.md about.hbs`. Verify `git diff --exit-code -- THIRD-PARTY-LICENSES.md` passes (no new crate); if it does not, commit the regenerated file with the bump and name the new crates in the pull request.

## 2. The retry policy of the SDK

- [x] 2.1 Give the machine a `RetryPolicy` (`ucr_integration::supervisor::RetryPolicy::default()`) and take every number from it: `delay(failed, sample)` for the remote connection and Google Cast, `min_gap()` for the gaps, `is_stable(uptime)` for a stable connection (design D2). The injected random source stays the `sample`; a sample that is not a number is taken as `0.0`. Verify the machine's existing table and property tests pass unchanged where they assert numbers (gaps `500 … 30000` ms, with the full jitter `400 … 24000` ms), with references to the removed constants read from `RetryPolicy::default()`, and a new test that a source returning `NaN` gives the undisturbed delay and no panic.
- [x] 2.2 Reduce `src/device/retry.rs` to the production random source `jitter()` and a test that `RetryPolicy::default()` has the numbers of the `connection-lifecycle` spec (0.5 s initial, 30 s maximum, a fifth of jitter, 50 ms gap, 30 s stable, the doubling); remove the constants, `delay`, its tests and the parity test of the copy (design D2). Verify `grep -rn "retry::delay\|INITIAL_DELAY\|MAX_DELAY\|STABLE_AFTER" crates/intg-androidtv/src` finds nothing, and the test `the_jitter_is_a_fraction_that_varies` still passes.

## 3. The helpers for M4's setup

- [x] 3.1 Write `src/store/checks.rs` with `Attention` (`NotPaired`, `PairingRejected`, `#[non_exhaustive]`) and `Tv::attention()` (design D3), exported from `store`. Verify with unit tests: no identity → `NotPaired` (also with the mark); an identity and the mark → `PairingRejected`; an identity and no mark → `None`; a TV imported with `auth_error` → `PairingRejected`.
- [x] 3.2 Add `check_backup(&[Tv]) -> Result<(), BackupRefused>` with `BackupProblem::IdentityDoesNotLoad` (`#[non_exhaustive]`) to `src/store/checks.rs` (design D4): every stored identity loads; the error names the TV by name and identifier and the problem; `Display` names no value; `source()` is the protocol crate's error. Verify with unit tests: an empty list, TVs without identity, a PKCS#1 and a PKCS#8 identity pass; a key that does not belong to its certificate in the second of three TVs is refused naming that TV, and the error text contains neither `BEGIN` nor any line of the key; a backup read from JSON with `volume_step: 99` passes and reads 10.
- [x] 3.3 In `tests/backup.rs`, let the test setup `OnlyStores` call `check_backup` in `check_restore` (`SetupError::invalid_input` with a fixed English message that names the TV) and `Tv::attention` in `attention` (a fixed English text per reason). Verify with the SDK's test client: a backup with a broken identity shows the restore page again with the message and changes nothing, the stored TVs stay; a TV without an identity is listed as `! <name> (<id>): <text>` on the device page of `remove`. Verify with `cargo test --locked -p intg-androidtv --test backup`.

## 4. The plans and the changelog

- [x] 4.1 Update `openspec/changes/device-store/design.md` (merged, not archived; the commit says so): D12 says the SDK's backup note warns about credentials (#168) and M4 needs no override; the rows of "What the SDK does not provide" for the restore check and the note say how they are resolved (#167 with `check_restore` and the store's check, #168 by the SDK); the risks "[Secrets in the backup]" and "[A restore of a backup with a broken identity]" name the SDK's note and the check that M4 plugs in. Verify by reading the diff: no line says that M4 overrides the note or that `DeviceSetup` has no hook.
- [x] 4.2 Update `openspec/changes/device-connection/design.md` (merged, not archived; the commit says so): D4 and its Open Question say the policy is the SDK's `RetryPolicy` since the change `sdk-update`; D13 and "What the SDK does not provide" say the SDK can now mark a device (#166) and M4 shows the mark with `Tv::attention`. Verify by reading the diff: no line says "once the SDK can" or "If it lands".
- [x] 4.3 Update `docs/specs/rust-migration/PLAN.md`: the Open tasks row "Open dispositions" and the stage 2 progress row say that D-DS-15 is unblocked by integration-rust-sdk#166 and is resolved in M4 with its spec delta; the M4 row of Stage 4 names the attention mark and the restore check; the M7 row says that SDK ADR 0011 (artwork) is available on the pinned SDK. Verify by reading the diff.
- [x] 4.4 Add to `CHANGELOG.md` under `## Unreleased`, `### Changed`: "Development: SDK updated; the Rust preview retries with the SDK's own retry policy." or similar, only what a user or developer notices. Verify the entry is there and names no file of the source tree.

## 5. Verification

- [x] 5.1 Run `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked` three times, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`, `python3 tools/parent-version.py`, the licence list check of 1.2 and `npx --yes @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive`. Verify all pass and report any failure verbatim.
- [x] 5.2 Build `intg-androidtv` with `--release` on the host and compare the size with design D1. Verify the pull request states both numbers.

## Device checks

None new: the behaviour does not change. M3a's device checks stay as they are.

## Workflow follow-up

- Archive the change after the implementing pull request has merged, naming that pull request.
- Report to the SDK maintainers that `RetryPolicy::delay` panics on a `NaN` sample (design "What
  the SDK does not provide").
