# media-player-entity Specification

## Purpose

A configured TV appears on the Remote as one media-player entity. This capability defines the
identity of that entity, the features it offers, the attributes it reports and the state it shows,
so that activities, pages and button mappings a user built with the Python driver keep working.

## Requirements

### Requirement: Every configured TV has one media-player entity

The driver SHALL offer one media-player entity for every configured TV. The identifier of the
entity SHALL be the identifier of the TV without any prefix, its name SHALL be the name of the TV,
and its device class SHALL be `tv`.

#### Scenario: Entity of a configured TV

- **GIVEN** a configured TV with the identifier `0123456789ab` and the name `Living room`
- **WHEN** the Remote asks for the available entities
- **THEN** the list holds a media-player entity `0123456789ab` named `Living room` of device class `tv`

#### Scenario: Upgrade keeps the entity

- **GIVEN** an activity on the Remote that uses the media-player entity of a TV
- **WHEN** the driver is upgraded
- **THEN** the entity has the same identifier and the activity works without a change

### Requirement: Google Cast media information adds features

The features of the entity SHALL be those of the device profile of the TV. When the option
"Google Cast media information" is enabled for the TV, the entity SHALL also have the features
`media_album`, `media_artist`, `media_image_url`, `media_position`, `media_duration`, `media_type`
and `seek`. The option of one TV SHALL NOT change the features of another TV.

#### Scenario: Option enabled

- **GIVEN** a TV with the option "Google Cast media information" enabled
- **WHEN** the Remote asks for the available entities
- **THEN** the entity has the features of its profile and the seven additional features

#### Scenario: Two TVs with the same profile

- **GIVEN** two TVs that use the same profile, the option enabled for the first only
- **WHEN** the Remote asks for the available entities
- **THEN** the entity of the second TV does not have the feature `seek`

### Requirement: Google Cast volume adds the volume feature

The entity SHALL have the feature `volume` exactly when the option "Google Cast volume" is
enabled for the TV, whatever the device profile holds. The features `volume_up_down` and
`mute_toggle` follow the profile.

#### Scenario: Option off, profile with volume

- **GIVEN** a TV whose profile has the feature `volume` and the option "Google Cast volume" disabled
- **WHEN** the Remote asks for the available entities
- **THEN** the entity does not have the feature `volume`

#### Scenario: Option on

- **GIVEN** a TV with the option "Google Cast volume" enabled
- **WHEN** the Remote asks for the available entities
- **THEN** the entity has the feature `volume`

### Requirement: The entity reports its attributes

The entity SHALL report the attributes `state`, `muted`, `source`, `source_list`, `media_title`,
`media_image_url`, `media_type`, `media_album`, `media_artist`, `media_position` and
`media_duration`. It SHALL report `volume` as defined by the `power-and-volume` capability.
An attribute without a value SHALL be reported as cleared, without a value, not as an empty text
or `0`.

#### Scenario: Nothing is played

- **GIVEN** a connected TV that shows its home screen
- **WHEN** the Remote reads the entity
- **THEN** `media_title`, `media_album`, `media_artist`, `media_position` and `media_duration` have no value

### Requirement: The state follows the TV

While the driver is connected, the state of the entity SHALL be `OFF` when the TV reports that it
is off. When the TV is on, the state SHALL be `ON` while the home screen is in the foreground,
`STANDBY` while the screensaver is, and `PLAYING` while any other app is. Home screen and
screensaver are defined by the `app-launching` capability; the `cast-media-info` capability
refines the state with playback information.

#### Scenario: Home screen

- **GIVEN** the TV is on
- **WHEN** the home screen comes to the foreground
- **THEN** the state is `ON`

#### Scenario: App

- **GIVEN** the TV is on
- **WHEN** an app that is neither home screen nor screensaver comes to the foreground
- **THEN** the state is `PLAYING`

#### Scenario: Screensaver

- **GIVEN** the TV is on
- **WHEN** the screensaver starts
- **THEN** the state is `STANDBY`

#### Scenario: Switched off

- **WHEN** the TV reports that it is off
- **THEN** the state is `OFF`

#### Scenario: Switched on with an app in the foreground

- **GIVEN** the TV was switched off while an app was in the foreground
- **WHEN** the TV is switched on and the app is still in the foreground
- **THEN** the state is `PLAYING`

### Requirement: The state is known as soon as the Remote uses the entity

When a Remote subscribes to the entity, the driver SHALL report at once the state it knows: the
state that follows from the TV while connected, otherwise the last known state, or `UNKNOWN` if
there is none. When entities become unavailable is defined by the `connection-lifecycle`
capability.

#### Scenario: Subscription without a connection

- **GIVEN** the driver is not connected to the TV, which it last saw off
- **WHEN** the Remote subscribes to the entity
- **THEN** the state `OFF` is reported and the driver starts to connect
- **AND** the state becomes `UNAVAILABLE` only if the attempt to connect fails

#### Scenario: First subscription after a start

- **GIVEN** the driver started and has not been connected to the TV yet
- **WHEN** the Remote subscribes to the entity
- **THEN** the state `UNKNOWN` is reported

#### Scenario: Subscription with a connection

- **GIVEN** the driver is connected to a TV that is off
- **WHEN** a second Remote subscribes to the entity
- **THEN** the state `OFF` is reported

### Requirement: Only changes are reported

The driver SHALL report an attribute to the Remote when its value changed, and SHALL NOT repeat a
value the Remote already has. Whenever it reports `media_position`, it SHALL report with it the
time at which that position was valid.

#### Scenario: Same app reported twice

- **GIVEN** the TV reported the foreground app and the entity shows it
- **WHEN** the TV reports the same app again
- **THEN** nothing is sent to the Remote

#### Scenario: Position

- **WHEN** a new playback position is reported
- **THEN** the update holds `media_position` and `media_position_updated_at`

### Requirement: The title shows the app when nothing else is known

While there is no title of the played media, `media_title` SHALL be the name of the app in the
foreground, as reported in `source`. While there is no image of the played media and no icon of
the app, `media_image_url` SHALL be the Android TV image that comes with the driver.

#### Scenario: App without media information

- **GIVEN** no media information is available
- **WHEN** Netflix comes to the foreground
- **THEN** `source` and `media_title` are `Netflix` and `media_image_url` is the Android TV image of the driver

### Requirement: Media information does not outlive what it describes

When the home screen or the screensaver comes to the foreground, the driver SHALL clear
`media_title`, `media_album`, `media_artist`, `media_position` and `media_duration` and SHALL show
the Android TV image of the driver. When another app comes to the foreground, title, artist, album
and image of the app before SHALL NOT be shown any longer.

#### Scenario: Back to the home screen

- **GIVEN** the entity shows title, artist and artwork of a song
- **WHEN** the user presses Home and the home screen comes to the foreground
- **THEN** title and artist have no value and the image is the Android TV image of the driver

#### Scenario: From one app to another

- **GIVEN** the entity shows title and artwork of a video in one app
- **WHEN** the user starts another app that reports no media information
- **THEN** the title is the name of the new app and the artwork of the video is gone

### Requirement: Commands with parameters are checked

The entity SHALL answer "bad request" to `select_source` without a source and to `volume` without
a volume or with a volume outside 0 to 100. Every other command SHALL be handled as defined by
the `command-mapping`, `app-launching`, `power-and-volume` and `cast-media-info` capabilities.

#### Scenario: Source missing

- **WHEN** the Remote sends `select_source` without parameters
- **THEN** the result is "bad request" and nothing is sent to the TV
