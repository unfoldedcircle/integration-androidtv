# androidtv-remote-protocol Specification

## Purpose

The driver talks to a TV with version 2 of the Android TV Remote Service protocol, the protocol
of the Google TV app. Google does not publish it. The Python driver leaves it to the library
`androidtvremote2`; the Rust driver implements it. This capability records what a client has to
do on the wire so that every TV that works with the Python driver works with the Rust driver,
and so that an existing pairing stays valid.

## Requirements

### Requirement: Two services, both over TLS

The client SHALL reach the pairing service of a TV on TCP port 6467 and its remote service on TCP
port 6466, both over TLS. It SHALL present its client certificate on both. It SHALL accept the
certificate of the TV without a check against a certificate authority and without a check of the
host name: TVs use self-signed certificates.

#### Scenario: Self-signed TV certificate

- **WHEN** the client connects to port 6466 of a TV with a self-signed certificate
- **THEN** the TLS connection is established

#### Scenario: Old TV

- **GIVEN** a TV that the Python driver connects to
- **WHEN** the Rust driver connects with the same identity
- **THEN** the TLS connection is established: no TLS version or cipher the TV needs is missing

### Requirement: The client identity is an RSA certificate

The client identity SHALL be an RSA key of 2048 bits with the public exponent 65537 and a
self-signed certificate for it, signed with SHA-256, whose common name is the client name. The
client SHALL accept an existing identity with the key in PKCS#1 or PKCS#8 PEM form. An identity
SHALL be valid for at least ten years.

#### Scenario: Identity of the Python driver

- **GIVEN** a certificate and a PKCS#1 key written by the Python driver, and a TV paired with them
- **WHEN** the client connects to the remote service with them
- **THEN** the TV accepts the client without pairing

#### Scenario: New identity

- **WHEN** the client creates an identity and pairs a TV with it
- **THEN** the TV accepts the pairing and later connections with that identity

### Requirement: Messages are protobuf messages with a length prefix

On both services every message SHALL be sent as its length, encoded as a protobuf varint,
followed by the encoded message. The pairing service uses the message `OuterMessage` of
`polo.proto`, the remote service `RemoteMessage` of `remotemessage.proto`. A receiver SHALL cope
with messages that arrive in parts or several at once, the split being anywhere, also inside the
length.

#### Scenario: Message in two parts

- **WHEN** a message arrives split after the first byte of a two-byte length
- **THEN** it is handled once it is complete

#### Scenario: Two messages at once

- **WHEN** two messages arrive in one read
- **THEN** both are handled, in order

### Requirement: A stream that cannot be read ends the connection

When a length prefix is not a valid varint, or announces a message larger than the client
accepts, the client SHALL close the connection. A message of the remote service whose content
cannot be decoded SHALL be ignored. A message with fields or a type the client does not know
SHALL be ignored without closing the connection.

#### Scenario: Unknown message type

- **WHEN** the TV sends a remote message of a type the client does not know
- **THEN** the connection stays up and later messages are handled

#### Scenario: Corrupt length

- **WHEN** the length prefix cannot be decoded
- **THEN** the connection is closed

### Requirement: The TV names itself in its certificate

The client SHALL take the name and the MAC address of a TV from the subject of its certificate.
The MAC address is the last part of the common name, split at `/`. The name is the last part of
the `dnQualifier`, split at `/`, when the subject has one; otherwise the part before the last of
the common name; otherwise the whole common name.

#### Scenario: SHIELD

- **WHEN** the subject is `CN=atvremote/darcy/darcy/SHIELD Android TV/00:11:22:33:44:55`
- **THEN** the name is `SHIELD Android TV` and the MAC address `00:11:22:33:44:55`

#### Scenario: Nexus Player

- **WHEN** the subject has `dnQualifier=fugu/fugu/Nexus Player` and `CN=atvremote/00:11:22:33:44:55`
- **THEN** the name is `Nexus Player` and the MAC address `00:11:22:33:44:55`

