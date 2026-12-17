# Proposal

## Why

After M3c the media-player entity names the apps the driver knows and shows any other app by its
package identifier, and `media_image_url` has no value (M3c design D9). The living spec
`app-metadata` asks for more: with the option "app names and icons from the internet" the name and
icon of an app come from the Google Play store, and without an icon the Android TV image of the
driver is shown. The Python driver did this by scraping the store and sending every image as a
base64 data URI; the SDK's artwork (SDK ADR 0011, available on the pin since `sdk-update`) now
serves images on the driver's port, which answers spike S6 (D-AM-7). M7 is the last piece of the
media player's display before the betas.

## What Changes

- **The Android TV image comes with the driver** and is shown, served by the driver through the
  SDK's artwork, while there is no media image and no app icon, for every TV, with or without the
  option (D-AM-5, D-AM-7).
- **The lookup**, only for a TV with the option enabled, for every app except the home screen and
  the screensaver, and only for identifiers that are well-formed Android package names. The driver
  asks the web page of the app in the Google Play store (`play.google.com`) and reads its name and
  icon address from the page's structured data (schema.org `SoftwareApplication`), then loads the
  icon from Google's image server (`play-lh.googleusercontent.com`) through the SDK's artwork,
  which scales it to 480 × 480 and, with integration-rust-sdk#180, asks the server for that size.
  **Google learns the package name of every app looked up and the public address of the user's
  network.** Nothing else is sent: no cookie, no identifier of the TV, the Remote or the user.
- **The setup says so.** A note next to the option states what is sent to whom, in all 15 languages
  of the SDK (`da_DK`, `de_CH`, `de_DE`, `en_US`, `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`,
  `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`, `sv_SE`), through the driver's catalogs (M4).
- **The foreground app is reported at once**, with the name the driver has; a name and icon that a
  lookup finds follow when it ends. The Python driver held the report up to the end of the lookup.
- **What was found is kept**: names in a small file of the driver's data directory, icons in the
  SDK's artwork cache, limited to 16 MB. Kept data does not expire (D-AM-3); an icon the cache
  dropped is loaded again from the address that was found. The kept data of the Python driver is
  not read (D-AM-3) and is left as it is.
- **A failed lookup is limited** (D-AM-4, #81): an app the store does not know is not asked for
  again for 7 days, any other failure not for 15 minutes; one lookup runs at a time. A page the
  driver no longer understands is a failed lookup, logged as a warning that names it: the source is
  a web page, not an interface, and can change without notice (D-AM-1).
- **The image of the player** follows one order: the image of the played media (Google Cast,
  M6b), else the app icon, else the Android TV image (`cast-media-info`, `media-player-entity`).
- **The name** of an app follows `app-launching`'s order: the tables of the driver first, then the
  name found on the internet, then the package identifier.

Not in this change: refreshing a kept name (a renamed app keeps its old name until the kept data is
deleted); the store's name in the language of the Remote (an attribute holds one text for every
Remote; the store is asked in English, as before); Cast images through the artwork store (D-CI-5:
the address is passed on).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `app-metadata`: MODIFIED "What was found is kept" (an icon the cache dropped is loaded again; the
  Python driver's kept data is not read) and "A failed lookup has no other effect" (the report of
  the app does not wait); ADDED "The foreground app is reported without waiting for a lookup", "A
  failed lookup waits before it is repeated", "Only package names are looked up".
- `driver-setup`: ADDED "The option for app names and icons says what it sends".
- `driver-runtime`: MODIFIED "The driver only contacts what the user configured" (names Google's
  image server next to the store).
- `media-player-entity`: MODIFIED "Google Cast media information adds features" (the entity always
  has `media_image_url`, since the driver always provides an image; added 2026-12-17).

`media-player-entity`, `cast-media-info` and `app-launching` are implemented as they stand for the
image and the name.

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `3dea021`; Integration API 0.20.1,
model `uc_api` 0.24.0): `entity_change` and `get_entity_states` with `media_image_url`, `source`
and `media_title`; the SDK answers `GET`/`HEAD` for `/artwork/…` on the driver's WebSocket port
(SDK ADR 0011); the settings page of `setup_driver` gains a read-only text field.

**Stored data and upgrades.** The configuration, the pairing identities and the entity identifiers
are not touched. M7 reads M3b's option `internet_metadata`, imported from the Python driver's
`use_external_metadata`. New files in the data directory, not in the configuration directory and
not in a backup: `app_names.json` and the SDK's `artwork/`. Both may be deleted at any time. The
Python driver's `external_cache/` stays where it is, unread, so a rollback finds it.

**New dependencies** (decided by the maintainers on 2026-12-17, design Context):

- The SDK features `artwork` and `artwork-download`. Measured on the aarch64 musl release build:
  40 crates more, all MIT, Apache-2.0, BSD-3-Clause, ISC, Zlib, Unlicense or 0BSD alternatives
  (among them `hyper`, `image`, `png`, `gif`, `zune-jpeg`, `image-webp`, `reqwest`,
  `rustls-platform-verifier`, `rustls-native-certs`); no `ring`, OpenSSL or `native-tls`
  (`cargo deny` bans, licenses and sources pass). The executable grows from 8.3 MB to 10.9 MB
  (gzip -9: 3.75 MB to 5.05 MB).
- `reqwest` 0.13 (MIT OR Apache-2.0) as a direct dependency of the driver, with the SDK's features
  (`rustls-no-provider`), for the store page, which is not an image. No crate beyond those of
  `artwork-download`.

**Code.**
- `crates/intg-androidtv/src/metadata/` (new): the lookup service, the page reader, the kept names.
- `crates/intg-androidtv/src/entities/` (M3c's): the updater presents name and image; the hooks
  create the player's artwork; the reducer tells how a name was found.
- `crates/intg-androidtv/src/setup/` and `locales/` (M4's): the note next to the option.
- `crates/intg-androidtv/assets/androidtv.png` (new, the Python driver's image),
  `crates/intg-androidtv/Cargo.toml`, `src/main.rs`, `Cargo.lock`, `THIRD-PARTY-LICENSES.md`.
- `docs/specs/rust-migration/PLAN.md` (§6 rows "Play Store", "Images", "HTTP client"), `CHANGELOG.md`.

**Dependencies between changes.** Needs M3c (entity, reducer, updater) and M4 (catalogs, the
settings page). M6b (Cast media information) is planned in parallel: it owns the media image, M7
the order of the images (design D8); whichever lands second wires the other's part. The SDK's
integration-rust-sdk#180 (images requested from the server at the size the SDK needs) is relied on
and blocks nothing: until it is in the pinned SDK, icons are loaded at their original size.
