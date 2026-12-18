# Spec Delta

## Purpose

The client of the NVIDIA SHIELD's own remote service, used next to the Android TV Remote protocol
to pair with a SHIELD, list its installed apps and launch an app by its package.

## ADDED Requirements

### Requirement: The SHIELD's service is reached over TLS on port 8987

The client SHALL connect to the SHIELD's remote service on TCP port 8987 with TLS, accept the
SHIELD's self-signed certificate, verify the handshake signature, and report the certificate's
SHA-256 fingerprint. It SHALL present a client certificate only when it has an identity issued by
that SHIELD. A SHIELD is found by mDNS under `_nv_shield_remote._tcp`; the TXT record `SERVER`
holds its device identifier.

#### Scenario: First connection

- **WHEN** the client connects without an identity
- **THEN** the TLS handshake completes without a client certificate
- **AND** the fingerprint of the SHIELD's certificate is reported

#### Scenario: Connection with an identity

- **WHEN** the client connects with the identity the SHIELD issued
- **THEN** that identity's certificate is the TLS client certificate

### Requirement: Every message is one write, and a long one is announced

The client SHALL send each message in one write and SHALL never combine two messages in one
write. A message longer than 2048 bytes SHALL be preceded, in a write of its own, by a message
that carries only its length in bytes.

#### Scenario: A short message

- **WHEN** the client sends a message of 40 bytes
- **THEN** the SHIELD receives those 40 bytes in one write and nothing else in it

#### Scenario: A long message

- **WHEN** the client sends a message of 3000 bytes
- **THEN** the SHIELD first receives a message announcing 3000 bytes
- **AND** then the 3000 bytes

### Requirement: Received messages are found however the reads are cut

The client SHALL find each message the SHIELD sends regardless of how the received bytes are
split into reads: a read MAY hold part of a message or several messages. After an announcement,
exactly the announced number of bytes SHALL be one message. A message whose content cannot be
decoded SHALL be ignored; a stream that cannot be split into messages SHALL end the connection as
a protocol error.

#### Scenario: Two messages in one read

- **WHEN** one read holds the access level answer and a volume report
- **THEN** both are taken as separate messages

#### Scenario: An announced app list in pieces

- **WHEN** the SHIELD announces 30000 bytes and they arrive in four reads
- **THEN** the 30000 bytes are decoded as one app list

#### Scenario: Undecodable content

- **WHEN** a complete message of the apps service holds a body that does not decode
- **THEN** it is ignored and the connection stays open

### Requirement: A session starts with a greeting

After TLS the client SHALL send a greeting with its name and the services it supports, and SHALL
report the SHIELD's answer: the access level (full or none), the SHIELD's name and the services
the SHIELD offers. Before a full access level, the client SHALL send nothing but host information
and pairing requests; other requests SHALL be refused by the client without being sent.

#### Scenario: A paired client

- **WHEN** the client greets with an identity the SHIELD knows
- **THEN** the access level is reported as full, with the SHIELD's name and offered services

#### Scenario: A request before authorisation

- **WHEN** the access level is none and the caller asks for the app list
- **THEN** the request is refused as not authorised and nothing is sent to the SHIELD

### Requirement: Only offered services are used

The client SHALL refuse, without sending anything, a request for a service the SHIELD did not
announce in its access level answer, because the SHIELD closes the connection for it.

#### Scenario: A SHIELD without the apps service

- **WHEN** the SHIELD's access level answer does not include the apps service and the caller asks
  for the app list
- **THEN** the request is refused as not offered and the connection stays open

### Requirement: Pairing shows a code on the TV and returns the identity

To pair, the client SHALL ask for a code, which the SHIELD shows on the TV, and SHALL send the
code the user read with the client identifier. On success the client SHALL return the private key
and certificate the SHIELD created, and the connection SHALL be authorised without a reconnect.
The client identifier SHALL be unique per client installation; pairing again under it replaces
the earlier identity.

#### Scenario: Successful pairing

