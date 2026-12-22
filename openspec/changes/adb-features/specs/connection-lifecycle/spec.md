# Spec Delta

## ADDED Requirements

### Requirement: ADB is connected while the remote connection is up

For a TV with ADB, the driver SHALL connect to the TV's ADB port when the Android TV Remote
connection becomes ready, and close that connection when the remote connection ends or nobody uses
the TV. It SHALL keep at most one ADB connection per TV, apart from the setup and a removal. Each
attempt SHALL be limited to 10 seconds.

#### Scenario: Remote wakes up

- **GIVEN** a TV with ADB
- **WHEN** a Remote uses the TV and the remote connection is ready
- **THEN** the driver connects to the port the user set for ADB

#### Scenario: Remote in standby

- **WHEN** nobody uses the TV any more
- **THEN** the ADB connection is closed with the remote connection

### Requirement: ADB never makes entities unavailable

The state of the ADB connection SHALL NOT change the connection state the driver reports for the
TV's entities. Connecting to ADB, a failed attempt and a lost connection SHALL NOT delay a command.
The commands of a TV run one after another, so a command that follows a selection over ADB SHALL wait
for the TV's answer to it, for at most 5 seconds.

#### Scenario: ADB does not answer

- **GIVEN** the remote connection is up and the TV's ADB port does not answer
- **WHEN** the Remote reads the media player and sends `volume_up`
- **THEN** the state follows the TV and the key is sent at once

#### Scenario: A key behind a selection

- **GIVEN** a TV with ADB connected that does not answer the request to open an app
- **WHEN** the Remote selects the app and then sends `volume_up`
- **THEN** the key is sent 5 seconds after the request at the latest

### Requirement: ADB is retried until it answers

While the TV is on, a failed attempt or a lost ADB connection SHALL be retried with the delays of
the remote connection for as long as ADB is wanted. The driver SHALL NOT take such a failure for a
TV that does not know the key. The log SHALL report the first failure in a row. Of connections that
the TV ends soon again and again, it SHALL report the first three in a row, and further ones at debug
only.

#### Scenario: A TV that starts ADB late

- **GIVEN** a TV whose ADB answers 6 minutes after a restart
- **WHEN** ADB begins to answer
- **THEN** the driver is connected within the longest delay of the reconnection settings and the time of one attempt, and the TV is not marked

### Requirement: ADB in the TV's standby

An open ADB connection SHALL be kept when the TV goes to standby. When it ends while the TV is in
standby, the driver SHALL NOT take that as a failure and SHALL NOT connect again before the TV is on.

#### Scenario: The TV ends the connection

- **GIVEN** a TV with ADB in standby that resets the connection after 11 minutes
- **WHEN** the TV is switched on
- **THEN** the driver connects again at once, and no failure was reported in between

#### Scenario: The TV keeps the connection

- **GIVEN** a TV with ADB in standby that keeps the connection
- **WHEN** the TV is switched on
- **THEN** ADB is used on the same connection

### Requirement: A TV that does not know the ADB key is not retried

When the TV does not accept the stored key, the driver SHALL store the mark that ADB needs the user,
SHALL NOT connect to ADB again until the user set ADB up again, and SHALL NOT offer the key to the
TV. The remote connection SHALL stay as it is.

#### Scenario: Key removed on the TV

- **GIVEN** the user removed the allowed keys in the TV's developer options
- **WHEN** the driver connects to ADB
- **THEN** the TV shows no dialog, the TV is marked, and the remote control keeps working

### Requirement: A TV that asks for TLS is not retried at once

When the ADB of the TV asks for an encrypted connection, the driver SHALL report it in the log and
SHALL try again when the remote connection is opened the next time.

#### Scenario: Wireless debugging only

- **GIVEN** a TV whose ADB port was changed to one that asks for TLS
- **WHEN** the driver connects to it
- **THEN** no further attempt is made while the remote connection stays up, and the TV is not marked
