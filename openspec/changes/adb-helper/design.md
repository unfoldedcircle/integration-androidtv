# Design

## Context

See proposal.md for why. Constraints:
- ADR 0003: the owner of a TV's connections decides everything that is policy; protocol clients
  never reconnect, retry or restart.
- ADR 0005: a protocol crate is the wire only, with a core without I/O, stated bounds, typed
  errors and no secrets in the log.
- ADR 0011: ADB is an optional further connection. What the driver runs on a TV is fixed and
  read-only, apart from what the user asks for (item 5).
- ADR 0012 (new with this change): a helper program runs on the TV; what it may do, and how it is
  built, committed and verified.

**Decisions of the maintainers.**
- 2026-12-20: a full helper in Java (a dex started with `app_process`), media sessions included,
  with commands of the shell as the fallback. The dex is committed with its source and CI builds
  it again.
- 2026-12-21: ADB is a much requested function. This change delivers everything `adb-features`
  needs from `adb-client`, checkable on TVs with `atv-probe`.

**Sources of the facts.**
- **Reports**: the `atv-probe adb report` folders of five devices. From #292 (2026-12-21): a Sony
  BRAVIA XR-77A80J (Android 12), a Philips 48OLED806 (Android 11), two Hisense U7 Google TVs
  (Android 14). From the maintainers: a SHIELD TV (Android 11), an onn 4K Pro (Android 14). They
  are not committed: they hold titles, app lists and labels of users.
- **AOSP**: the Android Open Source Project, read on the tags `android-11.0.0_r1`,
  `android-12.0.0_r1` and `android-14.0.0_r1` (Apache-2.0): the manifest of the shell package
  (`packages/Shell/AndroidManifest.xml`), `MediaSessionService`, `MediaSessionRecord`,
  `MediaController`, `TvInputInfo`, `TvInputHardwareInfo`, `TvContract`,
  `ActivityTaskManagerService`, `DexPathList` of libcore, `dalvik_system_DexFile.cc` of ART, and
  `daemon/shell_service.cpp` of ADB. No code is copied.
- **Reference programs**, read only: the server of scrcpy (Apache-2.0; `FakeContext.java`,
  `Workarounds.java`), and Android's `media` command up to version 10, which is started the same
  way as the helper (a shell script that sets `CLASSPATH` and runs `app_process`).
- **A trial of the build** (2026-12-21, not committed): a class that extends a hand-written stub
  of `MediaController.Callback`, compiled with `javac --release 8` and converted with `d8` of
  `r8` 9.6.3, without the Android SDK. The dex is byte-identical with Temurin 17.0.18, 17.0.21.1
  and 26, and across runs.

