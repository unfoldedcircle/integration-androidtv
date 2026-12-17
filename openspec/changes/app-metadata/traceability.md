# Traceability

Evidence for the requirements this change modifies and adds, and how the build of M7 covers the
requirements of `app-metadata` it implements. The Python driver is `main` at `7a498bb` (0.10.1);
the SDK is `integration-rust-sdk` at `3dea021`; the Rust driver is `rust` at `f378ac6`.

## app-metadata (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| What was found is kept (MODIFIED) | Python keeps `external_cache/app_metadata.json` and `icons/`, never expires (`src/external_metadata.py:27-94`); the SDK cache drops least recently used images (`artwork/mod.rs:69`, book "The cache") | D-AM-3 Keep (no expiry, Python data not imported); an icon the cache dropped is loaded again from its kept address (design D7) |
| A failed lookup has no other effect (MODIFIED) | Python awaits the lookup before the update (`src/tv.py:755-759`) | The report no longer waits (design D8); the 10-second rule is replaced by the ADDED requirement below |
| The foreground app is reported without waiting for a lookup (ADDED) | as above | New in the Rust driver (design D8) |
| A failed lookup waits before it is repeated (ADDED) | Python looks an unknown app up at every change (#81; `src/external_metadata.py:202-236`) | D-AM-4 Fix; values of design D7 |
| Only package names are looked up (ADDED) | Python passes any identifier to the scraper (`:183-188`) | New in the Rust driver (design D3) |

## driver-setup (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The option for app names and icons says what it sends (ADDED) | Python's label "Preview feature: Enable external Google Play metadata" says nothing about what is sent (`src/setup_flow.py:671-680`) | New (design D9); all 15 languages of the SDK |

## driver-runtime (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The driver only contacts what the user configured (MODIFIED) | Python downloads icons from `play-lh.googleusercontent.com` (`src/external_metadata.py:97-104`), a host other than the store | Names the image server (design D4) |

## Coverage of `app-metadata`

| Requirement | Covered by |
|---|---|
| Nothing is looked up unless the option is enabled | design D3; test with the SDK's test client with the fake server (task 5.2) |
| Name and icon are looked up by package identifier | design D3–D6, D8 |
| The icon of the app is shown while there is no artwork | design D2, D8 |
| What was found is kept | design D7 |
| A failed lookup has no other effect | design D5–D8 |
| The Android TV image comes with the driver | design D2 (D-AM-5) |
| Image data is not written to the log | the SDK's `Image` and `Artwork` print no bytes; design FMA |
