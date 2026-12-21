# Spec Delta

## ADDED Requirements

### Requirement: Voice is not an option of a TV

The setup SHALL NOT offer an option for voice, in the advanced setup or elsewhere, and SHALL NOT
mark voice as a preview feature.

#### Scenario: Settings of a TV with voice

- **GIVEN** a TV stored as supporting voice
- **WHEN** the user configures that TV in the advanced setup
- **THEN** no option for voice is offered, and the TV keeps its voice-assistant entity

### Requirement: Configuring a TV is offered in every setup

A reconfiguration with at least one configured TV SHALL offer to configure a TV, also without the
advanced setup. Its first page SHALL show what the driver knows of the chosen TV. In the advanced
setup the page with the TV's options SHALL follow, as before.

#### Scenario: Normal setup

- **GIVEN** a configured TV
- **WHEN** the user opens the setup of the configured integration without the advanced setup and chooses to configure the TV
- **THEN** a page shows what the driver knows of the TV, and no page with options follows

#### Scenario: Advanced setup

- **GIVEN** a configured TV
- **WHEN** the user configures it in the advanced setup
- **THEN** the page with what the driver knows of the TV comes first, then the page with its options

### Requirement: The device page shows what the driver knows of a TV

The first page of configuring a TV SHALL show, in the language of the Remote, what the driver knows
of it: name, identifier, address, manufacturer, model, the Android version and the version of the
Android TV Remote Service the TV reported, whether it supports voice and offers push-to-talk, the
entities the driver offers for it, for a SHIELD whether its apps are paired, and why the TV needs
the user if it does. A value the driver does not have SHALL be left out.

#### Scenario: A Chromecast with voice

- **GIVEN** a TV named `Living room` with the identifier `0123456789ab`, manufacturer `Google`, model `Chromecast HD`, remote service version `7.1.1035172387`, stored as supporting voice and offering push-to-talk
- **WHEN** the user configures it
- **THEN** the page shows the name, the identifier, the address, `Google`, `Chromecast HD`, `7.1.1035172387`, voice supported, push-to-talk offered, and the media-player, remote and voice-assistant entities

#### Scenario: Not reported

- **GIVEN** a TV whose model is known and whose Android version was never reported
- **WHEN** the user configures it
- **THEN** the page shows the model and has no field for the Android version, not even an empty one

### Requirement: Configuring a TV reads the TV again

The device page SHALL offer to read the TV again, checked by default. When checked, continuing SHALL
connect to the TV at its stored address with its pairing and update what the TV supports and what
it reports about itself. When the TV cannot be read, the page SHALL be shown
again with a message, and nothing SHALL be stored; unchecked, the stored values SHALL stay.

#### Scenario: Read again

- **GIVEN** a configured TV that is switched on
- **WHEN** the user configures it and continues with the reading checked
- **THEN** what the TV supports is updated, and the setup completes without a pairing code

#### Scenario: The TV is switched off

- **GIVEN** a configured TV that cannot be reached
- **WHEN** the user configures it and continues with the reading checked
- **THEN** within about 10 seconds the device page is shown again with a message that the TV could not be read, and nothing is stored

#### Scenario: Not read

- **GIVEN** a configured TV that cannot be reached
- **WHEN** the user configures it, clears the reading and continues
- **THEN** the setup continues with what is stored, without connecting to the TV

### Requirement: The entities of a TV follow what the setup read

When a setup stores what a TV supports, the driver SHALL make the entities of every feature the TV
now supports available, and remove those of a feature it no longer supports, without a restart of
the driver and without pairing again. The TV's other entities SHALL stay, with their identifiers.

#### Scenario: A new entity after configuring

- **GIVEN** a TV stored as not supporting voice that supports voice
- **WHEN** the user configures it and the TV is read
- **THEN** the Remote finds the TV's voice-assistant entity in the available entities, and its other entities are unchanged
