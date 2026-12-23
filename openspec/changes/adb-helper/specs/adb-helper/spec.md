# Spec Delta

## Purpose

The helper program that the client runs on a TV over ADB, and the client's side of it. The helper
reports what the TV's shell cannot: the names and images of apps, the labels of inputs, the full
information of what plays, and changes as they happen. It only reads.

## ADDED Requirements

### Requirement: The helper is one file on the TV, written when it is missing

The client SHALL keep the helper on the TV as one file in `/data/local/tmp` whose name holds a
hash of its content, and SHALL write it only when a caller starts the helper and the file is not
there. After writing a new file it SHALL remove the files of its earlier versions. It SHALL delete
all its files from the TV when its caller asks for it. The client writes no other file on a TV.

#### Scenario: The first start on a TV

- **WHEN** the helper is started on a TV that does not have its file
- **THEN** the file is written, read-only, and the helper is started from it

#### Scenario: A later start

- **WHEN** the helper is started on a TV that has the file
- **THEN** no file is written

#### Scenario: A new version

- **WHEN** a client with another version of the helper writes its file
- **THEN** the file of the earlier version is removed

#### Scenario: The helper is removed

- **WHEN** the caller asks to remove the helper
- **THEN** no file of the helper is left in `/data/local/tmp`

### Requirement: The helper is started as one command and greets

The client SHALL start the helper as one long-running command of the TV's shell and SHALL wait for
its greeting, which names the protocol version, the helper's version, the TV's Android API level
and what the helper can do on this TV. A greeting with another protocol version, or none within
the limit, SHALL end the start as unavailable. A TV without separated command output SHALL get no
helper.

#### Scenario: The helper starts

- **WHEN** the helper writes its greeting with the client's protocol version
- **THEN** the start returns the versions, the API level and the capabilities

#### Scenario: Another protocol version

- **WHEN** the greeting names a protocol version the client does not speak
- **THEN** the start ends as unavailable and the helper's command is closed

#### Scenario: The helper cannot start

- **WHEN** the process ends before its greeting, also after the file was written again once
- **THEN** the start ends as unavailable with the exit code, and nothing further is tried

#### Scenario: A TV without separated output

- **WHEN** the TV lacks the feature for separated output and exit codes
- **THEN** the start is refused as not supported and nothing is sent to the TV

### Requirement: The helper only reads

The helper SHALL only read state of the TV and report it to its client. It SHALL NOT open a
network connection, create or write a file, change a setting, send a key or a command to an app,
or start an activity. It SHALL run as the shell user of ADB with the rights that user has on the
TV, and SHALL NOT ask for or grant itself any further right.

#### Scenario: A capability the shell user lacks

- **WHEN** the TV refuses the helper the list of media sessions
- **THEN** the helper reports that capability as missing and changes nothing to get it

### Requirement: The helper ends with its connection

The helper SHALL exit when its standard input ends, when it cannot write its output, when the TV's
ADB service ends its command, when it has read no line from its client for 90 seconds, and when
Android's system process is gone. The client SHALL write a line at least every 30 seconds while
the helper runs. Nothing of the helper SHALL stay on the TV but its file.

#### Scenario: The client closes the helper

- **WHEN** the client closes the helper's command
- **THEN** the helper's process ends

#### Scenario: The connection is lost

- **WHEN** the ADB connection ends without a close
- **THEN** the helper's process ends within 90 seconds at the latest

#### Scenario: A quiet helper

- **WHEN** no request is made for five minutes
- **THEN** the client's lines keep the helper running

#### Scenario: Android's system process restarts

- **WHEN** a call of the helper into Android fails because Android's system process is gone
- **THEN** the helper exits with an exit code of its own for it and one line of error text
- **AND** its owner is told that it ended, not that it cannot run on this TV

### Requirement: The helper says what it can do, and a caller falls back

The greeting SHALL list each capability (apps, images, inputs, foreground, media, artwork) as
available, or as missing with a reason: no permission, no service, no API, or an error. A request
for a missing capability SHALL be answered as unsupported, and the helper SHALL keep running, so
that its caller uses the command of the shell for that function.

#### Scenario: Media sessions are refused on a vendor's build

- **WHEN** the greeting lists media as missing for lack of permission
- **THEN** the other capabilities work, and a request to watch media is answered as unsupported

#### Scenario: A TV without TV inputs

- **WHEN** the TV has no service for TV inputs
- **THEN** the greeting lists inputs as missing for lack of the service

### Requirement: Installed TV apps are listed with their names

The helper SHALL list the activities the TV's launcher offers, each with its package, its
activity, its name as the TV shows it in its language, and whether it has a banner.

