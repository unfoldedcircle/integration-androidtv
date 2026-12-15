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
| Profiles are read from files a user can change | `src/profiles.py:197-225`; `src/driver.py:418`; PR 66 | — |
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
| The driver connects to a TV when a Remote needs it | `src/driver.py:46-55`, `:77-88`, `:91-113`; PR 26 | D-CL-1 |
| The driver disconnects from a TV nobody needs | `src/driver.py:57-74`, `:122-147`; `src/tv.py:699-713`; 001 INV-7, F4, F5; PR 26 | D-CL-2 |
| There is at most one connection per TV | `src/tv.py:497-508`; 001 INV-2, F1; PR 83, PR 153 | — |
| A connection attempt is limited in time | `src/tv.py:64`, `:527-528`; #11, #40, PR 15 | — |
| Failed attempts are retried with a growing delay | `src/tv.py:66-69`, `:416-422`, `:631-636`; #11, PR 15 | D-CL-3 |
| A lost connection is re-established | `androidtvremote2` 0.3.3 `androidtv_remote.py:294-323`; `src/tv.py:578`; #40, PR 153 | D-CL-3 |
| Entities are unavailable while there is no connection | `src/driver.py:150-182`; `src/util.py` (`handle_entity_state_after_update`); `tests/test_util.py` | D-CL-4 |
| A short interruption does not make entities unavailable | 001 INV-5, "Grace duration", F3; `tests/test_connection_fsm.py` | D-CL-5 |
| Connected means a usable connection, not a TV that is on | `src/tv.py:483-487`; 001 INV-4; PR 153 | — |
| A rejected identity stops the attempts | `src/tv.py:531-535`, `:570-578`; `src/driver.py:164-170`, `:184-193`; 001 INV-6, F6; PR 36, T#603, T#457 | D-CL-6 |
| Only a rejected identity counts as a pairing problem | 001 F10; `androidtvremote2` 0.3.3 `androidtv_remote.py:272`, `:290` | D-CL-7 |
| A TV with a new address is found again | `src/tv.py:71-72`, `:646-673`, `:677-697`, `:841-844`; `src/driver.py:196`; #10, PR 15, PR 16, PR 153 | D-CL-8 |
| A new address is only taken from the same device | #109 | D-CL-9 |
| TVs are connected independently of each other | `src/driver.py:51-54`; #14, PR 35, PR 152 | — |
| Connection failures never stop the driver | `src/tv.py:548-557`, `:671-673`, `:695-697`; 001 F8, F11; #2, #40, PR 5, PR 16 | D-CL-10 |

## device-pairing

| Requirement | Evidence | Disposition |
|---|---|---|
| Each TV is paired with its own identity | `src/config.py:173-216`, `:348-382`; `androidtvremote2` 0.3.3 `certificate_generator.py`; PR 35, #37 | D-DP-1 |
| Pairing one TV does not affect another | PR 35; #14; T#658 | D-DP-2 |
| The client name is unique per Remote | `src/tv.py:206`; #39, T#362, PR 36 | — |
| A TV is paired with the code it shows | `src/setup_flow.py:483-511`, `:513-531`; `androidtvremote2` 0.3.3 `pairing.py` | — |
| A wrong code fails the setup with an authorization error | `src/tv.py:446-467`; `src/setup_flow.py:623-631`; `pairing.py:104-111`, `:128-130` | D-DP-3 |
| A TV that cannot be reached fails the setup | `src/setup_flow.py:485-487`; `src/tv.py:274-292`; `src/setup_flow.py:623-631` | D-DP-3 |
| An aborted setup leaves nothing behind | `src/setup_flow.py:116-124`, `:551-555` | D-DP-4 |
| A TV is identified by the address in its certificate | `src/tv.py:313-315`; `androidtv_remote.py:28-50`; `src/config.py:23-29` | — |
| What the TV supports is determined after pairing | `src/setup_flow.py:536-570` | — |
| A TV that rejects the pairing can be paired again | `src/setup_flow.py:372-380`; PR 36, T#603 | — |

## device-discovery

| Requirement | Evidence | Disposition |
|---|---|---|
| TVs are found by their service announcement | `src/discover.py:18-73`; `src/setup_flow.py:405`; #12, PR 18 | D-DD-1 |
| A TV is offered once | — (intended; Python does not remove duplicates) | D-DD-2 |
| An IPv4 address is preferred | `src/discover.py` (`parsed_scoped_addresses()[0]`); inferred from the order zeroconf returns addresses in | D-DD-3 |
| A TV can be added by its address | `src/setup_flow.py:339-381`; #12, PR 18 | — |
| A failing search is an empty result | `src/discover.py:70-72`; PR 16 | — |
