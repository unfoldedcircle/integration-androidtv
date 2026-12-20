# Design

## Context

See proposal.md for why. Constraints: ADR 0002 (what the SDK does not provide is asked for, not
worked around), ADR 0003 (one machine without I/O per TV decides everything that is policy; its
decision 4 has the machine apply the retry model of the SDK's `Supervisor`, amended in place by
this change), the open change `device-connection` (D4, the retry policy; its delta adds "A
connection that ends soon counts as a failed attempt"), `cast-media-info` and `shield-apps` (D2
there: Google Cast and the SHIELD's app service retry with the remote connection's policy), and
the open change `connect-wait` (the model of a per-TV option in the advanced setup: store,
settings page, texts, backup, tests).

### Decisions of the maintainers (2026-12-20)

| # | Decision | Where |
|---|---|---|
| 1 | **A driver that makes its connections itself chooses its retry parameters.** The SDK's policy stays the default; a driver can override, each on its own, the initial delay, the maximum delay, the growth factor, the jitter and the stable uptime. The 50 ms between two attempts stays a fixed floor of the SDK. The API stays simple. | "What the SDK does not provide" |
| 2 | **The SDK first.** The SDK change `retry-policy-settings` is planned (unfoldedcircle/integration-rust-sdk#212) and implemented (unfoldedcircle/integration-rust-sdk#213) in integration-rust-sdk; this change is implemented after it is merged. | tasks group 1 |
| 3 | **Three options per TV in the advanced setup**, next to the connection wait, for expert users: initial delay, maximum delay and growth factor. **500 ms, 5000 ms and 2 by default.** The jitter and the stable uptime stay the SDK's. | D3 to D5 |
| 4 | **The specs and ADRs that fix the policy are changed**; ADRs are amended in place before the first release. | spec deltas, ADR 0003, tasks 5.1 |

### Current State Analysis

Measured against `rust` at `e814671` (#285), with the SDK `integration-rust-sdk` at `3c871f4`
(pinned, `Cargo.toml:53-54`). There is no Python code to replace: the Python driver's delays were
fixed in its code (`device-connection` design, CSA) and nothing of them is stored.

**The SDK's policy.** `supervisor::RetryPolicy` (`crates/ucr-integration/src/supervisor.rs:151-157`)
has private fields `initial`, `max`, `min_gap`, `stable_after`, `jitter`; `Default` gives 0.5 s,
30 s, 50 ms, 30 s and 0.2 (`:105-115`, `:159-169`). It offers only getters (`:173-197`),
`delay(failed, sample)` = `initial × 2^(failed−1)`, at most `max`, shortened by `sample × jitter`
(`:205-214`; the doubling is fixed), `random_delay` and `is_stable` (`:217-224`). Only the
`Supervisor` can set the delays: `backoff(initial, max)` (initial below 50 ms taken as 50 ms, max
at least initial) and `stable_after` (`:248-262`). A driver with its own machine can only read
`RetryPolicy::default()`; the SDK's spec `connection-supervisor` "The retry policy can be read"
says that it SHALL NOT be able to change the policy through it
(`openspec/specs/connection-supervisor/spec.md:125-129` of the SDK).

**The machine.** `src/device/machine.rs` imports `RetryPolicy` (`:29`), keeps one in the field
`policy` (`:686-687`), set to `RetryPolicy::default()` in `Machine::new` (`:735-760`, `:741`) and
never changed. All three connections of the TV use it, through the helper `delay`
(`:1662-1667`), which draws the jitter `sample` from the injected source:

- the remote connection: a failed attempt waits `delay(failed)` from the attempt's start
  (`:931-938`); a lost connection is stable or not by `is_stable` (`:1252`) and waits the gap
  (`:1263`) or `delay(failed)` from the loss (`:1271`);
- Google Cast: `cast_failed` (`:1651-1660`), stable by `is_stable` (`:1722`);
- the SHIELD's app service: `shield_failed` (`:1848-1853`), stable by `is_stable` (`:1924`).

`min_gap` guards every start (`:891-894`, `:934`, `:1586-1589`, `:1793-1796`). The delay of a
remote wait is logged at `debug` as `Notice::Delay` ("the next attempt waits",
`src/device/task.rs:1814`). The machine's tests take the policy from `policy()` =
`RetryPolicy::default()` (`machine.rs:1976-1979`) and tables of the delays 500 … 30000
(`:2554-2592`); "An attempt that timed out" relies on a delay of 16 s (`:2606-2617`), "Wake-up
while waiting" on the maximum (`:2631-2641`). `src/device/retry.rs` keeps only the jitter source;
its test `the_sdk_policy_has_the_numbers_of_the_spec` pins the SDK default to the living spec
(`:29-48`). `tests/device_task.rs:257-301` checks the delays 0.5 … 30 s through the task and the
search after 30 s. `tests/machine_has_no_io.rs:24-27` allows the machine to import `RetryPolicy`.

**How a stored TV reaches the machine.** `Target` holds what the machine needs of the record as
plain values, `PartialEq, Eq` (`machine.rs:93-125`). The task builds it in
`Identities::target` (`src/device/task.rs:517-583`) at the start (`:194-199`, `Machine::new`)
and at every change of the record it gets from the registry (`registry.rs:220-229`,
`send_replace` at `:227`); a target equal to the last one gives no event, another one gives
`Event::Configured` (`task.rs:911-920`). `Machine::on_configured` compares the old and the new
target (`machine.rs:1029-1093`); only another identity, address, option "voice" or SHIELD pairing
acts.

**The options of a TV, the model.** `DEFAULT_CONNECT_WAIT_MS` and `CONNECT_WAIT_MS`
(`src/store/record.rs:33-38`); `Options` (`:230-247`, `Copy, Eq`) with a getter and a setter that
turns a value out of range into the default (`:296-312`); the member `connect_wait_ms`, written
always (`:779`, `:802`, `:838`), read by `take_millis`, a reader of whole milliseconds in a `u16`
range (`:735-763`, `:880-881`). `Tv::changed` reports any change of the options as `entities`
(`:536-550`). The Python import starts from `Options::default()` (`src/store/python.rs:623`). The
settings page: `Value::Number(u16, u16, u16)` for a whole number (`src/setup/settings.rs:43-50`),
the field `connect_wait` after the long-press duration (`:113-120`), every number field with
step 1 and no decimals (`:164-170`); `apply` keeps a value the page did not send and refuses one
out of range (`:194-229`), with `millis` for `u16` (`:235`). The SDK's `Field::number` takes
`f64` for the value, the bounds and the step, and a number of decimals
(`crates/ucr-integration/src/setup/form.rs:143`, `:271-296` of the SDK). Texts:
`src/setup/texts.rs:104-107`, `:203-204`; `locales/*.json`, 15 catalogs. The backup carries the
record (`tests/backup.rs:403-455`).

**Docs.** `docs/settings.md:41-44` (the connection wait in the advanced setup);
`CHANGELOG.md` "Unreleased", "Added": "reconnects with one retry policy: at once after a wake,
then with growing delays up to 30 seconds".

## Goals / Non-Goals

**Goals:**

- The delays between attempts are the driver's choice, from the TV's options, with the SDK's
  formula, jitter, floor and stable uptime.
- A TV whose user sets nothing is retried with 0.5, 1, 2, 4 s and then about every 5 s.
- One policy for every connection of a TV; a changed option applies without a restart.

**Non-Goals:**

- A retry formula of the driver's own: the formula stays the SDK's (ADR 0002).
- Options for the jitter or the stable uptime: the maintainers keep them the SDK's (decision 3).
- Other delays for Google Cast or the SHIELD than for the remote connection.
- A driver-wide setting, or a value learned from the TV.
- Changing the search for a new address (after 30 s, every 30 s) or the 10 s attempt limit.

## Decisions

### D1 The machine builds the policy from plain values of the `Target`

`Target` gains the three values as plain numbers: `reconnect: Reconnect { initial: Duration, max:
Duration, factor_tenths: u8 }`, filled by `Identities::target` from the record's options.
`Machine::new` and `on_configured` build the SDK's policy from them:

```rust
RetryPolicy::default()
    .with_backoff(reconnect.initial, reconnect.max)
    .with_factor(f64::from(reconnect.factor_tenths) / 10.0)
```

The machine keeps it in its field `policy`, as today; the three users and every `min_gap` and
`is_stable` stay as they are. The factor is carried in tenths so that `Target` stays `Eq`: the
task compares targets to send `Configured` only on a change (CSA), and `RetryPolicy` holds `f64`
and is only `PartialEq`.

Why in the machine and not in the registry or the task:

- **One path for a change.** The record already reaches the machine as a `Target` at the start and
  at every change; the reconnection values ride on it, and the comparison of targets makes a
  change one `Configured` event. Nothing new connects the registry and the machine.
- **The machine owns the policy** (ADR 0003 decision 1). Building the policy there keeps the
  choice of the delays with the code that applies them, and the machine stays without I/O:
  `RetryPolicy` is a pure type of the SDK that it imports already (`tests/machine_has_no_io.rs`).
- **Testable as plain values.** The machine's tests set a `Reconnect` in the target, without a
  record.

*Alternatives:*
- **The registry builds the policy** and sends it to the task. Rejected: the registry follows the
  store and hands the task the record (`watch<Tv>`); a second channel would carry one value of
  that record, and the registry has nothing else to do with the connections.
- **The task builds the `RetryPolicy` and puts it into the `Target`.** Rejected: the target would
  no longer be `Eq`, and the SDK's builder would sit in the task, which holds no policy (ADR 0003
  decision 3).
- **`Option`s for each value, `None` for the SDK's default** (as the SDK's API allows). Rejected:
  the driver's defaults differ from the SDK's (5 s, not 30 s), and the settings page shows a
  number; one meaning for the stored number is simpler, as `connect-wait` D1 decided for the
  wait.

