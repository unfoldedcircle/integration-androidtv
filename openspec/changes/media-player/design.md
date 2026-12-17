# Design

## Context

See proposal.md for why. Constraints:

- **ADRs.** ADR 0002 (one task per TV, channels, no shared state behind locks; ask, do not work
  around the SDK), ADR 0003 (the machine decides whether a command can be sent; the task executes
  and holds no policy; what the entity shows is a second pure function owned by the same task,
  item 6), ADR 0005 (the protocol crate sends a key with a direction or a link, nothing more),
  ADR 0009 (every command of a TV passes one pure sequencer in its device task; handlers do not
  sleep between key presses; a started long press is ended by the task). Nothing here reopens
  them.
- **Living specs.** `media-player-entity`, `command-mapping`, `power-and-volume`,
  `app-launching`: implemented as they stand. `connection-lifecycle` (availability, which the SDK
  shows from M3a's link), `cast-media-info` and `app-metadata` (M6b and M7 fill what they add),
  `driver-runtime` (texts in every language; M3c adds no text of its own: the entity is named
  after the TV).
- **The plans on `rust`.** M3a `device-connection` (implemented, #227): `DeviceCommands`,
  `Command`, `TvView`, `DeviceHooks`. M3b `device-store` (implemented, #224): `Tv`, `Options`,
  `Tv::changed`. M3d `remote-entity` (planned, #225): its design D4 lists what it needs from M3c,
  D7 the sequencer, D15 the long-press duration.

### Decisions of the maintainers (2026-12-17, on #239)

| # | Answer | Where |
|---|---|---|
| 1 | Profiles and the app list stay files read from the configuration directory, not compiled into the program: a planned feature lets a user upload custom profiles. The built-in copy of `apps.json` as a fallback stays. The design must not block the upload; the upload itself is a later change. | D3, D4 |
| 2 | `volume`, `source` and `muted` that cannot be cleared are not an SDK gap: the Integration API does not define `null` for them, which needs system changes, and the SDK answered it already (SDK change `media-clear-and-command-log`, Non-Goals). A known limitation; no SDK issue. | D9 |
| 3 | Every text for a user that M3c adds is in every language the SDK offers (15 at `3dea021`), through the driver's catalogs. Never a subset. | D14 |

### Current State Analysis

Measured against `rust` at `9570f06` (#232), the SDK at `3dea021` (integration-rust-sdk `main`;
the pin is `54b7799` and moves to `3dea021` in a parallel pull request), and the Python driver on
`main` at `7a498bb` (0.10.1).

**The Rust driver.**

- `crates/intg-androidtv/src/main.rs:43-45` starts the registry with `NoEntities`: no entity, so
  no TV is ever wanted and none is connected (M3a design D15).
- `src/device/view.rs:29-43`: `TvView` (`connected(&TvInfo)`, `report(&Report)`, `ended()`,
  `released()`), synchronous, called by the task in order. `:49-73`: `DeviceHooks` (`added`,
  `updated`, `removed` asynchronous; `view(&Tv)`), one value for every TV. `:76-105`:
  `NoEntities`, `NoView`.
- `src/device/registry.rs:161`, `:182`, `:209`, `:305`: the registry calls `added`, `updated`,
  `removed` and `view` and keeps an entry per TV with its `DeviceHandle` and record.
- `src/device/commands.rs:38-48`: `Command::{Key { key, direction }, LaunchApp(String)}`
  (`#[non_exhaustive]`); `:63-74` `CommandError`; `:90-103` its mapping to 409, 400, 503; `:26`
  queue of 8, `:30` reply limit 12 s, `:33` at most 8 commands in flight.
- `src/device/machine.rs:107-126`: `TvInfo` (manufacturer, model, identifier) and `Report` (only
  the changed `power`, `app`, `volume`); `:129-135` `Route::{Remote, Cast}`; `:194-199`
  `Event::Command { id, route }`, the gate.
- `src/device/task.rs:401`: commands are taken while fewer than 8 are in flight; `:629-633`
  passes `Present` to the view; `:656-686` sends a key or a link through the session's request
  handle and answers. Nothing orders key presses beyond the SDK's one-at-a-time lane, and nothing
  holds or ends a long press.
- `src/store/record.rs:78-88`: `Options` (`cast_media_info`, `cast_volume`, `volume_step`,
  `internet_metadata`, `voice`); `:121-130` `Changed` (`connection`, `mark`, `device_info`,
  `entities`); `:303-311` `Tv::changed`.
- The protocol crate: `KeyCode: FromStr` (`crates/androidtv-remote/src/keycode.rs:39-60`) takes a
  name with or without `KEYCODE_` in any case, or a number; a string of digits is read as a
  number. `app_link` (`src/core/session.rs:799-809`) sends a link with a scheme unchanged and
  anything else as `market://launch?id=…`. `Volume { level, max, muted }`
  (`src/core/session.rs:196-203`).
- `config/profiles/` holds the six profiles of the Python driver; `tools/package.sh:31` packs
  `config/` into the archive and `:43` checks `config/profiles/default.json` is in it.

**The SDK** (`3dea021`):

- `MediaPlayer::entity(id, name)`, `with_features`, `with_device_class`,
  `with_simple_commands` (`entity/media_player.rs:86`), `with_attributes`.
- `parse_command` (`:905-970`): a command id that is not a command of the API
  (`uc_api::MediaPlayerCommand::from_str`, case-sensitive, `:913`) becomes
  `MediaPlayerCommand::Simple(name)`; parameters are checked before the handler (`volume` 0–100,
  `:930`; `select_source` needs `source`); `MediaPlayerCommand::from_name` (`:807`) and `name()`
  (`:826`) go between command ids and typed commands. The API model has no `search` command and no `search` feature.
- `MediaPlayerUpdate`: `state`, `volume` (`:445`), `muted`, `source`, `source_list`, `title`,
  `clear_media()` (`:396`); the generic `clear` is private (`:383`): **`volume`, `source` and
  `muted` cannot be cleared** once set.
- `rules::command_names` (`entity/rules.rs:115-132`): an entity whose simple commands hold a
  name with another character than `A-Z`, `0-9`, `/_.:+#*°@%()?-`, or longer than 60, is refused
  as a whole.
- `DeviceHandle::add_media_player`, `add_entity` (`device.rs:169`, `:185`);
  `EntityHandle::update` is `async` (`entity/handle.rs:324`); `redefine` keeps the attributes
  and the handler (`:353`).
- Commands of the entities of one device run one at a time with a 10 s deadline from their
  arrival (`openspec/specs/entity-commands`, `device-lifecycle`).
- `ucr-integration-testing`'s `RemoteSimulator` drives the driver in-process.

**The Python driver** (`main` at `7a498bb`), which M3c replaces:

| What | Where |
|---|---|
| Entity id = TV id for the media player, `<type>.<id>` otherwise | `src/config.py:23-28` |
| Entity definition: profile features, simple commands, device class `TV` | `src/media_player.py:26-40` |
| Command handler: on, off, select_source, volume keys, volume, seek, else the mapping | `src/media_player.py:43-83` |
| Changed-attribute filter, without `media_type` (D-MP-2) | `src/media_player.py:85-115` |
| Built-in mapping, Google Cast features, key press actions, profile, resolution order | `src/profiles.py:25-74`, `:76-84`, `:87-94`, `:107-143` |
| Built-in default profile, loading (sorted with `str.swapcase`, D-CM-1), first match wins (D-CM-2) | `src/profiles.py:156-195`, `:197-225`, `:227-263` |
| Profiles loaded from `<config dir>/profiles` at start | `src/driver.py:418-419` |
| Profile matched per TV, entities registered | `src/driver.py:278`, `:320-331` |
| Long press 0.8 s with `asyncio.sleep` in the command | `src/tv.py:74`, `:918-953` |
| on/off only when needed, `POWER` | `src/tv.py:883-902` |
| select_source: apps, inputs, link | `src/tv.py:904-915`, `:961-969` |
| State and media from the app; home/screensaver; title = app name | `src/tv.py:715-799` |
| Power report sets `ON` even with an app in front (D-MP-4) | `src/tv.py:805-816` |
| Volume raw level (D-PV-5) | `src/tv.py:827-832` |
| Source list sent on connect only (D-AL-1) | `src/tv.py:847-854` |
| Volume keys, or Google Cast with the volume step | `src/tv.py:1112-1159` |
| App tables `Apps`, `IdMappings`, `NameMatching`; home screen and screensaver tests | `src/apps.py:4-21`, `:23`, `:60`, `:112` |
| Inputs | `src/inputs.py:8` |

## Goals / Non-Goals

**Goals:**

- Every requirement of `media-player-entity`, `command-mapping`, `power-and-volume` and
  `app-launching` that does not need Google Cast or the internet is met by the build of M3c, and
  is decided by a pure part (resolution, planning, reducer, sequencer) tested without a network.
- An upgraded Remote finds the same entity identifiers; a stored button keeps doing what it did,
  minus the defects the baseline fixes.
- M3d builds its remote entity on M3c's resolution, planning, profile, state and hooks without
  changing them (D12).
- No key is left held while the connection is open (ADR 0009).

**Non-Goals:**

- Google Cast: media information, `volume`, `seek`, Cast volume steps (M6b). M3c answers what
  needs it as the specs say for "no Google Cast connection" (D8).
- App names and icons from the internet, the Android TV image and app icons (M7). Until M7,
  `media_image_url` has no value (D9).
- A user-editable app list (#50), installed apps (D-AL-3), text input (D-CM-9).
- The remote entity (M3d), voice (M5), the setup and its texts (M4).
- Changes to the protocol crate, the machine or the store.

## Decisions

### D1 Modules

All in `crates/intg-androidtv/src/`:

| Module | What | Pure |
|---|---|---|
| `profiles.rs` | profile file format, loading with its bounds, selection, the built-in default | loading reads files once at start; parsing and selection pure |
| `apps.rs` | the app tables (data file), the inputs, source selection, naming of the foreground app, home screen and screensaver | loading once at start; the rest pure |
| `entities/mod.rs` | the hooks (D11): per TV, the entities and their channels | — |
| `entities/resolve.rs` | the command resolution and the built-in mapping (D5), for both entities | yes |
| `entities/plan.rs` | a resolved command into a run (D6), for both entities | yes |
| `entities/state.rs` | the reducer of the TV's reports and the published state (D9) | yes |
| `entities/media_player.rs` | definition (D2), handler (D8), the view and its updater (D10) | — |
| `device/sequencer.rs` | the sequencer of ADR 0009, its core (D7) | yes |
| `device/commands.rs`, `device/task.rs`, `device/view.rs`, `device/registry.rs` | M3a's, extended (D7, D11) | — |

The pure modules have no Tokio and no SDK types in their interfaces except the SDK's
`MediaPlayerFeature` and `MediaPlayerCommand` names where a table needs them; the import test of
M3a (`tests/machine_has_no_io.rs`) is extended to `sequencer.rs`, `resolve.rs`, `plan.rs` and
`state.rs`.

### D2 The entity and its definition

- **Identifier**: the TV's identifier, without a prefix (`media-player-entity`; Python
  `src/config.py:26-27`). M3b keeps it unchanged, so the identifier of an upgraded TV is the one
  the Remote stored.
- **Name**: the TV's name (`Tv::name()`), as one text. A rename in the setup redefines the entity
  (D11).
- **Device class** `tv`.
- **Features**: the profile's (D3), then the seven of the option "Google Cast media information"
  (`media_album`, `media_artist`, `media_image_url`, `media_position`, `media_duration`,
  `media_type`, `seek`) if it is enabled for this TV, without duplicates; `volume` removed, then
  added back exactly when "Google Cast volume" is enabled. Computed per TV from the profile and
  the record, never by changing the profile (D-MP-1). A feature the SDK does not know (`search`
  of the shipped profiles; the API has none) is left out, as the Python driver did
  (`src/profiles.py:274-278`).
- **Simple commands**: the profile's, in its order, without the names the SDK refuses (spec delta
  "A simple command with a name the Remote does not accept is left out"); none left → no option.
  The check is the SDK's rule (`entity/rules.rs:115-132`): `A-Z`, `0-9`, `/_.:+#*°@%()?-`, 1 to
  60 characters; names over 20 are taken with the SDK's warning (`KEYCODE_RIGHT_BRACKET` of the
  default profile). The check runs when the profile is loaded, so the log names the file once.
- **Initial attributes** (`with_attributes`): `state` `UNKNOWN`, `source_list` from the app table
  (D-AL-1: part of the entity from the start), the media attributes cleared. After a restart of
  the driver nothing earlier is known, so `UNKNOWN` (`media-player-entity` "First subscription
  after a start").

The entity is added with `DeviceHandle::add_entity` (no media browser) to the TV's SDK device, so
the SDK shows `UNAVAILABLE` from M3a's link and orders its commands in the device's lane.

*Alternatives:* `add_media_player` with a browser: nothing to browse. A prefix
`media_player.<id>`: breaks every configured activity.

### D3 Profiles: files read at start, the most specific match

**Where** (resolves D-PK-1 for profiles). The profiles are the JSON files in `profiles/` of the
configuration directory (`UC_CONFIG_HOME`), as the Python driver reads them
(`src/driver.py:418-419`); the archive brings them in its `config/profiles/`. They are read once
at start (`command-mapping` "Profiles are data that ship with the driver"). The built-in default
profile is in the program (D-CM-3: the Python one, `src/profiles.py:162-195`); a file whose
`manufacturer` is `default` replaces it and is not matched as a manufacturer. Built into the
program with files as overrides was considered and not chosen: the spec asks for data separate
from the program, and two sources of the same profile would differ after a custom archive changes
one.

**Format** as the spec states. Parsing is lenient where the spec says so:

- `features`: names compared ignoring case with the SDK's feature names; unknown ones ignored.
- `command_map` entry: `keycode` a JSON string or number, `action` one of `SHORT`, `LONG`,
  `DOUBLE_CLICK`, `BEGIN`, `END` (absent → `SHORT`). An entry whose key code the protocol does not
  know, or whose action does not exist, is skipped with an `error` line naming file and entry
  (spec "Faulty profile data does not stop the driver"). Validating key codes at load means a
  broken entry is found at start, not at the first press.
- **A key code string is always a name.** `"3"` in a profile means `KEYCODE_3`, the digit key,
  as in the Python driver (androidtvremote2 prefixes `KEYCODE_` to every string); only a JSON
  number is a number (`3` is `KEYCODE_HOME`). The protocol crate's `FromStr` reads a string of
  digits as a number, so the driver prefixes `KEYCODE_` to a string without it before parsing.
  The same holds for the built-in mapping: `digit_3` maps to the name `KEYCODE_3`; the string
  `"3"` would be read as the number 3 (`KEYCODE_HOME`) and `"0"` as `KEYCODE_UNKNOWN`. A unit
  test pins `digit_0` to `KEYCODE_0` (7).
- Simple commands checked as D2.

**Selection** (D-CM-1, D-CM-2): every profile whose manufacturer is a prefix of the TV's
manufacturer and, if it names a model, whose model is a prefix of the TV's model, ignoring case;
of those, one with a model before one without; among equals, the first by file name in ascending
order (byte order of the name). None → the default. The manufacturer and model are the stored
ones (`Tv::manufacturer()`, `model()`); M3a stores them at the first connection when they are
empty (its D11 item 3), which changes `device_info` and makes the hooks select again (D11). Until
then the TV has the default profile.

**Bounds**: at most 64 profile files are read (in file-name order; the rest is skipped with a
`warn`); a file over 64 KiB is skipped as unreadable; at most 256 entries of `command_map` and 256
simple commands per profile, the rest skipped with a `warn`. The shipped default profile has 59
simple commands and 3 entries.

**Ready for profiles a user uploads** (maintainers, 2026-12-17; the upload is a later change,
not this one). M3c builds nothing for it, but nothing in M3c has to change for it:

- **Where.** Shipped profiles stay in `profiles/` of the configuration directory; an uploaded one
  goes into a directory of its own next to it, `custom_profiles/`, which M3c neither reads nor
  writes. So an upgrade of the driver, which brings a new `profiles/`, never touches what a user
  uploaded, and a backup can hold the custom profiles without the shipped ones.
- **Which one wins.** M3c gives every loaded profile its origin (shipped, or later custom) and
  selects by a ranking key: origin, then specificity (a model before none), then file name. In
  M3c only `shipped` exists. The proposal for the upload change: a matching custom profile wins
  over every matching shipped one, and a custom `default` replaces the shipped default. That
  change decides it and carries its `command-mapping` delta.
- **Validation and bounds.** The parser is one pure function from the bytes of a file to a
  profile and the list of what it skipped (entries, simple commands, features), the same for both
  origins and with the same bounds (64 KiB per file, 256 entries, 256 simple commands; the 64
  files count per directory). The upload can show that list to the user before it stores a file.
- **A profile that fails to load** is skipped and logged, whatever its origin; the TV then uses
  the next matching profile in the ranking, in the end the default. A broken upload therefore can
  never leave a TV without a profile.
- **Read at start, reloadable later.** M3c reads the profiles once at start and keeps them as one
  immutable set (`Arc<Profiles>`) that the hooks hold. A reload, which the upload needs, replaces
  that set and runs for every TV the same re-selection and `redefine` as a change of its
  manufacturer or model (D11); no restart and no other part changes. The spec's "read at start"
  is changed by the upload change.

*Alternatives:* profiles embedded at build time only. Rejected: a custom archive could not add a
profile without a build (spec), and a user could never upload one (maintainers, 2026-12-17). Reading at every connection. Rejected: the spec says "at start";
the Remote's user cannot change them anyway (D-CM-10).

### D4 App tables: a data file; inputs in the program

**The file** (resolves D-AL-2's form): `apps.json` in the configuration directory, shipped as
`config/apps.json` in the archive and checked by `tools/package.sh`:

```json
{
  "sources":      [{ "name": "YouTube", "link": "https://www.youtube.com" }, …],
  "packages":     { "com.netflix.ninja": "Netflix", … },
  "name_parts":   [{ "part": "youtube", "name": "YouTube" }, …],
  "home_screens": ["com.android.systemui", …],
  "screensavers": ["com.google.android.backdrop", …]
}
```

Its content is the tables of `app-launching` as they stand (the names of D-AL-4: `YouTube`,
`ARTE`, `Ziggo`, `1und1`), plus the name `Projectivity Launcher` for `com.spocky.projengmenu`,
which D-AL-8 adds and the spec's table of known identifiers does not list. `sources` and `name_parts` are lists because their order
is specified. The same file is built into the program (`include_str!`) and used when the file in
the configuration directory is missing or not valid, with a `warn` line: the source list is part
of what activities use, and a damaged file must not leave a TV without it. Bounds: 256 KiB, at
most 1000 entries per table, the rest skipped with a `warn`.

**Inputs** (`HDMI 1` … `VGA 1`, `app-launching` "TV inputs can be selected by name") stay a table
in the program: they are protocol key codes, not app data, and the spec keeps them out of the
source list (D-AL-5).

**Pure functions** for the handler and the reducer:

- `select(source) -> Target`: a source name of `sources` ignoring case → `LaunchApp(link)`;
  else an input name ignoring case → `Key(input key)`; else `LaunchApp(source)` unchanged
  (`app-launching` "A selected source is resolved in a fixed order"). The protocol crate turns a
  package name into `market://launch?id=…` (`app_link`), as androidtvremote2 did.
- `name(package) -> Name`: `packages`, then the first `name_parts` entry contained in the
  package, then the package itself (`app-launching` "The foreground app is named in a fixed
  order"; the internet step is M7's and plugs in between, D12).
- `kind(package) -> Home | Screensaver | App`.

Decided by the maintainers on 2026-12-17: a file in the configuration directory, with the
built-in copy as the fallback. A user-editable app list (#50) stays after the cutover; it would
use a directory of its own as custom profiles do (D3), not the shipped file.

*Alternatives:* tables in the program (as Python). Rejected by D-AL-2 and by the maintainers. Only the file, without a
built-in copy. Rejected: the profiles have a built-in default by spec; the apps deserve the same
robustness, and the copy is the same file of the same build.

### D5 One command resolution for both entities (M3d D4 item 1, 3)

`resolve(profile, name) -> Option<Resolved>`, pure, in the order of `command-mapping` "A command
is resolved in a fixed order":

1. the profile's `command_map` entry of exactly `name`;
2. the built-in mapping of media-player commands by `name` ignoring case (the tables of
   `command-mapping`, among them `on`, `off`, `toggle` → `POWER`, `volume_up`, `volume_down` →
   `VOLUME_UP`/`DOWN`, `mute_toggle` → `VOLUME_MUTE`, `search` → `SEARCH`);
3. `name` starting with `KEYCODE_` (case as given) → that key, if the protocol knows it;
4. `name` of digits only → the key code number, if the protocol knows it.

`Resolved` carries what the command *is* and the key that does it:

```rust
pub struct Mapping { pub key: KeyCode, pub action: Action }  // Action: Short, Long, DoubleClick, Begin, End
pub enum Resolved {
    Key(Mapping),
    Power(Power, Mapping),     // Power::{On, Off, Toggle}
    Volume(Volume, Mapping),   // Volume::{Up, Down, MuteToggle}
}
```

The kind comes from the name (`on`, `off`, `toggle`, `volume_up`, `volume_down`, `mute_toggle`,
ignoring case); the mapping comes from steps 1–4, so a profile can change the power or volume key
(`power-and-volume`: "the key the profile of the TV holds"). `BUILT_IN_NAMES` lists the names of
the built-in mapping for M3d's simple commands (its D5).

**The SDK and the case of names (D-CM-4, checked as the baseline asked).** The SDK parses a
command id with the API model, case-sensitively (`media_player.rs:913`): `play_pause` arrives as
`PlayPause`, `PLAY_PAUSE` and `search` arrive as `Simple(name)`. The handler resolves every
command by its id (`MediaPlayerCommand::name()`), so both reach step 2 and behave as in the Python
driver. No spec delta. A typed command that is not a key (`Repeat`, `Shuffle`, `Mute`, `Unmute`,
`PlayMedia`, `ClearPlaylist`, `SelectSoundMode`) resolves to nothing and is answered "bad request",
as the Python driver did (D-PV-6 defers mute and unmute).

*Alternative:* match the SDK's typed commands directly. Rejected: profile entries are by command
id (`context_menu` on a Chromecast), and M3d resolves names, not typed commands.

### D6 Planning a resolved command into a run (M3d D4 item 2, 6)

`plan(resolved, state, config) -> Plan`, pure, where `state` is the published state (D9) and
`config` the TV's entity configuration (D11: profile, options, long-press duration):

| Resolved | Plan |
|---|---|
| `Key` `Short` | `Send(key, Short)` |
| `Key` `DoubleClick` | `Send(key, Short)`, `Send(key, Short)` |
| `Key` `Long` | `Send(key, StartLong)`, `Wait(long press)`, `Send(key, EndLong)` |
| `Key` `Begin` | `Send(key, StartLong)`; the key stays held (D7) |
| `Key` `End` | `Send(key, EndLong)` |
| `Power(On)` | the key's plan unless the TV last reported that it is on; then nothing |
| `Power(Off)` | the key's plan only if the TV last reported that it is on; else nothing |
| `Power(Toggle)` | the key's plan |
| `Volume(_)` | the key's plan (M6b: a Google Cast step when its option and connection allow) |

- **Nothing to send** still passes the gate: the plan is a run with one `Check` step, which the
  machine gates like a key and the task answers without sending. So `on` for a TV that is on is
  "ok" while connected and "service unavailable" while not (`power-and-volume` "On and off need a
  connection").
- **Power not reported yet** (D-PV-1, Keep): `on` sends the key, `off` sends nothing. The window
  is short: M3a gives the view the first report right after `connected` (its deviations).
- **The long-press duration** is `config.long_press`, `800 ms` in M3c (`LONG_PRESS_DEFAULT`, the
  Python `LONG_PRESS_DELAY`, `src/tv.py:74`). M3d adds the stored per-TV value (its D15 and task
  5.2) by filling the same field from the record; the planner does not change. The spec stays
  "0.8 seconds" until M3d's delta.
- **The answer** of every M3c run is "when done", after its last step (`command-mapping` "Long
  press": answered after the end).

`select_source` plans `LaunchApp(link)` or `Send(input key, Short)` from `apps::select` (D4).

### D7 The sequencer: M3c builds its core (ADR 0009)

ADR 0009 item 5 binds: a handler does not sleep between key presses, so a `LONG` is a run in the
device task, not an `await sleep` in the handler. M3d's design D4 item 7 calls this
"recommended"; ADR 0009 makes it a rule, and the release before a close (spec delta) needs it.
The sequencer of M3d's D7 is therefore built here in its core, with M3d's names, and M3d extends
it.

**Types** (`device/commands.rs`, `Command` stays `#[non_exhaustive]`):

```rust
pub enum Command { Key { key, direction }, LaunchApp(String), Run(Run) }   // Key, LaunchApp: a run of one step
pub struct Run { steps: Vec<Step>, answer: AnswerWhen }                      // built with Run::new(steps)
pub enum Step { Send(Command /* Key or LaunchApp */), Wait(Duration), Check }
#[non_exhaustive] pub enum AnswerWhen { Done }                               // M3d adds Started
```

**The pure core** (`device/sequencer.rs`, no Tokio, no SDK): inputs `submit(run, reply, now)`,
`sent(step, result, now)`, `tick(now)`, `abandoned(reply)`, `connection_ended()`,
`release(now) -> Vec<Step>`; effects `Send { step, command }` (the task passes it to the
machine as `Event::Command { id, route }`; `Check` too, without a payload), `Answer { reply,
result }`, and `deadline()` for the next `Wait`.

- One run active; the others wait in arrival order, at most 8 (M3a's `QUEUE`); one step in
  flight. A step is sent when the one before was handed over and its `Wait` is over.
- A failed step ends its run and answers it with the error; the rest is not sent.
- `connection_ended` (the task's `Stop` or loss of the session's generation): the active run ends
  with "not connected" if not answered; nothing of it is sent later (`command-mapping`).
- `abandoned`: a waiting run whose `send` stopped waiting (the SDK dropped the handler after its
  deadline) is removed unsent; the task watches the reply (`oneshot::Sender::closed`).
- **Held keys.** The sequencer keeps the set of keys whose `StartLong` was handed over without
  their `EndLong`, one entry per key code: a `LONG` within its wait, and a `BEGIN` until an `END`
  of the same key. `release()` returns an `EndLong` for each and empties the set.
- **Release before a close** (spec delta "A long press is ended before the driver disconnects"):
  M3a's executor of `Stop` for the session's generation, taken when no Remote uses the TV, the TV
  is removed or the driver stops (and for every other close on purpose, such as a new address),
  first asks `release()`, sends those `EndLong`s on the session, waits at most 1 s for all of them,
  then closes. After a loss there is nothing to send to, and the set is emptied.

**The task** (`device/task.rs`): every `Command` goes to the sequencer; its `Send` effects to
the machine's gate; `Execute` sends the step (`Check`: answers "sent" at once); its deadline joins
the machine's in the `select!`. The `IN_FLIGHT` of 8 becomes 1 for keys and links: the sequencer
sends one step at a time. The task still holds no policy.

**What M3d adds** (its D7, not built here): `AnswerWhen::Started`, `SameKey` and the replacement
of the active run, `Command::Hold`, `Command::Release`, the stop of a run by `stop_send`, ending a
held button by another command, the bounds of 50 names, 100 presses and 8 s. M3c's types leave
room for them: `Run` is built through `Run::new`, `AnswerWhen` and `Command` are
`#[non_exhaustive]`, and the sequencer's held key is the place a `Hold` will use.

*Alternatives:* `LONG` in the handler with `tokio::time::sleep`, as the Python driver did, and
the sequencer only in M3d. Rejected: ADR 0009 item 5; a handler dropped by the SDK after its
deadline between start and end would leave the key held, and M3d would move the code again. A
`BEGIN` key ended by any later command, as M3d's held buttons are. Rejected: the spec's
`FF_HOLD` … `FF_RELEASE` lets other commands in between; only the close ends it.

### D8 The handler

`MediaPlayerHandler` implements the SDK's `CommandHandler<MediaPlayer>`; it holds the TV's
`DeviceCommands`, a receiver of the entity configuration (D11) and of the published state (D9),
and the app tables.

| Command | Handling |
|---|---|
| `SelectSource(source)` | D4 `select`, a run of one step |
| `Volume(_)`, `Seek { .. }` | "service unavailable", "needs a Google Cast connection" (`power-and-volume` "Setting a volume needs Google Cast", `cast-media-info` "Seeking uses Google Cast"); M6b routes them |
| any other | `resolve(profile, command.name())` (D5); none → "bad request" naming the command; else `plan` (D6) and `send(Command::Run(…))` |

- **Parameters** are checked by the SDK before the handler: `select_source` without `source`,
  `volume` without a value or outside 0–100 are 400 without a call (D-MP-8 fixed by the SDK;
  `media-player-entity` "Commands with parameters are checked").
- **Results** are M3a's mapping (`commands.rs:90-103`): `NotConnected`, `Busy`, `Stopped` → 503,
  `NeedsPairing` → 409, `Failed(InvalidRequest)` → 400.
- **No sleep, no state of its own.** The handler plans and hands over; the run, its waits and its
  answer are the sequencer's. A `LONG` answers after about 0.8 s, well inside the SDK's 10 s.
- `info` line per command with its id and the result's status; a simple command's name is logged
  through the SDK's escaping. Nothing secret is involved.

### D9 The reducer and the published state (ADR 0003 item 6)

A pure `PlayerState` per TV, owned by the TV's view in the device task:

```rust
pub struct PlayerState {
    power: Option<bool>, app: Option<String>, volume: Option<Volume>,   // last reported
    // derived, what the entity shows:
    pub state: State,            // Unknown, On, Off, Standby, Playing
    pub source: Option<String>, pub title: Option<String>,
    pub volume_percent: Option<u8>, pub muted: Option<bool>,
}
fn report(&mut self, report: &Report)   // merge the changed fields, derive
```

- **State** (`media-player-entity` "The state follows the TV"): power never reported → `UNKNOWN`
  (kept from before when known); off → `OFF`; on → by the foreground app: home screen `ON`,
  screensaver `STANDBY`, any other app `PLAYING` (D-MP-3, Keep), no app reported `ON`. Derived on
  every report from both fields, so a power-on with an app in front is `PLAYING` at once (D-MP-4).
- **Source and title**: the app's name (D4); home screen and screensaver clear `media_title`
  (and, with M6b, album, artist, position, duration); any other app sets `media_title` to its name
  while there is no media title (`media-player-entity` "The title shows the app"; D-MP-6).
- **Volume**: `round(level × 100 / max)`, at most 100; `max` 0 → no value (`power-and-volume`
  "A TV without a volume range reports no volume"; D-PV-5). `muted` as reported.
- **Connection events**: `connected`, `ended` and `released` change nothing: the last known state
  stays (D-MP-5, `connection-lifecycle` "A disconnect nobody needs keeps the states"), and the SDK
  shows `UNAVAILABLE` from M3a's link. A new session's first report brings the TV's state.
- **Published** as a `watch` snapshot (`PlayerState` with `source_list` from the app table) that
  the view writes and three readers use: the updater (D10), the handler for `on`/`off` (D6), and
  M3d's remote entity for its state (M3d D3). A `watch` never blocks the writer, holds one value
  and coalesces, so the device task never waits for the SDK.
- **What M3c sends**: `state`, `source`, `source_list`, `media_title` (cleared when none),
  `volume` when known, `muted` when known; `clear_media()` before the title so album, artist,
  position, duration, type and image are cleared (D-MP-10). `media_image_url` has no value until
  M7 (D12).

**Known limitation: `volume`, `muted` and `source` cannot be cleared once set** (decided
2026-12-17). The Integration API does not define `null` for them, and changing that needs changes
of the system, not of the SDK; the SDK answered it already: SDK change `media-clear-and-command-log` (`openspec/changes/archive/2026-12-14-media-clear-and-command-log/design.md`, Non-Goals: "`null` for volume and muted, which the Integration API does not define"). A TV that never
reported a range never gets a `volume`, as `power-and-volume` asks. A TV that had a range and
then reports 0 of 0 while connected (its sound moved to an AV receiver) keeps showing **the last
percentage** it had; the same holds for `muted` and for `source`, which always has a value once an
app was reported. Not worked around (no `Raw` entity, no fake value such as `0`).

### D10 The view and the updater

- `MediaPlayerView` implements `TvView`: it applies `report` to its `PlayerState` and writes the
  snapshot into the `watch` with `send_replace`, synchronous and without I/O, as M3a's view
  contract asks (`view.rs:25-28`).
- **The updater**, one Tokio task per TV started by `added`: it waits on `watch::Receiver::
  changed()` and calls `EntityHandle::update` with the snapshot as a `MediaPlayerUpdate`. Updates
  reach the SDK in order and coalesced; the SDK sends only what changed (`entity-state` "Only
  changes are sent"), so a repeated app report sends nothing (`media-player-entity` "Only changes
  are reported"). It ends when the `watch` closes (the TV removed) or the SDK stops.
- **A restarted task** (M3a restarts a panicking task) gets a new view from `view(&entities)`,
  which starts from the current snapshot, so the last known state survives.

*Alternatives:* a bounded `mpsc` of deltas. Rejected: a full channel would make the device task
wait or drop a change; the snapshot cannot be lost. Calling `update` from the device task.
Rejected: M3a's view is synchronous by design, and an SDK that is slow would hold the machine.

### D11 Hooks with a value per TV (changes M3a's `DeviceHooks`)

The hooks need, per TV, the entity handle, the senders of the configuration and the state, and
the updater; the view of a task that starts must find the state's sender. M3a's `DeviceHooks`
gives one value for all TVs and `view(&Tv)`; keeping a map in the hooks would need a lock, which
ADR 0002 rules out. **The registry keeps the per-TV value instead**:

```rust
pub trait DeviceHooks: Send + Sync + 'static {
    type View: TvView;
    type Entities: Send + 'static;
    fn added(&self, device: &DeviceHandle, tv: &Tv, commands: DeviceCommands)
        -> impl Future<Output = Self::Entities> + Send;
    fn updated(&self, entities: &mut Self::Entities, device: &DeviceHandle, old: &Tv, new: &Tv)
        -> impl Future<Output = ()> + Send;
    fn removed(&self, entities: Self::Entities, device: &DeviceHandle, tv: &Tv)
        -> impl Future<Output = ()> + Send;
    fn view(&self, entities: &Self::Entities) -> Self::View;
}
```

The registry stores `Entities` in its entry per TV (`registry.rs` already keeps `entry.device`
and `entry.tv`). `NoEntities` and the test hooks of M3a get `type Entities = ()` or their own
value; their behaviour is unchanged.

`MediaPlayers` (the production hooks) holds the loaded `Profiles` and `Apps` (`Arc`, read-only)
and per TV `TvEntities { player, config: watch::Sender<Arc<EntityConfig>>, state:
watch::Sender<PlayerState>, updater }`:

- `added`: select the profile (D3), build `EntityConfig` (profile, options, name, long press),
  define the entity (D2), `add_entity` with the handler; start the updater. A failure of the SDK
  is logged with the TV's identifier and leaves the TV without the entity (the TV is not wanted
  then); the registry goes on (M3a D12).
- `updated`: when `Tv::changed` reports `entities` or `device_info`, select the profile again,
  send the new `EntityConfig` (the handler reads it at its next command) and `redefine` the entity
  if its definition changed (name, features, simple commands). The attributes and subscriptions
  stay (SDK).
- `removed`: stop the updater; the SDK removed the entity with the device.
- `view`: a `MediaPlayerView` on `state`.

M3d's remote entity is a second member of `TvEntities`, added and redefined by the same calls
(M3d D4 item 4).

*Alternatives:* a `Mutex<HashMap>` in the hooks. Rejected: ADR 0002. A task owning the map, reached
by a channel. Rejected: a second owner of per-TV state next to the registry, for no gain.

### D12 What M3c offers to the other changes

- **M3d** (its D4): `resolve` and `Resolved` (item 1); `plan` and `EntityConfig::long_press`
  (items 2, 6; M3d fills the stored value, its task 5.2); `BUILT_IN_NAMES` (item 3); the profile
  in `EntityConfig` and `TvEntities` in the hooks (item 4); the `watch` of `PlayerState` (item 5);
  the sequencer's core with `Run`, `Step`, `AnswerWhen`, the held key and the release before a
  close (its D7, which it extends, item 7). M3d's phases 2 and 3 shrink to its additions; its
  `tasks.md` says so.
- **M4**: nothing new to show; the options it edits reach the entity through `updated` (D11).
- **M5**: its voice commands pass the sequencer as a run of one step (ADR 0009 Notes); its entity
  is another member of `TvEntities`; its state can derive from the same `watch` (M3d D3).
- **M6b**: a `Step` with `Route::Cast` (`Command` is `#[non_exhaustive]`; the machine already
  gates `Route::Cast`); `plan` of `Volume(_)` chooses the Cast step when "Google Cast volume" is on
  and the state says Google Cast is connected, else the key (`power-and-volume` "Volume commands
  fall back to keys"); the handler's `Volume`/`Seek` rows; the reducer gains the media fields and
  the playback state of D-CI-2, and a position with its time.
- **M7**: the name step "found on the internet" between `name_parts` and the package (D4), the
  app icon and the Android TV image in the reducer's image field.

### D13 Logging

`info`: profiles loaded (count, the files skipped), the profile selected per TV (file name), each
command with its id and result. `warn`: a profile entry or simple command skipped, `apps.json`
not usable and the built-in copy used, a table over its bound. `error`: a profile file that cannot
be read, an entity the SDK refused. `debug`: each report applied and the snapshot sent, each run
planned (steps, waits), a release before a close. Package names and command names come from the
TV or the Remote and are logged through `tracing`'s escaping; nothing secret is involved.

### D14 Texts for users in every language

`driver-runtime` asks that every text a user reads is available in every language of the Remote,
from catalogs; decided again by the maintainers on 2026-12-17: **every language the SDK offers,
never a subset**. At `3dea021` these are the 15 catalogs of the SDK
(`crates/ucr-integration/locales/`): `da_DK`, `de_CH`, `de_DE`, `en_US`, `es_ES`, `fi_FI`,
`fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`, `sv_SE`. The driver's
catalogs, one file per language, are built by M4.

- **M3c adds no catalog key.** The media-player entity is named with the TV's name as the user
  entered it, without a suffix (Python `src/media_player.py:39`); M3c shows no setup page and no
  other entity name. M3d's suffix "Remote" is M3d's key (its D1), M5's "Voice Command" M5's.
- **Attribute values are not catalog texts.** `source`, `media_title` and `source_list` are one
  plain string for every Remote in the Integration API, not a text per language; they carry the
  names of apps as `app-launching` lists them, and a selection by name must match the stored
  button (`source_list`). Log lines and the messages of command results are for the maintainers,
  in English, as everywhere in the driver.
- If an implementation phase finds a text for a user that M3c must add after all, it gets a key
  in the catalog of M4 in all 15 languages, or English only until M4 lands and a task of M4 adds
  the 14 others; never a subset in the end.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Profile files read | 64 | the rest skipped, `warn` |
| Size of a profile file | 64 KiB | skipped as unreadable, `error` |
| `command_map` entries, simple commands per profile | 256 each | the rest skipped, `warn` |
| Size of `apps.json` | 256 KiB | not used; the built-in copy, `warn` |
| Entries per app table | 1000 | the rest skipped, `warn` |
| Long press | 800 ms (M3d makes it 500–3000 per TV) | — |
| Runs waiting per TV | 8 (M3a's queue) | 503 `Busy` |
| Runs active, steps in flight per TV | 1, 1 | — |
| Release before a close | 1 s for the `EndLong` write | the session is closed anyway |
| Published state | one snapshot per TV (`watch`) | coalesced, never blocks |
| Updater | one task per TV | ends with the TV or the SDK |
| From M3a | reply limit 12 s, write limit 10 s | 503 |
| From the SDK | command deadline 10 s from arrival; simple command names ≤ 60 | 408; the name is left out (D2) |

### What the SDK does not provide

- Nothing this change needs. Clearing `volume`, `muted` or `source` is not an SDK gap: the
  Integration API does not define it (D9, known limitation, SDK change `media-clear-and-command-log` (`openspec/changes/archive/2026-12-14-media-clear-and-command-log/design.md`, Non-Goals: "`null` for volume and muted, which the Integration API does not define")).
- Everything this change uses is there: the typed media player, its parameter checks, the device lane and
  deadline, `redefine`, kept attributes, availability from the device link, the SDK's test client.

## Risks / Trade-offs

Failure Mode Analysis (the TV connection, standby, task lifecycle and shutdown, and files in the
configuration directory are touched):

- [A `LONG` is cut by standby, removal or shutdown between start and end] → The sequencer knows
  the held key; M3a's `Stop` executor sends its `EndLong` first, within 1 s (D7, spec delta).
- [A `BEGIN` without its `END`] → Held until `END` or a close on purpose, then released (D7). A
  profile that never sends `END` keeps the key held while the connection is open; that is what
  the profile asks for (D-CM-5a).
- [The SDK drops a handler after 10 s while its run waits] → The run is `abandoned` and not sent
  (D7).
- [The connection is lost during a run] → Nothing more is sent, also after the reconnect; the run
  is answered 503 if it was not answered (D7).
- [A command arrives while not connected] → The machine's gate answers 503 (or 409) at once; `on`
  for a TV last seen on is answered by its `Check` step, also 503 (D6).
- [`on` read a stale power state] → At worst one power key too many or too few, as in the Python
  driver; the entity shows what the TV reports, not what was sent (`power-and-volume`).
- [The device task panics] → M3a restarts it; the new view starts from the last snapshot (D10);
  the run in progress is lost and answered 503 by the dropped reply.
- [The SDK is slow or its queue full] → The updater waits, the device task does not (`watch`);
  the next snapshot replaces the waiting one.
- [A profile file is damaged, too large or too many] → Skipped and logged; the others and the
  built-in default stay (D3).
- [A profile entry with an unknown key code or action] → Skipped at load and logged (D3); the
  command then resolves by the built-in mapping or is "bad request".
- [A simple command name the SDK refuses] → Left out at load (D2, spec delta); the entity is still
  added.
- [`apps.json` missing or damaged] → The built-in copy (D4).
- [The archive's `config/` does not reach `UC_CONFIG_HOME` on a Remote] → Every TV has the
  built-in default profile and the built-in app tables; the log says no profile was loaded. A
  device check confirms the location (tasks 9.1).
- [The SDK refuses the entity] → Logged with the TV's identifier; the TV is not used, others are
  not affected (D11).
- [A TV renamed or its options changed] → `redefine` (D11); a redefinition the SDK refuses is
  logged and the old definition stays.
- [The manufacturer arrives only at the first connection] → The default profile until then;
  `device_info` changes and the entity is redefined with the matching profile (D3, D11). The
  Remote may need to fetch the entity again to show new features (SDK: Remotes that support it
  are told).
- [A volume range disappears while connected] → The last percentage stays visible; the Integration API has no value for "no volume" once one was sent (known limitation, D9).
- Trade-off: every command of the TV is now one at a time with the sequencer; the media player
  already ran one at a time in the SDK's lane, so nothing slows down.
- Trade-off: `search` is not a feature of the API; profiles that list it lose nothing, as in the
  Python driver, and the command still works.

## Migration Plan

Nothing is stored or migrated. The entity identifier is the TV identifier M3b imports unchanged,
so activities and pages keep working after an upgrade. Rollback is reverting the pull request: the
driver again offers no entity and connects to no TV.

The pre-release (`androidtv_rs`) is installed next to the Python driver and pairs on its own
(PLAN Q14); it shows the same identifiers only for TVs it paired itself. The upgrade in place is
gate G2's release candidate.

**Verification target:**

- **Unit tests** (pure parts): profile parsing (every shipped profile and the built-in default;
  invalid JSON, a missing member, an unknown feature, an unknown action, an unknown key code, a
  lower-case simple command, each bound); selection (the scenarios of `command-mapping`, D-CM-1,
  D-CM-2, case, the `default` file); key codes (`"3"` is `KEYCODE_3`, `3` is `KEYCODE_HOME`,
  `digit_0` is `KEYCODE_0`); resolution (profile first, built-in ignoring case, `KEYCODE_F12`,
  `142`, `KEYCODE_DOES_NOT_EXIST`, `make_coffee`, `PLAY_PAUSE`, `search`, every row of the
  built-in tables); planning (each action, on/off/toggle against each power state, `Check`, the
  long-press duration as a parameter); app tables (every source, input, known package, name part,
  home screen and screensaver of the spec; case; a link and a package passed through; the
  built-in copy); the reducer (every scenario of `media-player-entity`, `power-and-volume`
  volume and `app-launching` naming; 10 of 25 → 40; 0 of 0 → none); the definition (features per
  option and per TV, `volume` exactly with its option, simple commands, initial attributes,
  accepted by the SDK for every shipped profile).
- **Unit and property tests of the sequencer** (tables of events and times): order; `Done`
  answers; a failed step ends its run; `connection_ended` sends nothing more; an abandoned run is
  never sent; the ninth waiting is `Busy`; `Check`; held keys of `LONG` and `BEGIN`/`END`;
  `release()`. Properties: never two steps in flight; every `StartLong` followed by its `EndLong`,
  a `release()` or a connection end; no step after `connection_ended`.
- **The device task with M3a's scripted network and paused time:** a `LONG` reaches the session
  as start and end 800 ms apart and is answered after the end; standby during a `LONG` and after a
  `BEGIN` sends `EndLong` before the close; removal and `stop()` the same within 2 s.
- **`fake-tv`** over TLS: the directions on the wire for `LONG`, `DOUBLE_CLICK`, `BEGIN`/`END`
  and the release before a close; a link for `select_source`.
- **The SDK's test client** with `fake-tv`: `available_entities` holds the entity with the TV's
  identifier, name, class, features and simple commands of the Chromecast and SHIELD profiles,
  and `source_list`; the state follows power and app reports (`ON`, `STANDBY`, `PLAYING`, `OFF`,
  `UNKNOWN` after a start, kept through a standby of the Remote); `volume` and `muted`; commands
  200, 400, 409, 503; `on` while on sends nothing; `select_source` `Netflix`, `HDMI 2`, a package;
  a rename redefines the entity.
- **Device checks** (tasks phase 9): NVIDIA SHIELD, onn, Chromecast with Google TV, a Google TV
  Streamer if available, on Remote 3 or Remote Two. Nothing of this change is verified on a device
  yet. The same build runs M3a's device checks (its phase 9) and M3b's D.1.

## Open Questions

None. The answers of the maintainers on the pull request (2026-12-17) are recorded in D3, D4, D9
and D14.

## Deviations found while implementing

Found while implementing phases 1 to 8 (branch `feat/media-player`), against the SDK at
`3dea021`. None changes what a Remote, a TV or a user observes beyond the spec delta of this
change; each stays within the design or narrows it.

**Profiles and app tables (phases 1 and 2):**

1. **Only `manufacturer` is required in a profile file** (D3). A missing `model`,
   `features`, `simple_commands` or `command_map` is read as empty; a member of the wrong type
   makes the file invalid, and it is skipped and logged. The Python driver skipped a file with
   any of the five missing. `command-mapping` "A mandatory member is missing" names only
   `manufacturer`.
2. **A feature the API does not have is logged at `debug`**, not `warn` (D13): every shipped
   profile lists `search`. A skipped `command_map` entry is an `error` and a skipped simple
   command or a bound a `warn`, as D13 states.
3. **Of several files whose manufacturer is `default`, the first by file name replaces the
   built-in default** (D3: the ranking); the Python driver took the last one it loaded.
4. **`command_map` is read in the order of its names**, so the bound of 256 entries keeps the
   first 256 names; JSON objects have no order the driver could keep without a new dependency.
5. **`apps.json` with a member the driver does not know is not valid** and the built-in copy is
   used (D4), so a later format is never half read.

**The sequencer and the task (phases 3 and 6):**

6. **`connection_ended(now)` takes the time and `release()` returns the `EndLong` commands**
   (D7 named `connection_ended()` and `release(now) -> Vec<Step>`): the next waiting run starts
   at once and its first step is answered by the gate. M3d's design D7 calls the end of a hold
   `release(entity)`; it needs another name next to this one, for example `release_hold`.
7. **A key whose `StartLong` is in flight counts as held**, and before the release the executor
   of `Stop` waits for the step in flight, within the same 1 s, so that the end follows its start
   on the wire (D7).
8. **The task takes every command from the queue at once**; the sequencer answers the ninth
   waiting run `Busy` (D7, Bounds). `IN_FLIGHT` is 1.
9. **A `Command::Run` inside a run is refused** with "bad request" (D7); the planning never
   makes one.
10. **The task test of the sequencer's effects installs a log subscriber of its own** (test
    only): without one, its log lines raced with the interest of the log test that runs next to
    it in the same program and that test saw an empty log.

**Resolution, planning, reducer and entity (phases 4, 5 and 7):**

11. **`plan(resolved, &PlayerState, long_press)`** takes the state and the duration instead of
    the whole configuration (D6); `EntityConfig` is in `entities::media_player`, and `presses()`
    and `select_source()` are public for M3d. The handler passes `EntityConfig::long_press`.
12. **The reducer's module imports `MediaPlayerState` and `MediaPlayerUpdate`** (D1 named the
    feature and command names only): task 5.1 puts the conversion into an update there. The
    import check lists the allowed lines per file.
13. **A report of an empty foreground app keeps `source` and clears the title** (D9): `source`
    cannot be cleared (known limitation), and an empty package names no app.
14. **The registry keeps `Entities` per TV, and the test hooks' value is the TV's identifier**
    (D11); the test hooks also keep the commands of each TV for the tests of the sequencer.
15. **The test of the driver as a program now expects a media player for each stored TV**
    (`tests/registry.rs`); before this change it expected none.

**Tests with the SDK's test client (phase 8):** the simulated TV runs over TLS in real time, so
the waits are short real waits and a key is checked once the TV recorded it; "while
connecting" is a TV that takes the connection and never answers, "cannot be reached" one at a
closed port.
