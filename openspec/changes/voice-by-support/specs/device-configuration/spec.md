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

### Requirement: Voice support of a TV stored before comes from its voice option

A stored TV, a backup or a device list of the Python driver written before voice support was
stored SHALL be read as supporting voice when its voice option was on, and as not supporting voice
otherwise, until the TV is configured in the setup. The driver SHALL NOT store the voice option again.

#### Scenario: The option was on

- **GIVEN** a stored TV, written by an earlier version, with the voice option on
- **WHEN** the driver reads it
- **THEN** the TV is stored as supporting voice and keeps its voice-assistant entity

#### Scenario: The option was off

- **GIVEN** a backup, written by an earlier version, of a TV that supports voice and has the voice option off
- **WHEN** the backup is restored and the driver connects to the TV
- **THEN** the TV is stored as not supporting voice and has no voice-assistant entity
- **AND** after the user configures the TV in the setup, it is stored as supporting voice and has its voice-assistant entity

#### Scenario: Imported without voice

- **GIVEN** a device list of the Python driver with a TV whose `use_voice` is `false` or missing
- **WHEN** the driver imports it
- **THEN** the TV is stored as not supporting voice
