# Spec Delta

## Purpose

The client of a TV's Android Debug Bridge (ADB) service over TCP, used next to the Android TV
Remote protocol to run commands on a TV that has network debugging turned on.

## ADDED Requirements

### Requirement: The TV's ADB service is reached over TCP

The client SHALL connect to the TV's ADB service over TCP, on port 5555 unless the caller names
another port, and SHALL speak to the TV directly, without an ADB server or another program. It
SHALL start with a connection message that carries protocol version `0x01000001`, the largest
message body it accepts and the features it supports. It SHALL report the TV's answer: its
protocol version, its largest message body, its properties (product name, model, device) and its
features.

#### Scenario: A TV without authorisation

- **WHEN** the client connects to a TV that does not ask for authorisation
- **THEN** the connection is open after the TV's connection message
- **AND** the TV's model and features are reported

#### Scenario: Nothing listens

- **WHEN** the TV refuses the TCP connection or does not answer within the connect limit
- **THEN** the attempt ends as a failed connection

### Requirement: Messages are checked and bounded

The client SHALL accept a message only when its header is consistent (the command and its
complement match) and its body is not longer than the size the client announced. It SHALL verify
the body checksum when the TV speaks a protocol version that requires one, and SHALL send one to
such a TV. A message that fails a check SHALL end the connection as a protocol error. A message
with an unknown command SHALL be ignored. The client SHALL never send a body longer than the TV
announced.

#### Scenario: A body longer than announced

- **WHEN** the TV sends a header that announces a body larger than the client's limit
- **THEN** the connection ends as a protocol error and the body is not read

#### Scenario: Messages in pieces

- **WHEN** a message arrives split across several reads, or two messages arrive in one read
- **THEN** each message is taken once and complete

#### Scenario: An old TV

- **WHEN** the TV announces protocol version `0x01000000`
- **THEN** the client sends a checksum with every body and verifies the TV's

### Requirement: A key the TV knows is authorised by its signature

When the TV asks for authorisation with a token, the client SHALL answer with the RSA signature
of that token made with its key (PKCS#1 v1.5 with the SHA-1 prefix; the 20-byte token is signed
as it is). When the TV accepts the signature, the connection is open and nothing appears on the
TV's screen.

#### Scenario: A known key

- **WHEN** the client connects with a key the TV has stored as allowed
- **THEN** the client signs the TV's token and the TV answers with its connection message
- **AND** the public key is not sent

### Requirement: A new key is offered only on request

When the TV does not accept the signature, the client SHALL send its public key only when the
caller asked for it for this connection, because the TV then shows a dialog. Without that request
the attempt SHALL end as not authorised and nothing appears on the TV. After sending the public
key the client SHALL wait for the TV's answer for the time the caller gave.

#### Scenario: A check without a dialog

- **WHEN** the TV rejects the signature and the caller did not ask to offer the key
- **THEN** the attempt ends as not authorised
- **AND** the TV shows no dialog

#### Scenario: The user allows the key

- **WHEN** the caller asked to offer the key and the user confirms the dialog on the TV
- **THEN** the connection is open

#### Scenario: The user does not answer

- **WHEN** the key was offered and the TV sends nothing within the caller's wait
- **THEN** the attempt ends as not confirmed, told apart from not authorised

### Requirement: The client's key is an RSA key in two forms

The client SHALL generate an RSA key of 2048 bits and give it out as PKCS#8 PEM for storing. It
SHALL load a key from PKCS#8 or PKCS#1 PEM. It SHALL give the public key in the form a TV stores:
the Base64 text of Android's RSA public key structure, followed by a space and a name the caller
chooses. The private key SHALL never appear in a log or a debug print.

#### Scenario: A generated key is loaded again

- **WHEN** a generated key is stored as PEM and loaded
- **THEN** it creates the same signature for a token and has the same public form

#### Scenario: A key of the `adb` program

- **WHEN** a key file written by the `adb` program is loaded
- **THEN** its public form is the content of the `adb` program's public key file, apart from the
  name

### Requirement: A TV that requires TLS is told apart

When the TV answers the connection message by asking for TLS, the client SHALL end the attempt
with a result of its own that says the TV needs pairing for wireless debugging. It SHALL NOT send
its signature or public key on that connection.

#### Scenario: A TV with wireless debugging only

- **WHEN** the TV answers the connection message with a request for TLS
- **THEN** the attempt ends as "TLS required" and nothing else is sent

### Requirement: A command returns its output and exit code

The client SHALL run a command on the TV and return what it wrote to standard output and to
standard error, separately, and its exit code. The output SHALL be limited to a size the caller
gives and the run to a time the caller gives. On a TV without the feature for separated output,
the client SHALL return the combined output without an exit code and say so.

#### Scenario: A command that succeeds

- **WHEN** the caller runs `echo hello`
- **THEN** the standard output is `hello` and a line end, the standard error is empty and the
  exit code is 0

