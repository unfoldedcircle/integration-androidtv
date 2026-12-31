# Spec Delta

## ADDED Requirements

### Requirement: Support is added at a connection and removed only by a setup

Whether a TV supports a feature that decides its entities, voice today, SHALL be stored with the
TV. The reading after a pairing or a pairing again SHALL store it in both directions; when that
reading fails, the stored value SHALL stay. A connection SHALL store the feature as supported when
the TV reports it and the TV is stored without it, and SHALL NOT store it as not supported.

#### Scenario: A TV with voice is paired

- **WHEN** a TV that supports voice is paired
- **THEN** it is stored as supporting voice, and its voice-assistant entity is offered with its other entities

#### Scenario: The reading after the pairing fails

- **GIVEN** a TV stored as supporting voice
- **WHEN** the user pairs it again and the connection that follows the pairing fails
- **THEN** the TV stays stored as supporting voice

#### Scenario: A connection adds it

- **GIVEN** a TV stored as not supporting voice
- **WHEN** the driver connects to it and the TV reports that it supports voice
- **THEN** the TV is stored as supporting voice

#### Scenario: A connection does not remove it

- **GIVEN** a TV stored as supporting voice
- **WHEN** the driver connects to it and the TV does not report voice
- **THEN** the TV stays stored as supporting voice

### Requirement: A connection uses voice only where it is supported

A connection to a TV stored as supporting voice SHALL ask the TV for voice and push-to-talk, each
only where the TV offers it. A connection to a TV stored as not supporting voice SHALL NOT ask for
either. When a connection adds voice support, the driver SHALL connect to the TV once more, so that
the new connection asks for voice.

#### Scenario: Voice is used where it is supported

- **GIVEN** a TV stored as supporting voice
- **WHEN** the driver connects to it
- **THEN** the driver asks the TV for voice and, where the TV offers it, push-to-talk

#### Scenario: Voice support added

- **GIVEN** a TV stored as not supporting voice, connected without voice, while a Remote uses it
- **WHEN** the TV reports at that connection that it supports voice
- **THEN** the driver connects to the TV once more and asks for voice, and the TV's entities stay available

#### Scenario: A key press while voice support is added

- **GIVEN** a TV stored as not supporting voice that supports it, and a Remote in standby
- **WHEN** a key press wakes the Remote, and the TV is connected twice within its connection wait
- **THEN** the key press reaches the TV on the second connection
