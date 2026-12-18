# Spec Delta

## MODIFIED Requirements

### Requirement: Profile file format

A profile file SHALL be a JSON object with the members `manufacturer` (text), `model` (text, may be
empty), `features` (list of media-player feature names), `simple_commands` (list of command names)
and `command_map` (object of command name to key mapping). A key mapping SHALL have a `keycode` and
MAY have an `action`. A profile MAY have `settle_ms` (a whole number of milliseconds). A
`description` member and unknown members SHALL be ignored.

#### Scenario: A complete profile

- **WHEN** a file holds `{"manufacturer": "Acme", "model": "", "features": ["on_off", "dpad"], "simple_commands": ["APPS"], "command_map": {"APPS": {"keycode": "HOME", "action": "LONG"}}}`
- **THEN** the profile is loaded with two features, one simple command and one mapped command

#### Scenario: Feature names are not case-sensitive

- **WHEN** a profile lists the feature `ON_OFF` or `on_off`
- **THEN** the on/off feature is part of the profile

#### Scenario: A settle time

- **WHEN** a file holds `{"manufacturer": "Acme", "model": "", "features": [], "simple_commands": [], "command_map": {}, "settle_ms": 300}`
- **THEN** the profile is loaded with a settle time of 300 milliseconds

## ADDED Requirements

### Requirement: A profile can set how long the driver waits after connecting

After the TV sends "remote start", the driver SHALL wait the settle time of the TV's profile
before it sends the first key, app link or voice key on that connection: `settle_ms` of the
profile, 100 ms when the profile has none. A `settle_ms` that is not a whole number from 0 to 2000
SHALL be ignored and reported in the log, and the rest of the profile SHALL be used.

#### Scenario: Default

- **GIVEN** the profile of a TV has no `settle_ms`
- **WHEN** a key press makes the driver connect to the TV
- **THEN** the key is sent 100 ms after "remote start"

#### Scenario: A device that needs longer

- **GIVEN** the profile of a TV has `"settle_ms": 400`
- **WHEN** a key press makes the driver connect to the TV
- **THEN** the key is sent 400 ms after "remote start"

#### Scenario: A value out of range

- **WHEN** a profile has `"settle_ms": 5000` or `"settle_ms": "fast"`
- **THEN** the member is ignored and reported in the log, the rest of the profile is used, and the TV gets 100 ms