### D2 A changed value applies to the next delay

`on_configured` builds the policy anew when `reconnect` differs from the old target and does
nothing else for it:

- A wait that runs (the remote connection, Google Cast or the SHIELD in `Waiting`) keeps its end.
  The failure counts stay; the next delay is the new policy's for the same count.
- No connection is closed, no attempt is started, nothing is reported to the SDK.
- Logged at `debug` with the TV and the three values (D7).

*Alternative:* shorten a running wait to the new policy's delay. Rejected: a running wait ends at
the latest after the old maximum (at most 5 minutes), a Remote that leaves standby makes an attempt
at once anyway ("Some attempts are made at once"), and the simple rule is one line to test.

### D3 Ranges and defaults

| Option | Range | Default | Why the bounds |
|---|---|---|---|
| Initial delay | 50 to 10000 ms, whole | 500 | 50 ms is the SDK's floor; 10 s is the attempt limit, and a longer wait is what the maximum is for |
| Maximum delay | 50 to 300000 ms, whole, not less than the initial delay | 5000 | a TV that becomes reachable again is tried within 5 minutes at the latest |
| Growth factor | 1.0 to 4.0, at most one decimal | 2.0 | 1.0 is a constant delay; 4.0 reaches any maximum within a few attempts |

The defaults are the maintainers' decision of 2026-12-20 (decision 3). With them a TV that cannot
be reached is tried at once, then after about 0.5, 1, 2 and 4 s, then about every 5 s, each delay
shortened at random by up to a fifth; the first delays are those of today, the maximum is 5 s
instead of 30 s.

