# Spec Delta

## ADDED Requirements

### Requirement: Google Cast information belongs to the app it started with

The driver SHALL show the information of a Google Cast session (its media, playback state and
app name) only while the app that was in the foreground when the session started is in the
foreground. A session that starts at most 3 seconds before another app comes to the foreground
belongs to that app. While another app is in front, the entity SHALL show that app as the
`media-player-entity` capability defines.

#### Scenario: Switched to another app

- **GIVEN** the entity shows title and artwork from the Google Cast session of a video app
- **WHEN** the user starts another app that has no Google Cast session, and the first app's session still reports
- **THEN** the title is the name of the new app, the artwork of the video is gone, and the state follows the new app

#### Scenario: Back to the first app

- **GIVEN** the user switched from a video app with a Google Cast session to another app
- **WHEN** the video app comes to the foreground again and its session still runs
- **THEN** the entity shows the media information of that session again

#### Scenario: Cast from a phone

- **GIVEN** the TV shows its home screen
- **WHEN** a phone casts a video, Google Cast reports the new session, and 1 second later the video app comes to the foreground
- **THEN** the entity shows the media information of that session

### Requirement: A position that does not follow is reported at once

The driver SHALL report `media_position` at once, with the time it was valid, when the position
Google Cast reports differs by more than 5 seconds from the position that follows from the last
one reported, and when other media starts. The interval of the requirement "The position is
reported at intervals" SHALL apply only while playback goes on as expected.

#### Scenario: Seek on the TV

- **GIVEN** a video plays and its position was reported 10 seconds ago at 600 seconds
- **WHEN** the user skips ahead and Google Cast reports the position 670
- **THEN** `media_position` 670 is reported at once with the time it was valid

#### Scenario: Next item

- **GIVEN** a song plays and its position was reported 5 seconds ago
- **WHEN** Google Cast reports the next song at position 0
- **THEN** `media_position` 0 is reported at once with the title of the next song

#### Scenario: Playback goes on

- **GIVEN** a video plays and its position was reported 10 seconds ago at 600 seconds
- **WHEN** Google Cast reports the position 610
- **THEN** no position is reported

### Requirement: A Google Cast connection that ends is cleared

When the Google Cast connection to a TV ends and no immediate new attempt re-establishes it, the
driver SHALL clear the media information that came from Google Cast and SHALL show state, title
and image by the app in the foreground. While an immediate new attempt runs, the entity SHALL
keep what it shows.

#### Scenario: Google Cast cannot be re-established

- **GIVEN** the entity shows title and artist of a song from Google Cast and the state `PAUSED`
- **WHEN** the Google Cast connection is lost and the attempt to re-open it fails
- **THEN** title is the name of the app, artist has no value and the state follows the app

#### Scenario: Re-established at once

- **GIVEN** the entity shows title and artist of a song from Google Cast
- **WHEN** the Google Cast connection is lost after it was up for minutes and the immediate new attempt succeeds
- **THEN** title and artist are not cleared in between
