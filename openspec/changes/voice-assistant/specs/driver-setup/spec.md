# Spec Delta

## MODIFIED Requirements

### Requirement: A TV has options in the advanced setup

After a TV is paired in the advanced setup, and when a configured TV is configured, the user SHALL
be able to set its options: media information by Google Cast; volume control by Google Cast, with
its volume step; app names and icons from the internet, each of these marked as a preview
feature; and voice, not marked as a preview feature. The volume step SHALL be shown as part of the
volume control by Google Cast.

#### Scenario: Normal setup

- **WHEN** the user pairs a TV without the advanced setup
- **THEN** no option is offered, and the TV is stored with the defaults

#### Scenario: Options of an advanced setup

- **GIVEN** a TV with voice, configured with Google Cast enabled and a volume step of 5
- **WHEN** the user configures that TV in the advanced setup
- **THEN** the four options, push-to-talk, the volume step and the long-press duration are offered, with Google Cast enabled and the volume step 5

#### Scenario: Voice is not a preview

- **WHEN** the user configures a TV with voice in the advanced setup
- **THEN** the voice option is labelled without the preview mark, in every language

### Requirement: Options are off unless the user enables them

For a new TV every option that can be switched on or off SHALL be off, except push-to-talk, which
SHALL be on; the volume step SHALL be 10. The volume step SHALL be a whole number from 1 to 50. A
value outside that range SHALL be refused on the same page with a message, and nothing SHALL be
stored.

#### Scenario: Defaults

- **WHEN** a user adds a TV without touching the options
- **THEN** the TV is stored with Google Cast, Google Cast volume, internet metadata and voice disabled, push-to-talk enabled and a volume step of 10

#### Scenario: Volume step out of range

- **WHEN** the user enters a volume step of 70
- **THEN** the page is shown again with a message, and nothing is stored

## ADDED Requirements

### Requirement: Push-to-talk is an option of a TV with voice

In the advanced setup, where the options of a TV are set, the user SHALL be able to switch
push-to-talk on or off, directly after the voice option and only where the voice option is shown.
It is not marked as a preview feature. A TV stored, imported or restored without it SHALL have it
on. A changed value SHALL take effect at the next voice session, without a restart.

#### Scenario: Shown with voice

- **WHEN** the user configures a TV with voice in the advanced setup
- **THEN** the push-to-talk option follows the voice option, switched on for a new TV

#### Scenario: Not shown without voice

- **GIVEN** a TV that reported that it does not support voice
- **WHEN** the user configures it in the advanced setup
- **THEN** neither the voice option nor the push-to-talk option is offered, and push-to-talk keeps its stored value

#### Scenario: Switched off

- **GIVEN** a connected TV with voice that offers push-to-talk
- **WHEN** the user switches push-to-talk off in the advanced setup
- **THEN** the next voice session on that TV uses the search key
