# Tasks

Phases 1 to 4 are the crate and run in order. Phase 5 (simulated SHIELD) needs phase 1's
definitions and can start once they are merged into its branch; its end-to-end tests need phase 4.
Phase 6 (probe) needs phase 4. Phase 7 needs all of them. Phase 8 is for the maintainers on
devices.

Verification for every phase: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets
-- -D warnings`, `cargo test --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
--workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`.

## 1. Crate and definitions

- [x] 1.1 Add `crates/shield-remote` to the workspace (`shield-remote = { path = … }` in
  `[workspace.dependencies]`), with workspace lints, MPL-2.0 headers and a crate doc that states
  its scope (design D1, ADR 0010); verify `cargo build -p shield-remote`
- [x] 1.2 Write `proto/shield.proto` by hand with the messages, fields and values of design D2,
  generic names and the project's own comments; verify every field number against the design's table in review
- [x] 1.3 Write `proto/NOTICE.md`: the definitions are the project's own (MPL-2.0), the wire format
  is the one the openHAB `androidtv` binding at `c4b5f93e` exchanges with a SHIELD; verify it
  names no other source
- [x] 1.4 Add the target to `crates/protogen` with `skip_debug` for `.shield.PairingResult`,
  generate `src/proto/shield.rs` and commit it; verify `cargo run -p protogen` leaves the tree
  unchanged

## 2. Framing

- [x] 2.1 The encoder: one buffer per message, an announcement before a message over 2048 bytes
  (design D3); unit tests for 40 and 3000 bytes with the exact bytes of the announcement
- [x] 2.2 The decoder by field order with the end rules, the announcement, the quiet time passed
  in as time, and the bounds of 1 MiB and 64 KiB (design D3); unit tests for each end rule, two
  messages in one chunk, a message across chunks, a round-trip message between two messages, an
  announcement and its message in one chunk, both bounds, field number 0 and a group wire type
- [x] 2.3 A property test: any sequence of messages, split at any points, decodes to the same
  sequence; verify with `proptest` in `cargo test`

## 3. Core without I/O

- [x] 3.1 The core's inputs (received bytes, requests, time) and outputs (bytes to send, events,
  results, end with its kind) in the style of `androidtv-remote` (design D1, D9); unit tests of
  each error kind
- [x] 3.2 Session start: greeting with name and the capabilities of design D2, the access level
  answer, offered services, local refusal before authorisation and for services not offered
  (design D4); unit tests for full, none, none with an identity ("not paired"), a request before
  authorisation, a service not offered
- [x] 3.3 Pairing: code request, code shown, code with client identifier, every result of design
  D5 with a new code request after the retryable ones, 10 s per step; unit tests for each result
  and for a second code request after a wrong code
- [x] 3.4 The identity type: PKCS#8 key and X.509 certificate from DER, to and from PEM, `Debug`
  without the key; the client identifier generator (16 hexadecimal digits); unit tests
- [x] 3.5 Host information (design D7); unit tests before and after authorisation
- [x] 3.6 Apps: list with deduplication, the cut at 1000, "no answer" after 10 s; launch with one
  waiting at a time, busy, the 10 s limit and a late answer dropped; reports of added, updated and
  removed apps (design D6); unit tests for each
- [x] 3.7 Liveness: a round-trip message every 5 s after the greeting, lost after 16 s of silence,
  the round-trip time reported (design D8); unit tests with time passed in
- [x] 3.8 Wire tests against the openHAB binding at `c4b5f93e`: each of its byte strings for the
  greeting, code request, code, host information request, app list request, launch and
  round-trip message decodes with the crate's definitions to the same message the crate builds
  (name, code, client identifier, package substituted), and the SHIELD's answers it matches
  (access level, launch results, expired and wrong code) decode to the expected results; each
  test names the binding's method or constant it compares with (design, deviations)
- [x] 3.9 Unpair, only on a connection with an identity, refused locally otherwise (design D5);
  unit tests

## 4. Tokio layer

- [x] 4.1 TLS with `aws-lc-rs` passed explicitly (ADR 0006), any server certificate with the
  handshake signature verified, the identity as client certificate, the server fingerprint
  reported; TCP, TLS and the greeting's answer within 10 s (design D5, Bounds)
- [x] 4.2 The layer executes the core: one write and flush per message, a write the SHIELD does not
  take within 10 s ends the connection as lost, a request queue of 16, the timers (design D3,
  Bounds)
- [x] 4.3 The public API: connect, pair, host information, apps, launch, events, close;
  rustdoc with an example for each; verify `cargo doc` without warnings
- [x] 4.4 Discovery constants and the TXT parser (design D11); unit tests with and without the
  records
- [x] 4.5 The log test of design D10: a pairing and an app list at trace level, the log holds no
  code, client identifier, key or certificate

## 5. Simulated SHIELD

- [x] 5.1 `fake_tv::shield::SimulatedShield` as in design D12: reads one chunk per message unless
  announced, closes for the messages the SHIELD closes for, pairs, issues identities, answers and
  pushes, echoes round-trip messages, can go silent and split or join its writes, records what it
  received, configurable services; unit tests of the simulator's own rules
- [x] 5.2 End-to-end tests of `shield-remote` against it: pairing and a reconnect with the issued
  identity, "not paired" after the simulator forgets it, an announced list of 60 apps with
  duplicates, launch with both results and busy, app reports, a lost connection by
  silence, a service not offered, writes split and joined by the simulator

## 6. `atv-probe shield`

- [x] 6.1 The commands of design D13 with their options and help texts; the identity, client
  identifier and server fingerprint in private files next to the Android TV Remote identity;
  the warning on a changed fingerprint; tests of argument parsing and file handling
- [x] 6.2 README: a SHIELD section with working examples first, then what each command prints and
  what to report; verify every example command against `--help`
- [x] 6.3 Version 0.8.0 in `crates/atv-probe/Cargo.toml` and its changelog section; verify
  `cargo build -p atv-probe` and `atv-probe --version`
- [x] 6.4 `shield apps --banners <dir>` (design D13): the banners downloaded right after the list,
  safe file names, the extension from the type, the time, size and redirect limits, a summary of
  saved, skipped and failed; tests of the option, the names and extensions, and end to end with a
  test HTTP server (saved files, a 404, an oversized body); verify the README example against
  `--help`

## 7. Records

- [x] 7.1 `CHANGELOG.md`: the new crate and `atv-probe shield` under `## Unreleased`
- [x] 7.2 `THIRD-PARTY-LICENSES.md`: regenerate with `cargo about`; verify it is unchanged, since
  no dependency is new