#### Scenario: A command that fails

- **WHEN** the caller runs a command that exits with code 3 after writing to standard error
- **THEN** the exit code 3 and the standard error text are returned

#### Scenario: Too much output

- **WHEN** a command writes more than the caller's output limit
- **THEN** the command's stream is closed and the result says the output was cut
- **AND** the connection stays open

#### Scenario: A command that does not end

- **WHEN** a command has not ended after the caller's time limit
- **THEN** its stream is closed and the result says "no answer"
- **AND** the connection stays open

### Requirement: A long-running command is a stream in both directions

The client SHALL keep a command open for as long as the caller wants, deliver what the command
writes as it arrives, let the caller write to the command's standard input and close it, and
report the command's end with its exit code. Closing the stream by the caller SHALL end it on the
TV. On a TV without the feature for separated output, the client SHALL deliver the combined output
and report the end without an exit code, and closing standard input is not supported.

#### Scenario: Lines from a running command

- **WHEN** a command writes a line every second
- **THEN** each line is delivered when it arrives, not at the end

#### Scenario: Input to a running command

- **WHEN** the caller writes a line to a command that reads its standard input
- **THEN** the command receives the line

#### Scenario: The caller stops reading

- **WHEN** the command writes faster than the caller reads
- **THEN** the client stops acknowledging the TV's data on that stream until the caller reads
- **AND** other streams continue

#### Scenario: The command ends while the caller does not read

- **WHEN** a command ends, and the TV sends the rest of its output without waiting for the client
  and closes the stream
- **THEN** the caller gets all of the output, the exit code and the end when it reads
- **AND** the connection stays open

### Requirement: Several streams run at once, within a limit

The client SHALL run several commands at the same time on one connection, each as a stream of its
own. It SHALL send data on a stream only after the TV acknowledged the data sent before on that
stream. It SHALL refuse a further stream as busy, without sending anything, when the limit of
open streams is reached. A stream the TV refuses to open SHALL be reported as refused, and the
connection stays open.

#### Scenario: A short command next to a long-running one

- **WHEN** a long-running command is open and the caller runs a short one
- **THEN** the short command returns its result while the long-running one stays open

#### Scenario: Too many streams

- **WHEN** the limit of open streams is reached and the caller opens another
- **THEN** it is refused as busy and nothing is sent to the TV

#### Scenario: A service the TV does not have

- **WHEN** the TV answers a request to open a stream by closing it
- **THEN** the request is reported as refused and other streams are not affected

### Requirement: A small file is written to the TV

The client SHALL write a file to a path on the TV with content and permission bits the caller
gives, replace an existing file only when the write is complete, and report whether the TV
confirmed it. The content SHALL be limited in size.

#### Scenario: A file is written

- **WHEN** the caller writes 6000 bytes of any values to a path in the TV's temporary directory
- **THEN** the file on the TV has exactly those bytes and the given permission bits

#### Scenario: The connection is lost during the write

- **WHEN** the connection ends before the write is complete
- **THEN** the path holds the earlier file or none, never a part of the new content

### Requirement: A silent connection counts as lost

While a connection is open and nothing was received for a set time, the client SHALL ask the TV
for an answer. A connection on which nothing was received for the liveness limit SHALL end as
lost. The time of each such round trip SHALL be reported.

#### Scenario: The TV goes away without closing

- **WHEN** the TV stops answering and nothing is received for the liveness limit
- **THEN** the connection ends as lost

#### Scenario: A quiet TV that answers

- **WHEN** no command runs for several minutes and the TV answers each round trip
- **THEN** the connection stays open

### Requirement: The end of a connection says what to do next

The client SHALL never reconnect by itself. Every end of a connection or failed attempt SHALL
carry one of these kinds for its owner: could not connect, not authorised (the TV does not know
the key), not confirmed (the dialog was not answered), TLS required, lost, protocol error. A
connection its owner closes SHALL end as closed, which is not a failure. An error of a single
command (refused, no answer, output cut, busy, cancelled) SHALL NOT end the connection.

#### Scenario: The owner closes the connection

- **WHEN** the owner closes an open connection while a command runs
- **THEN** the command and the connection end as closed, not as lost

#### Scenario: The TV forgot the key

- **WHEN** a key that worked before is rejected and the caller did not ask to offer it
- **THEN** the attempt ends as not authorised, so the owner can ask the user to allow it again

#### Scenario: The TV closes the connection

- **WHEN** the TV closes the TCP connection while it is open
- **THEN** every open stream ends and the connection ends as lost

### Requirement: Nothing secret is logged

The client SHALL NOT write the private key, a signature, or the input and output of commands to
the log at any level. It MAY log the name of a command's program, sizes, durations, exit codes and
the TV's properties.

#### Scenario: A full run at the most detailed log level

- **WHEN** a connection with authorisation, a command and a file write runs at trace level
- **THEN** the log holds neither the key, the signature, the command's output nor the file's
  content
