# Design

## Context

See proposal.md for why. Constraints: ADR 0002 (what the SDK does not provide is asked for), ADR
0003 (the machine of a TV decides what a connection asks for, from plain values of its `Target`),
ADR 0005 and ADR 0008 (the protocol crate owns the wire and tracks its parent, with a list of
deliberate differences), the change `voice-assistant` (open, implemented in #258, its device checks
V.1 to V.7 wait; its D9 the session options per connection, D16 the profiles, D17 push-to-talk
support as device information), `device-store` D3 (a member an earlier version does not know is
kept), `setup-flow` (the settings page, the menu and the 15 catalogs; open, its delta modifies "A
reconfiguration offers the available actions"), and `shield-apps` (open, its delta modifies
"Options are off unless the user enables them").

### Decisions of the maintainers (2026-12-21)

| # | Decision | Where |
|---|---|---|
| 1 | **Voice is a regular feature of the Rust driver.** It works reliably now. The option "Google voice commands" is removed from the settings page. | D6 |
| 2 | **The voice-assistant entity of a TV is offered automatically if the TV supports voice.** | D1, D5 |
| 3 | **What a TV supports is stored only by a setup**, never during normal operation. A connection activates voice for a TV stored as supporting it, as it does today for a TV with the option on; that is using the feature, not detecting it. | D1, D2 |
| 4 | **Pairing the TV again is no way to get new entities.** New entities are made available automatically when "Configure a device" is chosen in the setup, as in the other integrations of the Remote. Later features, such as several sensor entities, follow the same rule. | D5, D8, D9 |
| 5 | **"Configure a device" shows user-friendly information about the TV** where it would otherwise be empty, that is without the advanced setup: what the driver knows of the device. No serial number; the TV's software version and its Android version where available. A value the TV does not report is left out, not shown empty. What the TV reports but nothing stores is stored with the TV, written by a setup only. No new request to the TV for it. | D8, D12 |
| 6 | **TVs stored before, backups and the Python import:** a stored voice option that is on counts as supported; otherwise not supported until the TV is configured with "Configure a device". | D3, D4 |
| 7 | **Support changes only through a setup.** A TV whose setup now finds no voice loses the entity. | D5 |
| 8 | **Push-to-talk stays as it is** (`voice-assistant` D17: learned at the pairing and at every connection). | Non-Goals, D1 |
| 9 | **The Python driver (`main`) is not changed.** It keeps its option "Preview feature: Enable Google voice commands". | Non-Goals |
| 10 | **"Configure a device" uses the driver's existing connection to the TV**, no second connection. A second connection with the same pairing has never been tested on any TV. The TV already sends, at the start of every connection and without being asked, its supported features and its device information; the running driver already reads push-to-talk support this way. | D9, D13 |

### Current State Analysis

Measured against `rust` at `83f8963` (#291), with the SDK `integration-rust-sdk` at `4889755`
(pinned, `Cargo.toml:64-65`). Paths are relative to `crates/intg-androidtv/` unless named
otherwise; SDK paths to `crates/ucr-integration/src/` of the SDK. There is no Python code to
replace; the Python driver's `use_voice` is only read by the import.

**The stored option.** `Options::voice: bool` (`src/store/record.rs:265-266`), off by default
(`:285`). The member `voice` (`:882`) is written always (`:948`) and read with
`take_bool(object, member::VOICE).or(false)` (`:992`). `supports_push_to_talk` is device
information beside manufacturer and model (`:425-427`), read as `false` when absent (`:985`), taken
by `merge` from the setup where the setup changed it, else from the store (`:659-665`).
`Tv::changed` counts a change of the option "voice" as a `connection` change, because a connection
asks the TV for voice with it (`:393-396`, `:614-618`), and any change of the options or of
push-to-talk support as an `entities` change (`:621-624`). The Python import sets the option from
`use_voice` (`src/store/python.rs:193`). `DeviceInfo::voice: Option<bool>` turns the option off
for `Some(false)` (`src/store/mod.rs:115-117`, `:244-266`); the device task always passes `None`
(`src/device/task.rs:1802-1806`), so a running driver never changes the option.

**The reading of a TV.** Only after a pairing: a new pairing (`src/setup/pairing.rs:102`) and
"Pair a TV again" (`:171`), both through `read` (`:315-353`). It shows a waiting page, connects
with the new identity, `CONNECT_TIMEOUT` = 10 s (`crates/androidtv-remote/src/core/session.rs:40`),
and `Options { voice: true, ptt: false, .. }` (`src/setup/search.rs:220-242`, through
`PairingNetwork::read_device`, `:96-102`, which takes a `GeneratedIdentity`), and returns
`DeviceRead { manufacturer, model, voice: supported ∋ VOICE, push_to_talk: supported ∋
PTT_ASSISTANT }`. A reading that fails or runs out of time is logged and gives `None`: the TV is
stored without the information (`pairing.rs:340-351`). `paired` (`:356-384`) sets manufacturer
and model where the reading has them, turns the option off when the TV does not support voice
(`:378-380`), stores push-to-talk support (`:381`) and records the support for the settings page
with `setup.voice_supported_is` (`:382`). The device task loads a stored identity with
`StoredIdentity::load` (`src/device/task.rs:518-538`).

**What the TV reports about itself.** The TV's configuration message carries a `RemoteDeviceInfo`
with `model` (1), `vendor` (2), `os` (3), `os_version` (4), `package_name` (5) and `app_version` (6)
(`crates/androidtv-remote/proto/remotemessage.proto:117-129`). The crate keeps `vendor` as
`manufacturer`, `model`, and `app_version` as `software_version`, "the version of the Android TV
Remote Service on the TV, for example `7.1.1035172387`" (`core/session.rs:230-240`, `:1055-1060`;
test `:4065`); it drops `os` and `os_version`. `atv-probe connect` prints the remote service
version (`crates/atv-probe/src/commands.rs:198`). No capture in the repository shows whether a TV
fills `os_version`; the client's own message sets it to `"1"`. `DeviceRead` and the stored TV keep
no version. The search (mDNS) and Google Cast give no version the driver reads.

