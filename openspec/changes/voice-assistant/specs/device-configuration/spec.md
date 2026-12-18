# Spec Delta

## MODIFIED Requirements

### Requirement: What is stored for a TV

The driver SHALL store for every configured TV: its identifier, its name, its network address,
its manufacturer and model, whether it needs pairing, its options (Google Cast media information,
Google Cast volume with its volume step, app names and icons from the internet, voice,
push-to-talk, the long-press duration), and the client identity the TV was paired with. The
identity SHALL be part of the stored TV, so that a backup of the configured TVs holds the pairing.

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

#### Scenario: A stored TV without push-to-talk

- **GIVEN** a stored TV, a backup, or a device list of the Python driver, written before push-to-talk existed
- **WHEN** the driver reads or imports it
- **THEN** the TV has push-to-talk on, and its voice option as stored
