# Proposal

## Why

The SDK answered four of the issues the plans of M3a and M3b filed (integration-rust-sdk#166,
#167, #168, #169) and gained the artwork of SDK ADR 0011. The driver still pins `b4295f0`, so
M3a keeps a copy of the supervisor's retry policy, M3b's design plans an override of the backup
note, and the mark "needs pairing" (D-DS-15) cannot be shown. Updating the pin now, before M3c
and M4 build on the store and the device task, lets them use the SDK's types from the start.

## What Changes

- **The SDK pin.** `ucr-integration` and `ucr-integration-testing` move from `b4295f0` to
  `54b7799` (integration-rust-sdk `main`, 2026-12-17), one revision for both. No breaking change
  for the driver: it builds and its tests pass on the new revision unchanged. The SDK's new
  dependencies (`hyper`, `image`, `reqwest` and others) belong to its optional features
  `artwork` and `artwork-download`, which the driver does not enable: no new crate in the build.
- **The retry policy is the SDK's.** The device task's connection machine (M3a) takes its delays,
  the gap between attempts and the rule of a stable connection from the SDK's
  `supervisor::RetryPolicy` (#169) instead of its own copy of the numbers. The machine keeps its
  injected random source for the shortening of a delay. The behaviour does not change.
- **Two pure helpers in the store for the setup of M4.**
  - Why a configured TV needs the user: a typed reason from what the record holds (the mark
    "needs pairing" that M3a sets, or no stored identity), for the SDK's
    `DeviceSetup::attention` (#166). The texts are M4's.
  - A check of the TVs of a backup before a restore replaces the configured TVs: every stored
    identity loads. It names the TV, never a value, for the SDK's `DeviceSetup::check_restore`
    (#167).
  Neither is called by the driver yet: the driver has no `DeviceSetup` until M4.
- **Plans brought up to date.** M3b's design no longer plans an override of the backup note: the
  SDK's note now warns that a backup can hold credentials (#168). M3a's design and the migration
  plan record that D-DS-15 is unblocked and that M4 carries its spec delta, and that the SDK's
  artwork (ADR 0011) is available for M7.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

None. Nothing a user, a Remote or a TV can observe changes in this change: the retry policy has
the same numbers, and the helpers are not called until M4. The visible behaviour they enable (the
mark on the setup's device page, a refused restore) is M4's spec delta, with D-DS-15. The
change's `.openspec.yaml` sets `skip_specs: true`.

## Impact

- **Code.** `Cargo.toml` and `Cargo.lock` (the pin); the driver crate's
  `src/device/retry.rs` and `src/device/machine.rs` (the policy); a new pure module in
  `src/store/` with its tests.
- **Docs.** `openspec/changes/device-store/design.md` (D12, SDK gaps, risks) and
  `openspec/changes/device-connection/design.md` (D4, D13, SDK gaps, open questions): both
  changes are merged but not archived, so their designs are still the plans M4 and M3c read.
  `docs/specs/rust-migration/PLAN.md`. `CHANGELOG.md`.
- **Integration API.** Unchanged: the SDK at `54b7799` still speaks the Integration API 0.20.1
  through `uc_api` `v0.24.0`. The messages the driver uses do not change.
- **Dependencies.** No new dependency. The SDK's revision changes; its licence (MIT OR
  Apache-2.0) does not. The list of third-party licences stays the same.
- **Existing installations.** Nothing stored changes: the record of a TV, its identity and its
  entity identifiers are read and written as before.
