# Tasks

Five pull requests, each leaves the driver working:

| PR | Phases | What a user gets | Waits for | Size (lines, with tests) |
|---|---|---|---|---|
| 1 | 1–3 | nothing visible: the stored member, the connection, the removal | — | about 3,500, of them 1,000 moved |
| 2 | 4 | nothing yet, since nothing sets the member: lists, sources, switching, starting apps | PR 1 | about 3,500 |
| 3 | 5 | **ADB can be set up**: inputs and installed apps as sources | PR 2 | about 2,800, of them 700 texts and guide |
| 4 | 6 | the app in front, the input shown, what plays, the images | PR 2; tested best after PR 3 | about 3,500 |
| 5 | 7 | the user's own commands | PR 3 | about 1,000 |

The sizes are estimates after the pull requests of `shield-apps` (#275: 5,000 lines, #276: 2,900,
#277: 900, #280: 1,900). Preview archives go to testers after PR 3 and after PR 4.

Phases 1 and 2 touch different files and can run in parallel worktrees; phase 3 needs both. PR 3 and
PR 4 can be built in parallel after PR 2: they share only `CHANGELOG.md` and the guide.

**Agents.** The complex phases and every review that is not trivial are for Fable, each a fresh agent;
the others for Opus with high effort. Phases 3 and 4 were done by Opus with extra high effort.

Verification for every phase: `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets
-- -D warnings`, `cargo test --locked`, `RUSTDOCFLAGS="-D warnings" cargo doc --locked --no-deps
--workspace`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`.

## 1. The installed apps as a module of their own (`src/installed/`, `src/shield/`)

Suggested agent: Opus, high effort (a move without a change in behaviour).

- [x] 1.1 `ShieldApps` moves to `installed/list.rs` as `InstalledApps`, with an optional activity per
  app; the source of the entries (the SHIELD's `enabled` and `tv_app`) and the quiet time of reports
  stay in `shield/` (design D1); the existing unit tests move with it and pass unchanged
- [x] 1.2 The file (`render`, `parse`, `load`, `store`, `remove`, `remove_others`) moves to
  `installed/file.rs`, with the directory name given by the caller; a file of the last version is read
  and written unchanged, an app with an activity round-trips; `tests/shield_apps.rs` passes unchanged
- [x] 1.3 `tests/machine_has_no_io.rs` names `installed/list.rs`

## 2. The stored member (`src/store/`)

Suggested agent: Opus, high effort.

- [x] 2.1 `Adb { key (PEM), port, needs_authorisation }` and `Tv::adb` with getters and setters, stored
  as the member `adb` (design D13); `Debug` without the key; unit tests: read and write, a record
  without the member, without a port, with a port of 0, with a key that is no text (read as absent with
  a `warn` that names only the TV)
- [x] 2.2 `changed()` and `merge` for the member (design D13); unit tests for each case of `merge` with
  and without a member, among them a mark set by the driver while the setup is open, and a TV paired
  again that keeps its member
- [x] 2.3 `Tv::attention` with `AdbNotAuthorised` after the existing reasons, and `check_backup` that
  loads the key; unit tests, among them a backup whose key does not load is refused without a value of
  it in the message
- [x] 2.4 A fixture `devices.json` with a member `adb`; it and the older fixtures round-trip unchanged
  through `tests/store.rs`

## 3. The connection and the removal (`src/device/`)

Needs phases 1 and 2. Suggested agent: Opus, extra high effort. **Review by a fresh agent**: the machine
(when ADB is wanted, asleep and stopped) and the removal.

- [x] 3.1 The dependency `adb-client` in the driver; `THIRD-PARTY-LICENSES.md` regenerated; the target
  `adb_client` in `DRIVER_TARGETS` (design D1)
- [x] 3.2 The ADB part of the machine: states, events, effects, generations, retries with the TV's
  reconnection settings, `Asleep`, `Stopped`, the mark for the key of the attempt (design D2); unit
  tests for each row of the state table and each kind of error; property tests: never connected
  without the remote connection, at most one attempt, no `Link` from ADB events, late events dropped,
  no further attempt after a failure while the TV is off, out of `Stopped` after "not authorised"
  only with a new member
- [x] 3.3 The ADB connector on the network seam; the task opens and stops the client and reports its
  end (design D2); tests with the scripted network and with the simulated ADB device: a TV that answers
  after 6 minutes of paused time, a connection reset in standby, one kept in standby, a TV that does not
  know the key (its record shows no offer), a TV that asks for TLS
- [x] 3.4 `Command::Adb` with the kinds open app and show input, `Route::Adb` and `Route::AdbOrRemote`
  with the fallback decided when the command is sent, the limit of 5 s, the rejection "ADB is not
  connected" (design D6); unit tests for each state of both parts; tests of the task: started, not
  started, no answer, connection lost meanwhile (no fallback)
- [x] 3.5 The registry: when the member disappears, a job connects with the old key, removes the
  helper's file within 5 s and deletes `<data dir>/adb/<tv id>/`; the queue of 4 is shared with the
  SHIELD's jobs; directories without a TV are deleted at the start (design D12); tests with the
  simulated ADB device and with one that does not answer
- [x] 3.6 Info and debug lines (design D14), and a log test at trace level with a connection and a
  refused key: neither the key nor the public form in the log
- [x] 3.7 The size of the release executable before and after, noted in the pull request
- [x] 3.8 `CHANGELOG.md`: nothing yet; the entry comes with 5.7

## 4. The lists, the sources and the switching (`src/adb/`, `src/entities/`)

Needs phase 3. Suggested agent: Opus, extra high effort, for 4.2 and 4.3; Opus, high effort, for the rest.
**Review by a fresh agent**: the keeper (restarts, a slow TV, a task that ends).

- [x] 4.1 `adb/sources.rs`: the inputs joined from the helper and the two shell queries, which are
  offered, their names, order, unique names over inputs and apps, the lookup by name, package and
  `HDMI <n>`, the fallback of each entry (design D5, D6); unit tests with the outputs of the devices in
  `crates/adb-client/tests` (made anonymous there): a Hisense, a Philips and a Sony TV, a box without
  inputs, a hidden input, two apps with one name, an archived app
- [x] 4.2 `adb/keeper.rs`: per TV, given the client's requests at each connection; starts the helper,
  reads apps and inputs, publishes the lists and writes the file when they changed; the restarts of
  design D3 (design D3, D5); tests with the simulated ADB device and paused time: a list, a kept list
  after a restart, a damaged file, each row of the table of restarts, exit codes 69 and 71, an app
  installed during a standby on a connection that stays
- [x] 4.3 A TV whose helper cannot run: the inputs from the shell, the built-in apps (design D4); a
  test with the simulated device without a helper
- [x] 4.4 A SHIELD paired for its apps: ADB does not read the apps (design D5); a test with the
  simulated SHIELD and the simulated ADB device behind one TV: the list, the start of an app, and the
  SHIELD's apps turned off while ADB stays (the apps are read over ADB at once)
- [x] 4.5 The media player: `source_list`, `source` and `media_title` named by the list,
  `select_source` in the order of design D6; `apps` read again after "not found"; tests with the test
  client: each row of the table of design D6, a button with an earlier name, `HDMI 2` with a named
  input
- [x] 4.6 `tests/machine_has_no_io.rs` names `adb/sources.rs`
- [x] 4.7 The findings of the review (design "Phase 4", the points with "review"): a stored name whose
  entry got or lost its addition; an answer that names no input; a standby without the helper; a kept
  file with damaged inputs, and the reason it is ignored without a name; a start of the helper that ends
  the connection; a test for each
- [x] 4.8 The ways to show an input of `adb-helper` D7 (design D6): the manufacturer and the model from
  the Android TV Remote connection, one limit for the selection; tests with the simulated ADB device: a
  Philips TV with and without its TV app, a Sony TV with and without a port, another TV, the limit
  across two ways

## 5. The setup, the texts and the guide (`src/adb/setup.rs`, `src/setup/`, `locales/`)

Needs phase 4 for its effect, phase 2 for its code. Suggested agent: Opus, high effort. **Review by a
fresh agent**: what the pages say about security, and each way out of the conversation.

- [x] 5.1 The menu action `setup_adb`: advanced, applies to a TV with Android 11 or newer or an unknown
  version (design D11); tests with the test client: offered, not offered outside the advanced setup, an
  Android 9 TV not offered
- [x] 5.2 The conversation of design D11, through the setup's network seam; the key made off the async
  threads; tests with the simulated ADB device: allowed with and without "Always allow", not answered,
  allowed at the third dialog, a known key with a new port (no dialog), nothing at the port, TLS, an
  abort at each page (nothing stored)
- [x] 5.3 The checkbox on the options page, the row on the device page, the mark (design D12); tests
  with the test client: turned off, both states of the row, the mark shown, preselected and gone after
  the action
- [x] 5.4 The texts of design D15 in all 15 catalogs; German and French checked with care; the pull
  request lists the others for review
- [x] 5.5 A restore with a TV with ADB (`tests/backup.rs`); the log test of 3.6 extended by a setup
- [x] 5.6 `docs/settings.md`: a section for ADB after the pattern of the SHIELD's: what it gives, the
  risk, the preparation per kind of TV, ADB Auto-Enable as an example with its risk, the port, the 7
  days, a TV that needs minutes, archived apps, turning it off and removing the key on the TV, the
  devices it was checked on
- [x] 5.7 `CHANGELOG.md`: ADB with inputs and installed apps as sources; `PLAN.md`: a row for
  `adb-protocol`, `adb-helper` and `adb-features`, and ADB out of the row "Out of scope"

## 6. The app in front, what plays, the images (`src/adb/`, `src/entities/`)

Needs phase 4. Suggested agent: Fable. **Review by a fresh agent**: the choice of the
session, the two sources of the app in front, and Google Cast next to ADB.

- [x] 6.1 `adb/front.rs`: the last change of either source, the home screen after 2 s, "not in use",
  when the shown input is asked for (design D7); unit tests with the sequences seen on devices: a
  start of an app, a wake-up with a short launcher activity, the screensaver and its end, standby, two
  quick changes
- [x] 6.2 `adb/media.rs`: which session, its state, the position from the moment of the line, the
  report after more than 5 s, shared with `entities/cast.rs` (design D8); unit tests: no media button
  session (Android 11), an old paused session of another app, the input app with and without a title,
  playing with speed 0, repeated states, a skip; the tests of Google Cast pass unchanged
- [x] 6.3 The keeper follows the events: `watch`, "missed", the artwork of the shown session, the query
  of the shown input every 10 s while one is shown (design D3, D7, D8); tests with the simulated ADB
  device: a song, a change of the app, an input changed on the TV, the end of the helper clears the
  media
- [x] 6.4 The state of the media player with Google Cast, ADB and the remote connection (design D7,
  D8); the four features (design D8); tests with the test client: only ADB, both with the same video,
  both with different media, the features after setting ADB up and turning it off
- [x] 6.5 The images of the apps kept with the SDK, loaded one at a time, removed with their app;
  artwork as bytes (design D8, D9); tests: an app without a banner gets its icon, a second start loads
  nothing, an image that is too large, turned off
- [x] 6.6 The log test extended by a session with a title: neither title nor artist in the log
- [x] 6.7 `CHANGELOG.md` and the guide: what plays, the images, Google Cast first
- [x] 6.8 What was shown stays for up to 2 s between two titles (design D8; from #292, after the phase):
  unit tests with the times of the log, a test with the simulated ADB device

## 7. The user's own commands (`src/entities/remote/`, `src/profiles.rs`, `src/device/`)

Needs phase 5. Suggested agent: Opus, high effort. **Review by a fresh agent**: the bounds, and what a
command can do to the commands that wait behind it.

- [x] 7.1 `ADB:` names in `send_cmd` and `send_cmd_sequence`, checked before anything is sent, 5 of the
  8 s each; held once; the answers of design D10; unit tests and tests with the test client for each row
  of its table
- [x] 7.2 The entry `adb` of a profile, offered only for a TV with ADB (design D10); unit tests: valid,
  both kinds, too long, a name that is no command name; the shipped profiles load unchanged
- [x] 7.3 The log lines of design D10; a log test: a command that works, one that fails, one without an
  answer and a refused one, at info and at debug; the output of one that works is not in the log
- [x] 7.4 The sentence about commands on the first page of the setup, in 15 languages (design D11)
- [x] 7.5 `docs/command_mapping.md`: `ADB:` with examples that change nothing for good, the bounds, the
  profile entry, and that commands are in the log (no passwords); `docs/settings.md`; `CHANGELOG.md`

## 8. Device checks (maintainers)

On the SHIELD TV (Android 11) and the onn 4K Pro (Android 14, ADB Auto-Enable), with a Remote Two or
Remote 3 (name it) and the preview archive of PR 3 for 8.1 to 8.5, of PR 4 for the others.

- [ ] 8.1 Set up ADB: once without "Always allow", then with it; the page tells the difference. Again
  with the same port: no dialog. Once with a port where nothing answers: does the page that shows again
  keep the port? Do the texts name the question and the checkbox as the TV does, in German and French?
  Leave the question of the TV unanswered: does the page stay for the two minutes it names, or does the
  Remote end the setup before?
- [ ] 8.2 The source list: every app of the TV's launcher with its name; on the SHIELD once with and once
  without the pairing of its apps
- [ ] 8.3 Start apps from the source list; note the time. On the onn an archived app. The same with the
  TV in standby: does the screen come on, and is the app in front (design D6)?
- [ ] 8.4 Restart the TV: the remote control works, sources fall back; note when ADB is back
- [ ] 8.5 Clear the allowed keys on the TV: no dialog shows, the device page has the mark, the remote
  control works; set up ADB again. Turn ADB off: `/data/local/tmp` holds no file of the driver
- [ ] 8.6 What plays: a music app, YouTube, Netflix; pause, skip, change the app, the screensaver;
  compare with the TV. With Google Cast media information on, cast a video and seek. On the SHIELD an
  old paused session behind another app
- [ ] 8.7 Standby for an hour with the Remote awake: does the connection stay, does the TV go to its
  deep standby as without ADB (power draw, if it can be measured; else what the TV shows)? What shows
  after the wake-up?
- [ ] 8.8 Two clients: two drivers, or the driver and `atv-probe adb helper watch`, at the same time;
  turn ADB off in one of them: does the other keep its helper?
- [ ] 8.9 A day on a Remote with one TV with ADB: the memory of the driver at the start and at the end,
  and with the lists, images and media of that TV
- [ ] 8.10 With the archive of PR 5: `ADB:settings get global device_name` on a button, once held;
  the debug log holds the command and not the answer. `ADB:setings` (a typing error): the log at
  info says what failed. Hold a physical button and one on the activity screen: how often does the
  log say that the command ran?

## 9. Device checks (testers with TV sets, #292)

With the preview archive of PR 3 for 9.1 to 9.3, of PR 4 for the others. Name the model and the Android
version. Report no titles and no app lists.

- [ ] 9.1 Hisense (Android 14, ADB Auto-Enable; one TV on another port than 5555): the setup with the
  port, the inputs with the names given on the TV
- [ ] 9.2 Hisense, Sony (Android 12), Philips (Android 11): select each HDMI input. Does the TV show it?
  If not, what did the Remote answer, and which `method` does the debug log name? On the Sony also an
  input without an HDMI port. Once with the TV in standby
- [ ] 9.3 The same TVs: is an input missing in the list, or one too many? Does an input hidden on the TV
  stay away?
- [ ] 9.4 Does the helper run (the installed apps are in the source list)? If not, the debug log
- [ ] 9.5 Change the input with the TV's own remote: does the Remote show the new one within 15 s?
- [ ] 9.6 What plays in two apps; while an input is shown there is no media information
- [ ] 9.7 Standby over night and the wake-up; a restart of the TV

## Workflow follow-up

- Archive `adb-protocol`, `adb-helper`, `remote-entity`, `app-metadata`, `voice-assistant` and
  `shield-apps` before this change (design "Order of the archives").
- Archive this change after its device checks, in its own pull request.
