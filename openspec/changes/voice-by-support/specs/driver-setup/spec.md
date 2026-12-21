# Spec Delta

## ADDED Requirements

### Requirement: Voice is not an option of a TV

The setup SHALL NOT offer an option for voice, in the advanced setup or elsewhere, and SHALL NOT
mark voice as a preview feature. Configuring a TV SHALL NOT change whether it is stored as
supporting voice.

#### Scenario: Settings of a TV with voice

- **GIVEN** a TV stored as supporting voice
- **WHEN** the user configures that TV in the advanced setup
- **THEN** no option for voice is offered, and the TV keeps its voice-assistant entity

#### Scenario: Settings of a TV without voice

- **GIVEN** a TV stored as not supporting voice
- **WHEN** the user configures that TV in the advanced setup and saves the settings
- **THEN** no option for voice is offered, and the TV stays without a voice-assistant entity
