## RENAMED Requirements

- FROM: `### Requirement: The files of the Python driver are left unchanged`
- TO: `### Requirement: The files of the Python driver are kept while a TV uses them`

## MODIFIED Requirements

### Requirement: The files of the Python driver are kept while a TV uses them

The driver SHALL NOT change or move the device list or the identity files of the Python driver. It SHALL delete an identity file as soon as no configured TV uses it, that is, no TV's stored identity is still the one read from it, and together with the last of them the device list and the remaining identity files of the Python driver. It SHALL NOT delete a file with another name.

#### Scenario: Downgrade

- **GIVEN** the Rust driver imported two TVs and the user changed an option of one of them
- **WHEN** the Python driver is installed again
- **THEN** it has both TVs, paired, with the options they had at the upgrade

#### Scenario: A removed TV

- **GIVEN** the Rust driver imported two TVs with their identity files
- **WHEN** the user removes one TV in the setup
- **THEN** the two identity files of that TV are deleted
- **AND** the identity files of the other TV and the device list of the Python driver stay as they are

#### Scenario: A TV paired again

- **GIVEN** the Rust driver imported two TVs with their identity files
- **WHEN** the user pairs one of them again
- **THEN** the two identity files of that TV are deleted, and its name, options and entities stay
- **AND** the identity files of the other TV and the device list of the Python driver stay as they are

#### Scenario: Reset

- **GIVEN** the Rust driver imported two TVs with their identity files
- **WHEN** the user resets the configuration and pairs one of the two TVs again
- **THEN** the device list and every identity file of the Python driver are deleted
- **AND** other files in the configuration directory stay

#### Scenario: A TV added in the Rust driver

- **GIVEN** an imported TV with its identity files, and a TV that was paired in the Rust driver
- **WHEN** the user removes the TV paired in the Rust driver
- **THEN** no file of the Python driver is deleted

### Requirement: The configuration of the Python driver is imported once

When the driver has never stored a configuration of its own and finds the device list of the
Python driver, it SHALL import the TVs from it, with their options, their mark "needs pairing"
and their identities, and store them as its own. From then on it SHALL use only its own
configuration, also when that holds no TV. The import SHALL NOT depend on the identifier of the
driver.

#### Scenario: Upgrade

- **GIVEN** the configuration directory of the Python driver with two paired TVs
- **WHEN** the Rust driver starts for the first time with that directory
- **THEN** both TVs are configured with their options, keep the identifiers of their entities, and connect without pairing

#### Scenario: Second start

- **GIVEN** the driver imported the Python configuration and the user removed one TV afterwards
- **WHEN** the driver starts again
- **THEN** the removed TV stays removed

#### Scenario: All TVs removed

- **GIVEN** the driver imported the Python configuration and the user removed every TV afterwards
- **WHEN** the driver starts again
- **THEN** no TV is configured and the Python configuration is not imported again

#### Scenario: Damaged own configuration

- **GIVEN** the driver imported the Python configuration and its own configuration was damaged later
- **WHEN** the driver starts
- **THEN** it runs without configured TVs and does not import the Python configuration again

## ADDED Requirements

### Requirement: A TV of the Python driver without a usable identity is imported as needing pairing

When the import finds no readable identity for a TV of the Python device list, it SHALL import
the TV without an identity and marked as needing pairing, so that its entities keep their
identifiers and it can be paired again. The identity of the first single-device versions SHALL
be taken for one TV at most: the first in the list that has no identity files of its own.

#### Scenario: The identity files are missing

- **GIVEN** a `config.json` with one TV and no identity file for it
- **WHEN** the driver imports it
- **THEN** the TV is configured, marked as needing pairing, and its entities have the identifiers they had
- **AND** pairing it again in the setup makes it controllable with the same entities

#### Scenario: An identity file cannot be read

- **GIVEN** a TV whose key file is empty
- **WHEN** the driver imports it
- **THEN** the TV is configured and marked as needing pairing, and the log names the TV but no content of the file

#### Scenario: Two TVs and the files of a single-device version

- **GIVEN** two TVs in `config.json` without identity files of their own, and the two files without an identifier in their names
- **WHEN** the driver imports them
- **THEN** the first TV of the list has that identity and the second is marked as needing pairing

### Requirement: An entry of the Python device list that cannot be used is left out

The import SHALL leave out an entry of the device list that is not an object or has no
identifier text, and import the other TVs. A member whose value has the wrong type SHALL take
its default. A volume step that is not a whole number from 1 to 50 SHALL be read as 10. The log
SHALL name each entry or member that was left out or replaced, without its value.

#### Scenario: An entry without an identifier

- **GIVEN** a `config.json` with two objects, one of them without `id`
- **WHEN** the driver imports it
- **THEN** the other TV is configured and the log says that one entry was left out

#### Scenario: A volume step of the wrong kind

- **GIVEN** a TV in `config.json` with `"volume_step": "5"`
- **WHEN** the driver imports it
- **THEN** the TV is configured with a volume step of 10

#### Scenario: A volume step written as a decimal number

- **GIVEN** a TV in `config.json` with `"volume_step": 5.0`
- **WHEN** the driver imports it
- **THEN** the TV is configured with a volume step of 5

### Requirement: A backup of another version of the driver can be restored

A backup taken with an earlier or a later version of the driver SHALL be restored. Values the
backup lacks SHALL take their defaults. Values the running version does not know SHALL be kept
with the TV and stored again whenever the TV is stored, so that a later version finds them.

#### Scenario: A backup of an earlier version

- **GIVEN** a backup of a TV taken before a newer option existed
- **WHEN** the backup is restored
- **THEN** the TV is configured with its options, the newer option off, and connects without pairing

#### Scenario: A backup of a later version

- **GIVEN** a backup of a later version with a value this version does not know
- **WHEN** the backup is restored, the driver changes the address of the TV, and the later version is installed
- **THEN** the later version has the TV with that value
