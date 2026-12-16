# device-configuration Specification

## Purpose

What the driver knows about a configured TV has to survive restarts, updates and the move from
the Python driver. This capability defines what is stored for a TV, when and how it is stored,
and how the configuration of the Python driver is taken over once, so that an upgrade costs the
user neither the setup nor the pairing. A user has no access to the stored files on the Remote;
the backup and restore of the setup is the only way the user sees and brings back the stored TVs.

## Requirements

### Requirement: What is stored for a TV

The driver SHALL store for every configured TV: its identifier, its name, its network address,
its manufacturer and model, whether it needs pairing, its options (Google Cast media information,
Google Cast volume with its volume step, app names and icons from the internet, voice), and the
client identity the TV was paired with. The identity SHALL be part of the stored TV, so that a
backup of the configured TVs holds the pairing.

#### Scenario: Restart

- **GIVEN** two configured TVs with different options
- **WHEN** the driver restarts
- **THEN** both TVs are configured as before, with their options, and connect without pairing

#### Scenario: Backup and restore

- **GIVEN** a backup of two paired TVs, taken in the setup
- **WHEN** the backup is restored in the setup
- **THEN** both TVs are configured with their options and connect without pairing

### Requirement: Changes are stored when they happen

The driver SHALL store the configured TVs when a TV is added, changed or removed, when the address
of a TV changes, and when the mark "needs pairing" is set or removed. It SHALL NOT wait for a
shutdown.

#### Scenario: Power loss after setup

- **GIVEN** a TV was added a moment ago
- **WHEN** the Remote loses power
- **THEN** the TV is configured after the next start

#### Scenario: Address change

- **GIVEN** the driver found a configured TV at a new address
- **WHEN** the driver restarts
- **THEN** it connects to the new address

### Requirement: A write never leaves a damaged configuration

Storing SHALL replace the stored TVs as a whole: at any moment the stored state SHALL be either the
one before the change or the one after it, also when the driver is stopped or the Remote loses
power while it stores.

#### Scenario: Power loss while storing

- **GIVEN** two configured TVs
- **WHEN** the Remote loses power while the driver stores a changed option of one of them
- **THEN** after the next start both TVs are configured, with the option either changed or as before

### Requirement: The configuration lives in the configuration directory

The configured TVs and their identities SHALL be kept in the directory the environment variable
`UC_CONFIG_HOME` names. Nothing the driver needs to keep SHALL be stored anywhere else.

#### Scenario: Driver update

- **GIVEN** two configured TVs
- **WHEN** a newer version of the driver is installed
- **THEN** the driver has the same TVs, options and pairings as before

### Requirement: The configuration of the Python driver is imported once

When the driver has no configured TVs of its own and finds the device list of the Python driver,
it SHALL import the TVs from it, with their options, their mark "needs pairing" and their
identities, and store them as its own. From then on it SHALL use only its own configuration. The
import SHALL NOT depend on the identifier of the driver.

#### Scenario: Upgrade

- **GIVEN** the configuration directory of the Python driver with two paired TVs
- **WHEN** the Rust driver starts for the first time with that directory
- **THEN** both TVs are configured with their options, keep the identifiers of their entities, and connect without pairing

#### Scenario: Second start

- **GIVEN** the driver imported the Python configuration and the user removed one TV afterwards
- **WHEN** the driver starts again
- **THEN** the removed TV stays removed

### Requirement: The files of the Python driver are left unchanged

The driver SHALL NOT change, move or delete the device list or the identity files of the Python
driver, during the import or afterwards, so that a downgrade to the Python driver finds the TVs
as they were configured at the upgrade.

#### Scenario: Downgrade

- **GIVEN** the Rust driver imported two TVs and the user changed an option of one of them
- **WHEN** the Python driver is installed again
- **THEN** it has both TVs, paired, with the options they had at the upgrade

### Requirement: The device list of the Python driver has a known form

The import SHALL read the device list the Python driver stored: the file `config.json` in the
configuration directory, a JSON array with one object per TV and the members `id`, `name`,
`address`, `manufacturer`, `model`, `auth_error`, `use_external_metadata`, `use_chromecast`,
`use_chromecast_volume`, `volume_step` and `use_voice`.

#### Scenario: Import of one TV

