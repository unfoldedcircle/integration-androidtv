# command-mapping Specification

## Purpose

Android TV devices differ in the key codes they understand. This capability defines how a command
sent to the media-player entity becomes key presses on a particular TV, through device profiles
that ship with the driver and can be added or changed without changing its program.

## Requirements

### Requirement: A device profile is selected by manufacturer and model

The driver SHALL select one device profile per TV from the manufacturer and model the TV reports.
A profile matches when the reported manufacturer starts with the profile's manufacturer and, if the
profile names a model, the reported model starts with it. The comparison SHALL ignore case.
Of several matching profiles, one that names a model SHALL win over one that does not; among
equals, the first in ascending order of the profile names SHALL be used.

#### Scenario: Manufacturer and model are prefixes

- **GIVEN** a profile with manufacturer `NVIDIA` and model `SHIELD`
- **WHEN** a TV reports manufacturer `NVIDIA` and model `SHIELD Android TV`
- **THEN** that profile is selected

#### Scenario: Case is ignored

- **GIVEN** a profile with manufacturer `Google` and model `Chromecast`
- **WHEN** a TV reports manufacturer `google` and model `CHROMECAST HD`
- **THEN** that profile is selected

#### Scenario: A profile without a model matches every model

- **GIVEN** a profile with manufacturer `Acme` and an empty model
- **WHEN** a TV reports manufacturer `Acme` and any model
- **THEN** that profile is selected

#### Scenario: The more specific profile wins

- **GIVEN** a profile `acme` with manufacturer `Acme` and no model, and a profile `zz-acme-box` with manufacturer `Acme` and model `Box`
- **WHEN** a TV reports manufacturer `Acme` and model `Box 2`
- **THEN** the profile `zz-acme-box` is selected

#### Scenario: The model does not match

- **GIVEN** a profile with manufacturer `Google` and model `Chromecast`, and no other profile for `Google`
- **WHEN** a TV reports manufacturer `Google` and model `Pixel Tablet`
- **THEN** that profile is not selected

### Requirement: The default profile is used when no profile matches

The driver SHALL use the default profile for a TV that no other profile matches. The driver SHALL
contain a built-in default profile, so that a TV can be controlled when no profile file can be read.
A profile file whose manufacturer is `default` SHALL replace the built-in default profile.

#### Scenario: Unknown manufacturer

- **WHEN** a TV reports a manufacturer that no profile matches
- **THEN** the default profile is selected

#### Scenario: No profile files

- **WHEN** the profile directory is missing or holds no readable profile
- **THEN** every TV uses the built-in default profile

#### Scenario: The default profile is replaced

- **GIVEN** a profile file with manufacturer `default`
- **WHEN** a TV reports a manufacturer that no other profile matches
- **THEN** the features, simple commands and command map of that file are used

### Requirement: Profiles are data that ship with the driver

The driver SHALL take its device profiles, one per device family, from data that ships with it,
separate from its program, so that a profile can be added or changed by a new release or a custom
archive of the driver without a change to the program. A user cannot change profiles on the
Remote. Profiles SHALL be read at start.

#### Scenario: A profile added to a custom archive

- **GIVEN** a custom archive of the driver with an added profile for a TV family
- **WHEN** the archive is installed and the driver starts
- **THEN** the profile is used for a TV that matches it

### Requirement: Profile file format

A profile file SHALL be a JSON object with the members `manufacturer` (text), `model` (text, may be
empty), `features` (list of media-player feature names), `simple_commands` (list of command names)
and `command_map` (object of command name to key mapping). A key mapping SHALL have a `keycode` and
MAY have an `action`. A `description` member and unknown members SHALL be ignored.

#### Scenario: A complete profile

- **WHEN** a file holds `{"manufacturer": "Acme", "model": "", "features": ["on_off", "dpad"], "simple_commands": ["APPS"], "command_map": {"APPS": {"keycode": "HOME", "action": "LONG"}}}`
- **THEN** the profile is loaded with two features, one simple command and one mapped command

#### Scenario: Feature names are not case-sensitive

