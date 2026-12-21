# Design

## Context

See proposal.md for why. Constraints: ADR 0003 (the machine of a TV decides what a connection asks
for, from plain values of its `Target`), the change `voice-assistant` (open, implemented in #258,
its device checks V.1 to V.7 wait; its D9 the session options per connection, D16 the profiles,
D17 push-to-talk support as device information), `device-store` D3 (a member an earlier version
does not know is kept), `setup-flow` (the settings page and the 15 catalogs), and the open change
`shield-apps`, whose delta modifies "Options are off unless the user enables them".

### Decisions of the maintainers (2026-12-21)

| # | Decision | Where |
|---|---|---|
| 1 | **Voice is a regular feature of the Rust driver.** It works reliably now. The option "Google voice commands" is removed from the settings page. | D6 |
| 2 | **The voice-assistant entity of a TV is offered automatically if the TV supports voice.** | D1, D5 |
| 3 | **Whether a TV supports voice is learned only in the setup**, by the reading of the TV after a pairing, never during normal operation. A connection activates voice for a TV stored as supporting it, as it does today for a TV with the option on; that is using the feature, not detecting it. | D1, D2 |
| 4 | **TVs stored before, backups and the Python import:** a stored voice option that is on counts as supported; otherwise not supported, and no voice entity until the TV is set up again. Documented in `docs/settings.md` and in the migration plan. | D3, D4 |
| 5 | **Support changes only through a setup.** A TV whose setup now finds no voice loses the entity; it was set up again on purpose. | D5 |
| 6 | **Push-to-talk stays as it is** (`voice-assistant` D17: learned at the pairing and at every connection). | Non-Goals |
| 7 | **The Python driver (`main`) is not changed.** It keeps its option "Preview feature: Enable Google voice commands". | Non-Goals |

### Current State Analysis

