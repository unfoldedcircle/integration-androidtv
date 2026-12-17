# Design

## Context

See proposal.md for why. Constraints: ADR 0003 (one machine without I/O per TV, the SDK's device
lifecycle without its `Supervisor`, the supervisor's retry model, item 4), ADR 0002 (what the
SDK does not provide is asked for, not worked around), and the designs of the merged, not yet
archived changes `device-connection` (M3a: D4 the retry policy, D5 the mark, D13 what M4 gets)
and `device-store` (M3b: D3 lenient reading, D4 the identity, D12 secrets). The living specs
`connection-lifecycle` ("A failed connection is retried with growing delays") and
`device-configuration` constrain what must not change.

### Current State Analysis

Measured against `rust` at `4fdf882` (#225, after M3a #227 and M3b #224) and the SDK
`integration-rust-sdk` at `b4295f0` (pinned) and `54b7799` (target, `main` of 2026-12-17). There
is no Python code to replace: this change follows the SDK.

**The pin.** `Cargo.toml:46-47` pins `ucr-integration` and `ucr-integration-testing` to
`b4295f0c479d89918156b121813476bee5e4d033`. The driver crate uses `ucr-integration` with
`journald` (`crates/intg-androidtv/Cargo.toml:21`) and adds `testing` for its tests (`:27-28`).

**What the SDK gained** (`git log b4295f0..54b7799`, seven commits):

| SDK | Commit | What | For the driver |
|---|---|---|---|
| #174 (issue #169) | `f7b1ee6` | `supervisor::RetryPolicy`: `default()`, `initial`, `max`, `min_gap`, `stable_after`, `jitter`, `delay(failed, sample)`, `is_stable(uptime)`; the `Supervisor` uses it itself | Replaces M3a's copy (D2) |
| #173 (#166) | `2088d2f` | `DeviceSetup::attention(&self, device) -> Option<Text>`: the device page lists a marked device as `! <name> (<id>): <reason>` and preselects the first marked one for an own action for a device | D-DS-15 unblocked; a typed reason now (D3), the use in M4 |
| #172 (#167) | `78bd6c9` | `DeviceSetup::check_restore(&self, devices)`: `InvalidInput` shows the restore page again with the message; nothing is replaced | A check now (D4), the use in M4 |
| #171 (#168) | `6412621` | The backup note of all 15 catalogs says that the text can hold credentials | M3b's planned override dropped (D5) |
| #165 | `f2a8a8b` | Artwork (SDK ADR 0011): `artwork::ArtworkStore`, served on the driver's port; features `artwork`, `artwork-download` | Nothing now; M7 (D6) |
| — | `ba8309e`, `54b7799` | A test order and the archive of the SDK's changes | Nothing |

**Breaking changes: none for the driver.** With only the pin changed, the workspace builds,
`cargo clippy --all-targets -- -D warnings` is clean and every test passes (measured on
`4fdf882`). Each new `DeviceSetup` method has a default; `RetryPolicy` is new; the artwork code is
behind features that are off by default (`crates/ucr-integration/Cargo.toml` at `54b7799`:
`default = ["logging", "mdns"]`). `Cargo.lock` changes in its two `source` lines only: the SDK's
new dependencies (`base64`, `hyper`, `hyper-util`, `http-body-util`, `httparse`, `image`,
`reqwest`, `sha2`, `url`) are optional and not resolved for the driver.

**M3a's copy of the policy.** `crates/intg-androidtv/src/device/retry.rs` (121 lines) holds the
supervisor's numbers as constants (`:17-31`), `delay(failed, jitter)` (`:40-50`), the random
source `jitter()` (`:52-59`) and a parity test of the numbers (`:66-76`). The machine imports
them (`src/device/machine.rs:25`) and uses them at `:688-691`, `:728-731` (delay after a failed
attempt), `:1012-1031` (a stable connection, the delay after a short one), `:1319-1322`,
`:1371-1372` (Google Cast) and `:1404` (Google Cast stable). The random source is injected:
`Machine::new(target, jitter)` (`:552`), `retry::jitter` in production (`src/device/task.rs:96`),
`DeviceTask::with_jitter` for tests (`task.rs:103`). The machine's tests assert the spec's
numbers literally, e.g. the gaps `500 … 30000` ms and, with the full jitter, `400 … 24000` ms
(`machine.rs:1947`, `:1966`, `:2069`). The SDK's `RetryPolicy::delay` is the same formula as the
copy; the copy additionally maps a sample that is not a number to `0.0` (`retry.rs:44-48`), and
the SDK does not (D2).

**The mark and the identity in the record.** `Tv::needs_pairing()` (`src/store/record.rs:229`) is
set by M3a after a verified rejection (`src/store/mod.rs:201-214`, through
`src/device/task.rs:700-710`) and by the import for a TV with `auth_error` or without a usable
identity (`src/store/python.rs:188`, `:267-268`). `Tv::identity()` is `None` for a TV without one;
`StoredIdentity::load()` (`record.rs:63`) parses the PEM text and fails without quoting it. A
restored backup is read leniently (`record.rs:520`, M3b D3): a value out of range takes its
default before any check can see it.

**The driver has no `DeviceSetup` yet.** The only implementations are the test setups of
`crates/intg-androidtv/tests/backup.rs:24` and `tests/python_files.rs:133`. The setup flow is M4.

**The plans that wait for the SDK.**

- `openspec/changes/device-connection/design.md`: D4 "the tests take the supervisor's documented
  numbers … (Open Questions: an SDK type for the policy)" (`:251-252`); D13 "The mark is in the
  record for the setup to show once the SDK can (D-DS-15)" (`:470-471`); SDK gaps (`:530-534`);
  Open Questions "If it lands, D4 uses it instead of its copy" (`:722-724`).
- `openspec/changes/device-store/design.md`: D12 "M4 overrides the SDK's
  `setup.devices.backup.note` and `setup.devices.restore.note`" (`:387-392`); SDK gaps (`:495-496`);
  risks "[Secrets in the backup] → M4's warning (D12)" (`:536`) and "A refusal at restore needs
  the SDK hook" (`:541-542`).
- `docs/specs/rust-migration/PLAN.md`: Stage 4 rows M4 (`:187`) and M7 (`:191`); progress
  (`:349`, `:352`); Open tasks "Open dispositions" (`:364`).
- Disposition D-DS-15 (`openspec/changes/archive/2026-12-16-baseline-python-driver/dispositions.md:90`):
  open until the SDK can mark a device.

## Goals / Non-Goals

**Goals:**

- One SDK revision for the driver and its tests; nothing a user or a Remote sees changes.
- M3a's machine retries as the SDK's supervisor does by using its policy, not a copy.
- M4 finds the reason a TV needs the user and the check of a backup ready in the store, typed and
  tested, so that it only adds texts and wires them into its `DeviceSetup`.
- The plans of M3a, M3b and the migration plan say what the SDK now provides.

**Non-Goals:**

- A `DeviceSetup`, setup pages, texts or translations (M4).
- The spec delta of D-DS-15 and of a refused restore: both are visible in the setup, so they
  belong to M4's change.
- Artwork, app icons, the features `artwork` or `artwork-download` (M7, D-AM-7).
- The `Session::closed()` fix of the protocol crate, done in parallel in its own pull request; this
  change does not touch `crates/androidtv-remote/src/session.rs` or
  `crates/intg-androidtv/src/device/network.rs`.
- Archiving `device-connection` or `device-store`.

## Decisions

### D1 One revision for both SDK crates, no new feature

`ucr-integration` and `ucr-integration-testing` both move to
`54b77991690138f7e8b0ccf85e8af7e0a827c6f1`: the testing crate is built from the same workspace and
a mixed pin would compile two copies of the SDK. The driver keeps its features (`journald`;
`testing` in the dev-dependencies). `Cargo.lock` is updated by Cargo's minimal re-lock after the
edit, not by `cargo update`, which would also move unrelated crates (a trial moved `windows-sys`
for three crates).

The release binary grows by 16 KB: 8,254,448 bytes at `b4295f0` and 8,270,944 bytes at
`54b7799` (+0.2 %), measured on `4fdf882` with only the pin changed (host build on macOS arm64,
`--release` with the workspace's profile). The growth is the SDK's code outside the artwork features
(its engine and transport changed with #165 as well); the artwork code itself is not compiled. The licence list (`THIRD-PARTY-LICENSES.md`, `cargo about` for
`aarch64-unknown-linux-musl`) is regenerated and must not change; if it does, it is committed with
the bump.

*Alternative:* enable `artwork` now. Rejected: no code would use it before M7, and it would add
`hyper` and `image` to the binary.

### D2 The machine uses the SDK's `RetryPolicy`

The machine holds a `RetryPolicy` (`RetryPolicy::default()`, the supervisor's) and takes every
number from it: `delay(failed, sample)` for the delays of the remote connection and of Google
Cast, `min_gap()` for the gap between attempts, `is_stable(uptime)` for a connection that counts
as stable. The `sample` is the machine's injected random source, as before: production keeps the
driver's `jitter()`, because the SDK's random source is private; the tests keep injecting fixed
values.

- `retry.rs` keeps only the random source and a test that the SDK's numbers are those the
  `connection-lifecycle` spec states (0.5 s, doubling, 30 s, a fifth, 50 ms, 30 s stable). Such a
  difference is then a change of the SDK to review against the spec, not a test to adjust. The
  constants, `delay`, its tests and the parity test of the copy are removed.
- The machine's table tests stay as they are: they assert the spec's numbers literally and now
  run on the SDK's policy, which shows that the machine uses it. Where a test named a constant of
  the copy (`retry::INITIAL_DELAY`, `MIN_GAP`, …), it reads the same value from
  `RetryPolicy::default()`.
- **A sample that is not a number is taken as `0.0` by the machine before it calls the SDK.**
  The copy did this (`retry.rs:44-48`); the SDK's `delay` clamps the sample, but `f64::clamp`
  keeps `NaN`, and `Duration::from_secs_f64(NaN)` panics. The driver's own source never yields
  `NaN` (`retry.rs:52-59`); the guard keeps an injected source from ending the task and has a test.
  The SDK's docs promise that "values outside are taken as the nearest end", so this is reported to
  the SDK maintainers as a note, not worked around in their place.

*Alternatives:* keep the copy with the parity test (rejected: M3a D4 and its Open Question decided
to use the SDK's type once it exists, and the copy can drift silently between SDK updates); use the
`Supervisor` (rejected by ADR 0003: one machine owns both connections of a TV).

### D3 Why a TV needs the user: a typed reason in the store

A pure method of the record, `Tv::attention() -> Option<Attention>`, for M4's
`DeviceSetup::attention`:

- `Attention::NotPaired` when the TV has no stored identity: imported without usable files or
  restored from a backup without one. It cannot connect until it is paired.
- `Attention::PairingRejected` when the mark "needs pairing" is set: M3a verified that the TV
  rejected the identity (M3a D5), or the Python driver had recorded `auth_error`.
- `None` otherwise. With both, `NotPaired` (the mark adds nothing to a TV without an identity).

The enum is `#[non_exhaustive]`, so a later reason does not break M4's `match`. It carries no text:
the texts of the setup are M4's catalogs (D-DS-6), and the SDK's `attention` returns a `Text` in
each language of the reason, which M4 builds from its catalog.

It reads the stored record only. The SDK's hook may also read what the driver knows while it runs
(the SDK's docs); M3a keeps nothing about pairing that the record lacks: it stores the mark itself
(task.rs:700-710). An identity that is stored but does not load is not a reason here: parsing it
on every page is M4's call (Open Questions).

*Alternatives:* the mark only (rejected: a restored or imported TV without an identity needs the
same action and would stay unmarked until M3a's first attempt); a `Text` from the store (rejected:
the store has no catalogs).

### D4 A check of the TVs of a backup

A pure function of the store, `check_backup(tvs: &[Tv]) -> Result<(), BackupRefused>`, for M4's
`DeviceSetup::check_restore`. It runs after the SDK has read the text with the record's lenient
reading (M3b D3) and checked the list and its ids.

- **Every stored identity loads** (`StoredIdentity::load`). A TV without an identity passes: a
  backup without identities, such as the Python driver's `config.json` pasted as a backup (M3b
  design, D5), restores TVs that are then paired.
- **Values in range as the record reads them.** The record reads a value out of range as its
  default (`volume_step` outside 1–50 is 10; M3d adds `long_press_ms` the same way), so the check
  sees only values in range and refuses none: the spec "A backup of another version of the driver
  can be restored" requires that such a backup is restored. A test pins this: a backup with
  `volume_step: 99` passes and reads 10.
- **The error names the TV, never a value**: its name and identifier and the kind of problem
  (`BackupProblem::IdentityDoesNotLoad`, `#[non_exhaustive]`); `Display` names no part of the PEM
  text, and `source()` is the protocol crate's error, which names the part that failed and never
  quotes the text. M4 turns it into a message of its catalog with `SetupError::invalid_input`.
- The first TV in the order of the backup that fails is reported, as the SDK shows one message.

Whether M4 plugs the check in, and its message, are M4's: a refused restore is visible, so it goes
into M4's spec delta. Without it a TV whose identity does not load is restored and then not
connected (M3a logs it), as M3b D4 describes today.

*Alternatives:* check in the record's `Deserialize` (rejected by M3b D4: a broken identity must not
make a whole file unreadable); collect every failing TV (possible later; one message is what the
SDK shows).

### D5 The backup note: no override in M4

The SDK's `setup.devices.backup.note` now says, in all its catalogs, that the text can contain
credentials such as passwords or pairing keys and is to be kept private. M3b D12 planned that M4
overrides it through `DeviceSetupFlow::with_texts`; that is no longer needed, and M4 keeps the
SDK's note. The restore note is the SDK's as well. M3b's design (D12, SDK gaps, risks) is updated
to say so; the change is merged but not archived, so its design is still the plan M4 reads.

### D6 Artwork stays for M7

SDK ADR 0011's artwork is available at the new pin for M7 (app icons, D-AM-7) behind the features
`artwork` and `artwork-download`. Nothing is enabled or written now. PLAN.md's M7 row records that
the pinned SDK has it.

### D7 The plans that waited for the SDK

- M3a's design: D4, D13, "What the SDK does not provide" and the Open Question about #169 say that
  the policy is the SDK's (with this change) and that the mark can be shown (D-DS-15, M4).
- M3b's design: D12, its SDK gaps and its two risk lines (D5 here; #167 resolved by D4 here).
- PLAN.md: the Open tasks row "Open dispositions" and the progress row of stage 2 say that
  D-DS-15 is unblocked and resolved by M4 with its spec delta; the M4 row of Stage 4 names the
  attention mark and the restore check; the M7 row names SDK ADR 0011 on the pinned SDK.

### Bounds

None new. `check_backup` loads each identity of a backup once; a backup is at most the 256 KiB the
SDK accepts in a setup message, which bounds the number of identities. The retry policy's bounds
are the SDK's and the same as before: delays from 0.5 s to 30 s, at least 50 ms between attempts.

### What the SDK does not provide

- **Its random source for the delays is private.** The machine keeps its own (the same method, a
  seeded `RandomState`), and the policy takes it as `sample`, as the SDK designed `delay` to be
  tested. Not a gap that needs an issue.
- **`RetryPolicy::delay` panics on a sample that is not a number**, though its docs promise the
  nearest end for values outside `0.0..1.0`. The driver's sources never produce one; the machine's
  guard (D2) keeps an injected one from panicking. Reported to the SDK maintainers with this
  change's pull request; no blocker.
- Nothing else: `attention`, `check_restore` and the backup note are what #166, #167 and #168
  asked for.

## Risks / Trade-offs

Failure Mode Analysis (the TV connection and its reconnect, pairing identities, the setup flow):

- [The SDK changes its policy's numbers in a later update] → The machine follows it, as the
  supervisor's drivers do; the test of D2 that compares the SDK's numbers with the spec fails and
  makes the difference a review item against `connection-lifecycle`.
- [An injected random source yields `NaN`] → Taken as `0.0` by the machine (D2); a test.
- [The SDK's `delay` and the copy differ in an edge] → The copy's `max(MIN_GAP)` is not needed:
  `delay(failed ≥ 1)` is at least 0.4 s; the machine keeps its explicit gaps (`machine.rs:731`,
  `:1031`, `:1372`). The machine's table tests run unchanged.
- [The new SDK revision changes a behaviour the driver relies on] → The full test suite with the
  the SDK's test client, three runs; the SDK's own changes are additive and listed in the CSA.
- [The artwork code grows the binary] → Not compiled without the feature; measured (Migration
  Plan).
- [A backup's identity loads but the TV rejects it] → Not the check's: only the TV knows; M3a
  verifies and marks it (M3a D5), and `attention` then shows it.
- [The check's error leaks a secret] → It names the TV and the problem kind only; the protocol
  crate's error never quotes PEM text; a test asserts the error text contains no part of the key.
- [A restored TV without an identity is unmarked until M3a runs] → `attention` reports
  `NotPaired` from the record itself (D3).

## Migration Plan

Nothing stored changes, so nothing migrates and a rollback is a revert of the pull request.

Verification target:

- **Unit tests:** the policy's numbers against the spec (`retry.rs`); the machine's existing table
  and property tests on the SDK's policy, plus the `NaN` sample; `Tv::attention` for each
  combination of mark and identity; `check_backup` with no identity, a loading PKCS#1 and PKCS#8
  identity, a broken one in the second TV (named, no value in the text), and a value out of range
  that passes.
- **SDK setup test:** `tests/backup.rs`'s test setup wires `check_backup` into `check_restore` and
  `Tv::attention` into `attention` with fixed texts, and the SDK's test client shows a refused
  backup page again with nothing replaced and a marked TV on the device page. This proves that the
  helpers fit the SDK's hooks; M4 builds its own `DeviceSetup`.
- **The suite three times**, clippy, fmt, header check, `cargo deny`, the parent manifest check,
  and the licence list unchanged.
- **Binary size:** host release build of `intg-androidtv` after the implementation, compared with
  the numbers of D1; a growth beyond the SDK's 16 KB plus the helpers is explained in the pull
  request.
- **Device checks:** none beyond the existing ones of M3a: the behaviour does not change.

## Open Questions

- An identity that is stored but does not load is not a reason of `Tv::attention` (D3): M3a logs it
  and keeps trying (`machine.rs:332-335`), and with D4 in M4 a restore cannot bring one in. Whether
  the setup page should also parse each identity is M4's to decide; it adds a variant to the
  `#[non_exhaustive]` enum, nothing else here changes.

## Deviations found while implementing

**Decided while implementing, within the design:**

- **The guard test of M3a allows the import of the SDK's retry policy** (D2). The test
  `tests/machine_has_no_io.rs` (M3a design D1, D2) fails on any line of `src/device/machine.rs` or
  `src/device/retry.rs` that names `ucr_integration`, to keep I/O and the SDK out of the machine.
  `RetryPolicy` is a pure type without I/O (the SDK's docs say so), so the test now allows exactly
  the line `use ucr_integration::supervisor::RetryPolicy;` and nothing else of the SDK; every other
  word it forbids stays forbidden.
