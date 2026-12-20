# Spec Delta

## MODIFIED Requirements

### Requirement: Failed attempts are retried with a growing delay

While a TV is used and not connected, the driver SHALL retry without limit, with one policy for a
first connection and for a lost one. After a failed attempt the next SHALL wait the TV's initial
delay (0.5 seconds by default), then the delay before times the TV's growth factor (2 by default),
up to the TV's maximum delay (5 seconds by default), each shortened by a random part of up to a
fifth. A delay SHALL count from the start of the failed attempt. Two attempts SHALL be at least 50
ms apart.

#### Scenario: The TV is switched off at the mains

- **GIVEN** a TV with the default reconnection settings that is not reachable
- **WHEN** a Remote starts to use it
- **THEN** the driver tries at once, then after about 0.5, 1, 2 and 4 seconds
- **AND** from the delay of 5 seconds on, about every 5 seconds

#### Scenario: Other reconnection settings

- **GIVEN** a TV with an initial delay of 2000 milliseconds, a maximum delay of 60000
  milliseconds and a growth factor of 1.5, that is not reachable
- **WHEN** a Remote starts to use it
- **THEN** the driver tries at once, then after about 2, 3, 4.5 and 6.75 seconds, and so on
- **AND** from the delay of 60 seconds on, about every 60 seconds

#### Scenario: An attempt that timed out

- **GIVEN** a TV with a maximum delay of 30 seconds whose next delay would be 16 seconds
- **WHEN** the attempt before it failed after the full 10 seconds
- **THEN** the next attempt starts about 6 seconds later

#### Scenario: Google Cast follows the same delays

- **GIVEN** a TV with Google Cast enabled and the default reconnection settings, whose remote
  connection is up and which reports that it is on
- **WHEN** its Google Cast receiver cannot be reached
- **THEN** Google Cast is tried again after about 0.5, 1, 2 and 4 seconds
- **AND** from the delay of 5 seconds on, about every 5 seconds

### Requirement: Some attempts are made at once

The first attempt after a Remote starts to use a TV, also while the driver waits for the next
attempt, and the first attempt after a connection that was up for 30 seconds or more, SHALL be
made at once, and the delays SHALL start over.

#### Scenario: Wake-up while waiting

- **GIVEN** the driver waits for the next attempt to an unreachable TV
- **WHEN** a Remote leaves standby and uses the TV
- **THEN** the next attempt is made at once
