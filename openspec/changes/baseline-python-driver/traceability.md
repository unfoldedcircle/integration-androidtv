# Traceability

Where each baseline requirement comes from. Source locations refer to the Python driver at
commit `bb230c3` (0.10.1 plus dependency updates). `#n` is an issue and `PR n` a pull request of
this repository; `T#n` is an issue of `unfoldedcircle/feature-and-bug-tracker`.

A requirement with a disposition differs from what the Python driver does; see
[dispositions.md](dispositions.md).

## command-mapping

| Requirement | Evidence | Disposition |
|---|---|---|
| A device profile is selected by manufacturer and model | `src/profiles.py:204`, `:227-263`; `docs/command_mapping.md` "Device Profile Matching"; #29, #38, PR 34 | D-CM-1, D-CM-2 |
| The default profile is used when no profile matches | `src/profiles.py:162-195`, `:220-221`, `:255-257`; `tests/test_profiles.py` | D-CM-3 |
| Profiles are data that ship with the driver | `src/profiles.py:197-225`; `src/driver.py:418`; PR 66 | D-CM-10 |
| Profile file format | `src/profiles.py:209-219`, `:266-290`; `config/profiles/*.json` | — |
| A key code is a name or a number | `src/profiles.py:98-104`; `src/tv.py:931-945`; PR 43 (numbers, not text) | — |
| Faulty profile data does not stop the driver | `src/profiles.py:223-224`, `:266-290`; `tests/test_profiles.py` | — |
| The profile defines the features and simple commands of the entity | `src/media_player.py:33-40` | — |
| A command is resolved in a fixed order | `src/profiles.py:119-143`; `tests/test_profiles.py`; #27, #42, PR 34 | D-CM-4 |
| An unknown command is rejected | `src/tv.py:873-881`, `:169-171` | — |
| Built-in mapping of playback commands | `src/profiles.py:25-74`; `docs/command_mapping.md` | — |
| Built-in mapping of navigation commands | `src/profiles.py:25-74`; `docs/command_mapping.md`; T#91, T#92 | — |
| Built-in mapping of TV commands | `src/profiles.py:25-74`; #33 (digits) | — |
| Built-in mapping of power and volume keys | `src/profiles.py:26-37`; T#218 | — |
| Key press actions | `src/profiles.py:87-104`; `src/tv.py:74`, `:938-953`; #41, #165, T#90 | D-CM-5 |
| The result of a command tells whether it was sent | `src/tv.py:129-173`; #7, #28, PR 15, PR 36, PR 73 | D-CM-6 |
| Profiles are shipped for known device families | `config/profiles/*.json`; PR 34, 43, 88, 125, 168 | — |

## connection-lifecycle

`001` is `docs/specs/001-connection-lifecycle-state-machine.md`. Its state machine is not used by
the Python driver (nothing imports `src/connection_fsm.py`), so requirements that rest on it alone
have a disposition.

