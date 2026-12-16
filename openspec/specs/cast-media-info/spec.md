# cast-media-info Specification

## Purpose

The remote protocol tells which app is in the foreground, but not what it plays. Many Android TV
devices also answer Google Cast, which reports title, artist, artwork, position and playback
state. This capability defines how the driver uses a second, optional connection over Google Cast
to show what is played and to seek, and that this connection never gets in the way of the remote
control.

## Requirements

### Requirement: Google Cast is only used when the option is enabled

The driver SHALL open a Google Cast connection to a TV only when the option "Google Cast media
information" is enabled for it. It SHALL use the address of the TV and the standard Google Cast
port.

#### Scenario: Option disabled

- **GIVEN** a TV without the option
- **WHEN** the driver connects to the TV
- **THEN** no Google Cast connection is opened

#### Scenario: Option enabled

- **GIVEN** a TV with the option
- **WHEN** the remote connection is established
- **THEN** the driver opens a Google Cast connection to the same address

### Requirement: Google Cast follows the remote connection

The driver SHALL open the Google Cast connection when the remote connection to the TV is
established and again when the TV reports that it was switched on. It SHALL close the Google Cast
connection when it disconnects from the TV. It SHALL re-establish a Google Cast connection that
was lost while the remote connection is up, with the retry policy of `connection-lifecycle`. The
Google Cast connection has the same owner as the remote connection, as `connection-lifecycle`
defines.

#### Scenario: TV switched on

- **GIVEN** a TV with the option that closed its Google Cast connection in standby
- **WHEN** the TV reports that it is on
- **THEN** the driver opens the Google Cast connection again

#### Scenario: Nobody needs the TV

- **WHEN** the driver disconnects from the TV
- **THEN** the Google Cast connection is closed too

#### Scenario: Google Cast connection lost

- **GIVEN** the remote connection is up and the TV is on
- **WHEN** the Google Cast connection is lost
- **THEN** the driver opens it again without waiting for the TV to be switched off and on

### Requirement: Google Cast never blocks the remote control

A Google Cast connection that cannot be established, is slow or fails SHALL NOT delay or fail the
remote connection, the state of the entities or any command that does not need Google Cast. A TV
that does not support Google Cast SHALL work as if the option were disabled.

#### Scenario: TV without Google Cast

- **GIVEN** a TV with the option that does not answer Google Cast
- **WHEN** the driver connects
- **THEN** the entity becomes available and key commands work

#### Scenario: Attempt limited in time

- **WHEN** the TV does not answer the Google Cast connection within 10 seconds
- **THEN** the attempt ends

### Requirement: Media information is taken from Google Cast

The driver SHALL report title, artist and album of the played media as `media_title`,
`media_artist` and `media_album`, and its duration and position in whole seconds as
`media_duration` and `media_position`. While Google Cast reports no title, `media_title` SHALL be the name of the app Google Cast
reports, as defined for the app name by the `media-player-entity` capability.

#### Scenario: Song starts

- **WHEN** Google Cast reports the title `Song`, the artist `Band`, the album `Record` and a duration of 215.4 seconds
- **THEN** the entity reports these as title, artist and album, and `media_duration` 215

#### Scenario: Next item without an album

- **GIVEN** the entity shows an album
- **WHEN** Google Cast reports the next item without an album
- **THEN** `media_album` has no value

### Requirement: Partial reports of Google Cast keep what is known

A report of Google Cast that leaves out the media SHALL keep the media information that is known.
A report of other media SHALL replace it: a value that report does not hold SHALL be cleared. The
end of playback SHALL clear it, as the requirement on the playback state defines.

#### Scenario: A report with the position only

- **GIVEN** the entity shows title, artist and album of a song
- **WHEN** Google Cast reports a new position without the media
- **THEN** title, artist and album stay

### Requirement: Only the current Google Cast session is reported

The driver SHALL take media information only from the Google Cast session of the app that is
running on the TV now. A report of an app or session that has ended SHALL be ignored, so that
media information of the app before is not shown again.

#### Scenario: A late report of the app before

