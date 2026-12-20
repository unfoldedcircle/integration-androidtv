# Proposal

## Why

The SDK merged what the maintainers asked of it for the driver: a command that waits while its
device connects (integration-rust-sdk#192, which fixes androidtv #108, disposition D-CL-1 "Fix, in
the SDK"), an own menu action limited to some devices (#194, for `pair_shield`), a setup that ends
after the driver applied the stored devices (#183), kept artwork for images a driver cannot download
again (#193, for the SHIELD's banners) and a test client renamed to what it is (#182). The driver
pins `a27ce7a`, which has none of them. Updating the pin now lets the banners of `shield-apps`
(phase 7) build on #193 and closes #108 without driver code.

## What Changes

- **The SDK pin.** `ucr-integration` and `ucr-integration-testing` move from `a27ce7a` to
  `c2158c2` (integration-rust-sdk `main`, 2026-12-19), one revision for both. `Cargo.lock` changes
  in the two `source` lines only: no new crate.
- **#108 is fixed through the SDK.** A key press that wakes the Remote from standby is held by the
  SDK while the TV connects, at most 1.5 seconds (`IntegrationBuilder::connect_wait`, its default,
  which the driver keeps), and reaches the TV once it is connected. A TV that does not connect in
  that time is answered "service unavailable", as before. The driver already reports each
  connection state, which is what the SDK's wait needs.
- **Voice waits 1.5 seconds instead of 3** for the TV's connection at a start (the maintainers'
  decision of 2026-12-19, to match the SDK's wait; 3 seconds may show timeouts on the Remote). The
  SDK's wait does not cover a voice start, which is not an entity command; the driver's own wait
  stays and is shortened. The open change `voice-assistant` is amended in place.
- **"Pair the apps of a SHIELD" lists only SHIELDs.** The driver answers the SDK's
  `DeviceSetup::action_applies` for `pair_shield` with "is a SHIELD", so the device page of the
  action lists only the configured SHIELDs and the menu leaves the action out without one. The
  open change `shield-apps` is amended in place (design D8, its spec scenario "Not a SHIELD").
- **The test client is `TestRemote`.** Every use of `RemoteSimulator`, `RemoteSimulatorBuilder`
  and `SimulatorError` in the tests is renamed; the old names are deprecated.
- **Recorded, nothing to change:** the setup's wait for the followers of the device store (#183;
  the driver's registry follows the store, so a setup ends at once), `RetryPolicy::random_delay`
  (#191; the machine keeps its injected sample), the logging, performance and test-client changes.
  #193 (`ArtworkStore::keep`, `remove`, `clear`, `ArtworkConfig::kept_size_mb`) is adopted by the
  banners of `shield-apps`, phase 7, in the next pull request.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `connection-lifecycle`: ADDED "A key press that wakes the Remote reaches the TV" (#108, D-CL-1).

The voice wait and the device page of `pair_shield` change the deltas of the open changes
`voice-assistant` and `shield-apps`, which are edited in place before the first release.

## Impact

- **Code.** `Cargo.toml`, `Cargo.lock` (the pin); `crates/intg-androidtv/src/setup/mod.rs`
  (`action_applies`), `src/entities/voice/mod.rs` (`CONNECT_LIMIT`), a comment in `src/main.rs`;
  the tests (the rename, the #108 tests, the setup tests of `pair_shield`, the voice timing).
- **Docs.** `openspec/changes/device-connection/design.md` (D-CL-1), `voice-assistant` (proposal,
  design D6, spec delta, tasks), `shield-apps` (design D8, "What the SDK does not provide", spec
  delta, traceability), `docs/settings.md`, ADR 0003 and `openspec/config.yaml` (the test client's
  name), `docs/specs/rust-migration/PLAN.md` §10, `CHANGELOG.md`.
- **Integration API.** Unchanged: the SDK at `c2158c2` speaks the Integration API 0.20.1 as before.
  The messages the driver uses do not change; `entity_command` sent in standby is now answered
  after the connection instead of at once.
- **Dependencies.** No new dependency. The SDK's revision changes; its licence (MIT OR
  Apache-2.0) does not. The list of third-party licences stays the same.
- **Existing installations.** Nothing stored changes: the records of the TVs, their identities and
  the entity identifiers are read and written as before.
