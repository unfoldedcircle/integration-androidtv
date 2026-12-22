# ADR 0012 — A helper program on the TV only reads, and is a committed dex built outside `cargo`

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-21                                                                          |
| **Amended**    | 2026-12-22: item 3, the helper also exits when Android's system process is gone; item 4 and the costs say what was built: for what API that is not public is used, and what Android's own code does in the helper's process (change `adb-helper`, design "Review fixes and records") |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0003, ADR 0005, ADR 0011 (item 5); change `adb-helper` (design D8, D9, D14, D15, D20); issues #49, #59, #292 |

## Context

ADR 0011 made ADB an optional further connection of a TV, and its crate `adb-client` runs
commands on the TV. The reports of five devices (change `adb-helper`, Current State Analysis)
show what the commands of a TV's shell give, and where they end:

- The shell prints the app in front, the media sessions with a state and at most a title, the
  inputs and the launcher's activities. It prints no name and no image of an app, no label of an
  input, and no duration, artist, album or artwork. One TV printed no title for a playing video.
- The shell reports no change. Every value has to be asked for again, and each question starts
  programs on the TV.
- Its output is text for people, different on Android 11, 12 and 14.

Android has an API for all of it, for a program that runs on the TV. Such a program can be
started over ADB without installing an app: `app_process` runs a dex file as the shell user.
Android's own `media` command worked that way up to Android 10, and scrcpy's server does.

That adds what the project does not have yet:
- a part that is not Rust and is not built by `cargo`;
- a binary in the repository;
- code of the project that runs on a user's TV, with the rights of the ADB shell, which are far
  wider than a remote needs;
- API of Android that is not public, to get a context outside an app.

The maintainers decided for the helper on 2026-12-20, with the commands of the shell as the
fallback.

## Decision

1. **A helper program of the project may run on a TV over ADB**, for what the shell cannot give
   or gives only when asked again: names and images of apps, labels of inputs, the information of
   what plays, and changes as they happen. It is never required: every function either has a
   command of the shell as its fallback or is one the driver can do without. A TV on which the
   helper cannot run works with the shell alone.
2. **The helper only reads.** It reports state to its client and does nothing else:
   - no network connection, no file, no setting, no key or command to an app, no activity
     started;
   - only the rights the shell user has on that TV; it never asks for or grants itself more;
   - what the user selects (an input, an app) is done by a fixed command of the shell, not by the
     helper (ADR 0011 item 5).
3. **Nothing of it stays on the TV but one file.** The helper lives as long as its ADB stream: it
   exits when the stream or the connection ends, by itself when it hears nothing from its
   client, and when Android's system process is gone, since what it holds of Android is dead
   then. It is no service and is not started at boot. Its file is in `/data/local/tmp`, named
   by the hash of its content, written only when the helper is started, replaced by a newer
   version, and deleted when ADB is turned off for the TV. It is the only file the driver writes
   on a TV.
4. **Its source is in the repository, under MPL-2.0, and holds no third-party code.** It is
   compiled against stubs of the Android classes it uses, written by hand from the public API
   reference; the Android SDK is not needed. API that is not public is used only where a
   program outside an app cannot reach the public API without it, by reflection, in one class,
   with the failure handled: to get a context as the shell user, with the application object
   that Android needs to draw the icons of apps, and to name the shell's package to the media
   session manager on a TV that asks for it. The design of the change lists every member
   (`adb-helper`, design D9).
5. **The dex is committed and embedded; `cargo build` needs no JDK.** A script in the repository
   builds it with a pinned JDK version and a pinned `d8`, downloaded once and verified by its
   checksum. CI builds it again on every change and fails when the result differs from the
   committed file. A dex that cannot be built again from the committed source is not merged.
6. **The client checks what runs.** The helper greets with a protocol version and with what it
   can do on this TV; the client accepts only its own version and uses the shell where a
   capability is missing. Lines and images are bounded on both sides. The client never starts
   the helper again by itself (ADR 0003): its owner decides.

### Alternatives considered

- **The shell only.** Rejected by the maintainers: no names, images, labels, duration or artwork,
  and asking again instead of being told. It stays as the fallback.
- **An app installed on the TV** (an APK with a service). Rejected: it has to be installed and
  updated on every TV, stays after the driver is gone, shows in the TV's app list, and needs the
  user to grant it access to notifications for the media sessions. It would work without ADB, but
  then it is a product of its own.
- **A native program.** Rejected: one build per processor type, and the information is behind
  Android's Java API, not behind anything a native program can call.
- **The dex built at release time, not committed.** Rejected: every developer and every build
  would need a JDK, and a release would hold a binary no review saw.
- **The Android SDK for compiling.** Rejected: a large download with its own licence terms for
  about thirty method signatures.

## Consequences

**Positive**

- App names and banners, input labels, and title, artist, album, duration and artwork of local
  playback, for TVs of any vendor, without an app on the TV.
- Changes arrive when they happen; the Remote does not poll the TV.
- The dex can be verified by anyone: source, script and pins are in the repository.
- A TV where the helper fails still has the functions of the shell.

**Negative / costs**

- A second language in the repository, a JDK in CI, and a build outside `cargo` to maintain.
- The part that needs Android cannot be tested in CI. It is tested on devices, with `atv-probe`;
  the client is tested against a simulated helper.
- What the shell user may do differs between vendors and Android versions, and the way to get a
  context is not public API: a new Android version can break the helper. The capability report
  and the fallback limit the damage to the functions only the helper has.
- A Java process on the TV while ADB is connected, with its memory.
- Code of the project on a user's TV with the rights of the ADB shell. Item 2 is the rule a
  review of the helper checks first.
- Item 2 is about what the helper's own code does. Android's code runs in the helper's process
  to answer it: it opens the files of installed apps to read a name or an image, and on a TV
  with overlays of the system's resources it starts its own program `idmap2` once, which writes
  nothing for the shell user. A review of a new call looks at what Android does for it as well
  (change `adb-helper`, design "Phase 3 review").
