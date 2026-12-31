# Tasks

## Order and dependencies

M6b starts after M3c is merged. It builds on M3c's sequencer, plan, handler, reducer and view.

- Phases 1, 2 and 3 are independent and can run in parallel worktrees.
- Phase 4 needs 3.
- Phase 5 needs 3 and 4.
- Phase 6 needs 2, 4 and 5.
- Phase 7 needs 1 and 6.
- Phase 8 comes with 7.
- Task 6.5 needs M7 (#242) merged; if M7 is not merged when phase 6 runs, it is left to M7's
  task 5.3 and checked off with a note.
- Task 7.3 needs integration-rust-sdk#180 released. It can be done after the rest of this change
  is merged, as its own small pull request.
- Phase 9 (device checks) needs a preview archive with phase 7 and M6a's device checks
  (its tasks 8.1 to 8.9).
- Phase 10 comes last.

File ownership, so parallel worktrees do not collide. Paths are relative to
`crates/intg-androidtv/` unless stated.

| Phase | Owns |
|---|---|
| 1 | `crates/fake-tv/` (`src/cast.rs` new, `src/simulated.rs`, `src/lib.rs`, `Cargo.toml`) |
| 2 | `src/entities/cast.rs` (new) |
| 3 | `src/device/machine.rs` |
| 4 | `src/device/commands.rs`, `src/device/network.rs`, `Cargo.toml` |
| 5 | `src/device/task.rs`, `tests/device_task.rs`, `tests/support/` |
| 6 | `src/device/view.rs`, `src/entities/state.rs`, `src/entities/plan.rs`, `src/entities/media_player.rs`, `src/entities/mod.rs` |
| 7 | `tests/cast.rs` (new), `tests/network.rs`; task 7.3 also the SDK pin in `Cargo.toml` and `Cargo.lock` of the repository root |
| 8 | `CHANGELOG.md`, `docs/specs/rust-migration/PLAN.md` |

`tests/machine_has_no_io.rs` gets one line from phase 2.

Every phase ends with these passing:

- `cargo fmt --all -- --check`
- `cargo clippy --locked --all-targets -- -D warnings`
- `cargo test --locked`
- `cargo deny check licenses sources`

## 1. A simulated Cast receiver in `fake-tv`

- [x] 1.1 Create `crates/fake-tv/src/cast.rs` with `SimulatedCast` (design D12):
  - a TLS listener with the simulated TV's certificate;
  - CONNECT, PING/PONG and GET_STATUS answered; SEEK and SET_VOLUME recorded and answered with a
    status;
  - the test sets the running app, the media status and the volume, refuses the next request
    with a type, silences PING, or closes the connection.

  It is built on `google-cast`'s public `framing` and `message` modules (a normal dependency of
  `fake-tv`). Verify with tests in the crate: a `google_cast::api::TlsConnector` with
  `config_without_identity()` connects to it and sees the app, media and volume that were set; a
  seek and a volume level are recorded with their values; a refused request fails with
  `Refused`; a silenced receiver ends the client with `Lost` after 20 s of paused time.
- [x] 1.2 Add `cast: bool` to `TvConfig`, so that one `SimulatedTv` serves the remote service and
  Google Cast at one address and reports its Cast port. Verify the existing tests of `fake-tv`,
  `androidtv-remote` and `intg-androidtv` pass unchanged, and a new test that a TV with `cast`
  answers on both ports.

## 2. The Cast part of the reducer (pure)

- [x] 2.1 Create `src/entities/cast.rs` with `CastView` and the mapping of design D6: title,
  artist, album, type, duration rounded down, the title fallback (Cast display name looked up in
  the package names exactly, else as reported, else the foreground app). Verify with table tests
  of `cast-media-info`:
  - "Song starts" (215.4 → 215);
  - "Next item without an album";
  - "A report with the position only";
  - "Music";
  - every metadata type, including an absent one (no value) and `Other(7)` (`video`);
  - a title fallback for a display name that is a package in the table and one that is not.
- [x] 2.2 Add the binding of design D7 (session id, bound app, first seen, the 3 s grace,
  hidden while another app, the home screen or the screensaver is in front, or the TV is off).
  Verify with table tests of every scenario of the spec delta "Google Cast information belongs
  to the app it started with", and these cases:
  - a session first seen 3.5 s before an app change stays with the app before;
  - a new session id replaces the binding;
  - home screen and back shows the session again.
