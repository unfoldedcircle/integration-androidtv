# Design

## Context

See proposal.md for why. Constraints:
- ADR 0002: one task per TV, channels and `watch` snapshots, no shared state behind locks; when the
  SDK does not fit, ask, do not work around it.
- ADR 0003: one state machine without I/O owns every connection of a TV; protocol clients never
  reconnect.
- ADR 0009: the device task sequences the commands of a TV; an ADB command is one of them.
- ADR 0011: ADB is used in addition to the Android TV Remote protocol, never instead of it; off by
  default, in the expert mode only; the key is a secret and is offered only while the user is in the
  setup; the driver's own commands are fixed; a user's own command is run as written, and is in the
  log (item 5, amended by decision 6); classic ADB over TCP only.
- ADR 0012: the helper only reads; it is one file on the TV, never required, deleted when ADB is
  turned off.
- The changes `adb-protocol` and `adb-helper` (their designs, notes for this change and device
  checks) and `shield-apps`, whose structure this change follows.

### Decisions of the maintainers

| # | Decision | Where |
|---|---|---|
| 1 | Classic ADB with RSA authorisation only; Android 11 and newer; no Fire TV. A TV reached through the app ADB Auto-Enable is supported. | D2, D11 |
| 2 | The helper only reads in this version; no keys over ADB, except the key of an HDMI port to show an input (ADR 0011 item 1, 2026-12-22). | D6, D10 |
| 3 | This change does not wait for the results of the Sony and Philips TVs: best effort, adapted when feedback comes. The input switch is verified on Hisense only; the ways for Sony and Philips TVs come from reports (`adb-helper` D7), and `InputMethod` stays open. | D5, D6, Risks |
| 4 | Commands: inputs as sources; an ADB command kind in device profiles; a raw shell command through the remote entity, `ADB:<command>`. | D5, D6, D10 |
| 5 | Texts for the user in all 15 languages. | D15 |
| 6 | The text of a user's own command is logged: without it, support is almost impossible (2026-12-22). | D10, D14 |
| 7 | The user's own commands have no switch of their own: they are part of ADB (2026-12-22). | D10, D11 |

