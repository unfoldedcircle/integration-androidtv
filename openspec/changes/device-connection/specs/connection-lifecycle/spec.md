# Spec Delta

## MODIFIED Requirements

### Requirement: A short interruption does not make entities unavailable

When an established connection that was up for 30 seconds or more is lost, the entities of the TV
SHALL keep their state while the driver makes its first attempt to reconnect, which is made at
once. They SHALL change to "unavailable" only when that attempt fails.

#### Scenario: Recovered at once

- **GIVEN** a TV connected for a minute with the entity state "on"
- **WHEN** the connection is lost and the immediate attempt to reconnect succeeds
- **THEN** the Remote never sees the entity as "unavailable"

#### Scenario: Not recovered

- **GIVEN** a TV connected for a minute
- **WHEN** the connection is lost and the immediate attempt to reconnect fails
- **THEN** the entities change to "unavailable"
- **AND** change back when a later attempt succeeds

## ADDED Requirements

### Requirement: A connection that ends soon counts as a failed attempt

When a connection is lost less than 30 seconds after it was established, the driver SHALL treat
it as a failed attempt: the entities of the TV SHALL change to "unavailable", and the next attempt
SHALL wait the next delay of the retry policy, counted from the loss. The delays SHALL NOT start
over.

#### Scenario: A TV that drops every connection at once

- **GIVEN** a TV that accepts each connection and closes it after a second
- **WHEN** a Remote uses it for a minute
- **THEN** the pauses between the connections grow as for failed attempts, up to the TV's maximum
  delay
- **AND** the entities are "unavailable" between the connections

#### Scenario: Lost soon after a wake

- **GIVEN** a Remote woke up and the driver connected to the TV 10 seconds ago
- **WHEN** the connection is lost
- **THEN** the entities change to "unavailable" and the next attempt follows after about 0.5 seconds

### Requirement: Another device at the address is not a pairing problem

When a TV rejects the identity of the driver, the driver SHALL first read the identifier in the
certificate of the device at that address. When it is the identifier of another device, the
driver SHALL NOT mark the TV as needing pairing; it SHALL count the attempt as failed and search
for the TV at once. When it is the TV's own identifier, or it cannot be read, the identity counts
as rejected.

#### Scenario: Two TVs swapped their addresses

- **GIVEN** two paired TVs that got each other's address from the router
- **WHEN** the driver connects to the first at its stored address and the second TV rejects the identity
- **THEN** the first TV is not marked as needing pairing
- **AND** the driver searches for it, finds it at the other address and connects

#### Scenario: The pairing was removed on the TV

- **GIVEN** a TV on which the user reset the paired remotes
- **WHEN** the TV rejects the identity and its certificate carries its own identifier
- **THEN** the TV is marked as needing pairing and the attempts stop

### Requirement: An address that was found is tried at once

When a search finds the TV at another address, the next attempt SHALL be made at once to that
address, and the delays SHALL start over. An attempt that runs when the address is found SHALL be
completed first.

#### Scenario: Found while waiting

- **GIVEN** the driver waits for the next attempt to a TV that got a new address
- **WHEN** the search finds the TV at the new address
- **THEN** the driver connects to the new address without waiting for the rest of the delay

### Requirement: A TV without a usable identity is not connected

The driver SHALL make no connection attempt to a TV that has no stored identity, or one that
cannot be used, until the TV is paired again. While a Remote uses such a TV, its entities SHALL
be "unavailable", and its commands SHALL be answered with "conflict".

#### Scenario: Imported without its identity

- **GIVEN** a TV taken over from the Python driver without its identity files
- **WHEN** a Remote uses it
- **THEN** no connection attempt is made, its entities are "unavailable" and a command is answered with "conflict"

#### Scenario: Paired again

- **GIVEN** a used TV without a usable identity
- **WHEN** the TV is paired again in the setup
- **THEN** the driver connects to it at once

### Requirement: A TV without an address is searched at once

When a Remote uses a TV whose stored address is empty, the driver SHALL search the network for it
at once, and then every 30 seconds, as for a TV with a new address. Its entities SHALL be
"unavailable" until the TV is found and connected.

#### Scenario: No address stored

- **GIVEN** a configured TV without an address
- **WHEN** a Remote starts to use it
- **THEN** the driver searches at once, finds the TV by the identifier in its certificate, stores the address and connects
