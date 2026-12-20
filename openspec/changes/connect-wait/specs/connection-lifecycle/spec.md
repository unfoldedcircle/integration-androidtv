# Spec Delta

## MODIFIED Requirements

### Requirement: A key press that wakes the Remote reaches the TV

A command that wakes the Remote from standby SHALL make the driver connect to the TV at once and
SHALL be carried out once the TV is connected within the TV's connection wait, 1.5 seconds unless
the user set another. Otherwise it SHALL be answered "service unavailable", as soon as the attempt
fails or the wait has run out, and SHALL NOT be sent later. With a connection wait of zero the
command SHALL NOT wait.

#### Scenario: The TV connects within the wait

- **GIVEN** a configured TV with the default connection wait that was disconnected because the
  Remote entered standby
- **WHEN** a button press on the Remote in standby sends a key for the TV, and the TV is connected
  800 milliseconds later
- **THEN** the key reaches the TV once it is connected
- **AND** the result is "ok"

#### Scenario: The TV does not answer

- **GIVEN** a configured TV with the default connection wait that was disconnected because the
  Remote entered standby and does not answer any more
- **WHEN** a button press on the Remote in standby sends a key for the TV
- **THEN** the result is "service unavailable" 1.5 seconds after the command
- **AND** the key is not sent to the TV later

#### Scenario: The attempt fails at once

- **GIVEN** a configured TV with the default connection wait that was disconnected because the
  Remote entered standby and now refuses connections
- **WHEN** a button press on the Remote in standby sends a key for the TV
- **THEN** the result is "service unavailable" as soon as the attempt has failed, before the 1.5
  seconds have run out

#### Scenario: A TV that wakes up slowly

- **GIVEN** a configured TV with a connection wait of 3000 milliseconds that was disconnected
  because the Remote entered standby
- **WHEN** a button press on the Remote in standby sends a key for the TV, and the TV is connected
  2.5 seconds later
- **THEN** the key reaches the TV once it is connected
- **AND** the result is "ok"

#### Scenario: No wait

- **GIVEN** a configured TV with a connection wait of zero that was disconnected because the
  Remote entered standby
- **WHEN** a button press on the Remote in standby sends a key for the TV
- **THEN** the result is "service unavailable" at once
- **AND** the key is not sent to the TV later
