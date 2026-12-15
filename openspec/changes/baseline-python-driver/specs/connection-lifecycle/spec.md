# Spec Delta

## Purpose

The connection to a TV is the part of the driver that fails most often in the field. This
capability defines when the driver connects to a TV and disconnects from it, how it recovers from
a lost connection, and what the Remote is told about the availability of the device meanwhile.

## ADDED Requirements

### Requirement: The driver connects to a TV when a Remote needs it

The driver SHALL connect to a configured TV when a Remote connects to the driver, when a Remote
leaves standby, and when a Remote subscribes to an entity of that TV. The driver SHALL NOT wait
for a command to connect.

#### Scenario: A Remote connects

- **GIVEN** two configured TVs and no connection to them
- **WHEN** a Remote connects to the driver
- **THEN** the driver starts connecting to both TVs

#### Scenario: The Remote wakes up

- **GIVEN** a configured TV that was disconnected because the Remote entered standby
- **WHEN** the Remote leaves standby
- **THEN** the driver starts connecting to the TV without a delay

#### Scenario: An entity is subscribed

- **GIVEN** a configured TV without a connection
- **WHEN** a Remote subscribes to the media-player entity of that TV
- **THEN** the driver starts connecting to that TV

### Requirement: The driver disconnects from a TV nobody needs

The driver SHALL close the connection to a TV when the Remote disconnects from the driver, when
the Remote enters standby, when the last subscribed entity of that TV is unsubscribed, and when
the TV is removed from the configuration. After that the driver SHALL make no further connection
attempt to that TV until one of the events that require a connection occurs.

#### Scenario: The Remote enters standby

- **GIVEN** a connected TV
- **WHEN** the Remote enters standby
- **THEN** the connection to the TV is closed
- **AND** no reconnection is attempted while the Remote is in standby

#### Scenario: Standby during a connection attempt

- **GIVEN** a TV that is not reachable and that the driver keeps trying to connect to
- **WHEN** the Remote enters standby
- **THEN** the attempts stop

#### Scenario: One of two entities is unsubscribed

- **GIVEN** a TV with a subscribed media-player entity and a subscribed voice-assistant entity
- **WHEN** the voice-assistant entity is unsubscribed
- **THEN** the connection to the TV stays open

#### Scenario: The TV is removed

- **WHEN** a connected TV is removed in the setup flow
- **THEN** its connection is closed and no further attempt is made

### Requirement: There is at most one connection per TV

The driver SHALL hold at most one connection to the remote service of a TV and SHALL run at most
one connection attempt per TV at a time. A request to connect to a TV that is connected or being
connected SHALL NOT start another attempt.

#### Scenario: Connect requests overlap

- **GIVEN** the driver is connecting to a TV
- **WHEN** a Remote subscribes to an entity of that TV
- **THEN** the running attempt continues and no second one starts

#### Scenario: Already connected

- **GIVEN** a connected TV whose entity is shown as unavailable on the Remote
- **WHEN** a Remote subscribes to that entity
- **THEN** no new connection is opened
- **AND** the entity becomes available

### Requirement: A connection attempt is limited in time

A single attempt to connect to a TV SHALL be abandoned after 10 seconds without success and SHALL
count as failed.

#### Scenario: The TV does not answer

- **GIVEN** a TV that accepts the TCP connection but never completes the handshake
- **WHEN** the driver connects
- **THEN** the attempt ends after 10 seconds and is retried

### Requirement: Failed attempts are retried with a growing delay

While a TV is needed and cannot be connected, the driver SHALL keep retrying without limit. The
delay before the next attempt SHALL start at 0.75 seconds, grow by the factor 1.5 with every
failure, and not exceed 30 seconds. The time the failed attempt took SHALL be deducted from the
delay, which SHALL be at least 0.1 seconds.

#### Scenario: The TV is switched off at the mains

- **GIVEN** a TV that is not reachable
- **WHEN** the driver is asked to connect
- **THEN** it retries after about 0.75, 1.1, 1.7 and 2.5 seconds, and so on
- **AND** from the delay of 30 seconds on, every 30 seconds

#### Scenario: An attempt that timed out

- **GIVEN** the next delay would be 15 seconds
- **WHEN** the attempt before it failed after the full 10 seconds
- **THEN** the next attempt starts 5 seconds later

#### Scenario: The delay starts again after success or a new request

- **GIVEN** the delay has grown to 30 seconds
- **WHEN** the connection succeeds, or the connection is closed and requested again
- **THEN** the delay of a later failure starts at 0.75 seconds again

### Requirement: A lost connection is re-established

When an established connection is lost while the TV is still needed, the driver SHALL reconnect by
itself. The first attempt SHALL follow 0.1 seconds after the loss; the delay SHALL double with
every failure and not exceed 30 seconds.

#### Scenario: The TV restarts

- **GIVEN** a connected TV
- **WHEN** the TV closes the connection and is reachable again after 20 seconds
- **THEN** the driver is connected again without any action of the user

#### Scenario: The network drops for a moment

- **GIVEN** a connected TV
- **WHEN** the connection breaks and the TV is reachable again at once
- **THEN** the driver is connected again within a second

### Requirement: Entities are unavailable while there is no connection