#### Scenario: The list of apps

- **WHEN** the client asks for the apps of a TV with 25 launcher activities
- **THEN** 25 apps are returned, each with its name

#### Scenario: A name with characters outside ASCII

- **WHEN** an app's name holds accented letters, CJK characters or an emoji
- **THEN** the client receives exactly that name

### Requirement: The banner or icon of an app is delivered as a bounded image

The helper SHALL deliver the banner of an app, or its icon, as a PNG image scaled down to fit
320 × 180 pixels for a banner and 192 × 192 for an icon, never enlarged, and of at most 128 KiB.
An app without an image of the asked kind SHALL be answered as not found. The client SHALL check
the announced size and the hash of what it received.

#### Scenario: A banner

- **WHEN** the client asks for the banner of an app that has one
- **THEN** it receives a PNG image of at most 320 × 180 pixels and 128 KiB

#### Scenario: An app without a banner

- **WHEN** the client asks for the banner of an app that has only an icon
- **THEN** the request is answered as not found, and the icon can be asked for

#### Scenario: An image that stays too large

- **WHEN** an image is over 128 KiB also at half its size
- **THEN** the request is answered as too large and no image is sent

### Requirement: Inputs are listed with their labels

The helper SHALL list the TV's inputs, each with its identifier, its kind, its connection state,
the label the TV gives it, the input it belongs to for the input of a connected device, and, where
the TV lets the helper read them, the label the user gave it and whether the user hid it.

#### Scenario: An input the user named

- **WHEN** the user named an HDMI input in the TV's settings and the helper can read that name
- **THEN** the input is listed with the TV's label and the user's label

#### Scenario: The user's labels cannot be read

- **WHEN** the TV refuses the helper the user's labels
- **THEN** the inputs are listed with the TV's labels only, and without saying whether one is
  hidden

### Requirement: The app in front is reported and its changes are pushed

The helper SHALL answer which activity is in front and whether the TV is in use (awake or
dreaming). Once the client asked to watch the foreground, the helper SHALL send the current value
and then a line whenever the activity or the use of the TV changes, within about a second of the
change, and no line while nothing changes.

#### Scenario: Another app is opened

- **WHEN** the user opens another app while the foreground is watched
- **THEN** the client receives one line with the new package and activity

#### Scenario: The TV goes to standby

- **WHEN** the TV goes to standby while the foreground is watched
- **THEN** the client receives a line that says the TV is not in use

#### Scenario: Nothing was asked to be watched

- **WHEN** the client only asked for the list of apps
- **THEN** the helper pushes no line

### Requirement: Active media sessions are pushed with their metadata

Once the client asked to watch media, the helper SHALL send every active media session, at most 8
in the TV's order, and a line whenever one changes or ends: its package, playback state, position
with the time it was set, the playback speed and the TV's clock, duration, title, artist, album
and subtitle where the app gives them, and the session the TV sends media keys to where the TV
tells it. Changes of one session SHALL be sent at most once in 250 ms, with the newest state.

#### Scenario: Playback starts

- **WHEN** an app starts to play while media is watched
- **THEN** the client receives the session with title, artist, album, duration, state and
  position as the app set them

#### Scenario: Playback is paused

- **WHEN** the user pauses
- **THEN** the client receives the session with the paused state and the position at the pause

#### Scenario: The app is closed

- **WHEN** the session is no longer active
- **THEN** the client is told that this session is gone

#### Scenario: An app that sets its state very often

- **WHEN** an app sets its playback state 50 times a second
- **THEN** the client receives at most 4 lines a second for that session, each with the state at
  that time

### Requirement: Events the caller does not take are bounded

The client SHALL keep at most 32 events for its caller. While the queue is full and no answer of
the helper is awaited, the client SHALL stop reading the helper's output, so that the TV holds the
helper back and no event is lost. While an answer is awaited, the client SHALL read on, drop the
events that find the queue full, and tell the caller how many it dropped before the next event it
delivers. A caller that asks to watch again SHALL receive the current state.

#### Scenario: The caller takes no events while nothing is asked

- **WHEN** the helper reports 40 changes and the caller takes none of them until later
- **THEN** the caller receives all 40 in their order

#### Scenario: The caller takes no events while a request waits

- **WHEN** the helper reports 40 changes while a request waits for its answer and the caller
  takes no event
- **THEN** the caller receives the first 32, then the count of the 8 that were dropped
- **AND** the request is answered

### Requirement: Artwork is named by a hash and delivered on request

