# Design

## Context

See proposal.md for why. Constraints: ADR 0002 (what the SDK does not provide is asked for, not
worked around), ADR 0003 (the machine never keeps a command to send it later), disposition D-CL-1
of the baseline ("Fix, in the SDK"), the archived change `sdk-update-2` (D1: the driver kept the
SDK's default wait; D2: voice waits as long; device check 7.1), the open change `remote-entity`
(D15, the long-press duration, the model of a per-TV option in the advanced setup) and the open
change `voice-assistant` (D6, the voice start's own wait), which is edited in place before the
first release.

### Decisions of the maintainers (2026-12-20)

| # | Decision | Where |
|---|---|---|
| 1 | **The wait is an option of each TV in the advanced setup**, like the long-press duration: not marked as a preview, a value outside the range refused on the same page, applied without a restart. | D1, D4 |
| 2 | **0 to 5000 ms, 1500 by default**; 0 turns the wait off for that TV. New TVs and TVs imported from the Python driver get 1500. | D2, D3 |
| 3 | **Applied at once:** the driver gives the SDK the TV's value when the TV is added, at the start and when the option changes. It needs a wait per device in the SDK: the maintainers filed unfoldedcircle/integration-rust-sdk#208, "A connect wait per device". | D1, "What the SDK does not provide" |

The device check behind them: on 2026-12-20 a key press that woke the Remote reached a Chromecast;
on a SHIELD TV 2019 (P3430), Android 11, SHIELD software 9.2.2 (33.2.0.382), the key of a quick test
was lost without an error, probably because the SHIELD's wake-up takes longer than 1.5 s
(`sdk-update-2` task 7.1 and Risks).

### Current State Analysis

Measured against `rust` at `9e25bde` (#280), with the living spec of `connection-lifecycle` as
#283 (`62db3cc`) leaves it, and the SDK `integration-rust-sdk` at `c2158c2` (pinned,
`Cargo.toml:53-54`). There is no Python code to replace: the Python driver has no such wait.

**The SDK's wait.** `IntegrationBuilder::connect_wait(Duration)` sets how long a command waits for
its device to connect (`crates/ucr-integration/src/integration.rs:479-491`), 1.5 s by default
(`:103`), zero for no wait; its documentation says that a longer wait makes the Remote show a
timeout. The engine keeps the one value (`engine/mod.rs:197`) and gives each command whose device
is being connected a `ConnectWait` until `now + connect_wait` (`:225-232`). The value is the
same for every device and cannot change after the start. A command is held only for a device that
reported a connection before (`integration.rs:479-487`). `DeviceHandle::set_connection` is the
pattern of a per-device setter: async, `Error::Stopped` only, nothing for a removed device
(`device.rs:212-219`).

**The driver's use.** The builder does not call `connect_wait`; a comment says the default is kept
and voice waits as long (`crates/intg-androidtv/src/main.rs:71-74`). The tests of #108 assume the
default (`tests/device_task.rs:571-670`, `CONNECT_WAIT` at `:577`); they start tasks without the
registry, with devices added directly (`:85`).

**The long-press duration, the model.** `DEFAULT_LONG_PRESS_MS` = 800 and `LONG_PRESS_MS` =
500..=3000 (`src/store/record.rs:26-31`); `Options::long_press_ms` with a getter and a setter that
turns a value outside the range into the default (`:235`, `:273-286`); stored as the member
`long_press_ms` (`:748`, written always, `:770`, `:805`), read leniently by `take_long_press_ms`:
a whole number, also as `800.0`, else the default (`:712-731`, `:845-846`). `Tv::changed` reports
any change of the options as `entities` (`:513-525`). The Python import starts from
`Options::default()` (`src/store/python.rs:189-199`). The settings page shows it as a number field
after the voice option (`src/setup/settings.rs:30-31`, `:102-110`), only in the advanced setup
(`:129-137`); `apply` keeps the stored value when the page sent none and refuses a value outside
the range with `settings.long_press_range` (`:189-195`, `:213-224`). Texts:
`src/setup/texts.rs:104-107`, `locales/*.json` (`settings.long_press`, `.long_press_range`, 15
languages). The backup carries it (`tests/backup.rs:367-400`).

**Where the driver meets the SDK's devices.** The registry is the one follower of the store that
adds and removes devices: `added` calls `add_device` and starts the TV's task
(`src/device/registry.rs:188-215`), `updated` sends the new record to the task and the hooks
(`:217-236`); the stored TVs come first at the start, then each change (`:64-66`, `:164-180`). A
restore replaces the stored TVs and reaches the registry as the same changes.

**Voice.** `CONNECT_LIMIT` = 1.5 s (`src/entities/voice/mod.rs:31-34`); the handler waits that
long for a ready connection before it sends the start (`:129-137`, `:192-199`). `VoiceSessions`
has the TV's id, its commands, the offered profiles and the connection
(`:107-117`), built in `src/entities/mod.rs:218-223`. The entities' configuration, a
`watch<Arc<EntityConfig>>` with the TV's options, is renewed at each change of the record
(`src/entities/mod.rs:119-126`, `:378-392`). The living spec of `voice-assistant` names no wait
("at once", `openspec/specs/voice-assistant/spec.md:71-82`); the open change `voice-assistant`
MODIFIES that requirement with "within 1.5 seconds" (its `specs/voice-assistant/spec.md:34-46`).

**Docs.** `docs/settings.md:37-40` (the long-press duration in the advanced setup) and `:102`
(voice waits up to 1.5 s).

## Goals / Non-Goals

**Goals:**

- A key press that wakes the Remote reaches a TV that needs longer than 1.5 s to connect, with a
  value the user sets for that TV only.
- A key press and a voice command after a wake wait alike for each TV.
- No change for a TV whose user does not set the option.

**Non-Goals:**

- A wait of the driver's own while #208 is open (ADR 0002, D-CL-1).
- A wait per device profile, or a value learned from the TV.
- Hiding the Remote's timeout for a wait over 1.5 s: that is the Remote's.
- Changing what the SDK holds (a device that is being connected while used, or woken): #192's
  rules stay; only the length is per TV.

## Decisions

### D1 The SDK holds each TV's commands by the TV's wait; the registry tells it

The wait stays the SDK's (D-CL-1, `sdk-update-2` D1): the SDK holds the command before the driver
sees it, and the machine's rule that a command is never kept to be sent later is unchanged. With
#208 the SDK takes a wait per device, `DeviceHandle::set_connect_wait(Option<Duration>)`, which
overrides the builder's value; zero turns the wait off; a change applies to commands that arrive
after it.

The registry gives each TV's device its value:

- **`added`** (a new TV, the stored TVs at the start, a TV of a restore): right after
  `add_device`, before the TV's task starts. The SDK holds a command only for a device that
  reported a connection, and only the task reports one, so no command of a TV is ever held by the
  builder's value.
- **`updated`**: when the stored value differs from the one before; the registry compares the
  value itself, not `Tv::changed`, which reports every option as `entities`.
- Always `Some(the TV's value)`, also for 1500. The builder keeps the SDK's default, which then
  applies to no TV; the comment at the builder in `src/main.rs` says so.
- A failure is only `Error::Stopped` (the driver is stopping): logged at `debug`, nothing else.

*Alternatives:*
- **`None` for 1500**, so that a TV with the default follows the SDK's default. Rejected: the
  settings page would show 1500 while a later SDK default applied; one meaning for the stored
  number is simpler.
- **In the entity hooks** (`DeviceHooks::added`, `updated` also get the `DeviceHandle`). Rejected:
  the wait belongs to the device, not to an entity, and the registry adds the devices.
- **Raise the builder's value for all TVs.** Rejected by the maintainers: every TV's commands
  would be held longer (#208).
- **A wait in the device task or the handlers until #208 is released.** Rejected: ADR 0002,
  D-CL-1; the implementation waits instead.

### D2 Range, default, zero

- **0 to 5000 ms, whole milliseconds, 1500 by default** (maintainers' decision 2). 1500 is the
  SDK's default and the voice wait of 2026-12-19, so nothing changes for a TV whose user does not
  set it. 5000 stays within the SDK's command timeout of 10 s, in which the wait counts: after a
  wait of 5 s, 5 s are left for the command itself. A waking button press is one key and needs
  far less; a sequence whose pauses add up to more (at most 8 s, `remote-entity` D6) can then run
  out of the 10 s and is answered as timed out by the SDK.
- **0**: the SDK does not hold the command; it reaches the handler at once and is answered
  "service unavailable" while the TV is not connected, as before #279.
- **Over 1.5 s**: the SDK's documentation says that the Remote may show a timeout, while the key
  is still sent once the TV connects within the wait. The user chooses this per TV for a TV that
  otherwise loses the key; `docs/settings.md` says so. No note on the page: the long-press
  duration, the model, has none either, and the page is the advanced setup's.

### D3 Stored as `connect_wait_ms`

As `long_press_ms` (`remote-entity` D15, `device-store` D3):

- `Options` gains `connect_wait_ms: u16` with a getter and a setter; the setter turns a value
  outside `CONNECT_WAIT_MS` = `0..=5000` into `DEFAULT_CONNECT_WAIT_MS` = 1500.
- The member `connect_wait_ms`, written always, after `long_press_ms`. Read with the same rules as
  `long_press_ms`: a whole number, also written as `3000.0`; another number, another type, a value
  outside 0 to 5000 or none reads as 1500. `take_long_press_ms` becomes a reader of a whole number
  in a range that both members use; its behaviour for `long_press_ms` is unchanged.
- The Python import starts from `Options::default()` and so gets 1500; the Python driver has no
  such option.
- `merge` takes the setup's options, so the setup's value; `changed` reports it as `entities`.
- A backup carries the member and a restore reads it as the store does (the scenarios of
  `device-configuration`).
- An earlier version keeps the member as an unknown one and writes it back.

*Alternative:* seconds with a decimal. Rejected: the long-press duration, next to it on the page,
is in whole milliseconds.

### D4 The settings page

A number field `connect_wait` directly after the long-press duration and before the fields of a
SHIELD, 0 to 5000, step 1, no decimals, not marked as a preview; only in the advanced setup, as
every option. `apply`: a page without the field keeps the stored value (as the long-press
duration); a value that is not a whole number or is out of range is refused with
`SetupError::invalid_input(settings.connect_wait_range)`, the SDK shows the page again and nothing
is stored. Without the advanced setup a TV gets the default.

### D5 Voice waits the TV's wait

The voice start keeps its own wait (`voice-assistant` D6: a voice start is not an entity command,
and the SDK's wait does not cover it), with the TV's value instead of the constant, so that a key
press and a voice command after a wake wait alike for each TV, as the maintainers aligned them on
2026-12-19.

- `VoiceSessions` gets the entities' configuration (`watch<Arc<EntityConfig>>`, which holds the
  TV's options) and reads `connect_wait_ms` at each start; a changed option applies to the next
  start without a restart. `CONNECT_LIMIT` goes.
- **0**: no wait. Without a ready connection the session ends at once with "service unavailable",
  as the living spec says today.
- **Over 1.5 s**: `voice_start` is still answered "ok" at once; the session waits up to the TV's
  value and then ends with "service unavailable". The Remote may show a timeout as for a key press
  (`voice-assistant` D6, decision 6 there); the same choice of the user.
- The open change `voice-assistant` is amended in place: proposal, D6 (with this change and its
  date), D8 and the bounds rows of the 1.5 s, the spec delta of "A start that cannot be served is
  rejected" ("within the TV's connection wait, 1.5 seconds by default"; its scenario "Not
  connected" for a TV with the default), task 6.2's note.

*Alternatives:* keep voice at a fixed 1.5 s (rejected: a slow wake-up affects a voice start as
much as a key press, and the two were aligned on purpose); a second option for voice (rejected:
two numbers for one property of the TV).

### D6 Texts

Two keys in all 15 catalogs. "Android TV" is never translated. German and French are written
with care, the other 12 are initial translations listed in the implementing pull request for
review; no test counts languages or keys.

| Key | English | German | French |
|---|---|---|---|
| `settings.connect_wait` | Wait for the TV's connection when the Remote wakes up, in milliseconds (0: no wait) | Wartezeit auf die Verbindung zum Fernseher, wenn die Remote aufwacht, in Millisekunden (0: nicht warten) | Attente de la connexion au téléviseur au réveil de la Remote, en millisecondes (0 : pas d'attente) |
| `settings.connect_wait_range` | The wait for the TV's connection is a whole number from 0 to 5000. | Die Wartezeit auf die Verbindung zum Fernseher ist eine ganze Zahl von 0 bis 5000. | L'attente de la connexion au téléviseur est un nombre entier de 0 à 5000. |

### D7 Logging

`debug`: the wait the registry gives a TV's device, at `added` and when it changes (TV and value).
Nothing at `info`: the setup's own log names a changed option.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Connection wait of a TV | 0 to 5000 ms, 1500 by default | refused on the settings page; read as 1500 from a record or a backup |
| A held command | the TV's wait, within the SDK's command timeout of 10 s | answered "service unavailable" (the handler, not connected); never sent later |
| A voice start's wait | the TV's wait, from `voice_start` | the session ends with "service unavailable" |

No queue, buffer or retry is added: the SDK holds one command per device at a time and later
commands of the device behind it (#192, unchanged by #208).

### What the SDK does not provide

- **A wait per device.** `IntegrationBuilder::connect_wait` is one value for every device, set
  before the start (CSA). Resolved by the maintainers: unfoldedcircle/integration-rust-sdk#208, "A
  connect wait per device", filed 2026-12-20, resolved by its PR #210 (`c5fae44`) in the shape of
  D1: `DeviceHandle::set_connect_wait(Option<Duration>)`, async, overriding the builder's value for
  the device, `None` for the builder's value, zero for no wait, applied to the commands that arrive
  after it, nothing for a removed device, `Error::Stopped` only. The implementation pins the SDK at
  `3c871f4` (its `main` after #210; besides it only tooling, its MIT licence text and archived
  documents). Nothing of this change is built on a workaround.
- Nothing else: a voice start keeps the driver's own wait (D5, `voice-assistant` D6), since the
  SDK's wait is for entity commands.

## Risks / Trade-offs

Failure Mode Analysis (standby and wake, the TV connection, the setup flow):

- [#208 is not implemented, or late] → Nothing is built: the TVs keep the SDK's 1.5 s, and a
  SHIELD loses the waking key as in `sdk-update-2` 7.1. Accepted by the maintainers; no
  workaround (ADR 0002).
- [#208 comes in another shape] → D1 is amended in place in the implementing pull request; the
  specs and the stored member stay.
- [A wait over 1.5 s makes the Remote show a timeout] → The key still reaches the TV within the
  wait; the user chooses it per TV; `docs/settings.md` says so (D2); the device check on the
  SHIELD notes what the Remote shows.
- [A TV switched off at the mains with a wait of 5000] → Each waking key press of that TV is held
  5 s, and later commands of the TV wait behind it (#192); then "service unavailable", never sent
  later. Other TVs are not affected (per device; scenario "Only that TV").
- [A long sequence that wakes the Remote on a TV with a long wait] → The wait and the sequence
  share the SDK's 10 s; a sequence that does not fit is answered as timed out by the SDK (D2).
  Rare: a waking press is usually one key; accepted.
- [The option is changed while a command waits] → That command keeps its limit (#208); the next
  one uses the new value.
- [A TV is added, or the driver starts, and a command arrives before the wait is set] → The
  registry sets it before the task starts and so before any connection report; the SDK holds no
  command of a device without a report (D1).
- [The driver stops while the registry sets a wait] → `Error::Stopped`, logged at `debug`; the
  driver ends anyway.
- [A damaged or edited value in `devices.json` or a backup] → Read as 1500 (D3); a backup with it
  is not refused.
- [A downgrade to an earlier preview] → The member is kept as unknown; the earlier version waits
  the SDK's 1.5 s; an upgrade reads the kept value again.
- [A voice start on a TV with a long wait] → "ok" at once, the session ends at the latest after
  the wait (D5); with 0, at once.
- [A value that is not a whole number on the settings page, such as "1.5"] → Refused with the
  range text, nothing stored (D4).
- [A wait of 0 by mistake] → The waking key press is answered "service unavailable" at once, as
  before #279; the option shows 0 on the page, and the default is 1500.

## Migration Plan

Upgrade: every stored TV reads as 1500, which is what each TV waits today; nothing else
migrates. Rollback: a revert of the pull request; an earlier version keeps the member.

Verification target:

- **Unit tests:** the record (the default; a record without the member; 0, 5000 and `3000.0`
  kept; 5001, -1, `1.5` and a text read as 1500; written always; kept next to an unknown member;
  the setter; the Python import with 1500; `merge` and `changed`); the settings page (the field
  only in the advanced setup, after the long-press duration, with the value and the bounds; 0,
  1500 and 5000 stored; 5001, -1, `abc` and `1.5` refused with the range text; a page without the
  field keeps the value); the long-press reader unchanged by the shared reader.
- **The SDK's test client (`TestRemote`)** with the registry and the simulated TV over TLS: a TV
  with 3000 whose simulated TV is ready 2500 ms after the wake answers a waking key press 200 after
  at least 2.5 s with the key at the TV; a TV with the default next to it that hangs is answered
  503 after 1.5 s; a TV with 0 is answered 503 at once and gets no key later; a changed value in
  the store applies to the next waking key press without a restart; a restore applies its values.
  With the call in `added` left out for a trial, the first test fails, which shows that it tests
  the TV's wait. The setup: the advanced settings page shows the field with 1500 and refuses 6000
  on the same page with the message. The backup: the value through a backup and a restore, 9000
  read as 1500. Voice: a TV with 3000 and a connection ready after 2500 ms starts the session; a TV
  with 0 ends it with SERVICE_UNAVAILABLE at once; the existing timing tests with 1500.
- **The suite three times**, clippy, fmt, docs, the header check, `cargo deny`, the parent and
  OpenSpec version checks, `openspec validate`, and the licence list unchanged.
- **Device checks** (tasks group 8): a SHIELD TV 2019 (P3430) with 3000 ms; the Chromecast of
  `sdk-update-2` 7.1 with the default; a TV with 0.

## Deviations

Recorded by the implementing pull request.

- **The tests of a TV that wakes up slowly and of "Only that TV" are separate** (tasks 4.2). The
  registry follows one network, and the simulated TV over TLS and the scripted TVs are two: the TV
  with 3000 ms that is ready 2.5 s after its start is the simulated TV behind the production
  network, which starts each connection 2.5 s later; "Only that TV" runs two scripted TVs, one
  with 3000 ms and one with the default, that both hang after the wake, and the default one is
  answered after 1.5 s, the other after 3 s.
- **Twelve initial translations, not thirteen** (tasks 3.2, D6): 15 catalogs less English, German
  and French. Swiss German (`de_CH`) is one of the twelve.

## Open Questions

None.
