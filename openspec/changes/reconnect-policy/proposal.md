# Proposal

## Why

The driver makes the connections of a TV itself, in its own state machine (ADR 0003), but the
delays between its attempts are fixed by the SDK: the machine uses `RetryPolicy::default()` of
`ucr-integration` (0.5 s, doubled per failed attempt, at most 30 s), and the SDK offers a driver
with its own machine no way to choose other values. The maintainers call this a contradiction and
decided on 2026-12-20 that a driver that makes its connections itself chooses its retry
parameters, the SDK's being the default; for this driver, as options of each TV, with defaults of
its own.

## What Changes

- **Three reconnection settings per TV in the advanced setup**, next to the connection wait, for
  expert users: the initial delay (whole milliseconds, 50 to 10000, 500 by default), the maximum
  delay (whole milliseconds, 50 to 300000, 5000 by default, not less than the initial delay) and
  the growth factor (1.0 to 4.0 with one decimal, 2.0 by default). A value outside its range is
  refused on the same page. Not marked as a preview.
- **Every connection of the TV uses them:** the remote service, Google Cast and the SHIELD's app
  service. The random shortening of a delay (up to a fifth), the 50 ms between two attempts and
  the 30 s after which a connection counts as stable stay the SDK's.
- **The maximum delay of every TV becomes 5 seconds by default instead of 30 seconds**, the
  maintainers' decision of 2026-12-20. The initial delay and the doubling do not change.
- **A changed value applies to the next delay**, without a restart and without a new connection.
- **Stored with the TV** as the members `reconnect_initial_ms`, `reconnect_max_ms` and
  `reconnect_factor`, part of a backup.
- **The machine builds the SDK's `RetryPolicy` from the TV's values** instead of using the
  library's default. The SDK gets the setters for this in its change `retry-policy-settings`
  (unfoldedcircle/integration-rust-sdk, planned by the maintainers); this change is implemented
  after that change is merged and pins the SDK revision that contains it.
- **ADR 0003 is amended in place** (before the first release): the machine applies the SDK's
  retry policy with the TV's values, not the SDK's default.
- New texts for the settings page in all 15 languages of the driver.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `connection-lifecycle`: MODIFIED "Failed attempts are retried with a growing delay" (the TV's
  initial delay, growth factor and maximum delay, 0.5 s, 2 and 5 s by default; a scenario with
  other values; Google Cast with the same delays) and "Some attempts are made at once" (its
  scenario no longer waits 30 seconds).
- `driver-setup`: ADDED "The reconnection settings of a TV are set in the advanced setup" and "A
  changed reconnection setting applies without a restart".
- `device-configuration`: ADDED "The reconnection settings of a TV are stored with the TV".

The open change `device-connection` adds two requirements whose scenarios name the 30 seconds of
the SDK's default ("A connection that ends soon counts as a failed attempt", "An address that was
found is tried at once"); its delta is amended in place by the implementation (tasks 5.1), as
`connect-wait` amended `voice-assistant`.

## Impact

- **Integration API.** Unchanged: the SDK at `3c871f4` speaks the Integration API 0.20.1; the
  revision with `retry-policy-settings` is checked for the version (tasks 1.1). The messages the
  driver uses do not change: `setup_driver`, `set_driver_user_data` and `driver_setup_change`
  carry the three new fields of the settings page; `device_state` and the entity states follow
  the connection as before, only with other delays between attempts.
- **Dependencies.** No new dependency. The SDK's revision changes; its licence (MIT OR
  Apache-2.0) does not.
- **Existing installations.** Entity identifiers and pairings do not change. `devices.json` gains
  the three members for each TV. A record without them, or with a value outside its range, reads
  as 500, 5000 and 2.0. So an upgrade keeps the first delays (0.5, 1, 2, 4 s) and shortens the
  longest from 30 to 5 seconds: a TV that cannot be reached is tried about every 5 seconds while a
  Remote uses it, instead of every 30. A TV imported from the Python driver, whose delays were
  fixed in its code and never stored, gets the defaults. An earlier version of the driver keeps
  the members as unknown ones (`device-store` D3) and retries with the SDK's default meanwhile; an
  upgrade reads the kept values again.
- **Code.** `Cargo.toml`, `Cargo.lock` (the pin); `crates/intg-androidtv/src/store/record.rs`,
  `src/setup/settings.rs`, `src/setup/texts.rs`, `src/device/machine.rs`, `src/device/task.rs`,
  `src/device/retry.rs`; `locales/*.json`; the tests.
- **Docs.** `docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md` (amended in
  this plan), `docs/settings.md`, `CHANGELOG.md`, `docs/specs/rust-migration/PLAN.md`, the delta
  of the open change `device-connection`.