### Requirement: Pairing is a fixed exchange

Every pairing message SHALL carry protocol version 2 and status OK. The client SHALL send a
pairing request with its client name and the service name `atvremote`; answer the
acknowledgement with options (preferred role "input", encoding hexadecimal with 6 symbols);
answer the options of the TV with a configuration (client role "input", the same encoding). With
the acknowledgement of the configuration the TV shows a code.

#### Scenario: Code shown

- **WHEN** the client runs the exchange up to the configuration acknowledgement
- **THEN** the TV shows a code of six hexadecimal characters and the client name

### Requirement: The secret is a hash over both public keys and the code

A code SHALL be six hexadecimal characters, upper or lower case. The secret SHALL be the SHA-256
hash over, in this order: the modulus and the exponent of the client's public key, the modulus
and the exponent of the TV's public key, each as unsigned big-endian bytes without leading zeros,
and the last four characters of the code as two bytes.

#### Scenario: Correct code

- **WHEN** the user enters the code the TV shows
- **THEN** the secret is sent and the TV acknowledges it: the identity is paired

#### Scenario: Not a code

- **WHEN** the user enters five characters, or a character that is not hexadecimal
- **THEN** the client reports a wrong code without sending anything

### Requirement: A wrong code is found before it is sent

When the first byte of the hash differs from the value of the first two characters of the code,
the code is wrong. The client SHALL report that, SHALL NOT send anything to the TV, and SHALL
keep the pairing open so that another code can be entered.

#### Scenario: Mistyped code

- **WHEN** the user enters a code whose first two characters do not match the hash
- **THEN** the client reports a wrong code, and the pairing goes on with the code entered next

### Requirement: A pairing that does not proceed fails

Each step of the pairing SHALL be answered by the TV within 10 seconds; otherwise the client
SHALL close the connection and report that the TV does not answer. A message with a status other
than OK, or a message the exchange does not expect, SHALL end the pairing with an error and close
the connection.

#### Scenario: TV rejects

- **WHEN** the TV answers the secret with a status other than OK
- **THEN** the pairing ends with an error and the connection is closed

### Requirement: The remote service starts with a negotiation

After the TLS connection to the remote service, the TV sends its configuration with its device
information (manufacturer, model, version) and the features it supports. The client SHALL answer
with the features it wants and the TV supports, and with its own device information. It SHALL
answer the "set active" message of the TV with the same features. The connection is usable when
the TV has sent "remote start".

#### Scenario: Connection becomes usable

- **WHEN** the client has answered configuration and "set active" and the TV sends "remote start"
- **THEN** the connection is usable, and manufacturer and model of the TV are known

### Requirement: Features are a bit set

The features SHALL be encoded as bits: ping 1, key 2, input method 4, voice 8, power 32, volume
64, app link 512. The client SHALL ask for ping, key, input method, power, volume and app link,
and for voice when voice is enabled for the TV. Whether the TV granted voice SHALL be known after
the negotiation.

#### Scenario: TV without voice

- **GIVEN** voice is enabled for the TV
- **WHEN** the TV's configuration does not hold the voice bit
- **THEN** the client does not ask for voice and reports that the TV does not support it

### Requirement: A TV that rejects the identity is told apart

When the TV ends the TLS connection to the remote service with a TLS alert, during the handshake
or before "remote start", the client SHALL report that the identity is not accepted and pairing
is needed. A connection that cannot be opened, is refused, times out or is closed without a TLS
alert SHALL be reported as a connection failure, not as a pairing problem.

#### Scenario: Pairing removed on the TV

- **GIVEN** the user cleared the data of the remote service on the TV
- **WHEN** the client connects with its identity
- **THEN** the client reports that pairing is needed

#### Scenario: TV off

- **WHEN** the connection is refused
- **THEN** the client reports a connection failure

### Requirement: Pings are answered and silence ends the connection

