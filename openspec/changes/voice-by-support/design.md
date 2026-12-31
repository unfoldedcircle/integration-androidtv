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
| 3 | **The entities come from the stored TV only.** At a start of the driver no connection to the TV is needed to decide which entities it has: voice now, sensors later. | D5 |
| 4 | **A connection may add support, never remove it.** What the TV reports at a connection is stored by the driver, as push-to-talk support today: voice support is stored when the TV's supported features include voice and the store says otherwise. The record change adds the entity at runtime, without a restart or a setup step. Push-to-talk keeps its rule (`voice-assistant` D17, both directions). | D1, D2 |
| 5 | **Support is removed only by a setup:** the reading after a pairing or "Pair a TV again" stores it in both directions. | D1, D5 |
| 6 | **"Configure a device" is offered in every setup** and shows user-friendly information about the TV from what is stored, without a connection: no serial number; the TV's software version and its Android version where available; a value not known is left out. In the advanced setup the options page follows. | D7 |
| 7 | **The versions are stored like manufacturer and model**, from what the TV already reports, at the pairing and at every connection when they differ (informational, both directions). No new request to the TV. | D1, D9 |
| 8 | **TVs stored before, backups and the Python import:** a stored voice option that is on counts as supported; any other TV gets the entity after its next connection if the TV reports voice, with nothing for the user to do. | D3, D4 |
| 9 | **Pairing the TV again is no way to get new entities.** | D1, D5 |
| 10 | **The Python driver (`main`) is not changed.** It keeps its option "Preview feature: Enable Google voice commands". | Non-Goals |

Earlier drafts of this plan learned support only in the setup and read the TV when a device was
configured; the maintainers replaced that with decisions 3 to 6 on the same day.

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

**Which entities a TV has at a start.** The registry adds a TV's entities from the stored record
when it adds the TV, before its task starts (`src/device/registry.rs:1-8`; `src/entities/mod.rs:360-375`):
the media-player and remote entities for every TV, the voice-assistant entity with the option.
No connection is needed for it; a later change of the record redefines, adds or removes entities
(`follow_voice`). The machine stores what a connection reports in two ways today: manufacturer and
model only while unknown (`Store::DeviceInfo`), push-to-talk support whenever it differs
(`Store::PushToTalk`, `machine.rs:1170-1181`, `voice-assistant` D17). A change of the option
"voice" reaches the machine as `Configured` and connects again (`machine.rs:1076-1101`).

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

- Every TV that supports voice has its voice-assistant entity, without an option and without
  anything the user does.
- The entities of a TV are known from its record alone, at every start, whether the TV is on or
  off; the same rule serves later features such as sensors.
- "Configure a device" always has a page that tells the user something useful about the TV.
- An upgrade keeps every voice entity a user has.

**Non-Goals:**

- Removing support, or an entity, because of a connection (decision 4).
- Changing push-to-talk support, its learning or the voice profiles.
- A new request to the TV for its software or Android version.
- Sensor entities: this change only makes the rule general.
- The Python driver (decision 10).
- Anything of the voice session itself: audio, profiles, waits and errors stay as `voice-assistant`
  planned them.

## Decisions

### D1 What the TV reports is device information; a connection only adds support

- `Tv` gains `supports_voice: bool` beside `supports_push_to_talk`, and `remote_service_version`
  and `os_version` (texts, empty while unknown, D9), each with a getter and a setter. They are
  device information, not options: `Options::voice` goes.
- **After a pairing or "Pair a TV again"** the reading stores `supports_voice` and
  `supports_push_to_talk` as the TV reports them, in both directions, and manufacturer, model and
  the two versions where the TV reports them (`paired`, as today for manufacturer and model). A
  reading that fails changes nothing; a new TV then has `false` and empty texts.