- **WHEN** a profile lists the feature `ON_OFF` or `on_off`
- **THEN** the on/off feature is part of the profile

### Requirement: A key code is a name or a number

A `keycode` in a profile SHALL be either the name of an Android remote key code, with or without
the `KEYCODE_` prefix, or its number. Both forms SHALL address the same key.

#### Scenario: Name without prefix

- **WHEN** a key mapping has `"keycode": "HOME"`
- **THEN** the key `KEYCODE_HOME` is sent

#### Scenario: Name with prefix

- **WHEN** a key mapping has `"keycode": "KEYCODE_HOME"`
- **THEN** the key `KEYCODE_HOME` is sent

#### Scenario: Number

- **WHEN** a key mapping has `"keycode": 3`
- **THEN** the key with the code 3, `KEYCODE_HOME`, is sent

### Requirement: Faulty profile data does not stop the driver

The driver SHALL load profiles on a best-effort basis. A file that cannot be read as a profile
SHALL be skipped and reported in the log, and the other files SHALL be loaded. An unknown feature
name SHALL be ignored. A command map entry that is not valid SHALL be skipped and reported in the
log, and the rest of the profile SHALL be used.

#### Scenario: A file is not valid JSON

- **GIVEN** two profile files, one of them not valid JSON
- **WHEN** the driver starts
- **THEN** the valid profile is loaded
- **AND** the log names the file that was skipped

#### Scenario: A mandatory member is missing

- **WHEN** a profile file has no `manufacturer` member
- **THEN** the file is skipped and reported in the log

#### Scenario: An unknown feature name

- **WHEN** a profile lists a feature name the media-player entity does not have
- **THEN** the profile is loaded without that feature

#### Scenario: An unknown key press action

- **WHEN** a command map entry names an `action` that does not exist
- **THEN** that entry is skipped and reported in the log
- **AND** the other entries of the profile are used

### Requirement: The profile defines the features and simple commands of the entity

The media-player entity of a TV SHALL offer the features of the selected profile, and its simple
commands SHALL be the simple commands of the selected profile.

#### Scenario: Features come from the profile

- **GIVEN** the selected profile lists the features `on_off`, `dpad` and `home`
- **WHEN** the Remote requests the available entities
- **THEN** the media-player entity of the TV has exactly these features, plus those another capability adds

#### Scenario: Simple commands come from the profile

- **GIVEN** the selected profile lists the simple commands `APPS` and `APP_SWITCHER`
- **WHEN** the Remote requests the available entities
- **THEN** the media-player entity of the TV offers `APPS` and `APP_SWITCHER` as simple commands

#### Scenario: No simple commands

- **GIVEN** the selected profile has an empty list of simple commands
- **WHEN** the Remote requests the available entities
- **THEN** the media-player entity has no simple commands option

### Requirement: A command is resolved in a fixed order

For a command that no other capability handles, the driver SHALL determine the key to send in this
order: first the command map of the selected profile, by the exact command name; then the built-in
mapping of media-player commands, ignoring case; then a command name that starts with `KEYCODE_`,
taken as the key code name; then a command name of digits only, taken as the key code number.

#### Scenario: The profile overrides the built-in mapping

- **GIVEN** the selected profile maps `settings` to key `BACK` with action `LONG`
- **WHEN** the Remote sends the command `settings`
- **THEN** a long press of `KEYCODE_BACK` is sent, not `KEYCODE_SETTINGS`

#### Scenario: Built-in mapping

- **GIVEN** the selected profile has no entry for `play_pause`
- **WHEN** the Remote sends the command `play_pause`
- **THEN** `KEYCODE_MEDIA_PLAY_PAUSE` is sent

#### Scenario: Profile command names are case-sensitive

- **GIVEN** the selected profile maps `APPS` and has no entry for `apps`
- **WHEN** the Remote sends the command `apps`
- **THEN** the command is not resolved by the profile

#### Scenario: Key code by name

- **WHEN** the Remote sends the command `KEYCODE_F12`
- **THEN** `KEYCODE_F12` is sent as a short press

#### Scenario: Key code by number

