# connection-lifecycle Specification

## Purpose

The connection to a TV is the part of the driver that failed most often in the field. This
capability defines when the driver connects to a TV and disconnects from it, how it recovers from
a lost connection, and what the Remote is told about the availability of the device meanwhile. A
TV can have two connections, the remote service and Google Cast; they are governed together.

## Requirements

### Requirement: The driver connects to a TV while a Remote uses it

A Remote uses a TV while it is connected to the driver, authenticated, not in standby, and
subscribed to at least one entity of the TV. The driver SHALL connect to a configured TV when a
Remote starts to use it, and SHALL NOT wait for a command to connect.

#### Scenario: A Remote connects and subscribes

- **GIVEN** two configured TVs and no connection to them
- **WHEN** a Remote connects to the driver and subscribes to the entities of both TVs
- **THEN** the driver starts connecting to both TVs

#### Scenario: The Remote wakes up

- **GIVEN** a configured TV that was disconnected because the Remote entered standby
- **WHEN** the Remote leaves standby
- **THEN** the driver starts connecting to the TV without a delay

#### Scenario: An entity is subscribed

- **GIVEN** a configured TV without a connection
- **WHEN** a Remote subscribes to the media-player entity of that TV
- **THEN** the driver starts connecting to that TV

### Requirement: The driver disconnects from a TV nobody uses

The driver SHALL close the connections to a TV when no Remote uses it anymore — the last Remote
disconnected, entered standby or unsubscribed the last entity of the TV — and when the TV is
removed from the configuration. After that it SHALL make no connection attempt to that TV until a
Remote starts to use it again.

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

#### Scenario: A second Remote

- **GIVEN** a TV that one Remote uses and that is connected
- **WHEN** a second Remote subscribes to an entity of that TV
- **THEN** no new connection is opened

### Requirement: A connection attempt is limited in time

A single attempt to connect to a TV SHALL be abandoned after 10 seconds without success and SHALL
count as failed.

#### Scenario: The TV does not answer

- **GIVEN** a TV that accepts the TCP connection but never completes the handshake
- **WHEN** the driver connects
- **THEN** the attempt ends after 10 seconds and is retried

### Requirement: Failed attempts are retried with a growing delay

While a TV is used and not connected, the driver SHALL retry without limit, with one policy for a
first connection and for a lost one. After a failed attempt the next SHALL wait about 0.5 seconds,
then twice the delay before, up to 30 seconds, each shortened by a random part of up to a fifth.
A delay SHALL count from the start of the failed attempt. Two attempts SHALL be at least 50 ms
apart.

#### Scenario: The TV is switched off at the mains

- **GIVEN** a TV that is not reachable
- **WHEN** a Remote starts to use it
- **THEN** the driver tries at once, then after about 0.5, 1, 2 and 4 seconds, and so on
- **AND** from the delay of 30 seconds on, about every 30 seconds

#### Scenario: An attempt that timed out

- **GIVEN** the next delay would be 16 seconds
- **WHEN** the attempt before it failed after the full 10 seconds
- **THEN** the next attempt starts about 6 seconds later

### Requirement: Some attempts are made at once

The first attempt after a Remote starts to use a TV, also while the driver waits for the next
attempt, and the first attempt after a connection that was up for 30 seconds or more, SHALL be
made at once, and the delays SHALL start over.

#### Scenario: Wake-up while waiting

- **GIVEN** the driver waits 30 seconds for the next attempt to an unreachable TV
- **WHEN** a Remote leaves standby and uses the TV
- **THEN** the next attempt is made at once

### Requirement: A lost connection is re-established

When an established connection is lost while the TV is still used, the driver SHALL reconnect by
itself, as the retry requirements define.

#### Scenario: The TV restarts

- **GIVEN** a connected TV
- **WHEN** the TV closes the connection and is reachable again after 20 seconds
- **THEN** the driver is connected again without any action of the user

#### Scenario: The network drops for a moment

- **GIVEN** a connected TV
- **WHEN** the connection breaks and the TV is reachable again at once
- **THEN** the driver is connected again within a second

### Requirement: Entities are unavailable while a used TV cannot be reached

The entities of a TV SHALL have the state "unavailable" while the TV is used and an attempt to
connect to it failed, until a connection is established. When it is, each entity SHALL show its
last known state, or "unknown" if it has none, until the TV reports its state.

#### Scenario: TV not reachable