- [x] 7.3 `docs/specs/rust-migration/PLAN.md`: progress of `shield-protocol`; verify
  `npx --yes @fission-ai/openspec@2.4.1 validate --changes --strict`

## 8. Device checks (maintainers, `atv-probe shield`)

Each on a SHIELD TV (2015, 2017 or 2019 model; name the model and firmware), unless stated.

- [x] 8.1 `discover` and `info`: the SHIELD is found, host information and the offered services
  are printed; note whether the media service (bit 32) is offered
  *(2026-12-19: passed, the maintainers' report. All checks of group 8 on a SHIELD TV 2019
  (P3430), Android 11, SHIELD software 9.2.2 (33.2.0.382). Services 81623: host information,
  framing, code expiry, round trip and apps, plus bits 0x11817 the crate does not name; media (32)
  not offered. TLS 1.3 with AES-256-GCM; host information with ABIs armeabi-v7a and armeabi.)*
- [x] 8.2 `pair`: the code shows on the TV, the pairing succeeds; a wrong code is reported and a
  new code works on the same run; after a SHIELD reboot `info` reports a full access level
  *(2026-12-19: passed, the maintainers' report.)*
- [x] 8.3 `apps`: the list is complete compared with the SHIELD's apps screen, duplicates are
  removed, names are in the SHIELD's language; the list was announced
  *(2026-12-19: passed, the maintainers' report; also `--banners`.)*
- [x] 8.4 `watch` while an app is installed, updated and removed on the SHIELD: each is reported;
  the round-trip times are printed and the connection stays for 10 minutes
  *(2026-12-19: passed, the maintainers' report; an update is reported as removed, then installed,
  as design D6 expects.)*
- [x] 8.5 `launch`: YouTube, Netflix and an app that is not installed; Kodi if installed; once with
  the SHIELD asleep. Note each result, and whether the app started from sleep
  *(2026-12-19: passed, the maintainers' report.)*
- [ ] 8.6 Two clients: pair `atv-probe` from two computers; both stay paired
- [x] 8.7 The Android TV Remote session (`atv-probe connect`) and `shield watch` run at the same
  time without affecting each other
  *(2026-12-19: passed, the maintainers' report.)*
- [x] 8.8 `unpair`, then `info`: access level none
  *(2026-12-19: passed, the maintainers' report.)*

## Workflow follow-up

- The driver change `shield-apps` is proposed after group 8: SHIELD pairing in the setup, and the
  installed apps as the source list of a SHIELD, replacing the static list.
- Archive this change after its device checks, in its own pull request.
