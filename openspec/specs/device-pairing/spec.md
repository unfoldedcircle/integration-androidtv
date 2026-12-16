# device-pairing Specification

## Purpose

An Android TV only accepts a remote it was paired with. This capability defines the identity the
driver presents to a TV, how a user pairs the driver with a TV, and what happens when a TV no
longer accepts the pairing.

## Requirements

### Requirement: Each TV is paired with its own identity

The driver SHALL present a client identity to a TV: a self-signed certificate with an RSA key of
2048 bits. It SHALL create one identity per TV when the TV is paired for the first time, keep it
for as long as the TV is configured, and delete it when the TV is removed.

#### Scenario: Two TVs

- **WHEN** a user sets up two TVs
- **THEN** each is paired with a different identity

#### Scenario: Restart

- **GIVEN** a paired TV
- **WHEN** the driver or the Remote restarts
- **THEN** the driver connects to the TV with the same identity, without pairing again

#### Scenario: Removal

- **WHEN** a TV is removed in the setup flow
- **THEN** its identity is deleted

### Requirement: Pairing one TV does not affect another

Pairing, re-pairing or removing a TV SHALL NOT change the identity or the pairing of any other
configured TV.

#### Scenario: A second TV is added

- **GIVEN** a paired and connected TV
- **WHEN** a second TV is paired
- **THEN** the first TV stays paired and controllable

### Requirement: The client name is unique per Remote

The driver SHALL announce itself to a TV with a client name that differs between Remotes: the host
name of the Remote without its domain. The environment variable `UC_CLIENT_NAME` SHALL override
it. The name SHALL be shown by the TV while pairing and SHALL be the name in the certificate.

#### Scenario: Two Remotes in one household

- **GIVEN** a TV paired with a first Remote
- **WHEN** a second Remote is paired with the same TV
- **THEN** the first Remote stays paired, because the TV sees two different client names

#### Scenario: Override

- **GIVEN** `UC_CLIENT_NAME` is set to `Kitchen Remote`
- **WHEN** a TV is paired
- **THEN** the TV shows `Kitchen Remote` as the device asking to pair

### Requirement: A TV is paired with the code it shows

To pair, the driver SHALL ask the TV to show a pairing code and SHALL ask the user for it. The
code has six characters, each a digit or a letter from A to F, in upper or lower case. When the
TV accepts the code, the TV is paired.

#### Scenario: Successful pairing

- **GIVEN** a TV that is switched on and reachable
- **WHEN** the user selects it in the setup flow
- **THEN** the TV shows a code and the Remote asks for it
- **AND** after the user entered the code, the setup completes and the TV is configured

### Requirement: A mistyped code is asked for again

A code that does not have the required form, or that the driver can tell from its check
characters is not the code the TV shows, SHALL NOT be sent to the TV. The driver SHALL ask for
the code again with a message, while the TV keeps showing its code.

#### Scenario: Mistyped code

- **WHEN** the user enters a code that differs from the one the TV shows in its check characters
- **THEN** the page for the code is shown again with a message, and the TV still shows its code
- **AND** the right code entered then pairs the TV

#### Scenario: Not a code

- **WHEN** the user enters `12345` or `hello!`
- **THEN** the page for the code is shown again with a message

### Requirement: A code the TV refuses fails the setup with an authorization error

When the TV refuses the code the driver sent, the driver SHALL end the setup with the error
"authorization error" and SHALL NOT store the TV.

#### Scenario: Refused code

- **WHEN** the TV refuses the code
- **THEN** the setup ends with "authorization error"
- **AND** no device is added

### Requirement: A TV that cannot be reached fails the setup

When the TV does not answer within 20 seconds while the driver prepares pairing, the setup SHALL
end with the error "timeout". When the connection breaks during pairing, for example because the
user cancels the dialog on the TV, the setup SHALL end with the error "connection refused".

#### Scenario: The TV is switched off

- **WHEN** the user selects a TV that does not answer
- **THEN** the setup ends with "timeout" after about 20 seconds

#### Scenario: Cancelled on the TV

- **GIVEN** the TV shows the pairing code
- **WHEN** the user dismisses the dialog on the TV and then enters a code on the Remote
- **THEN** the setup ends with "connection refused"

#### Scenario: An old pairing dialog is still open

- **GIVEN** a TV that still shows the code of an earlier, unfinished pairing and does not answer a new request
- **WHEN** the user starts the setup
- **THEN** the setup ends with "timeout" instead of waiting for minutes

### Requirement: An aborted setup leaves nothing behind

When the user aborts the setup, or the setup ends with an error, the driver SHALL close the
connection used for pairing, SHALL NOT store the TV, and SHALL leave configured TVs untouched.

#### Scenario: Abort at the code screen

- **GIVEN** the Remote asks for the pairing code
- **WHEN** the user aborts the setup
- **THEN** the connection to the TV is closed and no device is added

### Requirement: A TV is identified by the address in its certificate

The driver SHALL identify a TV by the MAC address its certificate contains, written without
separators, for example `AABBCCDDEEFF`. This identifier SHALL stay the same when the network
address or the name of the TV changes. The name the TV has in its certificate SHALL be the default
name of the device.

#### Scenario: Identifier and name

- **GIVEN** a TV whose certificate names it `Living Room TV` with the address `AA:BB:CC:DD:EE:FF`
- **WHEN** it is paired
- **THEN** the device has the identifier `AABBCCDDEEFF` and the name `Living Room TV`

#### Scenario: The TV gets a new network address

- **WHEN** a paired TV is reachable under another address
- **THEN** its identifier, and with it its entities on the Remote, stay the same

### Requirement: What the TV supports is determined after pairing

After a successful pairing the driver SHALL connect to the TV once to learn its manufacturer, its
model and whether it supports voice, and SHALL store them with the device. When this connection
fails, the TV SHALL be stored nonetheless, and the information SHALL be completed when the driver
next connects to the TV, as `device-configuration` defines.

#### Scenario: Manufacturer and model

- **WHEN** an NVIDIA SHIELD is paired
- **THEN** the stored device has the manufacturer `NVIDIA` and a model starting with `SHIELD`

#### Scenario: The TV cannot be reached right after pairing

- **WHEN** the pairing succeeded and the connection that follows it fails
- **THEN** the TV is stored with its new pairing, without manufacturer and model
- **AND** they are filled in when the driver next connects to the TV

#### Scenario: Voice asked for but not supported

- **GIVEN** the user enabled voice in the setup
- **WHEN** the TV reports that it does not support voice
- **THEN** the device is stored with voice disabled

### Requirement: A TV that rejects the pairing can be paired again

A configured TV SHALL be able to be paired again in the setup flow, by the action for it that
`driver-setup` defines, also when it is marked as needing pairing. Pairing it again SHALL replace
its identity and SHALL keep its identifier, its entities and its settings.

#### Scenario: Re-pairing

- **GIVEN** a configured TV that is marked as needing pairing and whose entity is used in an activity
- **WHEN** the user runs the setup, chooses to pair that TV again and enters the new code
- **THEN** the TV is controllable again
- **AND** the activity still refers to the same entity