The TV sends this configuration at the start of every connection, without being asked, with the
features it supports: the crate takes `supported` from its `features`, independent of what the
driver asked for, and only `active` depends on the request (`core/session.rs:1044-1046`). The
running driver already reads push-to-talk support this way: `TvInfo::offers_push_to_talk`
(`src/device/machine.rs:165-178`), filled from `supported` (`src/device/network.rs:330-339`), next
to manufacturer and model; `TvInfo` reaches the task as `Present::Connected` when a session is
ready (`machine.rs:360-368`, `task.rs:1240-1243`), `Present::Ended` or `Present::Released` when it
ends. Nothing of it but push-to-talk support, and manufacturer and model while unknown, is stored
(`machine.rs:1138-1192`).

**"Configure a device" today.** The driver declares no settings pages of its own, so it has the
SDK's default, one page `settings` (`setup/devices/mod.rs:176` of the SDK). The SDK offers
`configure` in the menu only if `settings_form` returns a form for a configured TV, with
`SettingsContext::new(false, expert)` (`setup/devices/runner.rs:241-262`, `:405-411` of the SDK).
The driver's `settings::form` returns `None` without the advanced setup
(`src/setup/settings.rs:184-193`): **without the advanced setup "Configure a device" is not
offered at all**, and with it, the page shows the options only. `settings_form` has no I/O, since
the SDK calls it to build the menu; `apply_settings` is async, gets no `SetupUi`, and may do I/O
(`setup/devices/mod.rs:237-276` of the SDK). An `InvalidInput` error of `apply_settings` shows the
same page again with its message, and the Remote keeps the values entered (`runner.rs:700-720` of
the SDK). While a flow works, the SDK tells the Remote every 10 s that it is still working
(`setup/mod.rs:42`, `:602-606` of the SDK). `SettingsContext::is_new` tells a page after a pairing
from one of a configured TV (`setup/devices/ui.rs:227-240` of the SDK). `TvSetup` keeps the set
`no_voice` of the TVs that reported no voice since the driver started (`src/setup/mod.rs:57-58`,
`:110-126`); `settings_form` and `apply_settings` (`:147-159`) pass it on. The settings page shows
the checkbox `voice` (`settings.rs:33`) only when `voice_supported` (`:79-83`, `:112-118`), and
`apply` sets the option only then (`:235-236`, `:296-298`). Text key `settings.voice`
(`src/setup/texts.rs:130-131`), "Google voice commands" in `locales/en_US.json:75` and in each of
the 15 catalogs.

**What the driver knows of a TV**, for a page about it: `Tv::id` (the identifier, from the TV's
certificate at the pairing), `name`, `address` (kept up to date by the running driver when it
finds the TV at a new address), `manufacturer` and `model` (from the TV's report after the pairing
or at the first connection; empty while unknown) (`record.rs:482-510`), `supports_push_to_talk`
(`:513`), `shield()` with its mark (`:537`; a SHIELD is recognised by its manufacturer,
`src/shield/setup.rs:77-79`), and why the TV needs the user (`attention`, `src/setup/mod.rs:210-216`,
from `src/store/checks.rs:30`). No serial number is known; the device profile is chosen by the
entities, not by the setup.

**The connection.** `Identities::target` puts `voice: tv.options().voice` and `push_to_talk:
tv.supports_push_to_talk()` into the machine's `Target` (`src/device/task.rs:580-581`; the field
`src/device/machine.rs:112-117`). At every attempt `session_options` asks for voice and
push-to-talk with the option (`task.rs:2270-2278`, `voice-assistant` D9) and logs them at `debug`
(`:1178`). `Machine::on_configured` connects again when the option changed (`machine.rs:1076-1101`;
test `a_changed_voice_option_connects_again`, `:2360-2400`). Push-to-talk support is compared at
every connection and stored when it differs (`:1176-1181`), read from the TV's offer
(`src/device/network.rs:336-338`).