| Requirement | Evidence | Disposition |
|---|---|---|
| The driver connects to a TV while a Remote uses it | `src/driver.py:46-55`, `:77-88`, `:91-113`; PR 26; SDK `device-lifecycle` (a device is wanted) | D-CL-1, D-CL-15 |
| The driver disconnects from a TV nobody uses | `src/driver.py:57-74`, `:122-147`; `src/tv.py:699-713`; 001 INV-7, F4, F5; PR 26 | D-CL-2 |
| There is at most one connection per TV | `src/tv.py:498-508`; 001 INV-2, F1; PR 83, PR 153 | — |
| A connection attempt is limited in time | `src/tv.py:64`, `:530-531`; #11, #40, PR 15 | — |
| Failed attempts are retried with a growing delay | `src/tv.py:66-69`, `:416-422`, `:631-637`; #11, PR 15; SDK `connection-supervisor` | D-CL-3 |
| Some attempts are made at once | `src/tv.py:579`; PR 153; SDK `connection-supervisor` | D-CL-3 |
| A lost connection is re-established | `androidtvremote2` 0.3.3 `androidtv_remote.py:294-323`; `src/tv.py:579`; #40, PR 153 | D-CL-3 |
| Entities are unavailable while a used TV cannot be reached | `src/driver.py:150-182`; `src/util.py:78`; `tests/test_util.py`; SDK `device-lifecycle` | D-CL-4 |
| A short interruption does not make entities unavailable | 001 INV-5, "Grace duration", F3; SDK `device-lifecycle`; maintainer, 2026-12-16 | D-CL-5 |
| A disconnect nobody needs keeps the states | SDK `device-lifecycle`, `connection-supervisor` | D-CL-14 |
| Connected means a usable connection, not a TV that is on | `src/tv.py:483-487`; 001 INV-4; PR 153 | — |
| A rejected identity stops the attempts | `src/tv.py:535-539`, `:570-579`; `src/driver.py:164-170`, `:184-193`; 001 INV-6, F6; PR 36, T#603, T#457 | D-CL-6 |
| Only a rejected identity counts as a pairing problem | 001 F10; `androidtvremote2` 0.3.3 `androidtv_remote.py:272`, `:290` | D-CL-7 |
| A TV with a new address is found again | `src/tv.py:71-72`, `:647-674`, `:677-697`, `:841-844`; `src/driver.py:196`; #10, PR 15, PR 16, PR 153 | D-CL-8 |
| A new address is only taken from the same device | #109 | D-CL-9 |
| One owner governs the connections of a TV | 001 INV-1, INV-2; maintainer, 2026-12-16 | D-CL-16 |
| TVs are connected independently of each other | `src/driver.py:51-54`; #14, PR 35, PR 152 | — |
| Connection failures never stop the driver | `src/tv.py:553-562`, `:672-674`, `:696-697`; 001 F8, F11; #2, #40, PR 5, PR 16 | D-CL-10 |

## device-pairing

| Requirement | Evidence | Disposition |
|---|---|---|
| Each TV is paired with its own identity | `src/config.py:173-216`, `:348-382`; `androidtvremote2` 0.3.3 `certificate_generator.py`; PR 35, #37 | D-DP-1 |
| Pairing one TV does not affect another | PR 35; #14; T#658 | D-DP-2 |
| The client name is unique per Remote | `src/tv.py:206`; #39, T#362, PR 36 | — |
| A TV is paired with the code it shows | `src/setup_flow.py:483-511`, `:513-531`; `androidtvremote2` 0.3.3 `pairing.py` | — |
| A mistyped code is asked for again | `pairing.py:104-111` (the check characters); SDK `device-setup` (a page shown again with a message) | D-DP-3 |
| A code the TV refuses fails the setup with an authorization error | `src/tv.py:446-467`; `src/setup_flow.py:623-631`; `pairing.py:128-130` | D-DP-3 |
| A TV that cannot be reached fails the setup | `src/setup_flow.py:485-487`; `src/tv.py:274-292`; `src/setup_flow.py:623-631` | D-DP-3 |
| An aborted setup leaves nothing behind | `src/setup_flow.py:117-124`, `:551-555` | D-DP-4 |
| A TV is identified by the address in its certificate | `src/tv.py:313-315`; `androidtv_remote.py:28-50`; `src/config.py:23-29` | — |
| What the TV supports is determined after pairing | `src/setup_flow.py:536-570` | D-DP-7 |
| A TV that rejects the pairing can be paired again | `src/setup_flow.py:372-380`; PR 36, T#603 | — |

## device-discovery

| Requirement | Evidence | Disposition |
|---|---|---|
| TVs are found by their service announcement | `src/discover.py:18-73`; `src/setup_flow.py:405`; #12, PR 18 | D-DD-1 |
| A TV is offered once | — (intended; Python does not remove duplicates) | D-DD-2 |
| An IPv4 address is preferred | `src/discover.py` (`parsed_scoped_addresses()[0]`); inferred from the order zeroconf returns addresses in | D-DD-3 |
| A TV can be added by its address | `src/setup_flow.py:339-381`; #12, PR 18 | — |
| A failing search is an empty result | `src/discover.py:70-72`; PR 16 | — |

