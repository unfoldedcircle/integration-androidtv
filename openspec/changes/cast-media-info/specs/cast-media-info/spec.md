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

### Requirement: Media that loads is shown as buffering

When Google Cast reports that the player plays at speed 0, the entity SHALL show `BUFFERING`, since the
Remote counts the position on while the state is `PLAYING`. When the speed is no longer 0, the driver
SHALL report `PLAYING` and the position with the time it was valid.

#### Scenario: A seek in YouTube

- **GIVEN** a video plays
- **WHEN** the user seeks, and Google Cast reports playing at speed 0 and two seconds later at speed 1
- **THEN** the entity shows `BUFFERING` with the new position, and two seconds later `PLAYING` with the position valid then

### Requirement: Media the user left is cleared

When an app does not report that its media ended, the driver SHALL clear the media information within 10
seconds after the user left the media, if the app says so when it is asked.

#### Scenario: Back in YouTube

- **GIVEN** the entity shows a video of YouTube
- **WHEN** the user leaves the video with the back button and YouTube reports nothing
- **THEN** after about 5 seconds the entity shows `ON` and `YouTube`, without artist, position and duration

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

## MODIFIED Requirements

### Requirement: The artwork is the first image Google Cast reports

The driver SHALL show the first image of the played media as `media_image_url`. It SHALL load
the image from the address Google Cast reports and serve it to the Remote in the form and size
the SDK chooses for artwork, so that the Remote needs no access to the image's server. While
Google Cast reports no image, or the image cannot be loaded, the image SHALL be the icon of the
app, when the `app-metadata` capability provides one, and the Android TV image of the driver
otherwise.

#### Scenario: Artwork

- **WHEN** Google Cast reports media with two images
- **THEN** `media_image_url` shows the first, served by the driver

#### Scenario: No artwork

- **GIVEN** a TV without the option for app icons from the internet
- **WHEN** Google Cast reports media without an image
- **THEN** `media_image_url` is the Android TV image of the driver

#### Scenario: Artwork that cannot be loaded

- **GIVEN** a TV without the option for app icons from the internet
- **WHEN** Google Cast reports an image whose server does not answer
- **THEN** `media_image_url` is the Android TV image of the driver

### Requirement: Large Plex artwork is requested smaller

When the driver loads artwork from a Plex transcode address (its path contains
`/photo/:/transcode`) with a `width` or `height` above 480, it SHALL request the image with these
parameters set so that neither exceeds 480 and the aspect ratio is kept. A smaller request SHALL
NOT be made larger. When the smaller request fails, the driver SHALL load the address as Google
Cast reported it.

#### Scenario: Large artwork

- **WHEN** the artwork address is a Plex transcode address with `width=1920&height=1080`
- **THEN** the driver requests it with `width=480&height=270` and is otherwise the same

#### Scenario: Small artwork

- **WHEN** the artwork address is a Plex transcode address with `width=300&height=300`
- **THEN** the driver requests the address unchanged

#### Scenario: Other address

- **WHEN** the artwork address is not a Plex transcode address
- **THEN** no `width` or `height` parameter is added to it

#### Scenario: Smaller request fails

- **GIVEN** a Plex server that refuses the request with `width=480&height=270`
- **WHEN** the artwork address is a Plex transcode address with `width=1920&height=1080`
- **THEN** the driver requests the address as Google Cast reported it