Measured against `rust` at `83f8963` (#291), with the SDK at its pin `4889755`. Paths are relative
to `crates/intg-androidtv/` unless named otherwise. There is no Python code to replace; the Python
driver's `use_voice` is only read by the import.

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

**The setup.** The TV is read only after a pairing: a new pairing (`src/setup/pairing.rs:102`) and
"Pair a TV again" (`:171`), both through `read` (`:315-353`), which connects with the new identity
and `Options { voice: true, ptt: false, .. }` (`src/setup/search.rs:220-242`) and returns
`DeviceRead { voice: supported ∋ VOICE, push_to_talk: supported ∋ PTT_ASSISTANT }`. A reading that
fails or runs out of time is logged and gives `None`: the TV is stored without the information
(`pairing.rs:340-351`). `paired` (`:356-384`) turns the option off when the TV does not support
voice (`:378-380`), stores push-to-talk support (`:381`) and records the support for the settings
page with `setup.voice_supported_is` (`:382`). "Configure a device" does **not** read the TV:
`settings_form` and `apply_settings` (`src/setup/mod.rs:147-159`) work on the stored record, with
the set `no_voice` of the TVs that reported no voice since the driver started (`:57-58`,
`:110-126`). The settings page shows the checkbox `voice` (`src/setup/settings.rs:33`) only when
`voice_supported` (`:79-83`, `:112-118`), and `apply` sets the option only then (`:235-236`,
`:296-298`). Text key `settings.voice` (`src/setup/texts.rs:130-131`), "Google voice commands" in
`locales/en_US.json:75` and in each of the 15 catalogs.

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
The pairing reading asks every TV for voice today (`search.rs:225-233`), and every TV with the
option on is asked for voice and push-to-talk at every connection. A TV that is asked for a voice
session nobody started is declined by the crate (`androidtv-remote-protocol` "A voice session
nobody started is declined", logged at `debug`, `task.rs:1459`).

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
`:897-903`), `python.rs` (`:605-685`) and `machine.rs`.

**Docs.** `docs/settings.md:34-36` (the option in the list of the advanced setup), `:93-115`
("Google voice commands": "With the option *Google voice commands* of a TV"; "The option asks the
TV for voice when the driver connects"), `:135-136` (known issue "Voice commands are a recently
reverse-engineered feature and may not work on all devices"); `README.md:33-37` ("if the option
*Google voice commands* is enabled"); `CHANGELOG.md:25` ("for each TV with the option"), `:53`
("voice commands are no longer marked as a preview in the setup"); `docs/specs/rust-migration/PLAN.md`
§10. No ADR names the option.

**Requirements that name the option.** Living: `voice-assistant` "A TV with voice has a
voice-assistant entity" (and its Purpose, "marked as a preview", which `voice-assistant` removes at
its archive); `driver-setup` "A TV has options in the advanced setup" and "Options are off unless
the user enables them"; `device-configuration` "What is stored for a TV" and "The device list of
the Python driver has a known form"; `device-pairing` "What the TV supports is determined after
pairing"; `androidtv-remote-protocol` "Features are a bit set" ("when voice is enabled for the
TV"). Open deltas: `voice-assistant` modifies the three of `driver-setup`, `device-configuration`
and `device-pairing` named first; `shield-apps` modifies "Options are off unless the user enables
them"; `protocol-crate` modifies "Features are a bit set"; `remote-entity` modifies "A TV has
options" and "What is stored", and `voice-assistant`'s blocks build on its.

## Goals / Non-Goals

**Goals:**

- Every TV whose setup found voice has its voice-assistant entity, without an option.
- No option, no setting and no preview mark for voice.
- What a TV supports is examined in the setup only; a normal connection uses what is stored.
- An upgrade keeps every voice entity a user has.

**Non-Goals:**

- Learning voice support at a connection (decision 3).
- Reading the TV in "Configure a device" (D3).
- Changing push-to-talk support, its learning or the profiles (decision 6).
- The Python driver (decision 7).
- Anything of the voice session itself: audio, profiles, waits and errors stay as `voice-assistant`
  planned them.

## Decisions

### D1 Voice support is device information, learned in the setup

- `Tv` gains `supports_voice: bool` beside `supports_push_to_talk`, with a getter and a setter. It
  is device information, not an option: `Options::voice` goes.
- `paired` sets it from the reading: `tv.set_supports_voice(read.voice)`. A reading that fails
  (`None`) leaves it as stored; a new TV then has `false`. This holds for a new pairing and for
  "Pair a TV again", the two places that read the TV.
- Nothing else sets it: the device task and its machine do not learn it, `DeviceInfo::voice` goes,
  and "Configure a device" does not change it.
- `merge` takes it as push-to-talk support: the setup's value where the setup changed it against
  `before`, else the stored one.
- The reading keeps asking for voice (`search.rs:225-233`) and reads the TV's offer, as today.

*Alternatives:*

- **Learn it at every connection, as push-to-talk** (the first draft of this plan). Rejected by the
  maintainers (decision 3): a connection would have to ask every TV for voice to find out, and what
  a TV supports is examined in the setup.
- **Keep the option, on by default.** Rejected: decision 1 removes it.
- **Offer the entity for a TV whose support is unknown.** Rejected: a TV without voice would show
  an entity that always fails.

### D2 A connection uses voice for a TV stored as supporting it

The `Target` field `voice` is filled from `tv.supports_voice()` instead of the option, and
`session_options` asks for voice and push-to-talk when it is set (`voice: supports, ptt: supports`),
exactly as for a TV with the option on today. A TV stored as not supporting voice is connected
without voice, as with the option off. A change of `supports_voice` stays a `connection` change of
`Tv::changed` and an `entities` change: only a setup or a restore makes it, and the machine
connects again to ask for the new features (`machine.rs:1076-1101`, unchanged).

What the TV is asked for is harmless also when the stored support is wrong: the crate asks only for
what the TV offers (CSA), so a TV that no longer offers voice is connected without it and a voice
command ends with "service unavailable".

Push-to-talk support is still read at every connection from the TV's offer, whatever was asked for
(`network.rs:338`), and stored when it differs (decision 6).

### D3 TVs stored before, backups and the Python import

| Source | Read as |
|---|---|
| A record with `supports_voice` | its value; `voice` is ignored |
| A record without `supports_voice`, `voice` is `true` | supporting voice |
| A record without `supports_voice`, `voice` is `false`, missing or not a boolean | not supporting voice |
| A device list of the Python driver, `use_voice` is `true` | supporting voice |
| `use_voice` is `false`, missing or not a boolean | not supporting voice |

A stored `true` means supported: the pairing turned the option off for a TV that reported no voice
(`pairing.rs:378-380`, and the Python driver did the same, living `device-pairing` "Voice asked for
but not supported"). It could be wrong only for a TV whose reading failed at its pairing and whose
user then ticked the option; such a TV had the entity before and keeps it (D5).

A TV whose option was off, or that was imported with `use_voice` off, gets no voice entity, even if
it supports voice, until the user pairs it again with "Pair a TV again" (outside the advanced setup
too). "Configure a device" does not read the TV (CSA) and so does not help. `docs/settings.md` and
the `CHANGELOG.md` entry say so.

*Alternatives:*

- **"Configure a device" reads the TV.** It would spare the code on the TV, but adds a connection
  with a waiting page to the settings page, which has none today, and a second place that learns
  support. Not in this change; a later change can add it if users ask for it.
- **Learn it at the first connection after the upgrade.** Rejected by decision 3.

### D4 The stored members

- `supports_voice`, a boolean, written always, after `supports_push_to_talk`.
- `voice` is read only when `supports_voice` is absent (D3), taken out of the record either way, and
  no longer written: one member, one meaning. After the first write of a TV it is gone.
- A backup carries `supports_voice`; a restore reads a backup as the store does (D3). A backup of an
  older version with `voice: false` on a TV that supports voice gives a TV without the entity until
  it is paired again.
- An earlier version of the Rust driver keeps `supports_voice` as an unknown member and reads no
  `voice`: its option is off until the user ticks it again. A downgrade among previews is not a
  compatibility contract; the Python driver's files are not touched.

*Alternative:* keep writing `voice` as a copy of `supports_voice`, for an earlier preview. Rejected:
a second member with the same meaning, kept for a downgrade that costs one tick.

### D5 The entity follows the stored support

- `TvEntities` adds the voice-assistant entity when the TV is registered and `supports_voice()` is
  set (`entities/mod.rs:373-375`), and `follow_voice` uses `supports_voice()` where it used the
  option: removed when it becomes `false`, added when it becomes `true`, redefined as before.
- Support changes only through a setup or a restore (D1), so the entity changes only then:
  - **A new TV with voice:** stored with `supports_voice` by the pairing; its three entities are
    added before the setup ends, as the SDK ends a setup once the driver has added a new TV's
    entities, so the Remote offers the voice entity with the others.
  - **Paired again, voice found where there was none** (a TV stored before with the option off):
    the entity is added; the Remote finds it in the available entities and the user adds it.
  - **Paired again, no voice found:** the entity is removed. The Remote no longer finds it in the
    available entities; where it was configured, the Remote keeps it without an entity of the
    driver behind it, as today when the user unticks the option. The TV was set up again on
    purpose (decision 5).
  - **The TV stops offering voice, for example after an update, without a new setup:** nothing
    changes in the store; the entity stays, a voice command ends with "service unavailable"
    (D2). Pairing the TV again removes it.
  - **The TV starts to offer voice without a new setup:** no entity until it is paired again.
- No entity is configured on the Remote by the driver: the driver offers, the user adds.

### D6 The setup

- The checkbox `voice`, the text key `settings.voice` (in `texts.rs` and all 15 catalogs), the
  parameter `voice_supported` of `settings` and `apply`, and `no_voice`, `voice_supported` and
  `voice_supported_is` of `TvSetup` go. No new text: nothing replaces the option.
- A settings page answered with a `voice` field (a page shown before the update) is read without it:
  `apply` reads only its own fields.
- `entity.voice`, the name of the entity, stays.

### D7 Requirements that open changes modify are amended in place

Four requirements that name the option are modified by open changes. This change's delta does not
MODIFY them again; the implementation amends those deltas in place (tasks 5.1), as `connect-wait`
amended `voice-assistant` (its D5) and `reconnect-policy` amended `device-connection`:

| Delta | Requirement | Amendment |
|---|---|---|
| `voice-assistant`, `driver-setup` | A TV has options in the advanced setup | "and voice, not marked as a preview feature" goes from the description; the scenario "Options of an advanced setup" offers "the three options" and adds "and no option for voice"; the scenario "Voice is not a preview" goes (this change's ADDED "Voice is not an option of a TV" says it) |
| `voice-assistant`, `device-configuration` | What is stored for a TV | "whether it supports voice" joins the device information; "voice" leaves the list of options; the scenario "A stored TV without push-to-talk support" ends "until the driver next connects to it" (the voice clause goes; this change's ADDED requirement covers it) |
| `voice-assistant`, `device-pairing` | What the TV supports is determined after pairing | the scenario "Voice asked for but not supported" becomes "Voice not supported": WHEN a TV that does not support voice is paired, THEN the device is stored as not supporting voice |
| `shield-apps`, `driver-setup` | Options are off unless the user enables them | the scenario "Defaults" lists "Google Cast, Google Cast volume and internet metadata disabled" |

Why amend, not MODIFY here or wait:

- A second MODIFIED block of a requirement another open change modifies works only if the two are
  archived in order and the later copies the earlier; `openspec validate` does not check it (it
  passes today with `remote-entity` and `voice-assistant` both modifying "A TV has options in the
  advanced setup"). Amending keeps one block per requirement.
- Amending in the implementation, not in this plan, keeps the open deltas true to the code until the
  code changes, and the device checks of `voice-assistant` run against the option until then.
- Waiting for `voice-assistant` and `shield-apps` to be archived would hold the change for their
  device checks, which the maintainers have not scheduled.
- If either is archived before the implementation, the implementation adds the requirement as
  MODIFIED to this change's delta instead (tasks 5.1).

`androidtv-remote-protocol` "Features are a bit set" ("for voice when voice is enabled for the TV",
modified by `protocol-crate`) is not amended: it describes the client, which asks for voice when
its caller enables voice for the TV; the driver now does so for a TV stored as supporting voice.

### D8 Logging

`paired` logs at `info`, with the TV, whether the reading found voice, and when a TV paired again
changes its support, the old and the new value. The `debug` line of the session options
(`task.rs:1178`) is unchanged. Nothing new at a connection.

### Bounds

No queue, buffer, timeout or retry is added or changed. The reading after the pairing keeps its
limit (`CONNECT_TIMEOUT`); when it runs out, D1 keeps the stored value.

### What the SDK does not provide

Nothing is missing: adding, redefining and removing an entity of a running device are used today
for the option (CSA).

## Risks / Trade-offs

Failure Mode Analysis (pairing, the TV connection, files written to the config directory, the setup
flow):

- [A TV stored before with the option off supports voice] → No entity until "Pair a TV again";
  `docs/settings.md` and `CHANGELOG.md` say so (D3). Accepted by the maintainers (decision 4).
- [The reading after the pairing fails] → A new TV is stored without voice, a TV paired again keeps
  its stored support; the warning that the TV could not be read is logged as today. Pairing again
  later reads it.
- [A TV stops offering voice after an update] → The crate asks only for what the TV offers; a voice
  command ends with "service unavailable"; the entity stays until the TV is paired again (D5).
- [A TV starts to offer voice after an update] → No entity until it is paired again (decision 3).
- [More TVs are connected with voice active than today, since no option holds it back] → The same
  connection as for a TV with the option on today; a voice session the TV asks for unasked is
  declined and logged at `debug`. Device check 7.6 confirms that the TV's own remote and its voice
  button keep working.
- [A setup that pairs a TV again removes an entity the Remote uses] → Only when the TV reports no
  voice; the Remote's activities that use it lose it as when the option is unticked today; logged at
  `info` (D8).
- [A backup of an older version is restored] → Read by D3; a changed support connects the TV again
  and adds or removes the entity, as a changed option did.
- [A record with both `supports_voice` and `voice`, for example written back by an earlier version]
  → `supports_voice` wins; `voice` is dropped (D4).
- [A damaged `supports_voice` (not a boolean)] → Read as `false`, as `supports_push_to_talk`.
- [A downgrade to an earlier preview] → Its voice option is off until ticked again; the kept
  `supports_voice` is read again after an upgrade (D4).
- [A settings page from before the update is answered with `voice`] → The field is ignored (D6).
- [The open changes are archived before the implementation] → The requirements of D7 are then
  MODIFIED in this change's delta instead (tasks 5.1).

## Migration Plan

Upgrade: every stored TV, backup and Python import is read by D3. A TV whose voice option was on
keeps its voice-assistant entity, with the same identifier. A TV whose option was off has no voice
entity after the update, even if it supports voice; the user pairs it again with "Pair a TV again"
to get it, and its other entities, options and identifiers stay. The member `voice` is gone after
the first write. Rollback: a revert of the implementing pull request; an earlier version finds no
`voice` and shows its option off.

Verification target:

- **Unit tests:** the record (the table of D3; `supports_voice` written always and `voice` not
  written; kept next to an unknown member; `merge`; `changed` reports a change of support as
  `connection` and `entities`); the Python import (`use_voice` true, false, missing, not a
  boolean); `paired` (a reading with voice, without voice, and none, for a new TV and a TV paired
  again); the settings page (no voice field for any TV; a page answered with `voice` stores nothing
  of it); the target and the session options (voice and push-to-talk asked for exactly when the TV
  is stored as supporting voice); the machine (a changed support connects again; a connection to a
  TV that offers voice stores nothing about voice).
- **The SDK's test client (`TestRemote`)** with the simulated TV: a new pairing of a TV with voice
  offers the voice-assistant entity with the others and shows no voice field; a TV without voice
  has no voice entity; "Pair a TV again" of a TV stored without voice that now offers it adds the
  entity without a restart, and of a TV with voice that no longer offers it removes the entity and
  keeps the other two; a TV stored without voice that offers voice at a connection stays without an
  entity and is not asked for voice; the backup: a backup of an older version with `voice: true`
  and with `voice: false`.
- **The suite three times**, clippy, fmt, docs, the header check, `cargo deny`, the parent and
  OpenSpec version checks, `openspec validate`.
- **Device checks** (tasks group 7): a TV with voice paired fresh; a TV without voice; a TV
  configured with an older version with the option off, before and after "Pair a TV again"; a
  Python import; a SHIELD; a Chromecast.

## Open Questions

None. Whether "Configure a device" should also read the TV is a possible later change (D3).
