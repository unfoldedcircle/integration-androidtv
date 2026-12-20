# Spec Delta

## ADDED Requirements

### Requirement: The reconnection settings of a TV are set in the advanced setup

In the advanced setup, among the options of a TV, the user SHALL be able to set how the driver
retries the TV's connections, not marked as a preview feature: the initial delay, a whole number of
milliseconds from 50 to 10000; the maximum delay, a whole number of milliseconds from 50 to 300000
and not less than the initial delay; the growth factor, from 1.0 to 4.0 with at most one decimal. A
value outside its range SHALL be refused on the same page with a message, and nothing SHALL be
stored.

#### Scenario: Default

- **WHEN** a user adds a TV without the advanced setup
- **THEN** the TV is stored with an initial delay of 500 milliseconds, a maximum delay of 5000
  milliseconds and a growth factor of 2.0

#### Scenario: Out of range

- **WHEN** the user enters an initial delay of 20 milliseconds
- **THEN** the page is shown again with a message, and nothing is stored

#### Scenario: A maximum below the initial delay

- **WHEN** the user enters an initial delay of 3000 and a maximum delay of 2000 milliseconds
- **THEN** the page is shown again with a message, and nothing is stored

#### Scenario: A factor with two decimals

- **WHEN** the user enters a growth factor of 1.25
- **THEN** the page is shown again with a message, and nothing is stored

### Requirement: A changed reconnection setting applies without a restart

A changed reconnection setting of a TV SHALL apply from the next delay of that TV's connections,
without a restart of the driver. A delay that runs when the setting changes SHALL end as it was
planned. The change SHALL NOT close a connection or start an attempt by itself. A new TV, and a TV
imported from the Python driver, SHALL have the defaults: 500 milliseconds, 5000 milliseconds and
2.0.

#### Scenario: A longer maximum

- **GIVEN** a configured TV with the default reconnection settings that cannot be reached
- **WHEN** the user sets its maximum delay to 60000 milliseconds in the advanced setup
- **THEN** the delays between the next failed attempts grow up to about 60 seconds, without a
  restart of the driver

#### Scenario: Only that TV

- **GIVEN** two configured TVs that cannot be reached, one with a maximum delay of 60000
  milliseconds and one with the default
- **WHEN** a Remote uses both for a minute
- **THEN** the second TV is tried about every 5 seconds

#### Scenario: Imported from the Python driver

- **GIVEN** a TV of the Python driver
- **WHEN** the driver imports it
- **THEN** the TV has an initial delay of 500 milliseconds, a maximum delay of 5000 milliseconds
  and a growth factor of 2.0
