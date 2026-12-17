# Spec Delta

## MODIFIED Requirements

### Requirement: Google Cast media information adds features

The features of the entity SHALL be those of the device profile of the TV and `media_image_url`,
because the driver always provides an image. When the option "Google Cast media information" is
enabled for the TV, the entity SHALL also have the features `media_album`, `media_artist`,
`media_position`, `media_duration`, `media_type` and `seek`. The option of one TV SHALL NOT
change the features of another TV.

#### Scenario: Option enabled

- **GIVEN** a TV with the option "Google Cast media information" enabled
- **WHEN** the Remote asks for the available entities
- **THEN** the entity has the features of its profile, `media_image_url` and the six features of the option

#### Scenario: A profile without an image

- **GIVEN** a TV whose profile does not have the feature `media_image_url`, with the option "Google Cast media information" disabled
- **WHEN** the Remote asks for the available entities
- **THEN** the entity has the feature `media_image_url`

#### Scenario: Two TVs with the same profile

- **GIVEN** two TVs that use the same profile, the option enabled for the first only
- **WHEN** the Remote asks for the available entities
- **THEN** the entity of the second TV does not have the feature `seek`
