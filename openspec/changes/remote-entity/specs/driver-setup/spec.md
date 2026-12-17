# Spec Delta

## MODIFIED Requirements

### Requirement: A TV has options in the advanced setup

After a TV is paired in the advanced setup, and when a configured TV is configured, the user SHALL
be able to set its options, each marked as a preview feature: media information by Google Cast;
volume control by Google Cast, with its volume step; app names and icons from the internet; and
voice. The volume step SHALL be shown as part of the volume control by Google Cast.

#### Scenario: Normal setup

- **WHEN** the user pairs a TV without the advanced setup
- **THEN** no option is offered, and the TV is stored with the defaults

#### Scenario: Options of an advanced setup

- **GIVEN** a TV configured with Google Cast enabled and a volume step of 5
- **WHEN** the user configures that TV in the advanced setup
- **THEN** the four options, the volume step and the long-press duration are offered, with Google Cast enabled and the volume step 5

## ADDED Requirements

### Requirement: The long-press duration of a TV is set in the advanced setup

In the advanced setup, where the options of a TV are set, the user SHALL be able to set its
long-press duration: a whole number of milliseconds from 500 to 3000, not marked as a preview
feature. A new TV, and a TV imported from the Python driver, SHALL have 800. A value outside the
range SHALL be refused on the same page with a message, and nothing SHALL be stored. A changed
value SHALL take effect without a restart.

#### Scenario: Default

- **WHEN** a user adds a TV without the advanced setup
- **THEN** the TV is stored with a long-press duration of 800 milliseconds

#### Scenario: A longer duration

- **GIVEN** a configured TV that does not recognise a long press of 800 milliseconds
- **WHEN** the user configures it in the advanced setup with a long-press duration of 1500
- **THEN** the next long press the driver times for that TV lasts 1.5 seconds

#### Scenario: Out of range

- **WHEN** the user enters a long-press duration of 4000
- **THEN** the page is shown again with a message, and nothing is stored
