# Spec Delta

## ADDED Requirements

### Requirement: The connection wait of a TV is set in the advanced setup

In the advanced setup, where the options of a TV are set, the user SHALL be able to set its
connection wait: a whole number of milliseconds from 0 to 5000, not marked as a preview feature.
A new TV, and a TV imported from the Python driver, SHALL have 1500. A value outside the range
SHALL be refused on the same page with a message, and nothing SHALL be stored. A changed value
SHALL take effect without a restart.

#### Scenario: Default

- **WHEN** a user adds a TV without the advanced setup
- **THEN** the TV is stored with a connection wait of 1500 milliseconds

#### Scenario: A longer wait

- **GIVEN** a configured TV that takes longer than 1.5 seconds to connect after the Remote wakes up
- **WHEN** the user configures it in the advanced setup with a connection wait of 3000
- **THEN** the next key press that wakes the Remote waits up to 3 seconds for that TV's
  connection, without a restart of the driver

#### Scenario: Only that TV

- **GIVEN** two configured TVs, one with a connection wait of 3000 milliseconds and one with the
  default, that does not answer any more
- **WHEN** a button press on the Remote in standby sends a key for the second TV
- **THEN** the result is "service unavailable" 1.5 seconds after the command

#### Scenario: Out of range

- **WHEN** the user enters a connection wait of 6000
- **THEN** the page is shown again with a message, and nothing is stored