- **At every connection** the machine compares the TV's report (`TvInfo`) with its `Target`:
  - `offers_voice` (new, from `supported`, next to `offers_push_to_talk`) and the `Target` says
    not supported: a store effect `Store::SupportsVoice`, written by
    `TvStore::set_supports_voice`, which only sets `true` and writes nothing when it is set
    already. Never the other way.
  - push-to-talk: unchanged, both directions (`voice-assistant` D17).
  - a version the TV reports that differs from the `Target`'s: a store effect `Store::Versions`;
    an empty version leaves the stored one. Manufacturer and model: unchanged (stored while
    unknown).
- `DeviceInfo::voice` goes. `merge` takes the new members as push-to-talk support: the setup's
  value where the setup changed it against `before`, else the stored one, which the running driver
  may have changed meanwhile.

*Alternatives:*

- **Learn support only in the setup** (the earlier drafts). Rejected by the maintainers
  (decisions 3, 4): a TV would need a setup step for a new entity.
- **Let a connection also remove support.** Rejected (decision 4): a TV that leaves voice out of
  one report (a service that restarts, an update in progress) would lose its entity and get it
  back, and every activity that uses it would break meanwhile.
- **Offer the entity while support is unknown.** Rejected: a TV without voice would show an entity
  that always fails.
- **Keep the option, on by default.** Rejected: decision 1 removes it.

### D2 A connection uses voice for a TV stored as supporting it; added support reconnects once

The `Target` field `voice` is filled from `tv.supports_voice()` instead of the option, and
`session_options` asks for voice and push-to-talk when it is set (`voice: supports, ptt:
supports`), exactly as for a TV with the option on today. A TV stored as not supporting voice is
connected without voice; its report still says whether it supports voice, because the TV sends its
supported features independent of what the driver asked for (CSA).

