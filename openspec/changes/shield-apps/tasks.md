# Tasks

Four pull requests. **PR 1** (phases 1–4): the stored member, the list, the simulated SHIELD's
additions, the connection in the machine and the keeper; nothing a user sees, since nothing sets
the member yet. **PR 2** (phase 5): the media player. **PR 3** (phase 6): the setup, the texts and
the records. **PR 4** (phase 7, the last): the banners, after unfoldedcircle/integration-rust-sdk#193
is released and pinned; nothing else waits for it. Phases 1, 2 and 3 are file-disjoint and can
run in parallel worktrees; phase 4 needs 1 to 3; phase 5 needs 2 and 4; phase 6 needs 1, 2 and 4;
phase 7 needs 5, 6 and #193. Phase 8 is for the maintainers on devices.

Verification for every phase: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets
-- -D warnings`, `cargo test --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
--workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`.

## 1. The stored member (`src/store/`)

- [x] 1.1 `ShieldPairing { client_id, identity (PEM), fingerprint, needs_pairing }` and
  `Tv::shield` with getters and setters, stored as the member `shield` (design D9); `Debug`
  without key and certificate; unit tests: read and write, a record without the member, a member
  with a value out of range read as absent with a `warn`, `Debug` shows no secret
- [x] 1.2 `changed()` (`connection` for another member) and `merge` (the setup's member) (design
  D9); unit tests for each case of `merge` with and without a member
- [x] 1.3 `Tv::attention` with `ShieldNotPaired` after the existing reasons, and `check_backup`
  that also loads the SHIELD identity (design D8, D9); unit tests, among them a backup whose
  SHIELD key does not load is refused without a value of it in the message
- [x] 1.4 The option `store_fallback` in `Options`, on by default and for a record without it,
  stored as `store_fallback` (design D8); unit tests: the default, a record without the member,
  off read and written
- [x] 1.5 A fixture `devices.json` with a SHIELD member; verify an older record and this one
  round-trip unchanged through `tests/store.rs`

## 2. The list (`src/shield/list.rs`, pure)

- [x] 2.1 `ShieldApps` from the crate's `AppList`: `enabled` and `tv_app`, names trimmed and cut
  at 100 characters, an empty name as the package, the order by lower-case name then package, the
  suffix for equal names (design D3); unit tests for each rule and for 1000 apps
- [x] 2.2 Lookups: by name ignoring case, by package, the name of a package, and the fallback of
  design D5: the link from `apps.json` without `market://` and `https://play.google.com/`, else the
  package for the Play Store while `store_fallback` is on, else none; unit tests with the shipped
  `apps.json`: Netflix → `netflix://`, YouTube → `https://www.youtube.com`, Kodi and an unknown app
  → the package with the option on and none with it off
- [x] 2.3 `Pending`: reports applied 2 s after the last and at most 10 s after the first, removed
  then added within that time kept in place as an update, time passed in (design D4); unit tests
  for each, including a removal that stays a removal
- [x] 2.4 Extend `tests/machine_has_no_io.rs` to `src/shield/list.rs`

## 3. The simulated SHIELD (`crates/fake-tv`)

- [x] 3.1 A launch result per package (started, no such app, no answer) and the reports of an
  update as removed then added; unit tests

## 4. The connection, the keeper and the removal (`src/device/`, `src/shield/keeper.rs`)

Needs phases 1 to 3.

- [x] 4.1 The SHIELD part of the machine: states, events, effects, generations, wanted only with an
  identity without the mark while the remote connection is up and the TV is used, the SDK's retry
  policy, `Stopped` and `Store(ShieldNeedsPairing(true))` on "not paired", never a `Link` (design
  D2); unit and property tests: never connected without the remote connection, at most one
  attempt, no `Link` from SHIELD events, late events dropped, out of `Stopped` only with a new
  identity
- [x] 4.2 `Route::ShieldOrLink` and the rejections "service unavailable" (design D5); unit tests
  for each state of the SHIELD and remote parts
- [x] 4.3 The SHIELD connector on the network seam (`network.rs`) and its execution in the task:
  open, stop, the list request at each connection, the reports forwarded to the keeper, the launch
  with `SHIELD_COMMAND_LIMIT` = 5 s and the answers ok, not found (and a list read), timeout, and
  no fallback after a sent launch (design D2, D5); tests of the task with the scripted network and
  with the simulated SHIELD