## driver-setup

The requirements state what a user can do, not the screens: the screens and their field
identifiers change with the SDK's standard setup flow (D-DS-1). They were checked against that
flow at SDK commit `b4295f0` and do not contradict it.

| Requirement | Evidence | Disposition |
|---|---|---|
| The setup starts by explaining what is needed | `driver.json` (`setup_data_schema`) | — |
| The introduction offers an advanced setup | SDK standard flow (`b4295f0`); maintainer, 2026-12-16 | D-DS-11, D-DS-12 |
| A new setup searches for TVs and pairs the chosen one | `src/setup_flow.py:131-146`, `:259-262`, `:339-360` | D-DS-2, D-DS-11 |
| A search that finds no TV can be repeated | `src/setup_flow.py:380`; SDK standard flow | D-DS-13 |
| A reconfiguration offers the available actions | `src/setup_flow.py:147-258`; PR 73 | D-DS-1, D-DS-14 |
| Configured TVs are listed so that they can be told apart | `src/setup_flow.py:154-163`; T#464, PR 36 | D-DS-15 |
| A configured TV is not added twice | `src/setup_flow.py:372-380`, `:384-405`; `src/config.py:144-154` | D-DS-3, D-DD-4 |
| A configured TV can be paired again | `src/setup_flow.py:372-380`; PR 35, PR 36, T#603 | D-DS-14 |
| A TV has options in the advanced setup | `src/setup_flow.py:301-325`, `:423-429`, `:635-692`; PR 73, PR 56, PR 66, PR 71, PR 120 | D-DS-4, D-DS-12 |
| Options a setup does not show keep their value | maintainer, 2026-12-16; `src/tv.py:1114-1141` (the step is used by Google Cast volume only) | D-DS-12 |
| Options are off unless the user enables them | `src/setup_flow.py:425-429`, `:659-670`; `src/config.py:47-72` | — |
| Configuring a TV changes its options without pairing again | `src/setup_flow.py:580-621`; `src/config.py:115-130`; PR 73 | D-DS-5 |
| Removing a TV removes everything that belongs to it | `src/setup_flow.py:285-293`; `src/config.py:189-216`; `src/driver.py:351` | — |
| A new TV replaces the configuration only when it is paired | `src/setup_flow.py:330-337`; `src/config.py:218-236` | D-DS-2 |
| A completed setup makes the TV available | `src/setup_flow.py:556-578`; `src/driver.py:345` | — |
| A setup that cannot be completed ends with a specific error | `src/setup_flow.py:292`, `:301`, `:333`, `:380`, `:405`, `:623-632` | D-DP-3, D-DS-13, D-DS-16 |
| The setup is shown in the language of the Remote | `src/setup_flow.py` (texts in the code); `driver.json`; #9; maintainer, 2026-12-15 | D-DS-6 |

## device-configuration

| Requirement | Evidence | Disposition |
|---|---|---|
| What is stored for a TV | `src/config.py:47-72`; Q6 (pairing in the backup), 2026-12-15 | D-DC-1 |
| Changes are stored when they happen | `src/config.py:115-130`, `:156-171`, `:238-251`; `src/driver.py:164-170`, `:184-200`; `src/setup_flow.py:293` | D-DC-2 |
| A write never leaves a damaged configuration | `src/config.py:238-251` (written in place) | D-DC-7 |
| The configuration lives in the configuration directory | `src/driver.py:422`; `src/config.py:173-187`; #28, PR 66 | — |
| The configuration of the Python driver is imported once | maintainer, 2026-12-15 (D-DC-3, Q15) | D-DC-3 |
| The files of the Python driver are left unchanged | maintainer, 2026-12-15 (D-DC-3) | D-DC-3 |
| The device list of the Python driver has a known form | `src/config.py:238-284` | D-DC-3 |
| Device lists of older Python versions are imported | `src/config.py:260-276`, `:168-169` | — |
| The identities of the Python driver are imported | `src/config.py:181-187`; `androidtvremote2` 0.3.3 `certificate_generator.py`; PR 35 | D-DC-3 |
| The identity of the first single-device versions is imported | `src/config.py:173-179`, `:300-302`, `:348-382`; PR 35, #37 | D-DC-4 |
| Missing device information is completed from the TV | `src/config.py:286-346`; `src/driver.py:423-425`; `src/setup_flow.py:148-150`; #37 | D-DC-5 |
| A damaged configuration does not stop the driver | `src/config.py:253-284`; maintainer, 2026-12-16 | D-DC-8 |
| A damaged device list of the Python driver is not imported | `src/config.py:253-284` | D-DC-8 |

