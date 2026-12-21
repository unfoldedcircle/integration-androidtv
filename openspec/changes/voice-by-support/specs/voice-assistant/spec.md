# Spec Delta

## REMOVED Requirements

### Requirement: A TV with voice has a voice-assistant entity

**Reason**: The option "voice" is removed. Whether a TV has a voice-assistant entity follows whether
the TV is stored as supporting voice, as the setup read it.

**Migration**: Replaced by "A TV that supports voice has a voice-assistant entity", with the same
identifier, name and features of the entity. A TV whose voice option was on keeps its entity
(`device-configuration` "Voice support of a TV stored before comes from its voice option"); any
other TV gets it when the user configures the TV in the setup.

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

### Requirement: The voice-assistant entity follows the setup's reading of the TV

When a setup learns what a TV supports, by configuring it, pairing it or pairing it again, and finds
voice on a TV stored without it, the driver SHALL add its voice-assistant entity without a restart. When it finds
no voice on a TV stored with it, the driver SHALL remove the entity and keep the TV's other
entities. A TV that stops offering voice without a setup SHALL keep the entity.

#### Scenario: Voice found when the TV is configured

- **GIVEN** a TV stored as not supporting voice, without a voice-assistant entity, that supports voice
- **WHEN** the user configures the TV in the setup, without the advanced setup, with the update checked
- **THEN** the Remote finds the voice-assistant entity of the TV in the available entities, without a restart of the driver

#### Scenario: No voice found

- **GIVEN** a TV stored as supporting voice, with its voice-assistant entity
- **WHEN** the user configures the TV and the TV reports that it does not support voice
- **THEN** the voice-assistant entity of the TV is removed, and its media-player and remote entities stay

#### Scenario: Voice no longer offered without a setup

- **GIVEN** a TV stored as supporting voice, with its voice-assistant entity
- **WHEN** the driver connects outside a setup and the TV no longer offers voice
- **THEN** the entity stays, and a voice command ends with the error "service unavailable"
