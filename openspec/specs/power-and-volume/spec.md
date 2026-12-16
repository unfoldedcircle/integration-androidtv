# power-and-volume Specification

## Purpose

The Android TV remote protocol knows a power key, but no "on" and no "off", and it knows volume
keys, but no "set the volume to". This capability defines how the driver still offers on, off and
volume commands that are safe to use in activities, and how the option "Google Cast volume"
changes the volume commands.

## Requirements

### Requirement: On and off only press the power key when needed

For the command `on` the driver SHALL send the power key when the TV reports that it is off, and
for `off` when the TV reports that it is on. When the TV is already in the wanted state, the
driver SHALL answer "ok" and SHALL NOT send anything. Which key is the power key is defined by
the `command-mapping` capability.

#### Scenario: On while off

- **GIVEN** the TV reports that it is off
- **WHEN** the Remote sends `on`
- **THEN** one short press of the power key is sent and the result is "ok"

#### Scenario: On while on

- **GIVEN** the TV reports that it is on
- **WHEN** the Remote sends `on`
- **THEN** nothing is sent and the result is "ok"

#### Scenario: Activity started twice

- **GIVEN** an activity that sends `on` at its start, and the TV is on
- **WHEN** the activity is started again
- **THEN** the TV stays on

#### Scenario: Off while off

- **GIVEN** the TV reports that it is off
- **WHEN** the Remote sends `off`
- **THEN** nothing is sent and the result is "ok"

### Requirement: Toggle always presses the power key

For the command `toggle` the driver SHALL send the power key whatever the TV reports.

#### Scenario: Toggle

- **GIVEN** the TV reports that it is on
- **WHEN** the Remote sends `toggle`
- **THEN** one short press of the power key is sent

### Requirement: On and off need a connection

Without a usable connection to the TV the driver SHALL answer `on`, `off` and `toggle` as the
`command-mapping` capability defines for any command: "service unavailable", and nothing is sent
later. The driver SHALL NOT wake a TV by other means.

#### Scenario: TV not reachable

- **GIVEN** the TV is off in a way that it closed its network connection
- **WHEN** the Remote sends `on`
- **THEN** the result is "service unavailable"

### Requirement: The power state is reported by the TV

The driver SHALL take the power state from what the TV reports, and SHALL NOT assume that a power
key it sent changed the state. The state the entity shows for it is defined by the
`media-player-entity` capability.

#### Scenario: Switched off with the TV's own remote

- **GIVEN** the driver is connected and the TV is on
- **WHEN** the user switches the TV off with another remote and the TV keeps its network connection
- **THEN** the entity shows `OFF`

#### Scenario: Power key without effect

- **GIVEN** the TV is on
- **WHEN** the driver sends the power key for `off` and the TV does not switch off
- **THEN** the entity still shows the TV as on

### Requirement: Volume commands press the volume keys

Unless the option "Google Cast volume" applies, the driver SHALL send for `volume_up`,
`volume_down` and `mute_toggle` the key the profile of the TV holds for the command, one press for
one command.

#### Scenario: Volume up

- **GIVEN** a TV without the option "Google Cast volume"
- **WHEN** the Remote sends `volume_up`
- **THEN** one short press of the volume-up key is sent

### Requirement: Google Cast volume changes the volume by a step

When the options "Google Cast media information" and "Google Cast volume" are enabled for a TV
and the driver has a Google Cast connection to it, `volume_up` and `volume_down` SHALL change the
volume through Google Cast by the volume step configured for the TV, in percent of the full
range, and `mute_toggle` SHALL mute or unmute through Google Cast.

#### Scenario: Step of 5

- **GIVEN** both options enabled, a volume step of 5, and the volume at 40 percent
- **WHEN** the Remote sends `volume_up`
- **THEN** the volume is set to 45 percent through Google Cast and no key is sent

#### Scenario: Mute

- **GIVEN** both options enabled and the TV is not muted
- **WHEN** the Remote sends `mute_toggle`
- **THEN** the TV is muted through Google Cast

### Requirement: Volume commands fall back to keys

When the option "Google Cast volume" is enabled but the driver has no Google Cast connection to
the TV, `volume_up`, `volume_down` and `mute_toggle` SHALL be sent as key presses. A lost Google
Cast connection SHALL NOT make the volume commands fail.

#### Scenario: Google Cast connection lost

- **GIVEN** both options enabled and the Google Cast connection is lost, the remote connection is up
- **WHEN** the Remote sends `volume_down`
- **THEN** one short press of the volume-down key is sent and the result is "ok"

### Requirement: Setting a volume needs Google Cast

The command `volume` with a value from 0 to 100 SHALL set the volume of the TV to that percentage
through Google Cast. Without a Google Cast connection to the TV the driver SHALL answer "service
unavailable"; it SHALL NOT approximate the value with key presses.

#### Scenario: Set to 30

- **GIVEN** a Google Cast connection to the TV
- **WHEN** the Remote sends `volume` with the value 30
- **THEN** the volume is set to 30 percent of the full range

#### Scenario: No Google Cast

- **GIVEN** a TV without the option "Google Cast media information"
- **WHEN** the Remote sends `volume` with the value 30
- **THEN** the result is "service unavailable" and no key is sent

### Requirement: Volume and mute are reported

The driver SHALL report `muted` whenever the TV reports a change of its mute state, and `volume`
whenever the TV reports a change of its volume. `volume` SHALL be a percentage from 0 to 100 of
the range the TV reports. A change made on the TV itself SHALL be reported like a change made
through the driver.

#### Scenario: Volume changed with the TV's own remote

- **GIVEN** a TV that reports a volume range of 0 to 25
- **WHEN** the user raises the volume on the TV to 10
- **THEN** the entity reports `volume` 40

#### Scenario: Muted on the TV

- **WHEN** the user mutes the TV with another remote
- **THEN** the entity reports `muted` as true

### Requirement: A TV without a volume range reports no volume

When the TV reports a volume range of zero, as a TV does whose sound an external audio system
controls, `volume` SHALL have no value; it SHALL NOT be reported as `0`.

#### Scenario: Sound through a receiver

- **GIVEN** a TV whose volume is controlled by an AV receiver, and which reports a level of 0 of 0
- **WHEN** the Remote reads the entity
- **THEN** `volume` has no value

### Requirement: A failed Google Cast command is an error

When a volume command is sent through Google Cast and fails, the driver SHALL answer "server
error".

#### Scenario: Google Cast refuses

- **GIVEN** both options enabled and a Google Cast connection
- **WHEN** the Remote sends `volume_up` and Google Cast reports an error
- **THEN** the result is "server error"