This design was written before the helper ran on a TV: what it states about what the helper can do
there is from AOSP. Since 2026-12-22 the helper has run on two streaming boxes, a SHIELD TV
(Android 11) and an onn 4K Pro (Android 14), with every capability; the results are with the device
checks of tasks group 8. It also runs on three TV sets of testers (#292): a Philips 48OLED806
(Android 11), a Sony XR-77A80J (Android 12) and a Hisense U7 (Android 14).

### Current State Analysis

Measured against `rust` at `83f8963` (#291).

**What `adb-client` has.** Commands and files, and no knowledge of what a command prints
(`crates/adb-client/src/lib.rs:20-21`):

| Area | Where | Use here |
|---|---|---|
| A short command with output, exit code, limits | `crates/adb-client/src/client.rs:221` (`Requests::shell`), `crates/adb-client/src/core/command.rs:29`, `:35` (256 KiB, 10 s) | Every shell query and switch is one such command (D2, D7) |
| A long-running command, read and written as it runs | `crates/adb-client/src/client.rs:249` (`Requests::start`), `crates/adb-client/src/client/stream.rs:251` (`CommandStream`), `:293` (`recv`), `:196` (`write`), `:215` (`close_input`) | The helper's stream (D15) |
| A file of at most 1 MiB, moved into place when complete | `crates/adb-client/src/client.rs:307` (`write_file`), `crates/adb-client/src/core/file.rs:25` (`FILE_MAX`), `:41` (`check_path`), `:58` (`command_line`) | Installing the dex (D15) |
| Quoting one argument for the TV's shell | `crates/adb-client/src/core/shell.rs:242` (`quote`) | Identifiers in command lines (D7) |
| A cloneable handle for requests | `crates/adb-client/src/client.rs:182` (`Requests`) | What the new functions take |
| The check that the core does no I/O | `crates/adb-client/tests/core_has_no_io.rs:92-100`, every file under `src/core` | Covers the new parsers and the helper's protocol without a change |
| Base64, written by hand, encoding only | `crates/adb-client/src/key/public_form.rs:138` | The pattern; the helper's images need a decoder (D10) |
| Scripted commands of the simulated device | `crates/fake-tv/src/adb/command.rs:15` (`Script`), `crates/fake-tv/src/adb.rs:463` (`set_command`), `:498` (`file`) | The simulated helper is a further script (D18) |
| The probe's `adb` commands and the list of `report` | `crates/atv-probe/src/adb.rs:48` (`REPORT`), `:93` (`Command`) | New commands next to them (D19) |
| A check in CI that generated files are current | `.github/workflows/ci.yml:66-69` (`protogen`) | The pattern of the dex check (D14) |

**What does not exist.** No Java, no `tools/adb-helper`, no JDK in CI. No crate of the workspace
parses the output of an Android command. The driver (`crates/intg-androidtv`) does not depend on
`adb-client` and is not changed here.

**What the reports show**, by device:

| | SHIELD TV | Philips 48OLED806 | Sony XR-77A80J | onn 4K Pro | Hisense U7 |
|---|---|---|---|---|---|
| Android (SDK) | 11 (30) | 11 (30) | 12 (31) | 14 (34) | 14 (34) |
| `shell_v2` | yes | yes | yes | yes | yes |
| `app_process` | 32-bit only | 32-bit only | 32-bit only | 32-bit only | 32-bit only |
| Shell user, `/data/local/tmp` | 2000, writable | 2000, writable | 2000, writable | 2000, writable | 2000, writable |
| App in front | `mResumedActivity:` | `mResumedActivity:` | `mResumedActivity:` | `topResumedActivity=` | `topResumedActivity=` |
| Playback state | `state=3` | `state=3` | `state=3` | `state=PLAYING(3)` | `state=PLAYING(3)` |
| `Display Power` | `state=ON` | `state=ON` | an object | an object | an object |
| Hardware devices of inputs | none | 10 (4 HDMI) | 7 (4 HDMI) | none | 7 (3 HDMI) |
| `cmd media_session list-sessions` | works | works | works | works | works |

- The line `ResumedActivity: ActivityRecord{…}` and the line `mWakefulness=…` are in all five.
- All twelve commands of `report` ended with exit code 0 on the three community TVs, in 23 to
  263 ms each.
- The Sony report "home" was taken with the TV's own input app in front; it equals the report
  "hdmi". The three Philips reports were taken with the same app in front; none shows an input.
  The Hisense tester removed the lists of apps and replaced some package names.
- The findings per query are in D3 to D6, with the device each was seen on.

**The SDK.** Not used by the crate, and nothing is needed from it.

## Goals / Non-Goals

**Goals:**
- Queries of the shell that work on every TV with ADB, tested with the print forms of all five
  devices.
- A helper for what the shell cannot give: names and images of apps, labels of inputs, the full
  media information, and changes without asking again.
- A caller that can use either source for the same function, and knows from the helper's greeting
  which one to use.
- A dex that anyone can build again, byte for byte, without the Android SDK.
- Facts from TVs with `atv-probe` before `adb-features` depends on them (tasks group 8).

**Non-Goals:**
- Anything in the driver: which media session is shown, how often the shell is asked, when the
  helper is started again, sources, setup (`adb-features`; notes at the end).
- Any change on the TV by the helper (D20).
- Android versions below 11 as a promise (D8).

## Decisions

### D1 Three modules in `adb-client`, and the helper's source in `tools/adb-helper`

| Part | Without I/O (`src/core/…`) | With the client (`src/…`) |
|---|---|---|
| Shared types | `core/model.rs`: `Component`, `Wakefulness`, `PlaybackState`, `Position`, `InputKind`, `InputState` | re-exported from the crate root |
| Shell queries | `core/query/`: the command texts and the parsers `foreground`, `media`, `inputs`, `apps` | `query.rs`: one function per query on `Requests` |
| Switching | `core/launch.rs`: the command lines and how their answer is read; `core/input_method.rs`: the ways to show an input and their order per TV | `launch.rs`: `show_input`, `show_input_by`, `open_app` |
| Helper | `core/helper/`: `line` (lines, fields, Base64), `message` (requests, answers, events), `machine` (greeting, requests in flight, limits, liveness), `install` (path, check and start command lines) | `helper.rs`: `Helper::start`, the requests, the events, `remove` |

- The parts under `src/core` are functions of their inputs: text or bytes and the time go in,
  values, lines to write and results come out. `tests/core_has_no_io.rs` checks them as it checks
  the rest of the core.
- The parts with the client are thin: they run a command or own the helper's stream and execute
  what the core decides. They take a `Requests` handle, so the owner of the connection keeps the
  `Client`.
- Both sources return the shared types, so a caller handles a foreground app from the shell and
  one from the helper the same way.
- `tools/adb-helper/` holds the Java source, the stubs and the build script. The built dex is
  `crates/adb-client/assets/adb-helper.dex`, inside the crate that embeds it.

*Alternatives.*
- **A crate of its own for the queries and the helper.** Rejected: they are functions on the
  client's handle and share its errors and bounds; `atv-probe` and the driver need them together.
- **The parsers in the driver.** Rejected: `atv-probe` must run the same code on TVs before the
  driver exists.

### D2 Shell queries: one fixed command, one parser

| Query | Command | Output limit |
|---|---|---|
| `foreground` | `dumpsys activity activities \| grep -E 'mResumedActivity\|topResumedActivity\|ResumedActivity'; dumpsys power \| grep mWakefulness=` | 16 KiB |
| `media` | `echo "uptime $(cat /proc/uptime)"; dumpsys media_session` | 256 KiB |
| `inputs` | `dumpsys tv_input` | 256 KiB |
| `apps` | `cmd package query-activities --brief -a android.intent.action.MAIN -c android.intent.category.LEANBACK_LAUNCHER` | 256 KiB |
| `product` | `echo "manufacturer $(getprop ro.product.manufacturer)"; echo "model $(getprop ro.product.model)"` | 256 KiB |

- The commands are constants. Nothing of a caller or a user is put into them. They only read.
- Each has 10 s (the crate's default). The largest output seen is 19 KiB (`dumpsys tv_input` on
  the Philips TV).
- The parsers take the output as text, decoded leniently: a byte that is not UTF-8 becomes the
  replacement character. Line ends `\n` and `\r\n` are both read, so the queries work on a TV
  without `shell_v2` too.
- A parser reads lines it knows and skips all others. It never fails on a line; a value it cannot
  read leaves that value unknown. It never panics, whatever the input (a property test).
- What a parser keeps is bounded (Bounds): the number of entries, the length of a text, the
  length of an identifier. An entry over the limit is dropped and the result says `truncated`.
- The exit code is not used: a `grep` without a match exits with 1, and the last command decides
  the code of a list.

A query ends with one of:

| Result | When | A caller |
|---|---|---|
| the value | the output had lines the parser knows | uses it; "nothing in front", "no session" and "no input shown" are values |
| unrecognised | no line the parser knows: another print form, or the TV has no such service | stops asking this query on this connection and logs it once |
| cut | the output reached its limit | treats it as a failed query |
| the client's error | no answer in time, busy, the connection ended | as the crate documents |

*Alternatives.*
- **`cmd media_session list-sessions`** for the sessions. Rejected: it lists tag and package only.
- **`dumpsys window` for the app in front.** Not needed: `mCurrentFocus` names a window, which can
  be a dialog or the TV's menu; the resumed activity is the app. Kept in `report`.
- **One command for everything.** Rejected: 20 KiB and four services every time one value is
  wanted.

### D3 The app in front, and the wakefulness

- The activity is read from an `ActivityRecord{<hash> u<user> <package>/<activity> t<task>}`: the
  first word with a `/` after the user. An activity that starts with `.` is completed with the
  package.
- Which line: the first `ResumedActivity:` (in all five devices), else the first
  `topResumedActivity=` (Android 14), else the first `mResumedActivity:` (Android 11, 12). The
  lines are indented differently on the same device (4 and 6 spaces on the Hisense), so they are
  trimmed.
- The wakefulness is the word after `mWakefulness=`: `Awake`, `Dreaming` (the screensaver),
  `Dozing`, `Asleep`. Another word is kept as unknown. `Display Power` is not read: it prints
  `state=ON` on Android 11 only.
- The result holds both: the activity, or none, and the wakefulness, or unknown. It is
  "unrecognised" only when neither line was found.
- **The app is reported as it is printed, also when the TV is not awake.** A tester saw the last
  app still named as resumed in standby, with no focused window. A caller shows an app only
  while the wakefulness is `Awake` or `Dreaming` (`Wakefulness::in_use`). Device check 8.2.

### D4 Media sessions

`dumpsys media_session` prints the same structure on Android 11, 12 and 14:

- `Media button session is <package>/<tag> (userId=<n>)`, or `… is null`: the session the system
  sends media keys to.
- `Sessions Stack - have <n> sessions:`, then per session a heading
  `<tag> <package>/<tag> (userId=<n>)` and its fields, indented further.

Per session the parser keeps:

| Value | From | Notes |
|---|---|---|
| package | `package=` | |
| active | `active=true\|false` | inactive sessions are listed (a streaming app that is closed, Bluetooth) |
| state | `state=PlaybackState {state=<n>` or `{state=<NAME>(<n>)` | the number; `state=null` is "no state" |
| position | `position=<ms>`, `updated=<ms>`, `speed=<f>` of the same line | see below |
| title, subtitle | `metadata: size=<n>, description=<title>, <subtitle>, <description>` | `metadata: null` and the word `null` are "none" |
| button | its heading ends with the text of the "Media button session" line | |

- **The fields of the state are read in their order, up to `actions=`.** After it the line holds
  free text: `custom actions=[…]` with names an app chose, commas and brackets included (seen on
  the Hisense), and `error=<text>`.
- **Where the description is cut is a guess.** The TV joins title, subtitle and description with
  `, ` and does not escape them. A text that ends with its line is cut at its last two `, `: the
  description is short or `null` then, and a title may hold a `, `. A text that goes on in the
  next line is a long description with separators of its own, and is cut at its first two `, `
  (SHIELD report, review of 2026-12-22). A title or a subtitle with a `, ` can be read wrong
  either way. The helper gives the exact fields.
- **The lines of a description are skipped first of all**, from the `metadata:` line to the line
  that starts with `queueTitle=`, which Android prints after it: a line of an app's text that
  looks like a field, like the heading of a session or like the line of the media keys is not
  read. What still gets through: a description with a line of its own that starts with
  `queueTitle=` ends there for the parser, and what follows of it is read as lines of the TV. An
  app can so set a field Android prints after the description, of its own session only; the
  shell's output does not allow to tell the two apart.
- **A position is unknown** when it is negative (`-1` is Android's "unknown") or over 24 hours. A
  live TV app on the Philips TV reported the time of day in milliseconds since 1970 as its
  position.
- **The age of a position.** `updated` is the TV's time since its start when the app last set the
  position. A playing session's position is `position + (clock − updated) × speed`. The query
  therefore prints the TV's clock first, from `/proc/uptime`, which counts the same time (it
  includes sleep). Without that line the result has no clock, and a caller shows the position as
  the app set it. Device check 8.3.
- The sessions are returned in the TV's order, at most 16.
- The parser does not choose a session: which one is "the media of the TV" is the caller's rule
  (notes at the end). What the reports show for that rule:
  - The first session is often not the one that plays; the button session is.
  - A playing video had `description=null, null, null` on the Sony TV (`metadata: size=4`): the
    shell gives no title there at all.
  - The TV's own input app holds a session while an input is shown: on the Sony TV with
    `state=3`, position `-1` and the input's label as title; on the Hisense TVs `PLAYING(3)`
    without metadata, also with nothing plugged in.

### D5 Inputs, and the input being shown

`dumpsys tv_input` has the same sections on the Sony, Philips and Hisense TVs:

| Section | Line | Gives |
|---|---|---|
| `inputMap: inputId -> TvInputState` | `<id>: info: TvInputInfo{id=<id>, pkg=<package>, service=<class>}; state: <n>` | every input, its package and state |
| `mHardwareList:` | `TvInputHardwareInfo {id=<n>, type=<t>, …, hdmi_port=<p>, …}` | the kind of a hardware device and its HDMI port |
| `mHardwareInputIdMap: deviceId -> inputId` | `<n>: <id>` | which input belongs to a hardware device |
| `mHdmiDeviceList:` | `CEC: logical_address: … display_name: <name> power_status: … physical_address: 0x<pppp> port_id: <p>` | a device connected by HDMI-CEC |
| `mHdmiInputIdMap: id -> inputId` | `<n>: <id>` | the inputs that stand for a CEC device |
| `sessionStateMap: …` | `<token>: …`, then `inputId: <id>` | the inputs in use |
| `mainSessionToken: <token>` or `null` | | the session the TV shows |

- **An input's hardware device** is the one `mHardwareInputIdMap` names for it, else the number
  after `/HW` at the end of its identifier. Android builds a hardware input's identifier as
  `<component>/HW<device id>` (AOSP `TvInputInfo`), and the Sony TV has five tuner inputs of which
  four end in `/HW0`, while the map names one input per device.
- **The kind** is the hardware device's `type`: 2 tuner, 3 composite, 4 S-Video, 5 SCART,
  6 component, 7 VGA, 8 DVI, 9 HDMI, 10 DisplayPort, 1 other hardware (AOSP
  `TvInputHardwareInfo`). An HDMI input has its `hdmi_port`. An input without a hardware device is
  an app's input (a preview or channel service); a SHIELD and an onn have only those.
- **The hardware list can hold every device twice** (Sony: 0 to 6 and 7 to 13; Philips: 0 to 9
  and 10 to 19). Only the device an input names is used, so the copies do no harm.
- **A CEC device's input** ends in `/HDMI<pppp><ll>`: the physical address and the logical
  address in hexadecimal (AOSP `TvInputInfo`). It is listed with the kind "HDMI device", the port
  from the first digit of its address and the device's name.
- **The name of a connected device** on an HDMI input is the `display_name` of the CEC device
  with the same `port_id`; with several, the one whose address is `<port>000`.
- **The state** is the number as Android defines it: 0 connected, 1 connected and in standby,
  2 disconnected. The TVs use it differently for a port with nothing plugged in: 2 on the Sony
  TV, 1 on the Hisense and Philips TVs. Only 0 says that something is there.
- **The input being shown** is the `inputId` of the session whose token is `mainSessionToken`.
  Seen on the Sony TV (HDMI 3) and the Hisense TVs (HDMI 2); with an app in front there was no
  session and the token was `null`. Since 2026-12-22 also seen on the Philips TV (HDMI 4). Device
  check 8.4.
- **The app in front does not tell the input**: it is the TV's input app for every input
  (`com.sony.dtv.tvx`, `com.vt.tv.tvcenter`).
- **A TV can name the input of a CEC device instead of that of its port** as the one being shown
  (#292, 2026-12-22: `…/HDMI200004` for `…/HW3` on a Hisense, `…/HDMI34000B` for `…/HW4` on the
  Sony TV). `Inputs::shows(id)` tells whether the TV shows an input and takes either for the other;
  `Inputs::port_input(id)` gives the input of the port. They go by the HDMI port, and by the input
  service if two inputs have the same port. The port of a device that is missing in the list is
  read from its identifier. Two devices at one port, behind a receiver, stay two inputs.
- **Labels are not in this output.** The helper gives them (D8).
- At most 64 inputs are kept.

### D6 The launcher's apps

The output is `<n> activities found:`, then per activity `Activity #<i>:`, a line that starts
with `priority=`, and `<package>/<activity>`. The parser takes every line that is one word with a
`/` and without `=`, completes an activity that starts with `.`, and keeps at most 512. Seen on
the SHIELD, the Sony and Philips TVs and the onn. It gives no names: the helper does.

### D7 Showing an input and opening an app

Two typed functions build a command line, run it as a short command of 10 s, and read the answer.

**An input.**

`am start -a android.intent.action.VIEW -d content://android.media.tv/passthrough/<id>`

- `<id>` is the input's identifier with every byte other than letters, digits, `-`, `.`, `_` and
  `~` written as `%XX`, so `/` is `%2F`. It is the address Android's own
  `TvContract.buildChannelUriForPassthroughInput` builds.
- The identifier must be 1 to 255 bytes of printable ASCII, or the request is refused locally.
  The encoded address is quoted with `quote` as well.
- It works on the two Hisense TVs, from every starting point, and does not switch the Philips TV.

**An input on Philips and Sony TVs** (2026-12-22, from the reports under device check 8.5). The
method is a value, `InputMethod`, open for more (`#[non_exhaustive]`):

| Method | Command | Known |
|---|---|---|
| `Passthrough` | the one above | works on two Hisense TVs and the Sony XR-77A80J; not on a Philips 48OLED806 |
| `TvApp(Philips)` | the same and `-n org.droidtv.playtv/.PlayTvActivity -f 0x10000000` | works on the 48OLED806, HDMI 1 to 4 |
| `TvApp(Sony)` | the same and `-n com.sony.dtv.tvx/.MainActivity -f 0x10000000` | works on the XR-77A80J, also from the home screen and from YouTube |
| `Key(HDMI 1 to 4)` | `input keyevent KEYCODE_TV_INPUT_HDMI_<port>` | HDMI 1 to 3 work on the XR-77A80J; nothing happens on the 48OLED806 and a Hisense U7 |

`input_methods(product, port)` gives the methods of a TV in their order, and `show_input_by` tries
them:

| TV | Order |
|---|---|
| Philips | TV app, address |
| Sony | TV app, key for HDMI 1 to 4, address |
| every other | address, as before |

- **How a TV is recognised**: by what it says about itself, as whole words in any case. Philips:
  the manufacturer `TPV`, `TP Vision` or `Philips`, or `Philips` in the model. Sony: the
  manufacturer `Sony`, or `BRAVIA` in the model. The manufacturer decides before the model. Either
  is enough, because a caller may have only one: the connection of ADB tells the model alone. The
  query `product` asks for both.
- **Not by the identifiers of the inputs.** Those of the Philips TV are of the chip's maker
  (`com.mediatek.tvinput`, `com.mediatek.tis` on models of 2023), and other TVs have the same: some
  answer that the activity of Philips does not exist, some need the address alone (#49).
- **The next method only after the answer that nothing was started**: a line that starts with
  `Error:`, or the exit code of a command that failed (1 to 127, and 255, which an exception gives:
  an activity ADB may not start). Not after no answer, a lost connection or a command that was
  killed: the TV may have shown the input, and a second start could show something else.
- **A key ends the list.** `input keyevent` succeeds whether or not the TV does something with the
  key. The methods after it are what the probe names for a person to try.
- **On a Sony TV the TV app comes before the key** (2026-12-23; the key was first before): the TV
  answers when it does not have the app, and then still gets the key. The other way round, a TV that
  ignores the key would get nothing more. The tester of #292 saw the app switch from the home screen
  and from YouTube, too.
- A TV of TPV with another brand costs one start that fails, then gets the address.
- **The key of an HDMI port is the only key sent over ADB** (ADR 0011 item 1). There is no
  function that takes the name of a key.
- What it does not see: a TV that takes a command and shows something else. `Inputs::shows` (D5)
  tells that afterwards on a TV that tells its input; a caller decides what to do.

**An app.**

| Known | Command |
|---|---|
| package and activity | `am start -n <package>/<activity> -a android.intent.action.MAIN -c <category>` |
| package | first the query of D6 for `<category>`, then as above with the package's first activity in the TV's order |

- The category is `android.intent.category.LEANBACK_LAUNCHER`, or `…LAUNCHER` when the caller
  asks for it (an app without a TV activity).
- A package is 1 to 255 characters of letters, digits, `.` and `_`; an activity may also hold
  `$`. Anything else is refused locally. Both are quoted with `quote` as well.
- **`am start` with a package alone (`-p`) does not work**, which was the first design. Android
  resolves such a start with `MATCH_DEFAULT_ONLY` (`ActivityTaskSupervisor.resolveIntent`, read for
  Android 14): only an activity that also declares the category `DEFAULT` is found, and one for a
  launcher need not. On the onn 4K Pro (Android 14) it could start neither Kodi nor Disney+
  ("unable to resolve Intent"); Kodi opened by its activity, given or asked for. A start by the
  activity does not resolve anything.
- A package without an activity for the category is `NoActivity`, and nothing is started.
- Checked on the onn and on a SHIELD TV (Android 11): device check 8.6.

**The answer.** `am start` prints `Starting: Intent { … }`, and a line that starts with `Error:`
when it could not start anything. The result is "started" when the exit code is 0 and no line of
the output or the error text starts with `Error:`; else "not started" with the exit code. On a TV
without `shell_v2` there is no exit code and only the `Error:` line decides. A warning line
(`Warning: Activity not started, its current task has been brought to the front`) is a success.

*Alternatives.*
- **`monkey -p <package> -c … 1`.** Rejected: it starts a test tool that injects an event, and it
  takes longer.
- **`input keyevent KEYCODE_TV_INPUT_HDMI_1` on every TV.** Rejected: over ADB it is known to work
  on one Sony TV only, and no TV says that it ignored a key. On a Sony TV it follows the TV app.
  That a TV ignores the same key of the Android TV Remote protocol says nothing about ADB: users of
  several TVs reported that it fails there (#49, and earlier reports to the maintainer). Over ADB,
  too, a Philips 48OLED806 and a Hisense U7 ignore it (#292, version 0.10.1).
- **Every method on every TV until the input is shown.** Rejected: it needs the question what the
  TV shows after each, which some TVs do not answer, and a start that a TV takes and does wrong is
  not undone.
- **Switching through the helper** (`TvView.tune`). Rejected: the helper only reads (ADR 0012),
  and a `TvView` needs a window.

### D8 The helper program

A Java program, `com.unfoldedcircle.adbhelper.Main`, in one dex file. It is started as one
long-running command with `shell_v2`:

`CLASSPATH=<path> exec app_process / --nice-name=uc-adb-helper com.unfoldedcircle.adbhelper.Main`

- `exec` makes `app_process` the process the ADB daemon started, so the daemon's signal at the
  end of the stream reaches it (below).
- It has no native library: the same dex runs under a 32-bit and a 64-bit `app_process`. All five
  devices have only the 32-bit one.
- Android's own `media` command was such a program up to Android 10. Since Android 14, ART names
  the case: a writable dex file is refused for apps, and the shell user is exempt, "directly
  calling dalvikvm/app_process in ADB shell to run JARs with CLI is allowed"
  (`dalvik_system_DexFile.cc`). The file is installed read-only all the same (D15).

**How it reaches Android's services.** It runs as uid 2000 (`shell`), outside an app. As scrcpy's
server does:
- it prepares the main looper and creates an `ActivityThread` through its private constructor,
  sets it as the current one, marks it as a system thread, and takes its system context
  (hidden API, by reflection, in one class);
- it wraps that context in its own `ContextWrapper` that reports the package `com.android.shell`,
  the package of uid 2000, for the calls that check the package against the caller.

A process that is not an app is not under Android's restriction of hidden API; scrcpy's server
relies on the same.

**What it may do** (ADR 0012): it reads and reports. It opens no network socket, creates and
writes no file, changes no setting, sends no key and no command to an app, starts no activity, and
asks for no permission. It uses the rights the shell user has on that TV and never tries to get
more. Switching an input and opening an app are commands of the shell (D7), not the helper's.

**How it ends.** Nothing of it stays on the TV but its file:
- its standard input ends, or a write to its standard output fails: it exits;
- the ADB daemon sends `SIGHUP` to the process of a command whose stream closed, and closes its
  pipes (AOSP `shell_service.cpp`): the client's close, a lost connection and a restart of the
  daemon end the helper this way;
- it has read no line from the client for 90 s: it exits. The client writes a `ping` after 30 s
  without a line of its own (D15), so this ends only a helper whose client is gone without the
  daemon noticing;
- a `bye` request: it exits with code 0;
- an error it cannot handle: it writes one line to standard error and exits with code 70. When it
  cannot get a context at all, with code 71;
- Android's system process is gone (it crashed and starts again): a call into Android fails with
  a `DeadObjectException`, of which `DeadSystemException` is one, most often as the cause of a
  `RuntimeException`. Everything the helper holds of Android is dead then, for good, while its
  own process and the ADB connection live on. It writes one line to standard error and exits
  with code 69, before or after its greeting, so that its owner starts a new one (D16). A helper
  that only waits for changes makes no call that would fail, so with each `ping` of its client
  it asks Android one small question (`PackageManager.isSafeMode`); the client pings after 30 s
  without a line of its own. Decided by the maintainers on 2026-12-22; how a TV behaves when its
  system process restarts was not seen on a device.

**Threads.** One thread reads standard input and runs the requests, one at a time, in their
order. The callbacks of Android arrive on a second thread with a looper. Every line is written
whole, under one lock, and flushed.

**The minimum Android version is 11** (API 30). It is the oldest version a report exists for, and
the oldest the helper is designed and checked for. The helper names no API newer than API 26
without checking the TV's version first, and the dex is built for API 26 (D14), so it also starts
on Android 8 to 10; what it can do there is unknown until someone reports `atv-probe adb helper
info` from such a TV. It needs `shell_v2` (Android 7); on a TV without it the client does not
start it (D15). Whether the driver offers ADB below Android 11 is decided in `adb-features`.

### D9 Compiled against stubs written by hand; reflection only for hidden API

The helper must extend classes of Android: `MediaController.Callback` to be told of a change, and
`ContextWrapper` for its context. A class cannot be extended through reflection, so reflection
alone, the first plan, would leave only asking every session again and again.

- `tools/adb-helper/stubs/` holds a stub of each Android class the helper names: the class, and
  the constructors, methods and constants the helper uses, with bodies that throw. They are
  written by hand from the public API reference; nothing is taken from the Android SDK's
  `android.jar` or from AOSP.
- `javac` compiles the helper against the stubs. `d8` gets them as its class path, not as
  program input: the dex holds the helper's classes only, with references by name to Android's.
  The trial of the build confirmed it.
- The code is type-checked. A stub that does not match the TV's class fails at run time with a
  linkage error in the method that uses it; every capability is tried once at the start inside a
  guard, so such an error turns the capability off and nothing else (D10).
- Hidden API is called by reflection, in one class (`Shell`), because its names differ between
  versions and a failed lookup must be handled.

Every class of Android the helper calls:

| Class | What is used | API | Needs |
|---|---|---|---|
| `android.os.Looper`, `Handler`, `HandlerThread` | `prepareMainLooper`; a thread with a looper for callbacks (`HandlerThread(String)`, `start`, `getLooper`, `Handler(Looper)`) | SDK, 1 | — |
| `android.os.Build.VERSION` | `SDK_INT` | SDK, 4 | — |
| `android.os.SystemClock` | `elapsedRealtime` | SDK, 1 | — |
| `android.app.ActivityThread` | static `initializeMainlineModules()`; private constructor; fields `sCurrentActivityThread`, `mSystemThread`, `mInitialApplication`; `getSystemContext()` | **hidden** | — |
| `android.app.Application` | extended: the public constructor and `attachBaseContext` of `ContextWrapper`, for the application the `ActivityThread` is given | SDK, 1 | — |
| `android.content.ContextWrapper`, `Context` | extended; `getPackageName`, `getOpPackageName`, `getApplicationContext`, `getSystemService`, `getPackageManager` | SDK, 1 | — |
| `android.content.AttributionSource` | `Builder(int)`, `setPackageName`, `build`, for `getAttributionSource` of the wrapper, on API 31 and later only | SDK, 31 | — |
| `android.content.Intent`, `ComponentName` | the launcher intent (`Intent(String)`, `addCategory`); names of activities (`ComponentName(String, String)`, `getPackageName`, `getClassName`) | SDK, 1 | — |
| `android.content.pm.PackageManager` | `queryIntentActivities`, `getActivityInfo`, `getApplicationInfo` (both with `GET_SHARED_LIBRARY_FILES`), `getResourcesForApplication(ApplicationInfo)`, `NameNotFoundException` | SDK, 1 | sees every package as uid 2000 |
| `android.content.pm.PackageManager` | `checkPermission("android.permission.REAL_GET_TASKS", "com.android.shell")`, up to API 30 only | SDK, 1 | — ; it looks a right up and asks for none |
| `android.content.pm.PackageManager` | `isSafeMode()`, with each `ping` of the client: a question to the system process whose answer is not used, only whether it can be asked (D8) | SDK, 3 | — |
| `android.os.DeadObjectException`, `DeadSystemException` | told by the name of the class of an error and of its causes; the helper names neither class, so there is no stub of them | SDK, 1 and 24 | — |
| `android.content.pm.ResolveInfo`, `ActivityInfo`, `ApplicationInfo` | `loadLabel`, `activityInfo`; `packageName`, `name`, `applicationInfo`, `getBannerResource` (20), `getIconResource`; `icon`, `banner` (20) | SDK, 1 | — |
| `android.content.res.Resources` | `getDrawableForDensity(id, density, null)`: a banner at 320 dpi, an icon at 640 dpi | SDK, 21 | reads the app's APK as uid 2000 |
| `android.graphics.Bitmap`, `Canvas`, `drawable.Drawable` | `createBitmap`, `createScaledBitmap`, `getWidth`, `getHeight`, `compress` as PNG or JPEG, `recycle`, `Config.ARGB_8888`; `Canvas(Bitmap)`; `getIntrinsicWidth`, `getIntrinsicHeight`, `setBounds`, `draw` | SDK, 1 | — |
| `android.app.ActivityManager` | `getRunningTasks(1)`, `RunningTaskInfo.topActivity` | SDK, 1 | `REAL_GET_TASKS`, which the shell package holds on Android 11, 12 and 14. Without it Android 12 and later return no task, and Android 11 the home task: there the right is looked up (row above) |
| `android.os.PowerManager` | `isInteractive` | SDK, 20 | — |
| `android.media.session.MediaSessionManager` | `getActiveSessions(null)`, `addOnActiveSessionsChangedListener(listener, null, handler)`, `OnActiveSessionsChangedListener` | SDK, 21 | see below |
| `android.media.session.MediaSessionManager` | `getMediaKeyEventSession()`, on API 33 and later only. Only where the TV refuses it to the manager as Android made it, the manager's context is replaced by the wrapper through its field `mContext` (**hidden**) | SDK, 33 | the same; where both ways are refused no session is marked |
| `android.media.session.MediaController`, `.Callback`, `MediaSession.Token` | the public constructor with the wrapper and a session's token; `getSessionToken`, `getPackageName`, `getPlaybackState`, `getMetadata`, `registerCallback(callback, handler)`, `unregisterCallback`; `onPlaybackStateChanged`, `onMetadataChanged`, `onSessionDestroyed` | SDK, 21 | — |
| `android.media.session.PlaybackState` | `getState`, `getPosition`, `getLastPositionUpdateTime`, `getPlaybackSpeed` | SDK, 21 | — |
| `android.media.MediaMetadata` | `getString`, `getLong`, `getBitmap` with the keys of title, display title, artist, album artist, album, display subtitle, duration, art, album art, display icon and their addresses | SDK, 21 | — |
| `android.media.tv.TvInputManager` | `getTvInputList`, `getInputState` | SDK, 21 | — |
| `android.media.tv.TvInputInfo` | `getId`, `getType`, `getParentId`, `isPassthroughInput`, `loadLabel`, and `loadCustomLabel`, `isHidden` (SDK, 24) | SDK, 21 | the last two read a secure setting through the system context's content resolver, which Android refuses a process that is no app: they are left out |

**The permission for media sessions.** Android checks the caller of `getActiveSessions` in
`MediaSessionService.enforceMediaPermissions`: it passes with `STATUS_BAR_SERVICE`, or with
`MEDIA_CONTENT_CONTROL`, or as an enabled notification listener. AOSP's shell package holds
`STATUS_BAR_SERVICE` on Android 11, 12 and 14, and `MEDIA_CONTENT_CONTROL` on 12 and 14, not on
11. `cmd media_session list-sessions` runs the same check for the shell user, and it listed the
sessions on all five devices. A vendor may still have changed it: when the helper's call is
refused, the greeting lists `media` as missing with the reason, and the client's caller uses the
shell query. Device check 8.7.

*Alternatives.*
- **Reflection only.** Rejected: no callbacks (above), no type check, and every call a string.
- **The Android SDK's `android.jar`.** Rejected: CI and every developer would need the SDK and to
  accept its licence, for about thirty method signatures.
- **A published jar of Android's API** (`com.google.android:android` on Maven Central is API 16;
  Robolectric's `android-all` holds the whole framework, over 100 MB). Rejected: too old, or a
  very large dependency for the same signatures.

### D10 The helper's lines

One line is one message. The format needs no parser of a general data format on either side:

- A line is printable ASCII (bytes 0x21 to 0x7E and single spaces) and ends with `\n`. It is at
  most 16 KiB with its end.
- Its words are separated by one space. The first is the number of the request it belongs to
  (1 to 4294967295, chosen by the client, never used twice), or `-` for what the helper says by
  itself. The second is the kind. The others are `key=value`.
- A value is text in UTF-8 with every byte other than letters, digits, `-`, `.`, `_`, `~`, `/`,
  `:` and `,` written as `%XX`. A key the reader does not know is skipped, so a later version can
  add one. A key is never repeated.
- Bytes (an image) are Base64, standard alphabet with padding, in lines `<n> data <base64>` of at
  most 6144 bytes each, 8192 characters (the trial of the build set it: with 9216 bytes a line
  would be 12 KiB and more).
- The helper cuts every text to 200 characters before it encodes it, and leaves out an internet
  address that is longer than 2048 bytes once encoded. A media line with four texts of four-byte
  characters and an address stays under 13 KiB.

**From the helper.**

| Line | When |
|---|---|
| `- hello v=1 helper=<version> sdk=<n> caps=<list> nocaps=<list>` | once, first |
| `<n> ok [key=value …]` | a request is done; `count=<k>` after a list |
| `<n> error code=<word>` | a request failed: `unknown`, `bad-request`, `unsupported`, `not-found`, `too-large`, `gone`, `failed` |
| `<n> app package= activity= label= banner=<0\|1>` | one per app |
| `<n> input id= type=<n> state=<n> label= [custom=] [parent=] passthrough=<0\|1> [hidden=<0\|1>]` | one per input; `custom` and `hidden` only where the TV lets the helper read them, which most do not (the shell's query `input_labels` tells them) |
| `<n> image kind=<banner\|icon\|artwork> format=<png\|jpeg> width= height= size=<bytes> hash=<16 hex>` | before the `data` lines of an image |
| `<n> data <base64>` | the bytes of the image, in order |
| `- foreground package= activity= interactive=<0\|1>` | the app in front or `interactive` changed |
| `- media id=<n> rank=<n> [button=1] package= state=<n> position=<ms> updated=<ms> now=<ms> speed=<f> [duration=<ms>] [title=] [artist=] [album=] [subtitle=] [art=<16 hex> art_size=<bytes>] [art_uri=]` | a session is new or changed |
| `- media-gone id=<n>` | a session is no longer active |

- `caps` lists what works on this TV, of `apps`, `images`, `inputs`, `foreground`, `media`,
  `artwork`. `nocaps` lists the rest as `<capability>:<reason>`, with the reasons
  `no-permission`, `no-service`, `no-api` and `error`. Each is tried once at the start, inside a
  guard.
- `type` and `state` of an input are Android's numbers (`TvInputInfo.getType`,
  `TvInputManager.getInputState`). `hash` is the first 16 hexadecimal digits of the SHA-256 of
  the image's bytes. An image of an app is `png`, artwork is `jpeg`.
- The helper writes no `app`, `input` or `media` line with a package, an activity or an
  identifier its client would not take, and an app in front without both names as none
  (`package= activity=`). The rule and what the client does with a line of a helper that does
  not keep it are in the deviations ("A name the client would not take", "The form of the
  helper's lines is read strictly").

**To the helper.**

| Line | Answer |
|---|---|
| `<n> ping` | `ok` |
| `<n> apps` | `app` lines, `ok count=` |
| `<n> image package=<p> [activity=<a>] kind=<banner\|icon>` | `image`, `data` lines, `ok`; `not-found` when the app has none of that kind |
| `<n> inputs` | `input` lines, `ok count=` |
| `<n> foreground` | `ok package= activity= interactive=` |
| `<n> watch media=<0\|1> foreground=<0\|1>` | `ok`, then the current state as events, then every change |
| `<n> artwork id=<session> hash=<h>` | `image`, `data` lines, `ok`; `gone` when the session shows another image by now |
| `<n> bye` | `ok`, then the helper exits |

- Nothing is pushed before a `watch`: a caller that only lists the apps gets no events.
- A request for a missing capability is answered `unsupported`.
- The protocol version is 1. The client accepts only the version it was built with, which is also
  the version of the dex it installs; another version is an error of its own (D16).

*Alternatives.*
- **Lines of JSON.** Rejected for now: the Rust side would add `serde_json` to `adb-client` (it is
  in the workspace, for the driver), and the Java side Android's `org.json` through further
  stubs. Every message here is flat, so a hand-written reader of bounded lines is smaller than
  either and has one way to read each byte.
- **A binary format with lengths.** Rejected: nobody can read a capture, and the simulated helper
  and the probe would need a codec too.
- **One line per image.** Rejected: the line limit would be the image limit, 170 KiB.

### D11 Images

| Image | Scaled to fit | Format | From |
|---|---|---|---|
| banner | 320 × 180 | PNG | the activity's banner, else the application's |
| icon | 192 × 192 | PNG | the activity's icon, else the application's |
| artwork | 480 × 480 | JPEG, quality 85 | the bitmap of the session's metadata: art, else album art, else display icon |

- An image is never enlarged, and its proportions are kept.
- **An image is at most 128 KiB** as bytes (171 KiB as Base64). A banner or icon over it is drawn
  again at half the size, once. Artwork over it is written again with quality 70, then 50, then
  at half the size. An image that is still too large is answered `too-large`, and artwork is then
  left out of the media line.
- The limit is the same on both sides: the client refuses an `image` line that announces more,
  more `data` than announced, and bytes whose hash is not the announced one, as a protocol error
  (D16).
- **Artwork is fetched, not pushed.** A media line names it by `art=<hash>` and its size. The
  caller asks for it with `artwork` only when it does not have that hash yet, so a session that
  repeats its metadata does not send the image again, and a caller that shows other artwork
  never transfers it. The helper keeps the current encoded artwork of each reported session, at
  most 8 × 128 KiB.
- **Artwork an app gives as an address** (`http:` or `https:`) is passed on as text in `art_uri`;
  the helper never fetches it. A `content:` address is not read and not passed on (D20).
- 128 KiB is half of the crate's largest message, and far below what the SDK's artwork store
  takes. A JPEG of 480 × 480 at quality 85 is typically 30 to 60 KiB, a banner 20 to 80 KiB.

### D12 Media sessions from the helper

- The helper asks for the active sessions and is told when the list changes. For each of the
  first 8 it creates its own controller and registers a callback.
- A `media` line is the whole state of one session. `id` is a number the helper gives a session
  for as long as it is active. `rank` is its place in the system's order, 0 first. `button=1`
  marks the session the system sends media keys to, where the TV has API 33 or later.
- `position`, `updated` and `speed` are sent as the app set them, with `now`, the TV's clock when
  the line was written, so the client knows the age of the position without a clock of its own.
  The client applies the rule of D4: a position that is negative, over 24 hours, or beyond a
  known duration is unknown.
- **Changes are coalesced**: at most one `media` line per session in 250 ms, with the newest
  state. An app that sets its state every frame cannot flood the stream.
- When the reader is slow, the helper keeps one pending line per session and one for the
  foreground, the newest, so what it holds is bounded.

### D13 The app in front and the wakefulness from the helper: pushed, from a check on the TV

- While a client watches the foreground, the helper asks Android once a second for the top task
  (`getRunningTasks(1)`) and whether the TV is interactive (`isInteractive`), and writes a
  `foreground` line only when one of them changed.
- `interactive` is true for the wakefulness `Awake` and `Dreaming`, false for `Dozing` and
  `Asleep`: the same as `Wakefulness::in_use` of the shell query (D3).
- Both are calls of the public API to a service of the TV, in the helper's own process: no
  process is started, and nothing crosses the network unless something changed. The shell query
  starts two programs on the TV each time (45 to 263 ms each in the reports) and is asked by the
  Remote.
- A waiting thread holds no wake lock: while the TV sleeps deeply the check does not run. Device
  check 8.11 watches a TV go to standby with the helper running.

*Alternatives.*
- **A task listener of Android** (`registerTaskStackListener`). Rejected for now: hidden API whose
  methods changed between Android 11, 12 and 14, with a permission whose name changed too. It
  can replace the check later without a change of the lines.
- **Only the shell query.** Kept as the fallback; the caller chooses how often to ask.

### D14 The build of the dex

`tools/adb-helper/build.sh`:

1. Takes `javac` and `java` from `JAVA_HOME`, else from the path, and refuses a JDK that is not
   version 17.
2. Takes `r8-9.6.3.jar` from a cache directory (`$ADB_HELPER_CACHE`, else
   `${XDG_CACHE_HOME:-$HOME/.cache}/uc-adb-helper`). If it is not there, downloads it from
   `https://dl.google.com/android/maven2/com/android/tools/r8/9.6.3/r8-9.6.3.jar`. Checks its
   SHA-256, `1b6a1ae2e088c7821256c71e1e5df7b0d0b1e4ed397bede779bfe116754895ac`, every time, and
   stops on a difference. Nothing is installed.
3. Compiles the stubs, then the helper against them: `javac --release 8 -Xlint:all -Werror`, the
   source files in sorted order.
4. Converts the helper's classes: `d8 --release --min-api 26 --classpath <stubs>`, the class
   files in sorted order.
5. Runs the helper's own tests on the JDK (below).
6. Copies the dex to `crates/adb-client/assets/adb-helper.dex` and stops if it is over 256 KiB.

`build.sh --check` builds into a temporary directory and compares with the committed dex.

- **`--release 8`**: the oldest language level JDK 17 compiles without a warning. Lambdas and
  string concatenation compile to what every `d8` and every Android version handles, and
  `java.util.Base64` and `java.security.MessageDigest` are there.
- **`--min-api 26`**: the dex format of Android 8, read by every later version (D8).
- **Reproducible.** `d8` is deterministic for a version and its input, and the input is the
  output of `javac` for sorted files. The trial gave the same dex with three JDKs. The JDK is
  pinned to version 17 all the same, in the script and in CI.
- **CI**: a job `adb-helper` in `.github/workflows/ci.yml` installs Temurin 17 with
  `actions/setup-java` (pinned to a commit, as every action there), caches the jar, runs
  `build.sh --check`, and on a difference fails and uploads the dex it built. A change of the
  Java source without the new dex fails, and so does a dex nobody can build again.
- **`cargo build` needs no JDK**: the crate embeds the committed file with `include_bytes!`. A
  unit test of the crate checks that the file starts with the dex magic and is within the size
  budget.
- **Size budget: 256 KiB**, a quarter of the crate's file limit. Expected: 40 to 80 KiB. A SHIELD
  wrote 6000 bytes in 63 ms and read 1 MiB in 247 ms.
- **The helper's own tests** run on the JDK without Android: the encoding of values and lines,
  Base64 chunks, the cut of a text, coalescing. `tools/adb-helper/testdata/lines.txt` holds an
  example of every kind of line; the Java test writes exactly these lines from the same values,
  and a test of the Rust core reads them into those values. What needs Android runs on TVs
  (tasks group 8).
- `tools/check-headers.sh` checks the MPL-2.0 header of the Java files as well.

**Licences.** `r8` is BSD-3-Clause and bundles libraries under Apache-2.0, BSD-3-Clause and MIT;
the JDK is GPL-2.0 with the Classpath Exception; `actions/setup-java` is MIT. All three are build
tools: nothing of them is in the dex or in a release. The dex holds the helper's classes, and the
classes `d8` generates from the helper's own lambdas.

*Alternatives.*
- **Build the dex in `build.rs`.** Rejected: every `cargo build` would need a JDK and the
  network.
- **Do not commit the dex; build it in the release workflow.** Rejected: a developer without a
  JDK could not build the driver, and a release would hold a binary no review saw.
- **`dx` or the Android SDK's `d8`.** Rejected: `dx` is gone, and the SDK is not used (D9).

### D15 The helper's client

**Installing.** The path is `/data/local/tmp/uc-adb-helper-<h>.dex`, `<h>` the first 16
hexadecimal digits of the SHA-256 of the embedded dex (from `aws-lc-rs`).
1. `test -s <path>`: exit code 0 means it is there.
2. If not, it is written with the crate's file write and the permission bits `0444`; then one
   command removes the other files of the name `uc-adb-helper-*` in that directory: older
   versions, and the temporary files their writes left. The temporary file of this version is
   kept: another client may be writing it right now ("Review fixes and records", M13).
3. `remove` deletes every file of that name. A caller uses it when ADB is turned off for a TV.

The dex is the one file a client writes on a TV. It is written only when a caller starts the
helper.

**Starting.** `Helper::start(requests, options)`:
- refuses a TV without `shell_v2` as "not supported": the helper needs output and error text
  apart, an exit code and standard input without a terminal;
- installs, starts the command of D8, and waits up to 20 s for the greeting;
- **when the process ends before its greeting and the file was not written in this call**, it
  writes the file and tries once more. A damaged file of the same name is repaired that way.
  There is no further attempt, and none after an exit code of the helper's own (69, 70, 71): the
  file is the helper then;
- returns the helper with what the greeting said: the versions, the TV's API level, and the
  capabilities with the reason for each missing one.

**The machine without I/O** (`core/helper/machine.rs`): the bytes of the command's output, its
exit, a request of the caller or the time go in; lines to write, answers, events and the end with
its reason come out.
- It reads lines whatever way the bytes are cut, and ends the helper for a line over 16 KiB, a
  line that is not printable ASCII, a first line that is not `hello`, an answer to a request that
  is not open, more items than a list may have, and an image that breaks D11.
- At most 4 requests are in flight; a further one is refused as busy. Each has 30 s.
- After 30 s without a line written, it writes a `ping`.
- A request without its answer in time means the helper hangs: the machine ends it.

**The layer** (`helper.rs`) owns the `CommandStream` in one task and executes: it writes the
lines, hands the answers to the callers and the events to one bounded queue (32).
- A caller that does not take the events stops the task from reading while nothing is asked;
  the crate's flow control then stops the helper's output at the TV's ADB service, and the
  helper coalesces (D12) once the pipe to that service is full. No memory grows in the client.
  While an answer is awaited the task reads on and counts the events it drops (Phase 4, "Review
  fixes and records").
- The helper's error text is counted, and its first 1 KiB kept for the error with which its
  process ends, before or after its greeting. It is never logged.
- Dropping the `Helper` closes the stream: the daemon ends the process (D8).
- **It never starts the helper again.** When the helper ends, every waiting request and the event
  queue end with the reason, and `Helper::closed` tells it. The owner decides (ADR 0003).

**The API.**

| Function | Gives |
|---|---|
| `Helper::start(&Requests, HelperOptions)` | the helper and its events |
| `info()` | versions, API level, `has(Capability)`, why one is missing |
| `apps()` | package, activity, label, whether it has a banner |
| `image(package, activity, kind)` | format, size in pixels, bytes |
| `inputs()` | identifier, kind, state, label, custom label, parent, hidden |
| `foreground()` | the activity and whether the TV is in use |
| `watch(media, foreground)` | starts the events |
| `artwork(session, hash)` | the image of a media line |
| `closed()`, `close()` | why it ended; ends it |
| `helper::remove(&Requests)` | deletes the helper's files |

Events: `Foreground`, `Media` (the session with the position already checked), `MediaGone`, and
`Missed` with the number of events that were dropped. `Events::recv_with_time` tells with an
event when its line arrived, and `Helper::unread` how many entries and events were left out for
a name that is none.

**Falling back.** The greeting decides per function. A caller asks `info().has(Capability::Media)`
and uses `query::media` when it is false; the same for the apps (without names), the inputs
(without labels) and the foreground. Names of apps, images, labels and artwork have no source in
the shell: without their capability a caller goes without them.

### D16 Errors classified by what the owner does

| Kind | When | The owner |
|---|---|---|
| connection | the ADB connection ended; its own kind is inside | as `adb-protocol` D10 |
| unavailable | no `shell_v2`; the TV did not take the file (`Install`) or refused the stream of the command (`Start`); the process ended before its greeting, also after the file was written again; no greeting in 20 s; another protocol version | uses the shell queries; tries the helper again at the next connection at the earliest |
| ended | the process exited or was killed, also before its greeting when it exited with 69 (Android's system process is gone, D8); a line broke the protocol; a request or `ping` got no answer in 30 s; a step of the start ended with an error of the client that passes (`NotStarted`: the connection was busy or not open yet, or the TV did not answer the check, the write or the start in time) | may start it again, with its own limit and delay |
| request | busy; a missing capability; `not-found`, `too-large`, `gone`, `failed`; an argument that is not allowed | the helper stays; the caller handles the one request |
| closed by the caller | the owner closed or dropped it | nothing |

- A helper that ends "unavailable" or "ended" has its stream closed by the client, so nothing of
  it stays on the TV.
- The exit code and the kept error text are part of the error value. Its text for a log names
  the kind and the exit code only.
- An error of the client during the start is "unavailable" only when it is an answer of the TV
  that a second try would get again: a stream that is refused, a file that is not confirmed, a
  feature the TV lacks. Busy, not open yet and no answer in time pass, and say nothing about the
  TV: they are "ended", whose rule (again, with a limit and a delay) fits them, and carry the
  client's error. They are not "request": that kind says that the helper stays, and after a
  start that failed there is none. (Review of 2026-12-22; before it each of them was
  "unavailable", so one busy moment turned the helper off until the next connection.)

### D17 Nothing private in the log

Rule D11 of `adb-protocol` holds: the input and output of a command are never logged. For this
change that covers:
- the output of every query: titles, names of devices, the list of apps;
- every line of the helper in both directions, the bytes of an image, and its error text.

Logged at debug: the name of a query with its size, time and the number of entries; the kind of a
helper line with its size; a capability and why it is missing; the helper's versions, API level
and exit code; the hash of the dex and of an image. The package of the app in front is logged at
debug: it is an identifier, as the driver logs it today for the Android TV Remote protocol. The
test of the log runs the queries and a helper session at trace level and searches the log for the
invented titles and labels of the simulated TV.

### D18 The simulated helper in `fake-tv`

`fake_tv::adb::helper`: a further script of the simulated device, a command that reads its
standard input line by line and answers as the helper of D10 does. It is written from this design
and uses nothing of `adb_client::core::helper` but the path and the command lines of the install,
so the two sides of the protocol are written twice.

- The simulated device answers the check and the removal from its file store, and runs the helper
  only when the file at the path holds the bytes of the embedded dex.
- Configured with: the version, the API level, the capabilities and reasons; apps, inputs, images;
  the foreground; media sessions; and a list of timed steps (a session starts, changes, ends; the
  foreground changes).
- Faults: it exits before the greeting with a code and an error text; no greeting; another
  version; a line over the limit; a line with a byte that is not allowed; an answer without a
  request; an image larger than announced, larger than the limit, with a wrong hash; it stops
  answering; it stops reading; it exits after a number of lines.
- It records the lines it received.

The shell queries and the switches need no new code in the simulator: they are scripted commands
with the fixtures as their output.

### D19 `atv-probe adb`

| Command | Does |
|---|---|
| `adb foreground <host>` | the shell query: the app in front, the wakefulness, the time |
| `adb media <host>` | the shell query: the sessions with state, position (as set, and advanced by the clock), title and subtitle; the button session marked |
| `adb inputs <host>` | the shell query: the inputs with kind, HDMI port, state, device name; the input being shown marked |
| `adb apps <host>` | the shell query: the launcher's activities |
| `adb input <host> <input> [--method auto\|address\|tv-app\|key]` | shows an input, given as its identifier, the last part of it or `HDMI <port>`; prints the methods it tries and why, each command sent with the TV's answer, after 2 s the input being shown, and the method that was used. `auto` is D7's order; `passthrough` is accepted for `address` |
| `adb launch <host> <package> [--activity <a>] [--launcher]` | opens an app; prints the command, the answer, and after 2 s the app in front |
| `adb helper info <host>` | installs the helper if needed, starts it, prints the path and whether it was written, the time to the greeting, the versions, the API level, and each capability or why it is missing |
| `adb helper apps <host> [--banners <dir>]` | the apps with their names; with `--banners`, each banner (else icon) as a file |
| `adb helper banner <host> <package> --out <file> [--icon]` | one image, with its format, size and time |
| `adb helper inputs <host>` | the inputs with label and custom label, next to kind and port of the shell query |
| `adb helper watch <host> [--seconds <n>] [--artwork <dir>]` | the pushed events with the time of each; with `--artwork`, each new artwork as a file |
| `adb helper remove <host>` | deletes the helper's files from the TV |

- Every command takes `--port`, `--dir` and `--key`, as the others.
- A query that ends "unrecognised" says so with the name of the command, so a tester attaches the
  `report` file of that command.
- `helper` commands print the helper's error text when its process ends, before or after its
  greeting: it names the Java exception and is what a report needs. Nothing else prints it.
- `report` gets two more read-only commands, for what this design could not check: `13-uptime`
  (`cat /proc/uptime`) and `14-input-labels` (`settings get secure tv_input_custom_labels`).
- The README's section "ADB" documents the commands, the helper (what it is, what it may do, its
  file on the TV and how to remove it), and the device checks of tasks group 8. The titles and
  labels the commands print are the tester's to remove before sharing.
- The probe's version becomes 0.10.0; with the methods of `adb input` 0.10.1; with
  the longer limits of the helper and the TV app first on a Sony TV 0.10.2; with
  the line for a standstill of the probe and the round trips in `helper watch` 0.10.3.

### D20 What is left out, and why

| Left out | Why |
|---|---|
| Any action by the helper: media keys or seeking through a controller, starting an activity, a setting | ADR 0012: the helper only reads. Keys go through the Android TV Remote protocol, switching through the shell (D7). The helper stays read-only in this version (maintainers, 2026-12-22); the protocol is prepared for more (Open Questions) |
| Choosing the audio output (speakers, ARC), asked for in #292 | A setting of the vendor, different on every TV; not part of this mode |
| Artwork behind a `content:` address | Reading another app's content provider as the shell user needs a grant per provider |
| The input switching of vendors other than Philips and Sony | No evidence yet; device check 8.5 collects it, D7 has the place |
| A task listener for the foreground | D13 |
| The custom labels of inputs from the helper | Android refuses them to a process that is no app on most TVs (Phase 3). The shell's query `input_labels` reads them (Phase 6); its form is from AOSP and is confirmed on no TV yet (device check 8.9) |
| Android below 11 as a promise | No report of such a TV (D8). Android 11 and later is the supported range (maintainers, 2026-12-22) |
| TLS, Fire TV, keys over ADB other than those of HDMI 1 to 4 (D7) | `adb-protocol` D5, D14; ADR 0011 |

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| A shell query, a switch (each method of an input): time | 10 s | the client's "no answer"; the connection stays |
| Output of `foreground` | 16 KiB | cut: the query fails |
| Output of `media`, `inputs`, `apps`, `input_labels`, `product` | 256 KiB | cut: the query fails |
| Media sessions kept by the parser | 16 | the rest is dropped; the result says truncated |
| Inputs kept | 64 | the same |
| The user's labels of inputs, and hidden inputs, kept | 64 each | the same |
| Launcher activities kept | 512 | the same |
| A text from the TV (title, subtitle, label, device name) | 200 characters | cut; a control character becomes a space |
| An identifier from the TV (package, activity, input, tag) | 255 bytes, without a control character | the entry is dropped; from the helper it is left out and counted |
| The address of artwork in the internet, from the helper | 2048 bytes, `http:` or `https:`, without a control character | left out of its session |
| An input identifier or package given by the caller | 255 bytes, the characters of D7 | refused locally |
| A position | 0 to 24 h, and not beyond a known duration | unknown |
| The dex | 256 KiB | the build stops; a unit test fails |
| The helper's greeting | 20 s from the start | unavailable; the stream is closed |
| Writing the file and starting again in one `start`, after an exit code that is not the helper's own | once | unavailable |
| A line of the helper | 16 KiB | ended (protocol); the stream is closed |
| Requests of the helper in flight | 4 | busy |
| A request's answer | 30 s | ended; the stream is closed |
| Apps in one answer | 512 | ended (protocol) |
| Inputs in one answer | 64 | ended (protocol) |
| An image | 128 KiB; `data` lines of 6144 bytes | the helper scales down or answers `too-large`; the client ends a helper that sends more |
| Pixels: banner, icon, artwork | 320 × 180, 192 × 192, 480 × 480 | scaled down by the helper |
| Media sessions the helper reports | 8 | the further ones are not reported |
| Artwork the helper keeps | one per reported session | replaced |
| `media` lines per session | one in 250 ms | the newest state is sent |
| Events waiting for the caller | 32 | the task stops reading, and the TV's ADB service stops sending. The helper is held back once the pipe to that service (64 KiB) and its buffer are full, and then keeps the newest state of each session only (inferred, not seen on a device). While an answer is awaited the task reads on, and events that find no room are dropped and counted |
| The client's `ping` | after 30 s without a line written | — |
| The helper without a line from the client | 90 s | it exits |
| The helper's check of the app in front | every 1 s, while watched | — |
| The helper's error text kept | 1 KiB | the rest is counted and dropped |

## Risks / Trade-offs

- [The helper depends on what the shell user may do, which a vendor can change] → Every
  capability is tried at the start and reported; the shell queries are the fallback per function
  (D10, D15). Device check 8.7 on all five devices.
- [Hidden API for the context changes with an Android version] → It is in one class, by
  reflection, with the failure handled: the helper exits with code 71 and the client reports
  "unavailable" (D8, D9, D16).
- [The Java side cannot be tested in CI: there is no Android] → Its parts without Android are
  tested on the JDK and share their examples with the Rust side (D14); the rest is device checks.
  The client is tested against the simulated helper, faults included (D18).
- [A committed binary] → Built again and compared in CI; small; the script and its pins are in
  the repository (D14, ADR 0012).
- [The output of `dumpsys` changes with Android 15 or a vendor] → A parser skips what it does not
  know and reports "unrecognised" instead of a wrong value; `atv-probe` says which command; a
  fixture per print form (D2).
- [A title with a comma is split wrong by the shell query] → Stated (D4); the helper is exact.
- [A TV takes the command for an input and does not show it] → The methods per vendor (D7), from
  reports of one Philips and one Sony TV; another model can differ. `atv-probe adb input` tries
  each method alone, and a further one is a value (D7). Device check 8.5.
- [An image fills the Remote's memory] → 128 KiB per image, checked on both sides; artwork only
  on request (D11).
- [Titles and labels in a log] → D17 and its test.
- [The helper uses memory on the TV: a Java process of some tens of MB] → One process per
  connection; device check 8.13 measures it. A TV that kills it under memory pressure ends it as
  "ended", and the owner decides.
- [Two clients (a second Remote, the probe) start two helpers] → Each has its own process and
  stream; they share the file. A different version uses another file name, and each removes the
  other's file when it writes its own: the next start of the other writes it again. Device
  check 8.14.

Failure Mode Analysis (the TV connection, standby and wake, task lifecycle and shutdown, a file
on the TV):
- [The ADB connection is lost while the helper runs] → The daemon ends the process, or the helper
  exits after 90 s without a line; the client's helper ends with the connection's error (D8,
  D16).
- [The TV goes to standby] → The connection may stay (onn) or be reset by the TV after some
  minutes (SHIELD). The helper ends with the connection; the owner starts it again after the
  wake. A helper that stays reports `interactive=0` and its check sleeps with the TV (D13).
  Device check 8.11.
- [The helper keeps the TV awake] → It holds no wake lock and registers nothing that does. Device
  check 8.11 compares the TV's standby with and without it.
- [The helper is killed by the TV, or throws] → Its stream ends with or without an exit code;
  "ended"; no restart by the client (D15, D16).
- [The helper hangs in a call to Android] → A request or `ping` without an answer in 30 s ends it;
  closing the stream makes the daemon end the process (D15).
- [The owner's task is dropped or the driver shuts down] → Dropping the `Helper` or the `Client`
  closes the stream; nothing is awaited (D15).
- [A start loop on a TV where the helper always dies] → The client starts once per call, with one
  repair; the limit and delay of further starts are the owner's (D15, D16; notes below).
- [The write of the file is interrupted] → The crate's write moves a complete file into place or
  nothing; a leftover temporary file is removed by the next write (D15).
- [A file of the right name with other content] → The process ends before its greeting, the file
  is written again once (D15). Whoever can write there has the shell's rights already.
- [The directory fills with old versions] → A write removes them (D15).
- [A caller does not read the events] → The helper's output stops on the TV and it coalesces; the
  ADB connection and its other streams go on (D12, D15).

## Migration Plan

Nothing is migrated; the driver does not change. Verification:
- unit tests of every parser with fixtures of all five devices in each state that was reported
  (home, an app playing, an input shown), with invented titles, labels and app names; property
  tests that no input makes a parser panic and that the bounds hold;
- unit tests of the command lines of D7 with their exact text, and of every refused identifier;
- unit tests of the helper's lines, of Base64, and of the machine with time passed in: the
  greeting, every request, every limit, every fault;
- the shared examples of lines, read by Rust and written by Java (D14);
- end-to-end tests of the layer against the simulated helper, one per scenario of the spec delta
  `adb-helper`, and of the queries against the simulated device;
- the test of the log (D17);
- the build check of the dex in CI (D14);
- device checks with `atv-probe adb` (tasks group 8) on the SHIELD (Android 11), the onn and a
  Hisense (Android 14), a Sony TV (Android 12) and a Philips TV (Android 11). Not on a Fire TV
  (ADR 0011).

## Open Questions

For the maintainers. **All three were decided on 2026-12-22:**
- **May the helper act later?** Seeking in what plays, or play and pause sent to one session, is
  possible through the controllers the helper already has, and the Android TV Remote protocol
  cannot seek. *Decided: the helper stays read-only in this version.* Acting may come later, and
  the protocol is prepared for it: a request of a kind the helper does not know is answered
  `unknown` and the helper goes on, a key it does not know is skipped, and the greeting lists
  what a helper can do, so a client can ask a helper of a later version for more and learn that
  an earlier one cannot. ADR 0012 item 2 and D20 are unchanged; they change first if acting is
  added.
- **Does `adb-features` wait for the device checks on the Sony and Philips TVs?** The helper's
  rights on a vendor's build (8.7) and the input switch (8.5) are from one kind of device or from
  AOSP alone. *Decided: it does not wait.* The driver change is built on what is known, best
  effort, and is adapted when the feedback of users comes in. The checks of group 8 stay open and
  are collected with the tester call of issue #292.
- **Is the tester call extended to Android 8 to 10?** The helper may run there (D8); only a
  report tells. *Decided: no.* Android 11 and later is the supported range for now. A report from
  Android 8 to 10 is welcome and is not asked for.

Answered by device checks, not by a decision: the rights of the shell user for each capability
(8.7), `/proc/uptime` (8.3), the input being shown on the Philips TV (8.4), the passthrough
address on Sony and Philips TVs (8.5), `am start` with a package alone (8.6), the labels of
inputs (8.9), standby with the helper (8.11), its memory (8.13).

**Notes for the driver change `adb-features`.**
- *Which session is the media of the TV* is the driver's rule; the crate gives every session with
  its order, the button mark, the package and whether it is active. From the reports: prefer the
  button session; skip a session that is not active or has no state; a session of the package in
  front that belongs to the TV's input app while an input is shown is the input, not playback; a
  session without a title is not shown as media by the shell's data alone.
- *Seen on the SHIELD TV and the onn 4K Pro (2026-12-22):*
  - Android 11 marks no button session, and a paused session of a music app stays in the list
    while another app plays. The order of the sessions, the state and the package in
    front have to decide there.
  - The screensaver is told as the app in front (`com.google.android.backdrop`), with the TV in
    use. It is not an app to show.
  - Around a standby, a wake-up and the end of the screensaver, an activity of the launcher is in
    front for about a second (`DispatchActivity`, `BootHelperEmptyActivity`).
  - An app can send a state several times a second with nothing in it that a user sees: the driver
    compares before it updates an entity. YouTube reports "playing" with speed 0 while it loads.
  - An app that Android archived is in the launcher's list, and opening it installs it again.
- *How often the shell is asked* when the helper is not used is the driver's choice; each
  `foreground` query starts two programs on the TV. The helper needs no asking.
- *Starting the helper again* after "ended" is the driver's, with a limit and a delay; after
  "unavailable" not before the next connection.
- *The position* comes with the TV's clock. The driver advances it with its own clock from the
  moment the line arrived, which `Events::recv_with_time` tells: not from the moment it took the
  event. A line can have waited on the TV, so a driver that wants it exactly keeps the smallest
  difference between that time and the TV's clock it has seen.
- *Starting the helper again after exit code 69* (Android's system process is gone) needs a delay
  of some seconds, since Android takes that long to start again; a helper started meanwhile may
  end without a context (71), which is "unavailable" and so not tried again on that connection.
  How long a TV takes is not known from a device.
- *One input from three sources.* The helper's inputs, the shell's `inputs` (kind, HDMI port,
  connected device, the input shown) and the shell's `input_labels` (the user's label, hidden)
  are joined by the input's identifier. The crate has no function for it: which label wins and
  whether a hidden input is offered are the driver's rules. `atv-probe adb helper inputs`
  (`print_inputs`) shows one way: the shell's kind and port where it lists the input, the
  helper's label, and the user's label from the helper or else from the setting.
- *What the client left out* (`Helper::unread`) is a count for a log line of the driver: a TV
  that names an app or an input in a way the crate does not take.
- *`art_uri`* is an address in the internet, given by an app on the TV. Whether the driver fetches
  it belongs to its option for the internet.
- *Images* are at most 128 KiB each and named by a hash, which fits the key of the SDK's artwork
  store.
- *The helper's file* stays on the TV until `helper::remove`. The driver calls it when ADB is
  turned off for a TV or the TV is removed, while it still has a connection.
- *An input as a source* needs the identifier (to switch), the kind and port (to order and name
  it) and a label: the helper's label or custom label, else "HDMI <port>" with the name of the
  connected device from the shell query.

## Deviations found while implementing

### Phases 1 and 2

Recorded 2026-12-22 while building the shell queries and switching (phases 1 and 2); ordered by
design item. None changes what the spec delta says.

- **`QueryError` and the parsers' `Option` (D2, task 1.7).** A query returns
  `Result<T, QueryError>`: `Unrecognised` and `Cut` carry the name of the query, `Client` the
  client's error. A parser returns `Option`; `None` is "unrecognised". The enum is
  `#[non_exhaustive]`.
- **"Unrecognised" is also a list that announces entries of which none can be read (D2, D4 to
  D6).** The design says "no line the parser knows". A heading `have 3 sessions:`, an `inputMap:`
  or `2 activities found:` followed by lines of another form would then be an empty value, and a
  caller would show "nothing" for a TV that has something. A button session line or a clock
  without the list of sessions is unrecognised as well.
- **Cut is "over the limit" (D2).** The client's `cut` is set by the first byte over the limit; an
  output of exactly the limit is read.
- **`truncated` is also set when a text was cut (D2).** The design names dropped entries only; the
  spec delta says "a result that was shortened". Control characters in a text become spaces, and
  the `Debug` output of a session or an input shows the length of its texts only (D17).
- **A `ResumedActivity:` without a record (D3)** (`null`) does not hide a later form that has one.
- **A description over several lines (D4).** On the SHIELD a video app's description holds line
  ends and blank lines, so the text goes on in the lines after `metadata:`. The lines after the
  first are skipped up to `queueTitle=`, so that no text of an app is read as a field. The first
  line is then cut at its first two `, ` and not at its last two: with the last two, the report's
  title was "<title>, <subtitle>" and its subtitle a part of the text (changed after the review
  of 2026-12-22; D4 says how the cut is chosen and what can still be read wrong).
- **Two sessions with the same heading (D4).** The onn lists a Bluetooth session twice under one
  name. The media button line cannot tell them apart; the first is marked. A tag can hold spaces
  and `/`; the heading is recognised by the tag it holds twice. The tag is kept in the result.
- **When a position is advanced (D4).** Only while playing, fast-forwarding or rewinding, as
  Android does it. An update time of 0 is "not told"; a speed that is not a number makes the
  position unknown; an advanced position is not below 0, and over 24 hours it is unknown.
- **What decides the kind of an input (D5).** The table does not say what applies when the
  hardware list lacks the device an input names, or gives a type it does not know: that is "other
  hardware". An input listed in `mHdmiInputIdMap` without an address in its identifier is an HDMI
  device without a port. An input listed for two users is one input.
- **An empty launcher list (D6).** Android 11 and 14 print `No activities found` (AOSP
  `PackageManagerShellCommand`), not `0 activities found:`. Both are an empty value.
- **The package is quoted together with its activity (D7)**: `am start -n '<package>/<activity>'`.
  With `shell_v2`, an answer without an exit code is "not started".

What the reports could not show: none holds the clock line, since the tool that made them did not
ask for it, so `/proc/uptime` is not checked on a TV (device check 8.3); none holds an empty
launcher list; and the states asleep, dreaming and dozing are fixtures made from an awake one.

### Phase 3

Recorded on 2026-12-22 while building the helper program and its build (tasks group 3); ordered by
design item. The helper has still not run on a TV: what is said here about Android is from AOSP
(`android-11.0.0_r1`, `android-12.0.0_r1`, `android-14.0.0_r1`), read for these points, and from
the helper's own tests on the JDK. These change what is seen from outside:
- *A TV sees* one more call of hidden API, in the helper's own process (D9), and the helper's
  listeners at its media and TV input services while it runs (the review below).
- *The client sees* an `input` line without `hidden` (D10), now in the spec delta; `data` lines
  of 6144 bytes (D10); and the details of the lines that `testdata/lines.txt` fixes. None of the
  others needs the spec delta: each is within what a requirement says or below its level.
- *A developer sees* a directory `fakes/` and a longer test run (D14).

- **`ActivityThread.initializeMainlineModules()` is called first (D8, D9, task 3.5).** A further
  member of hidden API, by reflection in `Shell`, with the failure ignored. Without it the helper
  would have no media sessions on Android 12 and later: there the constructor of
  `MediaSessionManager` takes its service from `MediaFrameworkPlatformInitializer`, which only this
  method sets, and a program started with `app_process` does not get it called (`RuntimeInit`
  does not; Android's own `telecom` command calls it itself for that reason). It sets values in
  the helper's process and nothing on the TV. On Android 11 it exists and sets two other
  services; before Android 11 it does not exist and nothing needs it. The table of D9 gains this
  row; the pretend Android of the tests refuses the media session manager without it.
- **The context of the media session manager is put back when it does not help (D9, task 3.7).**
  From API 33 the helper sets the manager's `mContext` to its wrapper, asks for the session of
  the media keys and for the active sessions once more, and on a failure sets the old context
  again and marks no session. The capability `media` is decided before, with the manager as
  Android made it.
- **`ActivityInfo.getBannerResource()` tells whether an app has a banner (D9, D10, task 3.6).**
  Public API (20), not in the table. With the members of the table alone the helper would have
  to load the banner image of every app to write `banner=` in the list.
- **Members the table implies and does not name (D9, task 3.3).** `MediaController.getSessionToken`
  (for "a session's token"), the interface `MediaSessionManager.OnActiveSessionsChangedListener`,
  `PackageManager.NameNotFoundException`, `AttributionSource.Builder` with `setPackageName` and
  `build`, the constructors and getters of `ComponentName` and `Intent.addCategory`,
  `Bitmap.createBitmap`, `createScaledBitmap`, `getWidth`, `getHeight`, `recycle`,
  `Bitmap.Config.ARGB_8888`, `Bitmap.CompressFormat.PNG` and `JPEG`, `Canvas(Bitmap)`,
  `Drawable.getIntrinsicWidth`, `getIntrinsicHeight`, `setBounds` and `draw`, `Handler(Looper)`,
  `HandlerThread(String)` with `start` and `getLooper`. `registerCallback` is the form with a
  handler. `Looper` is used for `prepareMainLooper` alone. The stubs hold these and nothing else.
- **`hidden` is left out of an `input` line when the TV does not tell it (D9, D10, task 3.6).**
  D10 wrote `hidden=<0|1>` as always there, D9 says it is left out when the setting cannot be
  read. It is left out; the spec delta says so now. **It will be left out on most TVs, with
  `custom`:** both are read from a secure setting through the content resolver of the system
  context, and outside an app Android's activity manager finds no app for the caller and refuses
  the provider (AOSP, `getContentProviderImpl` of the activity manager: "Unable to find app for
  caller"). The helper asks once and then no more. A way that works (the provider taken as the
  shell does, hidden API) is not in this change; `atv-probe adb report` file `14-input-labels`
  collects the setting for it.
- **The capability `foreground` cannot tell a TV that hides tasks on Android 11 (D9, D13).** The
  design says that without the shell's right Android returns no task. That holds for Android 14.
  On Android 11 it returns the home task all the same (AOSP `RunningTasks`), so there the helper
  would greet with `foreground` and report the launcher for every app. AOSP's shell package has
  the right on 11, 12 and 14; device check 8.11 shows a TV that differs.
- **A `data` line carries 6144 bytes (D10, D11).** "Lines of at most 9216 bytes" can mean the
  line or its Base64 word. With 8192 characters of Base64 the line with its number and its end is
  at most 8209 bytes, which is within both. Every line but the last of an image is full, and each
  is padded by itself.
- **What `testdata/lines.txt` fixes (D10, task 3.1).** A writer writes `%XX` in upper case; a
  reader takes both cases and a value with more escapes than needed. A text is cut to 200 Unicode
  scalar values; a surrogate without its pair becomes U+FFFD. The lists of `hello` are in the
  order of the design. A session without a playback state has `state=0 position=-1 updated=0
  speed=0`. `speed` is a decimal number with at most three digits after its point, no exponent,
  within -1000 to 1000; a value that is not a number is 0. Hashes are in lower case. The file
  marks lines a side reads and does not write (`>~`, `<~`): an unknown key, lower-case escapes.
- **A line of the client the helper cannot answer ends it (D8, D10, task 3.4).** A line without a
  request number of 1 to 4294967295, a line over 16 KiB and a byte that is not printable ASCII
  have no request to answer: one line of error text, exit code 70. A line with a number and
  anything wrong after it is answered `bad-request`: no kind, two spaces, a word without `=`, a
  key twice, a value that cannot be decoded, a key that is missing. The value of a key the helper
  does not know is never read.
- **`watch` needs both keys and is refused as a whole (D10).** `media` and `foreground` must both
  be there. When one of them asks for a missing capability the answer is `unsupported` and
  nothing changes. A second `watch` writes the current state again.
- **`artwork` answers `gone` also for a session that is not reported (D10, D11).**
- **A name the client would not take (Bounds).** The helper filters with its client's rule, so
  that it writes no line the client leaves out. An identifier (an input, its `parent`, the package
  of a session) is 1 to 255 bytes without a control character; the package and the activity of an
  app are that without white space and without a `/`. An app or an input with another one is left
  out of its list, a session of such a package is not reported, and a `parent` that is none is
  left out of its line. An app in front whose package and activity are not both names is reported
  as none, with both empty: never a package without its activity. Artwork that an encoder returns
  without a byte is no artwork, and an address with a control character is not passed on.
  (Changed after the review of 2026-12-22: before it the rule was the length alone, and the
  package in front was written without an activity that was none. See "Review fixes and
  records".)
- **Four threads, not two (D8, D12).** The requests on the main thread and Android's callbacks on
  a thread with a looper, as designed; and a thread that writes what the helper says by itself, so
  a callback never waits for the client; and a thread for the 90 s, so that limit holds also
  while every writer waits. The check of the app in front runs on the writing thread: while the
  client does not read, it does not run, and the next line has the newest value.
- **A `media` line is made when it is written (D12).** A callback keeps the newest state and
  marks the session; the line, its artwork included, is made at most once in 250 ms per session.
  Artwork is encoded once for each metadata an app sets. A line that says what the session's last
  line said, the clock apart, is not written. `media-gone` is written only for a session the
  client was told of. The session of the media keys is asked for when a line is made, and a
  session whose mark changed by it gets a line as well.
- **Which metadata a `media` line takes (D9, D12).** `title`: the title, else the display title.
  `artist`: the artist, else the album artist. `album`; `subtitle`: the display subtitle;
  `duration` when over 0. `art`: art, else album art, else display icon (D11). `art_uri`: the
  first of their three addresses that is `http:` or `https:` and at most 2048 bytes encoded.
- **Images (D11).** Artwork at half the size is written with quality 50. For an activity Android
  itself gives the application's banner or icon when the activity has none, and its own default
  icon for an app without one: `not-found` for an icon means the app is not there. An `image`
  request without `activity` asks for the application's image.
- **How the capabilities are tried (D10, task 3.5).** `apps`: the launcher query answers.
  `images`: `apps`, and a bitmap of one pixel is drawn on and written as PNG. `inputs`: the
  service is there and lists its inputs. `foreground`: both calls answer and a task is told.
  `media`: the active sessions are told. `artwork`: `media`, and a bitmap is scaled and written
  as JPEG. A `SecurityException` is `no-permission`, a service Android does not give
  `no-service`, a class or member that is missing `no-api`, everything else `error`. Names and
  labels are not loaded for a try, so the greeting does not wait for them.
- **Exit codes and the end of the process (D8).** 0 also for the end of standard input, a failed
  write and the 90 s. The process ends with `Runtime.halt`, without the hooks of the runtime.
  The error text is `uc-adb-helper: `, the class of the exception and its message, one line of
  at most about 300 printable ASCII characters.
- **The version of the helper is 0.1.0 (D10).**
- **The build (D14, tasks 3.2, 3.4, 3.8).** The parts without Android are a package of their own
  (`core`), compiled first and without the stubs, so an import of Android in them does not
  compile. `javac` gets `-encoding UTF-8`. The tests include one of the dex that was just built
  (it defines classes of the helper only) and tests of the whole helper against pretend classes
  of Android in `fakes/`, invented by the tests; with them the helper's logic and its process are
  run, though not Android. `--check` keeps a dex that differs as
  `tools/adb-helper/build/check/adb-helper.dex`, which the CI job uploads. The dex holds line
  numbers, so a change that only moves a line changes it. The CI job also uses `actions/cache`
  and `actions/upload-artifact`, pinned to commits as `actions/setup-java` is. The build was run
  on macOS only; on Linux it runs in CI first.

#### Review of the helper against ADR 0012 item 2 (task 3.9)

Done on 2026-12-22 on the source as committed and on its dex, whose list of the classes and
members it names is the list of everything the helper can call outside its own classes.

**Result: the helper only reads.** No call opens a socket, creates or writes a file, changes a
setting, sends something to an app, starts anything or asks for a permission.

What the dex names, and what it does not:
- *Of the Java library:* standard input, output and error (`System.in`, `out`, `err`), a buffer in
  memory, text, collections, threads, `MessageDigest` and `Base64`, reflection (`Class.forName`,
  constructor, field, method), and `Runtime.halt`. No class of `java.net`, no `java.io.File` or
  file stream, no `java.nio` channel, no `ProcessBuilder` and no `Runtime.exec`.
- *Of Android:* the classes of the table of D9, with the additions the deviations above name
  (`initializeMainlineModules`, `getBannerResource`, and the implied members). Nothing else: no
  `Settings`, no `ContentResolver`, no `Instrumentation`, no `InputManager`, no logging class.
- *By reflection,* in `Shell` and nowhere else: `android.app.ActivityThread` with its
  constructor, `initializeMainlineModules`, `sCurrentActivityThread`, `mSystemThread` and
  `getSystemContext`; and the field `mContext` of the media session manager.

Call by call:

| Call | What it does | Reads only |
|---|---|---|
| `Looper.prepareMainLooper`, the `ActivityThread`, its two fields, `getSystemContext`, `initializeMainlineModules` | objects and values in the helper's own process; Android loads its own resources for the context | yes |
| `Context.getSystemService`, `getPackageManager` | gives Android's managers in the process. The TV input manager registers a callback of its own at its service when it is created | yes; see below |
| `PackageManager.queryIntentActivities` | asks which activities match the launcher intent. The `Intent` is the question; it is never started or sent | yes |
| `ResolveInfo.loadLabel`, `getActivityBanner`, `getApplicationBanner`, `getActivityIcon`, `getApplicationIcon`, `TvInputInfo.loadLabel` | read resources from the files of installed apps | yes |
| `Bitmap`, `Canvas`, `Drawable.draw`, `Bitmap.compress` | draw and encode in memory, into a `ByteArrayOutputStream` | yes |
| `TvInputManager.getTvInputList`, `getInputState`, the getters of `TvInputInfo` | ask the TV input service | yes |
| `TvInputInfo.loadCustomLabel`, `isHidden` | read a secure setting; nothing is written. Refused on most TVs (deviations) | yes |
| `ActivityManager.getRunningTasks`, `PowerManager.isInteractive` | ask the task and power services | yes |
| `PackageManager.isSafeMode` (added 2026-12-22, D8) | asks the package service whether the TV was started in safe mode. The answer is not used: the call tells whether Android's system process is there | yes |
| `MediaSessionManager.getActiveSessions`, `getMediaKeyEventSession` | ask the media session service | yes |
| `MediaSessionManager.addOnActiveSessionsChangedListener` | registers a listener at the media session service | yes; see below |
| the field `mContext` of the media session manager | a field of an object in the helper's process | yes |
| `new MediaController`, `getSessionToken`, `getPackageName`, `getPlaybackState`, `getMetadata` | ask the session's record in the system | yes |
| `MediaController.registerCallback`, `unregisterCallback` | registers a callback at the session's record in the system. The app of the session is not told and gets nothing | yes; see below |
| the getters of `PlaybackState` and `MediaMetadata`, `SystemClock.elapsedRealtime`, `Build.VERSION.SDK_INT` | values in the process | yes |
| `AttributionSource.Builder` | a value that names uid 2000 and the shell's package, for Android to check | yes |
| `System.out`, `System.err` | the helper's lines, and one line of error text | its own output |

Not called, though the classes offer it: the transport controls of a `MediaController`, its
`dispatchMediaButtonEvent`, `sendCommand`, `adjustVolume` and `setVolumeTo`; `Context.start…`,
`sendBroadcast`, `bindService`; anything that writes a setting; `checkSelfPermission` or a grant.
The dex names none of them.

What stays true beside "reads only", and a reviewer should know:
- **The helper registers listeners at system services** while it runs: one for the list of
  sessions, one per followed session (at most 8), and the one Android's TV input manager registers
  for itself. They are state of the system that belongs to the helper's process and goes with it;
  they change nothing a user or an app sees.
- **Android writes to its log on the helper's behalf**, as for any process: a warning for an
  input without a state, the stack of an error that ends the helper. On a device without a TV
  input service Android records the missing service as an error of the system (`Log.wtf` for a
  uid below 10000); every Android TV has the service.
- **The helper holds what it read in its memory**: the labels and images Android caches for it,
  the bitmaps of the followed sessions' metadata, and one encoded artwork per session.
- **Whether ART writes a file next to the dex** is not the helper's code; device check 8.12
  looks.

The classes and members against the table of D9: every row is used as the table says, with the
differences the deviations name. One row is used for less: `Looper` for `prepareMainLooper`
alone.

### Phase 3 review

Done on 2026-12-22 by a reviewer who did not write the helper, on the source as committed with the
deviations above. It is the only check the helper got before it runs on a TV: there was no device
and no emulator. What is said here about Android is read from AOSP's `frameworks/base` at
`android-11.0.0_r1`, `android-12.0.0_r1`, `android-13.0.0_r1` and `android-14.0.0_r1`, and from
scrcpy's server (`Workarounds.java`, `FakeContext.java`). A vendor's build can differ from all of
it.

**No line changed.** `testdata/lines.txt` and the version of the protocol are as they were. What a
client can see of the changes: `not-found` for the icon of an app that has none (2), no line of
what is no longer watched after the answer to a `watch` (6), and a `media` line up to 250 ms
after a read that told nothing new (5).

#### What was found and changed

1. **The icons of most apps could not be drawn.** Android's `AdaptiveIconDrawable` reads the shape
   of its mask from `ActivityThread.currentActivityThread().getApplication().getResources()`
   whenever the process has a current `ActivityThread`, and does not check the application (the
   same lines in all four versions). The helper sets the current `ActivityThread` and had no
   application, so every adaptive icon ended in a `NullPointerException` inside Android and was
   answered `failed`; Android's own default icon is adaptive as well. The helper now gives its
   `ActivityThread` an application of its own, which holds the helper's context and nothing else:
   the field `mInitialApplication`, a further member of hidden API, by reflection in `Shell`, with
   the failure ignored. scrcpy's server sets the same field. The application is made with the
   public constructor and `attachBaseContext`, so the dex still does not name `Instrumentation`.
2. **Banners and icons came at the lowest density.** The helper's process is no app: Android
   gives it no configuration of the TV, and the resources of every app it opens have an empty
   one. Asked for a drawable without a density, Android then takes the image for 160 dpi where
   the app has one and enlarges it to the display's density: an icon of 48 pixels drawn at 96,
   and a banner of 160 x 90 for an app that ships one for that density. The helper now takes the
   number of the banner or icon from the activity or the application
   (`getBannerResource`, `getIconResource`, `ApplicationInfo.banner`, `.icon`) and loads it with
   `Resources.getDrawableForDensity`: a banner at 320 dpi, where the banner of a TV app is
   320 x 180 pixels, an icon at 640 dpi, where an icon is 192 x 192. All of it is public API; it
   replaces `getActivityBanner`, `getApplicationBanner`, `getActivityIcon` and
   `getApplicationIcon`. **An app without an icon is now answered `not-found`**: before, Android's
   default icon was sent as the app's. The sentence on this in "Images (D11)" above no longer
   holds.
3. **On Android 11 a TV that hides tasks would have been told as showing its launcher.** The
   deviation above names it. Up to API 30 the helper now also looks up whether the shell's
   package holds `REAL_GET_TASKS` (`PackageManager.checkPermission`) and lists `foreground` as
   missing for lack of permission when it does not. From API 31 Android tells no task then, which
   the helper took as the sign before.
4. **The session of the media keys is asked for before the manager is changed.** Android 13 and 14
   in AOSP take any package from the shell user (`enforcePackageName` of the media session
   service returns for `SHELL_UID`), so the manager answers as Android made it. The helper asks
   that way first and replaces the manager's `mContext` only on a TV that refuses. Before, the
   field was replaced first, and no session was marked when it could not be set.
5. **An app could keep the helper reading and encoding.** The 250 ms between two lines of a
   session counted from the last line written, so a session that sets the same state or the same
   metadata again and again was read on every callback, with a scaled bitmap and a JPEG for every
   new metadata object. Now every read counts for the 250 ms. Metadata too large to unpack
   (`OutOfMemoryError`) leaves its texts out of the line; it ended the helper with code 70.
6. **A line could follow the answer to the `watch` that turned it off.** A `media` line whose state
   was read, or a check of the app in front that was under way, was written after the answer. The
   thread now decides and writes a line as one step, and the end of a watch waits for that step
   and counts. The end of the watch of the app in front is set before the answer. Android's
   callbacks still never wait for the client: the end of the media watch is told outside the lock
   they take.
7. **The build.** `build.sh` unsets `JAVA_TOOL_OPTIONS`, `JDK_JAVA_OPTIONS`, `JDK_JAVAC_OPTIONS`
   and `_JAVA_OPTIONS`: with one set, the JDK writes a line before its version, which the script
   took as the version, and which the tests of the helper's standard error would fail on. The
   version is looked for in the whole output. The rest of the script was read for differences
   between GNU and BSD tools (`sha256sum` and `shasum`, `mktemp`, `find`, `sort` under
   `LC_ALL=C`, `wc`, `sed`, `cmp`) and none was found. It gave the same dex with four patch
   versions of JDK 17 (17.0.3, 17.0.14, 17.0.18 and 17.0.21), on macOS. It was still not run on
   Linux.

The table of D9 was brought up to what the helper calls now.

#### What the review confirmed

- **The start.** The members of `ActivityThread` the helper names are there with the same names
  and types in all four versions. A program started with `app_process` is not under the
  restriction of hidden API and has a pool of binder threads, so callbacks arrive. The class
  `AttributionSource` is named in one method that Android 11 never calls. On Android 11
  `initializeMainlineModules` exists and sets nothing the helper needs; from Android 12 it sets
  what the media session manager needs.
- **Every stub** has the name, the parameters, the return type and the static or instance form
  of Android's member in API 30 to 34. Three are declared one class lower than in Android
  (`RunningTaskInfo.topActivity` is a field of `TaskInfo`; `packageName`, `name`, `icon`,
  `banner` of `PackageItemInfo`; `applicationInfo`, `getBannerResource`, `getIconResource` of
  `ComponentInfo`), which Android's runtime resolves. `getMediaKeyEventSession` is the one member
  newer than API 30 that is called directly, and it is behind the check of the version.
- **The rights.** `getActiveSessions` passes with `STATUS_BAR_SERVICE`, which AOSP's shell
  package holds in all versions; registering a callback at a session and reading its state and
  metadata are not checked. The lists of inputs and of launcher activities are not checked for
  uid 2000.
- **The end.** Every path ends in `Runtime.halt`: the end of standard input, a failed write
  (Android's runtime blocks `SIGPIPE`, so the write fails with an error), `bye`, the 90 s, an
  exception on any thread. The thread of Android's callbacks is not a daemon thread and would
  keep a process that returned from `main`; none does. While a writer waits for the client, the
  request thread waits too, reads no line, and the 90 s end the helper.

#### What a review against ADR 0012 item 2 should know in addition

- **Android starts a program of its own inside the helper's process**, once, when the helper
  first loads the system's resources: `/system/bin/idmap2 create-multiple`, on a TV whose vendor
  ships overlays of the framework's resources that cannot be turned off. It is Android's code
  (`OverlayConfig.createImmutableFrameworkIdmapsInZygote`), the same for every program started
  with `app_process`. For a uid other than root and system `idmap2` skips every overlay and
  writes nothing (`UidHasWriteAccessToPath`). The helper's own view of the system's resources is
  therefore without these overlays, which touches the shape of adaptive icons at most.
- **The helper reads the APK files of apps itself** when it loads a label, a banner or an icon:
  `PackageManager` opens them in the helper's process. No code of an app is loaded or run.
- **`checkPermission` looks a right up.** It asks for none and grants none.
- **The application object** of (1) is an object in the helper's process. Nothing is started.

#### What is still most likely to fail on a TV

In the order of how likely and how much it costs. Each names what `atv-probe adb helper` shows.

1. **A vendor's build that refuses the shell user a call.** Media sessions (`info` lists
   `media:no-permission`), tasks (`foreground:no-permission`), the launcher's activities. The
   fallback is the shell query; only a report tells.
2. **The context cannot be made** on a build that changed `ActivityThread` or what the system
   context needs: `info` ends as unavailable with exit code 71 and one line of error text that
   names the exception. scrcpy's server sets two more members of its `ActivityThread` than the
   helper: from Android 12 a `ConfigurationController`, which its source says some Samsung
   devices need to give a system context at all (the text would name a `NullPointerException` in
   `getConfiguration`), and `mBoundApplication.appInfo` with the shell's package, for code that
   asks for the package of the process. Neither is added: both are further hidden API, AOSP needs
   neither on the helper's paths, and the one vendor named makes no Android TV. The error text
   of a report says which one a TV needs.
3. **Images.** Drawing a drawable of another app in a process that is no app is the least proven
   part: scrcpy loads labels this way and no images. `image … kind=icon` answering `failed` for
   many apps means (1) does not hold on that build. A banner that looks coarse or is 160 x 90
   means it was over 128 KiB as PNG at 320 x 180 and was drawn again at half the size: a banner
   that is a photo can be. Whether the limit or the format of banners changes is open.
4. **The resources of an app are read without the TV's configuration** apart from its language,
   which Android takes from the system's locale, and the density of (2). A label, banner or icon
   that an app defines only for `television`, for a screen size or for landscape is not found:
   the label is then the default one or the name of the class, the image is answered `failed`.
   Giving the process the TV's configuration needs further hidden API
   (`IActivityManager.getConfiguration`, `ResourcesManager.applyConfigurationToResources`); it is
   not done.
5. **`apps` on a slow TV with many apps.** Each label opens an APK. The answer is written when
   all are read, and the client waits 30 s for it. `atv-probe adb helper apps` tells the time.
6. **A TV with more than one Android user** (a children's profile is one). The helper runs as
   user 0 and asks for that user's media sessions; the shell query asks for all users. `watch`
   shows no session while the shell query shows one.
7. **The screensaver.** From Android 11 a screensaver is an activity; it is the app in front
   while it shows, with `interactive=1`. `watch` shows it.
8. **The labels the user gave the inputs** stay out (`custom`, `hidden`), as the deviation above
   says. A shell query of the two secure settings would give them without the helper.
9. **Memory.** A list of many apps, or many images in a row, opens many APKs before Android's
   garbage collector frees them; a 32-bit process has the address space of one. Device check
   8.13.
10. **Android's system restarts while the helper runs** (a crash of `system_server`; the ADB
    daemon is not restarted with it, and over Ethernet the connection can stay). Every call of
    the helper then fails (`foreground` answers `failed`) and no callback arrives any more, but
    the helper does not end: a client that only watches media hears nothing and is not told.
    Whether the helper ends itself when a call tells that the system died
    (`DeadSystemException`), so that its owner starts it again, is open. *Decided on 2026-12-22:
    it does, with exit code 69 (D8, "Review fixes and records"). That a TV behaves as described
    here is still not seen on a device.*

#### Left as it is, for the maintainers

- `button=1` could be told on Android 12 too: `getMediaKeyEventSession()` is there without a
  package and needs `MEDIA_CONTENT_CONTROL`, which AOSP's shell package holds from Android 12. It
  is not public API on API 31 and 32, so it stays behind API 33.
- The listener of the session list is not taken away when a watch ends; Android drops it with
  the process.

### Phase 4

Recorded on 2026-12-22 while building the helper's client (tasks group 4); ordered by design
item. The client has run against the simulated device's scripts and against the lines of
`tools/adb-helper/testdata/lines.txt`, not against a TV and not yet against a simulated helper
that answers (phase 5). These change what is seen from outside:
- *A caller sees* `Event::Missed`, and loses events instead of holding the helper back while an
  answer is awaited (D15), now in the spec delta; `Helper::close(&self)`; a start report
  (`Helper::started`); and `Requests::separated`.
- *A TV sees* nothing the design does not say.

- **A full event queue holds the helper back only while nothing is asked of it (D15, task 4.5).**
  The design lets the task stop reading whenever the queue of 32 is full. That cannot hold
  without a limit: the helper answers under the one lock of its output, so a helper whose output
  is not taken cannot answer either, not a caller's request and not the client's `ping`; after
  30 s the machine would end it for not answering, and after 90 s without a line read it would
  exit by itself. And a caller that waits for a request in the task that takes its events would
  wait for ever. So:
  - while no answer is awaited (no request of a caller in flight, no `ping`, no close), a full
    queue stops the task from reading, as designed: nothing is lost, and the helper coalesces;
  - while an answer is awaited, the task reads on, and an event that finds the queue full is
    dropped and counted. The count is delivered as `Event::Missed(n)` before the next event, as
    soon as there is room. A caller that gets it forgets the sessions it knows and calls
    `watch` again; the helper then writes the current state of what is watched (D12).

  A caller that takes no events for more than 30 s therefore may miss some (the `ping` is an
  awaited answer) and is told. No memory grows in either case: one event is held, the rest of
  one message of the TV waits unread, and the TV sends the next only when that one is taken.
  Dropping `Events` discards the events without holding anything back; the requests go on.
- **The machine hands out one event at a time (D15, task 4.4).** `Machine::receive(&mut bytes,
  now)` takes lines from the front of the bytes up to and with the first line that gives an
  event, and leaves the rest to its caller. That is what lets the layer hold one event and stop
  reading, instead of queueing every event of a message that holds many.
- **The form of the helper's lines is read strictly; what the TV says in them is not (D10, D15,
  task 4.2).** The line between the two, drawn after the review of 2026-12-22:
  - *The form, and what the helper writes of its own, ends the helper as a protocol error:* a
    line of an unknown kind, a missing key or one twice, a value that is not encoded as a value
    is, a number or a flag outside its range, a hash, a word of the protocol, a capability named
    twice or not at all, an image whose pixels exceed the box of its kind or whose kind does not
    go with its format, a size of an image or of artwork outside 1 to 128 KiB, a `data` line
    with no byte or more than 6144, and Base64 that is not canonical.
  - *What the helper passes on from Android or an app never ends it:* a text over 200 characters
    is cut (Bounds) and a control character in it becomes a space, as in the shell's queries; an
    `app`, `input` or `media` line with a package, an activity or an identifier that is no name
    (the deviation of Phase 3, "A name the client would not take") is left out and counted
    (`Helper::unread`), and its entry still counts for the most entries of its list and for the
    number at its end; an app in front without both names is none; an address of artwork that
    is none is left out of its session. The helper filters the same way, so this is for a line
    of a helper that does not.
  - Lenient as before: unknown keys are skipped; numbers Android defines and may extend
    (playback state, input type and state) are kept as they are.

  The helper's version in the greeting is at most 32 characters of letters, digits and `.+_-`,
  so it can be logged (D17).
- **Further protocol errors than the design lists (D15, task 4.4).** Also ended as a protocol
  error: a second greeting; a line of a kind its request's answer does not have (an `app` in the
  answer to `inputs`); a list whose `ok` names another count than it has; an `ok` to
  `foreground` without the app; an image of another kind or hash than asked for, announced
  twice, with bytes before its announcement, or with fewer bytes than announced at its end; an
  `error` in answer to the client's own `ping`. An `error` line ends its request at any point of
  the answer, also after a part of a list or an image.
- **A first line that is not a greeting is "ended", not "unavailable" (D15, D16).** The table of
  D16 puts "a line broke the protocol" under "ended" and does not name this case; the machine
  follows the table. `Helper::start` therefore can fail with the kind "ended", and writes the
  file again only for a process that exited before its greeting, as designed. If a TV shows a
  line before the greeting (a warning of `app_process` on standard output), "unavailable" would
  serve an owner better; device check 8.7 will tell.
- **The kind of an input is worked out by the client (D10, D12).** The helper sends Android's
  type number; the client makes `InputKind` of it with the rule of the shell query (type 1007
  with a parent is a device behind HDMI; type 0 is a tuner when its identifier ends in a
  hardware number, else an app's input), so both sources give the same kinds. The number is
  kept in `TvInput::type_number`.
- **A missing capability is refused without a line written (D15, D16).** The machine answers
  "unsupported" from the greeting; `watch(media, foreground)` needs each capability it asks
  for, `artwork` needs `artwork`. `watch(false, false)` needs none.
- **The client's `ping` is not one of the 4 requests in flight, and an abandoned request keeps
  its place (D15).** A request whose caller dropped it before the task took it is not made.
  Once its line is written there is nothing in the protocol to take it back: the helper answers
  it, the answer is discarded, and its place is free then. A helper that does not answer it is
  ended after 30 s like any other.
- **Closing (D15, D16).** `Helper::close` writes `bye`, gives the helper 2 s (`CLOSE_TIME`) to
  exit, and closes the stream; the requests in flight end as "closed". It takes `&self`, since
  a request that waits borrows the helper: with `close(self)` the scenario "the owner closes the
  helper while a request is open" could not be written. Dropping the `Helper`, or the future of
  `start`, closes the stream at once and writes nothing. Whatever a helper does after it was
  asked to exit, it ends as "closed".
- **`Helper::start` cannot know `shell_v2` from `Requests` (D15).** `Requests::separated()` is
  added to the client (`client.rs`, three lines): the feature of the TV's connection, so the
  start is refused before anything is sent, as the spec says. `remove` sends nothing on such a
  TV either.
- **The check and the cleanup around the file (D15).** The file counts as there only when
  `test -s` ends with 0; every other answer writes it. The cleanup after a write is best effort:
  when it fails the helper is started all the same, since files of other versions only take
  room. The file is written again for one case only, a process that exited before its greeting;
  the cleanup runs after that write too.
- **A write that fails ends the helper (D15, D16).** A line the TV does not acknowledge in the
  client's 30 s closes the stream; the helper ends as "ended" with the client's error inside
  (`Ended::Stream`), or as "connection" when the error is one that ends the connection. A write
  the connection refuses as busy is tried again every 100 ms, within the request's 30 s. Since
  both limits are 30 s and the answer's begins first, a line that is not acknowledged is told as
  a request without an answer (2026-12-23).
- **A TV that pauses keeps its helper (D15, `adb-protocol` D9; #292, 2026-12-23).** The limits
  were 10 s for the acknowledgement of a line and 15 s for an answer, both shorter than the 25 s
  of silence after which the connection is lost. A Philips 48OLED806 sent its events up to 9 s
  late again and again, and in a longer pause the `ping` was not acknowledged in 10 s: the helper
  was ended after 760 s, while the connection did not count as lost yet. Whether that pause would
  have passed is not known. Both limits are 30 s now, checked
  against the connection's when the crate is built: a silent TV is judged by the connection alone,
  and a helper is ended when it does not answer while the TV does. A helper that hangs is noticed
  15 s later for it. The driver starts an ended helper again only three times in a row, so on a
  worse network it would have lost what the helper tells until the next connection.
- **Further bounds (Bounds).** 8 requests may wait for the task (`REQUEST_QUEUE`; a further one
  is "busy"), next to the 4 in flight; 2 s for a helper that was asked to exit; the helper's
  version text of 32 characters. The rows are in the crate doc's table with their constants.
- **`helper::remove` has its own error (D15).** `RemoveError::Failed { exit_code }` when the
  TV's `rm` fails, `Client(Error)` otherwise, as the queries do it.
- **The types (D15, D16).** `HelperError` is `Connection(Error)`, `Unavailable(Unavailable)`,
  `Ended(Ended)`, `Request(RequestError)` or `Closed`, with `kind()`, `exit_code()` and
  `error_text()`. `RequestError::Rejected` is the helper's `unknown` and `bad-request`: a fault
  of the crate, which the design's table does not list. The error text is an `ErrorText` whose
  `Debug` shows its length only. `Event::Media` carries the session in a `Box`.

### Phase 5

Recorded 2026-12-22 while building the simulated helper and the end-to-end tests. None changes
what the spec deltas say. The client, the simulated helper and the examples of `lines.txt` agree:
no test found an error in the client.

- **The helper belongs to the simulated device, not to a script (D18).** It is given to the
  device with `SimulatedAdb::set_helper(HelperConfig)` and is neither a `Script` nor a field of
  `AdbConfig`: the check and the removals are commands of the device, and what the TV shows is
  shared by every run of the helper. `change_helper` and `set_helper_fault` change the TV and the
  helper while it runs, next to the timed steps, so a test needs no clock to order what happens.
  A device without a helper answers its command as before, with exit code 127; a command a test
  scripts itself still comes first.
- **A dex that is not the client's ends the process with exit code 1 (D18).** What a TV's
  `app_process` does with such a file was not seen on a TV; the client only needs an exit before
  the greeting.
- **The timed steps count from the first `watch` that asks for something (D18)**, not from the
  start: the time a start takes is not the test's. They are taken once, for the device.
- **"It stops answering" answers late when it is taken back (D18).** The fault holds the answers
  in their order while the events go on. The test of the 8 dropped events needs that.
- **"Another version" is no fault but a value** (`HelperConfig::protocol`).
- **Events are held back sooner than on a TV (D12, D18).** The simulated helper writes an event
  only when the client has acknowledged what it wrote before, and then the newest state. Answers
  are written at once. A TV is expected to behave otherwise, which is inferred from how Android
  works and was not seen on a device: the helper's writes block only when the pipe to the TV's
  ADB service (64 KiB) and the service's buffer are full, so a client that reads again first
  gets a long run of states that are out of date, and the newest state of each session only
  after it. The simulated helper so shows the helper's rule (one pending line per session) and
  not the delay before it sets in; the module doc of `adb_client::helper` says what a caller
  sees on a TV. (Corrected after the review of 2026-12-22: the text said "as on a TV".)
- **40 changes are 8 sessions that change 5 times (task 5.3).** The helper reports at most 8
  sessions, so a burst of 40 lines at once, as the scripts of phase 4 write it, cannot come from
  a helper. The tests wait for each round to be written before they make the next change.
- **`log.rs` holds two tests that share the subscriber (task 5.5).** The list of the shell's apps
  is not logged as `Debug` by the test: a component is an identifier that `Debug` prints, and D17
  keeps the crate, not its caller, from logging the list.
- **Every scenario of `adb-device-info` had its test already (task 5.4).** "The TV's clock cannot
  be read" is `the_clock_of_the_tv_cannot_be_read`; the others carry the scenario's name.

### Phase 6

Recorded 2026-12-22 while building the commands of the probe (tasks group 6) and the query for the
user's labels of inputs (task 1.8).

- **A fifth query, `input_labels` (D2, D20, task 1.8).** The helper cannot read the labels the
  user gave the inputs, nor which inputs the user hid (Phase 3); the shell can. The query prints
  both secure settings, each after a line with its name: `echo labels; settings get secure
  tv_input_custom_labels; echo hidden; settings get secure tv_input_hidden_inputs`, with 256 KiB
  and 10 s as the others. The row of D20 that left this out no longer holds.
  - *The form is from AOSP*, read on `android-11.0.0_r1`, `android-12.0.0_r1` and
    `android-14.0.0_r1`: the class `TvInputSettings` inside
    `media/java/android/media/tv/TvInputInfo.java`, the same text on all three. Entries are joined
    by `:`, an identifier and its label by `,`, each encoded by `Uri.encode`, which leaves letters,
    digits and `_-!.~'()*` as they are. `settings get` prints `null` for a setting that was never
    written and reads the user account the TV shows. Two Sony TVs with Android 12 print this form;
    another vendor's settings app may keep the labels elsewhere: device check 8.9.
  - *Unrecognised* is also an output in which only one of the two can be read: else a caller
    would show "nothing hidden" for a setting that failed. An identifier has to begin with
    `<package>/`, which tells an entry from an error text on a TV without `shell_v2`.
- **The user's labels are part of `adb inputs` and `adb helper inputs`, not a command (D19).** A
  tester pastes one output with kind, port, device, the TV's label and the user's. A TV on which
  the labels cannot be read gets a line that says so, and the inputs are listed.
- **`adb input` and `adb launch` run the command lines of `core::launch` themselves (D7, D19).**
  D19 wants the TV's answer printed, and `launch::show_input` and `launch::open_app` return only
  whether it started. The command, the time limit and the reading of the answer are the crate's.
  An answer "not started" ends the command with an error, without the query after 2 s. A query
  after it that is not recognised is a note: the TV took the command.
- **`helper banner` has `--activity` (D19).** Without it the helper gives the image of the
  application, and an app may have a banner at its activity only. `helper apps --banners` asks
  with the activity, and prints it for this option.
- **`--out` of `helper banner` is not overwritten**, as the files of `--banners` and `--artwork`
  are not; an existing file is refused before the TV is connected to. A file that holds the same
  image counts as "there already".
- **File names (D19)** are `<package>-<banner|icon|artwork>-<hash>.<png|jpg>`, with the characters
  that `shield apps --banners` allows, and `_` before a name Windows takes for a device
  (`con.example`, `com1.example`).
- **`helper watch` runs until Ctrl+C without `--seconds` (D19)**, `adb watch` for a time. Device
  check 8.12 is about Ctrl+C, so the probe takes it, asks the helper to exit and closes. That uses
  tokio's feature `signal`; its crates were in `Cargo.lock` before, and none was added. Artwork is
  asked for one at a time next to the events, so a transfer does not delay a line.
- **After missed events the probe asks for the state again** with a second `watch`, as the
  deviations of Phase 4 leave it to the owner of the helper.
- **A missing capability ends a command without an error**, with the helper's word, what it means,
  and the command of the shell to use instead.
- **`14-input-labels` of `report` is the query of task 1.8**, with both settings; D19 names the
  first one only. So a report holds what the parser reads.
- **Control characters in texts of the helper become spaces in the output.** The helper's texts
  are not cleaned as those of the shell queries are, and a title must not steer the terminal.
  *Since 2026-12-22 the client cleans them too; the probe keeps its own replacement.*
- **The helper's error text is printed only when it ends before its greeting (D19)**; for a later
  end the probe prints the exit code. *Changed on 2026-12-22: it is printed for every end of the
  helper's process that has one ("Review fixes and records").*

### Review fixes and records

Recorded 2026-12-22, after an independent review of the change (it read the code of phases 1 to
6) and with phase 7. Each item names the finding of the review it answers (I1 to I4 the
important ones, M1 to M13 the minor ones) and what holds now. The texts above that no longer
held were changed in place and say so.

#### The decisions of the maintainers, 2026-12-22

1. **The helper stays read-only in this version.** Acting may come later; the protocol is
   prepared (Open Questions). ADR 0012 item 2 is unchanged.
2. **`adb-features` does not wait for the device checks on the Sony and Philips TVs**: best
   effort now, adapted when the feedback of users comes in.
3. **Android 11 and later is the supported range for now.** Reports from Android 8 to 10 are
   welcome and are not asked for.
4. **The helper exits when Android's system process is gone** (D8; item 10 of "Phase 3 review"
   was open).

#### What changed in the line protocol

The version stays 1: no kind and no key was added, and every line a helper of this change wrote
before is still read. What changed is which lines the helper writes, and how the client reads
some it did not take before.

- **The helper writes less** (I1): no `app` whose package or activity holds white space, a `/`
  or a control character; no `input` and no `media` whose identifier or package holds a control
  character; a `parent` with one is left out of its line; an app in front without both names is
  `package= activity=`; no `art` and `art_size` for artwork without a byte; no `art_uri` with a
  control character. Before, its only rule was "1 to 255 bytes".
- **The client reads more** (I1, I4): the lines above, from a helper that does not keep the
  rule, are left out and counted or read as none, where they ended the helper as a protocol
  error. A text keeps no control character.
- **The client reads less** (M11): an `image` line whose format is not the one of its kind is a
  protocol error. No helper wrote one.
- **`testdata/lines.txt`**: three paragraphs under "What the examples fix" say the rules, and
  nine examples were added, all with the mark `<~` (a line the client reads and no helper
  writes): two `foreground` events and one `ok` of `foreground` with a package and no activity,
  or with names that are none, read as no app in front; two `app`, two `input` and one `media`
  line with the new special value `left_out = true`, which the client leaves out; one `media`
  line with control characters in its title and its address, read with spaces in the title and
  without the address. The Java tests read every example's kind and write only `<` lines, so
  none of them is written by the helper; the Rust test reads all nine.
- **A further exit code**, 69, with one line of error text (D8).

#### Important findings

- **I1, the client ended the helper for lines the helper wrote.** A package in front without an
  activity the helper took (`- foreground package=com.example.tv activity= interactive=1`), an
  app or an input with a space, a `/` or a control character in its name, and artwork of size 0
  were written by the helper and were protocol errors for the client; the simulated helper
  emptied both names and so hid it. On a TV with one such app the helper ended at every start.
  All three sides changed: the helper filters with the client's rule (Phase 3, "A name the
  client would not take"), the client draws the line between the form of a line and what the TV
  says in it (Phase 4, "The form of the helper's lines is read strictly"), and the simulated
  helper imitates the helper after its fix. What a helper that does not filter writes is played
  to the client by a script (`tests/helper_client.rs`). A new requirement of the spec says it:
  "Names and texts of the TV are checked and do not end the helper".
  - *An entry that is left out still counts*: for the 512 apps or 64 inputs of an answer and
    for the number at its end, which is the number of lines the helper wrote.
  - *`Helper::unread`* counts what was left out since the start. The log names the kind of the
    line and the count, nothing of the line (D17).
  - *A `media-gone` can follow a session that was never told*, since its `media` line was left
    out. A caller ignores the end of a session it does not know.
  - *What stays a protocol error* in a `media` line: `art` without `art_size` or the other way
    round, and a size outside 1 to 128 KiB. They are numbers the helper makes, not names of
    the TV.
- **I2, the title of a media session with a long description** (D4, Phases 1 and 2). The shell's
  query cuts a description that goes on over further lines at its first two `, `, and one that
  ends with its line at its last two as before. The fixture `media-shield-lines` now gives the
  title and the subtitle of the report. The cut is still a guess; D4 says where it fails.
- **I3, an error of the client that passes, during the start, was "unavailable"** (D16).
  Busy, not open yet and no answer in time are `Ended::NotStarted`, of the kind "ended". The
  review proposed "request: busy" for the first two. It was not taken: that kind says that the
  helper stays, which is not so after a start that failed, its text would be wrong for a
  connection that is not open yet, and one rule for all three is simpler for the owner: after
  "ended", start again with a limit and a delay. `Unavailable::Start`, which D16 did not name,
  is in its table now, with `Unavailable::Install`.
- **I4, texts and identifiers of the helper kept control characters.** A text gets a space for
  each, as in the shell's queries; an identifier with one is left out (I1). The property test of
  the helper's messages draws its values from every character, control characters included,
  and asserts it. In the shell's queries an identifier with a control character was kept; it
  is dropped there too, and the result says truncated.

#### Minor findings

- **M1.** `Input::ErrorText`, `Output::Write`, `Words` and `Fields` have a `Debug` output
  written by hand: sizes, and the kind of a line the crate writes.
- **M2.** The lines of an app's description are skipped before the heading of a session and the
  line of the media keys are looked for. What still gets through is in D4.
- **M3.** A list of inputs without entries is "no inputs" whatever follows it. The review
  proposed to count as unread only a line that holds `: info:`. Not taken as such: a list whose
  entries have another form would then be "no inputs" instead of "not recognised". The list
  ends at the first line that is not indented deeper than its heading, which Android's print
  gives, so an unknown section after it is none of its entries, and entries of another form
  still make the query "unrecognised".
- **M4.** While the events are not taken and nothing is asked, the end of the connection is
  seen at once: the task watches the connection while it does not read the stream. The end of
  the helper's process is still seen only with the next read (the caller takes an event, asks,
  or the `ping` after 30 s): the TV tells it behind the output that waits, and nothing else
  tells it. The exit code can be lost when the write to a process that is gone fails before
  the TV's end of the command arrives; the task reads the stream before it looks at a write, so
  this needs both to arrive in the wrong order. Not changed; the module doc of
  `adb_client::helper` says both.
- **M5.** "Events are held back as on a TV" (Phase 5) was not how a TV is expected to behave;
  the text, the module doc and the simulated helper's doc are corrected, and say that it is an
  inference.
- **M6.** `Events::recv_with_time` returns an event with the time the task took its line from
  the connection, as `tokio::time::Instant`. It is a method next to `recv` and not a field of
  the event or of the session: a session is a value of the protocol that the tests of both
  sides compare, and the machine has no clock of the layer. The time is later than the line was
  written by what the line waited, on the TV or in the connection; the doc of the method says
  how a caller gets the position exactly all the same.
- **M7.** The doc of `helper::remove` says that it runs one `rm` and ends no helper.
- **M8, task 7.2.** The crate's documentation has a table of the bounds of the queries and the
  switches, and the rows of the helper that were missing (`DATA_MAX`, `VERSION_MAX`,
  `ADDRESS_MAX`, `SESSION_MAX`, the identifiers). Every constant a row names was looked up.
- **M9.** `Capability`, `Missing`, `ImageKind`, `ImageFormat`, `Category` and `Launched` are
  non-exhaustive, and so are `HelperInfo` and the results of the queries (`Apps`, `Foreground`,
  `Inputs`, `TvInput`, `InputLabels`, `InputLabel`, `Media`, `MediaSession` of `core::query`).
  `Capability::ALL` is a slice, so its type does not change with a further capability.
  - *Not marked*: the values of the helper's messages (`App`, `TvInput`, `Foreground`,
    `MediaSession`, `Artwork`, `ImageHeader`, `Image`, `Done`). The test that reads every
    example of `lines.txt` builds them outside the crate to compare, and so does a test of the
    probe. The crate is used only inside this workspace, where a new field is a compile error
    in the same change.
  - *No function that joins an input from its three sources.* Which label wins and whether a
    hidden input is offered are rules of the driver; the notes for `adb-features` (Open
    Questions) say what there is to join and how the probe does it.
- **M10.** After an exit code of the helper's own before the greeting (69, 70, 71) the file is
  not written again: it is the helper. The codes are constants of the crate.
- **M11.** The header of an image is checked for the format of its kind.
- **M12.** Events that were dropped, and the one that waited for room, are told as
  `Event::Missed` before the end of the helper. `Events` tells it when its queue is empty and
  the helper has ended, so the end does not wait for a caller that takes no events.
- **M13.** The cleanup after a write keeps `<path>.tmp` of the version it installs: it may be
  the file another client writes right now. One that a write left is replaced by the next
  write of that version and removed by the removal.
- **The time of the helper's tests.** `skip` gives a round trip of the connection 50 ms of real
  time for each 4 s it lets pass; it was 20 ms. A condition to wait for instead was not found:
  the round trip is the connection's own and no test sees it.

#### The probe

- **The helper's error text is printed for every end of its process**, before or after the
  greeting (D19, Phase 6 said only before): the reason of exit code 69 is in it.
- **A line says how many entries or events were left out** (`Helper::unread`), with the request
  to report it.
- **`adb input` and `adb launch` still run the command lines themselves** (Phase 6). The review
  asked whether `Launched` should carry the TV's answer, for one code path. Not done: `Launched`
  is a decision that is copied and logged, and the answer is output of a command, which the
  crate hands out only as `CommandOutput` and never logs (D17). The probe uses the crate's
  functions for the command line and for reading the answer, so both paths decide alike.

#### When Android's system process restarts (D8, D16)

- **In the helper:** `core/Gone` tells a `DeadObjectException` in an error or its causes, by the
  name of the class, since that package is compiled without Android; so no stub of the two
  exceptions is needed, and the pretend Android of the tests has them. Every place that takes
  an error of Android as the failure of one call asks it first: the request loop, the check of
  the app in front, the read of a session, the lists of apps and inputs, the calls of the media
  session manager, the try of each capability at the start, and the handler of an error nobody
  caught, which also covers Android's callback thread.
- **One call was added**, `PackageManager.isSafeMode`, with each `ping`: it is in the table of
  D9 and in the table of the review against ADR 0012. It reads, and its answer is not used.
- **In the client:** exit code 69 is "ended" also before the greeting, and is never followed by
  writing the file again. The probe prints the error text.
- **Not simulated by itself:** the simulated helper has the faults "exit before the greeting"
  and "exit after a number of lines" with any code, which the tests use with 69.
- **Open:** how long Android takes to start again, and what a helper gets that is started
  meanwhile (a start without a context, 71, is "unavailable" and not tried again on that
  connection). Only a device tells; device check 8.16.

#### The public API of `adb-client` since phase 4

New: `Helper::unread`, `Events::recv_with_time`, `Ended::NotStarted`, `EXIT_SYSTEM_GONE`,
`EXIT_ERROR`, `EXIT_NO_CONTEXT`, `ImageKind::format`, and in the core `Message::Unread`,
`Machine::unread` and `is_helpers_own`. Changed: `Capability::ALL` is a slice; the enums and
structs of M9 are non-exhaustive; `Input`, `Output`, `Words` and `Fields` print sizes;
`Foreground::activity` is none for a package without an activity; an exit with code 69 before
the greeting is `Ended::Exited`; `Events::recv` can return `Event::Missed` before the end; the
cleanup command keeps one more file.

#### After the first device checks

- **An app is opened by its activity, always (D7, 2026-12-22).** `app_command` takes the activity;
  `launch::find_activity` asks the TV for it when the caller has the package alone, with the query
  of D6 or the same one for a phone's launcher (`apps::PHONE_QUERY`). `Launched::NoActivity` is
  new, and `launch::open_app` returns a `QueryError`, as the query can fail.
- **An archived app is in the TV's launcher too.** On the onn, Android 14 lists the apps it
  archived to save space with the activity `com.google.android.archive.ReactivateActivity`. Opening
  one (Disney+) downloads and installs the app again, with the Play Store in front meanwhile. How
  the driver shows and opens them is for the change `adb-features`.

#### Showing an input on Philips and Sony TVs

Recorded 2026-12-22, from the reports to version 0.10.0 of the probe (#292, #49; tasks 2.4, 2.5,
6.6). D5, D7 and D19 were changed in place.

- **`Passthrough` keeps its name in the crate**, since the driver uses it; the probe calls it
  `address`, and takes `passthrough` too.
- **`show_input` stays one method**, without a next one. `show_input_by` takes the list, so a caller
  can put in what it knows, and returns `InputShown` with the method that was used.
- **A sixth query, `product`.** The connection tells the model and not the manufacturer, which is
  the surer sign of a Philips TV. A caller that has both from the Android TV Remote connection does
  not need it (`Product::new`).
- **The probe asks for the list of inputs also for a whole identifier** with `auto` and `key`, for
  its port. If the TV does not give the list, or not this input, it goes on without the port.
- **The probe runs the methods itself**, as before, because it prints each answer; the order and
  the rule for the next one are the crate's (`input_methods`, `tries_next`).

#### Records of phase 7

- **ADR 0012** was edited in place (it is not released yet): item 3 names the end when
  Android's system process is gone, item 4 says for what API that is not public is used (a
  context as the shell user with the application object Android's icons need, and the package
  named to the media session manager on a TV that asks for it), and the costs name what
  Android's own code does inside the helper's process. ADR 0011's amendment and the index row
  fit what was built and are unchanged.
- **`THIRD-PARTY-LICENSES.md`** does not change: no crate was added (task 7.4, checked with the
  command of CI). `tools/adb-helper/README.md` names the build tools and their licences, the
  exit codes and the rule for names.
- **`traceability.md`** has rows for "Events the caller does not take are bounded", "The labels
  the user gave the inputs are read" and the new requirement of I1.