- **GIVEN** the user switched from one app to another
- **WHEN** a report of the Google Cast session of the first app arrives afterwards
- **THEN** it is ignored, and the entity keeps what it shows for the second app

### Requirement: The media type is taken from Google Cast

The driver SHALL report `media_type` as `movie` for a movie, `tv_show` for an episode of a series,
`music` for a music track, and `video` for generic and any other media.

#### Scenario: Music

- **WHEN** Google Cast reports a music track
- **THEN** the entity reports `media_type` `music`

### Requirement: The playback state is taken from Google Cast

When Google Cast reports a playback state, the entity SHALL show `PLAYING` for playing, `PAUSED`
for paused, `BUFFERING` for buffering, and `ON` for idle and unknown. When playback ends (idle),
the driver SHALL clear the media information.

#### Scenario: Paused

- **GIVEN** the entity shows `PLAYING`
- **WHEN** the user pauses and Google Cast reports paused
- **THEN** the entity shows `PAUSED`

#### Scenario: Playback ended

- **WHEN** Google Cast reports idle
- **THEN** the entity shows `ON` and title, artist, album, position and duration are cleared

### Requirement: The position is reported at intervals

The driver SHALL report `media_position` when the duration changes and otherwise at most once in
30 seconds while the position changes. It SHALL report the position at once when the playback
state changes. Each report carries the time it was valid, as the `media-player-entity` capability
defines, so that the Remote can count on by itself.

#### Scenario: Continuous playback

- **GIVEN** a video plays and Google Cast reports the position every second
- **WHEN** 60 seconds pass
- **THEN** the driver reported the position two or three times, not sixty

#### Scenario: Paused

- **WHEN** Google Cast reports paused with a new position
- **THEN** the state and the position are reported at once

### Requirement: The artwork is the first image Google Cast reports

The driver SHALL report the address of the first image of the played media as `media_image_url`.
The Remote loads the image; the driver SHALL NOT download it. While Google Cast reports no image,
the image SHALL be the icon of the app, when the `app-metadata` capability provides one, and the
Android TV image of the driver otherwise.

#### Scenario: Artwork

- **WHEN** Google Cast reports media with two images
- **THEN** `media_image_url` is the address of the first

#### Scenario: No artwork

- **GIVEN** a TV without the option for app icons from the internet
- **WHEN** Google Cast reports media without an image
- **THEN** `media_image_url` is the Android TV image of the driver

### Requirement: Large Plex artwork is requested smaller

When the address of the artwork is a Plex transcode address (its path contains
`/photo/:/transcode`) with a `width` or `height` above 480, the driver SHALL change these
parameters so that neither exceeds 480 and the aspect ratio is kept. When only one of the two is
present, it SHALL be set to 480. Any other address SHALL be passed on unchanged.

#### Scenario: Large artwork

- **WHEN** the artwork address is a Plex transcode address with `width=1920&height=1080`
- **THEN** the reported address has `width=480&height=270` and is otherwise the same

#### Scenario: Small artwork

- **WHEN** the artwork address is a Plex transcode address with `width=300&height=300`
- **THEN** the address is reported unchanged

#### Scenario: Other address

- **WHEN** the artwork address is not a Plex transcode address
- **THEN** the address is reported unchanged

### Requirement: Seeking uses Google Cast

The command `seek` SHALL set the playback position, given in seconds as `media_position`, through
Google Cast. Seeking SHALL NOT change the playback state: paused media stays paused. Without a
Google Cast connection to the TV the driver SHALL answer "service unavailable"; when Google Cast
reports an error, "server error".

#### Scenario: Seek

- **GIVEN** a Google Cast connection and a video that plays
- **WHEN** the Remote sends `seek` with `media_position` 600
- **THEN** playback continues at 10 minutes and the result is "ok"

#### Scenario: Seek while paused

- **GIVEN** a Google Cast connection and a paused video
- **WHEN** the Remote sends `seek` with `media_position` 600
- **THEN** the position is 10 minutes and the video stays paused

#### Scenario: No Google Cast

- **GIVEN** a TV without a Google Cast connection
- **WHEN** the Remote sends `seek`
- **THEN** the result is "service unavailable"
