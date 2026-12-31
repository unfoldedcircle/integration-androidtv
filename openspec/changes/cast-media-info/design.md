# Design

## Context

See proposal.md for why. Constraints:

- **ADRs.**
  - ADR 0003: one machine without I/O per TV owns both connections. It decides whether a command
    can be sent and on which connection. The task executes and holds no policy. What the entity
    shows is a pure reducer.
  - ADR 0004: the client is passive, never reconnects, accepts status only from the current
    session, keeps the playback state on a seek, and the volume step is computed from the last
    receiver status.
  - ADR 0009: every command of a TV passes one sequencer, one step at a time.
  - ADR 0006: one crypto provider; the Cast client gets the driver's TLS configuration.
  - Nothing here reopens them.
- **Living specs.** `cast-media-info`, `power-and-volume`, `media-player-entity`,
  `connection-lifecycle`, with the dispositions D-CI-1 to D-CI-8, D-PV-3 to D-PV-5, D-MP-2 and
  D-MP-7.
- **The plans and code on `rust`.**
  - M6a `cast-client` (merged): `google-cast` and its open device checks (tasks 8.1 to 8.9).
  - M3a `device-connection` (merged): design D8 lists what M6b adds.
  - M3b `device-store` (merged): the options.
  - M3c `media-player` (being implemented): design D6 to D12, of which D12 says what M6b adds.
  - M4 `setup-flow` (being implemented): design D7, the options page, and D10, the catalogs.
