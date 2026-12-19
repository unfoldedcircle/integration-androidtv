# Spec Delta

## ADDED Requirements

### Requirement: A SHIELD's service is connected while the remote connection is up

For a SHIELD paired for its apps, the driver SHALL connect to the SHIELD's service when the
Android TV Remote connection becomes ready, keep it while that connection is up, and close it
when that connection ends or nobody uses the TV. It SHALL keep at most one such connection per
TV, and each attempt SHALL be limited to 10 seconds.

#### Scenario: Remote wakes up

- **GIVEN** a SHIELD paired for its apps
- **WHEN** a Remote uses the TV and the remote connection is ready
- **THEN** the driver connects to the SHIELD's service

#### Scenario: Remote in standby

- **WHEN** nobody uses the TV any more
- **THEN** the connection to the SHIELD's service is closed with the remote connection

### Requirement: The SHIELD's service never makes entities unavailable

The state of the connection to the SHIELD's service SHALL NOT change the state the driver reports
for the TV's entities. While it is not connected, the entities SHALL work through the Android TV
Remote connection, with the source list that was read last.

#### Scenario: SHIELD service down

- **GIVEN** the remote connection is up and the SHIELD's service does not answer
- **WHEN** the Remote reads the media player
- **THEN** its state follows the TV and its source list is the kept one

### Requirement: A lost SHIELD service connection is retried

A failed attempt or a lost connection to the SHIELD's service SHALL be retried while it is wanted,
with the delays of the remote connection (`Failed attempts are retried with a growing delay`).

#### Scenario: SHIELD service restarts

- **GIVEN** the connection to the SHIELD's service is lost while the remote connection stays up
- **WHEN** the service answers again
- **THEN** the driver connects again after the delay and reads the list again

### Requirement: A SHIELD that forgot the apps pairing is not retried

When the SHIELD answers a connection with the stored identity of the apps as not paired, the
driver SHALL store the mark that the apps need pairing, SHALL NOT connect to the SHIELD's service
again until a new identity of the apps is stored, and SHALL keep the remote connection as it is.

#### Scenario: Unpaired on the SHIELD

- **GIVEN** the user removed the Remote's pairing on the SHIELD
- **WHEN** the driver connects to the SHIELD's service
- **THEN** the TV is marked, no further attempt is made, and the remote control keeps working
