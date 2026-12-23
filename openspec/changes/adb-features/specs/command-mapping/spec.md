# Spec Delta

## MODIFIED Requirements

### Requirement: Profile file format

A profile file SHALL be a JSON object with the members `manufacturer` (text), `model` (text, may be
empty), `features` (list of media-player feature names), `simple_commands` (list of command names)
and `command_map` (object of command name to mapping). A mapping SHALL have either a `keycode`, with
an optional `action`, or `adb`, the text of a shell command. A profile MAY have `settle_ms` (a whole
number of milliseconds). A `description` member and unknown members SHALL be ignored.

#### Scenario: A complete profile

- **WHEN** a file holds `{"manufacturer": "Acme", "model": "", "features": ["on_off", "dpad"], "simple_commands": ["APPS"], "command_map": {"APPS": {"keycode": "HOME", "action": "LONG"}}}`
- **THEN** the profile is loaded with two features, one simple command and one mapped command

#### Scenario: Feature names are not case-sensitive

- **WHEN** a profile lists the feature `ON_OFF` or `on_off`
- **THEN** the on/off feature is part of the profile

#### Scenario: A settle time

- **WHEN** a file holds `{"manufacturer": "Acme", "model": "", "features": [], "simple_commands": [], "command_map": {}, "settle_ms": 300}`
- **THEN** the profile is loaded with a settle time of 300 milliseconds

#### Scenario: An ADB command

- **WHEN** a profile maps `AUDIO_TV` to `{"adb": "settings put global example 0"}`
- **THEN** the profile is loaded with one mapped command that is run over ADB

#### Scenario: Both kinds in one mapping

- **WHEN** a profile maps a name to `{"keycode": "HOME", "adb": "input"}`
- **THEN** that entry is ignored and reported in the log, and the rest of the profile is used

## ADDED Requirements

### Requirement: An ADB command of a profile needs ADB

A command that a profile maps to an ADB command SHALL be offered as a simple command only for a TV
with ADB, and SHALL be run and answered as a user's own shell command (`remote-entity`). For a TV
without ADB it SHALL be answered "bad request". A mapping to an ADB command whose name is no simple
command name, or whose text is out of the bounds of a shell command, SHALL be ignored and reported, and
so SHALL any mapping and any simple command whose name starts with `ADB:`.

#### Scenario: Offered with ADB

- **GIVEN** a profile with the simple command `AUDIO_TV` mapped to an ADB command
- **WHEN** a TV with this profile has ADB
- **THEN** its entities offer `AUDIO_TV`

#### Scenario: Not offered without ADB

- **GIVEN** a profile with the simple command `AUDIO_TV` mapped to an ADB command
- **WHEN** a TV with this profile has no ADB
- **THEN** its entities do not offer `AUDIO_TV`

#### Scenario: A media-player command stays a key

- **WHEN** a profile maps `settings` to `{"adb": "input keyevent 176"}`
- **THEN** that entry is ignored and reported in the log, and `settings` presses its key
