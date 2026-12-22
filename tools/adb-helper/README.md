# ADB helper

A small Java program that the driver starts on a TV over ADB, for what the TV's shell cannot give:
the names and images of apps, the labels of inputs, the full information of what plays, and changes
as they happen ([ADR 0012](../../docs/adr/0012-a-helper-program-on-the-tv-only-reads-and-is-a-committed-dex.md),
change `adb-helper`, design D8 to D14).

- It is one dex file, `crates/adb-client/assets/adb-helper.dex`, built from this directory and
  committed. The crate `adb-client` embeds it, so `cargo build` needs no JDK.
- The client writes it to `/data/local/tmp` on the TV and starts it as one long-running command:
  `CLASSPATH=<path> exec app_process / --nice-name=uc-adb-helper com.unfoldedcircle.adbhelper.Main`.
- It speaks lines of text on its standard input and output. `testdata/lines.txt` holds an example
  of every line, and says how they are written.

## What it may do

**It only reads** (ADR 0012 item 2). It reports state of the TV to its client and does nothing
else: no network socket, no file, no setting, no key or command to an app, no activity started, no
permission asked for. It runs as the shell user of ADB with the rights that user has on the TV.
It ends with its ADB stream, by itself after 90 s without a line from its client, and when
Android's system process is gone.

A change that adds a call to Android is reviewed against that rule first, call by call. The review
of this version is in the design of the change `adb-helper`: "Review of the helper against ADR
0012", and for the calls added after it "Phase 3 review", which also lists what is still most
likely to fail on a TV. Every class of Android the helper calls is in the table of its D9.

## How it ends

| Exit code | When | Error text |
|---|---|---|
| 0 | its standard input ended, the client said `bye`, a write failed, or it read no line for 90 s | none |
| 69 | a call into Android failed because Android's system process is gone (`core/Gone.java`): it restarted, and everything the helper held of it is dead. A new helper works once Android has started again | one line |
| 70 | an error it cannot handle: a line of the client it cannot answer, or a fault of its own | one line |
| 71 | it got no context as the shell user | one line |

Another code is `app_process`'s or the shell's. The helper learns that the system process is gone
with its next call into Android: within a second while the app in front is watched, and with the
client's `ping` otherwise, which makes it ask Android one small question
(`PackageManager.isSafeMode`). The client reads 69 as an end it may follow with another start,
70 and 71 before the greeting as a TV the helper cannot run on.

## What it writes of the TV's names

The helper filters what Android tells with the rule of its client (`core/Text.java`), so that it
writes no line its client would leave out:

- an identifier (an input, its parent, the package of a session) is 1 to 255 bytes without a
  control character;
- a package and the class of an activity are that, without white space and without a `/`;
- an app, an input or a session with another one is not written, and an app in front without both
  names is written as none;
- a text (a label, a title) is cut to 200 characters and written as the TV has it; its client
  replaces control characters.

## Layout

| Path | What |
|---|---|
| `src/com/unfoldedcircle/adbhelper/core/` | Everything that needs no Android: the lines, the encoding of values, the request loop, the coalescing of events, the sizes of images. No class here imports `android.*` |
| `src/com/unfoldedcircle/adbhelper/` | The calls into Android. `Shell` is the one class with API that is not public, by reflection |
| `stubs/` | Stubs of the Android classes the helper names, written by hand from the public API reference: the members it uses, with bodies that throw. They are what the helper is compiled against, and are never shipped |
| `fakes/` | Pretend classes of Android for the tests: a TV that a test sets up. Their behaviour is invented from the public API reference; they are never shipped |
| `test/` | The tests, run on the JDK by the build. No test library |
| `testdata/lines.txt` | The examples of lines, shared with the tests of `adb-client` |
| `build.sh` | The build |
| `build/` | What the build writes; not committed |

## Build

```shell
tools/adb-helper/build.sh           # builds crates/adb-client/assets/adb-helper.dex
tools/adb-helper/build.sh --check   # builds it elsewhere and compares it with the committed file
```

It needs a JDK 17, `curl` for the first run, and `sha256sum` or `shasum`. Nothing is installed and
the Android SDK is not used.

- The JDK is taken from `JAVA_HOME`, else from the path. Another version than 17 is refused. On
  macOS: `JAVA_HOME=$(/usr/libexec/java_home -v 17) tools/adb-helper/build.sh`.
