# Spec Delta

## MODIFIED Requirements

### Requirement: What the TV supports is determined after pairing

After a successful pairing the driver SHALL connect to the TV once to learn its manufacturer, its
model, whether it supports voice and whether it offers push-to-talk, and SHALL store them with the
device. When this connection fails, the TV SHALL be stored nonetheless, and the information SHALL
be completed when the driver next connects to the TV, as `device-configuration` defines.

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

#### Scenario: Push-to-talk offered

- **WHEN** a TV that offers push-to-talk is paired
- **THEN** the device is stored as offering push-to-talk
