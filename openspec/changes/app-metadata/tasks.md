# Tasks

Order and dependencies. M3c (entity, reducer, updater, hooks) and M4 (catalogs, settings page)
must be merged first. The maintainers' decisions of 2026-12-17 are in `design.md` (Context).
Phases 2, 3 and 4 are independent of each other and can run in parallel worktrees after phase 1.
Phase 5 needs 2, 3 and 4. Phase 6 is independent of 2–5. The device checks (E) need a pre-release
with phases 1–6. Phase 7 comes last.

File ownership (paths relative to `crates/intg-androidtv/` unless stated): phase 1 owns
`Cargo.toml` of the crate, the repository's `Cargo.lock` and `THIRD-PARTY-LICENSES.md`,
`assets/androidtv.png`, `src/main.rs`; phase 2 owns `src/metadata/policy.rs`,
`src/metadata/page.rs`; phase 3 owns `src/metadata/kept.rs`; phase 4 owns
`src/entities/present.rs` and the additions to `src/entities/state.rs`; phase 5 owns
`src/metadata/mod.rs`, `src/entities/media_player.rs`, `src/entities/mod.rs`,
`tests/app_metadata.rs` and `tests/support/http.rs`; phase 6 owns the settings page in `src/setup/`
and `locales/*.json`. `tests/machine_has_no_io.rs` is extended by each phase that adds a pure
module, one line per module.

Every phase ends with `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D
warnings`, `cargo test --locked` and `cargo deny check licenses sources bans` passing. No test
reaches the internet.

## 1. Features, dependency, the Android TV image

- [x] 1.1 Enable `artwork` and `artwork-download` on `ucr-integration` and add `reqwest` 0.13 with `default-features = false, features = ["rustls-no-provider"]` (design D2, "What the SDK does not provide"); regenerate `THIRD-PARTY-LICENSES.md` with `cargo about`; verify `cargo deny check licenses sources bans` passes and `cargo tree -p intg-androidtv --target aarch64-unknown-linux-musl -i ring` (also `openssl-sys`, `native-tls`) finds nothing.
- [x] 1.2 Move the Python driver's `config/icons/androidtv.png` (on `main`) to `assets/androidtv.png`, build it in as `ANDROID_TV` (`include_bytes!`), and build the integration with `ArtworkConfig::new().cache_size_mb(16)` in `src/main.rs` (design D2); verify a unit test that `ANDROID_TV` is a PNG of at most 480 × 480 the SDK reads (`Image::from_bytes`), and that the driver starts with the SDK's test client.
- [x] 1.3 Measure the release build for the Remote as CI builds it and record the size of the executable and of the archive in the pull request next to the plan's 10.89 MB; verify the numbers are in the pull request.

## 2. Policy and the page reader (pure)

- [x] 2.1 Create `src/metadata/policy.rs`: `valid(package)` (design D3) and the pauses (`NotInStore` 7 days, `Failed` 15 minutes; design D7) as functions of the entry and the time; verify with table tests: `com.netflix.ninja`, `a.b`, `A1.b_2` valid; `netflix`, `com..x`, `1com.x`, `com.example.app/.Main`, `com.x?y`, 256 characters, empty not valid; the pause before and after its end for both kinds.
- [x] 2.2 Create `src/metadata/page.rs`: the request URL with `hl=en&gl=US` and the escaped package, the reader of design D5 (stream limit 4 MiB, the first `ld+json` element with `@type` `SoftwareApplication`, 64 KiB, name rules, icon host; the icon address unchanged), `Outcome` with its reasons; verify with synthetic fixture pages: found; `\u0026` in the name decoded; two `ld+json` elements of which the second is the application; another `@type` only; no element; invalid JSON; an empty and a 300-character name; an icon on another host, over http, with user information; an icon address with `=s0-br30` handed on unchanged; a body cut in the element; a body over 4 MiB.
- [x] 2.3 Add `policy.rs` and `page.rs` to `tests/machine_has_no_io.rs`, and property tests (`proptest`) that the reader never panics on any input and never returns a name over 100 characters or an icon off `play-lh.googleusercontent.com`; verify both pass.

## 3. The kept names