- `d8` comes from the `r8` jar. The first run downloads it into
  `${XDG_CACHE_HOME:-$HOME/.cache}/uc-adb-helper` (or `$ADB_HELPER_CACHE`); every run checks its
  SHA-256 and stops on a difference.
- The steps: the stubs and the helper are compiled with `javac --release 8 -Xlint:all -Werror`
  (`core` first and without the stubs, so an import of Android in it does not compile), the
  helper's classes are converted with `d8 --release --min-api 26` with the stubs as its class
  path, the tests run, and the dex is checked against its size budget of 256 KiB.

**The dex is committed with its source.** After any change under `src/` or `stubs/`, run
`build.sh` and commit the dex in the same commit. The dex holds line numbers, so also a change that
only moves a line changes it. CI (job "ADB helper") runs `build.sh --check` and fails when the
committed file is not what the source builds; it then uploads the dex it built.

The build is reproducible: the same source gives the same bytes on every machine, with any patch
version of JDK 17.

### The pins

| What | Pin | Where |
|---|---|---|
| JDK | version 17 (CI: Eclipse Temurin) | `build.sh`, `.github/workflows/ci.yml` |
| `com.android.tools:r8` | 9.6.3, SHA-256 `1b6a1ae2e088c7821256c71e1e5df7b0d0b1e4ed397bede779bfe116754895ac`, from `https://dl.google.com/android/maven2/` | `build.sh` |
| Language level | `--release 8` | `build.sh` |
| Dex format | `--min-api 26` (Android 8) | `build.sh` |

A change of a pin changes the dex: change it, build, and commit both. The checksum of a new `r8`
version is taken from a download that was checked by other means, never from the build's own
error message alone.

### Build tools and their licences

Used to build the dex only; nothing of them is in the dex or in a release.

| Tool | Licence |
|---|---|
| A JDK 17, in CI Eclipse Temurin | GPL-2.0 with the Classpath Exception |
| `com.android.tools:r8` 9.6.3 (`d8`) | BSD-3-Clause; the jar bundles libraries under Apache-2.0, BSD-3-Clause and MIT |
| The GitHub action `actions/setup-java` | MIT |

The helper itself is the project's own code under MPL-2.0. It holds no code of the Android Open
Source Project or of another project; the dex holds the helper's classes only.

## Tests

`build.sh` runs them on the JDK; nothing else is needed.

Of the parts without Android (`core`):

- the encoding of values and the cut of a text;
- every line of `testdata/lines.txt`: each line from the helper is written exactly from its
  values, each line to the helper is read into its values;
- the request loop: `ping`, `bye`, unknown kinds, bad requests, missing capabilities, the limits of
  the lists, names its client would not take, images in `data` lines, the end of standard input,
  a write that fails, and a call that fails because Android's system process is gone;
- the events: one line per media session in 250 ms, one pending line per session while the client
  does not read, `media-gone`, the check of the app in front;
- the exit after 90 s without a line;
- the sizes of images and the steps down for one that is too large;
- the dex that was just built: it defines classes of the helper only.

Of the whole helper, with the pretend Android of `fakes/` in place of a TV (`HelperTest`): the
context and the greeting with each reason for a missing capability, apps, images, inputs with and
without the user's labels, the pushed foreground, media sessions with state, metadata, artwork,
ranks and the mark of the media keys, the end when Android's system process is gone, and the
process itself with its exit codes 0, 69, 70 and 71.

**These tests show that the helper's own logic holds together, not what a TV answers.** The
pretend Android behaves as the tests say; there is no Android in CI. What a TV does is checked on
TVs with `atv-probe adb helper …` (tasks group 8 of the change `adb-helper`).

## Changing a line

`testdata/lines.txt` is the contract between the helper and `crates/adb-client`: change it first,
then both sides. Its top describes its format. The version of the protocol is `PROTOCOL` in
`core/Lines.java`; the client accepts only the version it was built with.

## Source files

Every Java file starts with the header of the project, as a comment:

```java
// {what the file is for}
//
// :copyright: (c) {year} {person OR org} <{email}>
// :license: MPL-2.0, see LICENSE for more details.
```

`tools/check-headers.sh` checks it.
