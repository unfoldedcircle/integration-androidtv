# Proposal

## Why

M6a built the passive Google Cast client (`crates/google-cast`), and M3a built the rules for when
the Google Cast connection is opened, but nothing in the driver uses them yet. The device task
turns the option "Google Cast media information" off (`device/task.rs:303-304`). As a result the
Rust driver shows no title, artist, artwork or position, cannot seek and cannot set the volume.
M6b connects the client to the device task, the entity and its commands. This completes
`cast-media-info` and the Google Cast part of `power-and-volume` for the preview builds.

## What Changes

- **The Google Cast connection is opened** when the machine of M3a asks for it: the option is
  taken from the stored TV, and the client of M6a connects to the address of the remote
  connection. The machine's retry policy re-opens a lost connection (D-CI-1). The device task
  can be tested with a fake connector, because it is generic over `CastConnector`.
- **Media information from Google Cast**: title, artist, album, media type, artwork, duration,
  position with the time it was valid, and the playback state. These follow `cast-media-info`, and the playback state is
  shown only for the app in the foreground (D-CI-2).
- **Media of the app before is not shown** (D-CI-3, D-MP-7, #76, #149). The client already
  drops a late status of an ended session. In addition, the information of a Google Cast
  session belongs to the app that was in the foreground when the session started, and it is
  hidden while another app is in front. New, and a spec delta.
- **The position is reported again at once after a jump** (a seek, or the next item), not only
  at the next 30-second interval (D-CI-4). New, and a spec delta.
- **A Google Cast connection that ends is cleared** from the entity unless it is re-opened at
  once. Until then the entity keeps what it shows, the way the SDK keeps entities during an
  immediate reconnect. New, and a spec delta.
- **Seek** through Google Cast keeps the playback state (D-CI-8, in the client). The answers are
  "service unavailable" without a connection and "server error" when Google Cast fails.
- **Google Cast volume**: `volume_up` and `volume_down` change the volume by the TV's volume
  step, starting from the volume Google Cast last reported. Two steps in a row add up.
  `mute_toggle` toggles the mute state Google Cast reports (D-PV-3). `volume` sets the level.
  While Google Cast volume applies, `volume` and `muted` show what Google Cast reports (D-PV-5).
  The volume keys are used instead when there is no Google Cast connection, or when Google Cast
  reports a fixed volume or no level. This answers the open question of M6a on `fixed`. New,
  and spec deltas.
- **Cast media images go through the SDK's artwork** (maintainer decision, 2026-12-17).
  - The driver hands the first image address over as Google Cast reports it; D-CI-5 stays true
    for what the driver does.
  - The SDK loads the image, scales it, caches it and serves it to the Remote. When it cannot be
    loaded, it shows the app icon or the Android TV image (M7).
  - The size is the SDK's job: integration-rust-sdk#180 asks Plex, Jellyfin/Emby, Google's image
    servers and YouTube for an image of the size the SDK needs. Until #180 is in the pinned SDK,
    images are requested at their original size.
  - M6b drops its own Plex rule.

  Spec deltas: `cast-media-info` "The artwork is the first image Google Cast reports" and "Large
  Plex artwork is requested smaller", and `driver-runtime` for the image servers the driver now
  contacts.
- **A simulated Cast receiver in the test-only crate `fake-tv`**, on a TLS port of its own and
  driven by receiver and media status rather than raw messages. The driver can then be tested
  against one simulated TV that speaks both protocols. The in-memory receiver in the tests of
  `google-cast` stays as it is.

Not in this change:

- The app icon and the Android TV image when Google Cast reports no image, the SDK features
  `artwork` and `artwork-download`, and the order of the pictures (M7).
- Size rules for image servers (the SDK, integration-rust-sdk#180). A rule for another app's
  server, such as Kodi, would be a `SizeRule` of the driver in a change of its own.
- Any sender feature beyond seek and volume (ADR 0004).
- Changes to the setup. The options and their labels are M4's (`settings.cast_media_info`,
  `settings.cast_volume`, `settings.volume_step` in all 15 catalogs).

**M6b adds no text for users.** If implementing it shows that one is needed, the text goes into
the driver's catalogs in all 15 languages the SDK offers (`da_DK`, `de_CH`, `de_DE`, `en_US`,
`es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`,
`sv_SE`), never a subset. Nothing checks how many languages a text has.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `cast-media-info`: two MODIFIED requirements, "The artwork is the first image Google Cast
  reports" (loaded and served by the driver through the SDK, with the fallback when it cannot be
  loaded) and "Large Plex artwork is requested smaller" (when the driver loads it, with the
  original address as fallback). Three ADDED requirements:
  - "Google Cast information belongs to the app it started with"
  - "A position that does not follow is reported at once"
  - "A Google Cast connection that ends is cleared"
