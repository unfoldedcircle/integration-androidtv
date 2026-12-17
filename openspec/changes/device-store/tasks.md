# Tasks

Dependencies: phase 1 first. Phases 2, 3 and 4 can then run in parallel. Phase 5 needs 2, 3
and 4. Phase 6 needs 5. Phase 7 comes last.

File ownership, so parallel worktrees do not collide (paths under `crates/intg-androidtv/`
unless stated): phase 1 owns `Cargo.toml`, `src/lib.rs` and creates `src/store/mod.rs` (module
declarations only), `src/store/record.rs` and empty `src/store/python.rs` and `src/store/aside.rs`; phase 2 owns `tests/fixtures/python/`; phase 3
owns `src/store/python.rs`; phase 4 owns `src/store/aside.rs`; phase 5 owns `src/store/mod.rs`;
phase 6 owns `src/main.rs`, `tests/store.rs`, `tests/backup.rs` and `tests/support/`; phase 7
owns `CHANGELOG.md`.

Every phase that changes code ends with `cargo fmt --all -- --check`, `cargo clippy --locked
--all-targets -- -D warnings` and `cargo test --locked` passing. No test or fixture uses an
identity, address or name of a real installation.

## 1. The record

- [x] 1.1 Add to the driver crate, from the workspace: `serde` with `derive`, `serde_json` as a normal dependency, `time`, `androidtv-remote`; and the `testing` feature of `ucr-integration` for the dev-dependencies. Verify `cargo deny check licenses sources` passes and `Cargo.lock` gains no new package (`git diff --stat Cargo.lock` shows only the changed dependency edges of `intg-androidtv`).
- [x] 1.2 Write `src/store/record.rs`: `Tv`, `Options`, `StoredIdentity` and the stored form of design D3, with unknown members kept through a flattened map, the defaults of D3, `volume_step` outside 1–50 read as 10, and `DeviceConfig` with the normalised `matches` (D9). Verify with unit tests: a record with only `id` gets every default and the `id` as name; a full record round-trips to the same JSON; an unknown member survives read, change of the address, write; `volume_step` 0, 51, 70 read as 10, 1 and 50 kept; `matches` accepts `aa:bb:cc:dd:ee:ff` for `AABBCCDDEEFF` and the stored `id` is not changed.
- [x] 1.3 Give `StoredIdentity` a `Debug` that prints neither certificate nor key, and `StoredIdentity::load()` through `Identity::from_pem`. Verify with unit tests that `format!("{tv:?}")` of a record with an identity contains no `BEGIN`, and that `load()` accepts a PKCS#1 and a PKCS#8 identity generated in the test and refuses an empty key.
- [x] 1.4 Implement `Tv::merge` (design D10) and `Tv::changed` (design D11). Verify with table tests: an address stored by the driver during a configure is kept; an address changed by the setup wins; a new identity clears the mark even when the driver set it meanwhile; the same identity keeps the driver's mark; name and options come from the setup; unknown members of the stored TV are kept; `changed` reports `connection` for address or identity, `mark`, `device_info` and `entities` each alone.

## 2. Fixtures of the Python driver

- [x] 2.1 Create `tests/fixtures/python/` with the ten directories of design D13, invented names and addresses (`192.0.2.0/24`), and a `README.md` naming the Python version of each form and the `openssl` commands that generated the identities. Generate fresh PKCS#1 identities for the fixtures (`openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj "/CN=fixture"`, then `openssl rsa -traditional`); verify every key file starts with `-----BEGIN RSA PRIVATE KEY-----` and no fixture file matches a file of a real configuration directory (reviewer check: the certificates' subject is `CN=fixture`).

## 3. The import

- [x] 3.1 Write the pure part of `src/store/python.rs`: bytes of `config.json` plus a lookup of PEM bytes in, the records plus a report (imported, without identity, left out, replaced members) out, as design D6 steps 1 to 3 describe. Verify with unit tests for: each historic form as inline JSON; an element without `id`, with an empty `id`, a number as element; a wrong type for each member; `volume_step` `5`, `5.0`, `"5"`, `0`, `70`; `auth_error: true` becomes the mark; an `id` twice keeps the first; unknown members such as `backoff_max` are not kept; not JSON, not an array, an empty array.
- [x] 3.2 Implement the identity lookup of D6 step 3 in the pure part: own pair first, the shared pair for the first TV without its own only, each pair checked with `Identity::from_pem`. Verify with unit tests: own pair used; shared pair for a single TV; shared pair not used when the TV has its own; two TVs without own pair, only the first gets the shared pair; a missing key, an empty key and a certificate without RSA key leave the TV without identity and marked.
- [x] 3.3 Write the file part of `src/store/python.rs`: open `config.json` and the PEM files read-only, at most 64 KiB and 16 KiB (design Bounds). Verify with unit tests on a temporary directory: a 64 KiB + 1 byte `config.json` is damaged and nothing is read past the bound; a 16 KiB + 1 byte PEM file gives no identity; a missing file is absent, not an error.
- [x] 3.4 Log the report as design D6 step 5: counts and identifiers, never values, never PEM text, `serde_json` errors reduced to line and column. Verify with a test that captures the log of an import with a damaged member value `"secret-value"` and a truncated `config.json`, and finds neither the value nor `BEGIN` in it.

## 4. Keeping a damaged file apart