## media-player-entity

| Requirement | Evidence | Disposition |
|---|---|---|
| Every configured TV has one media-player entity | `src/media_player.py:26-40`; `src/config.py:23-30`; `src/driver.py:320-343` | — |
| Google Cast media information adds features | `src/profiles.py:76-84`, `:259-261`; PR 56 | D-MP-1 |
| Google Cast volume adds the volume feature | `src/profiles.py` (built-in default with `volume`); `src/tv.py:387`, `:412`; maintainer, 2026-12-15 | D-PV-4 |
| The entity reports its attributes | `src/tv.py:398-414`; `src/media_player.py:85-115`; SDK `media-player` (cleared as `null`) | D-MP-2, D-MP-10 |
| The state follows the TV | `src/tv.py:715-733`, `:789`, `:805-816`; `src/apps.py:4-18` | D-MP-3, D-MP-4 |
| The state is known as soon as the Remote uses the entity | `src/driver.py:92-120`, `:150-170`; `src/util.py:78-89` | D-MP-5 |
| Only changes are reported | `src/media_player.py:85-115`; `src/util.py:64-75`; `src/driver.py:205-231` | D-MP-2 |
| The title shows the app when nothing else is known | `src/tv.py:375-382`, `:771-797`, `:257-258` | D-MP-6 |
| Media information does not outlive what it describes | `src/tv.py:718-733`, `:1091-1099`; #76, #149 | D-MP-7 |
| Commands with parameters are checked | `src/media_player.py:43-83`; `src/tv.py:1161-1173` | D-MP-8 |

## app-launching

| Requirement | Evidence | Disposition |
|---|---|---|
| The entity offers a list of apps as sources | `src/tv.py:584`, `:847-854`; `src/apps.py:23-55`; #78 | D-AL-1, D-AL-2 |
| Built-in apps | `src/apps.py:23-55`; #162 | D-AL-2, D-AL-3 |
| A selected source is resolved in a fixed order | `src/tv.py:904-915` | D-AL-4 |
| Any link or package identifier can be opened | `src/tv.py:915`, `:955-959` | — |
| TV inputs can be selected by name | `src/inputs.py:8-23`; `src/tv.py:961-969` | D-AL-5 |
| The result of a selection tells whether it was sent | `src/tv.py:129-171`, `:955-959` | D-AL-6 |
| The foreground app is reported as the source | `src/tv.py:818-825`, `:773` | — |
| The foreground app is named in a fixed order | `src/tv.py:734-771` | D-AL-4 |
| Known package identifiers | `src/apps.py:60-107` | D-AL-2 |
| A foreground app of the source list has the name of the list | maintainer, 2026-12-15 | D-AL-4 |
| Known name parts | `src/apps.py:112-122` | D-AL-7 |
| Home screen and screensaver are recognised | `src/apps.py:4-18`; `src/tv.py:718-733` | D-AL-8 |

## power-and-volume