- **GIVEN** a `config.json` with `[{"id":"AABBCCDDEEFF","name":"TV","address":"192.168.1.20","manufacturer":"Google","model":"Chromecast HD","auth_error":false,"use_external_metadata":false,"use_chromecast":true,"use_chromecast_volume":false,"volume_step":5,"use_voice":true}]`
- **WHEN** the driver imports it
- **THEN** it has one TV with the identifier `AABBCCDDEEFF`, Google Cast and voice enabled, and a volume step of 5
- **AND** the entities of the TV have the same identifiers as before

### Requirement: Device lists of older Python versions are imported

Members that an older version did not store SHALL take their defaults: empty text for
`manufacturer` and `model`, off for `auth_error` and the options, 10 for `volume_step`. A volume
step of 0 SHALL be read as 10. Members the import does not know SHALL be ignored.

#### Scenario: A file from before device profiles

- **GIVEN** a `config.json` with `[{"id":"AABBCCDDEEFF","name":"TV","address":"192.168.1.20"}]`
- **WHEN** the driver imports it
- **THEN** the TV is configured, with all options off and a volume step of 10

#### Scenario: Unknown members

- **GIVEN** an object in `config.json` has an additional member `backoff_max`
- **WHEN** the driver imports it
- **THEN** the TV is configured and the member is ignored

### Requirement: The identities of the Python driver are imported

The import SHALL take the identity the Python driver stored for a TV: the files
`androidtv_<id>_remote_cert.pem` and `androidtv_<id>_remote_key.pem` in the configuration
directory, where `<id>` is the identifier of the TV. The certificate is PEM; the key is an
unencrypted RSA key in PEM, in the PKCS#1 form. The TV SHALL NOT have to be paired again.

#### Scenario: Upgrade of a paired TV

- **GIVEN** a TV paired by the Python driver, with its two identity files
- **WHEN** the driver imports it and connects
- **THEN** the TV accepts the connection without showing a pairing code

### Requirement: The identity of the first single-device versions is imported

Versions of the Python driver that supported one TV stored the identity as
`androidtv_remote_cert.pem` and `androidtv_remote_key.pem`. When these files exist and an imported
TV has no identity files of its own, the import SHALL take them for that TV.

#### Scenario: Upgrade from a single-device version

- **GIVEN** one TV in `config.json`, the two files without an identifier in their names, and no files with the identifier
- **WHEN** the driver imports it
- **THEN** the TV connects with that identity without pairing again

#### Scenario: The TV has its own identity

- **GIVEN** a TV in `config.json` with its own identity files, and the two files without an identifier
- **WHEN** the driver imports it
- **THEN** the TV keeps its own identity

### Requirement: Missing device information is completed from the TV

For a configured TV without a manufacturer, the driver SHALL ask the TV for manufacturer and model
when it is connected, and store them. Until then the TV SHALL be usable with the default device
profile. A TV that cannot be reached SHALL NOT delay the start of the driver or the use of other
TVs.

#### Scenario: The TV is reachable

- **GIVEN** a configured TV without a manufacturer
- **WHEN** the driver connects to it
- **THEN** manufacturer and model are stored, and the matching device profile is used

#### Scenario: The TV is switched off during an upgrade

- **GIVEN** two imported TVs without a manufacturer, one of them switched off
- **WHEN** the driver starts
- **THEN** the other TV is connected and controllable without delay
- **AND** the information of the first is completed when it is reachable again

### Requirement: A damaged configuration does not stop the driver

When its stored configuration cannot be read, the driver SHALL start without configured TVs, log
the reason, and keep the unreadable file under another name in the configuration directory, so
that a later setup does not overwrite it. A setup or a restore of a backup SHALL then work as on a
first start.

#### Scenario: Damaged file

- **GIVEN** the stored configuration of the driver is cut off in the middle
- **WHEN** the driver starts
- **THEN** it runs, reports no configured TV, the log names the problem, and the damaged content is kept apart
- **AND** the user can restore a backup in the setup

#### Scenario: First start

- **GIVEN** neither a configuration of its own nor one of the Python driver exists
- **WHEN** the driver starts
- **THEN** it runs and waits for a setup

### Requirement: A damaged device list of the Python driver is not imported

When the device list of the Python driver cannot be read, the driver SHALL import nothing, log the
reason and start without configured TVs. It SHALL NOT change the file.

#### Scenario: Damaged Python file

- **GIVEN** no configuration of the driver's own and a `config.json` that is not valid JSON
- **WHEN** the driver starts
- **THEN** it runs without configured TVs, the log names the file and the problem, and the file is unchanged