**Asking a TV for voice is harmless.** The protocol crate asks the TV only for the features the TV
offers: `Options::features` (`crates/androidtv-remote/src/core/session.rs:207-226`) is what the
caller asks for, and the negotiation sends `active = requested & supported` (`:1045-1046`), tested
by `features_are_intersected_with_the_device` (`:2305-2320`: voice asked for, not offered, not
sent, and a voice start is refused without sending anything). The living spec
`androidtv-remote-protocol` "Features are a bit set", scenario "TV without voice", says the same.
The pairing reading asks every TV for voice today (`search.rs:225-233`). A TV that asks for a voice
session nobody started is declined by the crate (`androidtv-remote-protocol` "A voice session
nobody started is declined", logged at `debug`, `task.rs:1459`).

**How the setup and the running driver meet.** `main` builds the `TvSetup` before the integration
and the registry of device tasks (`src/main.rs:64-70`, `:96`); the two share only the store
(`DeviceStore<Tv>`). The setup hears from the running driver only through the record: `attention`
reads the marks the driver stored (`src/store/checks.rs:30-43`); `no_voice` is filled by the
setup's own readings (`src/setup/mod.rs:57-58`, `:110-126`). The registry keeps per TV its SDK
device, a `watch` of the record for the task and the command queues of the entities
(`src/device/registry.rs:132-147`). **Whether a TV is connected** is decided by the machine from
the SDK's `Wanted` (a Remote uses the TV) and its wake: the task turns them into `Event::Use {
wanted, woken }` (`task.rs:197-198`, `:818-833`; `machine.rs:214-222`); `on_use` makes an attempt
at once when it becomes wanted or is woken, and `release` closes every connection of the TV when
nobody uses it (`machine.rs:1010-1051`). There is no other way to ask for a connection. A TV that
rejects the identity is marked by the machine (`Store::NeedsPairing`, `machine.rs:1259`). The
machine makes at most one remote connection per TV (`connection-lifecycle`).

**The entities.** A TV gets its voice-assistant entity with the option (`src/entities/mod.rs:4-5`,
`:147-148`, `:373-375`). `follow_voice` adds, removes or redefines it after a change of the stored
TV: removed when the option is off (`:252-259`), added when there is none (`:261-263`), redefined
on another name or push-to-talk support (`:264-281`); `add_voice_assistant` (`:225`) and
`entity.remove()` (`:255`) are the SDK's. The profiles follow push-to-talk support
(`src/entities/voice/plan.rs:104-126`, `voice-assistant` D16). A TV that did not grant voice
answers `voice_start` with "service unavailable" (`voice-assistant` delta, "A TV that does not get
ready ends the session with an error", scenario "Voice not granted").

**Tests that name the option.** `tests/setup_flow.rs:331`, `:364-368` (the label without
"Preview"), `:375-406`; `tests/setup_pairing.rs:149-182` (the reading); `tests/voice.rs:46-56`
and `tests/device_task.rs:1700-1703` (a TV with the option); `tests/store.rs:108`, `:215-230`;
`tests/backup.rs:105`, `:221`; `tests/fixtures/own/devices.json:14`, `:33`; the unit tests in
`record.rs` (`:1451-1453`, `:1499`, `:1846-1851`, `:1994-2002`), `settings.rs` (`:473-513`,
`:897-903`), `python.rs` (`:605-685`) and `machine.rs`. The menu without the advanced setup, with
"configure" left out, is checked in `tests/setup_flow.rs`.

**Docs.** `docs/settings.md:34-36` (the option in the list of the advanced setup; "set the options
of a TV, after the pairing or with *Configure a device*" under the advanced setup), `:93-115`
("Google voice commands": "With the option *Google voice commands* of a TV"; "The option asks the
TV for voice when the driver connects"), `:135-136` (known issue "Voice commands are a recently
reverse-engineered feature and may not work on all devices"); `README.md:33-37` ("if the option
*Google voice commands* is enabled"); `CHANGELOG.md:25` ("for each TV with the option"), `:53`
("voice commands are no longer marked as a preview in the setup"); `docs/specs/rust-migration/PLAN.md`
§10. No ADR names the option or the menu.

**Requirements this change touches that open changes modify.** `voice-assistant` modifies
`driver-setup` "A TV has options in the advanced setup", `device-configuration` "What is stored
for a TV" and `device-pairing` "What the TV supports is determined after pairing"; `shield-apps`
modifies `driver-setup` "Options are off unless the user enables them"; `setup-flow` modifies
`driver-setup` "A reconfiguration offers the available actions" ("in the advanced setup configure
a TV"); `protocol-crate` modifies `androidtv-remote-protocol` "Features are a bit set" ("for voice
when voice is enabled for the TV"); `remote-entity` modifies "A TV has options" and "What is
stored", and `voice-assistant`'s blocks build on its. The living `voice-assistant` "A TV with voice
has a voice-assistant entity" and `device-configuration` "The device list of the Python driver has
a known form" are modified by no open change.

## Goals / Non-Goals

**Goals:**

- Every TV whose setup found voice has its voice-assistant entity, without an option.
- New entities reach a configured TV through "Configure a device", in every setup, without pairing
  again and without a restart; the same path serves later features such as sensors.
- "Configure a device" always has a page that tells the user something useful about the TV.
- What a TV supports is examined in the setup only; a normal connection uses what is stored.
- An upgrade keeps every voice entity a user has.

**Non-Goals:**

- Learning what a TV supports at a connection (decision 3).
- Changing push-to-talk support, its learning at every connection or the voice profiles
  (decision 8).
- A new request to the TV for its software or Android version (decision 5).
- Sensor entities: this change only makes the rule general.
- The Python driver (decision 9).
- Anything of the voice session itself: audio, profiles, waits and errors stay as `voice-assistant`
  planned them.

## Decisions

### D1 What a setup learns is device information, stored by a setup only

- `Tv` gains `supports_voice: bool` beside `supports_push_to_talk`, and `remote_service_version`
  and `os_version` (texts, empty while unknown, D12), each with a getter and a setter. They are
  device information, not options: `Options::voice` goes.
- One function stores a report of the TV on a `Tv`: `supports_voice` and `supports_push_to_talk`;
  manufacturer, model and the two versions where the report has them (a value the TV does not
  report leaves the stored one, as `paired` does today for manufacturer and model). Its reports
  come from two places, both in a setup: the reading after a pairing or "Pair a TV again", as
  today, and the report of the driver's connection when a TV is configured (D9). No report changes
  nothing; a new TV then has `false` and empty texts.
- Nothing else stores `supports_voice` or the versions: the device task keeps the TV's report in
  memory only (D13) and stores none of it, and `DeviceInfo::voice` goes. Push-to-talk support is
  also still stored at every connection (decision 8); manufacturer and model at the first
  connection while unknown, as today.
- `merge` takes each as push-to-talk support: the setup's value where the setup changed it against
  `before`, else the stored one.
- The reading after a pairing keeps asking for voice (`search.rs:225-233`) and reads the TV's
  offer, as today; no running connection exists then for the new pairing.

*Alternatives:*

- **Learn voice support at every connection, as push-to-talk.** Rejected by the maintainers
  (decision 3).
- **Keep the option, on by default.** Rejected: decision 1 removes it.
- **Offer the entity while support is unknown.** Rejected: a TV without voice would show an entity
  that always fails.
- **Store the versions at every connection.** Rejected: decision 5, written by a setup only, like
  the rest of what the setup learns.

### D2 A connection uses voice for a TV stored as supporting it

The `Target` field `voice` is filled from `tv.supports_voice()` instead of the option, and
`session_options` asks for voice and push-to-talk when it is set (`voice: supports, ptt: supports`),
exactly as for a TV with the option on today. A TV stored as not supporting voice is connected
without voice, as with the option off. A change of `supports_voice` stays a `connection` change of
`Tv::changed` and an `entities` change: only a setup or a restore makes it, and the machine
connects again to ask for the new features (`machine.rs:1076-1101`, unchanged). A change of a
version is neither: nothing reconnects and no entity changes for it.

What the TV is asked for is harmless also when the stored support is wrong: the crate asks only for
what the TV offers (CSA), so a TV that no longer offers voice is connected without it and a voice
command ends with "service unavailable".

### D3 TVs stored before, backups and the Python import

| Source | Read as |
|---|---|
| A record with `supports_voice` | its value; `voice` is ignored |
| A record without `supports_voice`, `voice` is `true` | supporting voice |
| A record without `supports_voice`, `voice` is `false`, missing or not a boolean | not supporting voice |
| A device list of the Python driver, `use_voice` is `true` | supporting voice |
| `use_voice` is `false`, missing or not a boolean | not supporting voice |
| A record or a device list without the versions | empty: left out of the device page until a setup stores them |

A stored `true` means supported: the pairing turned the option off for a TV that reported no voice
(`pairing.rs:378-380`, and the Python driver did the same, living `device-pairing` "Voice asked for
but not supported"). It could be wrong only for a TV whose reading failed at its pairing and whose
user then ticked the option; such a TV had the entity before and keeps it until a setup reads it.

A TV whose option was off, or that was imported with `use_voice` off, gets its voice entity when
the user opens the setup, chooses "Configure a device" and the TV, and continues with the update
checked (D9), in the normal or the advanced setup. `docs/settings.md` and the `CHANGELOG.md` entry
say so.

*Alternative:* learn it at the first connection after the upgrade. Rejected by decision 3.

### D4 The stored members

- `supports_voice`, a boolean, and `remote_service_version` and `os_version`, texts, written always
  after `supports_push_to_talk`; read leniently (another type reads as `false` or empty).
- `voice` is read only when `supports_voice` is absent (D3), taken out of the record either way, and
  no longer written: one member, one meaning. After the first write of a TV it is gone.
- A backup carries the new members; a restore reads a backup as the store does (D3). A backup of an
  older version with `voice: false` on a TV that supports voice gives a TV without the entity until
  the TV is configured in the setup.
- An earlier version of the Rust driver keeps the new members as unknown ones and reads no `voice`:
  its option is off until the user ticks it again. A downgrade among previews is not a
  compatibility contract; the Python driver's files are not touched.

*Alternative:* keep writing `voice` as a copy of `supports_voice`, for an earlier preview. Rejected:
a second member with the same meaning, kept for a downgrade that costs one tick.

### D5 The entities follow what the setup read

The general rule (spec `driver-setup` "The entities of a TV follow what the setup read"): each
entity that depends on a feature of the TV is offered while the TV is stored as supporting that
feature, and only a setup changes what is stored. Voice is the first such feature; a later feature
(sensors, for example) adds its member next to `supports_voice` and to the TV's report, is stored
by the same function (D1) and follows the same hook.

- `TvEntities` adds the voice-assistant entity when the TV is registered and `supports_voice()` is
  set (`entities/mod.rs:373-375`), and `follow_voice` uses `supports_voice()` where it used the
  option: removed when it becomes `false`, added when it becomes `true`, redefined as before.
- What the user sees:
  - **A new TV with voice:** stored with `supports_voice` by the pairing; its three entities are
    added before the setup ends, as the SDK ends a setup once the driver has added a new TV's
    entities, so the Remote offers the voice entity with the others.
  - **Configured, voice found where there was none** (a TV stored before with the option off): the
    entity is added when the setup stores the TV; the Remote finds it in the available entities
    and the user adds it, as for a new TV. No restart, no pairing.
  - **Configured or paired again, no voice found:** the entity is removed. The Remote no longer
    finds it in the available entities; where it was configured, the Remote keeps it without an
    entity of the driver behind it, as today when the user unticks the option.
  - **The TV stops offering voice, for example after an update, without a setup:** nothing changes
    in the store; the entity stays, a voice command ends with "service unavailable" (D2).
    Configuring the TV removes it.
  - **The TV starts to offer voice without a setup:** no entity until the TV is configured.
- The driver offers entities; it never configures one on the Remote.

### D6 The options page

- The checkbox `voice`, the text key `settings.voice` (in `texts.rs` and all 15 catalogs), the
  parameter `voice_supported` of `settings`, `form` and `apply`, and `no_voice`, `voice_supported`
  and `voice_supported_is` of `TvSetup` go.
- A settings page answered with a `voice` field (a page shown before the update) is read without it:
  `apply` reads only its own fields.
- `entity.voice`, the name of the entity, stays.

### D7 Requirements that open changes modify are amended in place

Five requirements this change touches are modified by open changes. This change's delta does not
MODIFY them again; the implementation amends those deltas in place (tasks 6.1), as `connect-wait`
amended `voice-assistant` (its D5) and `reconnect-policy` amended `device-connection`:

| Delta | Requirement | Amendment |
|---|---|---|
| `voice-assistant`, `driver-setup` | A TV has options in the advanced setup | "and voice, not marked as a preview feature" goes from the description; the scenario "Options of an advanced setup" offers "the three options" and adds "and no option for voice"; the scenario "Voice is not a preview" goes (this change's ADDED "Voice is not an option of a TV" says it) |
| `voice-assistant`, `device-configuration` | What is stored for a TV | "whether it supports voice" and "the versions the TV reports of its remote service and its Android" join the device information; "voice" leaves the list of options; the scenario "A stored TV without push-to-talk support" ends "until the driver next connects to it" (the voice clause goes; this change's ADDED requirement covers it) |
| `voice-assistant`, `device-pairing` | What the TV supports is determined after pairing | the scenario "Voice asked for but not supported" becomes "Voice not supported": WHEN a TV that does not support voice is paired, THEN the device is stored as not supporting voice |
| `shield-apps`, `driver-setup` | Options are off unless the user enables them | the scenario "Defaults" lists "Google Cast, Google Cast volume and internet metadata disabled" |
| `setup-flow`, `driver-setup` | A reconfiguration offers the available actions | "configure a TV" in every setup, not only in the advanced one; the scenario "Devices exist, normal setup" offers configure, add, remove, pair again and reset, with "configure" preselected |

Why amend, not MODIFY here or wait:

- A second MODIFIED block of a requirement another open change modifies works only if the two are
  archived in order and the later copies the earlier; `openspec validate` does not check it (it
  passes today with `remote-entity` and `voice-assistant` both modifying "A TV has options in the
  advanced setup"). Amending keeps one block per requirement.
- Amending in the implementation, not in this plan, keeps the open deltas true to the code until the
  code changes, and the device checks of `voice-assistant` run against the option until then.
- Waiting for the three changes to be archived would hold this change for their device checks,
  which the maintainers have not scheduled.
- If one of them is archived before the implementation, the implementation adds the requirement as
  MODIFIED to this change's delta instead (tasks 6.1).

`androidtv-remote-protocol` "Features are a bit set" ("for voice when voice is enabled for the TV",
modified by `protocol-crate`) is not amended: it describes the client, which asks for voice when
its caller enables voice for the TV; the driver now does so for a TV stored as supporting voice.

### D8 The device page

The driver declares two settings pages, `SETTINGS_PAGES = ["device", "settings"]`. The SDK shows
them as `settings.device` and `settings.settings`.

- `device` has a form only for a configured TV (`!ctx.is_new()`), in every setup. So the SDK
  offers "Configure a device" in every setup (CSA), and after a pairing the page is not shown: the
  pairing has just learned what the TV supports. `settings` keeps its form only in the advanced setup.
- The page, titled "About this TV", shows read-only label fields with what the driver knows, built
  without I/O from the stored TV. A value the driver does not have is left out, not shown empty:

| Field | Source | Shown |
|---|---|---|
| Name | `Tv::name` | always |
| Identifier | `Tv::id`, from the TV's certificate at the pairing | always |
| Address | `Tv::address`, kept up to date by the running driver | when known |
| Manufacturer | `Tv::manufacturer`, `vendor` of the TV's device information | when known |
| Model | `Tv::model`, `model` of the TV's device information | when known |
| Android version | `Tv::os_version`, `os_version` of the TV's device information (D12) | when the TV reported it |
| Remote service version | `Tv::remote_service_version`, `app_version` of the TV's device information: the version of the Android TV Remote Service on the TV, such as `7.1.1035172387` (D12) | when the TV reported it |
| Voice commands | `Tv::supports_voice` (D1): "supported" or "not supported" | always |
| Push-to-talk | `Tv::supports_push_to_talk`: "offered" or "not offered" | for a TV that supports voice |
| Entities | derived from the stored TV: media player, remote, and voice assistant with `supports_voice` | always |
| Installed apps of the SHIELD | only for a SHIELD (`is_shield`): paired, paired but forgotten by the SHIELD (its mark), or not paired | for a SHIELD |
| Needs attention | the text of `attention` (`setup-flow`) | for a marked TV |

  Not shown: a serial number (the driver knows none; decision 5), the device profile (chosen by the
  entities, not by the setup), the state of the connection.
- One checkbox, `update`, "Update the TV's information when I continue", checked (D9).
- A note under the fields: "Continue to make new features of the TV available; its entities are
  added without pairing again."

*Alternatives:*

- **A separate menu action "Read a TV again".** Rejected: the maintainers want "Configure a device",
  as in the other integrations (decision 4).
- **Fill the device page only without the advanced setup**, and in the advanced setup put the read
  on the options page. Rejected: one page for one purpose, the same in both setups; the advanced
  setup only adds the options page.

### D9 Configuring a TV takes the report of the driver's connection

`apply_settings` of `device`:

- With `update` unchecked: returns the TV as it is; the options page follows in the advanced setup.
- With `update` checked: takes the TV's report from its device task (D13) and stores it as D1
  says; on success the setup goes on to the options page (advanced) or ends and stores the TV, and
  the stored change of `supports_voice` adds or removes the entity (D5).
- **The TV is connected** (a Remote uses it): the report of the current connection is taken at once.
  No further connection is made. The TV sent it at the start of that connection; what a TV
  supports does not change within a connection.
- **The TV is not connected** (nobody uses it, or the driver waits between attempts): the setup
  holds the TV (D13), so its machine connects it as when a Remote starts to use it: an attempt at
  once, its one connection, with Google Cast and the SHIELD's app service as usual. The setup waits
  up to 10 s for the report. When `apply_settings` returns or is dropped, the hold ends; if no
  Remote uses the TV, the machine releases the connection as usual.
- **Only the current connection counts.** A report of an earlier connection since the driver
  started is not used: the TV may have been updated or switched off since, and the user expects the
  TV as it is now. The task clears the report when the connection ends.
- The Remote shows the SDK's working state while the setup waits; the page has no waiting page of
  its own (`apply_settings` gets no `SetupUi`), and the SDK's progress every 10 s covers it.

**No report** (the TV is switched off or unreachable, another device answers at the address, the
TV rejects the pairing, the TV has no usable pairing, or no report within 10 s):
`apply_settings` returns `InvalidInput` with a message, so the SDK shows the device page again with
it and nothing is stored. The message says why in one phrase (not reachable, or it rejects the
pairing: pair it again) and that the user can switch the TV on and continue again, or clear the
checkbox to continue with what is stored. A TV without a usable pairing, or marked as needing
pairing (the machine does not retry such a TV), gets the second message at once, without a hold. The user is never stuck: clearing the checkbox leads to the options page or
the end, and aborting changes nothing.

*Alternatives:*

- **A second connection of the setup with the TV's pairing.** Rejected by the maintainers
  (decision 10): a second connection with the same pairing has never been tested on any TV, and the
  running connection already gets everything the page needs.
- **Use a report of an earlier connection since the start.** Rejected: it could store what the TV
  no longer is, and a switched-off TV would seem fine.
- **Keep the stored values and continue, with a notice page after it.** Rejected: the user learns
  that nothing was updated and has to start the setup again to retry; the retry on the same page is
  one tap.
- **End the setup with an error.** Rejected: the options page of the advanced setup would be out of
  reach while the TV is off.

**A change of support reconnects once.** The features of a connection are agreed at its start, so
a TV whose stored support changes is connected again to ask for voice (D2), once, after the setup
stores it. While a Remote uses the TV this is a short interruption, and the entities stay
available (`connection-lifecycle` "A short interruption does not make entities unavailable"). A
configure that changes nothing reconnects nothing.

### D10 Texts

New keys in all 15 catalogs, below `settings.device`; "Android", "Android TV" and "SHIELD" are
never translated. German and French are written with care, the other 12 are initial translations
listed in the implementing pull request for review; no test counts languages or keys.

| Key | English | German | French |
|---|---|---|---|
| `title` | About this TV | Über diesen Fernseher | À propos de ce téléviseur |
| `name` | Name | Name | Nom |
| `identifier` | Identifier | Kennung | Identifiant |
| `address` | Address | Adresse | Adresse |
| `manufacturer` | Manufacturer | Hersteller | Fabricant |
| `model` | Model | Modell | Modèle |
| `os_version` | Android version | Android-Version | Version d'Android |
| `remote_service_version` | Android TV Remote Service version | Version des Android TV Remote Service | Version d'Android TV Remote Service |
| `voice` | Voice commands | Sprachbefehle | Commandes vocales |
| `push_to_talk` | Push-to-talk | Push-to-Talk | Push-to-talk |
| `entities` | Entities | Entitäten | Entités |
| `shield_apps` | Installed apps of the SHIELD | Installierte Apps des SHIELD | Applications installées du SHIELD |
| `attention` | Needs attention | Erfordert Aufmerksamkeit | Nécessite une action |
| `supported` / `not_supported` | supported / not supported | unterstützt / nicht unterstützt | prises en charge / non prises en charge |
| `offered` / `not_offered` | offered / not offered | angeboten / nicht angeboten | proposé / non proposé |
| `shield_paired` / `shield_forgotten` / `shield_not_paired` | paired / paired, but the SHIELD no longer knows the pairing / not paired | gekoppelt / gekoppelt, aber das SHIELD kennt die Kopplung nicht mehr / nicht gekoppelt | appairées / appairées, mais le SHIELD ne connaît plus l'appairage / non appairées |
| `entity_media_player` / `entity_remote` / `entity_voice` | media player / remote / voice assistant | Mediaplayer / Fernbedienung / Sprachassistent | lecteur multimédia / télécommande / assistant vocal |
| `update` | Update the TV's information when I continue | Angaben des Fernsehers beim Fortfahren aktualisieren | Mettre à jour les informations du téléviseur en continuant |
| `note` | Continue to make new features of the TV available; its entities are added without pairing again. | Fortfahren, um neue Funktionen des Fernsehers verfügbar zu machen; seine Entitäten werden ohne erneutes Koppeln hinzugefügt. | Continuez pour rendre disponibles les nouvelles fonctions du téléviseur ; ses entités sont ajoutées sans nouvel appairage. |
| `unreachable` | The TV's information could not be updated: the TV cannot be reached. Switch it on and continue to try again, or clear "Update the TV's information when I continue" to keep what is stored. | Die Angaben des Fernsehers konnten nicht aktualisiert werden: Der Fernseher ist nicht erreichbar. Schalte ihn ein und fahre fort, um es erneut zu versuchen, oder deaktiviere „Angaben des Fernsehers beim Fortfahren aktualisieren“, um die gespeicherten Angaben zu behalten. | Les informations du téléviseur n'ont pas pu être mises à jour : il est injoignable. Allumez-le et continuez pour réessayer, ou décochez « Mettre à jour les informations du téléviseur en continuant » pour garder les informations enregistrées. |
| `rejected` | The TV's information could not be updated: the TV rejects the pairing. Pair it again with "Pair a TV again", or clear "Update the TV's information when I continue" to keep what is stored. | Die Angaben des Fernsehers konnten nicht aktualisiert werden: Der Fernseher lehnt die Kopplung ab. Kopple ihn mit „Einen Fernseher erneut koppeln“ neu, oder deaktiviere „Angaben des Fernsehers beim Fortfahren aktualisieren“, um die gespeicherten Angaben zu behalten. | Les informations du téléviseur n'ont pas pu être mises à jour : il refuse l'appairage. Appairez-le de nouveau avec « Appairer de nouveau un téléviseur », ou décochez « Mettre à jour les informations du téléviseur en continuant » pour garder les informations enregistrées. |

The menu entry "Pair a TV again" is quoted with its text in each catalog. Existing texts are
reused where they fit (the attention texts of `setup-flow`).

### D11 Logging

`info` when a setup stores a report, with the TV: whether the TV supports voice and offers
push-to-talk, the two versions, and the old and the new value of each that changed. `info` when the
setup holds a TV that is not connected, and `warn` when no report came, with the TV and why (not
reachable, rejected, time). `debug` when the task publishes or clears a report. The `debug` line of the
session options (`task.rs:1178`) is unchanged. Nothing new at a connection. No value of a setup
field, no identity and no PEM text is logged.

### D12 The versions: what the TV already reports

The page shows two versions, both from the TV's device information in its configuration message,
which every connection already receives (CSA). No request is added.

- **Remote service version:** `app_version`, which the crate already reads as
  `DeviceInfo::software_version`. It is the version of the Android TV Remote Service app on the TV,
  not the TV's firmware; the page names it so. The driver has no other software or firmware version
  of the TV.
- **Android version:** `os_version`. The crate drops it today; it keeps it as
  `DeviceInfo::os_version` (a text, empty when the TV leaves it out), together with `os` only to
  check that it is an Android version: a value is kept only when `os` is Android or not sent. No
  capture shows whether a TV fills it, so the page shows it only when it is not empty; device check
  8.10 records which TVs report it. If none does, the field stays out of every page and nothing else
  changes. The Android TV version is available from no other message the driver gets.
- The crate's change is additive (a new field of `DeviceInfo`); the parent does not read the field,
  which `PARENT.md` lists as a deliberate difference.
- Both reach the setup in the TV's report of the driver's connection when a TV is configured (D13),
  and in `DeviceRead` after a pairing.

### D13 The TV's report in the running driver, and the hold

The setup and the device tasks are joined by one new value, `TvLinks`, built in `main` before the
setup and the registry and given to both (the setup with `with_links`, the registry with
`Devices::start`). It holds, per configured TV, the slot of its task: the registry creates the slot
when it adds the TV and removes it with the TV; a task started again after a panic keeps it. No
lock is held across an `await`.

- **The report.** `TvInfo` gains `offers_voice` (from `supported`, next to `offers_push_to_talk`),
  `remote_service_version` and `os_version` (D12). The task publishes a `TvReport` (offers voice and
  push-to-talk, manufacturer, model, the two versions) in a `watch` of the slot at
  `Present::Connected`, and clears it at `Present::Ended` and `Present::Released`. It marks the
  slot "rejected" when the machine stores `NeedsPairing`, and clears the mark at the next ready
  session. The report is memory only; the machine stores nothing new.
- **The hold.** The slot has a count of setup holds; `TvLinks::hold(id)` returns a guard that
  counts down when dropped. The task turns a change of the count into a new machine event,
  `Event::Held { held }`. The machine's `wanted` becomes the SDK's `Wanted` or a hold: a hold that
  starts counts as a wake (an attempt at once, also while it waits between attempts); a hold that
  ends while no Remote uses the TV releases it, as `on_use` does today. The machine still decides
  everything (ADR 0003), and still has at most one remote connection per TV.
- **The setup's wait.** `apply_settings` reads the slot: a current report is taken at once;
  otherwise it holds the TV and waits for a report or the mark "rejected", up to 10 s
  (`REPORT_WAIT`), then drops the guard.

*Alternatives:*

- **Make the SDK's `Wanted` true** for the device. Rejected: `Wanted` is the SDK's view of the
  Remotes; the driver has no way to set it, and it would tell the SDK that a Remote uses the TV.
- **A command through the entities' queue.** Rejected: the queue is for runs of the sequencer
  (ADR 0009) and answers at once while the TV is not connected; a report is not a key.
- **Let the task store the report itself when a setup asks.** Rejected: the setup stores the device
  at the end of its flow, after `merge`; a second writer of the same members would race with it.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| The wait for the TV's report when a TV is configured | `REPORT_WAIT`, 10 s | the device page again with the message; the hold ends; nothing stored |
| Holds per continue | one, for at most `REPORT_WAIT` | the user continues again to retry |
| A stored version | at most 64 characters, as reported; longer is cut | — |

No queue, buffer or retry is added; the slot holds one report per TV. The device page is built
without I/O.

### What the SDK does not provide

Nothing is missing:

- several settings pages of a driver, one of them only for a configured device, and `configure`
  offered while one has a form (`SETTINGS_PAGES`, `settings_form`, `SettingsContext::is_new`);
- waiting in `apply_settings`, with `InvalidInput` showing the page again with a message;
- adding, redefining and removing an entity of a running device, used today for the option.

A waiting page while `apply_settings` waits is not offered (it gets no `SetupUi`); the SDK's
working state covers 10 s. If the maintainers want a waiting page there, it is an SDK change, not a
workaround here.

## Risks / Trade-offs

Failure Mode Analysis (pairing and identities, the TV connection, files written to the config
directory, the setup flow):

- [A TV stored before with the option off supports voice] → No entity until the user configures the
  TV in the setup; `docs/settings.md` and `CHANGELOG.md` say so (D3). Accepted by the maintainers
  (decision 6).
- [The TV is off or unreachable when the user configures it] → The setup holds the TV and the machine
  tries at once; no report within 10 s: the device page again with a message; the hold ends and
  the machine goes back to what the Remotes want; nothing stored (D9).
- [The TV rejects the pairing] → The machine marks it as today; the setup sees the mark and shows
  the message to pair it again; nothing stored.
- [A TV without a usable pairing, or already marked] → The message to pair it again at once,
  without a hold.
- [The TV is in use and connected] → Its current report is taken; no connection is made or closed.
- [The hold makes a connection nobody else wants] → Only while the setup waits, at most 10 s; then
  the machine releases it as when the last Remote stops using the TV. Google Cast and the SHIELD's
  app service open and close with it, as for any connection.
- [The hold is not released, for example when the setup is aborted] → The guard counts down when it
  is dropped, also when the SDK drops `apply_settings` after an abort.
- [The report is of a connection that has just ended] → The task clears it at the end; the setup
  then holds the TV and waits for the next one (D9).
- [A Remote starts or stops using the TV while the setup holds it] → `wanted` is the SDK's `Wanted`
  or a hold; nothing is released while either holds (D13).
- [A task restarted after a panic] → The slot stays with the TV; the new task publishes its next
  report.
- [Stored support changes and the TV is in use] → One reconnect to ask for the new features; the
  entities stay available (D9).
- [The user aborts while the setup waits] → The SDK drops the call and the guard; nothing is stored.
- [The wait is slow and the Remote waits] → At most 10 s; the SDK tells the Remote it is working.
- [A TV reports no Android version, or an odd value] → The field is left out; a value is cut at 64
  characters; nothing depends on it (D12).
- [A TV stops offering voice after an update] → The crate asks only for what the TV offers; a voice
  command ends with "service unavailable"; the entity stays until the TV is configured (D5).
- [A TV starts to offer voice after an update] → No entity until it is configured (decision 3).
- [More TVs are connected with voice active than today, since no option holds it back] → The same
  connection as for a TV with the option on today; a voice session the TV asks for unasked is
  declined and logged at `debug`. Device check 8.7 confirms that the TV's own remote and its voice
  button keep working.
- [A setup removes an entity the Remote uses] → Only when the TV reports no voice; the Remote's
  activities that use it lose it as when the option is unticked today; logged at `info` (D11).
- [A backup of an older version is restored] → Read by D3; a changed support connects the TV again
  and adds or removes the entity, as a changed option did.
- [A record with both `supports_voice` and `voice`, for example written back by an earlier version]
  → `supports_voice` wins; `voice` is dropped (D4).
- [A damaged `supports_voice` or version (another type)] → Read as `false` or empty, as
  `supports_push_to_talk`.
- [A downgrade to an earlier preview] → Its voice option is off until ticked again; the kept members
  are read again after an upgrade (D4).
- [A settings page from before the update is answered with `voice`] → The field is ignored (D6).
- [The menu now offers "configure" in the normal setup and preselects it] → As in the advanced setup
  today; add stays one choice away. The amended `setup-flow` requirement says it (D7).
- [The open changes are archived before the implementation] → The requirements of D7 are then
  MODIFIED in this change's delta instead (tasks 6.1).

## Migration Plan

Upgrade: every stored TV, backup and Python import is read by D3. A TV whose voice option was on
keeps its voice-assistant entity, with the same identifier. A TV whose option was off has no voice
entity after the update; the user opens the setup, chooses "Configure a device" and the TV, and
continues with "Update the TV's information" checked, in the normal or the advanced setup: a TV that supports
voice then gets its entity without a restart and without pairing again, and its other entities,
options and identifiers stay. The versions of a TV are shown once a setup has read it. The member
`voice` is gone after the first write. Rollback: a revert of the implementing pull request; an
earlier version finds no `voice` and shows its option off.

Verification target:

- **Unit tests:** the protocol crate (the TV's `os_version` kept, empty when absent, dropped for
  another `os`; `software_version` unchanged); the record (the table of D3; the new members written
  always and `voice` not written; kept next to an unknown member; `merge`; `changed` reports a
  change of support as `connection` and `entities`, of a version as neither); the Python import
  (`use_voice` true, false, missing, not a boolean); storing a report (with voice, without, none,
  with and without versions, for a new TV and a configured one); the device page (its fields for a
  Chromecast with voice, push-to-talk and both versions, a TV without voice, a TV with unknown
  manufacturer, model and versions, where the fields are left out, a SHIELD with apps paired,
  forgotten and not paired, a marked TV; no form after a pairing; a form in the normal and the
  advanced setup); `TvLinks` (a report published and cleared; the mark "rejected"; a hold guard
  counts down when dropped; a removed TV's slot is gone); `apply` of `device` (unchecked:
  unchanged; a current report taken without a hold; no report: a hold, then the report; the mark:
  the rejected message; 10 s without a report: `InvalidInput` with the message of D10 and the hold
  ended; nothing changed in each failure); the options page (no voice field; a page answered with
  `voice` changes nothing); the target and the session options (voice and push-to-talk asked for
  exactly when the TV is stored as supporting voice); the machine (`Held` alone connects at once and
  its end releases; `Held` while waiting between attempts tries at once; the end of a hold while a
  Remote uses the TV releases nothing; a changed support connects again; a connection to a TV that
  offers voice stores nothing about voice or the versions; `TvInfo` carries `offers_voice` and the
  versions).
- **The SDK's test client (`TestRemote`)** with the simulated TV: the menu of the normal setup
  offers "configure", preselected; configuring a TV in use that is stored without voice and offers
  it takes the report of the running connection, makes no further connection (the simulated TV
  counts connections), adds the voice entity without a restart and reconnects once to ask for
  voice; configuring a TV nobody uses makes one connection, stores the report and the connection
  is closed after the setup; in the advanced setup, the options page follows; a TV that no longer
  offers voice loses the entity and keeps the other two; a TV that cannot be reached shows the
  device page again with the message within 10 s, and with the update cleared the setup ends with
  nothing changed; a TV that rejects the pairing shows the rejected message; a new pairing of a TV
  with voice offers the voice entity with the others and shows no device page; a TV stored without
  voice that offers voice at a connection outside a setup stays without an entity and is not asked
  for voice; the backup: a backup of an older version with `voice: true` and with `voice: false`.
- **The suite three times**, clippy, fmt, docs, the header check, `cargo deny`, the parent and
  OpenSpec version checks, `openspec validate`.
- **Device checks** (tasks group 8): a TV with voice paired fresh; a TV without voice; a TV
  configured with an older version with the option off, configured in the normal and in the
  advanced setup; configuring while the TV is in use; configuring while nobody uses the TV;
  configuring with the TV off; a Python import; a SHIELD; a Chromecast; which TVs report their
  Android version.

## Open Questions

None for the plan. Device check 8.10 records which TVs report their Android version (D12).
