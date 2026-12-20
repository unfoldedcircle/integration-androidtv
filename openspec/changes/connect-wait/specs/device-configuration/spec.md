# Spec Delta

## ADDED Requirements

### Requirement: The connection wait of a TV is stored with the TV

The driver SHALL store the connection wait with the TV, so that a backup of the configured TVs
holds it. A TV stored or backed up without a connection wait, or with one that is not a whole
number from 0 to 5000, SHALL be read with 1500.

#### Scenario: Configuration of an earlier version

- **GIVEN** a TV stored before the connection wait existed
- **WHEN** the driver reads its configuration
- **THEN** the TV has a connection wait of 1500 milliseconds

#### Scenario: Backup and restore

- **GIVEN** a backup of a TV with a connection wait of 3000 milliseconds, taken in the setup
- **WHEN** the backup is restored in the setup
- **THEN** the TV has a connection wait of 3000 milliseconds

#### Scenario: A value out of range in a backup

- **GIVEN** a backup in which a TV has a connection wait of 9000
- **WHEN** the backup is restored in the setup
- **THEN** that TV has a connection wait of 1500 milliseconds