With a factor of 1.0 every delay is the initial delay; with the initial delay equal to the
maximum the factor has no effect. Both are allowed: an expert chooses them.

### D4 Stored as three members

As `connect_wait_ms` (`connect-wait` D3, `device-store` D3):

- `Options` gains `reconnect_initial_ms: u16`, `reconnect_max_ms: u32` and
  `reconnect_factor_tenths: u8`, with getters and one setter for the three,
  `set_reconnect(initial_ms, max_ms, factor_tenths)`: a value out of its range becomes its default,
  then a maximum less than the initial delay becomes the initial delay. Constants
  `DEFAULT_RECONNECT_INITIAL_MS` = 500, `RECONNECT_INITIAL_MS` = `50..=10000`,
  `DEFAULT_RECONNECT_MAX_MS` = 5000, `RECONNECT_MAX_MS` = `50..=300000`,
  `DEFAULT_RECONNECT_FACTOR_TENTHS` = 20, `RECONNECT_FACTOR_TENTHS` = `10..=40`.
- The members `reconnect_initial_ms`, `reconnect_max_ms` (whole numbers) and `reconnect_factor`
  (a number with one decimal, such as `2.0` or `1.5`), written always, after `connect_wait_ms`.
- Read leniently: `take_millis` becomes generic over the width (`u16` and `u32`) with its rules
  unchanged (a whole number, also written as `3000.0`); a factor is a number from 1.0 to 4.0 that
  is a whole number of tenths (`1`, `1.5`, `2.0`; `1.55` is not). Another type, another number,
  a value out of range or none reads as its default; then a maximum less than the initial delay
  reads as the initial delay, the SDK's own rule for such a pair, so the TV behaves as before the
  read.
