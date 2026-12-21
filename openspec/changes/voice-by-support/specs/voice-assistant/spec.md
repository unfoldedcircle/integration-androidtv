# Spec Delta

## REMOVED Requirements

### Requirement: A TV with voice has a voice-assistant entity

**Reason**: The option "voice" is removed. Whether a TV has a voice-assistant entity follows whether
the TV is stored as supporting voice, learned in the setup.

**Migration**: Replaced by "A TV that supports voice has a voice-assistant entity", with the same
identifier, name and features of the entity. A TV whose voice option was on keeps its entity
(`device-configuration` "Voice support of a TV stored before comes from its voice option").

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

### Requirement: A TV paired again without voice loses its voice-assistant entity

When a TV is paired again and the reading after the pairing finds that it does not support voice,
the driver SHALL remove its voice-assistant entity and keep its other entities. When it finds voice
on a TV that had none, the driver SHALL add the entity, without a restart.

#### Scenario: Paired again without voice

- **GIVEN** a TV stored as supporting voice, with its voice-assistant entity
- **WHEN** the user pairs the TV again and the TV reports that it does not support voice
- **THEN** the voice-assistant entity of the TV is removed, and its media-player and remote entities stay

#### Scenario: Paired again with voice

- **GIVEN** a TV stored as not supporting voice, without a voice-assistant entity
- **WHEN** the user pairs the TV again and the TV reports that it supports voice
- **THEN** the Remote finds the voice-assistant entity of the TV in the available entities, without a restart of the driver