- [x] 4.4 The keeper: `apps.json` read and written atomically with its bounds, the published
  `watch<Arc<ShieldApps>>`, the input of 16 (design D4); tests against the simulated SHIELD: a
  list, reports with the quiet time, a damaged `apps.json`, a restart with the kept list
- [x] 4.5 The registry: unpair within 5 s and the deletion of `<data dir>/shield/<tv id>/` when a
  SHIELD member disappears (removal, turned off, restore), at most 4 jobs; the deletion of the
  directories of TVs not configured at the start (design D10); tests with the simulated SHIELD
  (it records the unpair) and with a SHIELD that does not answer
- [x] 4.6 The log: `info`, `debug` and `warn` lines of design D12; a test captures a connection,
  a list and a launch at trace level and finds no key, certificate, client identifier or banner
  address

## 5. The media player (`src/entities/`)

Needs phases 2 and 4.

- [x] 5.1 The source list from the keeper's snapshot for a SHIELD with a list, the built-in list
  otherwise (`shield-apps` "A SHIELD's source list holds its installed TV apps"); tests with the
  SDK's test client: the list, a change after a report, the list at the start from the kept file
- [x] 5.2 `select_source`: the SHIELD's list first by name and package, then `apps.select`
  (`app-launching` MODIFIED); `Command::LaunchShield { package, fallback }`; tests with the test
  client for ok, not found, timeout, the link fallback, the Play Store fallback, "service
  unavailable" with the option off, an input and a built-in name the SHIELD does not have
- [x] 5.3 The name of the foreground app from the SHIELD's list first (`app-launching` MODIFIED
  "The foreground app is named in a fixed order"); unit tests of `present`
- [x] 5.4 A SHIELD app shows the picture chain of `app-metadata` D8 until phase 7 (design D6); a
  test with the test client: media image, then the store icon with the option, then the Android
  TV image

## 6. The setup and the records (`src/setup/`, `src/shield/setup.rs`, `locales/`, docs)

Needs phases 1, 2 and 4.

- [x] 6.1 The SHIELD pairing after the reading for a TV that reports NVIDIA: the advanced offer
  page, connect and code request, the code page with `^[0-9]{6}$`, a new code after a wrong,
  expired or replaced one, at most 5 codes, the reading of the list and banners within 30 s, the
  confirmation to continue without the apps, the list written to the data directory (design D7);
  tests with the SDK's test client and the
  simulated SHIELD for each path, an abort at each page, and a TV of another manufacturer that is
  never connected on port 8987
- [x] 6.2 The menu action `pair_shield`, not advanced, offered only while a configured TV reports
  `NVIDIA` (since the change `sdk-update-2` through the SDK's `action_applies`, which also lists
  only the SHIELDs on its device page); for the chosen TV its client identifier reused, the mark removed,
  `error.not_shield` (design D8); tests with the test client: no SHIELD configured (not offered),
  a SHIELD paired before, a SHIELD paired again, another TV next to a SHIELD
- [x] 6.3 The settings fields `shield_apps` and `store_fallback`, shown only with a member;
  `shield_apps` cleared → the member removed; `store_fallback` stored (design D8); tests: the
  fields' presence, the store without the member, the unpair of 4.5, the option off and on
- [x] 6.4 The mark on the device page (design D8); a test with a stored mark
- [x] 6.5 The texts of design D11 in all 15 catalogs of `locales/`, German and French with care,
  the other 13 as initial translations listed in the PR for review; "SHIELD" and "Android TV" not
  translated; verify the catalogs load in the existing catalog test (no count of languages or keys)
- [x] 6.6 A log test of a setup with a SHIELD pairing at trace level: no code, key, certificate or
  client identifier
- [x] 6.7 `CHANGELOG.md` under `## Unreleased`: the installed apps of a SHIELD as sources, the
  second pairing in the setup, the menu action for configured SHIELDs and the option for the Play
  Store
- [x] 6.8 The driver's README: the SHIELD's installed apps, the second code, the menu action, what
  is stored and that a backup holds the SHIELD's pairing; verify the menu texts against `en_US`
- [x] 6.9 `docs/specs/rust-migration/PLAN.md`: the M9b row and the §10 progress of `shield-apps`;
  verify `npx --yes @fission-ai/openspec@2.4.1 validate --changes --strict --no-interactive`
- [x] 6.10 `THIRD-PARTY-LICENSES.md`: regenerate with `cargo about`; verify it is unchanged, since
  no dependency is new

## 7. Banners (PR 4, after unfoldedcircle/integration-rust-sdk#193)

Needs phases 5 and 6 and #193 in a released SDK revision.