- [x] 3.1 Create `src/metadata/kept.rs` with the format of design D7 (version 1, `apps`, `unknown`), the 1 MiB read limit, the 1000-package bound (oldest `found` dropped), atomic write (temporary file, `fsync`, rename); verify with tests on a temporary directory: round trip; missing file → empty; damaged JSON, version 2 and a 2 MiB file → empty with a `warn`, and the next write replaces it; 1001 entries keep the newest 1000; a read-only directory makes the write fail with a `warn` and no panic; the Python driver's `external_cache/app_metadata.json` next to it is not read and stays unchanged.

## 4. What the entity shows (pure)

- [x] 4.1 Extend M3c's `PlayerState` with the package of the foreground app, its kind and `Naming::{Table, Package}` (design D8); verify the existing reducer tests of M3c pass and a test that `com.plexapp.android` is `Table("Plex")` and `com.example.unknown` is `Package`.
- [x] 4.2 Create `src/entities/present.rs` with `present(state, option, known) -> Presented` (design D8); verify with table tests over option on/off × `Naming` × `Known` (none, `Found` with and without icon, `Unknown`) × kind (app, home screen, screensaver) × media image present or not: the name order of `app-launching`, the picture order Media → Icon → AndroidTv, nothing from `Known` without the option; a `Known` entry for another package than the current one changes nothing; add `present.rs` to `tests/machine_has_no_io.rs`.
- [x] 4.3 The media-player entity always has the feature `media_image_url` (`media_player::features`, design Implementation notes, the delta of `media-player-entity`); verify with the test that the Chromecast profile, which has no image feature, gets it without any option.

## 5. The lookup service and the updater

- [x] 5.1 Create `tests/support/http.rs`: a fake HTTP server on a local port (a Tokio listener) that records path, query and headers and answers per path: a page, 404, 500, 429, a redirect within and to another host, a slow answer, an endless body, a PNG icon; verify it with its own small test.
- [x] 5.2 Create `src/metadata/mod.rs` (design D6): the service task with the queue of 16, de-duplication, one lookup at a time with 10 s, the icon loaded through `ArtworkStore::load`, the `watch` of `Known`, the kept file written at most every 10 s and at the stop, the HTTP client created at the first lookup with the User-Agent of design D4, no cookie store, redirects only within the store's host; the store's base URL and the image host are constructor parameters; start it in `src/main.rs`; verify with the fake server: a found app publishes name and icon and the icon is in the artwork cache; a 404 is `Unknown` and not asked again within 7 days, also after a restart (kept file); a 500 is asked again only after 15 minutes (paused Tokio time); the 17th request while one runs is dropped; two requests for one package make one request; no `Cookie` header after a page that sets one; a redirect to another host is a failure; the stop writes the file.
- [x] 5.3 Wire M3c's updater and hooks (design D8): the `PlayerArtwork` per TV from `for_player` in `added`; the updater waits on the `watch` of `Known` while the option is on, asks the service with `try_send` per design D3, and applies `present` (`clear` then `image_url` for `Media`, `show` with the `ANDROID_TV` fallback for `Icon`, `show(ANDROID_TV)` otherwise); verify with the SDK's test client, a fake TV and the fake server in `tests/app_metadata.rs`: without the option `media_image_url` is the driver's artwork URL that answers the Android TV image and the fake server receives nothing; with the option an unknown app shows its package at once and then the found name and an artwork URL that answers the icon; a switch to another app before the answer shows nothing of the first; the home screen shows the Android TV image; the internet unreachable (no fake server) leaves the package name and commands working; the option switched off in the setup stops the requests.
- [x] 5.4 Logging (design D5, FMA): `info` for a found app (package, name), `warn` for the first `NotUnderstood` of a run and for a kept file that cannot be read or written, `debug` for each request, its outcome and dropped requests; verify with a test that captures the log that the first `NotUnderstood` is a `warn`, the second a `debug`, and that no log line holds image bytes or a `data:` URI.

## 6. The note on the setup page

- [x] 6.1 Add the key `settings.internet_metadata_note` to all 15 catalogs (`da_DK`, `de_CH`, `de_DE`, `en_US`, `es_ES`, `fi_FI`, `fr_FR`, `hu_HU`, `it_IT`, `nl_NL`, `no_NO`, `pl_PL`, `pt_PT`, `sk_SK`, `sv_SE`) with the English and German texts of design D9 and translations for the other 13, and a read-only `Field::label` with it directly after the checkbox `internet_metadata` on the settings page; verify with M4's catalog test (every document parses, every key in every document) and a `SetupScript` test that the settings page of the advanced setup has the note after the checkbox, in English and in German.

