# Spec Delta

## ADDED Requirements

### Requirement: What a TV supports is learned only in the setup

Whether a TV supports a feature that decides its entities, voice today, SHALL be stored only by a
setup: from the reading after a pairing or a pairing again, and from what the TV reported on the
driver's connection when the user configures the TV. When nothing could be read, the stored value
SHALL stay; a new TV SHALL then count as not supporting the feature. A connection outside a setup
SHALL NOT change what is stored.

#### Scenario: A TV with voice is paired

- **WHEN** a TV that supports voice is paired
- **THEN** it is stored as supporting voice, and its voice-assistant entity is offered with its other entities

#### Scenario: The reading after the pairing fails

- **GIVEN** a TV stored as supporting voice
- **WHEN** the user pairs it again and the connection that follows the pairing fails
- **THEN** the TV stays stored as supporting voice

#### Scenario: A connection does not change it

- **GIVEN** a TV stored as not supporting voice
- **WHEN** the driver connects to it outside a setup and the TV offers voice
- **THEN** the TV stays stored as not supporting voice, and there is no voice-assistant entity

### Requirement: A connection uses voice only where it is supported

A connection to a TV stored as supporting voice SHALL ask the TV for voice and push-to-talk, each
only where the TV offers it. A connection to a TV stored as not supporting voice SHALL NOT ask for
either.

#### Scenario: Voice is used where it is supported

- **GIVEN** a TV stored as supporting voice
- **WHEN** the driver connects to it
- **THEN** the driver asks the TV for voice and, where the TV offers it, push-to-talk

#### Scenario: Not asked without support

- **GIVEN** a TV stored as not supporting voice
- **WHEN** the driver connects to it
- **THEN** the driver does not ask the TV for voice or push-to-talk
