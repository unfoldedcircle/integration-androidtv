# Design

## Context

See proposal.md for why. The model is the archived change `sdk-update`
(`openspec/changes/archive/2026-12-17-sdk-update/`): one SDK revision for the driver and its
tests, each SDK change with what the driver does about it. Constraints: ADR 0002 (what the SDK
does not provide is asked for, not worked around), ADR 0003 (one machine without I/O per TV, the
SDK's device lifecycle without its `Supervisor`), disposition D-CL-1 of the baseline ("Fix, in the
SDK"), and the designs of the merged, not yet archived changes `device-connection` (D-CL-1 in "What
the SDK does not provide"), `voice-assistant` (D6) and `shield-apps` (D6, D8, "What the SDK does not
provide"), which are edited in place before the first release.

### Current State Analysis

Measured against `rust` at `3ec9b75` (#277) and the SDK `integration-rust-sdk` at `a27ce7a`
(pinned) and `c2158c2` (target, `main` of 2026-12-19). There is no Python code to replace: this
change follows the SDK.

**The pin.** `Cargo.toml:53-54` pins `ucr-integration` and `ucr-integration-testing` to
`a27ce7a47fd7652c90cc3dc92a66b20e8fbf1fa0`. The driver crate uses `ucr-integration` with
`journald`, `artwork` and `artwork-download` (`crates/intg-androidtv/Cargo.toml:24`) and adds
`testing` for its tests (`:30-31`).

**What the SDK gained** (`git log a27ce7a..c2158c2`, thirteen commits; its `CHANGELOG.md`):

| SDK | Commit | What | For the driver |
|---|---|---|---|
| #192 (PR #203) | `5e6d57c` | A command waits while its device connects: `IntegrationBuilder::connect_wait`, 1.5 s by default, zero turns it off; a request that ends a standby tells the driver of the wake before its command reaches the handler | **Adopted** (D1): fixes #108; the default is kept |
| #194 (PR #202) | `a06fada` | `DeviceSetup::action_applies(&self, action, device)`: the device page of an own action lists only the devices it applies to; the menu leaves the action out when it applies to none | **Adopted** (D3): `pair_shield` applies to SHIELDs only |
| #182 (PR #195) | `f7bee3f` | `RemoteSimulator` is `TestRemote`, `RemoteSimulatorBuilder` is `TestRemoteBuilder`, `SimulatorError` is `TestRemoteError`; the old names are deprecated aliases | **Adopted** (D5): every use renamed |
| #183 (PR #201) | `7c2ec54` | `DeviceStore::settled()`; the standard setup flow waits for it, at most 5 s, before it ends a setup that changed the list | **Nothing to do** (D4): the registry follows `changes()` |
| #191 (PR #200) | `f8e62f5` | `RetryPolicy::random_delay(failed)`: the delay with a random sample, as the supervisor waits | **Nothing to do** (D6) |
| #193 (PR #204) | `c2158c2` | `ArtworkStore::keep(source)`, `remove(key)`; `clear` removes the kept images of its scope; `ArtworkConfig::kept_size_mb`, 10 MB by default | **`shield-apps` phase 7** (D7), the next pull request |
| #184 (PR #199) | `40be6a3` | A simple command name over 20 characters is logged once per entity with its id, again only when the entity's long names change | Nothing to do: fewer repeated warnings for a profile with long names |
| #185 (PR #196) | `ce0d826` | The built-in `mdns_sd` level of `logging::init` never raises the log level | Nothing to do: the driver uses `logging::init` (`src/main.rs:26`) |
| #186, #187 (PR #197, #198) | `7289c95`, `646e921` | Journal records written without copies; an entity command's params moved, its lane built only for holds | Nothing to do: less work per command and per log line |
| — (PR #206) | `8174dca` | The SDK's own device tests use `TestRemote` | Nothing |
| — (PR #190, #188) | `189acc7`, `ac46e54` | OpenSpec 2.4.1 and a CI action in the SDK | Nothing |

**Breaking changes: none for the driver**, but the rename warns: with only the pin changed, the
workspace builds and every test passes; `cargo clippy --all-targets -- -D warnings` fails on each
use of the deprecated test-client names (about 100 in 18 test files and `src/entities/mod.rs`).
`Cargo.lock` changes in its two `source` lines only: no crate is added or removed.

**What the driver reports about its connections.** The device task sends each `Link` of the
machine to the SDK with `DeviceHandle::set_connection` (`src/device/task.rs:1108-1120`): `Connecting`
when an attempt starts (`src/device/machine.rs:907`), `Connected` when the session is ready
(`:1117`), `Unreachable` after a failed attempt (`:922`), `Disconnected` or the last settled state
when nobody uses the TV (`:996-1012`, standby). The machine never repeats a value it sent before
(`:860-865`). The registry reports `Unreachable` for a TV whose task ended (`src/device/registry.rs:369`).

**Commands before #192.** A key press that wakes the Remote arrives before `exit_standby`; the SDK
ended the standby and handed the command to the driver at once, before the device task had even
seen the wake, and the button's handler answered `NotConnected` (503) (`src/device/commands.rs:281`).
The open change `device-connection` records D-CL-1 as "answered 503 by the spec; the SDK makes the
device wanted, so the driver connects" (`design.md:546-548`).

**Voice.** `CONNECT_LIMIT` is 3 s (`src/entities/voice/mod.rs:32`), the wait of a voice start for
the TV's connection (`voice-assistant` D6). A voice start is not an entity command: the SDK's
`VoiceHandler` gets it directly, and the SDK's new wait does not apply to it.

**`pair_shield`.** `TvSetup::menu_actions` returns `pair_shield` only while `devices.all()` holds a
SHIELD (`src/setup/mod.rs:165-174`); the SDK's device page of an own action lists every configured
TV, and choosing one that is not a SHIELD ends with `error.not_shield` (`src/shield/setup.rs:178-185`;
`shield-apps` D8 and "What the SDK does not provide").

**The followers of the device store.** The registry follows `TvStore::changes()` in its loop and
asks for the next change after it applied one (`src/device/registry.rs:161-182`); the deletion of
the Python driver's files follows it the same way (`src/store/python.rs:491-493`). No other code
holds a `DeviceChanges`.

**The retry policy.** The machine takes its delays from `RetryPolicy::delay(failed, sample)` with a
`sample` injected into the machine (`src/device/retry.rs:15`, `DeviceTask::with_jitter`), so that
the machine stays without I/O and its tests are deterministic.

## Goals / Non-Goals

**Goals:**

- One SDK revision for the driver and its tests, with every deprecation resolved.
- #108 fixed through the SDK, with a scenario in `connection-lifecycle`, tests with the SDK's test
  client and a device check for the maintainers.
- Voice waits as long as the SDK holds a command.
- The device page of "Pair the apps of a SHIELD" lists only SHIELDs.
- The open changes that described what the SDK lacked say what it now provides.

**Non-Goals:**

- The SHIELD's banners (`shield-apps` phase 7, the next pull request), though the SDK at the new
  pin has #193.
- A change of the machine: it reports its states as before.
- Archiving `device-connection`, `voice-assistant` or `shield-apps`.

## Decisions

### D1 #108: the SDK holds the command; the driver keeps the default wait

The driver does not call `IntegrationBuilder::connect_wait`: the SDK's default, 1.5 s, is what the
maintainers chose for the SDK ("longer makes the Remote show a timeout"), and a driver value would
be a second place for the same number that does not follow a later SDK decision. A comment at the
builder in `src/main.rs` says that the default is kept on purpose and why.

What the SDK needs from the driver, and the driver already does (CSA): a connection report before
the command (the SDK does not hold a device whose driver never reported), `Connecting` while an
attempt runs, and a report of how each attempt ended. With them, a command that wakes the Remote
is held until the TV is `Connected` (the handler sends the key), `Unreachable` (the handler answers
503 at once), or until 1.5 s have passed (503). The machine's rule that a command is never kept to
be sent later is unchanged: the SDK holds the command before the driver sees it.

A command for a TV that is `Connecting` while a Remote uses it, without a wake, is held the same
way: the attempt that a loss or a found address started.

*Alternatives:* set `connect_wait(1500 ms)` explicitly (rejected: a copy of the SDK's number); a
wait of the driver's own in the button and media-player handlers (rejected by D-CL-1 and ADR 0002:
the SDK's place, and now the SDK's).

### D2 Voice waits 1.5 s

`CONNECT_LIMIT` becomes 1.5 s (decided by the maintainers on 2026-12-19, to match the SDK's wait; 3
s may show timeouts on the Remote). The SDK's wait does not cover a voice start, which is not an
entity command, so the driver's own wait (`voice-assistant` D6) stays, with the shorter limit. The
change `voice-assistant` is amended in place: proposal, design D6 (with the decision and its date)
and the rows that name the limit, the spec delta ("within 1.5 seconds"), task 6.2, and
`docs/settings.md`.

### D3 `pair_shield` applies to SHIELDs only

`TvSetup::action_applies(action, tv)` is `false` for `pair_shield` and a TV that is not a SHIELD
(`is_shield`, the stored manufacturer `NVIDIA`, the test `menu_actions` used), `true` otherwise.
`menu_actions` now returns both own actions always: the SDK leaves `pair_shield` out of the menu
when it applies to no configured TV, which is what the driver did itself before. The SDK shows no
device page when the action applies to one TV only, so with one SHIELD the action pairs it at
once. `error.not_shield` stays as the answer for a TV that is not a SHIELD, a choice the SDK no
longer offers, and for a SHIELD whose service does not offer the apps. `shield-apps` D8, its
"What the SDK does not provide", its risk line, its traceability and its spec scenario "Not a
SHIELD" are amended in place.

### D4 The setup's wait for the followers: nothing to do

Since #183 the standard flow waits, at most 5 s, until each follower of the device store has
applied a change before it ends a setup that changed the list. The registry and the deletion of
the Python files follow the store and ask for the next change after each (CSA), so the wait ends
as soon as the registry has added the entities of a new TV. The setup tests run with the registry
following the store and end as fast as before (no test of `setup_flow`, `setup_pairing` or
`setup_shield` takes 5 s); a follower that stopped asking would show as such a test.

### D5 The test client is `TestRemote`

Every use of the old names is renamed in the tests and the doc comments of the code. In the docs,
the living texts follow: `openspec/config.yaml` (the project context of every artifact), ADR 0003
(with an `Amended` row) and `docs/specs/rust-migration/PLAN.md`, and the open change `shield-apps`,
whose last pull request is still to come. The Current State Analyses and ticked tasks of the other
open changes and `docs/specs/rust-migration/research.md` record the SDK as it was measured and keep
the old name, like the archive.

### D6 `RetryPolicy::random_delay`: nothing to do

The machine is without I/O and gets its random sample injected, so that its tests assert exact
delays (`sdk-update` D2). `random_delay` draws its sample inside the SDK, whose random source stays
private; using it would put randomness into the machine. The driver keeps `delay(failed, sample)`
with its own `jitter()`.

### D7 Kept artwork for `shield-apps`

`ArtworkStore::keep`, `remove`, `clear` of the kept images and `ArtworkConfig::kept_size_mb` are
what `shield-apps` D6 asked for (#193). They are used by phase 7 of that change, the next pull
request, which also sets `kept_size_mb` to the 16 MB of its bounds. Nothing of it is used here.

### Bounds

One, the SDK's: a command for a TV that is being connected waits at most 1.5 s
(`connect_wait`), within the command timeout of 10 s; then the handler answers as before. The
voice start's wait for the connection is now 1.5 s instead of 3 s. The setup's wait for the
followers is the SDK's 5 s.

### What the SDK does not provide

Nothing for this change: #192, #194 and #183 are what the plans and D-CL-1 asked for, and #193
what `shield-apps` asked for.

## Risks / Trade-offs

Failure Mode Analysis (standby and wake, the TV connection, the setup flow):

- [A command that wakes the Remote for a TV that cannot be connected at all, such as one without a
  pairing or without an address] → The machine does not repeat an unchanged state, so the SDK sees
  no report after the wake and holds the command the whole 1.5 s; it is then answered as before
  (409, 503). Bounded and rare (such a TV is marked on the device page); accepted.
- [A TV whose wake-up takes longer than the 1.5 s, such as a SHIELD in the device check 7.1] → The
  key of the waking press does not reach the TV, and the Remote shows no error. Accepted: a longer
  wait would hold every command in standby for too long.
- [A TV that hangs after the wake] → The attempt runs up to 10 s; the command is answered 503 after
  1.5 s and is not sent later (test).
- [A TV that refuses after the wake] → `Unreachable` ends the SDK's wait; 503 at once (test).
- [Two commands in standby] → The SDK keeps their order behind the waiting one (its spec); the
  device task's sequencer is unchanged (ADR 0009).
- [A voice start right after a wake on a slow TV] → Answered "service unavailable" after 1.5 s
  instead of 3 s; the device check V.3 of `voice-assistant` measures the reconnect.
- [The setup waits for a follower that stopped] → At most the SDK's 5 s; no follower of the driver
  stops asking while the store lives (D4).
- [A SHIELD whose stored manufacturer is not `NVIDIA` yet] → Not listed for the action, as it was
  not offered before when no TV reported NVIDIA; the reading at the next connection stores it.

## Migration Plan

Nothing stored changes, so nothing migrates and a rollback is a revert of the pull request.

Verification target:

- **The SDK's test client:** a key press in standby for the simulated TV over TLS that is ready
  800 ms after the wake (200, the key at the TV, after 800 ms); for a scripted TV that hangs after
  the wake (503 after the wait, no key later); for one that refuses (503 before the wait ends).
  With `connect_wait` set to zero for a trial, the first two fail, which shows that they test the
  SDK's wait. The setup tests of `pair_shield`: the menu without and with a SHIELD, the device
  page with two SHIELDs and another TV, the action with one SHIELD and another TV without a device
  page, `action_applies` directly, and `error.not_shield` for a TV given directly. The voice
  timing tests with 1.5 s.
- **The suite three times**, clippy, fmt, docs, the header check, `cargo deny`, the parent and
  OpenSpec version checks, `openspec validate`, and the licence list unchanged.
- **Device check** (tasks): a Remote in standby, a key press that wakes it reaches a TV.

## Open Questions

None.