The helper SHALL name the artwork of a session in its media line by a hash and its size, and
SHALL send the image only when the client asks for it: a JPEG scaled down to fit 480 × 480 pixels,
of at most 128 KiB. Artwork an app gives as an internet address SHALL be passed on as that
address; the helper never fetches it. A request for artwork the session no longer shows SHALL be
answered as gone.

#### Scenario: A new track

- **WHEN** a session shows a track with a cover image
- **THEN** its media line names the artwork by a hash, and the client receives the image when it
  asks for that hash

#### Scenario: The same artwork again

- **WHEN** the next track has the same cover image
- **THEN** its media line names the same hash, and a client that has it asks for nothing

#### Scenario: The artwork changed meanwhile

- **WHEN** the client asks for a hash after the session went on to another image
- **THEN** the request is answered as gone

### Requirement: The helper's lines and images are bounded and checked

The client SHALL accept from the helper only lines of printable ASCII of at most 16 KiB, answers
to requests that are open, lists of at most 512 apps and 64 inputs, and images of at most 128 KiB
that match their announced size and hash. Anything else in the form of a line SHALL end the helper
as a protocol error; the ADB connection stays open. At most 4 requests SHALL be open at once; a further one is refused
as busy.

#### Scenario: A line that does not end

- **WHEN** the helper writes more than 16 KiB without a line end
- **THEN** the helper is ended as a protocol error and the connection stays open

#### Scenario: Lines in pieces

- **WHEN** a line arrives split across several messages of the TV, or several lines in one
- **THEN** each line is taken once and complete

#### Scenario: An image larger than announced

- **WHEN** the helper sends more image data than it announced
- **THEN** the helper is ended as a protocol error

#### Scenario: Too many requests

- **WHEN** 4 requests are open and the caller makes another
- **THEN** it is refused as busy and nothing is sent

### Requirement: Names and texts of the TV are checked and do not end the helper

The client SHALL deliver a text of the TV with every control character replaced by a space. It
SHALL leave out, and count for its caller, an app, an input and a media session whose package,
activity or identifier is not a name: empty, over 255 bytes, or with a control character. It SHALL
report an app in front without both names as none. None of these SHALL end the helper, and the
helper SHALL NOT write such an entry.

#### Scenario: An app with a package that is no name

- **WHEN** the helper lists an app whose package holds a space, next to other apps
- **THEN** the caller receives the other apps, and is told that one entry was left out
- **AND** the helper keeps running

#### Scenario: A title with control characters

- **WHEN** a session's title holds a line end and an escape sequence
- **THEN** the caller receives the title with a space in place of each control character

#### Scenario: An app in front without an activity

- **WHEN** the helper reports a package in front without an activity
- **THEN** the caller is told that no app is in front, and the helper keeps running

### Requirement: The end of the helper says what to do next

The client SHALL never start the helper again by itself. Every end of the helper SHALL carry one
of these kinds for its owner: the connection ended; unavailable (the helper cannot run on this
TV); ended (it exited, was killed, broke the protocol, stopped answering, or its start failed for
a reason that passes); closed by the caller. A request that fails alone (busy, unsupported, not
found, too large, gone) SHALL NOT end the helper.

#### Scenario: The TV kills the helper

- **WHEN** the helper's process ends while it runs
- **THEN** every open request and the events end as ended, with the exit code if the TV told one
- **AND** the client starts nothing

#### Scenario: The helper stops answering

- **WHEN** a request gets no answer within 30 seconds while the TV answers the connection
- **THEN** the helper is ended, its command is closed, and the connection stays open

#### Scenario: The TV pauses

- **WHEN** the TV sends nothing for a time after which the connection is not lost yet, and goes on
  then
- **THEN** the helper stays, and the open requests get their answers

#### Scenario: A start while the connection is busy

- **WHEN** a step of the start is refused because the connection is busy, or the TV does not
  answer it in time
- **THEN** the start ends as ended, not as unavailable, and may be tried again

#### Scenario: The owner closes the helper

- **WHEN** the owner closes the helper while a request is open
- **THEN** the request ends as closed, which is not a failure

### Requirement: Titles, labels and images are not logged

The client SHALL NOT write the lines of the helper, the output of a query, a title, a label, a
name of an app or of a device, or the bytes of an image to the log at any level. It MAY log the
kind and size of a line, the name of a query with its time, the helper's versions and
capabilities, an exit code and the hash of an image.

#### Scenario: A full run at the most detailed log level

- **WHEN** the queries of the shell and a helper session with apps, inputs, a banner, media and
  artwork run at trace level
- **THEN** the log holds none of the titles, labels and names the TV sent
