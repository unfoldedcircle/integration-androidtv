# Spec Delta

## ADDED Requirements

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
