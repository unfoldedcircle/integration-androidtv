# Spec Delta

## Purpose

The driver reads what a TV plays through Google Cast, the protocol of the Cast receiver built into
Android TV and Google TV devices. Google does not publish it for senders like this one. This
capability records what the client does on the wire: how it connects, which messages it sends and
accepts, and that it only observes, so that it never disturbs what the user plays. What the driver
makes of the reports is defined by `cast-media-info` and `power-and-volume`.

## ADDED Requirements

### Requirement: Google Cast is reached over TLS

The client SHALL reach the Cast receiver of a TV on TCP port 8009 over TLS. It SHALL accept the
certificate of the receiver without a check against a certificate authority and without a check
of the host name: receivers use self-signed certificates. It SHALL still verify the handshake
signature made with the key of that certificate. It SHALL NOT present a client certificate.

#### Scenario: Self-signed receiver certificate

- **WHEN** the client connects to port 8009 of a TV with a self-signed certificate
- **THEN** the TLS connection is established without a client certificate

### Requirement: Messages carry a four-byte length

Every message SHALL be sent as its length, four bytes in big-endian order, followed by the
encoded `CastMessage` of the Cast channel definition, with a text payload in JSON. The client
SHALL cope with messages that arrive in parts or several at once, the split being anywhere, also
inside the length.

#### Scenario: Message in parts

- **WHEN** a message arrives split after the second byte of its length and again inside its body
- **THEN** it is handled once, when it is complete

#### Scenario: Several messages at once

- **WHEN** three messages arrive in one read
- **THEN** all three are handled, in order

### Requirement: A length the client does not accept ends the connection

A message SHALL have a length of at least 1 and at most 65,536 bytes. When the receiver announces
a length of 0 or a larger one, the client SHALL close the connection without reading the body.
The client SHALL NOT send a message outside these limits.

#### Scenario: Too large

- **WHEN** the receiver announces a message of 65,537 bytes
- **THEN** the client closes the connection and reports a protocol error

#### Scenario: Largest message

- **WHEN** the receiver sends a message of 65,536 bytes
- **THEN** it is handled

#### Scenario: Empty message

- **WHEN** the receiver announces a message of 0 bytes
- **THEN** the client closes the connection and reports a protocol error

### Requirement: A message the client cannot read is ignored

A message whose content cannot be decoded, whose payload is binary, is not a JSON object or has
no message type, or whose namespace or type the client does not handle, SHALL be ignored. The
connection SHALL stay up.

#### Scenario: Reply without a type

- **WHEN** the receiver sends a message on the receiver namespace with a response type but no type
- **THEN** it is ignored and the connection stays up

#### Scenario: Unknown namespace

- **WHEN** the receiver sends a message on a namespace the client does not use
- **THEN** it is ignored and later messages are handled

### Requirement: The client only observes

The client SHALL NOT start, load, stop or queue anything on the TV: it SHALL NOT send LAUNCH,
LOAD, STOP or any queue message. It SHALL send only CONNECT and CLOSE, PING and PONG, GET_STATUS
to the receiver and to the media namespace of the running app, SET_VOLUME to the receiver, and
SEEK to the running app, the last two only when asked to.

#### Scenario: Connecting while a video plays

- **GIVEN** a video plays on the TV
- **WHEN** the client connects and follows the app
- **THEN** the video keeps playing and no app is started or stopped

#### Scenario: No media session

- **WHEN** the client is connected to a TV that runs no app
- **THEN** it sends no LAUNCH and no LOAD

### Requirement: The client connects to the receiver first

After the TLS handshake the client SHALL open a virtual connection to `receiver-0` with CONNECT,
ask it for its status with GET_STATUS and send a PING. The connection SHALL count as established
when the first receiver status arrives.

#### Scenario: Connect

- **WHEN** the TLS handshake with the receiver succeeds
- **THEN** the client sends CONNECT to `receiver-0`, then GET_STATUS and PING
- **AND** it reports the connection as established once the receiver answers with its status

### Requirement: The client follows the running app

When the receiver status names a running app whose namespaces include the media namespace, the
client SHALL open a virtual connection to the app's transport with CONNECT and ask for the media
status with GET_STATUS. When the transport or the session of the app changes, it SHALL first
send CLOSE to the transport before. A status of the same app and session SHALL send nothing.

#### Scenario: App started

- **WHEN** the receiver reports an app with the media namespace on transport `t1`
- **THEN** the client sends CONNECT to `t1`, then GET_STATUS on the media namespace to `t1`

#### Scenario: Same transport, new session

- **GIVEN** the client follows an app on transport `t1`
- **WHEN** the receiver reports another app with a new session on the same transport `t1`
- **THEN** the client sends CLOSE, CONNECT and GET_STATUS to `t1`, in this order

#### Scenario: Unchanged

- **GIVEN** the client follows an app on transport `t1` with session `s1`
- **WHEN** the receiver reports the same app on `t1` with `s1` again
- **THEN** the client sends nothing

#### Scenario: App without media