- [x] 2.3 Add the position rules of design D8:
  - the expected position;
  - at once on a state change, a duration change, other media, or a jump of more than 5 s;
  - otherwise at most every 30 s;
  - the time from `taken`;
  - no position from a report without `current_time`.

  Verify with table tests over times:
  - "Continuous playback" (60 s of reports each second give two or three positions);
  - "Paused";
  - every scenario of the spec delta "A position that does not follow is reported at once";
  - the reported time equals the wall time of `taken`.
- [x] 2.4 Add the playback state and the Cast volume of design D9:
  - the state map, and `IDLE` hiding the media;
  - "Cast volume applies", with `volume` round(level × 100) and `muted`;
  - `fixed` and no level do not apply.

  Add `lost()` of design D10. Verify with table tests of `cast-media-info` "Paused" and
  "Playback ended", the spec delta "The volume through Google Cast is reported as Google Cast
  reports it", and "Google Cast cannot be re-established" (after `lost()` the state is by app
  and the Cast fields are none).
- [x] 2.5 Add the media image field: the first image address of the shown session, exactly as
  Google Cast reports it, none while the session is hidden or reports no image (design D11).
  Verify with table tests: "Artwork" (two images → the first); a Plex address with
  `width=1920&height=1080&X-Plex-Token=…` is kept byte for byte (no size rule in the driver);
  no image → none; a hidden session → none.
- [x] 2.6 Add the request computation of design D4 (`Seek`, `SetVolume`, `Up`, `Down`,
  `MuteToggle` from a snapshot). Verify with table tests:
  - 40 % + 5 → 0.45;
  - 95 % + 10 → 1.0;
  - 3 % − 5 → 0.0;
  - muted → unmute;
  - unknown mute → mute (D-PV-3).

  Add `src/entities/cast.rs` to `tests/machine_has_no_io.rs`.
