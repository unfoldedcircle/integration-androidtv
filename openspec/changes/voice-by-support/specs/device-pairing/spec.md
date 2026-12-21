# Spec Delta

## ADDED Requirements

### Requirement: Voice support is learned only in the setup

Whether a TV supports voice SHALL be learned only by the reading of the TV after a pairing, also
when a TV is paired again, and stored with the TV. When that reading fails, the stored value SHALL
stay; a new TV SHALL then count as not supporting voice. A connection outside the setup SHALL NOT
change it. A connection SHALL ask the TV for voice only for a TV stored as supporting voice.

#### Scenario: A TV with voice is paired

- **WHEN** a TV that supports voice is paired
- **THEN** it is stored as supporting voice, and its voice-assistant entity is offered with its other entities

#### Scenario: The reading after the pairing fails

- **GIVEN** a TV stored as supporting voice
- **WHEN** the user pairs it again and the connection that follows the pairing fails
- **THEN** the TV stays stored as supporting voice

#### Scenario: A connection does not change it

- **GIVEN** a TV stored as not supporting voice
- **WHEN** the driver connects to it and the TV offers voice
- **THEN** the TV stays stored as not supporting voice, voice is not asked for, and there is no voice-assistant entity

#### Scenario: Voice is used where it is supported

- **GIVEN** a TV stored as supporting voice
- **WHEN** the driver connects to it
- **THEN** the driver asks the TV for voice and, where the TV offers it, push-to-talk
