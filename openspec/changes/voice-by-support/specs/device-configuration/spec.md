# Spec Delta

## MODIFIED Requirements

### Requirement: The device list of the Python driver has a known form

The import SHALL read the device list the Python driver stored: the file `config.json` in the
configuration directory, a JSON array with one object per TV and the members `id`, `name`,
`address`, `manufacturer`, `model`, `auth_error`, `use_external_metadata`, `use_chromecast`,
`use_chromecast_volume`, `volume_step` and `use_voice`.

#### Scenario: Import of one TV

- **GIVEN** a `config.json` with `[{"id":"AABBCCDDEEFF","name":"TV","address":"192.168.1.20","manufacturer":"Google","model":"Chromecast HD","auth_error":false,"use_external_metadata":false,"use_chromecast":true,"use_chromecast_volume":false,"volume_step":5,"use_voice":true}]`
- **WHEN** the driver imports it
- **THEN** it has one TV with the identifier `AABBCCDDEEFF`, Google Cast enabled, stored as supporting voice, and a volume step of 5
- **AND** the entities of the TV have the same identifiers as before, its voice-assistant entity included

## ADDED Requirements

### Requirement: The entities of a TV come from what is stored

The entities the driver offers for a TV SHALL follow from the stored TV alone: the media-player and
remote entities for every TV, and the entity of each feature the TV is stored as supporting, the
voice-assistant entity today. At a start of the driver they SHALL be offered without a connection
to the TV.

#### Scenario: Start with the TV switched off

- **GIVEN** a TV stored as supporting voice that cannot be reached
- **WHEN** the driver starts and the Remote asks for the available entities
- **THEN** the list holds its media-player, remote and voice-assistant entities

### Requirement: Voice support of a TV stored before comes from its voice option

A stored TV, a backup or a device list of the Python driver written before voice support was
stored SHALL be read as supporting voice when its voice option was on, and as not supporting voice
otherwise, until a connection reports voice. The driver SHALL NOT store the voice option again.

#### Scenario: The option was on

- **GIVEN** a stored TV, written by an earlier version, with the voice option on
- **WHEN** the driver reads it
- **THEN** the TV is stored as supporting voice and keeps its voice-assistant entity

#### Scenario: The option was off

- **GIVEN** a stored TV, written by an earlier version, of a TV that supports voice and has the voice option off
- **WHEN** the driver starts and connects to the TV
- **THEN** the TV is stored as supporting voice and has its voice-assistant entity, without anything the user does

#### Scenario: Imported without voice

- **GIVEN** a device list of the Python driver with a TV whose `use_voice` is `false` or missing
- **WHEN** the driver imports it
- **THEN** the TV is stored as not supporting voice until a connection reports voice

### Requirement: The versions of a TV follow its reports

The driver SHALL store the version of the TV's Android TV Remote Service and its Android version,
each when the TV reports it, after a pairing and at every connection, when it differs from what is
stored. A version the TV does not report SHALL leave the stored one. A change of a version SHALL NOT
change the entities or the connection.

#### Scenario: An update of the TV

- **GIVEN** a TV stored with the remote service version `7.1.1035172387`
- **WHEN** the driver connects and the TV reports `7.2.1100000000`
- **THEN** the TV is stored with `7.2.1100000000`, and nothing reconnects
