# Tasks

Dependencies: phase 0 first, after M2 (#216) is merged. Phases 1, 2 and 3 can then run in
parallel. Phase 4 needs 3. Phase 5 needs 1 and 2. Phase 6 needs 3. Phase 7 needs 4, 5, 6 **and
M3b's record type** (design D11). Phase 8 needs 7 **and M3b's store**. Phase 9 (device checks)
needs 8 **and the first build with M3c's entity** (design D15). Phase 10 comes last.

File ownership, so parallel worktrees do not collide: phase 1 owns
`crates/androidtv-remote/src/session.rs`; phase 2 owns `crates/fake-tv/`,
`crates/androidtv-remote/tests/fake_tv.rs` and the `members` list of the root `Cargo.toml`;
phases 3 and 4 own `crates/intg-androidtv/src/device/machine.rs`, `src/device/retry.rs` and
`tests/machine_has_no_io.rs`; phase 5 owns `src/device/network.rs` and `tests/network.rs`; phase
6 owns `src/device/commands.rs` and `src/device/view.rs`; phase 7 owns `src/device/task.rs`,
`src/device/mod.rs` and `tests/device_task.rs`; phase 8 owns `src/device/registry.rs`,
`src/lib.rs`, `src/main.rs` and `tests/registry.rs`. Phase 0 owns
`crates/intg-androidtv/Cargo.toml`; a later phase that needs another dependency adds it in its own
line.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo test --locked` and `cargo deny check licenses sources` passing. Paths below are
relative to `crates/intg-androidtv/` unless stated.

## 0. Start on M2

- [x] 0.1 Start from `rust` after M2 (#216) is merged; add to `crates/intg-androidtv/Cargo.toml` `androidtv-remote` (workspace), `tokio` features `sync` and `time`, and as development dependencies `proptest` (workspace, MIT OR Apache-2.0) and `tokio`'s `test-util`; verify `cargo build --locked -p intg-androidtv` passes and `cargo tree -p intg-androidtv -e normal` lists no new crate outside the workspace and the SDK.

## 1. A request handle on the session (protocol crate)

- [x] 1.1 Add `Session::requests()` returning a cloneable handle with `key` and `launch_app` over the session's existing command queue (design D10); requests after the session ended fail as they do on `Session`; verify with tests against the simulated TV: a key sent through a clone arrives while another future waits on `closed()`, and a request through a clone after the TV closed the connection returns a lost connection.

## 2. The simulated TV as a test crate

- [x] 2.1 Move the simulated TV out of `crates/androidtv-remote/tests/fake_tv.rs` into a new workspace crate `crates/fake-tv` (`publish = false`, development use only, MPL-2.0 headers): the remote service (accept, reject the identity with a chosen alert, close after a time, report power, app and volume, record received keys and app links) and the pairing port (present a certificate with a chosen name and MAC); the protocol crate's tests use it as a development dependency; verify every existing test of `cargo test --locked -p androidtv-remote --test fake_tv` passes unchanged in what it checks.

## 3. The machine: remote connection and retry policy

- [x] 3.1 Create `src/device/retry.rs` with the policy of design D4 (`delay(failed, jitter)`, initial 0.5 s, maximum 30 s, jitter up to a fifth, 50 ms gap, 30 s stable) and the production jitter source from `RandomState`; verify with a table test taken from the SDK supervisor's documented numbers (`supervisor.rs:102-112`, `:342`) and a property test that every delay lies in `[0.8 × d, d]` and never below 50 ms.
- [x] 3.2 Create `src/device/machine.rs` with `Machine`, `Event`, `Effect`, `Target`, the remote states of design D3 and `deadline()` (design D2); implement the rows of D3 for `Use`, `Configured`, attempts, the 10 s limit, `ConnectionEnded` (stable and not stable), `Tick`, `Shutdown` and the `Link` rules of D7 (including `settled` on release); verify with a unit test per row of D3 and per spec scenario of `connection-lifecycle` that the machine decides: "A Remote connects and subscribes", "The Remote wakes up", "Standby during a connection attempt", "Connect requests overlap", "The TV does not answer", "The TV is switched off at the mains", "An attempt that timed out", "Wake-up while waiting", "Recovered at once", "Not recovered", "A TV that drops every connection at once", "Lost soon after a wake", "Standby".
- [x] 3.3 Add `tests/machine_has_no_io.rs`: no file of the machine and the retry policy uses `tokio`, `ucr_integration` or reads a clock; verify it passes and fails when such a line is added.

## 4. The machine: rejection, search, commands, Google Cast, properties

- [x] 4.1 Implement design D5 (classes of `Error::kind()`, `Verifying`, the mark stored and removed, `Stopped`, one attempt after a wake or a new identity); verify with unit tests for "The pairing was removed on the TV", "Rejected while reconnecting", "Another try after wake-up", "The mark is removed", "The link drops during the handshake", "Two TVs swapped their addresses", and a rejection whose verification times out.
- [x] 4.2 Implement design D6 (due after 30 s, every 30 s from the start of the last, one at a time, at most 8 candidates, the address taken only on the own identifier, stored, tried at once, `retry_at_once` during an attempt, a failed search is empty); verify with unit tests for "The router gave the TV a new address", "The network is not ready", "Two TVs with the same name", "Found while waiting", and that a success stops the search and its late results give no effect.
- [x] 4.3 Implement commands (design D9 rows of D3): `Execute` only while connected with that generation, `Answer` needs pairing while stopped or marked and not connected, `Answer` not connected otherwise; verify with unit tests for each state of D3.
- [x] 4.4 Implement the Google Cast part of design D8 (wanted only with the remote connection up and the TV not off; opened on connect and at once on "on"; retried by D4; asleep while off; stopped with the remote connection; no `Link`); verify with unit tests for "Option disabled", "Option enabled", "TV switched on", "Nobody needs the TV", "Google Cast connection lost", "TV without Google Cast", "Attempt limited in time", "Google Cast while the remote connection is lost".
- [x] 4.5 Add property tests (`proptest`) over random sequences of events and time steps for the invariants of the design's verification target: one remote and one Google Cast attempt at a time, ≥ 50 ms between attempts, balanced `Present(Connected)` and `Link(Connected)`, old generations give no effect, no `Connect` while not wanted or stopped without a wake or a new identity, Google Cast only with the remote connection, nothing after `Shutdown`, `deadline()` not in the past; verify `cargo test --locked -p intg-androidtv machine` passes with 10 000 cases.

## 5. The network seam

- [x] 5.1 Create `src/device/network.rs` with the trait of design D1 (`connect`, `identify`, `search`) and the production implementation on the protocol crate (remote port 6466 for `connect`, pairing port 6467 for `identify`, the certificate's `device_id`) and the SDK's discovery (`_androidtvremote2._tcp`, 10 s, one address per service, IPv4 preferred); verify in `tests/network.rs` against `fake-tv`: `connect` returns the device info, the request handle and the state reports; `identify` returns the identifier of the certificate and does not start a pairing; a rejection returns `IdentityRejected`; and with an `MdnsProvider` given to the SDK builder, `search` returns the IPv4 address of each service once and an empty result when the provider fails.

## 6. Commands and the view

- [x] 6.1 Create `src/device/commands.rs` with `DeviceCommands`, `Command` and `CommandError` of design D9 (queue of 8 with `try_send`, reply within 12 s, a dropped reply is `NotConnected`, a closed queue is `Stopped`); verify with unit tests: a full queue gives `Busy`, a reply that never comes gives `NotConnected` after 12 s of paused time, a stopped task gives `Stopped`.
- [x] 6.2 Create `src/device/view.rs` with the `TvView` trait (`connected`, `report`, `ended`, `released`) and the `DeviceHooks` trait (`added`, `updated`, `removed`, `view`) of design D12 and D13, documented for M3c; verify `cargo doc --no-deps -p intg-androidtv` builds without warnings.

## 7. The device task

- [x] 7.1 Create `src/device/task.rs` with the task of design D10 on M3b's record type (the target conversion with the identity fingerprint, the inputs to events, the coalesced `Use`, the effects executed in order, the 5 s store limit, `Stopped` from the SDK ends the task, Google Cast passed as off); verify with a unit test that every `Effect` variant is executed, and a test that the fingerprint and the identity never appear in the log at trace level.
- [x] 7.2 Add `tests/device_task.rs` with the scripted network, test entities (a `Sensor` and a `Button` that sends a key through `DeviceCommands`, design D15) and the SDK's `RemoteSimulator`, paused time only around the waits; verify: connect at subscription; loss after a stable connection and the immediate reconnect without `UNAVAILABLE`; loss soon after connecting gives `UNAVAILABLE` and the next attempt after about 0.5 s; an unreachable TV is retried at 0, 0.5, 1, 2, 4 s and then up to every 30 s; `enter_standby` during an attempt stops the attempts; standby while connected keeps the entity state; a rejected identity stores the mark, makes no further attempt and one after `exit_standby`; another device at the address is not marked and the TV is found again; the search after 30 s stores the new address and connects at once; a report of an old session after its loss changes nothing; two TVs, one unreachable, the other connected and its button answers 200; button results 503 while connecting and 409 while marked; a new identity in the record reconnects at once.
- [x] 7.3 Add to `tests/device_task.rs` the tests against `fake-tv` over TLS with the production network (no paused time, waits of at most a few seconds): connect, a button press arrives as a key at the TV, the TV closes the connection and the task reconnects, the TV rejects the identity and the mark is stored.

## 8. The registry and the driver

- [x] 8.1 Create `src/device/registry.rs` with the registry of design D12 on M3b's store (`Added`, `Updated`, `Removed`, hooks, restart of a panicking task at most 3 times in 10 minutes, `stop()` within 2 s); verify in `tests/registry.rs` with the SDK's test client and a store in a temporary directory: a TV added to the store gets an SDK device and a task; an address changed in the store reaches the task; a removed TV closes its connection and its device is removed ("The TV is removed"); a task that panics is restarted and the fourth panic leaves the TV unreachable; `stop()` closes all sessions of `fake-tv` within 2 s.
- [x] 8.2 Start the registry in `src/main.rs` on the store M3b opens, with hooks that add no entity, and stop it after `run_until` returns; export the device module from `src/lib.rs`; verify the existing test `tests/remote.rs` still passes and a new test that the driver starts and stops with two stored TVs and no network ("The driver starts without the network and without a TV").

## 9. Device checks

Run by a maintainer on the first pre-release that contains this change and M3c's entity (design
D15), on **NVIDIA SHIELD**, **onn** and **Chromecast with Google TV**, each with its Android TV /
Google TV version and the Remote's firmware noted in the pull request. The log is taken at the
`debug` level. These checks also complete the verification of ADR 0003 on a Remote.

- [ ] 9.1 Standby and wake of the Remote: the connection is closed in standby and no attempt is made; after the wake the TV is connected again within a second; the entity never shows "unavailable".
- [ ] 9.2 The TV switched off at the mains for two minutes: the entity becomes "unavailable" after the first failed attempt; the attempts follow the delays of design D4 (log); the TV is connected within 30 s of being back.
- [ ] 9.3 Network loss: unplug the TV's network for 5 s and for 60 s: the 5 s case recovers, with "unavailable" only if the immediate attempt fails; the 60 s case starts a search after 30 s (log) and recovers after the network is back.
- [ ] 9.4 A new IP address: give the TV another address in the router and restart it: the search finds it by its certificate, the address is stored and kept after a restart of the driver.
- [ ] 9.5 Pairing reset: clear the storage of "Android TV Remote Service" on the TV: the TV is marked as needing pairing, no further attempts in the log, one attempt after the next wake of the Remote, the mark kept after a restart of the driver; record the alert the TV sends.
- [ ] 9.6 Discovery on the Remote: a TV whose address changed is found again through the SDK's discovery (how the SDK searches is its own question, 2026-12-17).

## 10. Records

- [x] 10.1 `CHANGELOG.md`: an entry under "Unreleased", "Added": the Rust preview connects to configured TVs while a Remote uses them, reconnects with one retry policy, finds a TV at a new address by its certificate and marks a TV whose pairing was removed; verify the entry follows Keep a Changelog.
- [x] 10.2 Ask the SDK maintainers whether the SDK can expose the supervisor's retry policy as a type (design "What the SDK does not provide"), and record the issue link in `design.md`; verify the link is in the design. Filed as [integration-rust-sdk#169](https://github.com/unfoldedcircle/integration-rust-sdk/issues/169).
- [ ] 10.3 Feed every deviation found while implementing back into `design.md` and, where behaviour changed, into the spec delta, in the same pull request; record the results of phase 9 in the pull request; verify `npx @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive` passes.

## Workflow follow-up

- Merge the implementation pull request after review; the device checks of phase 9 may complete
  with M3c's pull request and are recorded there if so.
- Archive the change (`openspec archive device-connection`) in its own pull request after that
  merge, naming the implementation pull request.