- **WHEN** the client asks for a code and sends the six digits the TV shows
- **THEN** the identity (private key and certificate) is returned
- **AND** the access level of the connection is full

### Requirement: A failed code can be retried

A wrong code, an expired code (shown longer than the SHIELD allows) and a code replaced by another
client's request SHALL each be reported as such. After any of them the client SHALL allow a new
code request on the same connection. A failure of the SHIELD to create the identity SHALL end the
pairing.

#### Scenario: A mistyped code

- **WHEN** the client sends a wrong code
- **THEN** a wrong code is reported
- **AND** a new code request on the same connection shows a new code

#### Scenario: An expired code

- **WHEN** the user does not enter the code in time
- **THEN** an expired code is reported

### Requirement: An identity the SHIELD no longer knows is told apart

When the client greets with an identity and the SHIELD answers with access level none, the client
SHALL report that the SHIELD does not know the identity, distinct from a failed or lost
connection, so the owner can ask the user to pair again.

#### Scenario: After a factory reset

- **WHEN** the client greets with an identity issued before the SHIELD was reset
- **THEN** "not paired" is reported, not a connection failure

### Requirement: Host information is available before pairing

The client SHALL ask for host information on request, also before pairing, and report the
SHIELD's device name, address, port and device identifier. The device identifier stays the same
until a factory reset.

#### Scenario: An unpaired SHIELD

- **WHEN** the access level is none and the caller asks for host information
- **THEN** the device name, address, port and device identifier are reported

### Requirement: Installed apps are listed

On request the client SHALL report the SHIELD's installed apps with package, name, category,
whether the app has a TV launcher entry, whether it is enabled, and its banner address.
Duplicate packages SHALL be reported once, keeping the first. At most 1000 apps SHALL be kept.
Without an answer within 10 seconds, "no answer" SHALL be reported and the connection SHALL stay.

#### Scenario: A list with duplicates

- **WHEN** the SHIELD's list holds YouTube twice
- **THEN** YouTube is reported once

#### Scenario: No answer

- **WHEN** the SHIELD sends no list within 10 seconds
- **THEN** "no answer" is reported and the connection stays open

### Requirement: An app is launched by its package with a result

On request the client SHALL ask the SHIELD to start an app by its package and report whether it
started, does not exist on the SHIELD, or got no answer within 10 seconds. One launch SHALL wait
at a time; a second launch while one waits SHALL be refused as busy.

#### Scenario: An installed app

- **WHEN** the caller launches `com.netflix.ninja` and the SHIELD starts it
- **THEN** "started" is reported

#### Scenario: A package that is not installed

- **WHEN** the caller launches a package the SHIELD does not have
- **THEN** "no such app" is reported

### Requirement: Installed, updated and removed apps are reported

The client SHALL report each app the SHIELD reports as installed, updated or removed, with its
package and, unless removed, its name and the other fields of the list.

#### Scenario: An app is removed

- **WHEN** the SHIELD reports that an app was removed
- **THEN** the removal with its package is reported to the caller

### Requirement: A silent connection counts as lost

After the greeting the client SHALL send a round-trip message every 5 seconds. When nothing has
been received for 16 seconds, the client SHALL end the connection and report it as lost.

#### Scenario: The SHIELD stops answering

- **WHEN** nothing arrives from the SHIELD for 16 seconds
- **THEN** the connection ends and is reported as lost

### Requirement: Received messages are bounded

The client SHALL end the connection as a protocol error when the SHIELD announces a message
longer than 1 MiB, or when more than 64 KiB arrive without a complete message.

#### Scenario: An oversized announcement

- **WHEN** the SHIELD announces a message of 2 MiB
- **THEN** the connection ends with a protocol error

### Requirement: Nothing secret is logged

The client SHALL NOT log, at any level, a pairing code, the client identifier, the private key,
the certificate or the content of a pairing result.

#### Scenario: Pairing at trace level

- **WHEN** a pairing is completed with logging at trace level
- **THEN** the log holds neither the code nor the key nor the certificate