- The Python import starts from `Options::default()` and so gets the defaults.
- `merge` takes the setup's options; `changed` reports the values as `entities`, as every option;
  nothing reconnects for them (D2).
- A backup carries the members and a restore reads them as the store does.
- An earlier version keeps the members as unknown ones and writes them back.

*Alternative:* the factor as a float in `Options`. Rejected: `Options` is `Eq`, and a stored
`1.5` must compare equal to the page's `1.5`.

### D5 The settings page

Three number fields directly after the connection wait and before the fields of a SHIELD, not
marked as a preview, only in the advanced setup:

| Field | Bounds | Step | Decimals |
|---|---|---|---|
| `reconnect_initial` | 50 to 10000 | 1 | 0 |
| `reconnect_max` | 50 to 300000 | 1 | 0 |
| `reconnect_factor` | 1.0 to 4.0 | 0.1 | 1 |

`Value` gets a kind for a decimal number (value and bounds in tenths, shown with one decimal), and
`Value::Number` holds `u32`, so that 300000 fits. `apply`: a page without a field keeps the stored
value (as the connection wait); a value that is not a whole number, or not a whole number of
tenths for the factor, or out of range, is refused with
`SetupError::invalid_input(settings.reconnect_<field>_range)`; a maximum less than the initial
delay is refused with `settings.reconnect_max_range`, which names both rules. The factor is read
with a decimal point or a decimal comma (`1.5`, `1,5`). The SDK shows the page again and nothing is
stored. Without the advanced setup a TV gets the defaults.

### D6 Texts

Six keys in all 15 catalogs. "Android TV" is never translated. German and French are written with
care, the other 12 are initial translations listed in the implementing pull request for review; no
test counts languages or keys.

| Key | English | German | French |
|---|---|---|---|
| `settings.reconnect_initial` | Initial delay before a new connection attempt to the TV, in milliseconds | Anfängliche Verzögerung vor einem erneuten Verbindungsversuch zum Fernseher, in Millisekunden | Délai initial avant une nouvelle tentative de connexion au téléviseur, en millisecondes |
| `settings.reconnect_max` | Maximum delay between connection attempts to the TV, in milliseconds | Maximale Verzögerung zwischen Verbindungsversuchen zum Fernseher, in Millisekunden | Délai maximal entre deux tentatives de connexion au téléviseur, en millisecondes |
| `settings.reconnect_factor` | Growth factor of the delay after each failed connection attempt | Wachstumsfaktor der Verzögerung nach jedem fehlgeschlagenen Verbindungsversuch | Facteur de croissance du délai après chaque tentative de connexion échouée |
| `settings.reconnect_initial_range` | The initial delay is a whole number from 50 to 10000. | Die anfängliche Verzögerung ist eine ganze Zahl von 50 bis 10000. | Le délai initial est un nombre entier de 50 à 10000. |
| `settings.reconnect_max_range` | The maximum delay is a whole number from 50 to 300000 and not less than the initial delay. | Die maximale Verzögerung ist eine ganze Zahl von 50 bis 300000 und nicht kleiner als die anfängliche Verzögerung. | Le délai maximal est un nombre entier de 50 à 300000, au moins égal au délai initial. |
| `settings.reconnect_factor_range` | The growth factor is a number from 1.0 to 4.0 with at most one decimal. | Der Wachstumsfaktor ist eine Zahl von 1,0 bis 4,0 mit höchstens einer Nachkommastelle. | Le facteur de croissance est un nombre de 1,0 à 4,0 avec au plus une décimale. |

"Delay" (Verzögerung, délai) is kept apart from the connection wait (Wartezeit, attente) next to
it.

### D7 Logging