- **WHEN** the receiver reports an app whose namespaces do not include the media namespace
- **THEN** the client does not connect to its transport and reports no media

### Requirement: Media status counts only from the followed transport

The client SHALL take a media status only from the transport of the app it follows. After it
opened that transport, it SHALL take the first media status from the answer to its GET_STATUS,
and SHALL ignore media status of the transport that arrives before that answer. When the app
changes, the media status of the app before SHALL be forgotten.

#### Scenario: Status of the app before

- **GIVEN** the client switched from the app on transport `t1` to the app on transport `t2`
- **WHEN** a media status from `t1` arrives
- **THEN** it is ignored

#### Scenario: Broadcast before the answer

- **GIVEN** the client opened transport `t1` and asked for the media status
- **WHEN** a media status broadcast of `t1` arrives before the answer
- **THEN** it is ignored, and the answer is taken

### Requirement: An app that plays is asked for its media status

While the player of the followed app plays, is paused or loads, the client SHALL ask the app for its
media status with GET_STATUS 5 seconds after its last media status. It SHALL NOT ask again while an
answer is awaited, nor sooner than 5 seconds after the last question, and SHALL NOT ask an app whose
player is idle.

#### Scenario: A video that was left without a report

- **GIVEN** an app that reported a playing video 5 seconds ago
- **WHEN** the client asks for the media status and the app answers that its player is idle
- **THEN** the client reports the idle player and does not ask again

#### Scenario: No media session any more

- **WHEN** the app answers the question with an empty status
- **THEN** the client reports an idle player without media and does not ask again

#### Scenario: An app that reports by itself

- **WHEN** the app sends a media status every second
- **THEN** the client does not ask

#### Scenario: A refused question

- **WHEN** the app refuses the question
- **THEN** the media status stays as it was, and the client asks again after 5 seconds

### Requirement: A connection the receiver closes is acknowledged

When the receiver sends CLOSE for a virtual connection, the client SHALL send CLOSE for it, forget
the media status that came through it, and ask the receiver for its status again.

#### Scenario: App closed

- **GIVEN** the client follows an app on transport `t1`
- **WHEN** the receiver sends CLOSE from `t1`
- **THEN** the client sends CLOSE to `t1`, reports no media, and sends GET_STATUS to the receiver

### Requirement: Pings are answered and a silent receiver ends the connection

The client SHALL answer every PING of the receiver with PONG. It SHALL send a PING to the
receiver 10 seconds after the last one. When no PONG arrived for 20 seconds, it SHALL close the
connection and report it as lost.

#### Scenario: Ping

- **WHEN** the receiver sends PING
- **THEN** the client sends PONG

#### Scenario: Receiver vanished

- **GIVEN** the TV lost power without closing the connection
- **WHEN** 20 seconds pass without a PONG
- **THEN** the client reports the connection as lost

### Requirement: A receiver that does not take a message ends the connection

When the receiver does not take a message the client writes within 10 seconds, the client SHALL
close the connection and report it as lost.

#### Scenario: Receiver stops reading

- **WHEN** a write to the receiver does not complete within 10 seconds
- **THEN** the client reports the connection as lost

### Requirement: A request is answered by its number

Each GET_STATUS, SEEK and SET_VOLUME the client sends SHALL carry a request number not used
before on the connection and other than 0. The answer is the message with that number. An answer
of an error type, such as INVALID_REQUEST, SHALL fail the request. A request without an answer
within 10 seconds SHALL fail; the connection stays up.

#### Scenario: Refused

- **WHEN** the receiver answers a SEEK with INVALID_REQUEST
- **THEN** the seek fails

#### Scenario: No answer

- **WHEN** the receiver does not answer a SET_VOLUME within 10 seconds
- **THEN** the request fails and the connection stays up

### Requirement: Seeking needs a media session

The client SHALL send SEEK only to the transport of the app it follows, with the media session the
app reported last. Without such a media session the seek SHALL fail without sending anything.

#### Scenario: Nothing plays

- **GIVEN** the followed app reported no media session
- **WHEN** a seek is requested
- **THEN** it fails and no SEEK is sent

### Requirement: The volume is set on the receiver as a fraction

The client SHALL set the volume with SET_VOLUME to `receiver-0`, as a level from 0 to 1 of the
full range, and the mute state as a separate SET_VOLUME. A level outside that range SHALL be
limited to it. The client SHALL report level, mute state and control type as the receiver reports
them, and no level when the receiver reports none.

#### Scenario: Above the range

- **WHEN** a level of 1.05 is requested
- **THEN** SET_VOLUME is sent with the level 1

#### Scenario: No level reported

- **WHEN** the receiver status has a volume without a level
- **THEN** the client reports no level

### Requirement: Payloads are not written to the log

The client SHALL NOT write the payload of a Cast message to the log, at any log level. It MAY log
the namespace, the message type, the request number and the size. Payloads can hold access
tokens, for example in the address of an image.

#### Scenario: Debug log of a media status

- **GIVEN** the log level is the most detailed
- **WHEN** the receiver sends a media status whose image address holds a token
- **THEN** the token does not appear in the log
