# Spec Delta

## MODIFIED Requirements

### Requirement: What is stored for a TV

The driver SHALL store for every configured TV: its identifier, its name, its network address,
its manufacturer and model, whether it offers push-to-talk, whether it needs pairing, its options
(Google Cast media information, Google Cast volume with its volume step, app names and icons from
the internet, voice, the long-press duration), and the client identity the TV was paired with.
The identity SHALL be part of the stored TV, so that a backup of the configured TVs holds the
pairing.

#### Scenario: Restart

- **GIVEN** two configured TVs with different options
- **WHEN** the driver restarts
- **THEN** both TVs are configured as before, with their options, and connect without pairing

#### Scenario: Backup and restore

- **GIVEN** a backup of two paired TVs, taken in the setup
- **WHEN** the backup is restored in the setup
- **THEN** both TVs are configured with their options and connect without pairing

#### Scenario: A stored TV without a long-press duration

- **GIVEN** a stored TV, or a backup, written before the long-press duration existed
- **WHEN** the driver reads it
- **THEN** the TV has a long-press duration of 800 milliseconds

#### Scenario: A stored TV without push-to-talk support

- **GIVEN** a stored TV, a backup, or a device list of the Python driver, written before push-to-talk support was stored
- **WHEN** the driver reads or imports it
- **THEN** the TV counts as not offering push-to-talk until the driver next connects to it, and its voice option is as stored

## ADDED Requirements

### Requirement: Push-to-talk support follows the TV

At every connection to a TV the driver SHALL compare whether the TV offers push-to-talk with what
is stored, and store it when it differs, also for a TV whose manufacturer and model are known.

#### Scenario: Learned at the first connection

- **GIVEN** a TV imported from the Python driver that offers push-to-talk
- **WHEN** the driver connects to it for the first time
- **THEN** the TV is stored as offering push-to-talk

#### Scenario: The TV no longer offers it

- **GIVEN** a TV stored as offering push-to-talk
- **WHEN** the driver connects and the TV no longer offers push-to-talk
- **THEN** the TV is stored as not offering it
