# Spec Delta

## ADDED Requirements

### Requirement: What is stored for ADB

For a TV with ADB, the driver SHALL store with the TV its private key for this TV, the port, the mark
that the TV does not know the key, and how often ADB was set up again with this key. A TV without a key
has no ADB. They SHALL be part of a backup, and the key SHALL never be logged. A backup whose key cannot
be read SHALL be refused with a message that names the TV and the ADB key.

#### Scenario: Upgrade

- **GIVEN** a configuration written before this version
- **WHEN** the driver starts
- **THEN** every TV is read without ADB and keeps its pairing, options and entities

#### Scenario: Restore

- **WHEN** a backup with a TV with ADB is restored
- **THEN** the TV has ADB again without a new dialog on the TV, as long as the TV knows the key

#### Scenario: Damaged key in a backup

- **WHEN** a backup is restored whose pairings can be read and whose ADB key of one TV cannot
- **THEN** nothing is restored, and the message says that the ADB key of that TV cannot be read

#### Scenario: Set up again with the same key

- **GIVEN** a TV with ADB whose connection has stopped
- **WHEN** ADB is set up again with the same key and the same port
- **THEN** the driver connects to the ADB of the TV again, without a restart

#### Scenario: Damaged key in the configuration

- **GIVEN** a stored TV whose ADB entry cannot be read
- **WHEN** the driver starts
- **THEN** the TV is used without ADB and the log says so without the content

### Requirement: Turning ADB off removes what belongs to it

When ADB is turned off or a TV with ADB is removed, the driver SHALL close the connection, try for at
most 5 seconds to delete its file on the TV, and delete the stored key, the kept lists and the kept
images of ADB, whether or not the TV answered.

#### Scenario: TV on

- **GIVEN** a TV with ADB that answers
- **WHEN** the user turns ADB off
- **THEN** the driver's file on the TV, the key and the kept lists are deleted

#### Scenario: TV off

- **WHEN** the user removes a TV with ADB that does not answer
- **THEN** the TV is removed, and the kept lists are deleted within 5 seconds