- [x] 7.1 Move the SDK pin to a revision with #193 (`ucr-integration` and
  `ucr-integration-testing` in `Cargo.toml`), and adapt to what changed between the pins; verify
  the full verification line and that `THIRD-PARTY-LICENSES.md` regenerated with `cargo about`
  shows only the expected changes (done by the change `sdk-update-2`: the pin at `c2158c2`, the
  licence list unchanged)
- [x] 7.2 A banner HTTP server in `fake-tv` for the simulated SHIELD's apps, with a port that
  changes per list and a stop 20 s after the last request, as the SHIELD's (design D6;
  `shield-protocol` D6); serves PNG and a body over 5 MiB on request; unit tests (only with
  `ShieldConfig::banners`, see the deviations of phase 7)
- [x] 7.3 The keeper downloads banners with `ArtworkStore::fetch` four at a time, only from the
  connection's address, at most 5 MiB, and keeps them with #193's `keep` under the package in the
  TV's scope; `remove` for a removed app; the limit of kept images set to 16 MB (design D6); tests
  against the simulated SHIELD and its banner server: a list with banners, a banner at another
  host, an oversized banner, an update that replaces a banner, a removal
- [x] 7.4 `Picture::Banner` between the media image and the icon, `artwork_source` with the kept
  key and its fallback (design D6; `app-metadata` MODIFIED); unit tests of the order and a test with
  the test client that the banner's URL is the same after a restart of the driver
- [x] 7.5 The setup reads the banners after the list within 30 s (design D7), and the registry
  clears the TV's artwork scope with the removal of D10; tests with the test client (the
  registry part; the setup keeps no banners, which the keeper loads at the connection that
  follows: a deviation of phase 7)
- [x] 7.6 `CHANGELOG.md`: the banners of a SHIELD's apps as their image

## 8. Device checks (maintainers)

Each on a SHIELD TV (2015, 2017 or 2019 model; name the model and firmware) with a Remote Two or
Remote 3 (name it) and the preview archive of PR 3; the banner part of 8.5 with that of PR 4.

- [ ] 8.1 New setup of a SHIELD: the second code shows, the source list equals the SHIELD's apps
  screen (enabled TV apps), names in the SHIELD's language; the advanced setup with the checkbox
  cleared stores the TV with the built-in list
  Partial result (2026-12-20, the maintainers, SHIELD TV 2019 (P3430), Android 11, SHIELD software
  9.2.2 (33.2.0.382), with PR 4): the setup read the apps; the advanced setup with the checkbox
  cleared is still to be checked
- [ ] 8.2 In the setup: a wrong code, then a code left to expire; each time a new code shows and
  the page says why
- [ ] 8.3 While a Remote uses the SHIELD: install, update and remove an app; the source list
  changes about 2 s later, an update does not remove the app from the list (watch the Remote's
  source list or the driver's `debug` log)
- [ ] 8.4 Two clients: the driver and `atv-probe shield pair` from a computer; both keep working
  (`shield-protocol` 8.6)
- [ ] 8.5 Launch from the source list: YouTube, Netflix, Kodi; once with the SHIELD in standby;
  note the time until the app shows. Banners: the image of each app in front; note the number and
  total size of `shield/<tv id>/banners/`
  Partial result (2026-12-20, the maintainers, SHIELD TV 2019 (P3430), Android 11, SHIELD software
  9.2.2 (33.2.0.382), with PR 4): the banners were loaded and show on the Remote; launching an app
  works, and Kodi opens directly. YouTube, Netflix, the launch from standby, the times and the
  banner folder are still to be checked
- [ ] 8.6 A SHIELD configured before this version: an activity's buttons keep working; the menu
  action "Pair the apps of a SHIELD" is offered (and is not offered on a Remote with no SHIELD
  configured), lists only the SHIELDs when another TV is configured, pairs the apps; the source list changes and the buttons still work
- [ ] 8.7 Remove the Remote's pairing in the SHIELD's settings: the TV is marked on the device
  page, the remote control works, Netflix opens by its link, Kodi opens through the Play Store
  (note whether it shows the store page or the app), and with the option for the Play Store off
  Kodi answers "service unavailable"; the menu action pairs again
- [ ] 8.8 Remove the TV: the SHIELD no longer lists the Remote as paired, `shield/<tv id>/` is gone
- [ ] 8.9 With the Remote in standby, install an app; wake the Remote: the app is in the source
  list within a few seconds

## Workflow follow-up

- Archive this change after its device checks, in its own pull request.
