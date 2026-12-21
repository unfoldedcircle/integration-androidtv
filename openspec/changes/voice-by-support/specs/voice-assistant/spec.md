# Spec Delta

## REMOVED Requirements

### Requirement: A TV with voice has a voice-assistant entity

**Reason**: The option "voice" is removed. Whether a TV has a voice-assistant entity follows whether
the TV is stored as supporting voice.

**Migration**: Replaced by "A TV that supports voice has a voice-assistant entity", with the same
identifier, name and features of the entity. A TV whose voice option was on keeps its entity
(`device-configuration` "Voice support of a TV stored before comes from its voice option"); any
other TV gets it after its next connection that reports voice.

## ADDED Requirements

### Requirement: A TV that supports voice has a voice-assistant entity

The driver SHALL offer a voice-assistant entity for every TV stored as supporting voice, without an
option, and none for another TV. The identifier of the entity SHALL be `voice_assistant.` followed
by the identifier of the TV. Its name SHALL be the name of the TV with the text for "voice command"
in the language of the Remote, in English ` Voice Command` after the name. The entity SHALL have no
optional features: it takes speech and gives no answer.

#### Scenario: A TV that supports voice

- **GIVEN** a TV `0123456789ab` named `Living room`, stored as supporting voice
- **WHEN** the Remote asks for the available entities
- **THEN** the list holds a voice-assistant entity `voice_assistant.0123456789ab` whose English name is `Living room Voice Command`

#### Scenario: A TV without voice

- **GIVEN** a TV stored as not supporting voice
- **WHEN** the Remote asks for the available entities
- **THEN** there is no voice-assistant entity for the TV

### Requirement: The voice-assistant entity follows the stored voice support

When a TV becomes stored as supporting voice, the driver SHALL add its voice-assistant entity
without a restart. When a setup's reading stores it as not supporting voice, the driver SHALL
remove the entity and keep the TV's other entities. A TV that stops offering voice at a connection
SHALL keep the entity.

#### Scenario: Voice reported at a connection

- **GIVEN** a TV stored as not supporting voice, without a voice-assistant entity
- **WHEN** the driver connects and the TV reports that it supports voice
- **THEN** the Remote finds the voice-assistant entity of the TV in the available entities, without a restart of the driver and without a setup

#### Scenario: Paired again without voice

- **GIVEN** a TV stored as supporting voice, with its voice-assistant entity
- **WHEN** the user pairs the TV again and the TV reports that it does not support voice
- **THEN** the voice-assistant entity of the TV is removed, and its media-player and remote entities stay

#### Scenario: Voice no longer reported at a connection

- **GIVEN** a TV stored as supporting voice, with its voice-assistant entity
- **WHEN** the driver connects and the TV no longer reports voice
- **THEN** the entity stays, and a voice command ends with the error "service unavailable"