`debug`: the policy of a TV when its machine starts and when it changes (TV, initial delay,
maximum delay, factor). The attempts are logged as today, so that a device check reads the
delays from the log: those of the remote connection as "the next attempt waits", those of Google
Cast and the SHIELD's app service by their failed attempts ("… cannot be reached", at `debug`
after the first). Nothing new at `info`.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Initial delay of a TV | 50 to 10000 ms, 500 by default | refused on the settings page; read as 500 from a record or a backup |
| Maximum delay of a TV | 50 to 300000 ms and not less than the initial delay, 5000 by default | refused on the settings page; out of range read as 5000, below the initial delay read as the initial delay |
| Growth factor of a TV | 1.0 to 4.0, one decimal, 2.0 by default | refused on the settings page; read as 2.0 |
| Jitter | the SDK's, up to a fifth of a delay | — |
| Least time between two attempts | the SDK's 50 ms, not settable | an attempt is started 50 ms after the end of the last at the earliest |
| Stable connection | the SDK's 30 s | a shorter one counts as a failed attempt |
| Attempts of a TV that cannot be reached | with the defaults about 12 a minute after the first 8 s, one at a time, only while a Remote uses the TV | — |

No queue, buffer or retry is added: the machine still has at most one attempt per connection at a
time, and the delays only change in length.

### What the SDK does not provide

- **A retry policy a driver can set.** `RetryPolicy` has no setters, its doubling is fixed, and
  only the `Supervisor` can set the delays (CSA). Resolved by the maintainers (decisions 1 and 2):
  the SDK change `retry-policy-settings` in unfoldedcircle/integration-rust-sdk, planned in
  unfoldedcircle/integration-rust-sdk#212 and implemented in unfoldedcircle/integration-rust-sdk#213
  (`4889755`, pinned by this change). The API this design relies on, as agreed for both plans and
  as merged (tasks 1.2: no amendment of D1 needed):
  `RetryPolicy::factor()` (2.0 by default); `with_backoff(initial, max)` (initial below 50 ms taken
  as 50 ms, max below initial taken as initial), `with_factor(f64)`, `with_jitter(f64)`,
  `with_stable_after(Duration)`, each returning the policy and leaving the other values at the
  library's default; `delay(failed, sample)` = `initial × factor^(failed−1)`, at most `max`,
  shortened by `sample × jitter`; the 50 ms floor not settable; `Supervisor::policy(RetryPolicy)`.
  The driver uses `with_backoff` and `with_factor` only, always with values in the ranges of D3,
  so the SDK's handling of a factor below 1.0 or not finite does not reach it. As merged, a
  factor below 1.0 is taken as 1.0, `NaN` keeps the factor, and `delay` is never less than 50 ms,
  also with a jitter of 1.0. Nothing of this change is built on a workaround: until the SDK change
  was merged, nothing was implemented.
- Nothing else.

## Risks / Trade-offs

Failure Mode Analysis (the TV connection and its reconnect, the setup flow):

- [The SDK change is late] → Nothing is built; the TVs keep the SDK's 30 s maximum. No workaround
  (ADR 0002).
- [The SDK change comes in another shape] → D1 is amended in place in the implementing pull
  request (tasks 1.2); the specs and the stored members stay.
- [A TV that cannot be reached is tried six times as often as with 30 s] → Only while a Remote
  uses the TV, one attempt at a time, each a TCP connection to one address; in standby nothing is
  tried. The search for a new address stays every 30 s. Accepted by the maintainers with the
  default; a user can raise the maximum per TV.
- [An expert sets 50 ms, 50 ms and 1.0] → An attempt every 50 ms or so to a TV that refuses at
  once, while a Remote uses it: the SDK's floor holds, it is never a tight loop, and the user chose
  it in the advanced setup; `docs/settings.md` says what the values do and that the defaults suit
  most TVs. The 10 s attempt limit bounds a TV that does not answer.
- [A maximum delay of 5 minutes] → A TV that becomes reachable is connected up to 5 minutes later
  while the Remote stays awake; a wake connects at once, and a found address is tried at once.
- [A maximum shorter than the 10 s attempt limit] → A TV that does not answer is tried again 50 ms
  after each attempt that ran out, since a delay counts from the start of the attempt: one attempt
  at a time, mostly waiting. Covered by the spec's scenario "An attempt that timed out".
- [The option is changed while a wait runs] → The wait ends as planned, the next delay follows the
  new values (D2); with a lowered maximum, a wake or the end of the old wait applies it.
