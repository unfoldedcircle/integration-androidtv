# Spec Delta

## Purpose

What the driver knows about a configured TV has to survive restarts and upgrades. This capability
defines what is stored for a TV, when it is stored, and which stored forms of earlier versions a
later version must still read, so that an upgrade costs the user neither the setup nor the
pairing.

## ADDED Requirements

### Requirement: What is stored for a TV

The driver SHALL store for every configured TV: its identifier, its name, its network address,
its manufacturer and model, whether it needs pairing, and its five options (Google Cast media
information, Google Cast volume, volume step, app names and icons from the internet, voice). It
SHALL store the client identity the TV was paired with.

#### Scenario: Restart

- **GIVEN** two configured TVs with different options
- **WHEN** the driver restarts
- **THEN** both TVs are configured as before, with their options, and connect without pairing

### Requirement: Changes are stored when they happen

The driver SHALL write the stored configuration when a TV is added, changed or removed, when the
address of a TV changes, and when the mark "needs pairing" is set or removed. It SHALL NOT wait
for a shutdown.

#### Scenario: Power loss after setup

- **GIVEN** a TV was added a moment ago
- **WHEN** the Remote loses power
- **THEN** the TV is configured after the next start

#### Scenario: Address change

- **GIVEN** the driver found a configured TV at a new address
- **WHEN** the driver restarts
- **THEN** it connects to the new address

### Requirement: The configuration lives in the configuration directory

The stored configuration and the identities SHALL be kept in the directory the environment
variable `UC_CONFIG_HOME` names. Nothing the driver needs to keep SHALL be stored anywhere else.

#### Scenario: Backup of the Remote

- **WHEN** the configuration directory is saved and restored
- **THEN** the driver has the same TVs, options and pairings as before

### Requirement: The device list of the Python driver is read

A later version of the driver SHALL read the device list the Python driver stored: the file
`config.json` in the configuration directory, a JSON array with one object per TV and the members
`id`, `name`, `address`, `manufacturer`, `model`, `auth_error`, `use_external_metadata`,
`use_chromecast`, `use_chromecast_volume`, `volume_step` and `use_voice`.

#### Scenario: Upgrade

- **GIVEN** a `config.json` with `[{"id":"AABBCCDDEEFF","name":"TV","address":"192.168.1.20","manufacturer":"Google","model":"Chromecast HD","auth_error":false,"use_external_metadata":false,"use_chromecast":true,"use_chromecast_volume":false,"volume_step":5,"use_voice":true}]`
- **WHEN** a later version of the driver starts for the first time
- **THEN** it has one TV with the identifier `AABBCCDDEEFF`, Google Cast and voice enabled, and a volume step of 5
- **AND** the entities of the TV have the same identifiers as before

### Requirement: Device lists of older versions are read

Members that an older version did not store SHALL take their defaults: empty text for
`manufacturer` and `model`, off for `auth_error` and the options, 10 for `volume_step`. A volume
step of 0 SHALL be read as 10. Members the driver does not know SHALL be ignored.

#### Scenario: A file from before device profiles

- **GIVEN** a `config.json` with `[{"id":"AABBCCDDEEFF","name":"TV","address":"192.168.1.20"}]`
- **WHEN** the driver starts
- **THEN** the TV is configured, with all options off and a volume step of 10

#### Scenario: Unknown members

- **GIVEN** an object in `config.json` has an additional member `backoff_max`
- **WHEN** the driver starts
- **THEN** the TV is configured and the member is ignored

### Requirement: The identities of the Python driver are used

A later version of the driver SHALL use the identity the Python driver stored for a TV: the files
`androidtv_<id>_remote_cert.pem` and `androidtv_<id>_remote_key.pem` in the configuration
directory, where `<id>` is the identifier of the TV. The certificate is PEM; the key is an
unencrypted RSA key in PEM, in the PKCS#1 form. The TV SHALL NOT have to be paired again.

#### Scenario: Upgrade of a paired TV

- **GIVEN** a TV paired by the Python driver, with its two identity files
- **WHEN** a later version of the driver starts and connects
- **THEN** the TV accepts the connection without showing a pairing code

### Requirement: The identity of the first single-device versions is used

Versions of the driver that supported one TV stored the identity as `androidtv_remote_cert.pem`
and `androidtv_remote_key.pem`. When these files exist and a configured TV has no identity of its
own, the driver SHALL use them for that TV.

#### Scenario: Upgrade from a single-device version

- **GIVEN** one configured TV, the two files without an identifier in their names, and no files with the identifier
- **WHEN** the driver starts
- **THEN** the TV connects with that identity without pairing again

#### Scenario: The TV has its own identity

- **GIVEN** a configured TV with its own identity files, and the two files without an identifier
- **WHEN** the driver starts
- **THEN** the TV keeps its own identity

### Requirement: Missing device information is completed from the TV

For a stored TV without a manufacturer, the driver SHALL ask the TV for manufacturer and model
when it is connected, and store them. Until then the TV SHALL be usable with the default device
profile. A TV that cannot be reached SHALL NOT delay the start of the driver or the use of other
TVs.

#### Scenario: The TV is reachable

- **GIVEN** a stored TV without a manufacturer
- **WHEN** the driver connects to it
- **THEN** manufacturer and model are stored, and the matching device profile is used

#### Scenario: The TV is switched off during an upgrade

- **GIVEN** two stored TVs without a manufacturer, one of them switched off
- **WHEN** the driver starts
- **THEN** the other TV is connected and controllable without delay
- **AND** the information of the first is completed when it is reachable again

### Requirement: An unreadable device list does not stop the driver

When the device list is missing, empty or not valid, the driver SHALL start without configured
TVs and SHALL log the reason. It SHALL NOT end.

#### Scenario: Damaged file

- **GIVEN** `config.json` is cut off in the middle
- **WHEN** the driver starts
- **THEN** it runs, reports no configured TV, and the log names the problem

#### Scenario: First start

- **GIVEN** no `config.json` exists
- **WHEN** the driver starts
- **THEN** it runs and waits for a setup