- **Decisions of the maintainers that bind this change.**
  - Every text for users is in all 15 languages of the SDK, through the driver's catalogs, and
    nothing checks the number of languages (2026-12-17, on #239).
  - `volume`, `muted` and `source` cannot be cleared once set, a known limitation (2026-12-17,
    M3c design D9).
  - **Cast media images go through the SDK's artwork** (2026-12-17, on #241).
    - The driver hands the address over as Google Cast reports it, so D-CI-5 ("passed on
      unchanged") stays true for what the driver does. The SDK loads the image, scales it, caches
      it and serves it to the Remote.
    - Requesting a smaller image from well-known servers is the SDK's job
      (integration-rust-sdk#180: built-in rules for Plex, Jellyfin/Emby, Google's image servers
      and YouTube; a driver's own rules through `SizeRule`; the original address as the
      fallback). M6b has no size rule of its own.
    - Until #180 is in the pinned SDK, images are requested at their original size.
    - The SDK features `artwork` and `artwork-download` come with M7.

    This replaces the part of D-CI-5 (2026-12-16) that kept the artwork store out.

### Current State Analysis

Measured against `rust` at `f378ac6` (#240), the SDK `integration-rust-sdk` at `3dea021` (the pin,
`Cargo.toml:46-47`), and the Python driver on `main` at `7a498bb` (0.10.1).

**The Rust driver.**

- `crates/intg-androidtv/src/device/machine.rs`:
  - `:46` `CAST_ATTEMPT_LIMIT` of 10 s; `:97-98` `Target::cast`;
  - `:129-135` `Route::{Remote, Cast}`, where `Cast` is documented as "added by M6b";
  - `:200-209` `Event::CastConnected`, `Event::CastEnded`; `:253` `Present`; `:395-400`
    `Effect::OpenCast`;
  - `:465-500` the Cast states (`Off`, `Connecting`, `Connected`, `Waiting`, `Asleep`), the
    failure count and `tv_off`;
  - `:1068-1081` the gate: `Route::Cast` executes only on a connected Cast generation, otherwise
    it is answered with `rejection()`, which is `NotConnected` while the remote connection is up;
  - `:1294-1446` the Cast rules of M3a design D8: start when the remote connection is ready, at
    once when the TV reports on, `Asleep` while it is off, the policy's delays, a stable
    connection re-opened at once, stop with the remote connection or the option;
  - tests from `:3038`. No Cast report reaches the view; there is no Cast `Present`.
- `src/device/task.rs`:
  - `:272-310` `target()` passes `cast: false` (`:303-304`);
  - `:579` `Stop` drops the resources of a generation; `:629-634` passes `Present` to the view;
    `:635`, `:656-686` execute a command on the remote session only;
  - `:645-649` `OpenCast` only logs "Google Cast is not part of this build".
- `src/device/network.rs:79-106`: the `Network` trait (connect, identify, search), with no Cast.
  `:131-156`: `TvNetwork` with the remote and pairing ports and `with_ports` for the simulated TV.
- `src/device/commands.rs`:
  - `:38-48` `Command::{Key, LaunchApp}`, `#[non_exhaustive]`; `:53-57` `route()` is always
    `Remote`;
  - `:63-74` `CommandError`, whose `Failed` carries the protocol crate's `ErrorKind`;
  - `:90-103` the mapping to 409, 400 and 503; there is no 500.
- `src/device/view.rs:29-43`: `TvView` (`connected`, `report`, `ended`, `released`).
- `src/store/record.rs`: `:78-83` `Options::{cast_media_info, cast_volume}` and `volume_step`;
  `:18-22` the default step of 10 and the range 1 to 50.
- `Cargo.toml:26`: `google-cast` is a workspace dependency. The driver does not depend on it yet
  (`crates/intg-androidtv/Cargo.toml:13-21`).
- M3c (being implemented, its design is the reference) adds:
  - the sequencer, with `Command::Run`, `Step::{Send, Wait, Check}` and one step in flight
    (its D7);
  - `plan()`, where `Volume(_)` is the key's plan (its D6);
  - the handler, which answers `Volume` and `Seek` with 503 (its D8);
  - the reducer `PlayerState` with `report()` and the published `watch` (its D9);
  - the view and its updater (its D10).

**`google-cast` (M6a).**

- `src/api.rs:26-50`: `CastConnector::connect(IpAddr)` and `CastSession` (`state()` as a `watch`
  of `CastState`, `seek(f64)`, `set_volume(f64)`, `set_muted(bool)`, `refresh()`, `closed()`,
  `close()`). `:55-82`: `TlsConnector { tls, port, options }`.
- `src/core/connection.rs:141-160`: `CastState { receiver: Option<ReceiverStatus>, media:
  Option<Media> }`; `Media { transport, session, taken: Instant, status: MediaStatus }`.
- `src/status.rs:18-143`:
  - the running app (`app_id`, `display_name`, `session_id`, …);
  - `Volume { level: Option<f64>, muted, control_type, step_interval }`;
  - `PlayerState::{Idle, Playing, Paused, Buffering, Other}`;
  - `MetadataType::{Generic, Movie, TvShow, MusicTrack, Photo, Other}`;
  - `MediaStatus { player_state, current_time, duration, media_session_id, metadata, … }` and
    `Metadata { metadata_type, title, artist, album_name, images }`.
- `src/lib.rs:89-102`: frames of at most 64 KiB, connect limit 10 s, request limit 10 s, a
  command queue of 16.
- `src/error.rs:78-95`: `ErrorKind` (`Unreachable`, `Lost`, `Protocol`, `Closed`, `Refused`,
  `Timeout`, `NoMediaSession`, `InvalidRequest`).
- `src/client.rs:95` `Client::over(stream, options)`; `:389-391` the time of a status comes from
  `tokio::time::Instant::now().into_std()`.
- `tests/fake_receiver.rs`: an in-memory receiver driven message by message. It is private to
  the crate's tests.

**The SDK at `3dea021`** (`crates/ucr-integration/src/entity/media_player.rs`):

- `MediaPlayerUpdate::{title, artist, album, media_type, image_url, duration, position_at(seconds,
  SystemTime), clear_media, clear_position, clear_duration, state, volume, muted}`;
- `MediaPlayerCommand::Seek { position: u32 }` and `Volume(u8)`, checked by the SDK
  (`:927-928`); `artwork(&Artwork)` behind the feature `artwork`;
- `CommandError::Failed(String)` is 500 (`entity/mod.rs:242-266`).

The artwork (`crates/ucr-integration/src/artwork/`, features `artwork` and `artwork-download`):

- `ArtworkStore::for_player` (`mod.rs:381`) → `PlayerArtwork::show(source)` (`player.rs:65`):
  it returns at once, the latest source wins, the image comes back after a `clear_media`, and
  `ArtworkSource::or` gives a fallback;
- `ImageRequest::new(url)` (`download.rs:47`), with `header` and `accept_invalid_certs`;
- downloads of at most 8 MiB (`download.rs:17`), 10 s (`:19`), 5 redirects (`:21`) and 4 at a
  time (`:23`);
- a failed source is remembered for 60 s (`mod.rs:79`);
- images are scaled to at most 480 × 480 and served on the driver's WebSocket port (SDK ADR
  0011).

There is no rule at `3dea021` that asks a server for a smaller image. That is
integration-rust-sdk#180, open.

**The Python code M6b replaces** (`main` at `7a498bb`):

| What | Where |
|---|---|
| Connect once after the remote connection, and when the TV reports on | `src/tv.py:588-589`, `:592-621`, `:805-809` |
| Media status to attributes; maps of state and type; 30 s position interval | `src/tv.py:108-121`, `:986-1063` |
| App name from the receiver status as the title fallback | `src/tv.py:376-382`, `:1081-1089` |
| Large Plex artwork made smaller (replaced by the SDK's size rules, integration-rust-sdk#180) | `src/external_metadata.py:239` (`get_resized_image_url`) |
| Seek | `src/tv.py:1101-1110`; dispatch `src/media_player.py:80-81` |
| Volume up, down by the step, mute toggle of the driver's own idea (D-PV-3), set | `src/tv.py:1112-1173`; dispatch `src/media_player.py:78-79` |
| Volume report from the remote protocol only; the Cast level is never reported (D-PV-5) | `src/tv.py:384-391`, `:827-831` |

## Goals / Non-Goals

**Goals:**

- Every requirement of `cast-media-info` and the Google Cast requirements of `power-and-volume`
  and `media-player-entity` are met. Each is covered by a test of a pure part, of the device
  task with a fake connector, or of the driver with a simulated TV and the SDK's test client.
- Google Cast never delays the remote connection or a key command (ADR 0003, `cast-media-info`
  "Google Cast never blocks the remote control").
- No new policy in the task: the machine decides where a command goes, and the reducer decides
  what the entity shows.

**Non-Goals:**

- The image when Google Cast reports none or it cannot be loaded: the app icon and the Android
  TV image (M7). The SDK features `artwork` and `artwork-download`, the artwork configuration
  and the order of the pictures are M7's too (its D2, D8).
- Size rules for image servers: the SDK's (integration-rust-sdk#180). The driver adds no
  `SizeRule` of its own.
- Polling Google Cast for the position. The Remote counts it on by itself (SDK `position`). The
  client asks an app that plays for its status only to learn that the media ended (Deviations).
- The entity option `volume_steps` of the Integration API. The Python driver does not send it,
  and the step is a percentage the Remote does not need to know.
- Changes to the client of M6a, except that `fake-tv` uses its public framing and message
  modules.
- Opening Google Cast with "Google Cast volume" alone. The spec needs both options, and M4 shows
  them as they are.

## Decisions

### D1 The Cast connector is part of the network

`Network` (`network.rs:79-106`) gets an associated connector:

```rust
pub trait Network: Send + Sync + 'static {
    // … as today …
    type Cast: google_cast::api::CastConnector;
    fn cast(&self) -> &Self::Cast;
}
```

- `TvNetwork` holds a `TlsConnector` with `androidtv_remote::tls::config_without_identity()`
  (M6a design D5) and the port 8009. `with_cast_port(port)` sets another port for the simulated
  TV, as `with_ports` does for the remote service.
- The test networks of M3a (`tests/support`) get a **fake connector**. It returns a fake session
  whose `watch` the test writes, whose requests it records and answers, and whose end it
  triggers.
- **The address.** `OpenCast` carries the address of the remote connection, an IP address or a
  host name (`Target::address`). When it is not an IP address, the attempt resolves it with
  `tokio::net::lookup_host` and takes the first address. That is part of the attempt, within the
  machine's 10 s limit.

*Alternatives:*

- A third type parameter on `DeviceTask` and the registry. Rejected: every test and the registry
  would carry it, while the connector belongs with the other network access of a TV.
- `dyn CastConnector`. Not possible: the trait returns `impl Future`, and boxing it would need
  an adapter (M6a design D13).

### D2 The task executes the Cast effects

The task's I/O (`task.rs`) gets one Cast slot, keyed by generation like the remote session:

- **`OpenCast { generation, address }`**: an attempt future (resolve, then `connect`) in the
  slot. `Ok(session)` → `Event::CastConnected { generation }`, and the session is kept with its
  `state()` receiver and its `closed()` future. `Err(_)` → `Event::CastEnded { generation }`.
- **The session's inputs**, in the task's `select!`:
  - a change of the `watch` → `Event::CastReport { generation, volume }` (D3), with the snapshot
    kept in the slot;
  - `closed()` → `Event::CastEnded { generation }`.
- **`Stop { generation }`** of the Cast generation drops the attempt, or hands the session to a
  spawned `close()`. That `close()` is bounded by the client's 1 s (`CLOSE_TIMEOUT`), so the
  device task never waits for a dead receiver. At shutdown, dropping the session closes it
  without waiting.
- **`Present::Cast { generation }`** → `view.cast(&snapshot)` with the snapshot of that
  generation's session. **`Present::CastLost`** → `view.cast_lost()`.
- **`Execute { generation, id }`** for the Cast generation → D4.
- **The option**: `target()` passes `tv.options().cast_media_info` instead of `false`
  (`task.rs:303-304`). A change of the option arrives as `Event::Configured`, and the machine
  starts or stops Google Cast (`machine.rs:859-864`).

### D3 What the machine adds

The machine keeps its form. M6b adds only what routing and presenting need, and keeps `Event`
`Eq` by leaving the snapshot in the task:

- `Event::CastReport { generation, volume: bool }`. `volume` means that Google Cast can change
  the volume now: the receiver reports a level and its control type is not `fixed` (D9).
  A report of another generation changes nothing. Otherwise the machine keeps `volume` and
  returns `Present(Cast { generation })`.
- `Present::Cast { generation }` and `Present::CastLost`.
- **`CastLost`** is returned when the entity shows something from Google Cast and the connection
  is not re-opened at once (spec delta "A Google Cast connection that ends is cleared"). That
  happens in four cases:
  - a failed attempt (`on_cast_ended` while `Connecting`, `expire_cast`);
  - a connection that ends without being stable (`cast_failed`);
  - the TV that is off (`Asleep`);
  - the option turned off.

  A stable connection that ends is re-opened at once (`machine.rs:1412-1426`), and nothing is
  returned until that attempt ends. When the remote connection ends, Google Cast stops with it
  and the entity keeps its last state, as for the rest of the entity (D-MP-5). The new remote
  connection opens Google Cast again, and its result decides. A flag `shown` (set by
  `Present::Cast`, cleared by `CastLost`) keeps `CastLost` from repeating while attempts to a
  TV without Google Cast keep failing.
- **Routes** (`Route` is the machine's):

| Route | Command | Executed on |
|---|---|---|
| `Remote` | keys, links | the remote session (unchanged) |
| `Cast` | `seek` | the Cast session; else `rejection()` |
| `CastVolume` | `volume` | the Cast session while `volume` is true; else `rejection()` |
| `CastVolumeOrKey` | a volume step, `mute_toggle` with "Google Cast volume" | the Cast session while `volume` is true; else the remote session; else `rejection()` |

- **Notices**:
  - Google Cast connected (`info`);
  - the first failed attempt in a row (`info`, with the kind), and further ones (`debug`), so a
    TV without Google Cast fills no log;
  - an established Google Cast connection lost (`info`).

*Alternatives:*

- The fallback to keys decided by M3c's `plan` from the published state (M3c D12). Rejected:
  between the plan and the send, Google Cast can end, and the step would then fail with 503,
  against `power-and-volume` "A lost Google Cast connection SHALL NOT make the volume commands
  fail". The gate decides at the moment of sending, which is the machine's job (ADR 0003
  item 1).
- The full snapshot in the event. Rejected: `CastState` holds `f64` and `Instant`, and the
  machine needs one bit of it.

### D4 The Cast commands and their execution

`Command` (`commands.rs`, `#[non_exhaustive]`) gets three variants:

```rust
Command::Seek(u32),                                  // route Cast
Command::SetVolume(u8),                              // route CastVolume
Command::Volume { change: VolumeChange, key: KeyCode }, // route CastVolumeOrKey
pub enum VolumeChange { Up(u8), Down(u8), MuteToggle }   // the step in percent, from the record
```

- **On the Cast generation**, the task computes the request from the snapshot of the session at
  that moment, with a pure function in `entities/cast.rs`:
  - `Seek(s)` → `seek(s as f64)`;
  - `SetVolume(v)` → `set_volume(v / 100)`;
  - `Up(step)` / `Down(step)` → `set_volume` of the last reported level ± step / 100, kept
    within 0 and 1 and rounded to a whole percent;
  - `MuteToggle` → `set_muted(!muted)`, where an unknown mute state counts as not muted (D-PV-3).

  The SET_VOLUME answer is a receiver status, which the client takes as the new state (M6a
  design D10). The sequencer sends one step at a time and waits for that answer, so the next
  step starts from the reported volume (spec delta "Volume steps through Google Cast add up";
  ADR 0004 item 5).
- **On the remote generation**, `Volume { key, .. }` is one short press of `key`, as M3c sends a
  key. That is the fallback.
- **Time limit**: each Cast request is bounded at 5 s in the executor. A request that takes
  longer is answered "server error". 5 s is below the SDK's command timeout of 10 s, so a Remote
  gets the spec's answer and not the SDK's 408. The client's own 10 s limit still ends the
  request in the client.
- **Results** (`CommandError::Cast(google_cast::ErrorKind)`, mapped in `commands.rs`):
  - `Refused`, `Timeout`, `NoMediaSession`, and the executor's 5 s → 500 "server error"
    (`cast-media-info` "Seeking uses Google Cast", `power-and-volume` "A failed Google Cast
    command is an error");
  - `InvalidRequest` → 400;
  - `Lost`, `Closed`, `Unreachable`, `Protocol` (the connection ended while the request was out)
    → 503.

*Alternative:* the level computed when the command is planned. Rejected: two presses would both
start from the same level and the second would be lost (the Python behaviour).

### D5 The handler and the plan (M3c's D6 and D8)

- `plan` of `Volume(Up | Down | MuteToggle)`: with "Google Cast volume" enabled, one
  `Step::Send(Command::Volume { change, key })`, where `change` carries `volume_step` from the
  entity configuration and `key` is the resolved key. Without the option, the key's plan as in
  M3c.
- The handler:
  - `Volume(v)` → a run of `SetVolume(v)` while "Google Cast volume" is enabled, and "service
    unavailable" at once otherwise (D-PV-4: the command follows the option);
  - `Seek { position }` → a run of `Seek(position)` while "Google Cast media information" is
    enabled, and "service unavailable" at once otherwise.

  The SDK has checked the parameters (D-MP-8).

### D6 The Cast part of the reducer

A pure `CastView` in `entities/cast.rs`, owned by M3c's `PlayerState`, which shows it.

**Inputs:**

- `cast(&CastState, now)`, where `now` is a pair of `Instant` and `SystemTime` that the view
  reads once per call;
- `app(foreground, now)` on every foreground app change, from `report()`;
- `power(on)`;
- `lost()`.

The view reads the clock with `tokio::time::Instant::now().into_std()`, the same clock the client
stamps `taken` with, so tests with paused time are exact.

**Output.** The fields M3c publishes, plus album, artist, type, image, duration, position with
its time, and the playback state, each `None` when not shown.

| From Google Cast | To the entity |
|---|---|
| `metadata.title` | `media_title`; without one, the app's `display_name`, looked up exactly in the app table's package names as the Python driver did (`src/tv.py:380-382`), else as reported; without that, the foreground app's name (M3c) |
| `metadata.artist`, `album_name` | `media_artist`, `media_album`; a new `metadata` replaces both, so a missing album clears it (M6a merge) |
| `metadata_type` | `Movie` → `movie`, `TvShow` → `tv_show`, `MusicTrack` → `music`, `Generic`, `Photo`, `Other` → `video`; absent → no value |
| `images[0]` | the media image, an address handed to the SDK's artwork as reported (D11) |
| `duration` | `media_duration`, whole seconds rounded down (215.4 → 215); absent or not finite → cleared |
| `current_time` at `taken` | `media_position` with `media_position_updated_at` (D8) |
| `player_state` | D9 |

What is shown depends on D7 (which session) and D10 (the end of Google Cast). When nothing of
Google Cast is shown, M3c's fields stand alone: title by app, state by app, `clear_media()`.

### D7 Which session is shown (D-CI-3, spec delta "belongs to the app it started with")

The client already drops a status of an ended session or another transport (M6a D7). The
reducer adds the binding to the foreground app:

- A **session** is the receiver's running app with its `session_id`. Only one runs at a time.
  The reducer keeps one binding: `(session_id, bound app, first seen)`.
- When a session is **first seen**, it is bound to the app in the foreground at that time.
- When the **foreground app changes** to another app, a session first seen at most 3 s earlier
  is bound to the new app instead. That is a cast from a phone, where Google Cast often reports
  before the TV reports the app.
- The session is **shown** while its bound app is in the foreground and the TV is on. It is
  hidden while another app, the home screen or the screensaver is in front. It is shown again
  when its app returns, still the same session.
- A **new session id** replaces the binding.

This also covers the home screen and screensaver rule of `media-player-entity`.

*Alternatives:*

- Matching the Cast app to the package by name or id. Rejected: Cast app ids (`233637DE`) and
  display names have no table to Android packages, and such a table would be another data file
  to keep up to date.
- Hiding Cast information after an app change until a new session appears. Rejected: a return
  to the same app would never show its media again.
- No grace window. Rejected: a cast from a phone would be bound to the app before.

### D8 Position reports (spec "The position is reported at intervals", D-CI-4)

- `media_position` is the whole seconds of `current_time`. Its time is
  `SystemTime_now − (Instant_now − taken)`, the time Google Cast reported it, on the driver's
  clock (SDK `position_at`). It is sent with the SDK's `position_at`.
- The reducer keeps the last reported position, its time, and the playback state with it. The
  **expected** position is that position plus the elapsed time while `PLAYING`, and the same
  position otherwise.
- **The position is reported at once** in any of these cases:
  - the playback state changed;
  - the duration changed;
  - other media started (another `media_session_id`, or a new `metadata`);
  - the position differs from the expected one by more than **5 s** (a seek on the TV or from the
    Remote).
- **Otherwise** it is reported at most once in **30 s**, when it changed.
- A report without `current_time` changes no position.

The SDK sends `media_position_updated_at` with every position.

### D9 Playback state (D-CI-2) and Cast volume (D-PV-3, D-PV-5)

**Playback state** of a shown session:

- `PLAYING` → `PLAYING`, `PAUSED` → `PAUSED`, `BUFFERING` → `BUFFERING`; `PLAYING` at speed 0 →
  `BUFFERING`, as for ADB (`adb-features` D8);
- `IDLE` and unknown → `ON`; `IDLE` also hides the session's media (title back to the app),
  until the session reports media again;
- no player state → the state by app (M3c).

The TV off is `OFF` whatever Google Cast reports.

**Cast volume applies** while "Google Cast volume" is enabled (read from M3c's entity
configuration), the session is connected (not lost), and the receiver reports a `level` with a
control type other than `fixed`. That is the same condition the machine uses for its routes
(D3), so what is shown and where commands go agree. While it applies:

- `volume` = round(level × 100), and `muted` = the receiver's `muted`;
- the remote protocol's volume reports are kept but not shown.

Otherwise the remote protocol's values are shown, as in M3c. Because `volume` and `muted` cannot
be cleared (M3c D9, decided), a TV whose remote protocol never reported a range keeps the last
Cast volume after Google Cast ends.

*Alternatives:*

- Always the remote protocol's volume. Rejected: `volume` 30 sent through Google Cast would not
  show 30 when the Cast level is not the TV's system volume, and D-PV-5 asks for the Cast level.
- Treating `fixed` like any other level. Rejected: SET_VOLUME would do nothing and the key would
  not be sent either. This answers M6a's open question: the keys are sent instead.

### D10 When Google Cast ends

`view.cast_lost()` (D3) clears the binding, the shown Cast fields and "Cast volume applies". The
next published state shows the app by M3c's rules, with `clear_media()` before the title. During
an immediate re-open nothing changes. The new session's first status is a full snapshot, and the
same session id keeps its binding. If the first status names another session, that is a new
binding.

### D11 Artwork through the SDK, with M7

Maintainer decision of 2026-12-17 (Context).

- **The reducer gives the first image address of the shown session as it is**: no rewrite, no
  check of its scheme. It is the media image of M7's `present` (`Picture::Media(url)` in M7's
  D8).
- **The updater shows it through the SDK**:
  `PlayerArtwork::show(ImageRequest::new(url).or(next))`. `next` is the next picture of M7's
  order: the app icon with the option and an icon, else the Android TV image.
  - When the image server does not answer, refuses, or sends more than 8 MiB, the SDK shows
    `next` (spec "Artwork that cannot be loaded").
  - The SDK remembers the failed address for 60 s, so a status that repeats it does not load it
    again.
- **No headers, no `accept_invalid_certs`.** A Plex address carries its token in the query, and
  it reaches the Plex server unchanged. An address of a server with a certificate that cannot
  be checked (a self-signed Plex server, #79) fails and shows `next`.
- **Image size.** Once integration-rust-sdk#180 is in the pinned SDK, the SDK asks a Plex,
  Jellyfin/Emby, Google or YouTube server for an image of the size it serves, which covers
  `cast-media-info` "Large Plex artwork is requested smaller". **Until then, images are
  requested at their original size**, and the requirement is not met (Risks, task 7.3). *(#180
  is pinned at `a27ce7a`; the Plex rule is checked with M7, task 7.3.)* M6b has
  no size rule of its own. If another app's server needs one (Kodi, for example), it is a
  `SizeRule` of the driver, registered with the artwork configuration, in a change of its own.
- **Who wires it.** M7 owns `present`, the player artwork and the SDK features; M6b owns the
  media image field.
  - If M7 is merged first, M6b's task 6.5 gives the field to `Picture::Media`.
  - If M6b is merged first, its reducer has the field and no Cast image is shown until M7's
    task 5.3 wires it.

  M6b does not enable the artwork features itself: they are M7's decision.
- **The contacts.** With "Google Cast media information" the driver now contacts the servers of
  the media images Google Cast reports. That needs the spec delta of `driver-runtime` "The
  driver only contacts what the user configured". M7 modifies the same requirement for the Play
  store and Google's image server. Whichever change is archived second keeps both sentences:
  "…to those TVs over Google Cast and to the servers of the media images Google Cast reports
  when that option is enabled, and to the Google Play store and Google's image server for app
  icons when the option for app names and icons is enabled for a TV."
- **The log.** Image addresses are logged without query and fragment (google-cast's `Debug`,
  and the SDK's artwork logs), because Plex addresses carry `X-Plex-Token`.

*Alternatives:*

- The address passed on to the Remote as `media_image_url`, with M6b's own Plex rule (the
  earlier plan, D-CI-5 as of 2026-12-16). Replaced by the maintainers' decision: one place for
  size rules for every driver (Plex, YouTube, Kodi), a Remote that needs no access to the
  image's server, and one image path for icons and media.
- `accept_invalid_certs` for Cast images, which would show a self-signed Plex server's artwork
  (#79). Not chosen: the host is whatever Google Cast reports, and the Python driver did not
  load such images either. A later option if users ask for it.

### D12 A simulated Cast receiver in `fake-tv`

`fake_tv::cast::SimulatedCast` serves the Cast channel on a TLS port of its own with the
certificate of the simulated TV. It is built on `google-cast`'s public `framing` and `message`
modules and is driven by status, not by raw messages:

- set the running app (id, display name, session, transport, media namespace or not);
- set the media status (state, position, duration, metadata, images);
- set the volume (level, mute, control type);
- refuse the next request with a type;
- stop answering PING;
- close the connection.

It records SEEK and SET_VOLUME with their values, answers them with a status as a receiver does,
and answers GET_STATUS.

- `TvConfig` gets `cast: bool`, so one `SimulatedTv` can offer both protocols at one address.
- `google-cast`'s in-memory receiver (`tests/fake_receiver.rs`) stays. It tests the client
  message by message.

*Alternative:* move the in-memory receiver into `fake-tv`. Rejected: `google-cast`'s tests would
depend on `fake-tv`, which would depend on `google-cast`, a cycle through the development
dependencies, and the two serve different levels.

### D13 Texts for users

M6b adds no text for users. The option labels are M4's (`settings.cast_media_info`,
`settings.cast_volume`, `settings.volume_step`, in all 15 catalogs). The messages of command
results ("needs a Google Cast connection") are not shown as setup texts, as in M3c. A text found
necessary while implementing goes into the driver's catalogs in all 15 languages the SDK offers
(`da_DK`, `de_CH`, `de_DE`, `en_US`, `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`,
`pl_PL`, `pt_PT`, `sk_SK`, `sv_SE`). Nothing checks the number of languages.

### D14 Logging

- `info`: Google Cast connected, lost, and the first failed attempt (D3).
- `debug`: each Cast snapshot applied, with title and state but not the image query; each Cast
  command with its result; the binding of a session (session id and app); a hidden session.
- No payload, no `contentId`, no `customData` (the client never exposes them), no token.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Cast attempt, including host-name resolution | 10 s (M3a `CAST_ATTEMPT_LIMIT`) | Attempt stopped, counted as failed, retried by the policy |
| Cast attempts while wanted | the policy of `connection-lifecycle`, at most one at a time | — |
| One Cast command in the executor | 5 s | "server error" |
| Cast commands in flight | 1 (the sequencer) and the client's queue of 16 | The next waits in the sequencer (8 waiting, then `Busy`) |
| Closing a Cast session | 1 s (client) in a spawned task | Dropped |
| Cast snapshot | one per session (`watch`) | Older snapshots replaced |
| Size of everything Google Cast reports | one frame, 64 KiB (M6a) | The connection ends (`Protocol`) |
| Binding grace | 3 s before an app change | The session stays with the app before |
| Position jump | more than 5 s from the expected position | Reported at once |
| Position interval | 30 s | — |
| Volume step | 1 to 50 percent (M3b) | Read as 10 (M3b) |
| Volume level sent | 0 to 1, whole percent | Clamped |
| Media image download (SDK) | 8 MiB, 10 s, 5 redirects, 4 at a time | The fallback picture is shown (D11) |
| A failed image address (SDK) | not loaded again for 60 s | The fallback picture stays |

### What the SDK does not provide

Everything M6b needs is there, except the size rules (an SDK issue, below):

- the position with its time (`position_at`);
- clearing the media (`clear_media`, `clear_position`, `clear_duration`);
- `Seek` and `Volume` checked by the SDK;
- 500 (`CommandError::Failed`).

Two known points, neither worked around:

- `volume`, `muted` and `source` cannot be cleared. This is a limitation of the Integration API,
  answered already (M3c D9, decided 2026-12-17).
- Requesting smaller images from well-known servers is integration-rust-sdk#180 (open, filed
  for this change and M7). Until it is released and pinned, images are loaded at their original
  size, at most 8 MiB, and scaled by the SDK. That is not a workaround: nothing is rewritten in
  the driver meanwhile (D11).

## Risks / Trade-offs

Failure Mode Analysis (the TV connection and its reconnect, standby, task lifecycle and
shutdown):

- [Google Cast is slow or does not answer] → Its attempt runs in its own future, bounded at
  10 s. The remote connection, the entity and key commands do not wait. A test with a connector
  that never returns checks that a key is sent meanwhile.
- [A TV without Google Cast, with the option enabled] → Attempts fail and are retried with the
  policy (at most every 30 s while the TV is used). The log has one `info` line, and nothing is
  shown. A refused TCP connection costs nothing measurable.
- [A late status of an ended Cast connection] → Dropped by generation (machine), and the
  session's resources are dropped with it at `Stop`.
- [The media of the app before (#76, #149)] → The client drops other sessions; the binding (D7)
  hides a session whose app is not in front. Tests for a switch, a return and a cast from a
  phone.
- [A session started just before the user switches apps is bound to the wrong app] → Only
  within 3 s; the next session or app change corrects it. Recorded by device check 9.4.
- [Cast media of a session never gets a status after a switch] → It stays hidden until its app
  returns. No stale information is shown.
- [Google Cast ends while a command is out] → The command is answered 503 ("not connected").
  Volume steps that arrive after that go to keys (`CastVolumeOrKey`).
- [A Cast request hangs] → 5 s in the executor, then "server error". The sequencer moves on.
  The TV's other commands wait at most that long (ADR 0009 accepts a wait of up to its 8 s
  bound).
- [The TV goes to standby and its receiver closes port 8009 or stops answering] → The client
  reports it lost within 20 s. The machine sleeps (`Asleep`) while the TV is off and returns
  `CastLost`, and the state is `OFF` anyway. Device check 9.6.
- [The Cast level is not the TV's volume (HDMI-CEC, an AV receiver)] → `fixed` or no level →
  keys (D9). Any other case is visible in device check 9.5.
- [The receiver sends a position stamped with a later message's time (a status without
  `currentTime`)] → A report without `current_time` changes no position (D8). Device check 9.3
  compares the Remote's counter with the TV.
- [The driver's clock jumps] → The Remote's counter jumps, as the SDK documents. Not
  corrected here.
- [A token of an image address reaches the log] → Only host and path are logged; tested with a
  Plex address with `X-Plex-Token`.
- [The image server cannot be reached by the driver, or has a self-signed certificate (#79)] →
  The SDK shows the fallback picture (D11). Before, the Remote showed no image in that case.
- [Megapixel artwork until integration-rust-sdk#180 is pinned] → The SDK's 8 MiB, 10 s and 4
  downloads at a time bound it, and scaling to 480 × 480 bounds what is kept. Task 7.3 pins #180
  and checks a Plex image.
- [A media server on the internet (YouTube thumbnails) is contacted by the driver] → Only with
  the option, which is off by default. The request carries nothing but the address Google Cast
  reported (spec delta of `driver-runtime`).
- [Shutdown hangs on a dead receiver] → `close()` runs in a spawned task bounded at 1 s; at
  shutdown the session is dropped.
- [Tests depend on wall-clock time] → The view reads `tokio::time::Instant`, the client stamps
  with the same clock, and paused time drives both.
- Trade-off: the binding (D7) can hide correct media of an app that runs a Cast session in the
  background while another app is in front, for example music that keeps playing. Accepted: the
  spec shows the foreground app, and the alternative is #76.
- Trade-off: `volume` and `muted` keep the last Cast values when Cast volume stops applying on a
  TV that never reported a range (Integration API, decided).

## Migration Plan

Nothing is migrated: the options exist since M3b, and nothing new is stored. Rollback is
reverting the pull request; the options then do nothing again, as before.

**Order.** M3c merged first; then the phases of `tasks.md`. M7 can be implemented before or
after M6b: they meet only at the media image (D11). If M7 is first, task 6.5 wires the image
here; if M6b is first, M7's task 5.3 does.

**Dependency on the SDK.** integration-rust-sdk#180. When it is released, the pin is moved and a
Plex image is checked (task 7.3). Until then, `cast-media-info` "Large Plex artwork is requested
smaller" is not met, and images are loaded at their original size.

**Verification target:**

- **Unit tests of the pure parts**:
  - the machine's Cast report, routes, `CastLost` and notices (tables and the property tests of
    M3a, extended);
  - `entities/cast.rs`: mapping, binding, position, state, volume, the request computation;
  - M3c's plan and handler rows.
- **The device task with a fake connector** and paused time: open, report, present, lost,
  immediate re-open, a failed re-open, commands on both generations, the 5 s limit, stop and
  shutdown.
- **The driver against `fake-tv` with the simulated receiver** over TLS and the **SDK's test
  client**: a Remote subscribes, sees media information, a switch of apps, a seek, the volume
  steps, a fixed volume, and the loss of Google Cast.
- **Device checks** (tasks phase 9) by the maintainers, after M6a's device checks with
  `atv-probe cast` (M6a tasks 8.1 to 8.9), on NVIDIA SHIELD, onn 4K streamer and Chromecast with
  Google TV, with the preview archive on a Remote 3. **Nothing in M6b is verified on a device**
  until they run.

## Open Questions

- **Resolved 2026-12-17, `fixed` volume on a Chromecast HD:** the receiver accepted SET_VOLUME
  and mute and reported both back, but the monitor's audio was not muted (`cast-client`, "Device
  results"). With `fixed`, the reported level and mute are echoes without effect, which confirms
  D9: `fixed` falls back to keys, and the receiver's level and mute are not shown.

- The values 3 s (binding grace) and 5 s (position jump) are design values. The device checks
  record how far apart the app report and the Cast session are, and how much a position report
  drifts, and the values are adjusted if needed. Neither changes the approach or the tasks.

## Deviations found while implementing

Recorded with task 10.1. None changes what a user, a Remote or a TV observes, so the spec deltas
stay as they are.

- **The connector (D1):** `Network::Cast` is `CastConnector + Clone`. The task clones the
  connector into each attempt, so that the attempt future owns what it needs and can sit in the
  slot. `TvNetwork::new` builds the TLS configuration with `config_without_identity()`, which
  fails only for a provider without TLS versions; `aws-lc-rs` has both, so it is an `expect`.
- **The session in the task (D2):** the Cast session is held in an `Arc`, shared with the command
  in flight on it. `Stop` of its generation aborts that command and closes the session in a
  spawned task, bounded by the client's `CLOSE_TIMEOUT`; if the aborted command still holds the
  session then, the session is dropped instead, which closes it without waiting.
- **Notices (D3, D14):** the machine's notices are `CastConnected`, `CastFailed { first,
  timed_out }` and `CastLost { stable }`. `Event::CastEnded` carries no kind, so the task logs
  the reason of the last Cast end it received with the notice.
- **The plan (D5):** M3c's `plan` keeps its signature; `plan_for(resolved, state, long_press,
  cast_volume)` is added next to it, with `cast_volume` the TV's step while "Google Cast volume"
  is enabled. The media-player handler uses `plan_for`, and so does M3d's remote entity since
  both were merged (2026-12-17): its planner takes the step in `Tv::cast_volume`, so a volume
  command, also a repeated or a held one, is a Google Cast request (the remote-entity spec's
  "Volume through Google Cast", its design D8).
- **The inputs of the reducer (D6, D7):** `CastView` takes the foreground and the power together,
  `front(Front { app, kind, power }, now)`, after every report. `PlayerState::report` keeps its
  signature and applies no grace; the view calls the new `report_at` with the time it read. A
  session is shown only while an app other than the home screen and the screensaver is in front,
  it is the session's app, and the TV reported that it is on; an app change takes a session seen
  at most 3 s before only when the new foreground is such an app.
- **The position after a hidden session (D8):** while a session is hidden or idle, the position
  reported last is forgotten, so the position is reported at once, with the time it was valid,
  when the session shows again.
- **Mute with the Cast volume (D9):** while the Cast volume applies and the receiver reports no
  mute state, `muted` is the remote connection's.
- **A volume step without a level (D4):** the request cannot be computed and the step is answered
  "not connected". It does not happen: the machine routes a step to Google Cast only while the
  snapshot it was told of reports a level, and the task computes the request from that snapshot.
- **The simulated receiver (D12):** `SimulatedCast::start` takes the TV's certificate and serves
  without asking for a client certificate. `refuse_next` refuses the next SEEK or SET_VOLUME;
  `refuse_connections` closes new connections before the handshake, for "the receiver closed and
  refusing new connections" of task 7.2. A status is sent to every sender with request number 0
  when the test changes it, and a media status only on connections that joined the app.
- **Playing at speed 0 is buffering** (D9; #324, after this change). After a seek YouTube reports that it
  plays at speed 0 for one to two seconds. The Remote counted on meanwhile and stayed ahead, since a
  difference under 5 s is not corrected (D8). As a state of its own it is reported at once, with the
  position, when it begins and when it ends.
- **An app that plays is asked again every 5 s** (non-goal "Polling"; #149, after this change): YouTube
  does not tell that the user left a video. The question and its rules are the client's (`cast-client`,
  Deviations). An answer that changes nothing is not sent to the Remote.
- **The app table:** `Apps::package_name` looks up a package exactly, for the title fallback of
  D6; `Apps::name` would also match a part of the name.
