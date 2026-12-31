# Tasks

Phases 1 to 4 are the crate and run in order; phase 2 (the key) touches only its own files and
can run next to phase 1 once 1.1 is merged into its branch. Phase 5 (simulated device) needs
phase 1's messages and phase 2's key; its end-to-end tests need phase 4. Phase 6 (probe) needs
phase 4. Phase 7 needs all of them. Phase 8 is for the maintainers on devices.

Verification for every phase: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets
-- -D warnings`, `cargo test --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
--workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`.

## 1. Crate and messages

- [x] 1.1 Add `crates/adb-client` to the workspace (`adb-client = { path = … }`, `rsa` and `sha1`
  in `[workspace.dependencies]` without default features), with workspace lints, MPL-2.0 headers
  and a crate doc that states its scope and its bounds table (design D1, Bounds, ADR 0011);
  verify `cargo build -p adb-client` and `cargo deny --locked check licenses sources bans`
- [x] 1.2 The message header and commands: encode, and a decoder that does not depend on how
  reads are cut, with the `magic` check, the length limit, the checksum for version `0x01000000`
  and the skip of an unknown command (design D2); unit tests for each command with its exact
  bytes, each check, both protocol versions
- [x] 1.3 The system description: the client's, and parsing the TV's properties and features
  (design D2); unit tests with descriptions of Android 9, 11 and Fire OS, an empty one, unknown
  keys
- [x] 1.4 A property test: any sequence of messages, split at any points, decodes to the same
  sequence; verify with `proptest` in `cargo test`

## 2. The key

- [x] 2.1 The key type: generate (2048 bits, `rcgen` with `aws-lc-rs`), PKCS#8 PEM out, PKCS#8 and
  PKCS#1 PEM in, `Debug` without the key (design D3); unit tests for the round trip and for a
  PEM that is not an RSA key of 2048 bits
- [x] 2.2 The public form: Android's structure with `n0inv` and `rr`, Base64, the name and its
  limits (design D3); unit test against a fixed test key whose public form was written by the
  `adb` program, committed as test data with its origin
- [x] 2.3 The signature of a token with `rsa` (design D4); unit tests: it verifies with the public
  key as PKCS#1 v1.5 with the SHA-1 prefix over the token as digest, and it equals the signature
  the `adb` program's library creates for the test key and a fixed token

## 3. Core without I/O

- [x] 3.1 The core's inputs (received bytes, requests, time) and outputs (bytes to send, events,
  results, end with its kind) in the style of `shield-remote`, and the error type with its kinds
  (design D1, D10); unit tests of each kind; `tests/core_has_no_io.rs`
- [x] 3.2 Connecting and authorisation: no authorisation, a known key, a rejected signature
  without and with the offer, the wait for the dialog, a second token after the public key, the
  10 s limits (design D4); unit tests for each path with time passed in
- [x] 3.3 `STLS` ends the attempt as "TLS required" and nothing more is sent (design D5); unit
  test
- [x] 3.4 Streams: open, refused, the stream numbers, one unacknowledged `WRTE` per stream, the
  queue and its bound, acknowledgement after the caller read, close from both sides, a message
  for a stream that is not open, the limit of 8, the end of all streams with the connection
  (design D6); unit tests for each
- [x] 3.5 The packets of `shell_v2` in both directions, found across `WRTE` bodies (design D7);
  unit tests and a property test over any split
- [x] 3.6 A short command: collected output and error text, exit code, cut, no answer; the
  fallback without `shell_v2`; the quoting function (design D7); unit tests for each, and for
  quoting a text with quotes, spaces and line ends
- [x] 3.7 A long-running command: events as they arrive, standard input and its close, the end
  with the exit code, close by the caller (design D7); unit tests
- [x] 3.8 Writing a file: the command line, the path rule, the size limit, the confirmation, "not
  supported" without `shell_v2` (design D8); unit tests
- [x] 3.9 Liveness: the round trip after 10 s of silence, its time as an event, lost after 25 s
  (design D9); unit tests with time passed in

## 4. Tokio layer

From the review of the core (design, Deviations), for both tasks:
- the end of file of the socket is `Input::ConnectionEnded`; a read of no bytes is not handed in;
- one `Input::DataTaken` per received body, when the caller took every event of that stream from
  the call; a `StreamId` is dropped with its connection;
- `closed()` and `Drop` end the connection with `Input::Shutdown`, a request whose caller is gone
  with `Request::Cancel`;
- a write on a stream the TV does not acknowledge within "a write the TV does not take" ends
  with `Request::Cancel`, as "no answer", and the connection stays; the core has no limit for it.
  Only a write the socket does not take ends the connection (design, Deviations).

- [x] 4.1 `connect` with the limits of the Bounds table, `TCP_NODELAY`, the request queue of 16,
  the stalled-write limit, `closed()` and `Drop` (design D1, Bounds); unit tests with Tokio's
  paused time against a scripted peer
- [x] 4.2 The caller's API: the connection information, `shell`, the long-running stream with its
  two ends, the file write, the events (round-trip time); verify with the end-to-end tests of 5.3
  (here with tests against the scripted peer of 4.1; 5.3 adds the simulated device)

## 5. Simulated ADB device (`fake-tv`)

- [x] 5.1 `fake_tv::adb::SimulatedAdb` with the configuration of design D12: authorisation with
  signature verification and the scripted dialog, versions, features, "asks for TLS"; unit tests
  of the simulator's own message handling
- [x] 5.2 Scripted commands, the echo, the line writer, the endless command, the file store, and
  the faults of design D12
- [x] 5.3 End-to-end tests in `crates/adb-client/tests/simulated_adb.rs`: every scenario of the
  spec delta, each test named after its requirement
- [x] 5.4 `crates/adb-client/tests/log.rs`: a run at trace level with authorisation, a command
  and a file write; the log holds neither key, signature, token, output nor file content
  (design D11)

## 6. `atv-probe adb`

- [x] 6.1 The command group `adb` with `info`, `authorise`, `shell`, `push`, `watch` (design
  D13), the key as a private file and `--key`; unit tests of the argument parsing and the key
  file; tests against the simulated device for `info` and `authorise`
- [x] 6.2 `adb report --out <dir>`: the fixed list of commands of design D13, one file per
  command, a summary file with the result of each; a test against the simulated device
- [x] 6.3 README: a section "ADB" with how to turn on debugging per kind of device, working
  examples, what `report` collects and that its files should be read before they are shared, and
  the security note of ADR 0011; version 0.9.0

## 7. Records

- [x] 7.1 `CHANGELOG.md`: the new crate and `atv-probe adb` under Unreleased
- [x] 7.2 `docs/adr`: ADR 0011, the amendment of ADR 0006 and the index row are merged with this
  change's proposal; verify the texts still fit what was built
- [x] 7.3 `THIRD-PARTY-LICENSES.md` regenerated for `rsa` and its dependencies; verify with the
  licence check of CI
  *(2026-12-21: the driver does not depend on adb-client, but `cargo about` lists the whole workspace's crates, so CI's command adds `rsa` and 13 RustCrypto crates to the file; regenerated with it. The atv-probe archive's licence file, generated by its release workflow, lists `rsa` too.)*
- [x] 7.4 Record deviations in design.md; `npx @fission-ai/openspec@2.4.1 validate --changes
  --strict`

## 8. Device checks (maintainers and community, `atv-probe adb`)

Name the model, the Android version and how debugging was turned on. Wanted at least: a Philips
TV, a Sony TV, a SHIELD TV, a Chromecast with Google TV. Not a Fire TV: Fire OS has no Android TV
Remote service, so the integration does not work with it, and ADB only adds to that connection
(ADR 0011).

- [x] 8.1 `info` on every device: does port 5555 answer, with a token, with `STLS`, or not at
  all; the version, largest body and features
  *(2026-12-21, SHIELD TV (product `sif`), Android 11, build 7825199_4231.0265, network
  debugging: a token for an unknown key, nothing shown on the TV. Version 0x01000001, largest body
  256 KiB, `shell_v2`, `cmd`, `abb`, `sendrecv_v2`. The boxes of group 8 are ticked once the
  other devices are checked, or where the other reports show the same.)*
  *(2026-12-21, Chromecast with Google TV HD, Android TV 14: port 5555 is closed, also with USB
  debugging on; the port of wireless debugging answers `STLS`, reported as TLS required.
  onn 4K Pro, Android TV 14: the same. With ADB Auto-Enable on the onn (design D5): port 5555
  answers, version 0x01000001, largest body 256 KiB, `shell_v2`, `cmd`, `abb`, `delayed_ack`.)*
  *(2026-12-21, from #292. Sony BRAVIA XR-77A80J, Android 12, which has no switch for network
  debugging: port 5555 answers and the key was known. Philips 48OLED806, Android 11, USB
  debugging alone: the same. Two Hisense U7 Google TVs, Android 14, with ADB Auto-Enable 0.3.5
  (design D5): the same, one on port 5555 and one on port 42481. All three: version 0x01000001,
  largest body 256 KiB, `shell_v2`.)*
- [ ] 8.2 `authorise`: the dialog shows; with "Always allow" a second `info` is authorised without
  a dialog; without it, `info` ends as not authorised and shows no dialog
  *(2026-12-21, SHIELD: passed. Allowed without "Always allow" after 7.4 s; the next `info` ends
  as not authorised and shows no dialog. The main key, allowed with it, is known.)*
  *(2026-12-22, from #292: the probe's key stayed known on the Sony and the Philips TV over two
  days. The Hisense accepts a key pair that the `adb` program wrote (`--key`). Open: the dialog and
  a key allowed without "Always allow" on a TV set; no report describes them.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1, Android 12, USB debugging alone: an unknown key ends as not
  authorised, `authorise` is confirmed after 5.5 s, and a later `info` knows the key. Open: a key allowed
  without "Always allow" on a TV set.)*
- [ ] 8.3 `authorise` with the dialog denied, and left unanswered: the result and what the TV does
  on the next attempt
  *(2026-12-21, SHIELD: the dialog has no Deny, only Cancel, and a cancel sends nothing: the
  attempt ends as not confirmed when its wait passes, as an unanswered one does. The dialog stays
  open after the client gives up; the next attempt shows it again. The probe's hint now says so.)*
- [ ] 8.4 `shell`: `echo`, a command with exit code 3, a command with 1 MiB of output; the time
  of a short command
  *(2026-12-21, SHIELD: passed. `echo` 33 ms, `exit 3` 13 ms with exit code 3, 1 MiB of output
  in 247 ms.)*
  *(2026-12-21, from #292: `echo` 10 ms on the Sony TV; the 12 commands of `report` with output and
  exit code 0 on the Sony, the Philips and both Hisense TVs. Open: another exit code and 1 MiB of
  output on a TV set.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1: `echo` 19 ms, `exit 3` 16 ms with exit code 3. Open: 1 MiB of
  output on a TV set.)*
- [x] 8.5 `push` of a file of 6000 random bytes to `/data/local/tmp`, read back and compared
  *(2026-12-21, SHIELD: passed, 63 ms; the MD5 on the TV matches.)*
  *(2026-12-22, onn 4K Pro, and from #292 the Sony, the Philips and a Hisense TV: not run as
  written, but the helper's file of 50884 bytes, written in the same way, runs on each of them.)*
- [ ] 8.6 `watch` for 10 minutes: every round trip is answered with a close and no process is
  started for it; the round-trip times
  *(2026-12-21, SHIELD: passed. 59 of 59 round trips answered, 3 to 43 ms, 6 ms on average.)*
  *(2026-12-22, from #292: connections of `adb helper watch` stayed for 17 minutes on a Hisense and
  for 11 minutes on the Philips TV. The client gives one up after 25 s of silence, so these TVs
  answer the round trips, too. Open: `watch` itself on a TV set, for the times and the processes.)*
  *(2026-12-24, from #292, Philips 48OLED806, `adb helper watch` for 30 minutes: 120 round trips, 1
  to 22 ms, 3 ms on average. Open: that no process is started for them on a TV set.)*
- [ ] 8.7 `watch` while the `adb` program of a computer connects to the same TV: both stay
  connected, or which one is dropped
  *(2026-12-21, from #292: not run as written. On the Sony BRAVIA XR-77A80J (Android 12) and the
  Philips 48OLED806 (Android 11) other ADB clients of the testers were connected while the probe
  ran its commands: several clients work at the same time.)*
- [x] 8.8 `watch` while the TV goes to standby and is woken after 15 minutes: when the connection
  ends, how, and whether the TV reaches its standby as without ADB (power use or network
  presence)
  *(2026-12-21, SHIELD: ADB stays up in standby; round trips are answered and a second
  connection works (`mWakefulness=Asleep`). About 11 minutes after standby (670 s into the watch)
  the TV reset the connection, which the client reported at once as lost. A new connection works
  in standby and after waking. `adbd` was not restarted by standby or wake.)*
  *(2026-12-21, onn 4K Pro with ADB Auto-Enable: standby after 70 s, woken after 15 minutes;
  the connection stayed the whole time.)*
  *(2026-12-21, from #292, Hisense U7, Android 14, with ADB Auto-Enable: ADB stays reachable in
  standby. `watch` across a standby was not run.)*
  *(2026-12-22, the same TV with `adb helper watch`: the connection stayed for the whole standby of
  15 minutes, and the TV went to standby and woke as usual.)*
  *(2026-12-24, from #292, Philips 48OLED806 on Ethernet with `adb helper watch`: the connection
  stayed for the whole standby of 19 minutes. Open: the Sony TV.)*
  *(2026-12-26, from #292, Sony BRAVIA VH1, Android 12, `adb watch` for 30 minutes: the connection stayed
  for the whole standby of 16 minutes and the wake-up. All 179 round trips were answered, in 3 to 153 ms;
  the 95 in standby took 14 ms on average and 119 ms at most. The TV went off, stayed off and started as
  usual. Its processor did not sleep in standby; a wake lock `HomeKit`, held since the TV started, is the
  likely reason, and not ADB. No device was compared with a standby without ADB: that, and a standby of an
  hour, are `adb-features`, 8.7.)*
- [ ] 8.9 After a restart of the TV, and after 8 days without a connection: is the key still
  allowed, is debugging still on
  *(2026-12-21, SHIELD: after a restart the key is still known; 8 days not checked yet.
  Chromecast with Google TV HD: wireless debugging is off after a restart and gets a new port
  when turned on again; the onn 4K Pro (Android TV 14) the same. Decided not to support it
  (design D5). With ADB Auto-Enable the onn answers on port 5555 after a restart and still knows
  the key.)*
  *(2026-12-21, from #292. Hisense U7, Android 14, with ADB Auto-Enable: after a full restart
  port 5555 answers only after about 6 minutes; the firmware holds third-party apps back for
  300 s. Philips 48OLED806, Android 11: after a cold start the TV is reachable in the network
  only after about 6 minutes.)*
- [ ] 8.10 The Android TV Remote session (`atv-probe connect`) and `adb watch` run at the same
  time without affecting each other
  *(2026-12-21, SHIELD: passed.)*
- [x] 8.11 `report` on every device; the directories are collected for the change `adb-helper`
  *(2026-12-21, SHIELD: home screen, SRF Play open and playing, YouTube open, playing and
  paused, Plex playing, Spotify playing. onn 4K Pro (with ADB Auto-Enable): home screen, YouTube
  playing and paused. Not committed: they hold titles of what played.)*
  *(2026-12-21, from #292. Sony BRAVIA XR-77A80J, Android 12: the TV's input app with an HDMI
  input shown (twice, also as "home"), YouTube playing. Philips 48OLED806, Android 11: a live TV
  app playing, three times; no report with an input shown. Hisense U7, Android 14: home, an HDMI
  input shown, YouTube playing; the tester removed the lists of apps. Every command ended with
  exit code 0. Not committed; evaluated in the change `adb-helper` (design, Current State
  Analysis). The states that are still missing are device check 8.15 of that change.)*

## Workflow follow-up

- The change `adb-helper` is proposed after group 8, from the `report` outputs: the helper
  program on the TV and the commands used without it.
- The change `adb-features` follows it: ADB in the driver's setup, state and commands.
- Archive this change after its device checks, in its own pull request.