What is called "seen" below was seen on a device by the maintainers or by a tester of #292; the rest
is marked as from AOSP (Android's published source), as assumed, or as a device check.

### Current State Analysis

Measured against `rust` at `28a42e6` (#299) and the SDK at `4889755` (`Cargo.toml:64`). The Python
driver has no ADB: no Python code is replaced. Paths without a crate are in
`crates/intg-androidtv/src/`.

**The client.** `crates/adb-client`: `Client::connect(host, port, Options)` (`src/client.rs:489`)
with `Options::offer_key` (`:131`), `Requests::shell` (`:232`), `Error::kind` (`src/error.rs:377`,
kinds `:322`); the queries `inputs`, `input_labels`, `apps`, `media`, `foreground`
(`src/query.rs:82-144`); `show_input`, `open_app` (`src/launch.rs:51`, `:91`); the helper
(`src/helper.rs`: `start` `:339`, `apps` `:413`, `image` `:429`, `inputs` `:452`, `watch` `:484`,
`artwork` `:498`, `Events::recv_with_time` `:299`, `remove` `:219`). It logs the first word of a
command at debug (`src/core/connection.rs:1311`, `src/core/shell.rs:260`). The driver does not
depend on it yet; `atv-probe` and `fake-tv` do.

**The driver.**

| Area | Where | Today |
|---|---|---|
| The machine | `device/machine.rs:97` `Target`, `:207` `Route`, `:523` `Effect`; Cast `:1652-1850`; SHIELD `:1856-2045` | Three parts with their own states and generations. Cast sleeps while the TV is off (`cast_power`, `:1729`): an open connection is kept, a lost one is opened when the TV is on |
| The task | `device/task.rs:76` (5 s for a SHIELD launch), `:725` `follow_keeper`, `:1622` `send_shield` | One client per part; a keeper task per SHIELD; commands answered below the SDK's 10 s |
| The network seam | `device/network.rs:101` `ShieldConnector`, `:161` `Network` | Remote, Cast, SHIELD |
| Commands | `device/commands.rs:53` `Command`, `:132` `route`, `:279` `CommandError` | `Command` prints itself completely in the log (`entities/media_player.rs:145`) |
| Removal | `device/registry.rs:275` `forget_shield`, `:51` 5 s, `:429` leftovers at the start | A job per removed SHIELD pairing, 4 at a time |
| Installed apps | `shield/list.rs` `ShieldApps` (names, order, lookups, banners), `shield/keeper.rs` (file, atomic write), `shield/banners.rs` | Nothing in the list and the file is specific to a SHIELD but the source of the entries and the quiet time of reports |
| State | `entities/state.rs:82` `PlayerState`, `:214` `apply`, `:289` `derive` | The app in front from the remote connection only; Cast's session over it |
| Media | `entities/cast.rs:75` `Shown`, `:130` `CastView`, `:34-37` | A session is shown while its app is in front; the position when it jumps by more than 5 s, else every 30 s |
| Name and picture | `entities/present.rs:24` `Picture`, `:59` `present` | SHIELD list, tables, internet, package; media address, kept banner, icon, Android TV image |
| Features | `entities/media_player.rs:39` `CAST_FEATURES`, `:69` `features` | Seven features with the Cast option |
| Sources | `entities/plan.rs:106` `select_source_in`; `apps.rs:36` `INPUTS`, `:229` `select` | SHIELD list, tables, input names as keys, else the text as a link |
| Remote entity | `entities/remote/plan.rs:113` `resolve_name`, `:225` `check`; `entities/remote/mod.rs:230` `log_planned` | Names are checked before anything is sent and are written to the log |
| Profiles | `profiles.rs:85` `Mapping`, `:471` `entry` | A mapping is a key with an action; shipped files only |
| Store | `store/record.rs:269` `Options`, `:429` `Tv`, `:676` `changed`, `:709` `merge`, `:1058`; `store/checks.rs:14`, `:125` | The member `shield` with its mark is the pattern |
| Setup | `setup/mod.rs:154` `menu_actions`, `:163` `action_applies`; `setup/settings.rs:85`; `setup/device_page.rs`; `shield/setup.rs` | A conversation of its own for the SHIELD, used by the menu action |
| Texts | `locales/*.json`, 15 languages | — |

**The SDK** (`crates/ucr-integration/src/` at `4889755`). `MenuAction::advanced`
(`setup/devices/ui.rs:348`) offers an action only in the advanced setup. `ArtworkStore::keep` takes
bytes with a key (`artwork/mod.rs:565`); an `ArtworkSource` can be made of bytes
(`artwork/source.rs:147`). A command is given up after 10 s (`integration.rs:102`). **At debug the
SDK writes every message of the Remote to the log, `entity_command` with its parameters**
(`transport.rs:517`, `protocol/trace.rs`; hidden are only secrets by known names and texts over 256
characters), and the name of a held command (`engine/core.rs:1927`, `entity/worker.rs:291`).

**What was seen on devices** and decides something here:
- A TV can take about 6 minutes after a restart until ADB answers (Hisense with ADB Auto-Enable,
  twice; Philips in the network only after 6 minutes). One Hisense listens on port 42481.
- The SHIELD reset an ADB connection after about 11 minutes of standby once, and kept one for 15.5
  minutes another time. The onn kept one for 15 minutes.
- The greeting of the helper comes after 0.3 to 1.4 s; 24 apps in 270 ms, a banner in about 45 ms,
  3 to 61 KB each.
- The input being shown is told by the TV's input service, not by the app in front, which is the
  same app for every input. That app has a media session which is not playback.

## Goals / Non-Goals

**Goals:**
- A user who set up ADB gets the inputs, the apps with names and banners, the app in front, what
  plays, and their own commands, without a change to the remote control.
- No failure of ADB costs a user something that worked before: every source falls back to what the
  driver does today.
- As little on the TV and in the driver as this needs: one connection, one helper, no timer that
  asks the TV while nothing changes, with the one exception of a shown input (D7).

**Non-Goals:** those of the proposal ("Not in this change").

## Decisions

### D1 Modules

| Module | What | Pure |
|---|---|---|
| `device/machine.rs` | the ADB part (D2) | yes |
| `device/network.rs`, `task.rs`, `commands.rs` | the ADB connector; the client; the commands with their limits (D2, D6, D10) | — |
| `installed/list.rs`, `installed/file.rs` (moved from `shield/list.rs`, `shield/keeper.rs`) | `InstalledApps` (today `ShieldApps`) and its file, with an optional activity per app | list: yes |
| `adb/sources.rs` (new) | the inputs joined from three answers, names, order, lookups, fallbacks (D5, D6) | yes |
| `adb/media.rs` (new) | which session is shown and how (D8) | yes |
| `adb/front.rs` (new) | the app in front, the short home screen, when the shown input is asked for (D7) | yes |
| `adb/keeper.rs` (new) | per TV: the kept lists, the helper and its restarts, the images; two `watch` snapshots (D3, D9) | — |
| `adb/setup.rs` (new) | the conversation "Set up ADB" (D11) | — |
| `entities/…` | sources, state, media, pictures, features, `ADB:` names | as today |
| `profiles.rs`, `store/`, `setup/`, `device/registry.rs` | the `adb` entry, the member, the options page and the mark, the removal | as today |

`tests/machine_has_no_io.rs` is extended to the pure modules. The driver's targets for "debug for
this driver only" (`setup/mod.rs:42`) gain `adb_client`.

### D2 The connection is a fourth part of the TV's machine

Modelled on Google Cast and the SHIELD, with states and generations of its own, the TV's
reconnection settings and a limit of 10 s per attempt:

| State | Means |
|---|---|
| `Off` | not wanted: no ADB member, the remote connection is not up, or nobody uses the TV |
| `Connecting`, `Connected` | an attempt runs; ready |
| `Waiting` | after a failure, until the next attempt |
| `Asleep` | the connection ended or failed while the TV is off: opened when the TV reports that it is on |
| `Stopped` | the TV does not know the key, or it asks for TLS |

- **Wanted** while the remote connection is up and the TV has an ADB member without the mark. It
  closes with the remote connection, so a Remote in standby holds no ADB connection. It is never a
  `Link`: the entities stay available whatever ADB does.
- **Retry with patience.** "Connection failed", "lost" and "protocol" wait the delay of the TV's
  reconnection settings (0.5 s doubling to 5 s by default), without an end. A TV that needs 6
  minutes after a restart is found within one delay. Only the first failure in a row is written at
  info, the others at debug. A failure never sets the mark.
- **"Not authorised" stops** and stores the mark (D13), for the key the attempt used, so that a key
  stored meanwhile is never marked. The driver never offers the key: the TV would show a dialog
  nobody expects. Out of `Stopped` leads a new member from the setup.
- **"TLS required" stops** without a mark, until the remote connection is opened the next time. The
  setup tells the user what it means (D11).
- **Standby.** The pattern of Google Cast: an open connection is kept while the TV is off, for as
  long as the TV keeps it. When it ends then, the machine goes to `Asleep`: no warning, no attempt.
  When the TV reports that it is on, ADB is opened at once. This fits both things the SHIELD did,
  and needs no rule per device.

*Alternative: close ADB when the TV reports that it is off.* It cannot keep a TV from its deep
sleep, and behaves the same on every TV. It costs a new connection and a new helper at every wake
(about 1 to 2 s until the media shows) and the user's commands in standby. Not chosen, because no
device showed harm: the remote connection has traffic in standby as well, and the helper asks only
whether the TV is in use then. If device check 8.7 shows a TV that no longer reaches its standby, the
change is one line in the machine.

*Alternative: hold ADB without the remote connection.* Rejected: ADR 0011 item 1, and nobody would
see its information.

### D3 One keeper per TV runs the helper

As the SHIELD's keeper, one Tokio task per TV with an ADB member, started and stopped by the device
task. The device task owns the client and gives the keeper its `Requests` at each connection. The
keeper publishes two snapshots, which the device task passes to the view: the **lists** (apps,
inputs; kept in a file) and **now** (the app in front, the input shown, the media). A `watch` holds
the newest value only, so a slow reader costs no memory.

At each connection:
1. start the helper and ask it to report the app in front and the media;
2. read the apps (not on a SHIELD paired for its apps, D5) and the inputs, publish them, write the
   file if they changed;
3. load the images that are not kept yet, one at a time (D9).

Steps 2 and 3 run again when the helper tells that the TV is in use after a standby on the same
connection. Without that, the lists of a Remote that stays awake for days would be as old as the
connection, since it is kept in standby (D2). While no helper runs that tells it, the device task tells
the keeper when the Android TV Remote connection reports that the TV is on again.

Events are taken all the time, also while 2 and 3 run. After `Event::Missed` the keeper forgets the
sessions and asks to watch again, as the crate says.

**Restarts of the helper** are the keeper's:

| The helper ended as | The keeper |
|---|---|
| ended | starts it again after 5 s; after exit code 69 (Android's system process is gone) after 30 s |
| the fourth end in a row | leaves it off until the next connection; a helper that ran for 10 minutes starts a new count |
| unavailable (also exit code 71) | leaves it off until the next connection (D4) |
| connection | nothing: the machine decides |
| connection, the third time in a row while it was being started | leaves it out and reads by the shell, until ADB is set up again or the driver starts again |

30 s after code 69 is assumed: no device showed how long Android takes (`adb-helper` 8.16). While no
helper runs, "now" is empty and the lists stay.

*Alternative: the helper in the device task.* Rejected: the task would wait for requests between
the user's key presses, and it is the largest module already.

### D4 A TV that cannot run the helper gets its inputs and commands, nothing more

The shell can also tell the app in front, the sessions with their titles, and the packages of the
apps. The driver does not use this:
- the app in front comes from the remote connection already;
- the sessions would have to be asked for every few seconds, each time with a `dumpsys` on the TV,
  for a title without artist, duration and artwork;
- the apps have no names: a list of package names is worse than the built-in list.

Such a TV keeps the built-in list of apps, gets its inputs in front of it (D5) from the shell's
query, and runs the user's commands. No device is known that needs this: the helper ran on all
five devices it was tried on, three of them TV sets (`adb-helper`, device check 8.7). If a report shows a
TV set without the helper, polling can be added in `adb/keeper.rs` as a change of its own.

### D5 The source list: the inputs, then the apps

**Inputs.** Read once per connection from three answers, joined by the identifier: the helper's
inputs (labels, passthrough), the shell's `inputs` (kind, HDMI port) and `input_labels` (the names
the user gave, the hidden inputs). Offered are the inputs of a connector (HDMI, composite,
component and the like). Left out: a tuner (it needs a channel), the input of an app, the extra input
of a device connected by HDMI-CEC (it shows the same port), an input the user hid on the TV, and one
the helper tells as not passthrough: it cannot be shown by its address. An input with
nothing plugged in is offered: the device may be off. A streaming box has none.

**The name of an input** is the first that is not empty: the user's name for it, the TV's label,
`HDMI <port>`, the name of its kind. The name of the connected device is not used: it would change
with the device and break the buttons that hold the name.

**Apps.** The helper's list with the TV's names, read at each connection and when the TV comes out of
standby (D3). The TV does not report an installation, so a new app is in the list after the next time
the Remote or the TV wakes. One name per app: names are cleaned, cut at 100 characters and made
unique as in the SHIELD's list, over inputs and apps together (an input gets `(HDMI <port>)`, an app
its package).

**An archived app** (Android 14 removes an unused app and keeps its place in the launcher; seen on
the onn) is in the list like any other. Opening it installs it again, as in the TV's launcher. Hiding
it would make a button fail because Android saved space.

**Order.** The inputs first, by port, because they are few and always at the same place; then the
apps by name. *Alternative: apps first, as today.* It hides the inputs at the end of a long list.

**One list of apps per TV.** On a SHIELD paired for its apps, the SHIELD's list, its launch and its
banners stay, and ADB does not read the apps. The SHIELD reports installed apps by itself and tells
whether a launch worked. Mixing both would change names with the connection that is up. The
device task tells the keeper which case applies; when the SHIELD's apps are turned off, the keeper reads
the apps at once.

| TV | The apps of the source list |
|---|---|
| SHIELD paired for its apps, list read | the SHIELD's |
| ADB, list read | ADB's |
| any other, or before the first list | the built-in list |

The kept file `<data dir>/adb/<tv id>/apps.json` has the format of the SHIELD's file with an activity
per app and the inputs; the version stays 1, since the new members are optional.

### D6 Selecting a source

The order of the lookup, with names in any case:

1. a name of the source list;
2. the package of an app;
3. `HDMI <n>` as the first input at that port, whatever its name is now;
4. the TV's name of an entry that has an addition now (D5): an input before an app, but the app first
   if it is the name of a built-in app;
5. the name with the addition of an entry that has none now;
6. as today the built-in apps, the input names as keys, the text as a link.

So the buttons made before ADB keep working (3, and 4 with `Kodi`), and those whose entry changed its
name because another one got or lost the same (4 and 5).

| Selected | ADB connected | ADB not connected |
|---|---|---|
| an input | `show_input_by(id, input_methods(product, port))` | the key of HDMI 1 to 4 by its port, or without a port the key its name has without ADB (`Composite 1`); else "service unavailable" |
| an app of ADB's list | `open_app(package, activity)` | the link of the built-in app, else the package through the remote connection, as `shield-apps` D5 |
| an app of the SHIELD's list | as today | as today |

- The activity is known from the list, so the TV gets one command, not two (`adb-helper` D7).
- **The ways to show an input** are those of `adb-client` (`adb-helper` D7): a Philips TV by its TV app
  and then the address of the input; a Sony TV by its TV app and then the key of the HDMI port, or
  for another input the address; every other TV by the address alone. The next way is tried only when the
  TV said that it started nothing.
- **What the TV is** comes from the stored record: the manufacturer and the model that the Android TV
  Remote connection told (`Tv::manufacturer`, `Tv::model`), stored by the setup, or at the next connection
  while there is no manufacturer. Without a model it is the one that the ADB connection told when it was
  opened. So the TV is never asked for it.
- **Answer** within 5 s, for all ways together: started → "ok"; not started → "not found", and the list
  is read again; no answer → "timeout"; the connection ended meanwhile → "service unavailable". After a
  command was sent there is no fallback: the TV may have done it.
- "ok" for an input means that the TV took the command. Whether it shows the input is told by the
  source a moment later (D7). On a TV that takes the address and does nothing, or that ignores the key,
  "ok" is wrong; only a device can show that (device check 9.2).
- **A TV in standby.** ADB can be connected then (D2), and the selection is sent over it. Whether
  `am start` switches the screen on is not known: a start by the SHIELD's own service does, for ADB no
  device was tried. If it does not, "ok" is answered and the TV stays off, with the app or the input in
  front after the power key. The fallback is not used instead: an activity that switches the TV on and
  selects an input a moment later would then send a key many TV sets ignore, only because the TV had
  not reported yet that it is on. Device check 8.3 tells; if it does not wake the TV, a wake-up key
  before the start is a small change in the machine.
- The key of an input was ignored on the Hisense TV that was tried. It is still the fallback: it is
  what the driver does today, and other TV sets may take it.
- The Play Store as the last fallback has no option here. `store_fallback` belongs to a SHIELD paired
  for its apps and is shown only there; ADB's list always uses the fallback. A setting nobody can see
  must not decide.

`Command::Adb(AdbCommand)` has the kinds open app, show input and own command (D10).
`Route::AdbOrRemote { fallback }` and `Route::Adb` decide in the machine, at the moment the command is
sent. A new rejection "ADB is not connected" is answered "service unavailable".

### D7 The app in front, and the input being shown

**The last change of either source counts.** Today the remote connection reports the app in front.
The helper reports it as well. The keeper's app in front is applied as a report of the remote
connection would be, when it differs from the last one the helper told; and a report of the remote
connection when it differs from the last one it told. So neither is slower than today, a source that
repeats an old app changes nothing, and a TV whose remote service does not report an app gets it from
ADB. The first app after a connection of ADB counts as a change.

*Alternative: ADB first while it is connected.* Rejected: the helper looks once a second, so a switch
would show up to a second later than today.

- **Power stays with the remote connection.** The helper's "not in use" clears "now"; it never sets
  the entity to off. In standby the TV still names the last app: it is not shown.
- **The screensaver** (`com.google.android.backdrop`) is known to the driver: the state is
  `STANDBY`, as today.
- **A short home screen.** Around a wake-up and the end of the screensaver, an activity of the
  launcher is in front for about a second (seen on both devices). A home screen that only the helper
  tells is applied after 2 s; if the remote connection tells it too, at once.
- **The input being shown.** While an input is shown, the TV's input app is in front, the same for
  every input. For a TV with inputs in its list, the keeper asks `query::inputs` for the input shown
  when an app comes to the front that is neither home screen nor screensaver, after it switched an
  input, and every 10 s while an input is shown. The entity then shows the input's name as `source`
  and as title, `PLAYING`, and no media. A TV without inputs is never asked.

The 10 s are the only timer that asks the TV. Without it, a change from one HDMI port to another with
the TV's own remote would not be seen, because the app in front stays the same.

### D8 What plays

**Which session.** The keeper keeps the sessions the helper reports (at most 8). Shown is a session
of the app in front, while the TV is in use, the app is neither home screen nor screensaver, and no
input is shown. Of several: the one that gets the media keys (told from Android 13 on), then one that
plays, then the first in the TV's order. This leaves out the paused session of a music app behind
another app, and the session of the TV's input app, without a list of names. Music that goes on in
the background is not shown, as with Google Cast today.

**What it shows.**

| Session | State | Texts, position, artwork |
|---|---|---|
| playing, fast forwarding, rewinding | `PLAYING` | shown if it has a title |
| playing with speed 0 (YouTube while loading) | `BUFFERING` | the same |
| paused | `PAUSED` | the same |
| buffering, connecting, skipping | `BUFFERING` | the same |
| stopped, none, error, unknown | as without a session | not shown |

A session without a title gives only the state: the title is the name of the app. Without an artist,
the subtitle is not used as one: apps put many things there.

**Between two titles.** What was shown last with a title stays as it was for up to 2 s when the app in
front has no title any more, or no playback that is shown. YouTube ends its session at the next video, and on a Sony TV the title of
the new one came 0.85 s after the old one went idle (#292): the name and the image of the app would show
in between. Another app in front, the home screen, an input, a standby and the end of the helper end it at
once. The price: when playback ends and the app stays in front, that shows up to 2 s later.

**Google Cast first.** With the option for Google Cast, its session is shown when it is that of the
app in front and has a title of its own; otherwise ADB's; otherwise what Cast shows today (the name of
its app, the state). The two are never mixed, so the position, the seek and the artwork belong to the
same thing. Seek stays with Google Cast.
*Alternative: ADB first, since it is pushed.* Rejected: seeking would act on another session than the
one shown, and users of the Cast option would see a change.

**Position.** The helper tells the position when the app sets it. The driver counts it to the moment
the line arrived (`position_now`, `recv_with_time`) and reports it with that time; the Remote counts
on. A new report follows a change of the media, the state or the duration, or a position that differs
by more than 5 s from the expected one: the rule of Google Cast (`entities/cast.rs:260`), moved to a
function both use. Repeated states without a visible change end here.

**Artwork.** At most 128 KiB per image, named by a hash. The keeper asks for an image when the shown
session names a hash it does not have, and holds the last one. The picture `Media` becomes an address
(Google Cast) or bytes with the hash as the key; the SDK scales and serves both. The address of
artwork in the internet, which an app may give in place of an image, is not used: the apps seen while
playing gave an image (`adb-helper` 8.10), and it would be a new kind of server the driver contacts,
with a new text for the user.

**Features.** A TV with ADB has `media_artist`, `media_album`, `media_position` and `media_duration`
in addition to its profile. No `media_type`: the helper does not tell it. No `seek`. Setting ADB up or
turning it off changes the features as the Cast option does today.

When the helper or the connection ends, "now" is empty and the entity shows the app as without ADB.

### D9 Images of the apps

The banner of each app of ADB's list, or its icon if it has no banner, is kept with the SDK
(`ArtworkStore::keep`, key: the package, scope: the TV), as the SHIELD's banners are. They are loaded
one after another after the lists, about 1 s for 24 apps, and only those that are not kept. An app that
leaves the list loses its image. An app that changes its banner keeps the old one until it leaves the
list or ADB is turned off: loading everything at each connection would write up to 1 MB to the flash
of the Remote each time. The limit of the kept images of all TVs stays at 16 MB, room for about 20 TVs
with 24 apps.

**Names and pictures, first that applies:**

| | Order |
|---|---|
| Name | the input being shown; the SHIELD's or ADB's list; the driver's tables; the name from the internet; the package |
| Picture | the media (Google Cast or ADB, D8); the kept image of the app; the icon from the internet; the Android TV image |

### D10 The user's own commands

Two places a user or a profile puts a command (ADR 0011 item 5):
- **The remote entity:** a name of `send_cmd` or `send_cmd_sequence` that starts with `ADB:`, in any
  case, for example `ADB:settings put global hdmi_system_audio_control_enabled 1`. The rest is run by
  the TV's shell as written.
- **A device profile:** an entry `"AUDIO_ARC": { "adb": "settings put …" }` in the `command_map`, in
  place of `keycode` and `action`. Its name can be a simple command, so it is offered on the Remote,
  only for a TV with ADB. Profiles are shipped with the driver; none has such an entry yet. It becomes
  useful to users when profiles can be uploaded, or when a tester finds a command for a device.

**Who can run it.** Everybody who can send a command to the entity: the Remote with its buttons,
activities and macros, and clients of the Remote's own API. The driver cannot tell them apart. There
is no second switch (decision 7); the text of the setup says it.

**Rules.**

| | |
|---|---|
| Without ADB set up | "bad request", nothing is sent |
| ADB not connected | "service unavailable"; no fallback |
| Length | 1 to 1000 characters, no NUL; else "bad request" |
| Time | 5 s; then "timeout", and the stream is closed. What the TV did is not known |
| In a sequence, or repeated | each own command counts as 5 s towards the 8 s a command may take (`entities/remote/plan.rs:225`). So one own command fits next to key presses; two are refused. The shell takes `a; b` in one command |
| A held button | sent once |
| Output | thrown away; over 256 KiB the command is ended and answered "failed" |
| Result | exit code 0 → "ok"; another → "failed" with the code in the message |

No list of forbidden commands: it would be incomplete, and the user asked for the shell.

**In the log** (decision 6). Support has to see what was run and what the TV said:
- debug: the text of each own command, its time and its exit code. The names of a sequence are logged
  as today (`entities/remote/mod.rs:230`);
- info: a command that failed, had no answer or was refused, with its text, the reason, and the first
  200 characters of its error text, or of its output if it wrote no error text. So a failure can be
  seen without the debug log.

The output of a command that ended well is not logged. `adb-client` stays as it is: it logs the program
of a command at debug, and the driver logs the rest. The guide says that own commands are in the log
and that a password does not belong in one.

*Alternative: hide the text*, as ADR 0011 said before. Rejected by the maintainers: a user who reports
"my command does not work" would send a log that does not tell which one. It also needed a change in the
SDK, which logs every message of the Remote at debug.

### D11 "Set up ADB" in the advanced setup

A menu action for a configured TV, `MenuAction::for_device(…).advanced()`. It applies to a TV whose
Android version is not known or is 11 or newer. It is not a step after the pairing: ADB needs a
preparation at the TV that takes minutes, and an action can be repeated. The same action changes the
port, and authorises again.

1. **The page** says what network debugging means, how to turn it on, and asks for the port (5555, or
   the stored one; 1 to 65535).
   > Every device in the network that the TV once allowed can control the TV completely. The
   > connection is not encrypted. The integration gets a key for the TV. Anyone who has this key, for
   > example from a backup of the integration, can control the TV completely. Buttons can run commands
   > on the TV.
2. **Connect without an offer**, with the stored key or a new one (RSA 2048, made off the async
   threads). The TV lets the driver in → step 6.
3. **Offer the key**: a page asks the user to tick "Always allow from this computer" and to allow it
   on the TV; it waits 120 s. The name the TV stores is the client name of the pairings.
4. Not confirmed → one attempt without the offer, because the TV may have stored the key all the same
   (`adb-protocol`, notes). Else the page of step 1 again, which asks the user to close the dialog on
   the TV. After three offers the action ends without a change.
5. **Check that the TV keeps the key**: connect once more without an offer. "Not authorised" now means
   that "Always allow" was not ticked: the page says so, and step 3 follows (it counts as an offer).
6. The TV gets the member `adb`. The registry follows the store, and the device task connects. The
   lists are read then; the setup does not read them, so it needs neither the helper nor the data
   directory.

| Failure | What the page says |
|---|---|
| connection failed | nothing answers at this port: turn on network debugging, check the port; after a restart a TV can take several minutes |
| TLS required | the TV offers wireless debugging only, which is not supported; the guide names ADB Auto-Enable |
| not confirmed | close the dialog on the TV, then try again |
| anything else | the connection failed; try again |

Each shows the page of step 1 again with the message. An abort leaves the TV as it was.

**The guide** (`docs/settings.md`) has the preparation per kind of TV, ADB Auto-Enable as an example
of another developer's app with its risks, the 7 days (Risks), how to remove the key on the TV, and
the devices ADB was checked on. The setup names no third-party app: the texts live in 15 languages,
the app may change.

The fingerprint of the dialog is not shown: it is an MD5 of the key, the driver has no MD5, and the
user stands at the TV they chose a moment ago.

### D12 Turning ADB off, the mark, the device page

- **The options page** of the advanced setup shows the checkbox "ADB" for a TV with the member.
  Cleared, the member is removed.
- **What is removed**, when ADB is turned off, the TV is removed or a restore replaces it: the device
  task closes the helper and the connection; a job connects once with the old key, deletes the
  helper's file (`helper::remove`) and closes, in at most 5 s, in the queue of the SHIELD's jobs (4 at
  a time); the kept lists and, unless they are the SHIELD's, the kept images are deleted in any case.
  The key stays in the TV's list of allowed keys: ADB has no command to remove it. The guide says how.
- **The mark**: `Attention::AdbNotAuthorised`, after the existing ones, with the text "set up ADB
  again: the TV no longer knows the key". The remote control keeps working.
- **The device page** has the row "ADB" for a TV with the member: set up, or not authorised.

### D13 What is stored

```json
"adb": { "key": "-----BEGIN PRIVATE KEY-----…", "port": 5555, "needs_authorisation": false }
```

- **One key per TV**, as the Android TV identity and the SHIELD's: turning ADB off for one TV, or a
  leaked record, touches one TV. *Alternative: one key per installation* saves a dialog for nobody,
  since each TV has to allow it anyway.
- `Debug` shows the port and the mark only. A member with a value out of range reads as absent, with a
  warning that names the TV; a port that is missing reads as 5555.
- `changed`: another member is a change of the connection; a member that comes or goes is a change of
  the entities (D8 features). The remote connection is not opened again for it.
- `merge`: the setup's member; the stored mark while the key is the same and the setup did not change
  it, as for the SHIELD.
- `check_backup` loads the key and refuses a backup whose key does not load, without quoting it. The whole
  backup is refused, as for a pairing: a key that does not load says that the backup was damaged or edited.
  The message has a text of its own (`restore.adb_key`), since the pairing of the TV is fine (decided by the
  maintainers, 2026-12-31). *Alternative: restore without the ADB of that TV.* Rejected: the user would have
  to be told that it is missing, for a very rare case.

### D14 Logging

Info: ADB connected, the first failure in a row with its kind, stopped with the reason, set up and
turned off, the helper given up, the number of apps and inputs of a list that changed. Debug: every
attempt, each start and end of the helper with its exit code, entries the crate left out
(`Helper::unread`), the way an input was asked for, the package of the app in front, the state of a
session. **Never**: the key, a title, an artist, an album, the name of an app or an input, an image. A
test captures a setup and a connection with a session at trace level. A user's own command is logged
with its text (D10).

### D15 Texts

New keys in all 15 catalogs, named by their place: `menu.setup_adb`, `adb.*` (the pages and messages of
D11), `settings.adb`, `device.adb*`, `attention.adb_not_authorised`, `restore.adb_key`. About 20 texts. "ADB", "Always
allow from this computer" and "Allow USB debugging?" name what the TV shows; the last two are texts of
Android, which exist in the language of the TV. German and French are written with care, the other
languages are first translations, listed in the pull request for review.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| ADB attempt | 10 s | failed; the delay of the TV's reconnection settings |
| Retry delay | the TV's reconnection settings (0.5 s to 5 s by default), without an end | — |
| Starts of the helper in a row | 1 and 3 again, after 5 s, or 30 s after exit code 69 | off until the next connection |
| Connections in a row that end while the helper is being started | 3 | left out until ADB is set up again |
| Apps, inputs, sessions, texts | the crate's: 512, 64, 8, 200 characters | the crate's |
| A name in the source list | 100 characters | cut |
| `apps.json` | 1 MiB | ignored with a warning, read again from the TV |
| An image | 128 KiB (the crate), one request at a time | not kept |
| Kept images of all TVs | 16 MB (the SDK's limit) | not kept; the next picture is shown |
| Artwork held per TV | the last image, 128 KiB | replaced |
| Selecting a source, an own command | 5 s | "timeout", no fallback |
| An own command | 1000 characters, 256 KiB output, 5 of the 8 s of a command | D10 |
| A home screen only the helper tells | 2 s | applied |
| The input shown is asked for | every 10 s while an input is shown, one query at a time | the next one is left out |
| The input shown, for an app that shows none | when the app comes to the front and once more 3 s later; 1 s after a switch by the driver | not asked while the app stays in front |
| What was shown, when its app has no title any more | 2 s | the state alone, or the app |
| A position that does not follow | 5 s | reported at once |
| A request to watch that the helper failed | again after 10 s, 3 times for one helper | not asked again until the helper is started again |
| The dialog on the TV | 120 s, 3 offers | the action ends without a change |
| Removal of the helper's file | 5 s, 4 jobs at a time with the SHIELD's | the file stays on the TV |
| Streams on the connection | at most 4 of the crate's 8: helper, query, command, removal | — |

### What the SDK does not provide

Nothing: advanced menu actions, `action_applies`, kept images and images from bytes exist at `4889755`.

### Order of the archives

The living specs do not hold the text of the open changes yet. As `shield-apps` did, a MODIFIED
requirement here repeats the newest text of the open changes and adds to it, and behaviour in a
capability that is not archived is ADDED. `adb-protocol`, `adb-helper`, `remote-entity`,
`app-metadata`, `voice-assistant` and `shield-apps` are archived before this change; otherwise their
text would overwrite this one.

## Risks / Trade-offs

**The connection**
- [ADB answers minutes after the TV] → Attempts without an end, no mark, the kept lists and the
  fallbacks meanwhile (D2, D6).
- [The TV forgets the key after 7 days without a connection (Android 11 and later, `adb-protocol`),
  for example during holidays] → The mark, and the menu action. The guide names the developer option
  that turns this limit off.
- [A TV turns network debugging off at a restart or an update] → As a TV that does not answer: the
  driver keeps trying, quietly. Nothing on the entity shows it; the source list stays and falls back.
- [The SHIELD ends the connection in standby] → `Asleep`, no warning (D2).
- [An open connection keeps a TV from its deep standby] → Not seen, not measured: device check 8.7;
  the alternative of D2 is ready.
- [Another ADB client runs next to the driver] → Each has a connection of its own; on a Sony and a
  Philips TV other clients were connected while the probe ran (#292). Two drivers with a helper each:
  device check 8.8.

**What is shown**
- [Two sources for the app in front contradict each other] → The last change counts (D7). After two
  quick changes the helper can tell the first app after the remote connection told the second: it shows
  for up to a second, until the helper looks again.
- [A session of the TV's input app is shown as media] → No media while an input is shown, and only the
  app in front (D7, D8).
- [The input shown is not told by a vendor's TV] → Then `source` is the input app, as today. The query
  is asked again only while an input is shown.
- [An app sends its state several times a second] → The helper limits it to one line in 250 ms per
  session, the view compares before it sends (D8).
- [Names change when ADB is set up, buttons hold the old ones] → The old names still resolve (D6).

**Sources and commands**
- [The way an input is asked for does nothing on a vendor's TV, and the answer is "ok"] → Known only
  from a report. `InputMethod` takes another way; a small change per vendor, as for Philips and Sony
  (D6). The debug log names the way that was used.
- [A source selected while the TV is in standby may leave the TV off, and the answer is "ok"] → D6,
  device check 8.3.
- [Opening an archived app installs it] → As in the TV's launcher; the guide says so (D5).
- [A user's command damages the TV] → The user wrote it. The warning in the setup, ADB off by default
  (D10, D11).
- [A user's command blocks the remote control] → One command at a time per TV: at most 5 s (D10).

**Secrets and files**
- [The key is in backups] → The warning in the setup and the guide; the same as for the pairing keys.
- [The key is on a Remote that is given away] → As the pairing keys; the TV's list of allowed keys can
  be cleared.
- [A damaged `apps.json`, a full disk] → Ignored and read again; a warning, no effect on the TV (D5).
- [The helper's file stays on a TV that was off at the removal] → 51 KB in a directory for temporary
  files. It does nothing by itself.

**The driver**
- [The machine and the task grow by a fourth part] → A part with its own states, tested as the others,
  including properties: at most one attempt, never a `Link`, late events dropped. A common type for
  the parts is not made here: Cast, SHIELD and ADB differ in when they sleep and stop.
- [The Remote has little memory] → Per TV: one connection, 8 sessions, the lists, one image. Measured
  in device check 8.9.

## Migration Plan

Nothing is migrated. Every stored TV starts without the member and behaves as before. The move of the
SHIELD's list to `installed/` changes no file: `shield/<tv id>/apps.json` stays readable. Rollback: an
older driver keeps the member as unknown and shows the built-in list.

Verification:
- unit tests of the pure modules with the outputs seen on devices, made anonymous: the join of the
  inputs, names and order, the lookup, the choice of the session, the app in front from two sources,
  the positions; property tests of the machine's ADB part;
- the task and the keeper against the simulated ADB device of `fake-tv`, which has the helper, its
  faults, the authorisation and commands with exit codes; the fake SHIELD next to it for a TV with
  both;
- the setup with the SDK's test client: every row of the table in D11, an abort at each page, the
  options page, the mark, a restore;
- the media player and the remote entity with the test client: the source list, each answer, the
  fallbacks, the media, the features;
- the log test of D14;
- device checks with the maintainers' SHIELD and onn 4K Pro and the testers of #292 (tasks groups 8
  and 9).

## Open Questions

None. Both questions of the first draft were decided by the maintainers on 2026-12-22:
- **Where may the text of a user's command appear in the log?** *Decided: it is logged* (decision 6, D10).
  ADR 0011 item 5 is amended.
- **Do the user's own commands need a switch of their own?** *Decided: no* (decision 7).

## Deviations found while implementing

### Phase 1

- **What stays with the SHIELD is `shield/reports.rs`**, not `shield/list.rs` (D1): the source of
  the entries (`InstalledApps::from(&AppList)`) and the quiet time with `InstalledApps::apply`. It is
  pure, and `tests/machine_has_no_io.rs` names it next to `installed/list.rs`.
- **The fallback of a launch moved with the list** (`installed::list::fallback`), since D6 uses the
  same one for ADB's apps.
- **The list has a bound of its own**, `installed::list::MAX_APPS`, 1000 as `shield-remote` has it, so
  that the module does not depend on the SHIELD's crate. The helper's 512 apps are below it.
- **`shield::keeper` keeps `DIR_NAME`, `dir_of(data_dir, tv)` and `FILE_NAME`**, thin names over
  `installed::file`: the directory `shield` is named in one place, and `tests/shield_apps.rs` passes
  without an edit.
- **The unit tests of the list and the file make their lists of plain entries**, no longer of a
  SHIELD's answer; what they assert is unchanged. The test of 1000 apps is split in two, one for the
  list and one for the reports.
- **For phase 4:** `InstalledApps` makes names unique among the apps only. `adb/sources.rs`, which
  makes them unique over inputs and apps (D5), starts from `names()`, the TV's cleaned names.

### Phase 2

- **The dependency `adb-client` comes with phase 2, not with 3.1** (D1): `check_backup` loads the key.
  `THIRD-PARTY-LICENSES.md`, generated again, is unchanged: it already lists the crates of
  `adb-client`, which the tests used. The log target of 3.1 stays in phase 3.
- **The text `attention.adb_not_authorised` comes with phase 2, not with 5.4** (D12, D15): the code has
  a text for every reason. It is in all 15 catalogs. Nothing sets the member before phase 5, so no user
  sees it earlier.
- **`TvStore::mark_adb_needs_authorisation(id, used)` sets the mark** (D2): only while the stored key is
  the one of `used`, whatever its port. The effect of the machine in 3.2 calls it.
- **The fixture has keys of its own** (2.4): the README of `crates/adb-client/tests/data` keeps its keys
  for the tests of that crate.
- **For phase 5: a mark set by the driver while the action "Set up ADB" runs** (D11, D13). The action
  keeps the stored key, so `merge` cannot tell "the setup has just had the key allowed" from "the setup
  did not touch ADB", and keeps the driver's mark in both cases. It happens when the TV forgot the key
  and the driver notices it only after the action has started: ADB would be marked although the TV
  allowed the key. The SHIELD does not have this, since each pairing issues a new identity. The action
  has to remove the stored mark itself after a success, before it returns the TV.

### Phase 3

- **The commands** (D6): `Route::AdbOrRemote` has no field `fallback`: a command without a fallback has
  the route `Adb`. "Not started" is an error of its own, `CommandError::AdbNotStarted`, answered "not
  found": the error of the SHIELD makes the device task read the SHIELD's list again. Phase 4 reads
  ADB's list again there. When the client has already ended as the command is to be sent, the fallback
  is used, since nothing was sent.
- **The TV's standby is one flag of the machine**, shared by Google Cast and ADB (D2).
- **A lost connection waits the delay, too** (D2), 0.5 s by default after one that was up for long. The
  SHIELD and Google Cast are opened again at once then.
- **What a changed member is** (D2): another key, another port, a member that comes or goes, or a mark
  that is taken away with the same key. A record written before the mark was stored changes nothing, so
  it does not lead out of `Stopped`. **For phase 5:** if the mark could not be written to the disk, a
  setup with the same key gives the same member, and ADB stays stopped until the driver starts again.
- **The images of ADB's apps** (D12) are removed by the packages of the kept list, since they share the
  artwork scope with the pictures of the media player. With a SHIELD pairing they stay. Nothing keeps
  such an image before phase 6.
- **A TV that has ADB again** when its removal has its turn, or while it runs, keeps what is kept: it
  belongs to the new member.
- **One command at a time per TV** (ADR 0009) holds for ADB as for the SHIELD: a selection the TV does
  not answer keeps the next command of this TV waiting for up to 5 s. The delta `connection-lifecycle` says so.
- **A TV that takes the connection and ends it soon, again and again** (D2, D14): the first three such
  losses in a row are logged at info, the third with a note that further ones are at debug. It starts
  over with a connection that stays or with the next remote connection.
- **For phase 4:** `device/task.rs` takes the client where an ADB attempt connects (`Input::AdbAttempt`),
  and drops it at its end (`Input::AdbEnded`) or at the machine's `Stop`. The keeper gets
  `client.requests()` at the first, and is told at the other two.

### Phase 4

- **Which name gets an addition** (D5): all apps and inputs of ADB with one name, not all but the first
  as in the SHIELD's list. Some keep theirs: a name of the SHIELD's or the built-in list, by which that
  app is found; an input named as its own port (`HDMI 2` at port 2); an input without a known port, which
  has nothing to add. What is still not unique, or has no room for its package within 100 characters,
  gets a number: `AV (2)`. The delta `adb-mode` says so.
- **A name of the list comes before the port** (D6): an input at port 1 that the user named `HDMI 2` is
  what the source `HDMI 2` selects, because the user sees it under that name. Of two inputs at one port,
  `HDMI <n>` is the first of the list.
- **The order of the inputs without a port** (D5): HDMI, DisplayPort, DVI, VGA, component, composite,
  S-Video, SCART, others. Within one port or kind the identifier decides, since the TV's order can change.
- **The answers contradict each other** (D5): an input only one of them has is offered. The helper's kind
  counts, unless the shell tells the input of a device behind a connector, or more than "another one".
  Hidden is what either tells as hidden. Another hardware input without a name is `Input`.
- **The port without the shell's answer** (D5) is the number in the TV's own label, if the label is only
  that (`HDMI 1`), so the key of the input stays the way while ADB is not connected. The user's label is
  not used for it.
- **No answer about the inputs is told apart from no inputs** (D3): `InputAnswers::offered` gives nothing
  if neither the helper nor the shell answered, and the kept inputs stay. The same holds for an answer
  that names no connector (review): a TV that has just started can answer before it knows its inputs, or
  know only its tuner. So such an answer of the helper or the shell counts as missing. The inputs the user
  hid are named all the same, so hiding all of them empties the list. That a TV answers so was not seen.
- **When an answer is missing** (D3, D5): the inputs are joined again only if every answer that the
  current ones came from (helper, shell, labels) is there again; one more is fine. Otherwise all inputs
  stay as they are. Joining the rest would lose the TV's names without the helper, the ports without the
  shell, and the user's names without the labels, and would show an input the user hid. The apps are
  replaced only by a list of the helper with at least one app: a TV without an app to open is not known, so
  an empty list counts as no answer. `Lists::after` is this rule. The price: a TV that loses an answer for
  good, for example the helper after an update of Android, keeps its last inputs until ADB is turned off
  and on again.
- **The file** (D5): `inputs` holds the identifier, the name without an addition, and the port. A list
  without inputs has no such member. A damaged input is left out, and the rest of the file is used.
  `inputs_from` names the answers the inputs came from, so that the rule above also holds after a restart.
  If an input was left out, or `inputs` is no list, `inputs_from` does not count (review): what is left
  must not wait for every answer there was. The reason why a file is ignored has the category, the line
  and the column of the error; the parser's own message can quote a name (review). The file of a SHIELD
  has the same.
- **A reading is published once** (D3), when each of its questions was answered or failed, so that the
  source list does not change twice with each connection. It waits for a helper that is being started, and
  not for one that waits for its restart: then the inputs of the shell are published if there are no
  better ones. What the helper left open because it ended is asked of the next one; the shell is not asked
  again. A request for another reading while one runs is one more reading after it.
- **The end of a standby without the helper** (D3, review): `Keeper::used_again`, called by the device
  task when a report says "on" after one that said "off", also on another remote connection. The keeper
  ignores it while a helper runs that can tell the use of the TV. A helper that starts after it does not
  lead to a second reading.
- **A start of the helper that ends the connection** (D3, review): each connection would end before the
  lists are read. The device task tells a connection that ended by itself (`Keeper::connection_lost`) apart
  from one it closes, so a Remote that sleeps soon after it woke up does not count. After the third one the
  helper is left out; a helper that greets, or ends while the connection stays, starts a new count. If a
  connection without the helper ends before the inputs are read as well, the helper is not the reason, for
  example while a TV starts: the next connection has it again. "Set up again" is another key, another
  port, a mark that changes, or ADB turned off and on; a setup that stores the same member is not seen. No
  TV is known that does this.
- **The keeper watches for standby only** (D3), until phase 6 needs the app in front and the media:
  `Session::watch` and `Session::event` in `adb/keeper.rs` are the places. The start of the helper and the
  table of restarts are in a module of their own, `adb/program.rs`.
- **"Not found"** (D6): the device task asks the keeper for another reading itself, when a command ends as
  `AdbNotStarted`. The media player needs nothing for it.
- **The keeper's write and the removal of ADB** (D12): the registry's job deletes the directory without
  waiting for the device task. The keeper therefore looks at the stored TV before each write, and again
  after it: if the TV has no ADB any more, it deletes the directory itself. For phase 6: that job may then
  find no list that names the images to remove, so what removes them must not depend on the file alone.
- **Streams** (Bounds): a reading asks the shell its two questions at the same time. With the helper and a
  command these are the four streams; the query for the input shown (D7) must not run beside a reading.
- **Where the media player keeps it** (D5, D6): `PlayerState` holds the `Lists` and the `Sources` made of
  them, next to the SHIELD's list, and makes the source list again when either changes. `Sources` is made
  only while ADB told something; without an entry in it, the list, the lookup and the names go the way
  they went before. `plan::select_source_with_adb` stands before `select_source_in`, which is unchanged.
- **A SHIELD that is paired and has no list yet** (D5) looks to the media player like a TV that is not
  paired. It needs no case: the keeper gives no apps of ADB for it, so the built-in apps follow the inputs.
- **A name that has an addition now, or had one** (D6, review): a source is looked up by the names of the
  list, the package and the port first, and then by what the entry was named before. The input comes
  first, because an app is installed later than an input gets its name. The name of a built-in app is the
  exception: `Kodi` is on buttons from before ADB, which opened the app, so with an input and an app both
  named `Kodi` it opens the app, now over ADB. A SHIELD's own names are looked up before, unchanged. Of two
  apps with one name the first of the list opens. A number (`AV (2)`) is not looked for: it does not say
  which entry had it.
- **The ways to show an input** (D6) came with `adb-client` after phase 4 was built. `AdbCommand::ShowInput`
  has the port for them, and `send_adb` in `device/task.rs` chooses them when the command is sent.
- **A task that is started again** (D3) gets a view without the lists of ADB. Its keeper gives the kept ones
  at once. Otherwise a TV whose ADB was turned off after its task had failed too often would keep them,
  since nobody tells the view then that they are gone.

### Phase 5

- **The member counts its setups** (D11, D13): `set_ups`, how often ADB was set up again with this key,
  written once it is not 0. So each success of the action changes the record, also with the same key and
  port, and the registry and the device task follow the store as for everything else. This one member solves
  the three points left "For phase 5":
  - *The mark the driver sets while the action runs.* The action does not clear it in the store itself, as
    the note of phase 2 says. `merge` takes the setup's member without the mark if its count is another
    one than the stored one, in the same write that stores the TV. Clearing it before would leave a moment
    in which the driver can set it again, and would change the record of a setup that then fails.
    `mark_adb_needs_authorisation` ignores an attempt from before the last setup for the same reason.
  - *A mark that could not be written.* Another count starts ADB over in the machine, also out of
    `Stopped`. If the disk still takes no write, the setup says so and ends without success.
  - *A helper that was left out* is started again, since the member changed (`Keeper::set_up_again`).
  A count that cannot be read is 0: it is worth no key.
  *Alternative: a signal from the setup to the device task.* It would be a second way next to the store.
- **The name the TV stores** (D11) is the client name with a `-` for each space, since the name of an ADB
  key has none, and at most 64 characters: `remote-3-(Preview)`.
- **The check that the TV keeps the key is made twice** (D11, step 5): if the TV does not know the key it
  was just told to keep, it is asked once more after 1 s. That Android stores the key only after it opened
  the connection is assumed; without the second question such a TV would be told as one without the tick.
- **A connection that the TV ends while its dialog shows** counts as "not allowed", like the wait that
  passed (D11). What a TV does when the user denies the key was not seen (`adb-protocol` 8.3).
- **The end after three dialogs** (D11) comes after the third one that did not lead to a stored key, with a
  message of its own. The offers are counted for the whole action, whatever port they went to. One that
  did not reach the TV showed no dialog and is not counted.
- **The port on the page that shows again** (D11): the SDK shows the form of the last question unchanged and
  relies on the Remote to keep what the user entered. The messages name the port that was tried, so that a
  Remote that does not keep it is noticed. Device check 8.1 covers it.
- **The texts** (D15) are 21: the state of the device page is `settings.device.adb*`, as the others of that
  page. "Always allow from this computer" and "Allow USB debugging?" are given as Android has them in each
  language, from memory: they need a check on a TV.
- **An options page without the ADB field** (D12) leaves ADB as it is, unlike the other checkboxes: turning
  it off deletes the key, and the user has to go to the TV to allow another one.
- **For the tests**, `SimulatedAdb::set_dialog` of `fake-tv` changes the answer to the next dialog.

### Phase 6

- **A second snapshot** (D3, D7, D8): the keeper publishes "now" (`adb::front::Now`: the app in front, the
  input shown, the shown session, its artwork) as a `watch` beside the lists, and the device task hands it to
  the view (`TvView::adb_now`). It is empty while no helper runs, also when the keeper's task ends.
- **Which part decides what** (D7). The keeper holds back the home screen for 2 s (`adb::front::Told`),
  since only it sees the helper's events; the entity keeps the last change of either source
  (`adb::front::Newest`). "If the remote connection tells it too, at once" follows from that: its report is
  a change of its own. A TV that is not in use changes nothing in the entity, and the first app after it
  counts as a change, as the first one after a connection. When the helper tells nothing any more, the app
  is the one the remote connection told last. For a TV without ADB every report counts, as before.
- **The keeper needs the app tables** (D7), to know a home screen and a screensaver: `DeviceHooks::apps`
  and `DeviceTask::with_apps`, the built-in ones by default.
- **The input shown** (D7):
  - "After it switched an input" is told by the device task (`Keeper::input_switched`) when its command
    ended well; the TV is asked 1 s later, since it needs a moment.
  - It is asked for by a question of its own and not taken from a reading, which may be much older. The
    question waits while a reading asks the shell, and one that runs is dropped when a reading starts
    (Bounds: four streams).
  - The identifier is turned into that of the port's input in the keeper (`Inputs::port_input`), since the
    view has only the list.
  - When another app comes to the front, the input told before is no longer shown: it was the input of the
    app before, and an app opened from an input showed the app, then the name of the input, then the app
    (found by the review of phase 6). Only an input the TV told less than 3 s before stays until the TV
    answered for the app in front: after a switch by the driver the TV tells the input before the helper
    tells the TV's input app, and the name would disappear for a moment. The answer to a question from
    before the change is not used; the TV is asked anew.
  - A first "none", and a question without an answer, are asked about once more 3 s later; the second one
    is final while the app stays in front (found by the review). The TV's input app can be in front a moment
    before the TV has its input. So an app that shows no input costs two questions when it comes to the
    front, and none after that. A time that comes while the TV is being asked, as the second after a
    switch, is a question of its own and does not use up the later one (found by the second review).
  - The question 1 s after a switch has a time of its own: another app that comes to the front meanwhile,
    as the TV's input app does after a switch from the home screen, no longer drops it (found by the review).
  - While a home screen is held back for its 2 s, the TV is not asked, and the answer to a question from
    before is not used: it would say "none" for the home screen. An app that is back before the 2 s are
    over is asked about (found by the review: its input was not shown again).
  - Not seen: an input the TV begins to show more than about 3 s after its input app came to the front,
    while that app stays in front and the driver switches nothing. It is seen with the next change of the
    app in front or the next switch.
  - An input that is not offered (the user hid it) shows the app, with no media information.
- **What is held of the sessions** (D8): the session and the last position reported
  (`adb::media::Sessions`). The keeper applies the rule of the 5 s, so that a repeated state ends there and
  the device task is not woken. The moment of the line is the one `recv_with_time` gives; no clock of the TV
  is compared with the Remote's. Two things the review of phase 6 found: the Remote counts on only up to
  the duration, so a position that stays at the end follows from the last report and is not reported every
  6 s; and it counts by its wall clock, so when that clock was set by more than 5 s between two lines of a
  session that plays, the position is reported with the new time. A clock that is set while the session
  tells nothing is corrected with its next line.
- **Artwork** (D8): the picture got a variant of its own (`Picture::Artwork` with the bytes) instead of
  `Media` holding either, so that the code and the tests of Google Cast stay as they are. While the next
  image of the same app is loaded, the one before stays, so that the image of the app does not show
  between two songs. An image the TV does not give is not asked for again while its session names it
  (`adb::media::Covers`): asking again because it was not given would never end. It is asked for with
  another session that names it, and when its session names it again after the TV gave another image; a
  hash alone, kept for every failure, left a new session with the same cover without it (found by the
  review of phase 6). After a song without an image the one before that song does not come back while the
  next one is loaded (found by the second review). It is shown only with a title,
  and never while an input is shown, whatever the input app's session says (seen on a Sony and a Philips
  TV). The SDK writes each image it serves into its cache, as it does for Google Cast. After the artwork
  comes the Android TV image alone, and not the image of the app: the SDK names a source by all its
  pictures, so the Remote would get a new address for the same artwork when the image of the app is kept
  while a song plays (found by the repeated runs under load).
- **Between two titles** (D8; found by a tester's log in #292, after this phase). The media was gone and
  came back at every next video of YouTube, which ends its session for it. `adb::media::Bridge` keeps what
  was shown for up to 2 s, and the cover then stays until the one of the next session is loaded: that rule
  is one of the app now and no longer of the session. No cover is asked for meanwhile, since its session
  may be gone; the one that is shown stays then, too, also when the next one was on its way (found by the
  review).
- **`media_type`** is not set by ADB: the helper does not tell it. A TV with both options has the feature
  from Google Cast.
- **`seek`** (D8, "Seek stays with Google Cast"; found by the review of phase 6). The command went to the
  session of Google Cast whatever was shown: with a paused session of Google Cast in an app behind the one
  whose media ADB tells, it moved that hidden session and was answered 200. On a TV with ADB it is answered
  "service unavailable" unless the session of Google Cast is that of the app that is shown
  (`PlayerState::cast_in_front`): not while another app, the home screen or an input is. It is sent when
  Google Cast has no title and ADB tells that of the same app, since it moves what the user sees; the first
  fix refused that, too (found by the second review). The feature stays, since it belongs to the
  option and not to the moment. A TV without ADB is not looked at: its `seek` is sent as before.
- **Images of the apps** (D9):
  - One image is asked of the helper at a time, the artwork first, then the images of the apps.
  - The apps with a kept image are marked in the published list (`InstalledApps::with_banners`, as for a
    SHIELD) once, when all of a reading are done. The marks are not in the file and no reason to write it
    (`Lists::same_kept`). At its start the keeper looks which images of the kept list are there, so the
    media player shows them before ADB is connected.
  - An app without an image, or with one over 128 KiB, is not asked about again until the driver starts
    again or ADB is set up anew. This is kept in memory only: one request per such app and start.
  - When the kept images are at their limit, no further one is loaded on that connection.
  - The images under these keys are the SHIELD's banners while a SHIELD is paired for its apps: ADB then
    loads and removes none.
- **Turned off** (D12, the note of phase 4): `Keeper::forget` removes the images by what the keeper knows
  in memory, when the device task ends the keeper because the TV has no ADB any more. The registry's job by
  the file stays, for a TV without a running task.
- **For the tests**, the TV set of `tests/support/adb.rs` shows a home screen the driver knows, so that the
  tests of the lists ask the TV nothing more; `readings` counts the question for the user's labels, since
  the inputs are now also asked for between the readings.
- **The request to watch** (D3, step 1; found by the review of phase 6). When the helper fails it, as when
  Android fails the call, it is made again after 10 s, three times for one helper; then the log says that
  the helper does not tell what the TV shows and plays, and the next helper is asked. Before, the TV told
  neither its app nor what plays until the next connection.
- **A helper that has ended is asked nothing** (D3; found by the review of phase 6). The artwork that is
  missing was asked for again whenever the request failed, also of a helper that had ended: its requests
  fail at once, so the keeper asked for ever, never took the end and never started the next helper. The
  crate tells whether a helper has ended (`Helper::has_ended`), and `Program::helper` gives none that has;
  its end is taken next. Whatever the keeper asks because of what it holds, and not because something
  happened, is asked again only after an event of the TV or after a time. The image of an app that was
  being asked for when the helper ended is asked of the next one, after all the others, and not again when
  a helper ends at it a second time (found by the second review): an image that ends the helper would else
  cost the others, since the helper is off for the connection after its fourth end.

### Phase 7

- **Where a user's command is** (D1): `adb/shell.rs` has the prefix, the bounds, the run and its log lines.
  In a profile the shell commands are a map next to the key mappings (D10), so the resolution of keys, which
  both entities share, is unchanged. The media player runs a command of the profile, too, since it offers the
  same simple commands. `ADB:` itself is a name of the remote entity only.
- **A held button is answered when its command is on its way** (D10), not when the command ended: a Remote
  that sends its next message only after the answer would send no sign of the held button for up to 5 s. The
  SDK ends the hold after 300 ms, and the next message starts another one: the command would run twice. So a
  later failure is in the log only. While ADB is not connected, the answer is still "service unavailable". A
  held button whose command has to wait behind another one is answered "ok" at once, for the same reason.
- **One press of a button is one run** (D10): the Remote still sends a tap when a physical button is pressed,
  and the hold about 600 ms later (remote-ui#127), which would run the command twice. A held button whose
  command waits, runs, or ended less than 1 s ago therefore does not run it again. The price: a tap and a
  quick hold of the same button after it are one run. Two taps are two runs.
- **A hold the SDK ends while the button is still held** (D10, review) is the same press if the button goes on
  within 1 s: after 300 ms without a sign of the button, and when another command of the TV replaced the
  hold. The time commands of the TV take meanwhile does not count. A real release ends the press at once, so
  a quick new press runs the command again. The remote entity tells the two apart by the SDK's reason
  (`Command::Interrupted`). A gap of more than 1.3 s in the signs of a held button still runs it again.
- **On the activity screen** a held button sends `send_cmd` with `repeat: 4` again and again (`remote-entity`
  D9). By the rule of D10 each of them is refused, because four commands are more than 8 s. The first refusal
  is in the log at info, the same one again within 2 s at debug; the handler of the entity remembers the last
  one for it, behind a lock of its own that nothing else uses. So the command
  runs once if the Remote sends a tap without a `repeat` first, and not at all if it does not. Which one it
  is needs a look at the log in device check 8.10; the guide says where a held button runs. Reading `repeat: 4` as a held button was rejected in
  `remote-entity`.
- **No command replaces another one** (D10): the same `send_cmd` again replaces what is left of a repeated
  key. For a shell command this would answer "ok" for one that never ran.
- **A TV without `shell_v2`** tells no exit code and mixes the error text with the output. Its command is
  answered "ok" when it ended. No supported TV is known to lack it. A TV that has it and closes the stream
  without an exit code: "failed".
- **What a command wrote before it was given up** after 5 s is not in the log (D10): the client keeps no
  output of a command without an end.
- **A command that ends the connection**, such as `reboot`, is answered "service unavailable" although the TV
  did it. The guide says so.
- **Not run, told in the log at info with its text** (D14): also when the queue of the TV is full, when ADB is
  not connected, and when the Remote stopped waiting before the command had its turn. The debug log quotes
  the text as Rust does: a `"` in it shows as `\"`, and a line break cannot make a line of its own.
- **The name of an `adb` entry** (D10) must be one the Remote accepts as a simple command. A lower-case name
  is one of the media player's own commands, which stay keys. A name that starts with `ADB:` is refused for
  every entry and every simple command of a profile (review): it is a shell command itself, so an entry would
  never be looked up.