- [A change of the options reconnects the TV] → It does not: `on_configured` only replaces the
  policy (D2); a machine test checks that no effect follows.
- [Google Cast or the SHIELD retried by another policy than the remote connection] → One field
  `policy` for all three (D1); a machine test runs each with values other than the defaults.
- [A damaged or edited value in `devices.json` or a backup] → Read as its default, a maximum below
  the initial delay as the initial delay (D4); a backup with it is not refused.
- [A downgrade to an earlier preview] → The members are kept as unknown; the earlier version
  retries with the SDK's 30 s; an upgrade reads the kept values again.
- [A factor entered with a decimal comma, or as `1.55`] → The comma is read as a decimal point;
  `1.55` is refused with the range text and nothing is stored (D5).
- [The open change `device-connection` is archived before this change is implemented] → Its
  requirements then are in the living spec, and this change's delta MODIFIES their scenarios
  instead of amending that delta (tasks 5.1).

## Migration Plan

Upgrade: every stored TV reads 500, 5000 and 2.0; the first delays stay, the maximum becomes 5 s
(proposal, Impact). Nothing else migrates. Rollback: a revert of the pull request; an earlier
version keeps the members.

Verification target:

- **Unit tests:** the record (the defaults; a record without the members; 50, 10000, 300000,
  `3000.0`, 1.0, 4.0, `1.5` and `2` kept; 49, 10001, 300001, 0.9, 4.1, `1.55`, a text and `null`
  read as the default; a maximum below the initial delay read as the initial delay; written always;
  kept next to an unknown member; the setter; the Python import; `merge` and `changed`); the
  settings page (the fields only in the advanced setup, after the connection wait, with the values,
  bounds, steps and decimals; stored; out of range, `1.55` and a maximum below the initial delay
  refused with the range text; `1,5` stored; a page without the fields keeps the values); the
  machine (the TV's policy with the defaults and with 2000, 60000 and 1.5 for the remote
  connection, Google Cast and the SHIELD; "An attempt that timed out" with a maximum of 30 s; a
  `Configured` with other values keeps a running wait, applies to the next delay and has no
  effect; the property test that never two attempts are less than 50 ms apart with 50, 50 and
  1.0).
- **The SDK's test client (`TestRemote`)** with the task and the scripted network: a TV with the
  defaults that cannot be reached is tried at 0.5, 1, 2, 4, 5, 5 … s; a TV with 2000, 60000 and
  1.5 at 2, 3, 4.5 … s; a changed record applies to the next delay without a restart; the setup:
  the advanced settings page shows the fields with 500, 5000 and 2.0, refuses 3000 and 2000 on the
  same page with the message, and stores 60000; the backup: the values through a backup and a
  restore, 900000 read as 5000.
- **The suite three times**, clippy, fmt, docs, the header check, `cargo deny`, the parent and
  OpenSpec version checks, `openspec validate`, and the licence list unchanged.
- **Device checks** (tasks group 7): a TV switched off at the mains with the defaults and with
  2000, 60000 and 1.5; a SHIELD and a Chromecast after a network loss.

## Deviations

Recorded by the implementing pull request.

- **A factor of the page is matched to a tenth up to 0.0001 of a tenth** (D4, D5). The Integration
  API carries the numbers of a settings page as `f32`: the step 0.1 reaches the Remote as
  0.10000000149011612, and a value such as 2.3 as 2.299999952316284. A factor sent back that way
  is read as 2.3; `1.55` and `1.25` are still refused. The same reader serves the record.
- **The bounds, steps and decimals of the fields are checked in `tests/setup_flow.rs`** (tasks
  3.1): the SDK's `Form` cannot be read in a unit test; the unit tests check the values, the order
  and the kinds of the fields, and the setup test checks what the Remote gets.
- **The `debug` line of D7 is written by the device task** when it starts a TV and when the target
  it hands the machine has other reconnection settings. The machine stays without I/O, and a
  `Configured` with other values returns no effect, not even a notice (D2).
- **"A longer maximum" changes the record through the task's watch of the record** (tasks 4.3), as
  the registry does after a change in the store; the device task tests run without a registry.
- **"Found while waiting" of the machine runs with a maximum of 30 s**, as "An attempt that timed
  out", so that the search still runs during a long wait; with the default maximum of 5 s the
  helper that waits for a search passes about ten attempts first.

## Open Questions

None.