## 7. Records

- [x] 7.1 When integration-rust-sdk#180 (images from well-known servers at the size the SDK needs) is released, move the SDK pin to a revision with it in its own change (as `sdk-update`) and check the icon request: with the fake server of task 5.1, the request for a Play Store icon asks for the size of the SDK's rule (`=s<n>`) and falls back to the original address when that fails; verify the test passes and the design's "What the SDK does not provide" says the dependency is met. Until then the icon is requested at its original size, and nothing else waits for it.
  *(2026-12-17)* The SDK pin moved to `a27ce7a` (integration-rust-sdk#181 closes #180, 2026-12-17); what remains is the check below.
  *(Implemented)* Verified in the SDK at `a27ce7a`: `ArtworkConfig::size_rule`, `builtin_size_rules` and the built-in rule of Google's image servers (`artwork/size.rs`); the design says the dependency is met. The check as written cannot be done: that rule depends on the host (`googleusercontent.com`), which the fake server is not, and it only lowers a size an address asks for, while the store's page gives the icon without `=s<n>`; so the icon is requested as the page gives it (design "What the SDK does not provide", "Implementation notes"). The rule itself is covered by the SDK's test `google_suffixes_are_lowered`; the request at the size and the fallback to the original address are checked with a Plex address in `tests/cast.rs` (task 7.3 of the change cast-media-info).
- [x] 7.2 `docs/specs/rust-migration/PLAN.md` §6: the rows "Play Store" (the page's structured data, design D5), "Images" (the SDK's artwork) and "HTTP client" (`reqwest` through the SDK and for the store page) marked as decided by M7; verify by reading the diff.
- [x] 7.3 `CHANGELOG.md`: an entry under "Unreleased", "Added": the Rust preview shows the Android TV image and, with the option for app names and icons, the name and icon of apps from the Google Play store, served by the driver; the setup says that the package names of the apps used are sent to Google; verify the entry follows Keep a Changelog and names no file of the source tree.
- [x] 7.4 Feed every deviation found while implementing back into `design.md` and, where behaviour changed, into the spec deltas, in the same pull request; record the results of E in the pull request; verify `npx @fission-ai/openspec@2.3.0 validate --changes --strict --no-interactive` passes.

## E. Device checks

Not automated. Run by a maintainer on the first pre-release with this change, on a **Remote 3**
(firmware noted), with **NVIDIA SHIELD**, **onn streamer** and **Chromecast with Google TV**, the
log at `debug`. Nothing of this change has been verified on a device.

- [ ] E.1 Without the option on any TV: the media-player entity shows the Android TV image on the home screen and in an app; the log shows no request to Google; record the image URL the Remote got (host and port).
- [ ] E.2 With the option on one TV: open an app the driver's tables do not know; the name changes from the package name to the store's name within a few seconds and the icon is shown; this confirms that the Remote's root certificates are readable (design D10) and that the store's page is understood; record the app and the time it took.
- [ ] E.3 With the option: Netflix and YouTube keep the names of the tables and show the store's icon; the home screen and the screensaver show the Android TV image.
- [ ] E.4 With the option and the Remote's network cut from the internet: an app looked up before shows its name and icon; a new one shows its package name; keys work.
- [ ] E.5 Restart the driver (or the Remote): the kept apps show their names and icons without a request (log); `app_names.json` and `artwork/` are in the data directory; delete both, restart: the driver starts and looks apps up again.
- [ ] E.6 With the option and Google Cast media information (needs M6b): a video with artwork shows the artwork; back in the app without media, the app icon returns.
- [ ] E.7 Footprint: the memory of the driver idle and during a lookup (`VmRSS`), next to the pre-release before M7; record both.

## Workflow follow-up

- Merge the implementation pull request after review; device checks may complete after the merge
  and are recorded in a follow-up if so.
- Archive the change (`openspec archive app-metadata`) in its own pull request after that merge,
  naming the implementation pull request.