- **GIVEN** a TV that a Remote uses
- **WHEN** an attempt to connect to it fails
- **THEN** every entity of that TV changes to "unavailable"

#### Scenario: Connection established

- **GIVEN** a TV whose media-player entity is "unavailable"
- **WHEN** the connection is established
- **THEN** the entity shows its last known state, or "unknown", and "on" or "off" once the TV reports its power state

### Requirement: A short interruption does not make entities unavailable

When an established connection is lost, the entities of the TV SHALL keep their state while the
driver makes its first attempt to reconnect, which is made at once. They SHALL change to
"unavailable" only when that attempt fails.

#### Scenario: Recovered at once

- **GIVEN** a connected TV with the entity state "on"
- **WHEN** the connection is lost and the immediate attempt to reconnect succeeds
- **THEN** the Remote never sees the entity as "unavailable"

#### Scenario: Not recovered

- **GIVEN** a connected TV
- **WHEN** the connection is lost and the immediate attempt to reconnect fails
- **THEN** the entities change to "unavailable"
- **AND** change back when a later attempt succeeds

### Requirement: A disconnect nobody needs keeps the states

When the driver closes the connection because no Remote uses the TV anymore, the entities SHALL
keep their state; they SHALL NOT change to "unavailable" for that reason.

#### Scenario: Standby

- **GIVEN** a connected TV with the entity state "on"
- **WHEN** the only Remote enters standby and the connection is closed
- **THEN** the entity keeps the state "on" and does not become "unavailable"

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
driver SHALL try again when a Remote starts to use the TV again or the TV is paired again, and
SHALL remove the mark when a connection succeeds.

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

While a used TV cannot be connected for 30 seconds, the driver SHALL search the network for it,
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

### Requirement: One owner governs the connections of a TV

All connections to one TV — the remote service and, where enabled, Google Cast — SHALL be opened,
closed and re-established by one owner per TV. A result, message or timer of a connection or
attempt that has ended SHALL NOT change the state the driver reports or start an attempt.

#### Scenario: A late answer of an old connection

- **GIVEN** a connection to a TV was lost and a new one is established
- **WHEN** a message of the lost connection arrives late
- **THEN** it is ignored, and the entity shows what the new connection reports

#### Scenario: Google Cast while the remote connection is lost

- **GIVEN** a TV with Google Cast enabled, whose remote connection is lost
- **WHEN** the driver reconnects
- **THEN** Google Cast is closed with the lost connection and opened again after the remote connection is up, by the same owner

### Requirement: TVs are connected independently of each other

The state of the connection to one TV SHALL NOT delay or prevent the connection to another, nor
the handling of commands for another.

#### Scenario: One of two TVs is unreachable

- **GIVEN** two configured TVs, one of them unreachable
- **WHEN** a Remote connects to the driver
- **THEN** the reachable TV is connected and controllable while the attempts for the other continue

### Requirement: Connection failures never stop the driver

No failure of a connection, of a connection attempt or of a search SHALL end the driver or end the
attempts for a TV that is still used.

#### Scenario: An unexpected error during reconnection

- **GIVEN** a TV the driver is reconnecting to
- **WHEN** an attempt fails with an error the driver does not expect
- **THEN** the error is logged and the reconnection continues

### Requirement: A key press that wakes the Remote reaches the TV

A command that wakes the Remote from standby SHALL make the driver connect to the TV at once and
SHALL be carried out once the TV is connected within 1.5 seconds. Otherwise it SHALL be answered
"service unavailable", as soon as the attempt fails or the 1.5 seconds have run out, and SHALL NOT
be sent later.

#### Scenario: The TV connects within the wait

- **GIVEN** a configured TV that was disconnected because the Remote entered standby
- **WHEN** a button press on the Remote in standby sends a key for the TV, and the TV is connected
  800 milliseconds later
- **THEN** the key reaches the TV once it is connected
- **AND** the result is "ok"

#### Scenario: The TV does not answer

- **GIVEN** a configured TV that was disconnected because the Remote entered standby and does not
  answer any more
- **WHEN** a button press on the Remote in standby sends a key for the TV
- **THEN** the result is "service unavailable" 1.5 seconds after the command
- **AND** the key is not sent to the TV later

#### Scenario: The attempt fails at once

- **GIVEN** a configured TV that was disconnected because the Remote entered standby and now
  refuses connections
- **WHEN** a button press on the Remote in standby sends a key for the TV
- **THEN** the result is "service unavailable" as soon as the attempt has failed, before the 1.5
  seconds have run out