| Requirement | Evidence | Disposition |
|---|---|---|
| On and off only press the power key when needed | `src/tv.py:883-902`; `src/media_player.py:64-67` | D-PV-1 |
| Toggle always presses the power key | `src/profiles.py:28`; `src/tv.py:856-881` | — |
| On and off need a connection | `src/tv.py:129-171`, `:355-358` | D-PV-2 |
| The power state is reported by the TV | `src/tv.py:801-816` | — |
| Volume commands press the volume keys | `src/tv.py:1128`, `:1146`, `:1159`; `src/profiles.py:35-37` | — |
| Google Cast volume changes the volume by a step | `src/tv.py:1112-1159`; PR 73 | D-PV-3 |
| Volume commands fall back to keys | `src/tv.py:1114-1115`, `:1128` | — |
| Setting a volume needs Google Cast | `src/tv.py:1161-1173`; `src/profiles.py:168` | D-PV-4 |
| Volume and mute are reported | `src/tv.py:384-391`, `:412-413`, `:827-832` | D-PV-5 |
| A TV without a volume range reports no volume | louis49/androidtv-remote#18 (0 of 0 with an external audio system) | D-PV-5 |
| A failed Google Cast command is an error | `src/tv.py:1125-1127`, `:1143-1145`, `:1156-1158`, `:1170-1173` | — |

## cast-media-info

| Requirement | Evidence | Disposition |
|---|---|---|
| Google Cast is only used when the option is enabled | `src/tv.py:592-622`; PR 56 | — |
| Google Cast follows the remote connection | `src/tv.py:588-589`, `:805-809`, `:706-710`; PR 142 | D-CI-1 |
| Google Cast never blocks the remote control | `src/tv.py:600-622`, `:624-629`; PR 142 | D-CI-1 |
| Media information is taken from Google Cast | `src/tv.py:986-1027`, `:1081-1089`, `:375-382` | D-CI-3 |
| Partial reports of Google Cast keep what is known | pychromecast `controllers/media.py:307-334` (merge); spike S4 | D-CI-7 |
| Only the current Google Cast session is reported | #76, #149; spike S4 (oxicast #38) | D-CI-3 |
| The media type is taken from Google Cast | `src/tv.py:108-113`, `:1036-1041` | D-MP-2 |
| The playback state is taken from Google Cast | `src/tv.py:115-121`, `:988-999` | D-CI-2 |
| The position is reported at intervals | `src/tv.py:1017-1034` | D-CI-4 |
| The artwork is the first image Google Cast reports | `src/tv.py:1043-1057`; #79, #81 | D-CI-5 |
| Large Plex artwork is requested smaller | `src/external_metadata.py:239-305`; `tests/test_external_metadata.py` | — |
| Seeking uses Google Cast | `src/tv.py:1101-1110`; `src/media_player.py:80-81`; #104; pychromecast `media.py:654-662` (`PLAYBACK_START`) | D-MP-8, D-MP-9, D-CI-8 |

## app-metadata

| Requirement | Evidence | Disposition |
|---|---|---|
| Nothing is looked up unless the option is enabled | `src/tv.py:755-759`; `src/config.py:47-72`; PR 66 | — |
| Name and icon are looked up by package identifier | `src/external_metadata.py:183-236`; `src/tv.py:718-771` | D-AM-1 |
| The icon of the app is shown while there is no artwork | `src/tv.py:775-797`, `:1050-1057`; `src/external_metadata.py:97-172`; SDK ADR 0011 (artwork) | D-AM-2, D-AM-7 |
| What was found is kept | `src/external_metadata.py:27-95`, `:219-234` | D-AM-3 |
| A failed lookup has no other effect | `src/external_metadata.py:183-200`, `:236`; #81 | D-AM-4 |
| The Android TV image comes with the driver | `src/tv.py:257-258`; `config/icons/androidtv.png`; `src/external_metadata.py:67-72`, `:150-172`; SDK ADR 0011 | D-AM-5, D-AM-7 |
| Image data is not written to the log | `src/util.py:20-62`; `src/driver.py:213-216` | — |

## voice-assistant

