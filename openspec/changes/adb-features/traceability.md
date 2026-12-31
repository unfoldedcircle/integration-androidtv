# Traceability

Evidence for the requirements this change adds and modifies. The Python driver (`main` at `7a498bb`)
has no ADB: every requirement here is new in the Rust driver. "Decision n" is a decision of the
maintainers (design Context). `adb-protocol` and `adb-helper` name those changes, their designs, their
notes for this change and their device checks. "Assumed" means that no source and no device showed it
yet.

## adb-mode

| Requirement | Evidence | Disposition |
|---|---|---|
| ADB adds to a TV and takes nothing away | ADR 0011 items 1 and 2; decision 2 | new (design D2, D6) |
| The source list of a TV with ADB holds its inputs and its apps | decision 4; #49, #292; `adb-helper` device checks (18 and 24 apps with names) | new (design D5); device checks 8.2, 9.1 |
| Which inputs are offered | `adb-helper` D5 and its notes (three sources for one input); the reports of Hisense, Sony and Philips in #292 | new (design D5); device check 9.3 |
| The name of an input | `adb-helper` notes ("An input as a source"); the user's labels were seen on a Sony TV (`adb-helper` 8.9) | new (design D5); device check 9.1 |
| Each name of the source list with ADB is unique | `shield-apps` "Each name of a SHIELD's source list is unique" | new, the same rule (design D5) |
| The lists are read at every ADB connection and kept | `adb-helper` (the helper does not report an installation); `shield-apps` D4 (the kept list) | new (design D3, D5) |
| A missing answer takes nothing from the lists | `adb-helper` D5 (three sources for one input); that a TV names no input after its start is assumed | new (design D3, D5) |
| A SHIELD paired for its apps keeps the SHIELD's list | ADR 0010; `shield-apps` D3 to D6 | new (design D5); device check 8.2 |
| A selected source is found in the lists of ADB | `app-launching` "A selected source is resolved in a fixed order"; buttons made before ADB | new (design D6) |
| A stored name is found after its entry changed it | "Each name of the source list with ADB is unique": an installed app changes the name of an input | new (design D6) |
| An input is shown through ADB | #292 (Hisense: the address works, the keys are ignored); decision 3 | new (design D6) |
| An input is asked for in the way its TV needs | `adb-helper` D7 with its reports (#292, #49); ADR 0011 item 1; decision 3 | new (design D6); device check 9.2 |
| An input is selected by its key while ADB is not connected | `app-launching` "TV inputs can be selected by name" | new, the keys of a TV without ADB (design D6) |
| An app is started through ADB | `adb-helper` D7 and #298 (by its activity); `shield-apps` D5 (the fallback) | new (design D6); device check 8.3 |
| A selection sent over ADB has no fallback | `shield-apps` "A sent launch has no fallback" | new, the same rule (design D6) |
| The app in front comes from the newest report | `adb-helper` (the helper looks once a second); `adb-protocol` notes (in standby the last app is still named) | new (design D7); device check 8.6 |
| A home screen that shows for a moment is not reported | `adb-helper` notes (a launcher activity for about a second, SHIELD and onn) | new; 2 s are a choice (design D7); device check 8.6 |
| The input being shown is the source | `adb-protocol` and `adb-helper` notes (the app in front is the same for every input) | new (design D7); device check 9.5 |
| The TV is asked for its input when it can have changed | `adb-helper` notes (the TV does not tell a change of its input; the app in front is the same for every input); that the input app is in front before its input is assumed | new (design D7, Phase 6 deviations); 3 s are a choice |
| What the app in front plays is shown | #49, #292; `adb-helper` D4 and its device checks | new (design D8); device check 8.6 |
| What was shown stays between two titles | #292, the log of a Sony BRAVIA VH1 (YouTube, next video) | new (design D8); device check 8.6 |
| Playback without a title shows the app | `media-player-entity` "The title shows the app when nothing else is known" | new (design D8) |
| Google Cast media comes before ADB media | `cast-media-info`, seek belongs to the session of Google Cast | new; a choice (design D8); device check 8.6 |
| The position is reported when it does not follow | `adb-helper` notes (repeated states); `entities/cast.rs:34` | new, the rule of Google Cast (design D8) |
| ADB adds media features | `media-player-entity` "Google Cast media information adds features" | new (design D8) |
| The images of the apps come from the TV | `adb-helper` device checks (banners, 3 to 61 KB); `shield-apps` D6 (kept with the SDK) | new (design D9) |
| A TV without the helper gets its inputs | ADR 0012; `adb-helper` D8 | new (design D4); no such TV is known: device check 9.4 |
| The helper is started again with a limit | `adb-helper` notes (exit codes 69 and 71, the driver restarts) | new; the delays are assumed (design D3) |
| A helper whose start ends the connection is left out | assumed: no such TV is known | new; 3 connections are a choice (design D3) |

## app-launching, app-metadata, command-mapping (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| The entity offers a list of apps as sources (MODIFIED) | decision 4 | the list of a TV with ADB as the second exception, on the text of `shield-apps` |
| A selected source is resolved in a fixed order (MODIFIED) | decision 4 | ADB's lists after the SHIELD's; the rest unchanged, reworded for its length |
| TV inputs can be selected by name (MODIFIED) | decision 4; #292 (the keys are ignored on a Hisense) | the inputs of a TV with ADB as the exception |
| The result of a selection tells whether it was sent (MODIFIED) | `adb-helper` D7 (what `am start` answers) | the TV's result over ADB as a further exception |
| The foreground app is named in a fixed order (MODIFIED) | `shield-apps` | ADB's name after the SHIELD's |
| The icon of the app is shown while there is no artwork (MODIFIED) | `shield-apps` D6 | the kept image from ADB before the icon |
| Profile file format (MODIFIED) | decision 4; the text of `voice-assistant` | a mapping has a key or an ADB command |
| An ADB command of a profile needs ADB | decision 4; ADR 0011 item 5 | new (design D10) |

## connection-lifecycle (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| ADB is connected while the remote connection is up | ADR 0003, ADR 0011 item 1; `shield-apps` D2 | new (design D2) |
| ADB never makes entities unavailable | ADR 0011 item 2 | new (design D2); device check 8.4 |
| ADB is retried until it answers | #292 (Hisense and Philips: about 6 minutes after a restart) | new (design D2); device check 8.4 |
| ADB in the TV's standby | `adb-protocol` 8.8 (SHIELD: reset after 11 minutes; onn: kept for 15), `adb-helper` 8.11 (SHIELD: kept for 15.5) | new, the rule of Google Cast (design D2); device check 8.7 |
| A TV that does not know the ADB key is not retried | `adb-protocol` error kinds; `connection-lifecycle` "A rejected identity stops the attempts" | new (design D2); device check 8.5 |
| A TV that asks for TLS is not retried at once | decision 1; `adb-protocol` (`TlsRequired`) | new (design D2) |

## device-configuration, device-pairing, driver-setup (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| What is stored for ADB | ADR 0011 item 4; #292 (a TV on port 42481) | new (design D13) |
| Turning ADB off removes what belongs to it | ADR 0012; `adb-helper` (`helper::remove`) | new; the key stays in the TV's list (design D12); device check 8.5 |
| Each TV has its own ADB key | `adb-protocol` Open Questions (left to this change) | new; one per TV (design D13) |
| The key is offered to the TV only in the setup | ADR 0011 item 4 | new (design D2, D11); device check 8.5 |
| ADB is set up in the advanced setup | ADR 0011 item 2; decision 1 (Android 11) | new (design D11); device check 8.1 |
| The setup says what ADB means before it connects | ADR 0011 item 2; #292 (the port) | new (design D11) |
| The user allows the key on the TV | `adb-protocol` 8.3 (a cancelled dialog says nothing) | new; 120 s and 3 dialogs are a choice (design D11); device check 8.1 |
| The setup checks that the TV keeps the key | `crates/atv-probe/README.md` (without the tick the key is allowed for one connection) | new (design D11); device check 8.1 |
| A failed ADB setup says why and changes nothing | `adb-protocol` error kinds | new (design D11) |
| ADB can be turned off | `shield-apps` "A SHIELD's apps can be turned off" | new (design D12); device check 8.5 |
| A TV that does not know the ADB key is marked | `shield-apps` "A SHIELD that forgot the apps pairing is marked"; the 7 days of Android 11 (`adb-protocol` Risks, from AOSP) | new (design D12); device check 8.5 |

## remote-entity (delta)

| Requirement | Evidence | Disposition |
|---|---|---|
| A user can run a shell command on a TV with ADB | decision 4; ADR 0011 item 5; #292 (the audio output) | new (design D10); device check 8.10 |
| The result of a shell command | `adb-protocol` (exit codes) | new (design D10) |
| Shell commands are bounded | `remote-entity` "A remote command is bounded" (8 s) | new (design D10) |
| Shell commands are in the log | decision 6; ADR 0011 item 5 as amended | new (design D10); device check 8.10 |