When a connection adds support (D1), the machine does not change `Target::voice` itself: the store
writes the record, the task gets it, and `Configured` with the new `voice` takes the existing path
that connects again (`machine.rs:1076-1101`), now asking for voice. So a TV whose support is added
is connected **once more**, right after the connection that reported it. While a Remote uses the TV
this is a short interruption that keeps the entities available (`connection-lifecycle` "A short
interruption does not make entities unavailable"); it happens once per TV, since support is never
removed by a connection. A second report before the record arrives writes nothing (D1).

The SDK is told "connected" only of the second connection. It holds the key press that woke the Remote
until then (change `connect-wait`); told of the first one, it passed the press on while that connection
was replaced, and the press was lost. If no record comes, as when it cannot be written, the first
connection is told after 1 s.

`Tv::changed` keeps counting a change of `supports_voice` as `connection` and `entities`. A change
of a version counts for neither: no reconnect, no entity changes.

What the TV is asked for is harmless also when the stored support is wrong: the crate asks only for
what the TV offers (CSA), so a TV that no longer offers voice is connected without it and a voice
command ends with "service unavailable".

### D3 TVs stored before, backups and the Python import

| Source | Read as |
|---|---|
| A record with `supports_voice` | its value; `voice` is ignored |
| A record without `supports_voice`, `voice` is `true` | supporting voice |
| A record without `supports_voice`, `voice` is `false`, missing or not a boolean | not supporting voice, until a connection reports voice |
| A device list of the Python driver, `use_voice` is `true` | supporting voice |
| `use_voice` is `false`, missing or not a boolean | not supporting voice, until a connection reports voice |
| A record or a device list without the versions | empty: left out of the device page until the TV reports them |

A stored `true` means supported: the pairing turned the option off for a TV that reported no voice
(`pairing.rs:378-380`, and the Python driver did the same, living `device-pairing` "Voice asked for
but not supported").

A TV whose option was off gets its voice entity at its first connection after the update that
reports voice, and is connected once more (D2). The user does nothing. `docs/settings.md` and the
`CHANGELOG.md` entry say so.

### D4 The stored members

- `supports_voice`, a boolean, and `remote_service_version` and `os_version`, texts of at most 64
  characters (longer is cut), written always after `supports_push_to_talk`; read leniently
  (another type reads as `false` or empty).
- `voice` is read only when `supports_voice` is absent (D3), taken out of the record either way, and
  no longer written: one member, one meaning. After the first write of a TV it is gone.
- A backup carries the new members; a restore reads a backup as the store does (D3).
- An earlier version of the Rust driver keeps the new members as unknown ones and reads no `voice`:
  its option is off until the user ticks it again. A downgrade among previews is not a
  compatibility contract; the Python driver's files are not touched.

*Alternative:* keep writing `voice` as a copy of `supports_voice`, for an earlier preview. Rejected:
a second member with the same meaning, kept for a downgrade that costs one tick.

### D5 The entities follow the stored TV

The general rule (spec `device-configuration` "The entities of a TV come from what is stored"):
the entities of a TV follow from its record alone. At a start the registry adds them from the
record before the task connects, so the Remote finds them whether the TV is on or off. Each entity
that depends on a feature of the TV is offered while the TV is stored as supporting that feature.
Voice is the first such feature; a later feature (sensors, for example) adds its member next to
`supports_voice` and to `TvInfo`, is stored by the same two paths (D1) and follows the same hook.

- `TvEntities` adds the voice-assistant entity when the TV is registered and `supports_voice()` is
  set (`entities/mod.rs:373-375`), and `follow_voice` uses `supports_voice()` where it used the
  option: added when it becomes `true`, removed when it becomes `false`, redefined as before.
- What the user sees:
  - **A new TV with voice:** stored with `supports_voice` by the pairing; its three entities are
    added before the setup ends, as the SDK ends a setup once the driver has added a new TV's
    entities, so the Remote offers the voice entity with the others.
  - **A TV whose connection reports voice for the first time** (a TV stored before with the option
    off, or one that gained voice by an update): the entity is added when the record changes; the
    Remote finds it in the available entities and the user adds it, as for a new TV. No restart, no
    setup.
  - **Paired again, no voice found:** the entity is removed. The Remote no longer finds it in the
    available entities; where it was configured, the Remote keeps it without an entity of the
    driver behind it, as today when the user unticks the option.
  - **The TV stops offering voice without a pairing:** nothing changes in the store; the entity
    stays, a voice command ends with "service unavailable" (D2).
- The driver offers entities; it never configures one on the Remote.

### D6 The options page

- The checkbox `voice`, the text key `settings.voice` (in `texts.rs` and all 15 catalogs), the
  parameter `voice_supported` of `settings`, `form` and `apply`, and `no_voice`, `voice_supported`
  and `voice_supported_is` of `TvSetup` go.
- A settings page answered with a `voice` field (a page shown before the update) is read without it:
  `apply` reads only its own fields.
- `entity.voice`, the name of the entity, stays.

### D7 The device page

The driver declares two settings pages, `SETTINGS_PAGES = ["device", "settings"]`. The SDK shows
them as `settings.device` and `settings.settings`.

- `device` has a form only for a configured TV (`!ctx.is_new()`), in every setup. So the SDK
  offers "Configure a device" in every setup (CSA), and after a pairing the page is not shown.
  `settings` keeps its form only in the advanced setup. `apply_settings` of `device` returns the TV
  unchanged: the page has no field to answer.
- The page, titled "About this TV", shows read-only label fields with what is stored, built without
  I/O from the stored TV; it does not connect to the TV, so it shows the same whether the TV is on
  or off. A value that is not stored is left out, not shown empty:

| Field | Source | Shown |
|---|---|---|
| Name | `Tv::name` | always |
| Identifier | `Tv::id`, from the TV's certificate at the pairing | always |
| Address | `Tv::address`, kept up to date by the running driver | when known |
| Manufacturer | `Tv::manufacturer`, `vendor` of the TV's device information | when known |
| Model | `Tv::model`, `model` of the TV's device information | when known |
| Android version | `Tv::os_version`, `os_version` of the TV's device information (D9) | when the TV reported it |
| Remote service version | `Tv::remote_service_version`, `app_version` of the TV's device information: the version of the Android TV Remote Service on the TV, such as `7.1.1035172387` (D9) | when the TV reported it |
| Voice commands | `Tv::supports_voice` (D1): "supported" or "not supported" | always |
| Push-to-talk | `Tv::supports_push_to_talk`: "offered" or "not offered" | for a TV that supports voice |
| Entities | derived from the stored TV: media player, remote, and voice assistant with `supports_voice` | always |
| Installed apps of the SHIELD | only for a SHIELD (`is_shield`): paired, paired but forgotten by the SHIELD (its mark), or not paired | for a SHIELD |
| Needs attention | the text of `attention` (`setup-flow`) | for a marked TV |

  Not shown: a serial number (the driver knows none; decision 6), the device profile (chosen by the
  entities, not by the setup), the state of the connection.
- A note under the fields: "The driver adds the entities of new features of the TV by itself when
  it connects to the TV."

*Alternatives:*

- **Read the TV when the page is continued**, by a connection of the setup or through the running
  driver (the earlier drafts of this plan). Rejected by the maintainers on 2026-12-21: a connection
  of the driver adds support by itself (D1), so the page needs no connection, no wait and no error
  page.
- **Fill the device page only without the advanced setup.** Rejected: one page for one purpose, the
  same in both setups; the advanced setup only adds the options page.

### D8 Requirements that open changes modify are amended in place

Five requirements this change touches are modified by open changes. This change's delta does not
MODIFY them again; the implementation amends those deltas in place (tasks 6.1), as `connect-wait`
amended `voice-assistant` (its D5) and `reconnect-policy` amended `device-connection`:

| Delta | Requirement | Amendment |
|---|---|---|
| `voice-assistant`, `driver-setup` | A TV has options in the advanced setup | "and voice, not marked as a preview feature" goes from the description; the scenario "Options of an advanced setup" offers "the three options" and adds "and no option for voice"; the scenario "Voice is not a preview" goes (this change's ADDED "Voice is not an option of a TV" says it) |
| `voice-assistant`, `device-configuration` | What is stored for a TV | "whether it supports voice" and "the versions the TV reports of its remote service and its Android" join the device information; "voice" leaves the list of options; the scenario "A stored TV without push-to-talk support" ends "until the driver next connects to it" (the voice clause goes; this change's ADDED requirement covers it) |
| `voice-assistant`, `device-pairing` | What the TV supports is determined after pairing | "whether it supports voice" in the description stays; the scenario "Voice asked for but not supported" becomes "Voice not supported": WHEN a TV that does not support voice is paired, THEN the device is stored as not supporting voice |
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

### D9 The versions: what the TV already reports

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
- They reach the store as D1 says: from `DeviceRead` after a pairing, and from `TvInfo` at every
  connection when they differ from what is stored.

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
| `note` | The driver adds the entities of new features of the TV by itself when it connects to the TV. | Der Treiber fügt die Entitäten neuer Funktionen des Fernsehers selbst hinzu, wenn er sich mit ihm verbindet. | Le pilote ajoute lui-même les entités des nouvelles fonctions du téléviseur lorsqu'il s'y connecte. |

Existing texts are reused where they fit (the attention texts of `setup-flow`).

### D11 Logging

`info` when a connection adds voice support, with the TV ("the TV supports voice: its voice entity
is added"), and when a pairing changes it; `info` when a version changes, with the TV and the old
and the new value, as for push-to-talk. The `debug` line of the session options (`task.rs:1178`) is
unchanged. No identity and no PEM text is logged.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| A stored version | at most 64 characters, as reported | cut |
| Reconnects for added support | one per TV, right after the connection that reported it | — (support is never removed by a connection) |
| A connection that adds support is not told to the SDK | 1 s (`VOICE_LIMIT`) | told as connected |

No queue, buffer or retry is added. The device page is built without I/O.

### What the SDK does not provide

Nothing is missing:

- several settings pages of a driver, one of them only for a configured device, and `configure`
  offered while one has a form (`SETTINGS_PAGES`, `settings_form`, `SettingsContext::is_new`);
- adding, redefining and removing an entity of a running device, used today for the option.

## Risks / Trade-offs

Failure Mode Analysis (pairing and identities, the TV connection and its reconnect, files written to
the config directory, the setup flow):

- [A TV reports voice only at some connections] → A connection only adds support, so the entity
  appears at the first report and stays; no flapping (D1).
- [A connection adds support while a Remote uses the TV] → One more connection to ask for voice; the
  entities stay available through the short interruption; once per TV (D2).
- [The TV stops offering voice after an update] → The entity stays; the crate asks only for what the
  TV offers; a voice command ends with "service unavailable". "Pair a TV again" removes it.
- [A TV gains voice after an update] → Its next connection adds the entity, without a setup.
- [The store cannot be written when a connection adds support] → Logged as every store effect; the
  next connection tries again; nothing reconnects until the record changes.
- [Two reports before the record arrives] → The second writes nothing (the setter writes only a
  change).
- [The setup and a connection change the same TV at once] → `merge` keeps what the running driver
  stored unless the setup changed it (D1).
- [More TVs are connected with voice active than today, since no option holds it back] → The same
  connection as for a TV with the option on today; a voice session the TV asks for unasked is
  declined and logged at `debug`. Device check 8.9 confirms that the TV's own remote and its voice
  button keep working.
- [A pairing removes an entity the Remote uses] → Only when the reading finds no voice; the Remote's
  activities that use it lose it as when the option is unticked today; logged at `info` (D11).
- [A TV reports no Android version, or an odd value] → The field is left out; a value is cut at 64
  characters; nothing depends on it (D9).
- [A version changes at every connection] → Written when it differs, as push-to-talk; no reconnect,
  no entity change.
- [A backup of an older version is restored] → Read by D3; a changed support connects the TV again
  and adds or removes the entity, as a changed option did.
- [A record with both `supports_voice` and `voice`, for example written back by an earlier version]
  → `supports_voice` wins; `voice` is dropped (D4).
- [A damaged `supports_voice` or version (another type)] → Read as `false` or empty, as
  `supports_push_to_talk`; a connection adds support again.
- [A downgrade to an earlier preview] → Its voice option is off until ticked again; the kept members
  are read again after an upgrade (D4).
- [A settings page from before the update is answered with `voice`] → The field is ignored (D6).
- [The menu now offers "configure" in the normal setup and preselects it] → As in the advanced setup
  today; add stays one choice away. The amended `setup-flow` requirement says it (D8).
- [The open changes are archived before the implementation] → The requirements of D8 are then
  MODIFIED in this change's delta instead (tasks 6.1).

## Migration Plan

Upgrade: every stored TV, backup and Python import is read by D3. A TV whose voice option was on
keeps its voice-assistant entity, with the same identifier, also before any connection. A TV whose
option was off gets the entity at its first connection after the update that reports voice, and is
connected once more to ask for voice; the user does nothing, and its other entities, options and
identifiers stay. The versions of a TV are stored at its next connection. The member `voice` is
gone after the first write. Rollback: a revert of the implementing pull request; an earlier version
finds no `voice` and shows its option off.

Verification target:

- **Unit tests:** the protocol crate (the TV's `os_version` kept, empty when absent, dropped for
  another `os`; `software_version` unchanged); the record (the table of D3; the new members written
  always and `voice` not written; kept next to an unknown member; `merge`; `changed` reports a
  change of support as `connection` and `entities`, of a version as neither; a version cut at 64);
  the store (`set_supports_voice` only sets `true` and writes nothing when set); the Python import
  (`use_voice` true, false, missing, not a boolean); `paired` (support both ways, versions, a
  reading that fails); the device page (its fields for a Chromecast with voice, push-to-talk and
  both versions, a TV without voice, a TV with unknown manufacturer, model and versions, where the
  fields are left out, a SHIELD with apps paired, forgotten and not paired, a marked TV; no form
  after a pairing; a form in the normal and the advanced setup); the options page (no voice field;
  a page answered with `voice` changes nothing); the target and the session options (voice and
  push-to-talk asked for exactly when the TV is stored as supporting voice); the machine
  (`offers_voice` on a TV stored without support emits `SupportsVoice`, on a TV stored with it
  nothing, and no report ever emits a removal; a later `Configured` with `voice` connects again
  once; versions that differ emit `Versions`, the same or empty ones nothing; push-to-talk as
  before).
- **The SDK's test client (`TestRemote`)** with the simulated TV: a TV stored without voice that
  reports voice gets the voice entity in the available entities without a restart, and the
  simulated TV sees one more connection that asks for voice; a TV stored with voice that stops
  reporting it keeps the entity; the driver started with a TV stored with voice and the simulated
  TV unreachable offers the voice entity; the menu of the normal setup offers "configure",
  preselected, and its device page shows the stored fields without a connection; the advanced setup
  shows the device page, then the options page without a voice field; "Pair a TV again" of a TV
  stored with voice that no longer offers it removes the entity and keeps the other two; a new
  pairing of a TV with voice offers the voice entity with the others; the backup: a backup of an
  older version with `voice: true` and with `voice: false`.
- **The suite three times**, clippy, fmt, docs, the header check, `cargo deny`, the parent and
  OpenSpec version checks, `openspec validate`.
- **Device checks** (tasks group 8).

## Deviations

Recorded by the implementing pull request.

- **The scenario "Voice asked for but not supported" keeps its name** (D8, tasks 6.1). The table
  renames it "Voice not supported", but `openspec validate --strict` refuses a MODIFIED block that
  drops a scenario of the living spec by name. Its text is the new one (WHEN a TV that does not
  support voice is paired, THEN it is stored as not supporting voice); the name still fits, since
  the reading after a pairing asks the TV for voice.
- **"What is stored for a TV" is worded more tightly** (D8). With the voice support and the two
  versions added, the requirement text grew over the 500 characters that `openspec validate
  --strict` allows. The same members and the same rule for the identity are said in fewer words.
- **The device task tests pass a changed record through the task's watch of the record** (tasks
  3.3), as the registry does after a change of the store; the device task tests run without a
  registry, as in `reconnect-policy`. The test with the simulated TV and the registry
  (`tests/voice.rs`) checks the whole path.
- **The scripted network of the tests grants voice only where its TVs offer it** (tasks 3.3), as
  the protocol crate does; they offer it only after `offer_voice(true)`. It also reports versions
  (`report_versions`), and the simulated TV of `fake-tv` reports an Android version when its
  configuration has one (`TvConfig::os_version`, empty by default). Both are test support.
- **The machine emits `SupportsVoice` at every ready session while its `Target` says not
  supported** (D1). Two reports before the record arrives emit it twice; the store's setter writes
  only the first, and the `info` line of D11 is logged only for a write that changed the record.
- **The `info` line of a pairing that changes voice support is also logged for a new TV** whose
  reading finds voice: a new TV starts as not supporting voice.
- **The values of the device page that are stored as reported** (name, identifier, address,
  manufacturer, model, versions) are shown as they are in every language. The note under the fields
  carries the page title as its label, as the note of the options page does.

- **The connection that adds support is not told to the SDK at once** (D2, tasks 3.4). Found by a test of
  `connect-wait` that failed once in the CI: it restored a record from before the support was stored.

## Open Questions

None for the plan. Device check 8.10 records which TVs report their Android version (D9).