| Requirement | Evidence | Disposition |
|---|---|---|
| A TV with voice has a voice-assistant entity | `src/driver.py:333-337`; `src/voice_command.py:78-100`; `src/config.py:23-30`; PR 120 | D-DS-4, D-VA-1 |
| The entity states the audio it takes | `src/voice_command.py:45-47`, `:96-100` | — |
| The state follows the TV | `src/voice_command.py:60-75`, `:131-145` | — |
| Starting a session opens the voice search on the TV | `src/voice_command.py:102-129`, `:147-159`; `androidtvremote2` 0.3.3 `remote.py:207-244` | — |
| A start that cannot be served is rejected | `src/voice_command.py:114-129`; SDK `voice-assistant` (`b4295f0`) | D-VA-8 |
| A TV that does not get ready ends the session with an error | `src/voice_command.py:160-183`; `androidtvremote2` 0.3.3 `remote.py:43`; #133 | D-VA-2 |
| Audio in another format is refused | `src/voice_command.py:212-229` | — |
| Audio without a session is ignored | `src/voice_command.py:188-201`; SDK `voice-assistant` | D-VA-8 |
| The audio is passed to the TV | `src/voice_command.py:231-259`, `:281-289` | D-VA-3 |
| An interrupted audio stream ends the session | `src/voice_command.py:261-282` | D-VA-4 |
| A new start of the same Remote replaces the running session | `src/voice_command.py:149-151`; SDK `voice-assistant` | D-VA-5 |

## androidtv-remote-protocol

Evidence is the source of `androidtvremote2` 0.3.3 (Apache-2.0), named by file and function, and
its tests. The Rust implementation of spike S1 (`crates/androidtv-remote` on the branch `rust`)
has a test against a simulated TV for most rows; none of it has run against a real TV yet.

| Requirement | Evidence | Disposition |
|---|---|---|
| Two services, both over TLS | `androidtv_remote.py` `__init__` (ports), `_load_cert_chain` | D-RP-1 |
| The client identity is an RSA certificate | `certificate_generator.py` `generate_selfsigned_cert`; `src/config.py:181-187` | D-RP-2 |
| Messages are protobuf messages with a length prefix | `base.py` `data_received`, `_send_message`; `polo.proto`, `remotemessage.proto` | — |
| A stream that cannot be read ends the connection | `base.py` `data_received`; `remote.py` `_handle_message` | D-RP-3 |
| The TV names itself in its certificate | `androidtv_remote.py` `_parse_name_and_mac`, `async_get_name_and_mac` | — |
| Pairing is a fixed exchange | `pairing.py` `_create_message`, `async_start_pairing`, `_handle_message` | — |
| The secret is a hash over both public keys and the code | `pairing.py` `async_finish_pairing`, `_get_modulus_and_exponent`, `_int_to_bytes` | — |
| A wrong code is found before it is sent | `pairing.py` `async_finish_pairing` | D-DP-3 |
| A pairing that does not proceed fails | `pairing.py` `PAIRING_TIMEOUT`, `_async_wait_for_future_or_con_lost`, `_handle_error` | — |
| The remote service starts with a negotiation | `remote.py` `_handle_message` (`remote_configure`, `remote_set_active`, `remote_start`) | D-RP-4 |
| Features are a bit set | `remote.py` `Feature`, `__init__`, `is_voice_enabled` | D-DS-9 |
| A TV that rejects the identity is told apart | `androidtv_remote.py` `async_connect` (`ssl.SSLError`); `src/tv.py:490-590` | D-RP-5 |
| Pings are answered and silence ends the connection | `remote.py` `_handle_message` (`remote_ping_request`), `_async_idle_disconnect` | — |
| The TV reports power, app and volume | `remote.py` `_handle_message` (`remote_start`, `remote_ime_key_inject`, `remote_set_volume_level`) | — |
| Keys are sent with a direction | `remote.py` `send_key_command`; `remotemessage.proto` `RemoteKeyCode`, `RemoteDirection` | D-RP-6 |
| Apps are opened by a link | `remote.py` `send_launch_app_command` | — |
| A voice session is opened by the search key | `remote.py` `start_voice`, `connection_lost`; PR 120 | D-VA-2 |
| Audio is sent in pieces of limited size | `remote.py` `send_voice_chunk`, `end_voice`, `VOICE_CHUNK_SIZE`, `VOICE_CHUNK_MIN_SIZE` | D-VA-3 |
| Secrets are not written to the log | `base.py` `_send_message`; `AGENTS.md` | D-RP-7 |

