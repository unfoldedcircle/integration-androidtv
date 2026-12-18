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
- **THEN** the four options, the volume step and the long-press duration are offered, with Google Cast enabled and the volume step 5

#### Scenario: Voice is not a preview

- **WHEN** the user configures a TV with voice in the advanced setup
- **THEN** the voice option is labelled without the preview mark, in every language