- **WHEN** the Remote sends the command `142`
- **THEN** the key with the code 142 is sent as a short press

### Requirement: An unknown command is rejected

The driver SHALL answer a command it cannot resolve to a key, and a key code name or number the
protocol does not know, with the result "bad request". Nothing SHALL be sent to the TV.

#### Scenario: Unknown command name

- **WHEN** the Remote sends the command `make_coffee` and no profile entry or mapping exists for it
- **THEN** the result is "bad request"
- **AND** no key is sent to the TV

#### Scenario: Unknown key code name

- **WHEN** the Remote sends the command `KEYCODE_DOES_NOT_EXIST`
- **THEN** the result is "bad request"

### Requirement: Built-in mapping of playback commands

The built-in mapping SHALL map the playback commands of the media-player entity to the Android
media key codes.

#### Scenario: Playback commands

- **WHEN** the Remote sends one of the commands in the left column and the profile does not override it
- **THEN** the key code in the right column is sent as a short press

| Command | Key code |
|---|---|
| `play_pause` | `KEYCODE_MEDIA_PLAY_PAUSE` |
| `stop` | `KEYCODE_MEDIA_STOP` |
| `previous` | `KEYCODE_MEDIA_PREVIOUS` |
| `next` | `KEYCODE_MEDIA_NEXT` |
| `fast_forward` | `KEYCODE_MEDIA_FAST_FORWARD` |
| `rewind` | `KEYCODE_MEDIA_REWIND` |
| `record` | `KEYCODE_MEDIA_RECORD` |
| `eject` | `KEYCODE_MEDIA_EJECT` |
| `open_close` | `KEYCODE_MEDIA_CLOSE` |
| `audio_track` | `KEYCODE_MEDIA_AUDIO_TRACK` |
| `subtitle` | `KEYCODE_CAPTIONS` |

### Requirement: Built-in mapping of navigation commands

The built-in mapping SHALL map the navigation and menu commands of the media-player entity to the
Android navigation key codes.

#### Scenario: Navigation commands

- **WHEN** the Remote sends one of the commands in the left column and the profile does not override it
- **THEN** the key code in the right column is sent as a short press

| Command | Key code |
|---|---|
| `cursor_up` | `KEYCODE_DPAD_UP` |
| `cursor_down` | `KEYCODE_DPAD_DOWN` |
| `cursor_left` | `KEYCODE_DPAD_LEFT` |
| `cursor_right` | `KEYCODE_DPAD_RIGHT` |
| `cursor_enter` | `KEYCODE_DPAD_CENTER` |
| `back` | `KEYCODE_BACK` |
| `home` | `KEYCODE_HOME` |
| `menu` | `KEYCODE_MENU` |
| `context_menu` | `KEYCODE_TV_MEDIA_CONTEXT_MENU` |
| `settings` | `KEYCODE_SETTINGS` |
| `search` | `KEYCODE_SEARCH` |
| `info` | `KEYCODE_INFO` |
| `guide` | `KEYCODE_GUIDE` |

### Requirement: Built-in mapping of TV commands

The built-in mapping SHALL map the channel, digit, colour and recording commands of the
media-player entity to the Android TV key codes.

#### Scenario: Channel and TV commands

- **WHEN** the Remote sends one of the commands in the left column and the profile does not override it
- **THEN** the key code in the right column is sent as a short press

| Command | Key code |
|---|---|
| `channel_up` | `KEYCODE_CHANNEL_UP` |
| `channel_down` | `KEYCODE_CHANNEL_DOWN` |
| `live` | `KEYCODE_TV` |
| `my_recordings` | `KEYCODE_DVR` |
| `function_red` | `KEYCODE_PROG_RED` |
| `function_green` | `KEYCODE_PROG_GREEN` |
| `function_yellow` | `KEYCODE_PROG_YELLOW` |
| `function_blue` | `KEYCODE_PROG_BLUE` |

#### Scenario: Digits use the digit keys, not the numeric keypad

- **WHEN** the Remote sends `digit_0` to `digit_9`
- **THEN** `KEYCODE_0` to `KEYCODE_9` is sent, not `KEYCODE_NUMPAD_0` to `KEYCODE_NUMPAD_9`