## driver-runtime

| Requirement | Evidence | Disposition |
|---|---|---|
| The driver presents its metadata | `driver.json`; `src/driver.py:431` | — |
| Every text for a user is available in every language of the Remote | `driver.json`; `src/setup_flow.py`; `src/voice_command.py:90`; #9; maintainer, 2026-12-15 | D-DS-6, D-VA-7 |
| Texts are kept in catalogs for a translation service | #9; maintainer, 2026-12-15; `integration-rust-sdk` ADR 0009 | D-DS-6 |
| Identifier and name are set by the build | `driver.json`; `.github/workflows/build.yml` step "Prepare artifacts"; `README.md`; maintainer, 2026-12-15 (firmware build) | D-DR-1, D-PK-3 |
| Directories are given by the environment | `src/driver.py:418-422`; `src/external_metadata.py:34-45`; `README.md` ("Run"); #28 | — |
| The listening address is given by the environment | `ucapi` 0.8.0 `api.py` (`UC_INTEGRATION_INTERFACE`, `UC_INTEGRATION_HTTP_PORT`, `UC_DISABLE_MDNS_PUBLISH`); `README.md` | D-DR-2 |
| The client name is the host name unless set | `src/tv.py:206`; `README.md`; #39 | D-DP-2 |
| The log level is given by the environment | `src/driver.py:406-416` | D-DR-3 |
| The log level can be changed in the advanced setup | SDK `logging` (override kept in the configuration directory), `device-setup` (log level in the advanced menu) | D-DR-7 |
| The log fits where the driver runs | `src/driver.py:373-403`; `src/tv.py:335-338` | D-DR-4 |
| The driver starts without the network and without a TV | `src/driver.py:418-431`; `src/config.py:286-346` | D-DC-5 |
| The driver serves more than one Remote connection | `ucapi` 0.8.0 `api.py`; `src/driver.py:47-147` | D-DR-5 |
| The driver only contacts what the user configured | `src/tv.py`, `src/discover.py`, `src/external_metadata.py` (all network use) | — |
| An error in one part does not end the driver | `src/driver.py:40-45`; `src/tv.py:469-481`; `src/driver.py:435-436` | D-DR-6 |

## packaging-release

Evidence is `.github/workflows/build.yml`, named by job and step.

| Requirement | Evidence | Disposition |
|---|---|---|
| The archive has the layout the Remote installs | job `build`, steps "Add version", "Prepare artifacts", "Create upload artifact" | D-PK-1 |
| The archive runs on the Remote without anything else | job `build`, step "Prepare" (PyInstaller `--onedir` in an aarch64 container) | D-PK-2 |
| The archive is named by version and architecture | job `build`, step "Prepare artifacts"; job `release`, steps "Create GitHub release archives" | — |
| The archive does not collide with the built-in driver | job `build`, step "Prepare artifacts" (`jq`); `README.md` | D-PK-3 |
| A version has one source and a release checks it | job `build`, step "Verify driver.json version for release build"; `driver.json` | D-PK-4 |
| The version fits what the Remote accepts | SDK `template/package.sh` (20 characters); PLAN Q17 | — |
| A version tag creates a release | jobs `test`, `release` (`needs`) | D-PK-5 |
| The main branch has a development build | job `release`, steps "Remove previous pre-release", "Create Pre-Release" | D-PK-6 |
| Changes are recorded for users | `CHANGELOG.md`; `CONTRIBUTING.md`; job `changelog` | — |
| Licences are stated | `LICENSE`; `licenses.json`; `docs/licenses.md`; `tools/transform-pip-licenses.js` | D-PK-7 |
