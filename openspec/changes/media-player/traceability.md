# Traceability

Evidence for the requirements this change adds, and how the build of M3c covers the requirements
of the capabilities it implements. The Python driver is `main` at `7a498bb` (0.10.1); the SDK is
`integration-rust-sdk` at `3dea021`; the Rust driver is `rust` at `9570f06`.

## command-mapping (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| A long press is ended before the driver disconnects (ADDED) | Python sends `END_LONG` 0.8 s after `START_LONG` inside the command (`src/tv.py:938-951`) and never for a `BEGIN`; a disconnect meanwhile leaves the key held; ADR 0009 item 4; M3d's `remote-entity` "A started long press is always ended" | New in the Rust driver (design D7); D-CM-5a stays deferred for everything else |
| A simple command with a name the Remote does not accept is left out (ADDED) | SDK `entity/rules.rs:115-132` refuses the whole entity for one invalid name; Python passes the profile's list unchecked (`src/media_player.py:36-37`) | New in the Rust driver (design D2) |

## Coverage of the implemented capabilities

"M3c" means the build of this change meets the requirement; "M6b" and "M7" name the change that
completes it. Every requirement is taken over from the baseline as it stands.

### media-player-entity

| Requirement | Covered by | Evidence of the Python driver |
|---|---|---|
| Every configured TV has one media-player entity | M3c (design D2) | `src/config.py:23-28`, `src/media_player.py:33-40` |
| Google Cast media information adds features | M3c: the features per option and TV (D2, D-MP-1) | `src/profiles.py:76-84`, `:259-261` |
| Google Cast volume adds the volume feature | M3c (D2, D-PV-4) | `src/profiles.py:168` (built-in default) |
| The entity reports its attributes | M3c: `state`, `muted`, `source`, `source_list`, `media_title`, `volume`, cleared media; M6b: the Google Cast attributes, `media_type` (D-MP-2) | `src/media_player.py:94-106` |
| The state follows the TV | M3c (D9, D-MP-3, D-MP-4); M6b refines it with playback | `src/tv.py:715-799`, `:805-816` |
| The state is known as soon as the Remote uses the entity | M3c with the SDK's kept attributes and M3a's link (D9, D-MP-5) | `src/driver.py:99-113` |
| Only changes are reported | M3c through the SDK (D10); M6b sends the position with its time | `src/media_player.py:85-115` |
| The title shows the app when nothing else is known | M3c for the title; M7 for the image | `src/tv.py:771-795` |
| Media information does not outlive what it describes | M3c for home screen and screensaver; M6b for the Google Cast part (D-MP-7) | `src/tv.py:720-733` |
| Commands with parameters are checked | M3c through the SDK's checks (D8, D-MP-8) | `src/media_player.py:68-81` |

### command-mapping

| Requirement | Covered by | Evidence of the Python driver |
|---|---|---|
| A device profile is selected by manufacturer and model | M3c (D3, D-CM-1, D-CM-2) | `src/profiles.py:204`, `:227-263` |
| The default profile is used when no profile matches | M3c (D3, D-CM-3) | `src/profiles.py:162-195`, `:220-221` |
| Profiles are data that ship with the driver | M3c: files in the configuration directory (D3, D-CM-10, D-PK-1) | `src/driver.py:418-419` |
| Profile file format | M3c (D3) | `src/profiles.py:213-219`, `:281-290` |
| A key code is a name or a number | M3c (D3, a string is a name) | `src/profiles.py:101-102` |
| Faulty profile data does not stop the driver | M3c (D3) | `src/profiles.py:223-224`, `:288-289` |
| The profile defines the features and simple commands of the entity | M3c (D2) | `src/media_player.py:36-40` |
| A command is resolved in a fixed order | M3c (D5, D-CM-4 checked) | `src/profiles.py:119-143` |
| An unknown command is rejected | M3c (D8) | `src/tv.py:873-881` |
| Built-in mapping of playback, navigation, TV, power and volume commands | M3c (D5) | `src/profiles.py:25-74` |
| Key press actions | M3c (D6, D7), 0.8 s; M3d makes the duration a per-TV option | `src/tv.py:938-951` |
| The result of a command tells whether it was sent | M3c through M3a's gate and the sequencer (D7, D8) | `src/tv.py:140-160` |
| Profiles are shipped for known device families | M3c: the six files of `config/profiles/` | `config/profiles/` |

### power-and-volume

| Requirement | Covered by | Evidence of the Python driver |
|---|---|---|
| On and off only press the power key when needed | M3c (D6, D-PV-1) | `src/tv.py:883-902` |
| Toggle always presses the power key | M3c (D6) | `src/profiles.py:28` |
| On and off need a connection | M3c: the `Check` step (D6) | `src/tv.py:140-148` |
| The power state is reported by the TV | M3c (D9) | `src/tv.py:805-816` |
| Volume commands press the volume keys | M3c (D6); one press per command, the volume step is not used for keys | `src/tv.py:1128`, `:1146`, `:1159` |
| Google Cast volume changes the volume by a step | M6b | `src/tv.py:1112-1126` |
| Volume commands fall back to keys | M3c: always keys until M6b | `src/tv.py:1114-1115` |
| Setting a volume needs Google Cast | M3c answers 503; M6b sets it | `src/tv.py:1161-1173` |
| Volume and mute are reported | M3c (D9, D-PV-5) | `src/tv.py:827-832` |
| A TV without a volume range reports no volume | M3c when the TV never reported a range; a range that disappears keeps the last value, a known limitation of the Integration API (D9) | `src/tv.py:831` |
| A failed Google Cast command is an error | M6b | `src/tv.py:1124-1126` |

### app-launching

| Requirement | Covered by | Evidence of the Python driver |
|---|---|---|
| The entity offers a list of apps as sources | M3c (D2, D4, D-AL-1) | `src/tv.py:847-854` |
| Built-in apps | M3c: `config/apps.json` (D4, D-AL-2, D-AL-4) | `src/apps.py:23-55` |
| A selected source is resolved in a fixed order | M3c (D4) | `src/tv.py:904-915` |
| Any link or package identifier can be opened | M3c (D4; the protocol crate's `app_link`) | `src/tv.py:915`, `:956-959` |
| TV inputs can be selected by name | M3c (D4, D-AL-5) | `src/inputs.py:8`, `src/tv.py:961-969` |
| The result of a selection tells whether it was sent | M3c (D8, D-AL-6) | `src/tv.py:956-959` |
| The foreground app is reported as the source | M3c (D9) | `src/tv.py:822-825` |
| The foreground app is named in a fixed order | M3c without the internet step; M7 adds it | `src/tv.py:741-771` |
| A foreground app of the source list has the name of the list | M3c (D4, D-AL-4) | `src/apps.py:24`, `:60` |
| Known package identifiers | M3c: `config/apps.json` | `src/apps.py:60-107` |
| Known name parts | M3c: `config/apps.json` (D-AL-7) | `src/apps.py:112-122` |
| Home screen and screensaver are recognised | M3c (D4, D-AL-8) | `src/apps.py:4-21` |