The client SHALL answer every ping request of the TV with a ping response that carries the value
of the request. When nothing was received from the TV and nothing was sent to it for 16 seconds,
the client SHALL treat the connection as lost and close it. Sending counts because a TV pings
about every 5 seconds only while no command is sent.

#### Scenario: Ping

- **WHEN** the TV sends a ping request with the value 7
- **THEN** the client sends a ping response with the value 7

#### Scenario: TV vanished

- **GIVEN** the TV lost power without closing the connection
- **WHEN** 16 seconds pass without a message
- **THEN** the client reports the connection as lost

### Requirement: The TV reports power, app and volume

The client SHALL take the power state from "remote start" (started or not), the package
identifier of the foreground app from the input-method message that carries the app information,
and volume level, maximum and mute state from the "set volume level" message. It SHALL report
each change. The foreground app is only reported by a TV that was granted the input-method
feature.

#### Scenario: App change

- **WHEN** the TV sends an input-method message with the app `com.netflix.ninja`
- **THEN** the client reports `com.netflix.ninja` as the foreground app

#### Scenario: Standby

- **WHEN** the TV sends "remote start" with started false
- **THEN** the client reports the TV as off and the connection stays up

### Requirement: Keys are sent with a direction

A key press SHALL be sent as a "key inject" message with an Android key code and a direction:
short (press and release), start of a long press, or end of a long press. Key codes are those of
`RemoteKeyCode` in `remotemessage.proto`. A key SHALL be accepted by name, with or without the
prefix `KEYCODE_` and in any case, or by number. A name that is not known SHALL be rejected
before anything is sent.

#### Scenario: Name without prefix

- **WHEN** the key `home` is sent
- **THEN** a "key inject" with `KEYCODE_HOME` and the direction short is sent

#### Scenario: Unknown name

- **WHEN** the key `KEYCODE_NOSUCHKEY` is sent
- **THEN** the client reports an invalid key and nothing is sent

### Requirement: Apps are opened by a link

The client SHALL ask the TV to open an app with an "app link launch request" that carries the
link or package identifier unchanged. The TV does not answer the request.

#### Scenario: Link

- **WHEN** the app link `netflix://` is sent
- **THEN** an "app link launch request" with `netflix://` is sent

### Requirement: A voice session is opened by the search key

To start a voice session the client SHALL send the key `KEYCODE_SEARCH`, wait for the "voice
begin" message of the TV, which carries a session identifier, and answer it with "voice begin"
for that identifier. There SHALL be at most one voice session per connection; a second start
while one is open or being opened SHALL be rejected. A lost connection ends the session.

#### Scenario: Session opened

- **WHEN** the client sends `KEYCODE_SEARCH` and the TV answers with "voice begin" for session 3
- **THEN** the client sends "voice begin" for session 3 and the session is open

#### Scenario: Second start

- **GIVEN** a voice session is open
- **WHEN** another one is started
- **THEN** the start is rejected and the open session is not affected

### Requirement: Audio is sent in pieces of limited size

Audio SHALL be sent as "voice payload" messages for the session, each with at most 20480 bytes of
samples. A last piece shorter than 8192 bytes SHALL be filled with zero bytes to 8192 bytes. The
session SHALL be ended with a "voice end" message for its identifier. Audio SHALL NOT be written
to the log.

#### Scenario: 50000 bytes

- **WHEN** 50000 bytes of audio are sent
- **THEN** three payloads are sent: 20480, 20480 and 9040 bytes

#### Scenario: Short audio

- **WHEN** 3000 bytes of audio are sent
- **THEN** one payload of 8192 bytes is sent, the audio followed by zero bytes

### Requirement: Secrets are not written to the log

The client SHALL NOT write the pairing code, the pairing secret or the private key to the log, at
any log level.

#### Scenario: Debug log of a pairing

- **GIVEN** the log level is debug
- **WHEN** a TV is paired
- **THEN** the log holds neither the code nor the secret
