# Tasks

Phases 1 and 2 are the shell side of the crate; phase 2 needs task 1.1 only and then shares no
file with phase 1. Phase 3 is the Java helper with its build; it shares no file with phases 1 and
2 and can run next to them in its own worktree. Phase 4 (the helper's client) needs task 1.1 for
the shared types and phase 3 for the dex and the examples of lines. Phase 5 (simulated helper,
end-to-end tests) needs phases 1, 2 and 4. Phase 6 (probe) needs phases 1, 2 and 4, and phase 5
for its tests. Phase 7 needs all of them. Phase 8 is for the maintainers and the community on
devices, with the released probe.

Verification for every phase: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets
-- -D warnings`, `cargo test --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
--workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`. From
phase 3 on also `tools/adb-helper/build.sh --check`, which needs a JDK 17.

Fixtures are made from the `report` folders of the five devices (design, Sources). Those folders
are never committed. A fixture keeps the structure and the vendor's own identifiers (the TV's
input services, its input app, its launcher) and replaces everything else with invented text of
the same shape: every title, subtitle and description, every label and name of a connected
device, and every package that is not part of the TV's own software or of Android, as
`com.example.<n>`. Lists are cut to a few entries. No build fingerprint and no address.

## 1. Shell queries (`crates/adb-client`: `src/core/model.rs`, `src/core/query/`, `src/query.rs`)

- [x] 1.1 The skeleton, so later phases touch only their own files: declare the modules
  `core::model`, `core::query`, `core::launch`, `core::helper`, `query`, `launch`, `helper` (the
  ones of later phases as documented, empty files with the MPL-2.0 header), the shared types of
  design D1 in `core/model.rs` with their re-exports, and the crate doc's scope: the crate now
  reads what its own commands print (design D1); unit tests of `Wakefulness::in_use` and of the
  position worked out from position, update time, speed and clock, with the bounds of design D4
- [x] 1.2 `foreground`: the command text and the parser of design D3 (the three line forms in
  their order, the record, a short activity name, the wakefulness, "unrecognised" only without
  both lines); fixtures of the SHIELD and the Philips TV (Android 11), the Sony TV (12), the onn
  and a Hisense (14), each for the states reported, and invented ones for `Asleep`, `Dreaming` and
  `Dozing`; a unit test per fixture and per scenario of the requirement
- [x] 1.3 `media`: the command text and the parser of design D4 (the button session, the heading,
  both state forms, `state=null`, the state's fields in order up to `actions=`, the description
  cut at its last two `, `, `metadata: null`, the clock line, the position rule, at most 16
  sessions); fixtures of all five devices, among them: a session with custom actions that hold
  commas and brackets, an error text, a title with `, ` in it, the TV's input app as the button
  session, a live app whose position is the time of day, inactive sessions without a state; unit
  tests per fixture and scenario
- [x] 1.4 `inputs`: the command text and the parser of design D5 (every section of its table; the
  hardware device by the map, else by `/HW<n>`; the kind by the type; the port; a doubled
  hardware list; CEC devices and their inputs; the state; the input being shown by the main
  session's token; at most 64); fixtures of the Sony TV (an input shown, an app in front), the
  Philips TV, a Hisense (home, an input shown, an app in front), the SHIELD and the onn (no
  hardware); unit tests per fixture and scenario, with the expected kind and port of every input
- [x] 1.5 `apps`: the command text and the parser of design D6; fixtures of the SHIELD, the
  Philips and Sony TVs and the onn; unit tests, among them an output of `0 activities found:`
- [x] 1.6 What all parsers share (design D2): line ends `\n` and `\r\n`, bytes that are not UTF-8,
  the limits of a text and of an identifier with `truncated`; property tests with `proptest`: no
  input makes a parser panic, and no result exceeds its bounds; a test that an output without a
  known line is "unrecognised" and an output with zero entries is an empty value
- [x] 1.7 `query.rs`: one function per query on `Requests` with the limits of design D2 and the
  four results (value, unrecognised, cut, the client's error);
  `crates/adb-client/tests/simulated_queries.rs`: each query against the simulated device of
  `fake-tv` with a fixture as the scripted output, and each of the four results, one test per
  scenario of the spec delta `adb-device-info` that needs the client; `tests/data/query/README.md`
  names the device and state each fixture comes from and what was replaced
- [x] 1.8 `input_labels`: the user's labels of the inputs and the inputs the user hid, which the
  helper cannot read (design, Phase 3): one command that prints both secure settings, the parser
  of the form AOSP writes them in, `input_labels` on `Requests`; at most 64 entries each; an
  invented fixture, unit tests per scenario of the requirement, the property tests of 1.6, the
  tests of 1.7 and of the log (5.5). The form is right on a Sony TV with Android 12: device check 8.9

## 2. Showing an input, opening an app (`src/core/launch.rs`, `src/launch.rs`)

- [x] 2.1 The command line of an input (design D7): the encoding of the identifier, the rule for
  an identifier, `InputMethod` open for more values; unit tests with the exact command text for
  an identifier of each vendor's form, for every refused identifier (empty, 256 bytes, a line
  end, a byte outside ASCII), and that every byte value that is allowed gives a command the build
  host's shell reads as one address (Unix only, as `tests/file_command.rs`)
- [x] 2.2 The command lines of an app, with and without the activity, with either category; the
  rules for a package and an activity; unit tests with the exact text and every refusal
- [x] 2.3 Reading the answer: started, not started with the exit code, a warning line, a TV
  without `shell_v2`; `launch::show_input` and `launch::open_app` on `Requests` with 10 s;
  `crates/adb-client/tests/simulated_launch.rs`: both against the simulated device with the
  answers `am start` gives, and a refusal that sends nothing
- [x] 2.4 The ways to show an input on Philips and Sony TVs (design D7): `InputMethod` with the TV
  app and the key of an HDMI port, the query `product`, `launch::input_methods` and
  `launch::show_input_by`; unit tests of the command text, of the order per TV, of what is
  recognised and of the rule for the next method; tests against the simulated device: the
  fallback, no fallback after a key, no answer and a lost connection
- [x] 2.5 `Inputs::shows` and `Inputs::port_input`: the input of a device connected by HDMI-CEC
  counts as that of its port; unit tests with the fixtures of the Hisense and the Sony TV

## 3. The helper program and its build (`tools/adb-helper/`, `crates/adb-client/assets/`, CI)

- [x] 3.1 `tools/adb-helper/testdata/lines.txt`: one example of every line of design D10 in both
  directions, with the values it stands for next to it, among them texts with a space, `%`, `=`,
  a line end, accented, CJK and four-byte characters, and a text of 200 characters; the format of
  the file is documented at its top
- [x] 3.2 `build.sh` of design D14: the JDK check, the cache directory, the download and the
  SHA-256 check of `r8` 9.6.3, `javac --release 8 -Xlint:all -Werror` with sorted files, `d8
  --release --min-api 26 --classpath <stubs>`, the size budget, `--check`; `tools/adb-helper/`
  `README.md` says how to build and what the pins are; `.gitignore` for the build directory,
  `.gitattributes` marks the dex as binary; verify by running it twice and comparing the dex, and
  with a wrong checksum in a copy of the script
- [x] 3.3 The stubs (`tools/adb-helper/stubs/`): every class and member of the table of design
  D9, and no more, written from the public API reference, each file with the MPL-2.0 header and a
  line that says it is a stub that is never shipped; verify that the dex holds no class of the
  package `android`
- [x] 3.4 The parts without Android: the line writer and reader, the encoding of values, Base64
  chunks, the cut of a text, the coalescing of design D12, the request loop with `ping`, `bye`,
  `unknown` and `bad-request`, the exit after 90 s without a line and at the end of standard
  input; tests that run on the JDK from `build.sh`, among them: every line of `lines.txt` is
  written exactly from its values, and a writer that blocks keeps one pending line per session
- [x] 3.5 The context as the shell user (design D8): the class `Shell` with the hidden API by
  reflection and the wrapper that reports `com.android.shell`; exit code 71 with one line of
  error text when it fails; the greeting with `sdk` and the capabilities, each tried inside a
  guard with its reason (design D10)
- [x] 3.6 `apps`, `image` and `inputs` (design D10, D11): the launcher query with labels, banner
  and icon drawn into a bitmap, scaled, written as PNG, the limit of 128 KiB with the one retry at
  half the size, the hash; the inputs with type, state, label, parent, and custom label and
  hidden where the TV allows it
- [x] 3.7 `foreground` and `watch` (design D12, D13): the check once a second while watched; the
  active sessions, a controller and a callback per session with the wrapper as its context, the
  `media` line with all its fields, `media-gone`, `rank`, `button` on API 33 and later, the
  artwork as JPEG with its steps down, the kept artwork per session, `artwork`
- [x] 3.8 The committed dex, `crates/adb-client/assets/adb-helper.dex`, built with `build.sh`;
  `tools/check-headers.sh` checks the Java files too; a CI job `adb-helper` in
  `.github/workflows/ci.yml`: Temurin 17 with `actions/setup-java` pinned to a commit, the cache
  of the jar, `build.sh --check`, and the built dex uploaded when it differs; verify that the job
  fails for a changed source file without the new dex
- [x] 3.9 A review of the helper against ADR 0012 item 2, by reading every call it makes: no
  socket, no file, no setting, nothing sent to an app, nothing started, no permission asked for;
  the classes and members it names are those of the table of design D9; record the result in
  design.md

## 4. The helper's client (`src/core/helper/`, `src/helper.rs`)

- [x] 4.1 `core/helper/line.rs`: lines from bytes however they are cut, the limit of 16 KiB, the
  check for printable ASCII, the fields, the decoding of values, the Base64 decoder; unit tests,
  a property test over any split, and a test that every value survives encoding and decoding
- [x] 4.2 `core/helper/message.rs`: the requests written and the lines of the helper read into
  typed values (design D10), unknown keys skipped, the shared types of `core/model.rs`, the
  position rule; a test that reads every line of `tools/adb-helper/testdata/lines.txt` into the
  values next to it
- [x] 4.3 `core/helper/install.rs`: the path from the hash of the dex, the check, the start and
  the removal command lines (design D8, D15); unit tests with the exact text, and a test that
  tries the check and the removal with the build host's shell in a temporary directory (Unix
  only); a unit test that the embedded dex starts with the dex magic and is at most 256 KiB
- [x] 4.4 `core/helper/machine.rs`: the machine of design D15 with time passed in: the greeting
  and its limit, the version check, requests in flight and "busy", lists and their limits, images
  with size and hash, events, `ping` after 30 s, a request without an answer, the exit of the
  process, every protocol error; the error type with the kinds of design D16; unit tests for each
- [x] 4.5 `helper.rs`: `Helper::start` (not supported without `shell_v2`, install, start, the one
  repair), the task that owns the stream, the requests of the API table, the events queue of 32
  and what happens when it is full, the kept error text, `closed`, `close`, `Drop`, and
  `helper::remove`; tests against the simulated device with what its scripts can do today (a
  command that writes the greeting and events as lines, one that exits before the greeting, one
  that never writes); the requests are verified with the end-to-end tests of 5.3; the crate doc's
  section on the helper

## 5. Simulated helper and end-to-end tests (`crates/fake-tv`, `crates/adb-client/tests`)

- [x] 5.1 `fake_tv::adb::helper` (design D18): the script that reads lines and answers them, its
  configuration, the timed steps, the check and the removal answered from the file store, the
  helper run only when the file holds the embedded dex; unit tests of the simulator's own
  answers
- [x] 5.2 The faults of design D18
- [x] 5.3 `crates/adb-client/tests/simulated_helper.rs`: a module per requirement of the spec
  delta `adb-helper`, a test per scenario, named after it; what only a TV can show (the helper's
  process ends, the image is a real PNG of the TV's banner) is asserted on the lines and left to
  the device checks, and the test says so
- [x] 5.4 Check the tests of 1.7 and 2.3 against the spec delta `adb-device-info`: every scenario
  has a test named after it, in the parsers' unit tests or against the simulated device; add what
  is missing
- [x] 5.5 `crates/adb-client/tests/log.rs`: a run at trace level of every query, a switch and a
  helper session with apps, inputs, a banner, media and artwork; the log holds none of the
  invented titles, labels, names and image bytes (design D17)

## 6. `atv-probe adb` (`crates/atv-probe`)

- [x] 6.1 `foreground`, `media`, `inputs`, `apps` (design D19) with `--port`, `--dir`, `--key`;
  the line for "unrecognised" names the command; unit tests of the argument parsing; tests
  against the simulated device with a fixture each
- [x] 6.2 `input` and `launch`: the command sent, the answer, and the query after 2 s; tests
  against the simulated device for started and not started
- [x] 6.3 `helper info|apps|banner|inputs|watch|remove`: the files of `--banners` and `--artwork`
  named by package and hash, never overwriting another file; the helper's error text printed when
  it ends before its greeting; tests against the simulated helper for each command, for a missing
  capability and for a helper that cannot start
- [x] 6.4 `report`: the commands `13-uptime` and `14-input-labels`; the test of `report` updated
- [x] 6.5 README: the commands with examples; a section on the helper (what it is, what it may
  do, its file on the TV and `helper remove`, ADR 0012); the device checks of group 8; that titles,
  names and labels in the output are the tester's to remove before sharing; version 0.10.0 in
  `Cargo.toml` and the README
- [x] 6.6 `adb input` with `--method auto|address|tv-app|key`, the input also by `HDMI <port>` or
  the last part of its identifier, the check with 2.5; README, version 0.10.1

## 7. Records

- [x] 7.1 `CHANGELOG.md`: the queries, the switches, the helper and the new `atv-probe adb`
  commands under Unreleased
- [x] 7.2 The crate doc of `adb-client`: its scope and the bounds table with the rows of this
  change; verify every constant the table names
- [x] 7.3 `docs/adr`: ADR 0012, the amendment of ADR 0011 and the index row are merged with this
  change's proposal; verify the texts still fit what was built
- [x] 7.4 `THIRD-PARTY-LICENSES.md`: verify with the command of CI that it does not change (no
  crate is added); `tools/adb-helper/README.md` names the build tools and their licences
- [x] 7.5 Record deviations in design.md; `npx @fission-ai/openspec@2.4.1 validate --changes
  --strict`

## 8. Device checks (maintainers and community, `atv-probe adb` 0.10.0)

Name the model, the Android version and how debugging was turned on. Wanted: the SHIELD TV
(Android 11), the onn 4K Pro and a Hisense TV (Android 14), a Sony TV (Android 12), a Philips TV
(Android 11). Welcome: a TV on Android 8 to 10, with `helper info` alone. Not a Fire TV (ADR
0011).

- [ ] 8.1 `foreground`, `media`, `inputs` and `apps` on every device, on the home screen, with an
  app playing and, on a TV set, with an HDMI input shown: each agrees with what the TV shows; a
  query that says "unrecognised" is reported with its `report` file
  *(2026-12-22, from #292: `inputs` on the Sony and a Hisense TV, with an HDMI input shown: as on the
  TV. Open: the other three queries on every device.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1, Android 12: all four are recognised. `foreground` with the TV's
  settings in front, `media` with YouTube playing, 13 `inputs`, 19 activities in `apps`. The tester did not
  say for each whether it agrees with the TV.)*
- [ ] 8.2 `foreground` in standby and with the screensaver: the wakefulness printed, and the app
  the TV still names
- [ ] 8.3 `media` while a video plays: the clock line is there (`/proc/uptime` can be read), and
  the position advanced by the clock agrees with the player to within 2 seconds
- [ ] 8.4 `inputs` on the Sony, Philips and Hisense TVs with each HDMI input shown in turn: the
  input marked as shown is the right one; kind, port and device name agree with the TV's input
  menu
  *(2026-12-22, from #292. Hisense U7: HDMI 1, 2 and 3 each marked while shown, the name of the
  connected device is right. Sony XR-77A80J: HDMI 1 and HDMI 3. Philips 48OLED806: HDMI 4 marked
  while shown, the first evidence that this TV tells its input. Open: HDMI 2 and 4 of the Sony TV,
  HDMI 1 to 3 of the Philips TV.)*
- [ ] 8.5 `input <id>` on the Hisense, Sony and Philips TVs, from the home screen, from an app and
  from another input: does the TV show the input, what does `am start` print, how long does it
  take. Where it does not switch: the command that does (another ADB integration's preset for
  that vendor), for a further method of design D7
  *(2026-12-22, from #292 and #49, with version 0.10.0 or the commands by hand. Two Hisense TVs
  (Android 14): the address works from the home screen, an app and another input; with a CEC device
  on the port the probe said "NOT the input you asked for", which was wrong. Philips 48OLED806
  (Android 11): the address does not switch, the address with `org.droidtv.playtv/.PlayTvActivity`
  does; the keys of the Android TV Remote protocol do nothing, those over ADB were not tried. Sony
  XR-77A80J (Android 12): the keys of HDMI 1 to 3 work over ADB; the address was tried with `HW1`
  and `HDMI 1` for an identifier only, so it is untested. To do with 0.10.1: `input "HDMI <port>"`
  on the Philips and the Sony TV, on the Philips TV `--method key`, and on the Sony TV `--method
  address` and `--method tv-app`.
  With 0.10.1, the same day: Philips: HDMI 1 to 4 by the TV app, the keys do nothing. Hisense U7
  (manufacturer `HVCL`): the address from HDMI, from an app and with a CEC device on the port, the
  check afterwards is right, the keys do nothing. Sony: the key, the TV app and the address each
  switch; the two activities were tried only while the TV app was in front already. 2026-12-23: the
  TV app switches to HDMI 3 from the home screen and from YouTube, too, so it is the first way.
  Open: the Philips TV from the home screen and from an app; the report does not say where it
  started.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1 with 0.10.3: `input "HDMI 2"` by the TV app. `am start` took 58
  ms and printed "Warning: Activity not started, its current task has been brought to the front", which
  counts as a success; the picture came after about a second, and the check afterwards is right. The key and
  the address were not tried.)*
- [ ] 8.6 `launch <package>` with and without `--activity` on every device: the app opens, also
  from an input and from the screensaver. An app that Android archived (`apps` lists it with
  `com.google.android.archive.ReactivateActivity`) is installed again when it is opened
  *(2026-12-22, onn 4K Pro, Android 14 with ADB Auto-Enable: `am start` with the package alone
  failed and was replaced (#298, design D7). Since then: Kodi opens by its package, in 98 ms after
  58 ms for the question; an archived app is downloaded and installed again, with the Play Store
  in front. SHIELD TV, Android 11: Kodi by its package (34 ms and 58 ms), YouTube with
  `--activity`. Not from the screensaver yet.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1: YouTube by its package while HDMI 2 was shown: taken after 68
  ms, in front after 2 s.)*
- [x] 8.7 `helper info` on every device: the helper starts under the 32-bit `app_process`, the
  time to the greeting, every capability or the reason it is missing, and the error text if it
  does not start
  *(2026-12-22, onn 4K Pro (API level 34) and SHIELD TV (API level 30): it starts, with all six
  capabilities. The greeting after 1149 ms and 596 ms when its file was written, and after 0.7 to
  1.4 s and 0.3 to 0.7 s when it was there.)*
  *(2026-12-22, from #292: it starts on all three TV sets, each with a 32-bit `app_process` only.
  Sony XR-77A80J (API level 31): all six capabilities, the greeting after 499 ms when its file was
  written, 409 to 435 ms when it was there. Hisense U7 (API level 34): all six, 637 ms. Philips
  48OLED806 (API level 30): 383 to 773 ms; the output of `info` was not sent, but the names, images,
  inputs, app in front, media and artwork all came.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1 (API level 31): all six capabilities, the greeting after 778 ms
  when its file was written, 438 to 491 ms when it was there.)*
- [x] 8.8 `helper apps --banners <dir>`: the names are those of the TV's launcher in the TV's
  language, the images open and are the right ones, their sizes, the time for the list and per
  image
  *(2026-12-22: passed on both. onn 4K Pro: 18 apps in 79 ms, 18 banners, 50 ms on average.
  SHIELD TV: 24 apps in 270 ms, 24 banners, 38 ms on average. Every banner is 320 x 180 pixels,
  3 to 61 KB, and the right one.)*
  *(2026-12-22, from #292: Philips 48OLED806: 35 apps in 117 ms, names and banners right. Hisense U7:
  39 apps, the names are those of the launcher, 39 banners. Sony XR-77A80J: 26 apps in 47 ms, every
  banner 320 x 180 pixels, 28 ms on average; the tester named no wrong one.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1: 19 apps in 127 ms with names in the TV's language, 51 ms per
  image on average, none failed. Two are activities of one app with one name and one image; the driver
  lists that app once. The images were not compared with the launcher.)*
- [ ] 8.9 `helper inputs` on the TV sets: the labels against the TV's input menu, and after
  renaming an input in the TV's settings; `report` file `14-input-labels`. `inputs` and `helper
  inputs` show "your label" for the renamed input and mark one that was hidden, both from the
  query of task 1.8, whose form is from AOSP alone
  *(2026-12-22, from #292. Sony XR-77A80J (Android 12): an input with a name given by the user shows
  it as "your label", the same as in the media session of the TV's input app; the tuners hidden on
  the TV are marked. So the form of AOSP is right there. Hisense U7: the TV's labels are right.
  Philips 48OLED806: a label for each input. Open: a renamed and a hidden input on Android 11 and 14,
  and the file `14-input-labels`.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1, Android 12: the file `14-input-labels` with 4 labels and 7 hidden
  inputs has the form of AOSP, a space as `%20` included; the parser reads the sample the tester gave. An
  input can have a label and be hidden. Open: a renamed and a hidden input on Android 11 and 14.)*
- [ ] 8.10 `helper watch --artwork <dir>` during playback in YouTube, a film or series app, a
  music app and a live TV app: title, artist, album and duration against the screen; the position
  against the player; pause, resume and the next track as events with the time from the key press
  to the line; the artwork saved, its size, and no second transfer for the same image
  *(2026-12-22. onn 4K Pro: YouTube and Play SRF with title, artist or subtitle, duration and
  artwork; pause and resume as events; the position advanced with the clock. SHIELD TV: the same,
  with a jump in Play SRF; Spotify, paused, with its album. Artwork of 300 x 300 and 480 x 270
  pixels, 5 to 59 KB, each asked for once per watch. No session gets the media keys on the SHIELD:
  that is told from API level 33 (D12). Not checked: music while it plays, live TV, the time from
  a key press to its line.)*
  *(2026-12-22, from #292. Hisense U7: YouTube with title, channel, position, duration and artwork of
  480 x 270 pixels within about a second, two videos; pause and play within a second. Philips
  48OLED806: nine apps. A live TV app gives the title and the channel and no position; most film
  apps a position and some a title; one gave artwork. Pausing and jumping in a film came as events.
  Open: music while it plays, and the time from a key press to its line.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1, YouTube: title, artist, duration, position and artwork of 480 x
  270 pixels, each saved once. Pause and play each came as two lines with the same content, 0.2 to 0.4 s
  apart, with the TV's remote and with a Remote 3; the driver sends nothing for the second one. At the next
  video YouTube ends its session: a new one came 0.04 s later, at speed 0 and without a title, which followed
  with the artwork 0.8 s after that. The driver has to bridge this (`adb-features`, D8). Open: as
  before.)*
- [ ] 8.11 `helper watch` while apps are switched, an input is shown, and the TV goes to standby
  and is woken after 15 minutes: the foreground lines, the line for "not in use", whether the
  helper and the connection survive the standby, and whether the TV reaches its standby as
  without the helper (power use or network presence)
  *(2026-12-22, SHIELD TV: every change of app was told. "Not in use" came with the standby; after
  15.5 minutes the wake-up was told on the same connection, no event was missed, and playback
  after it was told. `adb watch` without the helper was reset after about 11 minutes of standby on
  the day before (`adb-protocol`, 8.8): why it stayed this time is not known, and whether the
  SHIELD slept as deeply was not looked at. onn 4K Pro: the same with a standby of 20 seconds
  only. The screensaver is an app in front, `com.google.android.backdrop`, with the TV in use.)*
  *(2026-12-22, from #292. Hisense U7: passed in 17 minutes, 15 of them in standby. The change to an
  app and to an HDMI input, "not in use" right after power off, and the wake-up on the same
  connection; no event missed; the TV went to standby and woke as usual. Philips 48OLED806: every
  change of app was told in two runs. One of them was stopped by the tester; the other ended by
  itself after 664 s, more than three minutes after the last event. The file has no reason, since the
  probe writes it to the error output.)*
  *(2026-12-23, from #292. Philips 48OLED806 again, a programme for 12 minutes: 199 media events,
  up to 9 s late, none missed. The helper ended by itself after 760 s, 12.7 s after the last event
  and 10 s after a `ping` was due: the pause was longer than the 10 s the client gave a line, and is
  30 s now (design, Deviations). The reason is worked out from the times, since the file lacks it
  again; the first end fits a pause too, but its times do not say which limit it was. The probe
  writes the reason next to the events now.)*
  *(2026-12-23, from #292, Philips 48OLED806 with 0.10.2, two runs meant for 30 minutes; every
  change of app was told and no event missed. The first ended after 684 s with a protocol error of
  the client. A media event the TV wrote at about 545 s was printed at 684 s only, although a
  silence of 25 s ends the connection: so the probe, or its computer, stood still. The helper
  hears nothing then and ends itself after 90 s, as it should, and the client took the rest of its
  output for an error (`adb-protocol` D6, corrected). The second ended after 1599 s, since nothing
  came from the TV for 25 s, 15.5 minutes after the last event. After a standstill the client
  could say so by chance while data of the TV waited (`adb-protocol`, Deviations, corrected);
  whether the TV, the network or the computer paused here is not known. The probe tells now when
  it stood still itself.)*
  *(2026-12-24, from #292, Philips 48OLED806 with 0.10.3 from a PC: it ran the 30 minutes to the
  end. The change of app and the app's player were told, no event was missed, and the connection
  stayed through 22 minutes of an episode without an event. All 120 round trips took 1 to 22 ms, 3
  ms on average, and the probe did not stand still. The tester says that the notebook of the runs
  before is set to save power and may have slept, which fits both ends but is not proven: the PC may
  also have another way into the network. Nothing speaks for a limit longer than 25 s.)*
  *(2026-12-24, the same TV, probe and PC, the TV connected by Ethernet: 30 minutes to the end, 19
  of them in standby. "Not in use" came with the standby and "in use" with the wake-up, on the same
  connection, and no event was missed. All 116 round trips took 1 to 11 ms. The live TV app was in
  front again 5 s after the wake-up; the changes to two more apps and their playback were told. In
  standby the TV names its launcher as the app in front. The tester was asked to tell if the TV went
  off or on in another way than usual and named nothing, so it is taken to be as usual. A standby of
  an hour or more is left to `adb-features`, 8.7.)*
- [ ] 8.12 The end of the helper: after the probe is stopped with Ctrl+C, and after the network
  cable or Wi-Fi of the computer is cut, no process `uc-adb-helper` is left on the TV (`adb shell
  "ps -A | grep uc-adb-helper"`), within 90 seconds at the latest; `/data/local/tmp` holds the one
  dex and nothing ART wrote next to it; `helper remove` deletes it
  *(2026-12-22: no process is left after the probe was interrupted, on both. Closing took 21 and
  22 ms on the SHIELD TV. The cut network, the directory and `helper remove` are not checked.)*
  *(2026-12-22, from #292, Hisense U7: the helper exited 31 ms after Ctrl+C, and `helper remove` left
  no file in the directory. Open: the cut network, and the directory while the helper's file is
  there.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1: after the timed end of `watch` no process is left and the
  directory holds only the helper's file; `helper remove` left it empty. Open: the cut network.)*
- [ ] 8.13 The helper's memory and processor use after 10 minutes of `helper watch` (`adb shell
  "ps -A -o PID,RSS,NAME | grep uc-adb-helper"`, `adb shell "top -b -n 1 | grep uc-adb-helper"`)
- [ ] 8.14 Two probes with `helper watch` on one TV at the same time, and the probe next to
  another ADB client: both work, and what each sees when the other ends
- [ ] 8.15 `report` again where the first round left a gap: the Sony TV on its home screen, the
  Philips TV with an HDMI input shown, a Hisense with the launcher list left in
- [ ] 8.16 Where a tester can make Android's system process restart while `helper watch` runs
  (the TV shows its start animation and the ADB connection stays): the probe prints "the helper
  ended" with exit code 69 and the helper's error text; `helper info` right after it, and again
  once the TV is back: what it prints and after how many seconds the helper starts again

## Workflow follow-up

- The change `adb-features` is proposed from the results of group 8: ADB in the driver's setup,
  state, sources and commands. Whether it waits for the Sony and Philips results is an open
  question of the design.
- A method to show an input that a device check finds for a further vendor is added as a small
  change of its own, with the device it was checked on.
- The driver uses `launch::show_input_by` and `Inputs::shows` in its own change; until then it shows
  an input by the address alone.
- Archive this change after its device checks, in its own pull request. `adb-protocol` is
  archived before it.
