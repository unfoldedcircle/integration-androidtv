# Spec Delta

## ADDED Requirements

### Requirement: A long press is ended before the driver disconnects

When the driver closes the connection to a TV on purpose (no Remote uses the TV any longer, the
TV is removed, or the driver stops) while a key is held by a command, the driver SHALL send the
end of that long press before it closes the connection. A key is held by a `LONG` action whose end
is not sent yet and by a `BEGIN` action whose `END` did not come.

#### Scenario: The Remote enters standby during a long press

- **GIVEN** a command resolves to key `DPAD_CENTER` with action `LONG`
- **WHEN** the only Remote enters standby after the start of the long press was sent and before its end
- **THEN** the end of the long press of `KEYCODE_DPAD_CENTER` is sent, then the connection is closed

#### Scenario: A begun press without its end

- **GIVEN** a profile maps `FF_HOLD` to key `MEDIA_FAST_FORWARD` with action `BEGIN`, and the Remote sent `FF_HOLD`
- **WHEN** the driver is asked to stop before the matching `END` command arrives
- **THEN** the end of the long press of `KEYCODE_MEDIA_FAST_FORWARD` is sent before the driver ends

#### Scenario: The connection is lost during a long press

- **GIVEN** a command resolves to a key with action `LONG` and its start was sent
- **WHEN** the connection to the TV is lost before the end was sent
- **THEN** nothing more of the command is sent, also not after the connection is back

### Requirement: A simple command with a name the Remote does not accept is left out

A simple command of a profile whose name is not a valid simple-command name of the Integration
API (upper-case letters, digits and the characters `/_.:+#*°@%()?-`) SHALL be left out of the
simple commands of the entity and reported in the log. The other simple commands, and the entity
itself, SHALL still be offered.

#### Scenario: A lower-case simple command

- **GIVEN** a profile lists the simple commands `APPS` and `apps`
- **WHEN** the Remote requests the available entities
- **THEN** the media-player entity offers the simple command `APPS` and not `apps`
- **AND** the log names `apps` and the profile it comes from

#### Scenario: Only invalid names

- **GIVEN** a profile whose only simple command is `my command`
- **WHEN** the Remote requests the available entities
- **THEN** the media-player entity is offered without a simple commands option