- [x] 2.7 Playing at speed 0 is shown as buffering (Deviations; #324, after the change); the way through the
  driver in `tests/cast.rs`, with a video the user left without a report (#149).

## 3. The machine

- [x] 3.1 Add to `src/device/machine.rs` (design D3):
  - `Event::CastReport { generation, volume }`;
  - `Present::Cast { generation }` and `Present::CastLost` with the flag `shown`;
  - `Route::CastVolume` and `Route::CastVolumeOrKey` in the gate;
  - the Cast notices.

  Verify with table tests:
  - a report of another generation gives nothing;
  - `Present::Cast` after a report;
  - `CastLost` after a failed attempt, after an unstable end, after the TV switched off, and
    after the option turned off, but not after a stable end with its immediate attempt, and once
    only while attempts keep failing;
  - `CastVolumeOrKey` executes on the Cast generation while `volume` is true, on the remote
    generation otherwise, and is rejected without either;
  - `CastVolume` is rejected 503 while `volume` is false;
  - the first failed attempt is an `info` notice and the next ones `debug`.
- [x] 3.2 Extend M3a's property tests. Every `Execute` names a current generation of the
  connection its route allows, and `CastLost` never follows `CastLost` without a `Present::Cast`
  in between. Verify both pass.

## 4. Commands and the network seam

- [x] 4.1 Add `Command::Seek(u32)`, `Command::SetVolume(u8)`, `Command::Volume { change, key }`
  with `VolumeChange::{Up(u8), Down(u8), MuteToggle}` and their routes to
  `src/device/commands.rs`. Add `CommandError::Cast(google_cast::ErrorKind)` mapped as design D4
  (500 for `Refused`, `Timeout`, `NoMediaSession`; 400 for `InvalidRequest`; 503 for the
  others). Add `google-cast` to `Cargo.toml`. Verify with unit tests of `route()` and of the
  mapping to `entity::CommandError`, and that the existing tests of `commands.rs` pass.
- [x] 4.2 Add `type Cast: CastConnector` and `fn cast(&self)` to `Network` (design D1).
  `TvNetwork` holds a `TlsConnector` with `config_without_identity()` on port 8009, and
  `with_cast_port`. Verify `cargo doc --no-deps -p intg-androidtv` builds without warnings.

## 5. The device task

- [x] 5.1 In `src/device/task.rs` (design D2):
  - execute `OpenCast` (resolve a host name, then connect, within the attempt) into the Cast
    slot;
  - turn its result, its `watch` and its `closed()` into `CastConnected`, `CastReport` and
    `CastEnded`;
  - `Stop` of a Cast generation closes the session in a spawned task bounded at 1 s;
  - pass `Present::Cast` and `Present::CastLost` to the view;
  - pass the option from the record instead of `false`.

  Give the test networks of `tests/support/` a fake connector and session. Verify the M3a test
  that every `Effect` is executed still passes.
- [x] 5.2 Execute `Execute` on a Cast generation (design D4): the request from the snapshot of
  that session, the 5 s limit, the result mapped; `Command::Volume` on the remote generation as
  one short key press. Verify in `tests/device_task.rs` with the fake connector and paused time:
  - a seek reaches the session with its value and answers "ok";
  - a refused seek answers 500;
  - a request without an answer answers 500 after 5 s while a key sent after it waits for it
    and is then sent;
  - two `volume_up` in a row with a step of 5 from 40 % set 0.45, then 0.5;
  - `volume_up` with a fixed volume presses the key;
  - `volume_up` while Google Cast is down presses the key.
- [x] 5.3 Add to `tests/device_task.rs`:
  - a connector that never returns: the remote connection is up and a key is sent meanwhile,
    and the attempt is stopped after 10 s;
  - a lost session after 5 minutes: re-opened at once, no `cast_lost` in between;
  - a lost session whose re-open fails: one `cast_lost`;
  - standby of the Remote closes the Cast session and the remote session;
  - `stop()` with a Cast session that does not answer its close ends within the 2 s shutdown
    bound;
  - a report of a stopped generation reaches no view.

## 6. The entity

- [x] 6.1 Add `TvView::cast(&mut self, state: &CastState)` and `TvView::cast_lost(&mut self)` with
  empty defaults (`src/device/view.rs`). Verify `NoView` and the test views compile unchanged.
- [x] 6.2 In M3c's `src/entities/state.rs`:
  - let `PlayerState` own the `CastView` of phase 2 and pass it every foreground app and power
    report with the time the view reads (`tokio::time::Instant::now().into_std()` and
    `SystemTime::now()`);
  - publish its fields (state, title, artist, album, type, image, duration, position with
    `position_at`, volume, muted);
  - send `clear_media()` before the title when nothing of Google Cast is shown.

  Verify with table tests:
  - every scenario of `media-player-entity` "Media information does not outlive what it
    describes" with Google Cast;
  - "The state follows the TV" with a paused Cast session (`PAUSED`);
  - the TV off with a playing session (`OFF`, media cleared);
  - M3c's tests pass unchanged.
- [x] 6.3 In M3c's `src/entities/plan.rs` and `src/entities/media_player.rs` (design D5):
  - the volume plan with "Google Cast volume" is one `Command::Volume` step with the record's
    step;
  - the handler sends `Volume(v)` and `Seek` as runs, or answers 503 at once without their
    option.

  Verify with unit tests: each command with each combination of the two options; `seek` and
  `volume` without their option answer 503 and send nothing; the existing tests of M3c that
  answered 503 for `volume` and `seek` are replaced by these.
- [x] 6.4 In `src/entities/mod.rs`, give the view the entity configuration it needs for "Google
  Cast volume" (M3c's `EntityConfig`). Verify with a unit test that a change of the option in
  the record changes what the view shows for `volume` at the next report.

- [x] 6.5 When M7 is merged: give the media image field to M7's `present` as
  `Picture::Media(url)`, shown with `PlayerArtwork::show(ImageRequest::new(url).or(next))` where
  `next` is the next picture of M7's order (design D11). Verify with unit tests of `present`:
  a Cast image wins over the icon and the Android TV image, a hidden session shows the icon or
  the Android TV image, and the source has no header and does not accept invalid certificates.
  *(Done with M7, `app-metadata`: `present` gives `PlayerState::image` as `Picture::Media`, and
  the updater shows it with the app icon or the Android TV image as `next`; tests of
  `entities::present` and `entities::media_player::the_artwork_source_follows_the_order_of_the_pictures`.
  The request is a plain `ImageRequest::new(url)`, without headers and without
  `accept_invalid_certs`; `tests/cast.rs` checks the request the image server receives.)*

## 7. The driver with the simulated TV and the SDK's test client

- [x] 7.1 Add a test to `tests/network.rs`: `TvNetwork::with_cast_port` connects to `fake-tv`'s
  simulated receiver over TLS with the driver's configuration and sees its status.
- [x] 7.2 Create `tests/cast.rs` with `SimulatedTv` (`cast: true`), the production hooks and the
  SDK's test client. Each case is checked against the attributes and results the test client
  receives:
  - the Remote subscribes and gets title, artist, album, type, image, duration, position with
    its time, and `PLAYING` *(the image with task 6.5)*;
  - a pause gives `PAUSED` with the position at once;
  - a switch to another app shows the new app and clears the media, and a late status of the old
    session changes nothing;
  - `seek` with 600 while paused is recorded with 600, the state stays `PAUSED`, the result is
    200, and the new position is reported at once;
  - `volume_up` twice with a step of 5 from 40 % records 0.45 and 0.5 and reports `volume` 50;
  - a fixed volume makes `volume_up` a key press and `volume` a 503;
  - a refused seek answers 500;
  - the receiver closed and refusing new connections clears the media within the policy's first
    attempt;
  - a TV with the option but without Google Cast: the entity is available and keys work;
  - with M7 merged: `media_image_url` is an artwork URL of the driver that serves the image
    from a local HTTP test server named in the Cast status; a status whose image server does not
    answer shows the Android TV image; a Plex address with `X-Plex-Token` reaches the test
    server unchanged (no size rule in the driver), and the token appears in no log line
    (captured at `trace`). *(Done with M7: the token reaches the test server with the size of the
    SDK's built-in Plex rule, since #180 is pinned; see 7.3.)*

- [x] 7.3 When integration-rust-sdk#180 is released: move the SDK pin to that revision (with
  the checks of the SDK's changes since the pin, as the change `sdk-update` did), and check a
  Plex image. Verify:
  - a test in `tests/cast.rs`: a Plex transcode address with `width=1920&height=1080` is
    requested from the local test server with `width=480&height=270`, and with a server that
    refuses it, the original address is requested;
  - device check 9.8;
  - `cast-media-info` "Large Plex artwork is requested smaller" moves from "SDK #180" to covered
    in `traceability.md`.

  *(2026-12-17)* The SDK pin moved to `a27ce7a` (integration-rust-sdk#181 closes #180), whose
  built-in size rules include Plex. What remains is the check above. *(Done with M7:
  `tests/cast.rs` `a_plex_image_is_asked_at_the_size_of_the_sdk_and_its_token_stays_out_of_the_log`;
  device check 9.8 stays open.)*

## 8. Documentation

- [x] 8.1 Add to `CHANGELOG.md` under `## Unreleased`:
  - Google Cast media information, seek and Google Cast volume in the Rust preview;
  - media of the app before no longer shown;
  - a lost Google Cast connection re-established;
  - mute toggle and volume steps through Google Cast follow what the TV reports.

  Verify the entry is under `## Unreleased` in Keep a Changelog form.
- [x] 8.2 Update the progress row of `docs/specs/rust-migration/PLAN.md` for M6b (implemented,
  device checks open). Verify the table renders.

## 9. Device checks

These are run by the maintainers with the preview archive on a Remote 3, after M6a's device
checks with `atv-probe cast` (M6a tasks 8.1 to 8.9). Each is recorded in the pull request with the
device it ran on. Until then nothing in this change is verified on a device.

- [ ] 9.1 On NVIDIA SHIELD, onn 4K streamer and Chromecast with Google TV, with the option: the
  entity shows title, artist and artwork while YouTube, Plex and Spotify play (and what each
  app reports is recorded); the Remote's position counter follows the TV.
- [ ] 9.2 On the same devices: switch from a playing app to another and back. The media of the
  first app is gone after the switch and back after the return (D-CI-3). Also cast from a phone
  to the device: the media shows. Record the time between the Cast session and the app report
  (input for the 3 s grace).
- [ ] 9.3 Seek from the Remote while playing and while paused, in two apps: the position changes
  at once, a paused video stays paused (D-CI-8). Record the drift of the counter after 10
  minutes (input for the 5 s threshold).
- [ ] 9.4 Switch apps within 3 s of starting a cast, and record which app the media is shown with
  (Risks).
- [ ] 9.5 With "Google Cast volume": `volume_up`, `volume_down`, `mute_toggle` and `volume` 30,
  also with HDMI-CEC volume to a TV or AV receiver where the device has it. Record the control
  type, whether the TV's volume changes, and whether keys are used when it is `fixed`.
- [ ] 9.6 Standby with the device's own remote while something plays, then on again: the entity
  shows `OFF`, and after power on Google Cast is open again and shows the media.
- [ ] 9.7 Unplug the device's network while it plays, and plug it in again: the media is cleared
  after the failed attempt, the remote connection and Google Cast return, and no media of before
  the loss shows for another app.
- [ ] 9.8 After task 7.3, with Plex playing a movie on one device: the Remote shows the poster,
  and the Plex server's log (or a proxy) shows the request with `width` and `height` of at most
  480.

## 10. Finish

- [x] 10.1 Feed every deviation found while implementing back into `design.md` and, where
  behaviour changed, into the spec deltas, in the same pull request. Verify
  `npx @fission-ai/openspec@2.4.1 validate --changes --strict --no-interactive` passes.

## Workflow follow-up

- Merge the implementation pull request after review and the device checks.
- Archive the change after the merge (`/openspec-archive-change`), naming the pull request.