The entities of a TV SHALL have the state "unavailable" while the driver has no connection to the
TV. When the connection is established, an entity that is "unavailable" SHALL become "unknown"
until the TV reports its state.

#### Scenario: Connection established

- **GIVEN** a TV whose media-player entity is "unavailable"
- **WHEN** the connection is established
- **THEN** the entity changes to "unknown", and to "on" or "off" once the TV reports its power state

#### Scenario: Connection closed

- **WHEN** the connection to a TV is closed or lost for good
- **THEN** every entity of that TV changes to "unavailable"

### Requirement: A short interruption does not make entities unavailable

When an established connection is lost and re-established within 1.5 seconds, the entities of the
TV SHALL NOT change to "unavailable". They SHALL change to "unavailable" when the connection is
not back after 1.5 seconds.

#### Scenario: Recovered in time

- **GIVEN** a connected TV with the entity state "on"
- **WHEN** the connection is lost and re-established after 0.5 seconds
- **THEN** the Remote never sees the entity as "unavailable"

#### Scenario: Not recovered in time

- **GIVEN** a connected TV
- **WHEN** the connection is lost and is not back after 1.5 seconds
- **THEN** the entities change to "unavailable"
- **AND** change back when the connection is re-established

#### Scenario: A requested disconnect is not an interruption

- **WHEN** the connection is closed because the Remote enters standby
- **THEN** the entities change to "unavailable" at once

### Requirement: Connected means a usable connection, not a TV that is on

Whether a TV counts as connected SHALL depend only on whether the connection to it is open. A TV
that is in standby and keeps the connection open is connected, and its entities are available with
the state "off".

#### Scenario: The TV is in standby

- **GIVEN** a connected TV
- **WHEN** the TV is switched to standby and keeps the connection
- **THEN** the media-player entity has the state "off", not "unavailable"

### Requirement: A rejected identity stops the attempts

When a TV rejects the identity of the driver, the driver SHALL stop connecting to it, set its
entities to "unavailable", and mark the device as needing pairing. The mark SHALL be stored. The
driver SHALL try again at the next event that requires a connection, and SHALL remove the mark
when a connection succeeds.

#### Scenario: The pairing was removed on the TV

- **GIVEN** a configured TV on which the user reset the paired remotes
- **WHEN** the driver connects
- **THEN** it does not retry on its own
- **AND** the device is marked as needing pairing, also after a restart of the driver

#### Scenario: Rejected while reconnecting

- **GIVEN** a connected TV
- **WHEN** the connection is lost and the TV rejects the identity at the reconnection
- **THEN** the reconnection stops and the device is marked as needing pairing

#### Scenario: Another try after wake-up

- **GIVEN** a device marked as needing pairing
- **WHEN** the Remote leaves standby
- **THEN** the driver makes one new connection attempt

#### Scenario: The mark is removed

- **GIVEN** a device marked as needing pairing
- **WHEN** a connection to it succeeds
- **THEN** the mark is removed and stored

### Requirement: Only a rejected identity counts as a pairing problem

The driver SHALL treat a failed connection as "pairing required" only when the TV refused the
identity. Every other failure of the handshake, including a connection that breaks during it, SHALL
be a failed attempt that is retried.

#### Scenario: The link drops during the handshake

- **GIVEN** a paired TV
- **WHEN** the connection breaks in the middle of the TLS handshake
- **THEN** the device is not marked as needing pairing
- **AND** the attempt is retried

### Requirement: A TV with a new address is found again

While a needed TV cannot be connected for 30 seconds, the driver SHALL search the network for it,
and repeat the search every 30 seconds. When it finds the same device at another address, it SHALL
use that address for the following attempts and store it. A failing search SHALL NOT stop the
connection attempts.

#### Scenario: The router gave the TV a new address

- **GIVEN** a configured TV whose address changed
- **WHEN** the driver could not connect for 30 seconds
- **THEN** it finds the TV at the new address, connects, and stores the new address

#### Scenario: The network is not ready

- **GIVEN** the search fails because the network interface is not up yet
- **WHEN** the driver keeps trying to connect
- **THEN** the attempts continue and the search is repeated

### Requirement: A new address is only taken from the same device

The driver SHALL take over a discovered address only when the device at that address is the
configured device, identified by the identifier in its certificate. The name of a device SHALL
NOT be sufficient.

#### Scenario: Two TVs with the same name

- **GIVEN** two configured TVs of the same model and name, one of them switched off
- **WHEN** the driver searches for the one that is switched off
- **THEN** it does not take over the address of the other

### Requirement: TVs are connected independently of each other

The state of the connection to one TV SHALL NOT delay or prevent the connection to another, nor
the handling of commands for another.

#### Scenario: One of two TVs is unreachable

- **GIVEN** two configured TVs, one of them unreachable
- **WHEN** a Remote connects to the driver
- **THEN** the reachable TV is connected and controllable while the attempts for the other continue

### Requirement: Connection failures never stop the driver

No failure of a connection, of a connection attempt or of a search SHALL end the driver or end the
attempts for a TV that is still needed.

#### Scenario: An unexpected error during reconnection

- **GIVEN** a TV the driver is reconnecting to
- **WHEN** an attempt fails with an error the driver does not expect
- **THEN** the error is logged and the reconnection continues