- `driver-runtime`: MODIFIED "The driver only contacts what the user configured", which now
  includes the servers of the media images Google Cast reports, with the option. M7 modifies the
  same requirement; the change archived second keeps both sentences (design D11).
- `power-and-volume`: four ADDED requirements:
  - "The volume through Google Cast is reported as Google Cast reports it"
  - "Volume commands fall back to keys when Google Cast cannot change the volume"
  - "Mute toggle follows the mute state Google Cast reports"
  - "Volume steps through Google Cast add up"

`media-player-entity` and `connection-lifecycle` are implemented as they stand. The Google Cast
parts that M3c and M3a left to M6b are completed (see `traceability.md`).

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `3dea021`, Integration API 0.20.1,
model `uc_api` 0.24.0):

- `entity_change` and `get_entity_states` with `media_title`, `media_artist`, `media_album`,
  `media_type`, `media_image_url`, `media_duration`, `media_position` with
  `media_position_updated_at`, `state` `PLAYING`/`PAUSED`/`BUFFERING`/`ON`, `volume`, `muted`,
  and the cleared media attributes (`clear_media`);
- `entity_command` with `seek` (`media_position`), `volume` (`volume`), `volume_up`,
  `volume_down` and `mute_toggle`;
- results 200, 400, 500 and 503;
- `media_image_url` as an artwork URL on the driver's WebSocket port (SDK ADR 0011).

**Google Cast.** Port 8009 of the TV, through `google-cast` 0.1.0 (M6a): receiver and media
status, SEEK, SET_VOLUME. The client never sends anything else.

**Stored data and upgrades.** Nothing new is stored and nothing stored is changed. The options
`cast_media_info`, `cast_volume` and `volume_step` are M3b's, imported from the Python
`use_chromecast`, `use_chromecast_volume` and `volume_step`. An upgraded TV with the option keeps
it and gets the Google Cast information. Entity identifiers and pairings are untouched. A
downgrade to the Python driver is unaffected.

**New dependencies.** None from outside the workspace. The driver gets `google-cast` as a normal
dependency, and `fake-tv` gets it too (it is only ever a development dependency of other crates).
Both are crates of the workspace (MPL-2.0).

**Code.**

- `crates/intg-androidtv/src/device/`:
  - the Cast seam of the network and the executor of `OpenCast`, `Stop` and `Execute` for Google
    Cast generations (`network.rs`, `task.rs`);
  - the Cast report and the routes of the volume commands in the machine (`machine.rs`);
  - the Cast commands (`commands.rs`);
  - `TvView::cast` and `TvView::cast_lost` (`view.rs`).
- `crates/intg-androidtv/src/entities/`:
  - the Cast part of the reducer (`cast.rs`, new, pure) and its use in M3c's `state.rs`;
  - the `Volume` and `Seek` rows of the handler and the volume plan (M3c's `plan.rs`,
    `media_player.rs`).
- `crates/fake-tv/src/cast.rs` (new): the simulated receiver, on `google-cast`'s public framing
  and message modules.
- `about.hbs` already states that the driver contains the generated Cast code; from M6b on that
  is true.
- `CHANGELOG.md`.

**Dependencies between changes.**

- M6a is merged.
- **M3c** (being implemented) provides what M6b builds on: the sequencer, `Command` with
  `Route`, the reducer `PlayerState`, the view and the handler. M6b is implemented after M3c is
  merged. It changes two points of M3c's D12:
  - the Cast-or-key choice of a volume step is made by the machine's gate when the step is sent,
    not by `plan` from the published state;
  - the reducer takes Google Cast through new view calls.
- **M4** (being implemented) offers the options; M6b needs nothing more from it.
- **M7** (#242, being planned) enables the SDK's artwork and owns the order of the pictures. M6b
  owns the media image. If M7 is merged first, M6b wires the image (task 6.5); otherwise M7's
  task 5.3 does, and no Cast image is shown until then (design D11).
- **integration-rust-sdk#180**: the SDK's size rules. When it is released, the pin is moved and
  a Plex image is checked (task 7.3). Until then, images are loaded at their original size and
  "Large Plex artwork is requested smaller" is not met.
- M6a's device checks with `atv-probe cast` come before M6b's own device checks.
