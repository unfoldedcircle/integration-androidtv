# Traceability

Evidence for the requirements this change adds, and how M6b covers the Google Cast requirements
of the capabilities it completes. The Python driver is `main` at `7a498bb` (0.10.1). The SDK is
`integration-rust-sdk` at `3dea021`. The Rust driver is `rust` at `f378ac6`.

## cast-media-info (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| Google Cast information belongs to the app it started with (ADDED) | #76, #149: media of the app before stays after a switch. Python takes every media status (`src/tv.py:986-1063`) and clears only on home screen and screensaver | D-CI-3, D-MP-7 Fix (design D7) |
| A position that does not follow is reported at once (ADDED) | Python reports a jump only with the next 30 s interval (`src/tv.py:1027-1035`) | D-CI-4 Fix; threshold 5 s (design D8) |
| Media that loads is shown as buffering (ADDED) | #324, with the messages of a Google TV Streamer: YouTube plays at rate 0 for 1 to 2 s after a seek. Python ignored the rate | Fix (design, Deviations) |
| Media the user left is cleared (ADDED) | #149: YouTube reported nothing for 40 s after the back button, and answered IDLE when asked. Python asked only at the join | Fix (design, Deviations; `cast-client` "An app that plays is asked for its media status") |
| A Google Cast connection that ends is cleared (ADDED) | Python never clears on a disconnect, and Cast is not re-opened until the TV is switched off and on (`src/tv.py:592-628`) | D-CI-1 Fix, with the immediate reconnect of D-CL-5 (design D3, D10) |

| The artwork is the first image Google Cast reports (MODIFIED) | Python passes the address on, and the Remote loads it; a server the Remote cannot reach shows no image (#79; `src/tv.py:1043-1061`) | Maintainer decision 2026-12-17 on #241: through the SDK's artwork; the driver hands the address over unchanged, so D-CI-5 stays for the driver (design D11) |
| Large Plex artwork is requested smaller (MODIFIED) | `src/external_metadata.py:239` (`get_resized_image_url`) | Covered by the SDK's size rules, integration-rust-sdk#180, pinned at `a27ce7a` and checked with a Plex address (task 7.3, with M7) |

## driver-runtime (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The driver only contacts what the user configured (MODIFIED) | With the artwork through the SDK, the driver loads the media images Google Cast reports | Maintainer decision 2026-12-17 on #241; M7 modifies the same requirement, and the change archived second keeps both sentences (design D11) |

## power-and-volume (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The volume through Google Cast is reported as Google Cast reports it (ADDED) | Python reports only the remote protocol's level, and with the option the first value is a fraction (`src/tv.py:384-391`, `:827-831`) | D-PV-5 Fix (design D9) |
| Volume commands fall back to keys when Google Cast cannot change the volume (ADDED) | M6a's open question on `controlType` `fixed`; Python sends SET_VOLUME whatever the receiver reports (`src/tv.py:1112-1159`) | New (design D3, D9) |
| Mute toggle follows the mute state Google Cast reports (ADDED) | Python toggles its own idea of the state (`src/tv.py:1148-1159`) | D-PV-3 Fix (design D4) |
| Volume steps through Google Cast add up (ADDED) | Python computes each step from the last receiver status, and a second step before the answer is lost (`src/tv.py:1112-1149`; pychromecast `__init__.py:469-489`) | New (design D4) |

## Coverage of the capabilities M6b completes

Every requirement below is taken over from the baseline as it stands.

### cast-media-info

| Requirement | Covered by | Evidence of the Python driver |
|---|---|---|
| Google Cast is only used when the option is enabled | M3a's machine; M6b passes the option (D2) and connects to port 8009 (D1) | `src/tv.py:592-621` |
| Google Cast follows the remote connection | M3a's machine (D8); M6b executes it (D2) | `src/tv.py:588-589`, `:805-809` |
| Google Cast never blocks the remote control | Separate attempt future, 10 s (D2, Risks) | `src/tv.py:592-621` (executor thread) |
| Media information is taken from Google Cast | D6 | `src/tv.py:986-1025`, `:376-382` |
| Partial reports of Google Cast keep what is known | M6a's merge (D-CI-7); D6 | `pychromecast` `controllers/media.py:307-339` |
| Only the current Google Cast session is reported | M6a's filter; D7 | #76, #149 |
| The media type is taken from Google Cast | D6 (D-MP-2) | `src/tv.py:108-113`, `:1036-1041` |
| The playback state is taken from Google Cast | D9 (D-CI-2) | `src/tv.py:115-121`, `:986-997` |
| The position is reported at intervals | D8 | `src/tv.py:1027-1035` |
| The artwork is the first image Google Cast reports | D11, through the SDK's artwork, wired with M7 (task 6.5) | `src/tv.py:1043-1061` |
| Large Plex artwork is requested smaller | Covered: the SDK's built-in Plex rule, checked in `tests/cast.rs` (task 7.3) | `src/external_metadata.py:239` |
| Seeking uses Google Cast | D4, D5; the playback state is kept by M6a (D-CI-8) | `src/tv.py:1101-1110` |

### power-and-volume (Google Cast part)

| Requirement | Covered by | Evidence of the Python driver |
|---|---|---|
| Google Cast volume changes the volume by a step | D3, D4, D5 | `src/tv.py:1112-1149` |
| Volume commands fall back to keys | D3 (`CastVolumeOrKey` at the gate) | `src/tv.py:1114-1131` |
| Setting a volume needs Google Cast | D3 (`CastVolume`), D5 | `src/tv.py:1161-1173` |
| Volume and mute are reported | M3c; with Cast volume D9 | `src/tv.py:827-831` |
| A failed Google Cast command is an error | D4 | `src/tv.py:1125-1127`, `:1171-1173` |

### media-player-entity (Google Cast part)

| Requirement | Covered by |
|---|---|
| Google Cast media information adds features / Google Cast volume adds the volume feature | M3c (D2); unchanged |
| The entity reports its attributes | M3c, with the Cast attributes and `media_type` from D6 |
| The state follows the TV | M3c, refined by D9 |
| Only changes are reported | the SDK; the position with its time (D8) |
| Media information does not outlive what it describes | M3c for home screen and screensaver; D7 for a switch between apps |
