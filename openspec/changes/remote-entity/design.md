# Design

## Context

See proposal.md for why. Constraints:

- **ADRs.** ADR 0002 (one task per TV, channels, no shared state behind locks; ask, do not work
  around the SDK), ADR 0003 (one machine without I/O per TV decides whether a command can be
  sent; a thin task executes effects and holds no policy; what the entities show is a second
  pure function owned by the same task), ADR 0005 (the protocol crate sends keys with a
  direction and never retries). Nothing here reopens them; ADR 0009 (new, `adr.md`) records the
  one durable decision of this change.
- **Living specs.** `command-mapping` (resolution order, built-in mapping, key press actions,
  results), `power-and-volume` (on/off only when needed, Google Cast volume and its fallback),
  `connection-lifecycle` (availability of every entity of a TV; the connection closes when no
  Remote uses the TV), `media-player-entity` (the state the remote entity follows),
  `driver-runtime` (texts for users in every language).
- **The SDK** (`b4295f0`): the `remote` entity kind, its typed commands, the checks of button
  mapping and pages, the per-device command lane, the 10 s command deadline.
- **The plans on `rust`.** M3a `device-connection` (#220, being implemented): `DeviceCommands`,
  `Command::{Key, LaunchApp}` (`#[non_exhaustive]`), the device task, `DeviceHooks`, `TvView`.
  M3b `device-store` (#218): the stored TV, whose members are only ever added with a default
  (its D3). M3c `media-player` has no plan yet; what this change needs from it is in D4.

### Current State Analysis

Measured against `rust` at `54d399e` (#223), the plans of M3a and M3b as merged there, the SDK
at `b4295f0`, the Python driver on `main` at `7a498bb`, and PR 90 at `ba37423`.

**The Rust driver.** `crates/intg-androidtv/src/main.rs:10-27` starts the integration with the
metadata; no device, no entity. The device task of M3a does not exist yet on `rust`.

**The protocol crate** (`crates/androidtv-remote`):

- `Session::key(key, direction)` (`src/session.rs:169`) sends a key with a direction;
  `Direction` is the protocol's `RemoteDirection` (`src/keycode.rs:9`): `SHORT`, `START_LONG`,
  `END_LONG`. A native long press is two requests, nothing more.
- `KeyCode: FromStr` (`src/keycode.rs:39-60`) takes a name with or without `KEYCODE_`, in any
  case, or a number the protocol knows.
- Bounds: command queue 16 (`src/session.rs:42`), write limit 10 s (`:38`).

**`atv-probe`** (`crates/atv-probe`, 0.3.0): `key <host> <key> [--long]`
(`src/main.rs:74-84`, `src/commands.rs:246-267`) holds a key for a fixed 0.8 s
(`src/commands.rs:18-19`). There is no way to hold longer.

**The SDK** (`b4295f0`):

- `Remote::entity(id, name)` (`entity/remote.rs:33`), `with_features`, `with_simple_commands`
  (`:60`), `with_button_mapping` (`:72`), `with_user_interface` (`:80`). The name is a `Text`
  (one value per language); page names and item texts are plain strings (`entity/ui.rs:250`).
- `RemoteCommand::{On, Off, Toggle, Send, SendSequence}` (`entity/remote.rs:154-189`): `repeat`
  0 → 1 and at most 100, `delay` `None` when the Remote gives none ("the driver picks"), `hold`
  0 when missing, delay and hold at most 10 s (`:209-210`); a larger value becomes the largest.
  A sequence is repeated as a whole (`A B A B`).
- `stop_send` is answered "not implemented" (`:255`) and `press` is not read: the SDK offers no
  press-and-hold yet. integration-rust-sdk#170 proposes it (`Hold`, `Release`, D9).
- **The Remote** already sends press-and-hold to an entity with the `stop_send` feature: core
  0.88.2 forwards `send_cmd` with `press: true` and `stop_send`, UI 0.89.0 sends them from the
  remote screen and page buttons (comment on #170; D9).
- `ui::check` (`entity/ui.rs:569`) refuses an entity whose mapping or pages use a command it does
  not have, a timing value over the limits, an item outside its grid (at most 8 × 12, `:552`), an
  icon that is neither `uc:` nor `custom:`.
- Commands of the entities of one device run one at a time, at most 32 waiting
  (`openspec/specs/device-lifecycle` "Commands of a device run in order"); a command not done
  within the command timeout, 10 s by default and counted from its arrival, is answered 408 and
  its handler dropped (`openspec/specs/entity-commands` "Commands have a deadline";
  `integration.rs:100`).
- `RemoteSimulator` (`ucr-integration-testing/src/lib.rs`) drives a driver in-process.

**The Python driver** (`main`, 0.10.1). The remote entity is prepared and commented out:
`src/driver.py:223`, `:242` (`remote.{device_id}`), `:330`; `create_entity_id`
(`src/config.py:23-28`) gives `remote.<id>` for every type but the media player. No Remote holds
a remote entity of this driver.

**PR 90** (albaintor, opened 2025-09-06, never merged; 36 commits) adds `src/remote.py`,
`src/const.py` and changes to `driver.py`, `config.py`, `media_player.py`, `tv.py`:

| What it does | Where | Kept here? |
|---|---|---|
| Entity `remote.<id>`, named like the TV, features `send_cmd`, `on_off` | `src/remote.py` `AndroidTVRemote.__init__` | Identifier yes (D1); name with " Remote" (D1); `toggle` added (D3) |
| State from the media-player state (`STANDBY`, `PLAYING`, `PAUSED` → `ON`) | `REMOTE_STATE_MAPPING` | Yes (D3) |
| Simple commands = the profile's simple commands only | `simple_commands=profile.simple_commands` | Extended by the built-in names (D5) |
| `send_cmd` through the media player's command path | `send_commands` → `send_media_player_command` | Yes, as one resolution (D4) |
| `repeat` and `delay` in a loop, `hold` commented out | `send_commands` | Run in the device task, `hold` native (D6–D8) |
| A command longer than 4.5 s keeps running in the background, unbounded and unreported | `command`, `asyncio.shield` | Bounded and ordered (D6, D7) |
| Button mapping of the physical buttons (17) | `src/const.py` `REMOTE_BUTTONS_MAPPING` | Extended (D10) |
| A numbers page whose items send `remote.send`, which is no command of the entity | `src/const.py` `REMOTE_UI_PAGES` | Fixed: `DIGIT_n` (D11); the SDK would refuse `remote.send` |

The problems found in the review of PR 90 (`gh pr view 90 --comments`):

1. **The show stopper.** A held volume button made the Remote send `send_cmd` with `repeat: 4`
   again and again; each became four presses, and the volume kept changing for about six seconds
   after the button was let go (SHIELD, Denon AVR over HDMI-CEC).
2. **Native long press on SHIELD.** With `START_LONG` … `END_LONG` the key "technically works,
   but is not usable: the longer the LONG command is active, the longer it continues running
   after `END_LONG`" (maintainer test with `androidtvremote2`). Whether the library or the TV
   causes it was not found out.
3. Press-and-hold needed a `stop_send` the drivers could not offer; the core and the UI now send
   it, and the SDK will pass it on with #170 (D9).

**The Apple TV integrations** (reference only; no code is copied; licences checked):

| Repository | Licence | What it is |
|---|---|---|
| `unfoldedcircle/integration-appletv` (`3b70f43`) | MPL-2.0 | Python; remote entity `remote.<id>`, "`<name>` Remote", `send_cmd`, `on_off`, `toggle`, always added (`intg-appletv/remote.py:27-46`, `:49`, `:129-130`) |
| `henrikwidlund/integration-appletv` (`1fc8652`) | MPL-2.0 | Python fork of the former; `remote.py` is identical. Not the Rust rewrite |
| `henrikwidlund/uc-intg-appletv` (`290c6ba`) | MPL-2.0 | The Rust rewrite, on its own WebSocket server, not on the SDK; remote entity in `src/entities/remote.rs`, runs in `src/device/actor/run.rs` |

What fits Android TV:

- The identifier scheme, the " Remote" name, `on_off` and `toggle`, and the state rule (`OFF`
  only when the device is off) are the same in both and in PR 90.
- Remote commands delegate to the media player's command path (Python `remote.py:228`; Rust
  "Commands use the media player mapping") — one mapping, as D4 does.
- The Rust rewrite runs a command in the background, stops it on a new command, releases held
  keys when a run is dropped, and bounds repeat (20), presses (200), hold (10 s) and delay (5 s)
  (`src/entities/remote.rs:17-27`). D7 adopts the background run and the release; it orders
  instead of stopping (D7 explains why).

What does not fit:

- Both treat `repeat: 4` as 1 because "the Remote sends 4 for a held button" (Python
  `remote.py:218`, Rust `src/entities/remote.rs:252-256`). A macro that asks for four presses
  then gets one. D7's replacement of the same command addresses the held button without a magic
  number.
- The Python one repeats each command of a sequence (`A A B B`, `remote.py:241`); the SDK and the
  API repeat the whole sequence (`A B A B`).
- Apple TV maps `PREV`/`NEXT` to its own seek begin commands and has an app switcher and control
  centre; Android TV has media previous/next keys and, per profile, `APPS` or `APP_SWITCHER`.
- Their pages have English words ("App Switcher", "Control Center"); D11 avoids words.

## Goals / Non-Goals

**Goals:**

- Every requirement of the `remote-entity` delta is decided by a pure part (the planner of D6,
  the sequencer of D7) and tested there, or by the entity with the Remote simulator.
- A key is never held after its command ended while the connection is open, whoever ends it.
- The remote entity and the media-player entity of a TV resolve a command name in one place.

**Non-Goals:**

- Inferring a held button from the `repeat: 4` stream (D9); the SDK's `Hold` and `Release`
  (#170) are the only source of a hold of unknown length.
- Starting apps or selecting inputs by remote commands (the media-player entity has them).
- Changing what the media-player entity does, beyond its commands now being ordered with the
  remote's (D7).
- A per-profile choice between a native long press and repeated short presses (Open Questions).

## Decisions

### D1 Identifier and name

- **Identifier `remote.<identifier of the TV>`.** The TV's identifier is the certificate MAC
  without separators (`device-pairing`), twelve hexadecimal characters without a dot, so
  `remote.…` cannot collide with the media-player entity (the bare identifier) or with
  `voice_assistant.…`. It is stable because the TV's identifier is (M3b stores it unchanged).
  It is the scheme the Python driver prepared (`src/config.py:23-28`), PR 90 used, and both
  Apple TV integrations use.
- **Upgrade.** The Python driver never offered it, so no Remote has it configured: an upgrade
  adds an available entity and changes nothing that is configured. The only installations with a
  `remote.<id>` entity are test builds of PR 90, which used the same identifier; their entity
  keeps working.
- **Name.** The name of the TV and the text for "Remote" in the language of the Remote, from the
  driver's catalog (`driver-runtime`), in English `<name> Remote`, as the voice-assistant entity
  does with "Voice Command". The catalog comes with M4; if M3d is merged first, the name is
  English only and M4's catalog task adds the key. A name change of the TV renames the entity
  (M3b's `entities` flag).

*Alternatives:* the bare name of the TV, as PR 90 did. Rejected: two entities with the same name
in the Remote's entity list, told apart only by their icon. A suffix in the identifier other than
the type (`<id>_remote`). Rejected: it breaks the scheme every other entity type of the driver
and the Python driver's helpers use.

### D2 Always offered, no setup option

The remote entity is offered for every TV, new and imported, without an option. Adding it on the
Remote is the user's choice already: an available entity costs nothing until it is configured.
No member is added to the stored TV, so backups, the import and the setup are unchanged, and M4
needs nothing from this change.

*Alternatives:* an option in the advanced setup, on by default. Rejected: a setup field, a stored
member and its default for imported TVs, for a choice the Remote already offers. An option off by
default, marked "preview" like voice. Rejected: the entity has no device capability to detect
(voice has), and hiding it behind the expert setup hides the feature most of #91's users ask for.
If the maintainers want it behind an option, it is a member `remote_entity` in M3b's record (only
added, with a default, per its D3) and a field in M4; the spec's first requirement changes.

### D3 Features and state

- Features `send_cmd`, `on_off`, `toggle`. `on`, `off` and `toggle` call M3c's power execution
  (`power-and-volume`): the same answers, the same "only when needed".
- The state is a function of the media-player state, computed in M3c's reducer (ADR 0003
  item 6): `OFF` → `OFF`, `UNAVAILABLE` → `UNAVAILABLE`, `UNKNOWN` → `UNKNOWN`, everything else
  → `ON`. An update is sent only when the mapped value changed (`PLAYING` → `STANDBY` sends
  nothing). At a subscription the SDK shows the kept attributes, as for the media player. The
  voice-assistant entity has the same rule; M3c and M5 can share the function.

*Alternative:* `UNKNOWN` while the TV is in standby with the screensaver. Rejected: the remote
entity's state is about power; the Remote shows `ON` with the power switch on.

### D4 One command resolution, shared with M3c

A command name of the remote entity is resolved as the spec states: the profile's entry of that
exact name; a media-player command of that name in any case, as that command; `KEYCODE_…`; a
number. Step two is what makes `CONTEXT_MENU` on a Chromecast the long press of `DPAD_CENTER`
the profile defines for `context_menu`; the built-in mapping alone (case-insensitive) would send
`KEYCODE_TV_MEDIA_CONTEXT_MENU`.

**What M3d needs from M3c** (to be part of M3c's plan):

1. **A pure resolution** `resolve(profile, name) -> Option<Resolved>`, used by both entities,
   where `Resolved` is one of: a key with its action (`SHORT`, `LONG`, `DOUBLE_CLICK`, `BEGIN`,
   `END`), a power command (`on`, `off`, `toggle`), a volume command (`volume_up`, `volume_down`,
   `mute_toggle`). The media-player handler resolves its (lower-case) command names with it; the
   remote handler resolves upper-case names with step one then step two.
2. **Planning of a resolved command into steps** (D6): a key action becomes its key presses and
   waits (`LONG` = start, 0.8 s, end; `DOUBLE_CLICK` = two short presses); power and volume become
   what `power-and-volume` says for the TV's current view (power key or nothing; volume key or,
   from M6b, a Google Cast request). The remote's planner calls it per name.
3. **The names of the built-in mapping**, for the simple commands (D5).
4. **The profile of a TV** known to both entities, and both entities added and redefined by the
   same hooks (`DeviceHooks::added`, `updated`; M3b's `entities` and `device_info` flags).
5. **The media-player state** from the reducer, for D3.
6. Recommended, not required: M3c sends `LONG` and `DOUBLE_CLICK` as one run through the
   sequencer (D7) with the answer "when done", so that a started long press is released by the
   task even if the handler is dropped; the media-player behaviour stays as specified (answered
   after the end, D-CM-5).

*Alternative:* the remote entity keeps its own table of names to keys. Rejected: two tables drift
(the Python media player and the Apple TV remote did), and the profile's overrides would not
apply to the remote.

### D5 Simple commands

The upper-case names of the built-in mapping (`PLAY_PAUSE` … `SUBTITLE`, `CURSOR_UP` …
`GUIDE`, `CHANNEL_UP` … `FUNCTION_BLUE`, `VOLUME_UP`, `VOLUME_DOWN`, `MUTE_TOGGLE`), `DIGIT_0` to
`DIGIT_9`, then the profile's simple commands, without duplicates, in this order. Not `ON`,
`OFF`, `TOGGLE`: the API asks for the entity commands instead. The list is the same for every
TV of a profile; it does not follow the profile's media-player features, since a key the TV
ignores does no harm and a fixed list is what a user expects in the Remote's editor.

Names over 20 characters (the API's text limit; `KEYCODE_RIGHT_BRACKET` of the default profile
is 21) are taken by the SDK with a warning (up to 60). A key code whose name is longer than 20
characters can still be sent by its number (`243`), which the spec's resolution covers.

*Alternatives:* only the profile's simple commands (PR 90). Rejected: the Remote's editor would
not list the navigation and media keys. All `KEYCODE_…` names (about 300). Rejected: an unusable
list; any key code can be sent by name or number anyway.

### D6 A send command becomes a planned run

The remote handler turns `Send` and `SendSequence` into a **run** before anything is sent, in a
pure planner (`entities/remote/plan.rs`):

```rust
pub struct Run {
    pub steps: Vec<Step>,          // in order
    pub answer: AnswerWhen,        // Started for the remote entity; Done for M3c's LONG
    pub same: Option<SameKey>,     // the command name and hold of a `send_cmd`, for D7
}
pub enum Step { Send(Command), Wait(Duration) }   // Command is M3a's, Key with a direction
```

- Every name is resolved (D4); one that is not → `CommandError::BadRequest`, nothing sent.
- A name resolved to one short key press with `hold` > 0 → `Key(StartLong)`, `Wait(hold)`,
  `Key(EndLong)` (D8). Anything else ignores `hold`.
- Between two commands (repetitions, and the names of a sequence): `Wait(delay)`, with the
  Remote's delay, or **200 ms** when it gives none (`delay: None`; the API leaves it to the
  driver). An explicit `delay: 0` means no wait.
- **Bounds**, checked on the plan: at most 50 names in a sequence, at most 100 key presses
  (`Send` steps), and the `Wait` steps add up to at most **8 s**. Over a bound →
  `BadRequest` with the bound in the message, nothing sent.

Why these numbers: 8 s keeps a command that waits behind a run (D7) within the SDK's 10 s
deadline, counted from its arrival, with 2 s to spare; it also bounds a hold. 100 presses is the
SDK's repeat limit for one command. 50 names is more than a sequence typed in the Remote's
editor holds; a longer one belongs in a macro of the Remote, as the maintainer said in PR 90.
200 ms is slower than an Android key repeat (50 ms) and faster than a user presses, so a repeated
volume key is not flooded into a slow HDMI-CEC chain (problem 1); it is a device check (`tasks.md` phase 7).

*Alternatives:* clamp to the bounds instead of refusing. Rejected: a silently shortened macro is
harder to find than an error the Remote shows. A default delay of 0, as the Python driver did.
Rejected: back-to-back presses are what made the volume run on (problem 1).

### D7 The sequencer: one run at a time per TV, in the device task

All commands of a TV, from every entity, pass one **sequencer**, a pure part owned by the device
task next to M3a's machine and M3c's reducer (ADR 0003's pattern; ADR 0009 makes it binding):

- **Inputs:** `submit(run, reply_id, now)` (a plain `Key` or `LaunchApp` of the media player is a
  run of one step, answered when sent); `sent(step_id, result, now)`; `tick(now)`;
  `abandoned(reply_id)` (the handler stopped waiting: the SDK's 408); `connection_ended()`;
  and, with SDK #170 (D9), `hold(steps, reply_id, now)` for a held button and
  `release(entity)` for its end or for a `stop_send` while a `send_cmd` still repeats.
- **Effects:** `Send { step_id, command }`, which the task passes to the machine as
  `Command { id }` (the machine still decides "sent", 503 or 409, as in M3a's D9);
  `Answer { reply_id, result }`; `deadline()` for the next `Wait` to end.
- **Order.** One run is active; the others wait in arrival order, at most 8 (M3a's queue), and a
  ninth is answered `Busy` (503). A step is sent only when the one before was handed over.
- **Answer.** A run with `AnswerWhen::Started` is answered after its first `Send` was handed
  over; with `Done`, after its last. A failed `Send` ends the run and, if not answered yet,
  answers it with that error.
- **Replace.** A submitted run with the same `SameKey` as the active run (a `send_cmd` of the
  same name and hold, as a held button sends) drops what is left of the active run, which was
  answered already, and becomes the active run; its first step is due when the dropped run's
  next step was due, so the pace stays at the delay and a burst cannot happen. A held key of the
  dropped run is released first. Only an identical `send_cmd` replaces; any other command waits.
- **Holds** (D9). A held button is a run whose `StartLong` has no planned end: it is answered
  when the `StartLong` was handed over and stays active until `release`, which sends its
  `EndLong`. Unlike a planned run, a hold does not keep later commands waiting: any other command
  of the TV that arrives during a hold, from any entity, ends it first (`EndLong`, then the
  command). A hold is not bounded by the 8 s of D6; the SDK's keep-alive limit (300 ms without a
  follow-up) bounds it after the user lets go, and the SDK delivers exactly one `Release` per
  `Hold`. A held command that is not one short key press is carried out once as a planned run,
  and its `release` sends nothing.
- **End.** `connection_ended` ends the active run: nothing more is sent, nothing is kept for the
  next connection. An abandoned waiting run is removed without being sent. `release(entity)`
  while a `send_cmd` of that entity still repeats drops the rest of it (the activity screen's
  held button, with `stop_send` advertised).
- **Release.** The sequencer knows whether its active run has sent `StartLong` without the
  matching `EndLong`. M3a's executor of the `Stop` effect for the session's generation (taken
  when no Remote uses the TV, when the TV is removed, at shutdown) first asks the sequencer for
  `release()`, sends the `EndLong` on that session, waits at most 1 s, then closes the session.
  When the connection is already lost there is nothing to send to.

**What M3a gains** (files of M3a, changed after it is merged):

- `Command::Run(Run)` in `device/commands.rs` (`Command` is `#[non_exhaustive]`), with `Run`,
  `Step`, `AnswerWhen` and `SameKey`; with SDK #170 also `Command::Hold(Run)` and
  `Command::Release(EntityId)`.
- `device/sequencer.rs`, the pure sequencer, no Tokio, no SDK (the same import test as the
  machine).
- `device/task.rs`: commands go to the sequencer, its `Send` effects to the machine, its
  deadline into the task's `select!` with the machine's; the reply of a waiting run is watched
  (`oneshot::Sender::closed`) and turned into `abandoned`; the `Stop` executor releases first.
  The task still branches on nothing: it routes events and executes effects.

**Why answer at the start, and why order.** The SDK runs the commands of a device one at a time
and drops a handler after 10 s. If the handler waited for the whole run, a held button's next
`send_cmd` would queue behind it and every queued one would be carried out in full: the volume
after-run of PR 90. Answering at the start frees the device's lane at once, which lets the next
identical `send_cmd` reach the sequencer and replace. This is what the maintainers' draft of the
API asks of drivers ("acknowledge the `send_cmd` request quickly when it contains a
`repeat_count > 2`", "the repeat count should automatically be reset … if a new `send_cmd`
request for the same `command` is received", core-api `feat/remote-press-and-hold`,
`doc/entities/entity_remote.md`). Keeping every other command in order keeps activities and
macros, which send their next step when the answer arrives, from cutting a run short.

*Alternatives:*

- **The handler carries out the run** with `DeviceCommands::send` per step and sleeps. Rejected:
  a hold of more than 10 s is cut by the SDK and its end is never sent; a handler dropped
  between `StartLong` and `EndLong` leaves a key held; queued held-button commands cause the
  after-run.
- **A new command of any kind stops the run** (the Apple TV Rust rewrite). Rejected: an activity
  that sends `VOLUME_DOWN` with `repeat: 10` and then `HOME` would get one volume step.
- **`repeat: 4` read as 1** (both Apple TV integrations). Rejected: a magic number of today's
  Remote firmware, and a macro asking for four presses gets one.
- **The sequencer inside M3a's machine.** Rejected: the machine is about connections (ADR
  0003 item 1); timed key runs are another concern with their own deadline. They meet in one
  place only, the gate `Command { id }`, which stays the machine's.

### D8 `hold` is the protocol's native long press (#91), and what it does for #98

A hold is `START_LONG`, the hold time, `END_LONG` on the same session: a real long press, with
the TV's own long-press behaviour (context menus, the "hold OK" of #23), independent of the
Remote's repeat rate. It applies to commands that resolve to one short press; a profile action
(`LONG`, `DOUBLE_CLICK`, `BEGIN`, `END`) keeps its meaning, and power and Google Cast volume
cannot be held.

**#98** (seek on a Philips TV accelerates when the TV's own remote holds fast-forward): if the
TV treats `START_LONG` as a held key with key repeats, `send_cmd FAST_FORWARD` with `hold: 3000`
seeks faster as it would with the TV's remote, and so does a `FAST_FORWARD` held on the remote
screen once the press-and-hold of D9 is in. That is the TV's behaviour and is not known; it is a
device check (`tasks.md` phase 7) with a Philips TV if a community tester has one, and with the
SHIELD and Chromecast in YouTube. On the activity screen a held button still sends repeated
`send_cmd` without `press` (D9), so a held fast-forward there stays a series of short presses.
This change does not claim #98 fixed.

**The SHIELD after-run** (problem 2) is checked first with `atv-probe key --hold` (D12) against
the protocol crate, which sends `END_LONG` when asked, without a library in between. If the TV
itself keeps going after `END_LONG`, the options are an Open Question.

*Alternative:* a hold as repeated short presses at a rate. Rejected as the default: that is what
the TV's long-press behaviour cannot be reached with (#23, #91), and it is what the user can
already do with `repeat` and `delay`.

### D9 Press-and-hold on the SDK's `Hold` and `Release` (SDK #170)

**What the Remote sends** (checked in the code, comment on integration-rust-sdk#170):

- Core 0.88.2 forwards `send_cmd` with `press: true` (with `delay` and `hold` removed) and
  `stop_send` **only to a remote entity that has the `stop_send` feature**; otherwise it removes
  `press` and answers `stop_send` itself. Allowed for drivers since core 0.63.
- UI 0.89.0 adds `press: true` to the repeats of a held button on the **remote screen** and on
  held **page buttons**, not on the **activity screen**; it sends `stop_send` **without
  parameters** at every release of a held simple command.

**What the SDK will offer** (#170, proposed by the maintainers): `RemoteCommand::Hold { command }`
once per held button, the keep-alive requests answered by the SDK; `RemoteCommand::Release {
command, reason }` exactly once per `Hold`, with the reasons `Released`, `KeepAliveTimeout`
(300 ms), `RemoteGone` (WebSocket closed, standby), `Replaced` (another command on the entity),
`Shutdown`. A driver opts in per entity; the entity then advertises `stop_send`, and `stop_send`
skips the device's command queue.

**How the driver uses it:**

- The remote entity opts in. `Hold { command }` is planned like a `send_cmd` with a hold (D6):
  one short key press becomes `Command::Hold` with `StartLong`; anything else becomes a planned
  run carried out once. The handler answers when the `StartLong` was handed over (503 or 409 as
  for any command; the SDK still sends the `Release`, which then finds nothing held).
- `Release` of any reason → `Command::Release(entity)` → the sequencer sends `EndLong` (D7).
  The reason is logged at `debug`; it changes nothing in what is sent.
- The device task keeps its own guarantees: it ends a held key before it closes a session, and a
  command of the TV's other entities ends a hold first (D7). The SDK's `Replaced` covers only the
  same entity.
- The fixed `hold` of `send_cmd` (D8) stays as it is, for macros and mapped long presses.
- **The activity screen** keeps sending `send_cmd` with `repeat: 4` and no `press`. With
  `stop_send` advertised, its release reaches the SDK too; the remaining repeats of that
  `send_cmd` are the driver's, since the driver answered at the first press (D7), so the SDK must
  pass that release on (`release(entity)` in D7). Whether #170's `Release` (or another variant)
  is delivered for a `stop_send` with no `Hold` running is a question on #170. Until it is
  answered, the replacement rule of D7 bounds the after-run there (≤ 0.8 s with the 200 ms pause).
- **The 8 s bound** (D6) stays for planned runs only: it keeps a command that waits behind a run
  within the SDK's 10 s deadline. A hold does not keep commands waiting (D7) and has the SDK's
  keep-alive as its bound, so it gets no driver limit; a user may hold fast-forward for a minute.

**What ships if #170 is not available when M3d is implemented:** the entity does not advertise
`stop_send`; the core strips `press` and answers `stop_send` itself. Held buttons on every screen
arrive as the old repeat mode: repeated `send_cmd` with `repeat: 4`, handled by the replacement
rule of D7 (after-run ≤ 0.8 s); `hold` of `send_cmd` is the native long press. The requirements
of the spec that need #170 ("A held button holds the key on the TV", "A hold ends when nobody
keeps it", "A held command that is not one key is sent once", "A release stops a repeated
command"; marked in `traceability.md`) and `tasks.md` phase 6 move into a follow-up change, and
the spec delta of this change is reduced accordingly in the implementation pull request.

*Alternatives:* guess holds from the `repeat: 4` stream in the driver (PR 90, both Apple TV
integrations). Rejected: a macro step with `repeat: 4` is legitimate, and a second timer owner
next to the SDK's keep-alive. Parse `press` and `stop_send` in the driver without the SDK.
Rejected: the SDK owns the command parsing and the stop conditions; it would be a workaround.

### D10 Default button mapping

As the spec's table. Reasons for the choices that are not one to one:

- `HOME` and `DPAD_MIDDLE` long → the same command held 1 s (`UiCommand::send(..).hold(1s)`):
  Android's long-press threshold is 0.5 s; 1 s is a clear long press. This is what the profiles'
  `HOME_LONG` and `CURSOR_ENTER_LONG` (0.8 s) do, now native and available on every TV.
- `PREV`/`NEXT` short → `PREVIOUS`/`NEXT`, long → `REWIND`/`FAST_FORWARD` (one press each), as the
  media player's previous/next and the seek keys of the TV's own remote.
- `MENU` → `CONTEXT_MENU`, which each profile maps to what the device uses (PR 90, Apple TV).
- `POWER` → `toggle`, as both Apple TV integrations; `on`/`off` belong to activities.
- `VOICE` is not mapped: the voice-assistant entity (M5) takes it.
- One mapping for both Remote models: the SDK's buttons list `RED` … `BLUE` (Remote Two) and
  `STOP`, `RECORD`, `MENU` (Remote 3) side by side, and the API has no per-model mapping. That the
  Remote ignores a button it does not have is a device check on both models (`tasks.md` phase 7).

The Remote applies the mapping and the pages once, when the user configures the entity, and the
user changes them in the Remote's editor afterwards; a later change of the driver's defaults
does not reach configured entities, a change of the simple commands does (core-api
`entity_remote.md`). The defaults are therefore chosen to be safe rather than complete.

### D11 Default pages, without words

The API takes one text per page name and item (`entity/ui.rs:250`), not a text per language, and
`driver-runtime` asks for texts in every language. The pages therefore carry no words:

- Page `android_tv`, name `Android TV` (a product name, the same in every language), grid 4 × 6:
  icon buttons for the commands without a physical button: `SETTINGS`, `SEARCH`, `INFO`,
  `GUIDE`, `SUBTITLE`, `AUDIO_TRACK`, `LIVE`, `MY_RECORDINGS`. The icon names are taken from the
  Remote's icon set when the page is built; `SETTINGS`, `SEARCH` and `INFO` must have one (the
  spec names them), any other command without a fitting icon is left off the page and stays a
  simple command. No power switch item: the `POWER` button toggles, and the item needs firmware
  2.15.0. Checked on a Remote (`tasks.md` 6.3).
- Page `numbers`, name `123`, grid 3 × 4: text items `1` … `9`, `0` with `DIGIT_1` … `DIGIT_0`,
  laid out as a phone keypad. Text items, not the `numpad` item: which commands the numpad sends
  to a remote entity is not documented.

A unit test builds the entity for every shipped profile and checks that the SDK accepts it
(`ui::check`).

*Alternatives:* English page and button names, as Apple TV. Rejected: against `driver-runtime`,
and the API cannot carry translations; whether it should is a question to the maintainers. No
pages: the Remote then builds pages from the simple-command names it knows. Possible, but it
would not lay out the digits or the functions without a physical button.

### D12 `atv-probe key --hold <ms>`

`atv-probe key <host> <key> --hold <ms>` (1 to 10 000) sends `START_LONG`, waits, sends
`END_LONG`, and prints the two times. `--long` stays as `--hold 800`. The probe's version goes to
0.4.0 with a `CHANGELOG` entry in its crate. Community testers with a Philips or Sony TV can then
answer #98 and the after-run question without the driver (PLAN Q9b).

### D13 Where the code goes

- `crates/intg-androidtv/src/device/sequencer.rs` (new), `device/commands.rs` and
  `device/task.rs` (M3a's, extended) — D7.
- `crates/intg-androidtv/src/entities/remote/` (new, next to M3c's media-player module):
  `mod.rs` (definition, handler, hooks), `plan.rs` (D6), `ui.rs` (D10, D11), `state.rs` (D3, if
  not in M3c's reducer).
- `crates/atv-probe/src/main.rs`, `src/commands.rs` — D12.
- The catalog key for "Remote" in the driver's catalog (M4's), or in `src/` texts until it exists.

### D14 Logging

`debug`: a planned run (command name, repeat, delay, hold, number of presses), a replacement, a
release at stop. `info`: a run refused by a bound, with the bound. `warn`: a run ended by a
failure after its answer (the press that failed and how many were not sent). Command names come
from the Remote and are logged through the SDK's text escaping; nothing secret is involved.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Names in a sequence | 50 | 400, nothing sent |
| Key presses per command | 100 (the SDK's repeat limit) | 400, nothing sent |
| Waits per command (holds and pauses) | 8 s | 400, nothing sent |
| Default pause | 200 ms | — |
| `hold` of `send_cmd` | at most 8 s by the bound above; the SDK cuts at 10 s first | 400 |
| A held button (#170) | no driver limit; the SDK's keep-alive ends it 300 ms after the last follow-up | `Release { KeepAliveTimeout }` → `END_LONG` |
| Active runs per TV | 1 | — |
| Waiting runs per TV | 8 (M3a's queue) | 503 `Busy` |
| Release at stop | 1 s for the `END_LONG` write | the session is closed anyway |
| From the SDK | command timeout 10 s from arrival; 32 waiting per device; repeat ≤ 100; delay, hold ≤ 10 s | 408; 503; clamped |

### What the SDK does not provide

- **Press-and-hold** (`press: true`, `stop_send`): the core and the UI already send it to an
  entity with the `stop_send` feature (D9), but the SDK at `b4295f0` answers `stop_send` with 501
  and drops `press`. Resolved by integration-rust-sdk#170 (`Hold`, `Release`, opt-in per
  entity, stop conditions in the SDK); M3d depends on it for the hold requirements (D9 says what
  ships without it). Open on #170: a `stop_send` while no `Hold` runs must reach the driver,
  because the remaining repeats of an answered `send_cmd` are the driver's (D7, D9).
- **Texts per language for page names and items**: the API has one text (D11). Question to the
  maintainers whether the API should take language texts there; until then the pages have no
  words.
- **A result after the answer**: a failure after the first press cannot be reported to the
  Remote; it is logged (D14). The API draft accepts this for long commands.
- Everything else is there: the entity kind, typed commands, the checks of mapping and pages, the
  per-device lane and the Remote simulator.

## Risks / Trade-offs

Failure Mode Analysis (the TV connection, standby, task lifecycle and shutdown are touched):

- [A held key is never released because the handler was dropped (SDK 408) or a run was cut] →
  The release belongs to the sequencer and the task, never to a handler (D7); a property test:
  after any sequence of events, a `StartLong` is followed by its `EndLong` or by the end of its
  connection.
- [The Remote enters standby or disconnects during a hold] → The machine stops the session; the
  `Stop` executor sends `END_LONG` first, within 1 s (D7).
- [The TV is removed or the driver stops during a hold] → The same `Stop` path; the registry's 2 s
  shutdown bound covers the 1 s release.
- [The release of a held button is lost (UI, network)] → The SDK's keep-alive limit sends
  `Release { KeepAliveTimeout }` 300 ms after the last follow-up (#170); the device task's
  release at stop covers the rest.
- [A `Release` arrives before the `StartLong` was handed over, or for a hold that failed] → The
  sequencer ends the hold run where it is: a `StartLong` not yet sent is dropped, one in flight
  is followed by its `EndLong`; with nothing held, nothing is sent.
- [Another entity's command during a hold] → The hold is ended first (D7); the media player never
  waits behind a held button.
- [#170 is not done when M3d is implemented] → The old repeat mode with the replacement rule
  ships; the hold requirements move to a follow-up change (D9).
- [The connection is lost during a hold] → Nothing can be sent; what the TV does with a long
  press whose session ended is a device check (`tasks.md` phase 7). Nothing is replayed after the reconnect.
- [The device task panics during a run] → M3a restarts it (3 per 10 min); the session closes with
  the task, as a lost connection.
- [A sequence during a reconnect] → The first press is answered 503 by the machine's gate; a run
  in progress ends at `connection_ended`; nothing is sent after the reconnect (spec).
- [A repeat storm: a held button floods identical `send_cmd`] → Each replaces the active run at
  its pace (D7); the SDK's lane is freed at the first press of each; at most 8 wait in the task
  and 32 in the SDK.
- [A flood of different commands] → In order; the ninth waiting is 503; a waiting command whose
  handler the SDK dropped is not sent (`abandoned`).
- [A long run delays the media player's commands] → At most 8 s by the bound; within the SDK's
  10 s deadline of the waiting command. A command that also waited behind another one can still
  reach 408 and is then not sent.
- [The SHIELD keeps going after `END_LONG` (PR 90)] → Checked with `atv-probe` (D12) and on the
  driver (`tasks.md` phase 7); options in Open Questions.
- [A button or page refers to a command the entity does not have] → The SDK refuses the entity;
  a unit test builds it for every shipped profile.
- [The Remote rejects a mapping of a button it lacks] → Device check on Remote Two and Remote 3.
- Trade-off: "ok" means the first press was handed over, not the whole command (spec); later
  failures are logged only.
- Trade-off: two identical `send_cmd` steps of one macro, sent back to back, replace each other
  (D7); a macro that needs both uses one command with a larger `repeat`.
- Trade-off: every command of the TV now passes the sequencer; a media-player command can wait up
  to 8 s behind a remote run.

## Migration Plan

Nothing stored changes (D2). Rollback is reverting the pull request: the remote entity becomes
unavailable on Remotes that configured it; the media-player entity is unaffected.

Order: M3a merged (the device task); phase 1 (`atv-probe`) can start at once, the sequencer
(phases 2–3) after M3a, the planner and the entity (phases 4–5) after M3c's resolution exists,
press-and-hold (phase 6) after SDK #170 is released and the SDK pin is bumped. M4 is not needed; the entity's name is English only until M4's catalog exists.

**Verification target:**

- **Unit tests** of the planner (D6): the resolution order with a Chromecast profile; holds;
  default and explicit delays; each bound at its value and one over; an unknown name in a
  sequence. Of the definition: simple commands per shipped profile; mapping and pages accepted by
  the SDK for every shipped profile.
- **Unit and property tests** of the sequencer (D7) with tables of events and times: order;
  answer at the start and at the end; replacement keeps the pace; release before stop; nothing
  after `connection_ended`; abandoned runs not sent; the queue bound. Properties: never two steps
  in flight; a `StartLong` is always followed by its `EndLong` or a connection end; no `Send`
  after `connection_ended` for that run; no key of a planned run held longer than 8 s plus one
  tick; every hold ended by its `release`, by another command or by a connection end; another
  command during a hold is sent only after the hold's `EndLong`.
- **The device task with the scripted network of M3a and paused time:** the steps reach the
  session at the planned times; a media-player key waits for a remote run and ends a held button;
  standby during a hold sends `END_LONG` before the close.
- **The simulated TV** (`fake-tv`): the directions and their order on the wire for a hold, a
  repeated hold and a release at stop.
- **The Remote simulator:** the entity in `available_entities` with its options; `send_cmd` and
  `send_cmd_sequence` results 200, 400, 409, 503; the state follows the media-player entity.
  With #170: `send_cmd` with `press: true` and its keep-alives give one `START_LONG`; `stop_send`
  without parameters, 300 ms of silence, a disconnect of the simulator and `enter_standby` each
  give one `END_LONG`; `stop_send` with nothing held is 200. Without #170: `stop_send` is 501.
- **Device checks** (`tasks.md` phase 7): NVIDIA SHIELD, onn, Chromecast with Google TV; a Philips
  TV only through a community tester. Listed there, not claimed here.

## Open Questions

- **If the SHIELD (or another TV) keeps running after `END_LONG`** (D8): keep the native long
  press and document it per device, or add a profile member that sends holds of chosen keys (the
  volume keys) as repeated short presses. The second is a spec delta of `command-mapping` in a
  follow-up change; nothing in this change depends on the answer.
- **SDK #170** (D9): when it is released, and whether a `stop_send` with no `Hold` running is
  passed to the driver. The first decides which of the two paths of D9 ships with M3d; the
  second only whether the activity screen's after-run is cut at the release or bounded by the
  replacement rule.
- **Page texts per language** (D11): only matters if the maintainers want words on the pages.