### Requirement: Built-in mapping of power and volume keys

The built-in mapping SHALL map `toggle` to `KEYCODE_POWER`. It SHALL also hold `KEYCODE_POWER` for
`on` and `off`, `KEYCODE_VOLUME_UP` and `KEYCODE_VOLUME_DOWN` for `volume_up` and `volume_down`,
and `KEYCODE_VOLUME_MUTE` for `mute_toggle`. When these keys are sent for `on`, `off` and the
volume commands is defined by the `power-and-volume` capability.

#### Scenario: Toggle

- **WHEN** the Remote sends the command `toggle` and the profile does not override it
- **THEN** `KEYCODE_POWER` is sent as a short press

### Requirement: Key press actions

A key mapping SHALL be sent with the action it names: `SHORT` is one press; `DOUBLE_CLICK` is two
presses in direct succession; `LONG` is a press that is held for 0.8 seconds and then released;
`BEGIN` starts a held press without releasing it; `END` releases a held press. Without an action
the key SHALL be sent as `SHORT`.

#### Scenario: Short press

- **WHEN** a command resolves to key `HOME` without an action
- **THEN** one short press of `KEYCODE_HOME` is sent

#### Scenario: Double click

- **WHEN** a command resolves to key `HOME` with action `DOUBLE_CLICK`
- **THEN** two short presses of `KEYCODE_HOME` are sent

#### Scenario: Long press

- **WHEN** a command resolves to key `DPAD_CENTER` with action `LONG`
- **THEN** the start of a long press of `KEYCODE_DPAD_CENTER` is sent
- **AND** its end is sent 0.8 seconds later
- **AND** the command is answered after the end was sent

#### Scenario: Begin and end

- **GIVEN** a profile maps `FF_HOLD` to key `MEDIA_FAST_FORWARD` with action `BEGIN` and `FF_RELEASE` to the same key with action `END`
- **WHEN** the Remote sends `FF_HOLD` and later `FF_RELEASE`
- **THEN** the start of a long press is sent for the first command and its end for the second

### Requirement: The result of a command tells whether it was sent

The driver SHALL answer a command with "ok" when the key presses were handed to the connection to
the TV. It SHALL answer "service unavailable" when there is no usable connection to the TV, and
"conflict" when the TV no longer accepts the pairing. In both cases nothing SHALL be sent, and the
command SHALL NOT be stored to be sent later.

#### Scenario: Connected

- **GIVEN** the driver is connected to the TV
- **WHEN** the Remote sends `cursor_up`
- **THEN** the result is "ok"

#### Scenario: Not connected

- **GIVEN** the connection to the TV is lost or is being established
- **WHEN** the Remote sends `cursor_up`
- **THEN** the result is "service unavailable"
- **AND** the key is not sent once the connection is back

#### Scenario: Pairing no longer accepted

- **GIVEN** the TV rejected the driver's identity and has to be paired again
- **WHEN** the Remote sends `cursor_up`
- **THEN** the result is "conflict"

### Requirement: Profiles are shipped for known device families

The driver SHALL ship a default profile and profiles for Chromecast with Google TV, NVIDIA SHIELD
TV, onn. streaming devices, TPV (Philips) TVs and Dune HD Homatics boxes.

#### Scenario: Context menu on a Chromecast

- **GIVEN** a TV that reports manufacturer `Google` and model `Chromecast`
- **WHEN** the Remote sends the command `context_menu`
- **THEN** a long press of `KEYCODE_DPAD_CENTER` is sent

#### Scenario: Settings on a SHIELD

- **GIVEN** a TV that reports manufacturer `NVIDIA` and a model starting with `SHIELD`
- **WHEN** the Remote sends the command `settings`
- **THEN** a long press of `KEYCODE_BACK` is sent

#### Scenario: Long-press commands of the default profile

- **GIVEN** a TV that uses the shipped default profile
- **WHEN** the Remote sends the simple command `HOME_LONG`
- **THEN** a long press of `KEYCODE_HOME` is sent
