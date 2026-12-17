# Design

## Context

See proposal.md for why. Constraints:

- **ADRs.** ADR 0002 (one task per TV, channels, no shared state behind locks; ask, do not work
  around the SDK), ADR 0003 (the reducer of the TV's reports is a pure part owned by the device
  task, item 6), ADR 0006 (`aws-lc-rs` is the only crypto provider; `ring`, OpenSSL and
  `native-tls` are banned from the built graph), ADR 0007 (one static musl executable for the
  Remote; size and memory matter). Nothing here reopens them.
- **Living specs.** `app-metadata` (what is looked up, kept, shown; D-AM-1 to D-AM-7),
  `app-launching` "The foreground app is named in a fixed order", `media-player-entity` "The title
  shows the app when nothing else is known", `cast-media-info` "The artwork is the first image
  Google Cast reports", `driver-runtime` "The driver only contacts what the user configured" and
  "Every text for a user is available in every language of the Remote", `driver-setup` "A TV has
  options in the advanced setup".
- **The plans on `rust`.** M3b `device-store` (merged): the option `internet_metadata`. M3c
  `media-player` (planned, #239): the reducer, the published `PlayerState`, the updater and the
  hooks per TV; its D12 leaves to M7 "the name step found on the internet between `name_parts` and
  the package, the app icon and the Android TV image in the reducer's image field". M4
  `setup-flow` (planned, #237): the catalogs in 15 languages (D10) and the settings page (D7) with
  the key `settings.internet_metadata`. M6b `cast-media-info` is planned in parallel and owns the
  image of the played media (D-CI-5: its address is passed on, not loaded).

### Decisions of the maintainers (2026-12-17, on #242)

| # | Answer | Where |
|---|---|---|
| 1 | Use the SDK's artwork: enable `artwork` and `artwork-download`. It takes the download limits, scaling, cache, serving and fallbacks off the driver; the driver has no download, scaling or cache code of its own for images. | D2, D6, D7 |
| 2 | `reqwest` as a direct dependency for the store page: yes. | "What the SDK does not provide" |
| 3 | A custom integration on the Remote can read the system's root certificates: yes. `rustls-platform-verifier` with the system roots stays; no bundled roots. | D10 |
| 4 | Image sizes come from the SDK: integration-rust-sdk#180 lets the SDK ask well-known image servers (Plex, Jellyfin/Emby, Google's `=s<n>`, YouTube) for the size it needs, with the original URL as fallback. M7 hands the icon URL to the SDK as the page gives it and rewrites no size. Until #180 is in the pinned SDK, icons are requested at their original size. | D4, D5, "What the SDK does not provide", task 7.1 |

### Current State Analysis

Measured against `rust` at `f378ac6` (#240), the SDK at `3dea021` (the pin,
`Cargo.toml:46-47`), and the Python driver on `main` at `7a498bb` (0.10.1).

**The Rust driver.**

- `crates/intg-androidtv/src/store/record.rs:85` `Options::internet_metadata`, default `false`
  (`:96`), stored as `internet_metadata` (`:467`, `:543`); `src/store/python.rs:190` imports the
  Python driver's `use_external_metadata`.
- `crates/intg-androidtv/src/main.rs:20-26` installs `aws-lc-rs` as the process default before
  anything builds a TLS configuration (ADR 0006).
- `crates/intg-androidtv/Cargo.toml:21`: `ucr-integration` with the feature `journald` only; no
  artwork, no HTTP client. `deny.toml:35-40` bans `ring`, `openssl`, `openssl-sys` and
  `native-tls` in the graph that is built for `aarch64-unknown-linux-musl` and the hosts.
- No entity yet (`main.rs` starts the registry with `NoEntities`); M3c adds it. Nothing looks an
  app up, nothing serves an image.

**The SDK** (`3dea021`, `crates/ucr-integration/`):

- Features `artwork` (`hyper`, `image` with gif/jpeg/png/webp, `sha2`, `url`, `base64`) and
  `artwork-download` (`artwork` + `reqwest` 0.13 with `rustls-no-provider` + `rustls`)
  (`Cargo.toml` of the crate, `[features]`).
- `IntegrationHandle::artwork()` (`src/integration.rs:874`) returns the `ArtworkStore`;
  `IntegrationBuilder::artwork(ArtworkConfig)` (`:493`). `ArtworkConfig::cache_size_mb`
  (`src/artwork/mod.rs:156`; default 100 MB, `:69`; `UC_ARTWORK_CACHE_SIZE_MB` overrides).
  The cache is `artwork/` in the data directory.
- `ArtworkStore::load` (`mod.rs:352`): loads once per key (a URL is its own key), scales to
  480 × 480 at most, keeps a smaller JPEG or PNG byte for byte, caches, remembers a failed source
  for 60 s (`:79`). `for_player` (`:381`) → `PlayerArtwork` (`src/artwork/player.rs`): `show`
  (`:65`) returns at once, the latest source wins, the previous image is cleared after 1 s
  (`:15`) or on failure, the image comes back after a `clear_media`; `clear` (`:72`) before the
  driver sets `image_url` itself. `ArtworkSource::or` gives a fallback.
- Downloads (`src/artwork/download.rs`): 8 MiB (`:17`), 10 s with redirects and the wait for a
  slot (`:19`), 5 redirects (`:21`), 4 at a time (`:23`); a client without certificate checks only
  for `http` (`:127-145`); fails without an installed provider instead of panicking.
- `fetch` (`mod.rs:392`) downloads an image without caching it. **There is no fetch of anything
  that is not an image.**
- `setup::Field::label(id, label, text)` (`src/setup/form.rs:190`): a read-only text on a page.
- Delivery: a URL `http://<address of the Remote's connection>/artwork/<name>/<size>` on the
  driver's WebSocket port, answered without the driver's token (SDK ADR 0011, `docs/book/artwork.md`).

**Measured cost** (2026-12-17, the release profile of `Cargo.toml:60-63` with
`target-cpu=cortex-a55`, built in `rust:1.99.1-alpine` on arm64 as CI does; a scratch build of
`f378ac6` with a call of `load` and of `reqwest` so that the code is linked):

| Build | Crates in the graph for the Remote | Executable | gzip -9 |
|---|---|---|---|
| `f378ac6` as it is | 199 | 8.33 MB | 3.75 MB |
| + `artwork` | +26 | 10.17 MB | 4.70 MB |
| + `artwork-download` + `reqwest` | +40 | 10.89 MB | 5.05 MB |

The 40 crates: `hyper`, `hyper-util`, `hyper-rustls`, `http-body(-util)`, `httpdate`, `want`,
`try-lock`, `tower(-http, -layer, -service)`, `sync_wrapper`, `atomic-waker`, `futures-channel`,
`ipnet`, `reqwest`, `rustls-platform-verifier`, `rustls-native-certs`, `openssl-probe` (finds the
certificate files; pure Rust, no OpenSSL), `image`, `png`, `gif`, `image-webp`, `zune-jpeg`,
`zune-core`, `moxcms`, `pxfm`, `fdeflate`, `flate2`, `miniz_oxide` (a second version),
`zlib-rs`, `crc32fast`, `adler2`, `simd-adler32`, `weezl`, `color_quant`, `bytemuck`,
`byteorder-lite`, `quick-error`. Licences: MIT, Apache-2.0, BSD-3-Clause, ISC, Zlib, Unlicense
alternatives, all on `deny.toml`'s list. `cargo deny check licenses sources bans` passes; no
`ring`, `openssl`, `native-tls` is built.

**The store page** (read on 2026-12-17 with `hl=en&gl=US`; three pages: Netflix for Android TV,
YouTube for Android TV, Spotify for Android TV): 1.29–1.34 MB of HTML without compression; a
`<script type="application/ld+json">` with schema.org `SoftwareApplication` and its `name`
(`"Netflix"`, `"YouTube for Android TV"`, `"Spotify: Music \u0026 Podcasts"`) and `image`
(`https://play-lh.googleusercontent.com/<id>`) about 1.14 MB into the page; a package the store
does not know answers 404. The icon at the address of the page is a 512 × 512 PNG of about
8 KB (with `=s480`, which #180 would add, a 480 × 480 PNG of about 10 KB). The answer
sets a cookie (`NID`). No answer depended on the User-Agent.

**The Python driver** (`main` at `7a498bb`), which M7 replaces:

| What | Where |
|---|---|
| Lookup with `google_play_scraper.app` (default `lang=en`, `country=us`): positional paths in the page's `AF_initDataCallback` data | `src/external_metadata.py:183-199` |
| Icon downloaded with `httpx`, 10 s, resized to 240 × 240 PNG with Pillow, written to `external_cache/icons/` | `:97-120`, `:29` |
| `app_metadata.json` in `external_cache/` of the data directory, read and written in full at every app change, never expires, no bound | `:27`, `:59`, `:74-94`, `:202-236` |
| Every image as a base64 PNG data URI | `:123-171` |
| Called at every foreground change when the option is on; the report waits for it | `src/tv.py:715-799`, `:756` |
| `config://androidtv.png` read once as the image without an icon | `src/tv.py:258` |
| The option `use_external_metadata`, label in three languages | `src/config.py:62`, `src/setup_flow.py:671-680` |

## Goals / Non-Goals

**Goals:**

- Every requirement of `app-metadata` and the image and name parts of `media-player-entity`,
  `cast-media-info` and `app-launching` met, decided by pure parts tested without a network.
- Nothing leaves the driver for a TV without the option; what leaves with it is named on the
  setup page.
- A change of the store's page, no internet, a slow store or a full disk changes nothing but the
  missing name or icon.

**Non-Goals:**

- Renewing a kept name. Icons of Google Cast media through the store (D-CI-5, M6b).
- A user-editable app list (#50), installed apps (D-AL-3).
- Names in the Remote's language: `source` and `media_title` are one text for every Remote
  (M3c D14).

## Decisions

### D1 Modules

All in `crates/intg-androidtv/src/`:

| Module | What | Pure |
|---|---|---|
| `metadata/mod.rs` | the lookup service: its task, queue and published snapshot (D6) | — |
| `metadata/policy.rs` | which package may be asked, when again (D3, D7) | yes |
| `metadata/page.rs` | the request's URL, the reading of the page, the icon address (D4, D5) | yes |
| `metadata/kept.rs` | the kept names: format, bounds, reading and writing (D7) | format pure |
| `entities/present.rs` | what the entity shows: name and picture from the state, the option and what was found (D8) | yes |
| `entities/media_player.rs`, `entities/mod.rs` (M3c's) | the updater uses `present`; the hooks create the player's artwork (D8) | — |
| `setup/…` and `locales/*.json` (M4's) | the note next to the option (D9) | — |

The import test of M3a (`tests/machine_has_no_io.rs`) is extended to `policy.rs`, `page.rs` and
`present.rs`.

### D2 The SDK's artwork, and the Android TV image

- `ucr-integration` with the features `artwork` and `artwork-download` (decided 2026-12-17, item 1).
  The integration is built with `ArtworkConfig::new().cache_size_mb(16)`; delivery `Automatic`
  (a URL on the driver's port), `all_sizes` off (the Remote shows the normal image).
- **16 MB** for icons: an icon at 480 × 480 measured 10 KB as PNG; even at 100 KB, 160 apps fit.
  The SDK drops the least recently used image that no entity shows. `UC_ARTWORK_CACHE_SIZE_MB`
  overrides it (SDK).
- **The Android TV image** is the Python driver's `config/icons/androidtv.png` (384 × 256 PNG,
  19.6 KB), moved to `crates/intg-androidtv/assets/androidtv.png` and built in with
  `include_bytes!` (D-AM-5: no longer a file a user replaces). It is an `ArtworkSource` from
  `&'static [u8]`: its key is its bytes, so its URL stays the same across restarts. It needs only
  `artwork` and is shown for every TV, also without the option (D-AM-2).

*Alternatives:* base64 as in Python. Rejected by D-AM-7 and SDK ADR 0011 (large messages, sent
again to every Remote). The SDK's default of 100 MB. Rejected: the Remote's storage is shared,
and the driver keeps nothing else there.

### D3 When a lookup runs

The updater of a TV (M3c D10) asks for a package when all hold:

1. the TV's option `internet_metadata` is on (from M3c's `EntityConfig`, updated by `updated`);
2. the foreground app is an app, not the home screen or a screensaver (M3c `Apps::kind`);
3. the package is an Android package name (`policy::valid`: at most 255 characters, two or more
   parts separated by dots, each `[A-Za-z][A-Za-z0-9_]*`); anything else is never put into a URL
   and counts as "not in the store" (spec "Only package names are looked up");
4. the published snapshot has no entry for it, or one whose pause is over (D7).

Apps the driver's tables know (Netflix) are looked up too: their name stays the table's
(`app-launching`), their icon comes from the store (`app-metadata` "Known app").

The kept data is shared by all TVs: one app has one name and icon. A TV without the option never
shows it (D-AM-2), and a TV that is removed does not remove it (`driver-setup` "Removing a TV
removes everything that belongs to it" names the TV's configuration, identity, connection and
entities; the kept names belong to no TV).

### D4 What is sent to whom

Exactly two requests per app looked up, both `GET` over https, verified against the system's root
certificates (D10):

1. **The store page**: `https://play.google.com/store/apps/details?id=<package>&hl=en&gl=US`.
   English and the US store, as the Python driver asked (D-AM-1); the country follows the request,
   not the user. Headers: `User-Agent: intg-androidtv/<version>`, nothing else of the driver's.
   No cookie is kept or sent (the client has no cookie store; the `NID` cookie Google sets is
   dropped). Redirects are followed at most 3 times and only to `https://play.google.com/…`;
   anything else is a failure.
2. **The icon**, through the SDK's `ImageRequest` without headers: the `image` of the page as it
   is, only when it is `https://play-lh.googleusercontent.com/…` (D5). The SDK follows up to 5
   redirects (`download.rs:21`), scales the image to 480 × 480 and asks Google's image server for
   that size itself once integration-rust-sdk#180 is in the pinned SDK (item 4); until then the
   icon is requested at its original size (512 × 512, about 8 KB, CSA).

What Google can learn: the package name of every app looked up, when, and the public address of
the user's network, which over time is a list of the TV apps used in that household. Nothing
identifies the TV, the Remote or the user beyond that address. The setup says so (D9). Without the
option for a TV, none of this happens for it.

*Alternatives:* the Remote's language as `hl`. Rejected: one attribute text for every Remote, and
it would tell Google the language as well. A browser User-Agent. Rejected: pretending to be a
browser is not needed (measured) and hides who asks.

### D5 Reading the page

The source is the page's structured data, not its layout:

- Read the body as a stream, at most **4 MiB** (pages measured 1.3 MB), and stop at the end of the
  first `<script type="application/ld+json">` element whose JSON has `"@type":
  "SoftwareApplication"`; at most **64 KiB** per element.
- Parse that element with `serde_json`. **Name**: `name`, trimmed, control characters removed,
  cut to **100 characters** at a character boundary, not empty. **Icon**: `image`, accepted only
  as an https URL on `play-lh.googleusercontent.com` without user information, and handed to the
  SDK unchanged: the size is the SDK's (item 4). A page with a name but no acceptable icon gives
  the name without an icon.
- **Outcomes** (`page::Outcome`): `Found { name, icon }`; `NotInStore` (HTTP 404, or 410);
  `Failed(reason)` with `Network`, `Timeout`, `Status(code)`, `TooLarge`, `NotUnderstood` (no such
  element, invalid JSON, no name).
- **Fragility is not hidden.** The page is not an interface; Google can change it without notice
  (D-AM-1). `NotUnderstood` is logged as a `warn` the first time in a run ("the Google Play page
  of <package> was not understood: app names and icons from the internet need an update of the
  driver"), after that at `debug`; it is a failed lookup (D7), so a changed page costs one request
  per app per 15 minutes and nothing else. The fixtures of the tests are small synthetic pages
  that follow the structure read on 2026-12-17; the device check E.2 reads the real page.

*Alternatives:* the positional paths of `google-play-scraper` (`ds:5`, `[1][2][0][0]` for the
title, `[1][2][95][0][3][2]` for the icon). Rejected: an index into unnamed data can point at
another value after a change and give a wrong name instead of a failure. The `og:title` and
`og:image` meta tags. Rejected as the source: the title carries " - Apps on Google Play" in the
page's language. An official interface: the Google Play Developer API serves only the developer's
own apps. A crate that scrapes the store: none is maintained that fits ADR 0006 and the bounds.

### D6 The lookup service

One Tokio task for the driver (`metadata::Service`), started in `main` after the integration is
bound and before the registry (it needs the `ArtworkStore` and the data directory):

- **Owns** the kept names (D7), the HTTP client (`reqwest::Client`, created at the first lookup,
  so a driver without the option on any TV never builds one), a bounded queue of requests
  (`mpsc`, **16**), and a `watch<Arc<Known>>`: package → `Found { name, icon }` or `Unknown`,
  plus the time each pause ends.
- **Requests** come from the updaters with `try_send` of a package; a full queue drops the request
  (`debug`): the next foreground change of that app asks again. A package already queued or being
  looked up is not queued twice.
- **One lookup at a time**: the page (D4, D5) with a total limit of **10 s**; for `Found` with an
  icon, `ArtworkStore::load(ImageRequest)` of the icon, so that it is in the cache before a TV
  shows it and a broken icon is known (a failure keeps the name without an icon and sets the
  15-minute pause). Then the snapshot is replaced with `send_replace` (copy on write of the `Arc`)
  and the kept file is written (D7).
- **Stops** with the driver: the queue closes, a running lookup is dropped, the kept names are
  written once more if they changed.

*Alternatives:* a lookup per TV in its updater. Rejected: two TVs would ask for the same app
twice, and the spec allows one lookup at a time for all TVs. A `Mutex<HashMap>` shared by the
updaters. Rejected by ADR 0002.

### D7 What is kept, and the pauses

- **Names** in `<data dir>/app_names.json`:
  `{"version": 1, "apps": {"<package>": {"name": "...", "icon": "https://...", "found": "<RFC 3339>"}}, "unknown": {"<package>": "<RFC 3339>"}}`.
  Read once at the start, at most **1 MiB**; missing → empty; damaged, too large or another
  `version` → empty with a `warn`, replaced at the next write. Written atomically (temporary file,
  `fsync`, rename) at most every **10 s** after a change and at the stop. At most **1000**
  packages in all; the oldest `found` is dropped first. A write that fails is logged as `warn` and
  tried again with the next change; the snapshot in memory is unaffected.
- **Icons** in the SDK's cache (D2), keyed by their URL; an icon the cache dropped is loaded again
  by the SDK from the kept URL when a TV shows it (spec "Icon dropped from the cache"). A URL that
  no longer loads shows the Android TV image (`or` fallback, D8); renewing it needs the kept data
  deleted (known limitation).
- **No expiry** of what was found (D-AM-3, Keep). **Pauses** (D-AM-4): `NotInStore` → **7 days**,
  kept in `unknown` across restarts; any `Failed` → **15 minutes**, in memory only.
- **The Python driver's kept data** (`external_cache/` in the data directory) is not read and not
  deleted (D-AM-3; a rollback finds it). With the preview's own driver identifier the data
  directory is another one anyway; at the cutover (M8) the old directory stays, a few hundred KB.

### D8 What the entity shows (with M3c and M6b)

The reducer of M3c stays the pure part of the device task (ADR 0003 item 6) and gains only what
it already knows: the package of the foreground app, its kind, and how its name was found
(`Naming::Table(name)` for the packages and the name parts, `Naming::Package`). What the internet
adds is merged after the device task, by a second pure function the updater calls:

```rust
fn present(state: &PlayerState, option: bool, known: &Known) -> Presented
// Presented { source: Option<String>, title: Option<String>, picture: Picture }
// Picture::Media(url) | Picture::Icon(url) | Picture::AndroidTv
```

- **Name** (`app-launching` order): `Naming::Table` wins; else, with the option and `Found`, the
  found name; else the package. `media_title` is that name while there is no media title (M3c,
  `media-player-entity`).
- **Picture**, one order for every state: the image of the played media (`Media`, M6b's field) →
  the app icon (`Icon`, with the option and `Found` with an icon, not on the home screen or the
  screensaver) → `AndroidTv`.
- **The updater** (M3c D10) also waits on the `watch` of `Known`, only while the TV's option is
  on. Per TV it holds a `PlayerArtwork` from `ArtworkStore::for_player`, created by the hooks'
  `added`. `Media(url)` → `covers.show(ImageRequest::new(url).or(next))`, `next` being the icon
  source below or the Android TV image (as implemented: the maintainers' decision of 2026-12-17 on
  #241, design D11 of the change cast-media-info, replaced `clear` + `image_url`); `Icon(url)` →
  `covers.show(ImageRequest::new(url).or(ANDROID_TV))`; `AndroidTv` → `covers.show(ANDROID_TV)`.
  `show` is idempotent and brings the image back after M3c's `clear_media()`. As implemented, the
  updater clears the media attributes only when one of them loses its value
  (`PlayerState::update_after`), because `clear_media()` also clears the image the artwork shows,
  and an update of the volume would make the Remote's image blink.
- **Timing** (spec "The foreground app is reported without waiting for a lookup"): the updater
  sends what `present` gives at once; when the snapshot of `Known` changes, it presents again, and
  because `present` reads the current package, a result for an app that is no longer in front
  changes nothing.

**With M6b**, planned in parallel: M6b owns the media image in the reducer and passes its address
on (D-CI-5); M7 owns `present` and the order. Whichever lands second wires the other's part; if
M6b lands first with its own `image_url`, M7's task 5.3 moves that into `Picture::Media`.

*Alternatives:* the lookup result as an input of the device task, merged by the reducer. Rejected:
the device task would receive from the internet service, which is not a report of the TV or of
Google Cast and would add an input to M3a's task for display only. Holding the report until the
lookup ends, as Python did. Rejected: a slow store would hold the state and volume of the TV too.

### D9 The note on the setup page

M4's settings page (its D7) gets a read-only `Field::label` with the key
`settings.internet_metadata_note` directly after the checkbox `internet_metadata`, in all 15
catalogs of the driver (`da_DK`, `de_CH`, `de_DE`, `en_US`, `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`,
`it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`, `sv_SE`). English, the source:

> With this option the driver asks the Google Play store for the name and icon of each app that
> opens on this TV. Google receives the app's package name and the internet address of your
> network. Names and icons are kept on the Remote.

German: "Mit dieser Option fragt der Treiber den Google Play Store nach Name und Symbol jeder App,
die auf diesem Fernseher geöffnet wird. Google erhält den Paketnamen der App und die
Internetadresse deines Netzwerks. Namen und Symbole werden auf der Remote gespeichert." The other
13 are translated in the implementation and marked for review in the translation service, as M4
does (its D10). The label `settings.internet_metadata` stays M4's. Nothing counts languages.

### D10 Crypto provider and root certificates

Both HTTP clients, the SDK's and the driver's, are `reqwest` with `rustls-no-provider`: they use
the process default `aws-lc-rs` that `main.rs:20-26` installs (ADR 0006). Their certificate check
is `rustls-platform-verifier`, which on Linux reads the system's root certificates
(`SSL_CERT_FILE`, `SSL_CERT_DIR`, or the usual paths found by `openssl-probe`). A custom integration on
the Remote can read them (decided 2026-12-17, item 3); no root store is bundled. The device check
E.2 confirms it.

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| Queue of requests | 16 packages | dropped, `debug`; asked again at the next foreground change |
| Lookups at a time | 1 for the driver | the others wait in the queue |
| Page request | 10 s in all, 3 redirects within `play.google.com` | `Failed(Timeout)` or `Failed(Status)`; 15 min pause |
| Page body | 4 MiB; stop after the element | `Failed(TooLarge)` |
| JSON-LD element | 64 KiB | `Failed(NotUnderstood)` |
| Name | 100 characters | cut |
| Icon | SDK: 10 s, 8 MiB, 4096 px, 480 × 480 kept | name kept without icon; 15 min pause |
| Pause after `NotInStore` | 7 days, kept | — |
| Pause after any other failure | 15 minutes, in memory | — |
| Kept names | 1000 packages, file 1 MiB | oldest dropped; a larger file is ignored |
| Writes of the kept file | at most every 10 s | coalesced |
| Artwork cache | 16 MB (SDK LRU) | least recently used icon dropped, loaded again on use |
| Downloads of the SDK | 4 at a time, failure remembered 60 s | SDK |

### What the SDK does not provide

- **A fetch of a web page.** The SDK downloads images only (`fetch` returns an `Image`). The driver
  takes `reqwest`, the crate and version the SDK's `artwork-download` already builds, as a direct
  dependency for the one page request (decided 2026-12-17, item 2). Not a workaround: a general HTTP
  client is not the SDK's scope, and a helper there would serve one driver. *Alternative:* an SDK
  function for text downloads. Rejected for that reason.
- **Asking an image server for the size the SDK needs** is integration-rust-sdk#180 (item 4),
  released with #181 and pinned at `a27ce7a`: built-in rules for Plex, Jellyfin/Emby, Google's
  image servers and YouTube, rules of a driver through a `SizeRule`, the original URL as fallback.
  M7 relies on it and has no size rule of its own; M6b relies on it for Plex and YouTube images.
  The dependency is met. As implemented: the built-in rule for Google's image servers only lowers
  a size the address asks for (`=s<n>`, `=w<n>-h<n>`), and the `image` of the store's page has no
  such suffix (read on 2026-12-17), so a Play Store icon is requested as the page gives it, at its
  original size (512 × 512, about 8 KB), and scaled by the SDK. That costs nothing that matters;
  a rule that adds a suffix would be the SDK's (task 7.1).
- Everything else is there: loading, scaling, caching and serving icons, the URL per Remote, the
  latest-wins player artwork, the fallback source, the provider check, a read-only text field.

## Risks / Trade-offs

Failure Mode Analysis (files in the data directory, the setup flow, task lifecycle and shutdown):

- [Google changes the page] → `NotUnderstood`, a `warn` once per run naming it, 15-minute pause per
  app; names from the tables and the Android TV image stay; a driver update fixes the reader.
- [The store blocks or rate-limits the driver] → `Status(429/403)` is a failure with a pause; one
  lookup at a time keeps the rate low.
- [Redirect to a consent page (EU)] → not followed (other host); `Failed`, pause. Device check E.2.
- [A page names an icon on another host] → not loaded (D5); the driver never fetches an address
  that is not Google's image server.
- [No internet, DNS failure, slow network] → 10 s limit, pause; nothing waits for it (D8).
- [Root certificates not readable after a firmware change] → every lookup fails soft (`Network`,
  logged); device check E.2 (item 3 of the maintainers).
- [A package with characters that change the URL] → not looked up (D3).
- [Huge or endless body] → 4 MiB, 64 KiB limits.
- [Damaged, foreign or huge `app_names.json`] → ignored with a `warn`, replaced; the driver starts.
- [Disk full, data directory not writable] → the write fails with a `warn`; the snapshot works for
  the run. The SDK keeps icons in memory (8 MiB) when its directory cannot be written.
- [The driver stops during a write] → temporary file and rename: the old file or the new one.
- [The driver stops during a lookup] → dropped; asked again after the restart.
- [Many unknown apps at once (a new TV)] → queue of 16, one at a time; the rest at their next use.
- [Two TVs show the same new app] → one request (D6).
- [A result arrives after the user switched apps] → `present` reads the current package (D8).
- [Cast image and icon at the same time] → the order of D8; `clear` before `image_url`.
- [Images are readable without the token] → only icons of public apps and the Android TV image are
  served (SDK ADR 0011 consequences); nothing secret.
- [Image data in the log] → the SDK logs no image data; the driver logs the `Artwork` value, never
  bytes (`app-metadata` "Image data is not written to the log").
- [+2.6 MB executable] → measured (CSA); compressed 5.05 MB against the Python driver's 32 MB.

Trade-off: a renamed app keeps its kept name until the kept data is deleted (D-AM-3).

## Migration Plan

Phases in `tasks.md`; nothing changes what a TV has stored. A rollback to an earlier preview
leaves `app_names.json` and `artwork/` unread.

**Verification target.**

- Unit tests: `policy` (valid names, pauses), `page` (fixture pages: found, two `ld+json`
  elements, other `@type`, no element, invalid JSON, empty name, long name, foreign icon host,
  size suffix, 404, truncated body), `kept` (round trip, damaged, too large, other version, 1000
  bound), `present` (the table of name and picture for every combination, also an app switched
  before a result).
- **A fake HTTP server** (a Tokio listener in the tests, as the SDK's own download tests) stands
  for the store and the image server: the service is built with its base URL and its image host
  (a constructor parameter, not an environment variable). It checks the path and query, the
  headers (no cookie, the User-Agent), and answers pages, 404, 500, redirects, slow and endless
  bodies. **No test reaches the internet.**
- The SDK's `RemoteSimulator`: `media_image_url` is an artwork URL of the driver that answers the
  Android TV image; with the option and the fake server, `source` changes from the package to the
  found name and `media_image_url` to the icon; without the option, the fake server receives
  nothing.
- `cargo deny check licenses sources bans` with the new graph; `THIRD-PARTY-LICENSES.md`
  regenerated.
- Device checks, separately (tasks E.*): on a Remote 3 with NVIDIA Shield, onn streamer and
  Chromecast with Google TV.

## Implementation notes

Deviations and details found while implementing (2026-12-17). One changes a requirement: the
feature `media_image_url` (below).

- **D8, the feature `media_image_url`** (found in review, 2026-12-17): the driver now always
  provides an image (the media's, the app icon or the Android TV image), but the entity had the
  feature only when its profile or the option "Google Cast media information" gave it; the
  default, Chromecast with Google TV and onn profiles have none, as in the Python driver. The
  entity now always has it (`media_player::features`), the delta of `media-player-entity`
  "Google Cast media information adds features" says so. Whether the Remote's UI shows an image
  without the feature is an open question (below).

- **D8, the media image** goes through the SDK's artwork as cast-media-info D11 decided, not
  `clear` + `image_url` (see D8). **`update_after`**: the media attributes are cleared only when
  one of them loses its value, so that the artwork's image does not blink at each update.
- **D8, the hooks** take the artwork and the lookup service as builder steps
  (`MediaPlayers::with_artwork`, `with_lookups`): `main` sets both; hooks without artwork show no
  picture (tests of other changes). The Android TV image is `entities::present::ANDROID_TV`.
  `Presented` carries the app icon next to the picture, the `next` source after a media image.
- **D8, the updater** follows the TV's configuration too: switching the option off shows the
  table's name or the package and the Android TV image at once.
- **D3, when the updater asks**: once each time an app comes to the front, and when the option is
  switched on, not at every report of the TV.
- **D6, one request per package**: the service checks the snapshot again when it takes a package
  from the queue; a package found or paused meanwhile is dropped without a request. A second
  request for a queued package takes a place in the queue.
- **D7, an icon that does not load**: the name is shown for the run, with the 15-minute pause, and
  is not written to the kept file, so the app is looked up again after a restart. The 1000
  packages are those found and those unknown together; `unknown` holds the time of the store's
  answer. The first write after a change is at once, the next at most every 10 s.
- **D5, the reader**: a `ld+json` element that is not JSON is passed over; the page is
  `NotUnderstood` if no element of an app follows. An icon is accepted when its address starts
  with `https://play-lh.googleusercontent.com/` (a parameter, for tests) and has only printable
  characters: no user information, no port, no other host.
- **D2, the image's file**: `config/icons/androidtv.png` of the `rust` branch is moved, not
  copied, to `crates/intg-androidtv/assets/androidtv.png`; the archive's `config/` no longer has
  it.
- **The kept file's times** are RFC 3339 through the features `formatting` and `parsing` of the
  `time` crate the driver already uses; no new crate.
- **D9**: the note is a `Field::label` whose label is the option's label.
- **Task 7.1**: the built-in size rule of Google's image servers depends on the host, so the fake
  server of the tests cannot show it; the SDK's own tests cover it
  (`size.rs`, `google_suffixes_are_lowered`), and a Play Store icon without a suffix is left as
  it is (see "What the SDK does not provide").

## Open Questions

The maintainers answered the four points of the plan on 2026-12-17 (Context).
integration-rust-sdk#180 (image sizes from the server) is in the pinned SDK (task 7.1).

- **Does the Remote's UI show `media_image_url` of an entity without the feature
  `media_image_url`?** The Python driver reported images for TVs whose profile has no such
  feature (default, Chromecast with Google TV, onn). The maintainers expect that the UI ignores
  the feature (2026-12-17); either way it is a gap in the entity's definition, which the Rust
  driver closes by always offering the feature (Implementation notes). Device check E.1 on a TV
  with one of these profiles shows the image either way; the answer tells whether the Python
  driver's entities missed an image anywhere.
