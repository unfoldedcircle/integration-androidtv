# Proposal

## Why

The change `adb-protocol` built the client of a TV's ADB service: it runs commands on a TV, and
nothing more. The first reports of users are in (#292: a Sony TV on Android 12, a Philips TV on
Android 11, two Hisense TVs on Android 14; the maintainers' SHIELD on Android 11 and onn 4K Pro on
Android 14). They show what the driver can get from a TV over ADB, and what it cannot get from
the TV's shell alone:

- The shell tells the app in front, whether the TV is awake, the media sessions with state,
  position and a title, the TV's inputs with their HDMI ports and the input being shown, and the
  activities of the launcher. Its output differs between Android 11, 12 and 14.
- The shell does not tell the name or the banner of an app, the label of an input, or the
  duration, artist, album and artwork of what plays; one TV printed no title at all for a playing
  video. And the shell has to be asked again and again: it reports no change.
- An HDMI input is switched with one command of the shell, where the Android TV Remote protocol's
  input keys are ignored (#49).

ADB is a much requested function. This change gives the driver change `adb-features` everything
it needs from the crate `adb-client`, checked on TVs with `atv-probe` first.

## What Changes

- **Queries of the TV's shell** in `adb-client`: the app in front with the TV's wakefulness, the
  media sessions, the TV's inputs (kind, HDMI port, state, the name of a connected CEC device, the
  input being shown) and the launcher's apps. Each is one fixed, read-only command and a parser
  without I/O that reads the print forms of Android 11, 12 and 14. They work on every TV with ADB
  and are the fallback where the helper cannot run.
- **Switching**: an input is shown by its identifier (the passthrough address of Android's TV
  input framework), and an app is opened by its package and activity. The command lines are
  built by typed functions. TVs of Philips and Sony get a way of their own to show an input, with
  the plain address after it: the TV's own TV app, and on Sony then the key of HDMI 1 to 4.
- **A helper program on the TV** (`tools/adb-helper/`, Java, one dex file of some tens of KiB):
  started over ADB as one long-running command, it answers requests and pushes changes as lines
  of text.
  - Requests: the installed TV apps with their names; the banner or icon of an app; the inputs
    with their labels; the app in front.
  - Pushed: the active media sessions with state, position, title, artist, album, duration and
    artwork; a change of the app in front, and whether the TV is in use.
  - It only reads. It opens no network connection, writes no file, and ends when its connection
    ends. It runs as the shell user of ADB, with the rights that user has.
- **The helper's client** in `adb-client`: the dex is part of the crate, installed on the TV as
  one file named by its hash, started, greeted with a version check, and used through typed
  requests and events. The helper reports what it can do on this TV; a caller uses the shell
  query for what is missing. A helper that ends is reported; the client never starts it again by
  itself.
- **The build of the dex**: it is committed with its source, so `cargo build` needs no JDK. A
  script builds it with a pinned JDK and a pinned, checksum-verified `d8`, without the Android
  SDK; CI builds it again and fails on a difference.
- **A simulated helper** in the test crate `fake-tv`, for end-to-end tests.
- **`atv-probe adb`**: `foreground`, `media`, `inputs`, `apps` (the shell queries), `input` and
  `launch` (switching), and `helper info|apps|banner|inputs|watch|remove`. Version 0.10.0; the
  methods to show an input came with 0.10.1.
- **ADR 0012**: a helper program runs on the TV; what it may do and how it is built, committed
  and verified. ADR 0011 is amended: the helper's file is the one file the driver writes on a TV.
- **Records in `adb-protocol`**: the three community devices under its device checks, and what
  they mean for the driver change.

Not in this change: anything in the driver (`adb-features`), ADB over TLS, Fire TV, keys over
ADB other than those of HDMI 1 to 4, the choice of an audio output, and any change the helper could make on a TV (design D20).

## Capabilities

### New Capabilities

- `adb-device-info`: what a TV tells and does through commands of its ADB shell, without a helper.
  Covers the app in front and the wakefulness, media sessions, inputs and the input being shown,
  the launcher's apps, showing an input, opening an app, and the bounds of these queries.
- `adb-helper`: the helper program on the TV and its client. Covers its file on the TV, its start
  and greeting, what it may do, how it ends, its capabilities, apps with names and images, inputs
  with labels, the pushed app in front and media sessions with artwork, the bounds of its lines
  and images, and how its end is reported.

### Modified Capabilities

None. `adb-protocol` is not archived yet and is not changed: the queries and the helper use its
commands, its long-running command and its file write as they are.

## Impact

**Integration API.** None. The crate does not speak the Integration API and does not depend on
the SDK; no Integration API message or API version is involved.

**Stored data and upgrades.** Nothing the driver stores changes; the driver is not touched.
`atv-probe` stores nothing new. On a TV, the helper is one file in `/data/local/tmp`, written
only when a caller starts the helper, replaced by a newer version and removable by a command.

**New dependencies.** No crate is added: the lines of the helper are read by the crate's own
code, the hash of the dex comes from `aws-lc-rs`, which `adb-client` already depends on.

Build tools, used only to build the dex and never shipped:
- A JDK 17 (Eclipse Temurin, GPL-2.0 with the Classpath Exception) for `javac`.
- `com.android.tools:r8` 9.6.3 from Google's Maven repository (BSD-3-Clause; the jar bundles
  libraries under Apache-2.0, BSD-3-Clause and MIT) for `d8`. Downloaded into a cache directory
  and verified by its SHA-256.
- In CI, the GitHub action `actions/setup-java` (MIT).

The Android SDK is not used. The helper is compiled against stubs of the few Android classes it
calls, written by hand from the public API reference and not shipped (design D9).

**Code.**
- `crates/adb-client`: the modules `query`, `launch` and `helper` with their parts without I/O
  under `core`, the committed dex under `assets`, tests and fixtures.
- `tools/adb-helper`: the helper's source, the stubs, the build script.
- `crates/fake-tv`: the simulated helper.
- `crates/atv-probe`: the new `adb` commands, README, version 0.10.0.
- `.github/workflows/ci.yml`: a job that builds the dex and compares it.
- `docs/adr`: ADR 0012, the amendment of ADR 0011, the index row.
- `openspec/changes/adb-protocol`: device notes of #292 in `tasks.md` and `design.md`.

**Systems.** None. Nothing is sent to the internet at run time. The build script downloads the
`r8` jar once.

**Licences.** The helper is the project's own code under MPL-2.0. It holds no code of the Android
Open Source Project and none of another project. The servers of scrcpy (Apache-2.0) and the
`media` command of Android up to version 10 (Apache-2.0) were read as references for running a
program as the shell user; no code is copied (design D8).
