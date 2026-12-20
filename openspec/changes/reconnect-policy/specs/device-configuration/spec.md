# Spec Delta

## ADDED Requirements

### Requirement: The reconnection settings of a TV are stored with the TV

The driver SHALL store the initial delay, the maximum delay and the growth factor of the
reconnection with the TV, so that a backup of the configured TVs holds them. A TV stored or backed
up without one of them, or with one outside its range, SHALL be read with its default: 500, 5000
or 2.0. A maximum delay less than the initial delay SHALL be read as the initial delay.

#### Scenario: Configuration of an earlier version

- **GIVEN** a TV stored before the reconnection settings existed
- **WHEN** the driver reads its configuration
- **THEN** the TV has an initial delay of 500 milliseconds, a maximum delay of 5000 milliseconds
  and a growth factor of 2.0

#### Scenario: Backup and restore

- **GIVEN** a backup of a TV with an initial delay of 2000 milliseconds, a maximum delay of 60000
  milliseconds and a growth factor of 1.5, taken in the setup
- **WHEN** the backup is restored in the setup
- **THEN** the TV has these three values

#### Scenario: A value out of range in a backup

- **GIVEN** a backup in which a TV has a maximum delay of 900000 and a growth factor of 8
- **WHEN** the backup is restored in the setup
- **THEN** that TV has a maximum delay of 5000 milliseconds and a growth factor of 2.0

#### Scenario: A maximum below the initial delay in a backup

- **GIVEN** a backup in which a TV has an initial delay of 3000 and a maximum delay of 2000
  milliseconds
- **WHEN** the backup is restored in the setup
- **THEN** that TV has an initial and a maximum delay of 3000 milliseconds
