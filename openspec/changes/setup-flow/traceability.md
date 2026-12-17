# Traceability

Evidence for the requirements this change adds or modifies. The Python driver is `main` at
`7a498bb`; the Rust driver is `rust` at `9570f06`; the SDK is `integration-rust-sdk` at `3dea021`.
Dispositions are those of the archived baseline
(`openspec/changes/archive/2026-12-16-baseline-python-driver/dispositions.md`).

## driver-setup

| Requirement | Evidence | Disposition |
|---|---|---|
| The introduction offers an advanced setup (MODIFIED: backup, restore, log level) | SDK `DeviceSetupFlow::advanced_field`, `docs/book/setup/standard-flow.md` (backup, restore, log level only in the advanced menu); `driver-runtime` "The log level can be changed in the advanced setup"; the Python driver has no advanced setup (`src/setup_flow.py:131-262`) | D-DS-11, D-DS-12 (advanced only); Q6 (backup) |
| The setup is shown in the language of the Remote (MODIFIED: every language of the SDK's setup) | Maintainer decision (review of the baseline, PLAN §8a; repeated on #237): every language the Remote and the SDK offer, not a subset; SDK `crates/ucr-integration/locales/` (15 languages); Python `src/setup_flow.py:55` (`TODO #9`) | D-DS-6 |
| A reconfiguration offers the available actions (MODIFIED: scenarios with backup, restore, log level) | SDK menu (`standard-flow.md`, table of actions); Python menu `src/setup_flow.py:170-252` | D-DS-1, D-DS-14 |
| The configured TVs can be backed up | Decision Q6 (PLAN §8a); SDK `backup` page and note (integration-rust-sdk#168); M3b's stored form with the identity (`device-configuration` "What is stored for a TV") | New (does not exist in Python) |
| A backup can be restored | SDK `restore`; M3b D3 (lenient record, unknown members kept); `device-configuration` scenario "Backup and restore" | New |
| A backup that cannot be used is refused | SDK library checks and `check_restore` (#167); store `check_backup` (`crates/intg-androidtv/src/store/checks.rs:105`); AGENTS.md "Never: secrets in logs" | New |
| A TV that needs the user is marked where a TV is chosen | Python `! ` prefix for `auth_error` (`src/setup_flow.py:161`); SDK `DeviceSetup::attention` (#166); store `Tv::attention` (`checks.rs:26`); `connection-lifecycle` "A rejected identity stops the attempts" | D-DS-15 (resolved here) |
| Pairing again finds a TV at a new address | #109 (address changes); `connection-lifecycle` "A TV with a new address is found again"; M3a D6 (search by certificate) | New for the setup (design D8) |

## device-discovery

| Requirement | Evidence | Disposition |
|---|---|---|
| A TV can be added by its address (MODIFIED: the address page again) | Python `src/setup_flow.py:360-381` (`init(20)`, error on failure); SDK `discover` with `InvalidInput` shows the address page again (`standard-flow.md`, step 4) | D-DS-11; parity for the 20 s |
| A found TV is identified before it is offered | Python matches by name or address (`src/setup_flow.py:393`, `src/config.py:144`); #109; `device-pairing` "A TV is identified by the address in its certificate"; M3a `identify` (`src/device/network.rs:193`) | D-DS-3 (resolved here), D-DD-4 |

## device-pairing

| Requirement | Evidence | Disposition |
|---|---|---|
| A preview pairs under a client name of its own | Decision Q14 (PLAN §8); #39 (a second pairing under the same name invalidates the first); ADR 0002 item 7; Python `src/tv.py:206` | New, until M8 |

## driver-runtime

| Requirement | Evidence | Disposition |
|---|---|---|
| Every text for a user is available in every language of the Remote (MODIFIED: no "for which the driver has a translation") | Maintainer decision as above; SDK ADR 0009; Python `driver.json:6-10`, `:17-43` (three languages) | D-DS-6, D-VA-7 |

## Dispositions resolved or confirmed without a spec change

| Disposition | Where in this change |
|---|---|
| D-DS-2, D-DP-5 (a first setup deletes everything) | The SDK replaces the TVs only at the end (design D1, D12); already in `driver-setup` |
| D-DS-6 (texts and languages, #9) | Design D10; the language requirements of `driver-setup` and `driver-runtime` MODIFIED above |
| D-DS-7 (one-second waits) | Dropped; device check 8.7 |
| D-DS-13 (nothing found) | SDK "No device found" page (design D2); already in `driver-setup` |
| D-DP-1 (identity of the pairing in progress) | Design D4 |
| D-DP-2 (third device) | Device check 8.6 |
| D-DP-3 (mistyped and refused code) | Design D5; already in `device-pairing` |
| D-DP-6 (code prefilled) | Design D5: the field is empty |
| D-DP-7 (connection after pairing fails) | Design D6; already in `device-pairing` |
| D-DD-1 (length of a search) | Design D2: 10 s, the SDK's `find` cannot end earlier |
| D-DD-2 (duplicates) | Design D2: one entry per instance name; already in `device-discovery` |
| D-DD-3 (address family) | Design D2: the SDK prefers IPv4 (confirmed) |
