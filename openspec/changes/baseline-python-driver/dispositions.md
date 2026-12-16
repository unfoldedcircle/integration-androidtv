# Dispositions

Every known defect, quirk and open request that touches a baseline capability, with a decision.

| Decision | Meaning |
|---|---|
| **Keep** | The Rust driver behaves as the Python driver does. The baseline states that behaviour. |
| **Fix** | The baseline states the intended behaviour; the Rust driver implements it. The row says what the Python driver does instead. |
| **Defer** | Not part of the migration. Stays an issue for after the cutover. |
| **Drop** | The behaviour is not carried over. |
| **Open** | Needs a decision by the maintainers before the batch is approved. |

## command-mapping

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-CM-1 | Order in which profiles are tried | File names are sorted with upper and lower case swapped, so `default.json` and `onn_…` sort before `DUNE…`, `Google…`, `NVIDIA…`, `TPV…`; the first match wins. | **Fix**: the most specific match wins (D-CM-2); among equals, plain ascending order of the profile name. | — |
| D-CM-2 | A profile for a whole manufacturer can hide a profile for one model | The first match wins. A profile without a model that sorts before a profile of the same manufacturer with a model is always used. | **Fix** (maintainer, 2026-12-16): a profile that names a model wins over one that does not. | No shipped profile is affected. |
| D-CM-3 | Built-in and shipped default profile differ | The built-in default has the `volume` feature and no `context_menu`, `settings`, `search`; the shipped `default.json`, which replaces it, is the other way round and adds simple commands. | **Keep** | The built-in one is only used when the profile files are missing. The baseline does not list the features of either; they are data. |
| D-CM-4 | Case of command names | Profile entries match by exact name; the built-in mapping ignores case (`PLAY_PAUSE` works). | **Keep** | The SDK parses media-player commands itself; whether a differently cased name still reaches the driver is checked in the design of M3. If it does not, this becomes a spec delta there. |
| D-CM-5 | Long press blocks the command | The command is answered only after the 0.8 s hold. | **Keep** | The SDK runs the commands of a device one after the other with a 10 s limit; 0.8 s fits. |
| D-CM-5a | Native press-and-hold | `BEGIN` and `END` exist as actions, but nothing releases a key that was never ended, and on SHIELD the action keeps running after the release (PR 90). | **Defer** (#23, #91, #98, PR 90) | `BEGIN` and `END` are kept as profile actions, as specified. |
| D-CM-6 | Result when the connection state is unknown | Besides "not connected" and "pairing rejected", a few internal states (for example during initial start) also give "service unavailable". | **Keep** | The baseline folds them into "no usable connection". |
| D-CM-7 | Short press dropped after a long-press macro (#48) | Reported; cause unknown, may be in the Remote. | **Defer** | To be re-tested with the Rust driver; no requirement. |
| D-CM-8 | Vendor buttons without a key code (#167, T#827) | Cannot be sent. | **Defer** | Protocol limit. |
| D-CM-9 | Commands for single letters or text (#163, PR 69, PR 164) | Letters are simple commands of the shipped default profile (`KEYCODE_A` …); text input is not offered. | **Keep** letters as profile data; text input **Defer** (T#808). | — |
| D-CM-10 | Who can change profiles | Read from the `profiles` directory of the configuration directory; documented as files a user can change. | **Fix** (maintainer, 2026-12-16): a user has no access to files on the Remote. Profiles are data that ship with the driver, changed by a release or a custom archive. Files or built into the program: M3 (D-PK-1). | — |

## connection-lifecycle

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-CL-1 | A command arrives before the Remote reports that it left standby (#108, PR 171) | The command is answered "service unavailable"; the connection starts with the wake-up event. | **Fix, in the SDK** (decided 2026-12-15): no special case in the driver. | The SDK ends standby for a Remote on `exit_standby`, `connect` or any request (its `entity-state` spec), so the request makes the device needed and the driver connects. Still to check in spike S2: the request that ended standby meets a TV that is not connected yet. Whether it is held until the connection is there is SDK behaviour; if it is not, that is an SDK issue, not a workaround here. |
| D-CL-2 | Unsubscribed device stays in memory | Disconnected, listeners removed, object kept. | **Keep** as far as observable: nothing is. | — |
| D-CL-3 | Two retry policies | First connection: 0.75 s × 1.5 up to 30 s, attempt time deducted. After a loss: 0.1 s × 2 up to 30 s (inside `androidtvremote2`). | **Fix** (decided 2026-12-15, values 2026-12-16): one policy, the model of the SDK's connection supervisor: at once first, then about 0.5 s doubling up to 30 s with jitter; at once after a wake and after a connection that was up for 30 s. | Stated in the baseline. |
| D-CL-4 | Entities after setup show "off" until refreshed (`_issues/open_issues.md`) | State of available entities is not refreshed. | **Fix** | Covered by "last known state, or unknown, until the TV reports its state"; a new entity has none. |
| D-CL-5 | Short interruptions | Every loss makes the entities "unavailable" at once; the Remote UI flickers. | **Fix** (001 INV-5) the SDK's way (maintainer, 2026-12-16): entities keep their state during the immediate attempt to reconnect, and become unavailable only when it fails. | Replaces the provisional grace time of 1.5 s of 001. A network that is still down at that attempt still shows a short "unavailable". |
| D-CL-5a | A separate "reconnecting" indication (001 phase 3) | Not implemented; the Integration API has no such state. | **Defer** | — |
| D-CL-6 | Mark is only cleared when an entity is configured | Clearing happens inside the loop over configured entities. | **Fix** | The baseline: cleared when a connection succeeds. |
| D-CL-7 | Transient TLS errors become "pairing required" (001 F10) | The library maps every TLS error to an authentication error, which ends reconnection. | **Fix** | Possible because the Rust driver has its own protocol client. Which alerts TVs really send is a question of spike S1. |
| D-CL-8 | When the search for a new address runs | First connection: instead of every 10th delay. After a loss: after 30 s, then every 30 s. | **Fix** to the second rule for both. | — |
| D-CL-9 | New address taken from a device of the same name (#109) | Matches by name only; identical boxes swap addresses. | **Fix** | Needs the identifier from the certificate of the device found. |
| D-CL-10 | Reconnection can end silently (001 F11, #40) | An unexpected error in the library's reconnect task ends it. | **Fix** | #40 can be closed with the Rust driver. |
| D-CL-11 | Giving up (001 state `UNREACHABLE`) | Only the setup flow limits the total time (20 s / 10 s); at runtime the driver retries without end. | **Keep** | Setup limits are in `device-pairing`. |
| D-CL-12 | Retry after a failed wake-up (PR 112) | Declined: the Remote guarantees a routable network at wake-up. | **Keep** (no special case) | — |
| D-CL-13 | Wiring the state machine into the Python driver (PR 155) | `src/connection_fsm.py` exists with tests but is not used; PR 155 would use it. | **Drop** for the Python driver: PR 155 is parked (decided 2026-12-15). The Rust driver gets an explicit state machine in M3. | The specification 001 behind it is the source of this capability. |
| D-CL-14 | Entities when no Remote uses the TV | Standby or a disconnect of the Remote makes the entities "unavailable". | **Fix**: they keep their state, as in the SDK; nobody looks at them meanwhile. | — |
| D-CL-15 | When the driver connects | To every configured TV when a Remote connects or wakes up, subscribed or not. | **Fix**: while a Remote uses the TV, as the SDK defines it (awake and subscribed to an entity of the TV). | In practice the same: a Remote subscribes after it connects. |
| D-CL-16 | Who reconnects | Three mechanisms: the driver's connect loop, the reconnect task of `androidtvremote2`, and `pychromecast` with its own threads. They do not know of each other; the class of defects behind #40, F10 and F11. | **Fix** (maintainer, 2026-12-16): one owner per TV for all its connections; a late event of an ended connection changes nothing. | Built as an explicit state machine without I/O, testable without a network, with generations against late events, after the model of `ucr-ws-client` (PLAN §6; ADR in spike S2). |

## device-pairing

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DP-1 | Identity files before the device is known | Pairing uses shared default files that are renamed to the device afterwards; leftovers of an aborted pairing trigger a migration at every start. | **Fix** | The identity belongs to the pairing in progress and is stored with the device on success. Stored formats are in `device-configuration`. |
| D-DP-2 | Setting up a third device fails (T#658) | Reported, cause unknown. | **Defer** (decided 2026-12-15): re-test with the Rust driver before closing. | — |
| D-DP-3 | Error shown for a wrong code | The connection is closed before the error is chosen, which resets the state: a wrong code is reported as "connection refused", and a mistyped code ends the setup. | **Fix**: a mistyped code is caught by its check characters and asked for again (maintainer, 2026-12-16); a code the TV refuses ends the setup with "authorization error". | — |
| D-DP-4 | Connection of the manual-address check is never closed | Stays open until the process ends. | **Fix** | — |
| D-DP-5 | A first setup deletes every identity | A setup that is not a reconfiguration removes all devices and all `*.pem` files. | **Fix** in `driver-setup` (batch 3) | Decided with the SDK's standard setup flow. |
| D-DP-6 | Pairing code field prefilled with `000000` | — | **Drop** | Part of the setup screens, batch 3. |
| D-DP-7 | Connection after pairing fails | The setup ends with an error and the new pairing is lost; the user has to pair again. | **Fix** (maintainer, 2026-12-16): the TV is stored with its pairing, and manufacturer, model and voice support are completed at the next connection. | — |

## device-discovery

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DD-1 | Length of a search | Always the full 10 s. | **Keep** (decided 2026-12-15): 10 s as the limit; whether the SDK's discovery can end earlier is for M4. | — |
| D-DD-2 | Duplicates | A TV that answers twice is listed twice. | **Fix** | — |
| D-DD-3 | Address family | The first address zeroconf returns; IPv4 comes first there. | **Keep**, stated as "IPv4 preferred". | Inferred; confirm in M4. |
| D-DD-4 | Configured TVs in the result | Hidden when adding a device, unless marked as needing pairing. | **Fix**: always hidden when adding; pairing again is its own action (D-DS-14). | Specified in `driver-setup`. |

## driver-setup

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DS-1 | Screens and field identifiers | Own screens: configuration mode (`choice`, `action`), discovery (`address`), device choice, pairing code, reconfigure. | **Fix** in M4: the SDK's standard setup flow, with additional screens only where needed (decided 2026-12-15). | The baseline does not specify screens, but it must not contradict the standard flow (maintainer, 2026-12-16): it was checked against the SDK at `b4295f0` (D-DS-11 to D-DS-16). M4 adds backup and restore, which do not exist today, as its own requirements. |
| D-DS-2 | A new setup deletes the configuration | A setup that is not a reconfiguration removes every TV and every `*.pem` file before it asks anything. | **Fix** (decided 2026-12-15) in M4 to what the SDK's standard flow does for a first setup and for a reset: the configured TVs are replaced only when the new TV is paired; an aborted setup keeps them. | Stated in the baseline ("A new TV replaces the configuration only when it is paired"). |
| D-DS-3 | How a found TV is matched with a configured one | By name or address. A configured TV with a new address and a changed name is offered as new; two TVs of the same name hide each other. | **Fix**: by identifier. The SDK's standard flow hides a found TV whose identifier matches a configured one, and refuses a paired TV that turns out to be configured. M4 decides how the identifier of a found TV is learned before pairing. | Related to #109. |
| D-DS-4 | Voice enabled for a TV that does not support it | When adding, voice is stored only if the TV supports it. When configuring, it is stored as chosen; the entity is still only offered when the TV supports voice. | **Keep** as observable. | The entity is specified in batch 5. |
| D-DS-5 | Changed options take effect | The entities are removed and created again; the TV is not connected again until the next subscription or wake-up (inferred from the code). | **Fix** | — |
| D-DS-6 | Texts and languages (#9) | Titles and labels are literals in the code, in English, German and partly French, with one wrong French label; the texts of `driver.json` are in the same three languages. Any other language gets English. | **Fix** in M4 (decided 2026-12-15): every text for a user comes from catalogs outside the code, one per language, in ICU MessageFormat, in a form a translation service exchanges; every language of the Remote can be served, English where a translation is missing. | The SDK does the same for its own texts (its ADR 0009: JSON catalogs, 15 languages of the Remote, SimpleLocalize). The driver uses the SDK's catalog support and does not write a formatter. The baseline specifies the goal, not the three languages of today. |
| D-DS-7 | Waits of one second before answers | Workaround for the web configurator not picking up the first answer. | **Drop** | Re-test with the SDK; an SDK matter if still needed. |
| D-DS-8 | Time limits of the setup (PR 68) | The Remote ends a screen after 3 minutes and a setup after 5. | **Keep** as a constraint; not a requirement of the driver. | — |
| D-DS-9 | Option `enable_ime` (#13) | Not offered; always on. | **Defer** | — |
| D-DS-10 | Entities are not added automatically after setup (#86) | By design of the Remote. | **Drop** (closed as not planned). | — |
| D-DS-11 | Entering an address | Offered on the first page of every new setup; empty means search. | **Fix** (maintainer, 2026-12-16): only in the advanced setup, as the SDK's standard flow offers it. | `device-discovery` follows. |
| D-DS-12 | Options of a TV | Google Cast, Google Cast volume, internet metadata and voice are offered with the choice of the TV in every setup, labelled "Preview feature"; the volume step, used only by Google Cast volume, is offered next to them. | **Fix** (maintainer, 2026-12-16): all options, the volume step with Google Cast volume, only in the advanced setup, still marked as preview; a normal setup stores a new TV with the defaults and shows no settings page, so "configure" is offered only in the advanced setup. A setup that does not show an option keeps its value. | Google Cast media information is the candidate to move to the normal setup once M6 has passed the device tests. |
| D-DS-13 | A search that finds nothing | The setup ends with the error "not found". | **Fix**: the setup says so, says how to make the TV findable and searches again, as the SDK's standard flow does. | `device-discovery` follows. |
| D-DS-14 | Pairing a configured TV again | A TV marked as needing pairing is offered again when a TV is added. | **Fix**: an own action "pair again" for the chosen TV in the menu. The SDK's standard flow never offers a configured TV when adding, and offers own menu actions for this. | `device-pairing` follows. |
| D-DS-15 | How a configured TV is shown in the list | Name, identifier, manufacturer and model, with `!` before a TV that needs pairing. | **Open**: the SDK's standard flow (`b4295f0`) labels a configured device as name and identifier, with nothing a driver can add. The baseline states that. Whether a TV that needs attention (here: pairing again) is marked comes back with an SDK change: a per-device hint on the device page (integration-rust-sdk#166). | Without the mark the user learns of a needed pairing from the unavailable entity and the log. |
| D-DS-16 | Removing a TV that was removed meanwhile | Ends the setup with "other". | **Drop** as a requirement: the SDK runs one setup at a time and chooses from the stored TVs. | — |

## device-configuration

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DC-1 | Where the identity is stored | In two files per TV next to the device list. | **Fix** in M3 (decided 2026-12-15): the identity is part of the stored TV, so a backup of the setup carries the pairing. | Stated in the baseline. The backup text then holds secrets; M4 says so in the setup and the docs. |
| D-DC-2 | Removing a TV is stored by the setup flow, not by the configuration | `remove()` does not write; the caller has to. | **Drop** as an item: not observable, and the SDK's device store owns every write. | — |
| D-DC-3 | Format after the upgrade | — | **Fix** in M3 (decided 2026-12-15): the Python configuration is imported once into the SDK's device store when the driver has none of its own; the Python files are left unchanged, so a downgrade stays possible. | Stated in the baseline. The "known form" requirements are the import contract. The import does not depend on the driver identifier (PLAN, decisions of the baseline review). |
| D-DC-4 | Shared identity files that are leftovers | Files of an aborted pairing look like the files of a single-device version and trigger the completion at every start. | **Fix** | Follows from D-DP-1: a pairing in progress no longer writes shared files. |
| D-DC-5 | Completing device information at start | Runs before the driver accepts connections and waits up to about 20 seconds per unreachable TV; also resets the internet metadata option to off. | **Fix** | The baseline: completed on connection, never delaying the start. |
| D-DC-6 | Local experiments with more members (`backoff_*`) | Not in a released version. | **Keep**: ignored like any unknown member. | — |
| D-DC-7 | Writing the device list | `config.json` is written in place; a power loss during the write can leave a damaged file, and with it every TV and its pairing lost. | **Fix**: the stored TVs are replaced as a whole (the SDK's device store does this). | — |
| D-DC-8 | Unreadable configuration | The driver starts without TVs, and the next setup overwrites the file. | **Fix** (maintainer, 2026-12-16): the driver starts without TVs, logs the reason and keeps the unreadable file under another name, so that no setup overwrites it; done in the driver, since the SDK's device store reports the error and leaves the decision to the driver. A damaged Python device list is not imported and not changed. | A user has no access to the files on the Remote: the kept file is for support and diagnosis, and the user's way back is a backup restored in the setup. |

## media-player-entity

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-MP-1 | Google Cast features leak to other TVs | The features are appended to a list that TVs with the same profile share. Once one TV has the option, every TV with that profile shows the seven features, and each further TV with the option appends them once more. | **Fix** | Only visible with more than one TV. |
| D-MP-2 | `media_type` is never sent | The value is set from Google Cast, but it is not in the list of attributes that are passed on as changes; the Remote only sees the initial empty value. | **Fix** | Detail in batch 5. |
| D-MP-3 | Every app in the foreground is `PLAYING` | Without Google Cast the driver cannot know whether something plays; any app that is neither home screen nor screensaver is reported as `PLAYING`. | **Keep** (decided 2026-12-15). `ON` would be more honest, but the Remote shows the media controls for `PLAYING`, and users' pages rely on it. | The plan asks for a decision in this stage. |
| D-MP-4 | State after switching on | The power report sets `ON` even when an app is in the foreground; the state becomes `PLAYING` only with the next app report. A power report "off" for a TV on the home screen is sent as `OFF` correctly. | **Fix**: when on, the state follows the foreground app at once. | — |
| D-MP-5 | State at subscription | Only `ON`, `OFF` or `UNAVAILABLE` from the power state; the state by app follows with the next report of the TV. After a connection, `UNKNOWN` until then. | **Fix**: the state the driver already knows is reported, the last known one while not connected; `UNAVAILABLE` only after a failed attempt (`connection-lifecycle`). | — |
| D-MP-6 | Why the app name is also the title | Marked as a question in the code. It gives the media widget of the Remote a text when no media information exists. | **Keep** | — |
| D-MP-7 | Media information of the app before stays (#76, #149) | Home screen and screensaver clear it. A change from one app to another keeps title, artist, album and image that came from Google Cast, until Google Cast reports something else. Regression reported for 0.8.5. | **Fix** in M6 | The Google Cast part is specified in batch 5. |
| D-MP-8 | `volume` and `seek` without parameters | Raise an error inside the driver instead of answering "bad request". The range of `volume` is only checked when Google Cast is connected. | **Fix** | The SDK checks parameters before the driver sees the command; to be confirmed in M3. |
| D-MP-9 | Seek rejected in the web configurator (#104) | Not a driver defect; confirmed as a defect of the web configurator. | **Drop** from the migration; stays with the Remote. | — |
| D-MP-10 | Attributes without a value | Sent as an empty text, positions and durations as `0`. | **Fix**: cleared, without a value, as the SDK sends it. | A Remote can tell "no title" from an empty one. |

## app-launching

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-AL-1 | The source list is missing after setup (#78) | The list is sent when the connection is established and is not part of the entity as it is created, so it is lost when the entity is configured later. A restart helps. | **Fix**: the list is part of the entity from the start. | — |
| D-AL-2 | The app tables are part of the program (#50, #162, PR requests for single apps) | Adding an app needs a release. | **Fix** the form, **Defer** the feature: in the Rust driver the three tables are data files shipped with the driver, like the profiles; letting a user add or upload apps (#50) stays for after the cutover. Requests for single apps (#162) are data changes and can go into the Python driver too. | The baseline specifies the content of the tables as shipped today. |
| D-AL-3 | Reading the installed apps (#59, #49, PR 77) | Not possible with the remote protocol; would need the SHIELD TCP protocol or ADB. | **Defer** | Out of scope of the migration (plan, section 7). |
| D-AL-4 | Names in the lists differ | The source list says `Youtube`, `Arte`, `Ziggo`, `1und1`; the reported source says `YouTube`, `ARTE`, `Ziggo GO TV`, `1und1 TV`. The Remote cannot mark the running app in its list. Selection is case sensitive. | **Fix** (decided 2026-12-15, form 2026-12-16): selection ignores case, so buttons stored with `Youtube` or `Arte` keep working; the source list says `YouTube` and `ARTE`; the apps are reported as `Ziggo` and `1und1`, the names of the source list, which stored buttons hold. | — |
| D-AL-5 | Inputs are a "test function" | Selectable by name but not listed; most keys only work on TVs, not on streaming boxes. The same keys can be put on buttons through a profile. | **Keep** | — |
| D-AL-6 | A link the TV cannot open | Answered "ok"; nothing happens on the TV. | **Keep** | Protocol limit. |
| D-AL-7 | Name parts match too much | `apple` names Apple Music variants and any other package with "apple" in it `Apple TV`; `videomanager` names forks of SmartTube `YouTube`. | **Keep** | Data; corrected by entries in the table of identifiers. |
| D-AL-8 | Home screens of other launchers | Four launchers and two screensavers are known. Any other launcher counts as an app and is reported as `PLAYING`; `com.spocky.projengmenu` has no name and shows its identifier. | **Keep** as data; a name for the Projectivity launcher is added. | — |

## power-and-volume

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-PV-1 | Power state not yet known | Right after connecting, before the TV reported its power state, `on` sends the power key and `off` does nothing. | **Keep** | The window is short; the TV reports its state as part of connecting. |
| D-PV-2 | Switching on a TV that is not reachable | No Wake-on-LAN. A TV that closes its connection when off cannot be switched on. | **Keep**; Wake-on-LAN **Defer**. | Most Android TVs keep the connection in standby. |
| D-PV-3 | Mute through Google Cast | The driver toggles its own idea of the mute state, which the TV's reports overwrite; the two can disagree, and the command then does nothing audible. | **Fix**: toggles the state Google Cast reports. | M6. |
| D-PV-4 | The `volume` feature is offered without Google Cast | The built-in default profile has the feature; the shipped profiles do not (D-CM-3). The command works with a Google Cast connection even when the option "Google Cast volume" is off, and answers "service unavailable" otherwise. | **Fix** (decided 2026-12-15): the feature is offered exactly when the option "Google Cast volume" is enabled, and the command follows the option. | Changes what the entity offers; needs a decision. |
| D-PV-5 | Reported volume is not a percentage | The level the TV reports is passed on as it is (for example 10 of 25 shows as 10). With the option "Google Cast volume" the first value is a fraction from 0 to 1. Volume changes reported by Google Cast are not passed on. A TV whose sound an external audio system controls reports 0 of 0, shown as 0. | **Fix**: always a percentage; no value when the TV reports no range. | — |
| D-PV-6 | Volume control beyond up, down and mute toggle | Key presses only; Google Cast volume where enabled. | **Defer**: needs further investigation, maybe in the future. The protocol is only known to accept the volume keys. The TV reports level, maximum and mute state, so separate mute and unmute, and a level set by stepping the keys, could be built on the reports. Two protocol messages (`remote_set_volume_level`, `remote_adjust_volume_level`) are not known to set the volume; no known client sends them (2026-12-16). | A device test could try them. Not part of parity. |

## cast-media-info

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-CI-1 | A lost Google Cast connection is not re-established | It is opened when the remote connection is established and when the TV reports "on". When it is lost in between, media information stops and the volume commands fall back to keys until the TV is switched off and on ("Google cast sometimes disconnects"); `pychromecast` is used with `tries=1`. | **Fix** in M6: re-established by the owner of the TV's connections with the retry policy of `connection-lifecycle` (ADR 0003). | It must not affect the remote connection. |
| D-CI-2 | The app report and Google Cast disagree about the state | An app report always sets `PLAYING`, also when Google Cast reported `PAUSED` a moment ago; a Google Cast report "idle" sets `ON` while an app is in the foreground. The last report wins. | **Fix** (decided 2026-12-15): while Google Cast reports a playback state for the app in the foreground, that state is shown; otherwise the state by app (D-MP-3). | Depends on the decision on D-MP-3. |
| D-CI-3 | Media information of the app before (#76, #149) | See D-MP-7. | **Fix** in M6 | — |
| D-CI-4 | Position after seeking | A jump of the position is only reported with the next interval of 30 seconds, unless the playback state changes. | **Fix**: a position that differs from the expected one by more than a few seconds is reported at once. | The threshold is a design value of M6. |
| D-CI-5 | Artwork the Remote cannot load (#79, #81) | The address is passed on; a Plex server with a self-signed certificate or an address the Remote cannot reach shows no image. Earlier versions downloaded the image and retried without limit (#81). | **Keep** (maintainer, 2026-12-16): the address is passed on, the Remote loads it. Loading it through the SDK's artwork store (SDK ADR 0011) was considered and not chosen. #81 no longer applies to artwork; for icons see D-AM-4. | — |
| D-CI-6 | Which Rust crate speaks Google Cast | `pychromecast`, with its own threads. | Spike S4 (2026-12-16): no existing crate fits; an own minimal passive client behind an own trait, ADR 0004. | Not a baseline matter. |
| D-CI-7 | Partial reports of Google Cast | `pychromecast` merges a report without media into what it knows. | **Keep** as a requirement: a report without the media keeps the known media information. | Found in spike S4: a client that does not merge clears the display at every position report. |
| D-CI-8 | Seeking starts playback | `pychromecast` sends every seek with `resumeState: PLAYBACK_START`, so seeking in a paused video starts it. | **Fix**: seeking keeps the playback state. | Found in spike S4; to confirm on a device. |

## app-metadata

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-AM-1 | How the store is read | By reading the web page of the Google Play store with `google-play-scraper`; there is no official interface. Language and country are the defaults of that library (English, US). | **Keep** the source; the way to read it is decided in M7. | Fragile by nature: a change of the page breaks the lookup. The baseline makes that harmless (failed lookup). |
| D-AM-2 | Icon wins over the Android TV image only with the option | Without the option the image is always the Android TV image when there is no artwork. | **Keep** | — |
| D-AM-3 | What is kept never expires | `external_cache/app_metadata.json` and `external_cache/icons/` in the data directory; never refreshed, never limited in size. | **Keep**; the kept data of the Python driver is not imported, the Rust driver looks the apps up again. | Not part of a backup. |
| D-AM-4 | Failed lookups are repeated without limit (#81) | An app that is not in the store is looked up at every change to it; the lookup has no time limit of its own besides 10 seconds for the icon. | **Fix**: a failed lookup is remembered for a time and the whole lookup is limited in time. | Values are design values of M7. |
| D-AM-5 | Where the Android TV image lives | `icons/androidtv.png` in the configuration directory, read once at the first connection; a user can replace it. | **Keep** the image; **Drop** that it is a file a user replaces: it is built into the driver. | Not documented as a feature. |
| D-AM-6 | The option is reset by the completion of device information | See D-DC-5. | **Fix** | — |
| D-AM-7 | How icons and the Android TV image reach the Remote | As a PNG of 240 × 240 pixels in a base64 data address inside the attribute. | **Fix**: served by the driver in the form and size the SDK chooses for artwork (SDK ADR 0011: by default a URL on the driver's own port, base64 only by choice); the kept icons stay within the SDK's cache limit. | Spike S6 is answered by the SDK; no own ADR. Depends on the SDK change `media-artwork` (SDK PR #165). |

## voice-assistant

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-VA-1 | Entity for a TV that turns out not to support voice | At start the support is unknown, so the entity is offered whenever the option is on; it is not withdrawn when the TV then reports no support. | **Keep** | The start then fails with an error event. |
| D-VA-2 | The first attempt fails on SHIELD (#133) | Reported: the voice bar appears, the Remote shows an error after about 2 seconds, the second attempt works. Probably the TV needs longer than 2 seconds to start its voice search the first time. | **Fix** (decided 2026-12-15) in M5 by a time limit found in a device test; the baseline states the intended result. | Cannot be confirmed without the device; if it is a limit of the TV, the requirement is changed by a spec delta. |
| D-VA-3 | Audio is collected and sent at the end | Everything the Remote sends is collected and passed to the TV in one piece after the end, followed by 4096 zero bytes. The TV hears nothing while the user speaks. | **Keep** the result; whether the Rust driver passes audio on as it arrives is decided in the design of M5 with a device test. | The zero bytes are a workaround whose reason is not recorded. |
| D-VA-4 | Two events after an interrupted stream | The error is followed by "finished". | **Fix**: one event. | — |
| D-VA-5 | Sessions are kept per Remote connection and identifier | A session whose audio never arrives stays open on the TV until the same identifier is started again; a second start with another identifier fails with "unexpected error" because the TV allows one session. | **Fix**: a new start of the same Remote replaces the running session (as the SDK does), ending the TV's session first; a session without audio ends at the session timeout and when the Remote disconnects. | Values are design values of M5. |
| D-VA-6 | Voice is a preview | Labelled "Preview feature" in the setup. | **Keep** the label until the device tests of M5 are done. | — |
| D-VA-7 | Name of the voice entity | The English text " Voice Command" is appended in the code, in every language. | **Fix**: the text comes from the catalogs (D-DS-6). The English name stays as it is. | — |
| D-VA-8 | Answers to voice commands | `voice_start` without connection: "service unavailable"; missing parameters and any other command: "bad request"; audio for an unknown session: the error "service unavailable". | **Fix** to the SDK (`voice-assistant` at `b4295f0`): `voice_start` is answered "ok" at once, a session without connection ends with the error "service unavailable"; missing parameters take the SDK's defaults and fall to the audio check; another command: "not implemented"; a second Remote: "service unavailable"; audio for an unknown session is ignored. | — |

## androidtv-remote-protocol

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-RP-1 | TLS versions and ciphers | `androidtvremote2` uses a default `ssl.SSLContext(PROTOCOL_TLS_CLIENT)` with verification off. Since Python 3.10 that means TLS 1.2 at least, only suites with forward secrecy (ECDHE or DHE), no SHA-1 MAC, security level 2 (checked with Python 3.11.9, OpenSSL 3.0.13; 2026-12-16). Every TV that works today speaks TLS 1.2 or 1.3 with modern suites. The Rust driver uses rustls with aws-lc-rs: TLS 1.2 with ECDHE and AES-GCM or ChaCha20, and TLS 1.3. | **Open** until device tests, narrowed (2026-12-16): Python accepts and rustls does not: ECDHE with AES-CBC (SHA-256/384), finite-field DHE, renegotiation started by the TV; possibly a TV key under 2048 bits (rustls checks the handshake signature, OpenSSL's behaviour with verification off is not checked). `atv-probe tls` reports version, suite and key of a TV. | An assumed risk: no TV is known to need any of these. If one does, the TLS library is decided by an ADR; no silent loss of devices. |
| D-RP-2 | Content of a new certificate | Common name and alternative name are the client name; serial number 1000; marked as a certificate authority; valid ten years. | **Keep** what a TV may look at (RSA 2048, SHA-256, common name); the rest is not specified. | An expiry is not checked by TVs as far as known; identities older than ten years are an open point for later. |
| D-RP-3 | Largest message | No limit. | **Fix**: a limit (256 KiB in the spike) protects against a corrupt length. | Largest real message is a voice payload of about 20 KiB. |
| D-RP-4 | Device information the client sends | Fixed values: package name `atvremote`, version `1.0.0`, two fields of unknown meaning set to 1. | **Keep** | The values every known client sends; nothing is gained by changing them. |
| D-RP-5 | Which TLS failure means "pairing needed" | Any TLS error. | **Fix**: a TLS alert of the TV; other TLS failures are connection failures. | Stated in `connection-lifecycle`; the alerts real TVs send are recorded with `atv-probe`. |
| D-RP-6 | Text input and key `text:` | The library can send text to the focused field; the driver does not use it. | **Defer** (D-CM-9) | — |
| D-RP-7 | Secret in the debug log | The library logs every message it sends at debug level, including the pairing secret. | **Fix** | The code itself is logged by the driver nowhere. |
| D-RP-8 | Reconnecting | The library has its own reconnect loop that the driver builds on. | **Drop** from the protocol: reconnecting is defined by `connection-lifecycle` and implemented in the driver (D-CL-3). | — |

## driver-runtime

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-DR-1 | Identifier and name while both drivers exist | `androidtv`, `Android TV` in the source; set by packaging and by the firmware build (D-PK-3). | **Keep**. Until the cutover the archive of the Rust driver is packaged as `androidtv_rs`, "Android TV (Rust preview)", so that it installs next to the Python driver (decided 2026-12-15); M8 switches. | — |
| D-DR-2 | Settings of the integration library | `UC_INTEGRATION_INTERFACE`, `UC_INTEGRATION_HTTP_PORT`, `UC_DISABLE_MDNS_PUBLISH`, `UC_MDNS_LOCAL_HOSTNAME`, `UC_CONFIG_HOME`, `UC_DATA_HOME` are read by the Python library, not by the driver. | **Keep**. The SDK reads the same variables (its `environment-settings` and `mdns-advertisement` specs at `b4295f0`); it fails the start on an invalid address or port, which the baseline now states. A difference is raised with the SDK, not worked around in the driver. | `UC_MDNS_LOCAL_HOSTNAME` is not specified: no known use. |
| D-DR-3 | Default log level | `DEBUG` when `UC_LOG_LEVEL` is not set. | **Fix** (decided 2026-12-15) to `INFO`; debug stays one variable away. | Debug logs of every Remote are what support works with today; the maintainers know whether that is wanted. |
| D-DR-4 | Priorities in the journal | Debug is written as "info" (6) and info as "notice" (5), a workaround for the log system of the Remote. A library that logs under another name (`pychromecast`) keeps its own level. | **Fix** by using the logging of the SDK, which keeps exactly this mapping for every part (its `logging` spec at `b4295f0`: 3, 4, 5, 6 for debug and trace). | The baseline states the mapping. |
| D-DR-5 | A client disconnect disconnects every TV | On the disconnect event of any client all TVs are disconnected, also those another client uses. | **Fix**: defined in `connection-lifecycle` ("nobody needs"); the SDK counts the clients. | — |
| D-DR-6 | Ending the driver | No handling of a termination signal; the process is ended by the system, connections are closed by the operating system. | **Fix** | — |
| D-DR-7 | Changing the log level | Only by `UC_LOG_LEVEL`, which a user cannot set on the Remote. | **Fix**: the advanced setup overrides it and keeps the choice, as the SDK offers; `RUST_LOG` sets levels per part. | Gained with the SDK. |

## packaging-release

| Id | Item | Python driver today | Decision | Note |
|---|---|---|---|---|
| D-PK-1 | Content of `config` in the archive | The whole directory `config` of the repository, which holds the profiles and the icon. | **Keep** the layout. Whether profiles, app tables and the image are files in `config` or built into the executable with files as overrides is decided in M3 (profiles must stay replaceable, see `command-mapping`). | — |
| D-PK-2 | How the executable is built | PyInstaller, one directory with the interpreter and all libraries, built in an aarch64 container. | **Fix**: one static executable built by cross-compilation or on an ARM runner (M1). | The baseline only requires that it runs without anything else. |
| D-PK-3 | Identifier of the built-in driver | The README names `uc_androidtv_driver` as the identifier used in the firmware; `driver.json` says `androidtv`. | **Keep** (answered 2026-12-15): `driver.json` is rewritten when the custom archive is packaged and when the firmware is built; `androidtv` in the source is a safe default for development. The Rust driver keeps a `driver.json` that both builds can rewrite in the same way. | The identifier the firmware build sets is a matter of that build, not of this repository. |
| D-PK-4 | Where the version is stated | `driver.json`. | **Fix**: `Cargo.toml`, with `driver.json` generated or checked against it (decided 2026-12-15). | — |
| D-PK-5 | Checks before a release | Unit tests. Format and lint run in another workflow and do not gate the release. | **Fix**: format, lint and tests gate the release. | Stated in the baseline. |
| D-PK-6 | Development builds while two branches exist | From `main` only. | **Keep** for `main` (Python). Pre-releases of the Rust driver are tagged `v0.20.0-alpha.N` and built from `rust` (decided 2026-12-15); they do not replace `latest`. | — |
| D-PK-7 | How the licence list is made | `pip-licenses` and a script, by hand. | **Fix**: generated from the Cargo dependencies in CI (M1). | Tool choice in M1. |
| D-PK-8 | Other architectures and a container image | Only aarch64 archives; no container image. | **Defer** | Rust makes x86-64 builds cheap; not part of parity. |
| D-PK-9 | Smaller archive by stripping (PR 194) | Open pull request for the PyInstaller build. | **Keep** for the Python driver as its maintainers decide; not carried over: the Rust release build strips its executable. | — |