- [x] 4.1 Write `src/store/aside.rs`: rename to `devices.json.damaged-<YYYYMMDDTHHMMSSZ>` (design D7), a counter for an existing name, at most three kept, the oldest removed first. Verify with unit tests: the renamed file has the old content and mode; two set-asides in one second get two names; a fourth removes the oldest and keeps three; a rename that fails returns an error naming the file.

## 5. The store

- [x] 5.1 Write `TvStore::open` in `src/store/mod.rs` with the start table of design D5: own file, set-aside then `[]`, import in one `replace`, the error when the own file can neither be read nor renamed, and `Opened`. Verify with unit tests on temporary directories for each row of the table, including: an own `[]` with a `config.json` beside it imports nothing; a failed write of the import (the configuration directory made read-only by the test, skipped when run as root) leaves `devices.json` absent and returns `Opened::Empty` with the error logged.
- [x] 5.2 Add the API of design D9: `devices`, `changes`, `get`, `all`, `set_address`, `mark_needs_pairing`, `clear_needs_pairing`, `complete_device_info`. Verify with unit tests: each returns `false` for an unknown id; an unchanged value writes nothing (file modification time unchanged); `mark_needs_pairing` with an identity that is no longer stored changes nothing; `clear_needs_pairing` likewise; `complete_device_info` does nothing once a manufacturer is stored and turns voice off for `voice: Some(false)`; a change made by another clone of the store meanwhile (a new name) is kept by each update; the changes stream shows `Updated` with the expected `Changed` flags for each.

- [x] 5.3 Delete the Python files of design D14 in `src/store/python.rs` and the record: a TV's `python_files` are dropped from the record when its identity changes (`set_identity`, `merge`); on `Removed` the TV's `python_files`, on `Updated` those the old record lists and the new one does not, each deleted when no stored TV lists it; when afterwards no stored TV lists a file, `config.json` and the remaining files of the Python driver's own names; exact names only, links not followed, a missing file fine, a failure logged by name and error kind. Verify with fixture tests of the spec scenarios "A removed TV", "A TV paired again", "Reset" (through the SDK's reset with the SDK's test client) and "A TV added in the Rust driver", a test that a foreign `other.pem` and a symbolic link's target stay, and that a file that cannot be deleted is logged and leaves the store working.

## 6. Start of the driver and end-to-end tests

- [x] 6.1 Open the store in `src/main.rs` with `ucr_integration::config::config_dir()` before the integration is built, log what `Opened` reports, and stop with the error of 5.1 when the store cannot be opened. Verify the existing `tests/remote.rs` still passes and that `UC_CONFIG_HOME=<copy of a fixture> cargo run -p intg-androidtv` logs the import and creates `devices.json` (manual run, result noted in the pull request).
- [x] 6.2 Write `tests/store.rs` with a temporary-directory helper in `tests/support/` (no new dependency): for each fixture of design D13, copy it, open the store, compare the records with the expected ones, check that each identity loads, that every Python file is byte for byte unchanged, that the only new file is `devices.json` with mode `0600`, and the spec scenarios "Upgrade", "Second start", "All TVs removed", "Damaged own configuration", "Damaged file", "First start", "Damaged Python file", the three scenarios of the ADDED import requirements and "Import of one TV". Verify with `cargo test --locked -p intg-androidtv --test store`.
- [x] 6.3 Write `tests/backup.rs` with the SDK's `SetupScript` and a test `DeviceSetup` that stores only: backup of two TVs with identities and options, restore of that text gives the same records; restore of a backup without the newer members (an "earlier version") gives the defaults; restore of a backup with an unknown member, then `set_address`, keeps the member in `devices.json`; the restore of a text that is not a list is refused and changes nothing. Verify with `cargo test --locked -p intg-androidtv --test backup`.
- [x] 6.4 If the protocol crate's simulated TV is usable from another crate after M2, connect to it with an identity imported from the `v0.10-voice` fixture; otherwise record in the pull request that the protocol crate's own test `an_identity_stored_by_the_python_driver_connects` covers the key form. Verify the test passes or the note is in the pull request.

## 7. Changelog and hand-offs

- [x] 7.1 Add to `CHANGELOG.md` under `## Unreleased`, `### Added`: the Rust preview stores the configured TVs with their pairings in its own file and imports the Python driver's configuration once, without changing it. Verify the entry is there and names no file of the source tree.
- [x] 7.2 The two SDK issues of design "What the SDK does not provide" are filed: integration-rust-sdk#167 (a check of a backup before it is restored) and integration-rust-sdk#168 (the backup note and credentials).
- [x] 7.3 Run `npx --yes @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive` and the verification lines of the project context; verify all pass and report any failure verbatim.

## Device checks

Not automated; each names the device it must run on.

- [ ] D.1 Remote 3 or Remote Two with the `androidtv_rs` pre-release of this change installed next to the Python driver: the driver starts, logs that no configuration was found, and stores no file. Verify in the driver's log.
- Later, not part of this change: the upgrade of a Remote running the Python driver 0.10.1 with paired NVIDIA SHIELD, onn and Chromecast to a release candidate under the real identifier, which imports the configuration and connects without pairing. That is the release-candidate test of gate G2 (PLAN Q15); it needs M3a, M3c and M4.

## Workflow follow-up

- Archive the change after the implementing pull request has merged, naming that pull request.
