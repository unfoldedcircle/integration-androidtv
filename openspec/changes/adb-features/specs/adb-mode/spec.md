# Spec Delta

## Purpose

ADB (the Android Debug Bridge) as an optional part of a TV: its inputs and installed apps as
sources, the app in front, what plays on the TV, and the images of the apps. ADB adds to the Android
TV Remote connection and never replaces it.

## ADDED Requirements

### Requirement: ADB adds to a TV and takes nothing away

ADB SHALL be off for every TV until the user sets it up. A TV without ADB SHALL behave as if this
capability did not exist. For a TV with ADB, a failure of ADB SHALL NOT disable a function the TV
has without ADB. The driver SHALL NOT send keys, text, volume or power commands over ADB on its own.
The one exception is the key of an HDMI port, to show an input that the user selected.

#### Scenario: Not set up

- **GIVEN** a TV without ADB
- **WHEN** a Remote uses the TV
- **THEN** the driver opens no ADB connection to it

#### Scenario: Keys with ADB

- **GIVEN** a TV with ADB connected
- **WHEN** the Remote sends `cursor_enter`
- **THEN** the key is sent through the Android TV Remote connection

### Requirement: The source list of a TV with ADB holds its inputs and its apps

For a TV with ADB whose lists were read, `source_list` SHALL hold the inputs of the TV in the order
of their ports, followed by the installed apps with a launcher entry for the TV, in the order of
their names. The apps SHALL have the names the TV shows for them. On a TV without inputs the list
SHALL hold the apps only.

#### Scenario: A TV set

- **GIVEN** a TV with ADB, three HDMI inputs and the apps `Netflix` and `ARD Mediathek`
- **WHEN** the Remote reads the media player
- **THEN** `source_list` holds the three inputs, then `ARD Mediathek`, then `Netflix`

#### Scenario: A streaming box

- **GIVEN** a streaming box with ADB
- **WHEN** the Remote reads the media player
- **THEN** `source_list` holds the installed apps only

### Requirement: Which inputs are offered

The driver SHALL offer the inputs of the TV's connectors, also when nothing is connected to them. It
SHALL NOT offer a tuner, the input of an app, the extra input the TV lists for a device behind a
connector, an input the user hid on the TV, or one that the TV does not allow to be shown directly.

#### Scenario: An input the user hid

- **GIVEN** the user hid the input HDMI 3 in the TV's settings
- **WHEN** the driver has read the inputs
- **THEN** `source_list` does not hold it

#### Scenario: Nothing connected

- **GIVEN** nothing is connected to HDMI 2
- **WHEN** the driver has read the inputs
- **THEN** `source_list` holds HDMI 2

### Requirement: The name of an input

An input SHALL have the first of these names that is not empty: the name the user gave it on the TV;
the name the TV gives it; `HDMI` and the number of its port; the kind of its connector. The name of
the connected device SHALL NOT be used, since it changes with the device.

#### Scenario: Named by the user

- **GIVEN** the user named the input HDMI 1 `Console` on the TV
- **WHEN** the driver has read the inputs
- **THEN** `source_list` holds `Console`

#### Scenario: Without a name

- **GIVEN** the TV gives the input at port 2 no name
- **WHEN** the driver has read the inputs
- **THEN** `source_list` holds `HDMI 2`

### Requirement: Each name of the source list with ADB is unique

A name SHALL be at most 100 characters long. When two entries have the same name, the driver SHALL
add the package of an app, or the port of an input, to the name. An input whose name is `HDMI` and
the number of its own port, an input without a known port, and an app that is not of ADB's list SHALL
keep the name. Where this does not make a name unique, the driver SHALL add a number.

#### Scenario: Two apps with one name

- **GIVEN** the apps `com.example.a` and `com.example.b` are both named `TV`
- **WHEN** the Remote reads the media player
- **THEN** `source_list` holds `TV (com.example.a)` and `TV (com.example.b)`

#### Scenario: An input named as an app

- **GIVEN** the user named the input HDMI 1 `Kodi`, and the app `org.xbmc.kodi` is named `Kodi`
- **WHEN** the Remote reads the media player
- **THEN** `source_list` holds `Kodi (HDMI 1)` and `Kodi (org.xbmc.kodi)`

### Requirement: The lists are read at every ADB connection and kept

The driver SHALL read the apps and the inputs each time ADB is connected, when the TV comes out of
standby while ADB stays connected, also on a TV without the helper, and when the TV refused to open an
entry of the list. It SHALL keep the last lists across restarts and use them while ADB is not
connected. Before the first list, `source_list` SHALL hold the built-in apps.

#### Scenario: A new app

- **GIVEN** an app was installed while the Remote was in standby
- **WHEN** the Remote wakes up and ADB is connected again
- **THEN** `source_list` holds the new app

#### Scenario: A new app on a connection that stays

- **GIVEN** an app was installed on a TV whose ADB stays connected, and the TV went to standby after it
- **WHEN** the TV is switched on
- **THEN** `source_list` holds the new app

#### Scenario: Driver restart

- **GIVEN** a TV with ADB whose lists were read, and which is off
- **WHEN** the driver restarts
- **THEN** `source_list` holds the inputs and apps that were read last

#### Scenario: Damaged file

- **GIVEN** the kept lists cannot be read
- **WHEN** the driver starts
- **THEN** the log says so, and the lists are read again at the next ADB connection

#### Scenario: A standby of a TV without the helper

- **GIVEN** a TV with ADB on which the helper does not run, whose user named an input anew
- **WHEN** the TV is switched on again while ADB stays connected
- **THEN** `source_list` holds the new name

### Requirement: A missing answer takes nothing from the lists

When the TV does not tell something it told before, or names no input of a connector any more, the
driver SHALL keep the last inputs or apps as they are. An input the user hid SHALL leave the list, also
when no input is left then.

#### Scenario: An answer is missing

- **GIVEN** a TV with ADB whose inputs were read, with a name the user gave and an input the user hid
- **WHEN** the next reading fails to get the names of the user
- **THEN** `source_list` holds the inputs as before, with that name and without the hidden input

#### Scenario: A TV that names no input

- **GIVEN** a TV with ADB whose inputs were read, and which has just started
- **WHEN** it answers the next reading without any input
- **THEN** `source_list` holds the inputs as before

#### Scenario: Every input hidden

- **GIVEN** a TV with ADB whose inputs were read
- **WHEN** the user hides all of them on the TV and the lists are read again
- **THEN** `source_list` holds no input

### Requirement: A SHIELD paired for its apps keeps the SHIELD's list

On an NVIDIA SHIELD paired for its installed apps, the apps of the source list, their names, their
images and how they are started SHALL stay as the `shield-apps` capability defines, also with ADB.

#### Scenario: Both set up

- **GIVEN** a SHIELD paired for its apps, with ADB
- **WHEN** the Remote selects the source `Netflix`
- **THEN** the SHIELD's own service starts the app

### Requirement: A selected source is found in the lists of ADB

For a TV with ADB the driver SHALL find a selected source in its lists, in this order, with names
regardless of case:

1. by the name of an input or an app in `source_list`;
2. by the package of an app;
3. by `HDMI` and the number of a port the list has an input for;
4. by a name an entry had before, as the next requirement defines.

A source that is in none of them SHALL be resolved as for a TV without ADB.

#### Scenario: A button from before ADB

- **GIVEN** a button that selects `HDMI 1`, and a TV with ADB whose input at port 1 is named `Console`
- **WHEN** the user presses it
- **THEN** the TV shows the input HDMI 1

#### Scenario: An input named as another port

- **GIVEN** a TV with ADB whose input at port 1 the user named `HDMI 2`, and whose input at port 2 is named `Console`
- **WHEN** the Remote selects the source `HDMI 2`
- **THEN** the TV shows the input at port 1

#### Scenario: A built-in app that is not installed

- **GIVEN** a TV with ADB whose list does not hold the HBO Max app
- **WHEN** the Remote selects the source `HBO Max`
- **THEN** the TV is asked to open `https://play.hbomax.com`

### Requirement: A stored name is found after its entry changed it

The name of an entry changes when another entry gets or loses the same name. The driver SHALL still find
a selected source: first by the name an entry has without its addition, then by the name an entry would
have with its package or port added. When an input and an app both have the name without the addition, the
input SHALL be taken, but the app when the driver has a built-in app of that name.

#### Scenario: A stored name whose entry got an addition

- **GIVEN** a button that selects the input `Console` at HDMI 1, and an app `Console` that was installed later
- **WHEN** the user presses the button, while `source_list` holds `Console (HDMI 1)`
- **THEN** the TV shows the input HDMI 1

#### Scenario: A stored name whose entry lost its addition

- **GIVEN** a button that selects `Console (HDMI 1)`, and the app `Console` was removed from the TV
- **WHEN** the user presses the button, while `source_list` holds `Console`
- **THEN** the TV shows the input HDMI 1

#### Scenario: A button of a built-in app from before ADB

- **GIVEN** a button that selects `Kodi`, and a TV with ADB with an input and an app that are both named `Kodi`
- **WHEN** the user presses it
- **THEN** the TV starts the app

### Requirement: An input is shown through ADB

When a selected source is an input of the list, the driver SHALL ask the TV over ADB to show that
input, and SHALL answer "ok" when the TV took the request and "not found" when the TV started nothing.

#### Scenario: Switch

- **GIVEN** a TV with ADB connected and the input `Console` at HDMI 1
- **WHEN** the Remote selects the source `Console`
- **THEN** the TV shows the input HDMI 1 and the result is "ok"

#### Scenario: Started by no way

- **GIVEN** a TV with ADB connected that answers every way with an error
- **WHEN** the Remote selects an input
- **THEN** the result is "not found" and the list is read again

### Requirement: An input is asked for in the way its TV needs

The driver SHALL choose the way by the manufacturer and the model of the TV. It SHALL try the next way
only when the TV answered that it started nothing.

| TV | Asked for the input by |
|---|---|
| Philips | the TV app of Philips, then the address of the input |
| Sony, HDMI 1 to HDMI 4 | the TV app of Sony, then the key of the port |
| Sony, another input | the TV app of Sony, then the address of the input |
| every other | the address of the input |

#### Scenario: A Philips TV

- **GIVEN** a Philips TV with ADB connected that answers that it does not have the TV app of Philips
- **WHEN** the Remote selects an input
- **THEN** the TV is asked for the address of the input and the result is "ok"

#### Scenario: A Sony TV

- **GIVEN** a Sony TV with ADB connected and an input at HDMI 2
- **WHEN** the Remote selects that input
- **THEN** the TV is asked through the TV app of Sony, and for nothing else

#### Scenario: A Sony TV without its TV app

- **GIVEN** a Sony TV with ADB connected that answers that it does not have the TV app of Sony, and an
  input at HDMI 2
- **WHEN** the Remote selects that input
- **THEN** `KEYCODE_TV_INPUT_HDMI_2` is sent over ADB, and nothing after it

#### Scenario: Another TV

- **GIVEN** a Hisense TV with ADB connected
- **WHEN** the Remote selects an input
- **THEN** the TV is asked for the address of the input, and for nothing else

### Requirement: An input is selected by its key while ADB is not connected

While ADB is not connected, the driver SHALL send the key of the inputs HDMI 1 to HDMI 4 through the
Android TV Remote connection, and for an input without an HDMI port the key that the selected name has
on a TV without ADB. It SHALL answer "service unavailable" for every other input.

#### Scenario: ADB not connected

- **GIVEN** a TV with ADB, not connected, and the input `Console` at HDMI 1
- **WHEN** the Remote selects the source `Console`
- **THEN** one short press of `KEYCODE_TV_INPUT_HDMI_1` is sent

#### Scenario: Another connector with a key

- **GIVEN** a TV with ADB, not connected, and the input `Composite 1` in its list
- **WHEN** the Remote selects it
- **THEN** one short press of `KEYCODE_TV_INPUT_COMPOSITE_1` is sent, as without ADB

#### Scenario: An input without a key

- **GIVEN** a TV with ADB, not connected, and the input `Component` in its list
- **WHEN** the Remote selects it
- **THEN** the result is "service unavailable"

### Requirement: An app is started through ADB

When a selected source is an app of ADB's list, the driver SHALL start its launcher entry over ADB
and answer "ok" when the TV started it and "not found" when the TV did not. While ADB is not
connected, the driver SHALL open the link of the built-in app with that package, or without one the
package through the Play Store.

#### Scenario: Started

- **GIVEN** a TV with ADB connected and `Kodi` in its list
- **WHEN** the Remote selects the source `Kodi`
- **THEN** the TV starts Kodi and the result is "ok"

#### Scenario: Removed on the TV

- **GIVEN** Kodi was removed on the TV after the list was read
- **WHEN** the Remote selects the source `Kodi`
- **THEN** the result is "not found" and the list is read again

#### Scenario: ADB not connected

- **GIVEN** a TV with ADB, not connected, whose list holds `org.xbmc.kodi` as `Kodi`
- **WHEN** the Remote selects the source `Kodi`
- **THEN** the TV is asked to open `market://launch?id=org.xbmc.kodi`

### Requirement: A selection sent over ADB has no fallback

When the TV does not answer a selection over ADB within 5 seconds, the result SHALL be "timeout". The
5 seconds are for the whole selection, also when an input is asked for in more than one way. When the
ADB connection ends meanwhile, the result SHALL be "service unavailable". In both cases the driver
SHALL NOT try another way, since the TV may have done it.

#### Scenario: No answer

- **GIVEN** a TV that does not answer a request over ADB
- **WHEN** the Remote selects the source `Kodi`
- **THEN** the result is "timeout" after 5 seconds and no link is opened

### Requirement: The app in front comes from the newest report

For a TV with ADB, the driver SHALL use the app in front that was reported last by either the
Android TV Remote connection or ADB, where a repeated report of the same app by the same connection
does not count. The power state SHALL come from the Android TV Remote connection only. An app that
ADB tells while the TV is not in use SHALL NOT be used.

#### Scenario: The remote connection tells first

- **GIVEN** a TV with ADB that shows YouTube
- **WHEN** the Android TV Remote connection reports Netflix and ADB still tells YouTube
- **THEN** `source` is `Netflix`

#### Scenario: Only ADB tells

- **GIVEN** a TV whose Android TV Remote connection does not report the app in front
- **WHEN** ADB tells that Netflix is in front
- **THEN** `source` is `Netflix`

#### Scenario: Standby

- **GIVEN** a TV in standby that still names Netflix as its app over ADB
- **WHEN** the Remote reads the media player
- **THEN** its state is `OFF`

### Requirement: A home screen that shows for a moment is not reported

A home screen that only ADB tells SHALL be reported when it has been in front for 2 seconds.

#### Scenario: End of the screensaver

- **GIVEN** a TV with ADB whose screensaver ends
- **WHEN** ADB tells an activity of the home screen for one second and then Netflix
- **THEN** `source` changes to `Netflix` without the home screen between

### Requirement: The input being shown is the source

While a TV with ADB shows one of its offered inputs, `source` and `media_title` SHALL be the name of
that input, the state SHALL be `PLAYING`, and no media information SHALL be shown. A change from one
input to another made on the TV itself SHALL be reported within 15 seconds. The name of an input SHALL
NOT be shown for an app that came to the front after the TV told that input, unless the TV tells it
again.

#### Scenario: Switched on the TV

- **GIVEN** a TV with ADB connected that shows HDMI 1
- **WHEN** the user switches to HDMI 2 with the TV's own remote
- **THEN** within 15 seconds `source` is the name of the input HDMI 2

#### Scenario: An app opened from an input

- **GIVEN** a TV with ADB connected that shows HDMI 1
- **WHEN** the user opens Netflix
- **THEN** `source` changes to `Netflix`, and the name of the input is not shown after it

#### Scenario: The input app reports playback

- **GIVEN** a TV that shows an input, and whose input app reports that it plays
- **WHEN** the Remote reads the media player
- **THEN** `media_title` is the name of the input and there is no artist, position or duration

### Requirement: The TV is asked for its input when it can have changed

The driver SHALL ask a TV with ADB which input it shows when an app that is neither home screen nor
screensaver comes to the front, once more a few seconds later when the TV showed none or did not
answer, after the driver switched an input, and every 10 seconds while an input is shown. It SHALL NOT
ask a TV without inputs, and SHALL NOT go on asking while an app that shows no input stays in front.

#### Scenario: The input app is in front before its input

- **GIVEN** a TV with ADB whose input app comes to the front, and that shows HDMI 1 two seconds later
- **WHEN** 5 seconds have passed
- **THEN** `source` is the name of the input HDMI 1

#### Scenario: An app that shows no input

- **GIVEN** a TV with ADB and inputs
- **WHEN** Netflix comes to the front and stays there for an hour
- **THEN** the driver asked the TV twice which input it shows

### Requirement: What the app in front plays is shown

For a TV with ADB connected, the media player SHALL show what the app in front plays: title, artist,
album, duration, position, artwork and the playback state. Playback of an app that is not in front,
or while the TV shows its home screen, its screensaver or an input, SHALL NOT be shown.

#### Scenario: A song

- **GIVEN** a TV with ADB connected and a music app in front
- **WHEN** the app plays a song
- **THEN** the media player shows its title, artist, album, duration, position and artwork, and the state `PLAYING`

#### Scenario: Paused

- **WHEN** the user pauses the app in front
- **THEN** the state is `PAUSED` and the title stays

#### Scenario: The same artwork in the next session

- **GIVEN** a song whose artwork the TV did not give when the driver asked for it
- **WHEN** the app starts a new session with the same artwork, and the TV gives it now
- **THEN** the media player shows the artwork

#### Scenario: An old session of another app

- **GIVEN** a music app that was paused and is no longer in front
- **WHEN** YouTube is in front and plays a video
- **THEN** the media player shows the video of YouTube

#### Scenario: Loading

- **WHEN** the app in front reports a title, and that it plays at speed 0
- **THEN** the state is `BUFFERING`

### Requirement: What was shown stays between two titles

When the app in front tells no title or no playback any more, the media player SHALL go on showing what
it showed last of that app for up to 2 seconds, or until the app has a title. It SHALL NOT do so when
another app, the home screen, the screensaver or an input comes to the front, when the TV goes to
standby, or when the helper program ends.

#### Scenario: The next video in a new session

- **GIVEN** a video app in front that shows a title and artwork
- **WHEN** the app ends its session and tells the title of the next video in a new session a second later
- **THEN** the title and the artwork change to those of the next video, and the name of the app does not show in between

#### Scenario: Playback ends

- **WHEN** the app in front ends its session and starts no other one
- **THEN** after 2 seconds the media player shows the app without media information

#### Scenario: Another app within the two seconds

- **WHEN** the app in front ends its session and another app comes to the front at once
- **THEN** nothing of the app before is shown

### Requirement: Playback without a title shows the app

When the app in front reports a playback state without a title, and nothing shown before stays, the
media player SHALL show the state, with the name of the app as `media_title` and without artist, album,
position and duration.

#### Scenario: No title

- **GIVEN** an app in front that has told no title yet
- **WHEN** the app in front reports that it is paused and no title
- **THEN** the state is `PAUSED` and `media_title` is the name of the app

### Requirement: Google Cast media comes before ADB media

For a TV with both, the media player SHALL show the media information of Google Cast while it belongs
to the app in front and has a title, and otherwise that of ADB. It SHALL NOT mix the two. A `seek`
SHALL be sent to Google Cast only while the app that is shown is the one of the session of Google Cast,
and SHALL be answered "service unavailable" otherwise. For a TV without ADB, `seek` SHALL stay as it is without this
change.

#### Scenario: Cast to the TV

- **GIVEN** a TV with ADB and Google Cast media information
- **WHEN** a phone casts a video whose title Google Cast reports
- **THEN** the media player shows the information of Google Cast, and `seek` acts on that video

#### Scenario: Played on the TV

- **GIVEN** a TV with ADB and Google Cast media information
- **WHEN** the app in front plays something Google Cast does not report
- **THEN** the media player shows the information of ADB

#### Scenario: A seek in the app in front, with the title of ADB

- **GIVEN** a TV with both, whose app in front plays a video that Google Cast reports without a title and ADB with one
- **WHEN** the Remote sends `seek`
- **THEN** Google Cast gets it

#### Scenario: A seek with Google Cast in an app behind

- **GIVEN** a TV with ADB and Google Cast media information, with a paused video of Google Cast in an app that is no longer in front
- **WHEN** the app in front plays a song that ADB tells, and the Remote sends `seek`
- **THEN** the command is answered "service unavailable" and Google Cast gets no seek

### Requirement: The position is reported when it does not follow

The driver SHALL report `media_position` of ADB media when the media, the state or the duration
changes, and when the position differs by more than 5 seconds from the one that follows from the last
report. It SHALL NOT report a state again when nothing visible changed.

#### Scenario: Steady playback

- **WHEN** an app repeats its playback state every second during steady playback
- **THEN** the Remote gets no change for it

#### Scenario: Skipped on the TV

- **WHEN** the user skips forward by one minute on the TV
- **THEN** the Remote gets the new position

#### Scenario: At the end

- **WHEN** an app stays at the end of what it played and repeats every second that it plays
- **THEN** the Remote gets no change for it

### Requirement: ADB adds media features

A TV with ADB SHALL have the features `media_artist`, `media_album`, `media_position` and
`media_duration` in addition to those it has without ADB, and SHALL lose them when ADB is turned off.
ADB SHALL NOT add `seek`.

#### Scenario: Set up

- **GIVEN** a TV without Google Cast media information
- **WHEN** the user sets up ADB for it
- **THEN** the media player offers the four features and no `seek`

### Requirement: The images of the apps come from the TV

For each app of ADB's list the driver SHALL load the banner of the app from the TV, or its icon when
it has no banner, keep it across restarts, and delete it when the app leaves the list. It SHALL NOT
need the internet for them, and SHALL NOT load an image again that it kept.

#### Scenario: Image of the app in front

- **GIVEN** a TV with ADB whose images were loaded
- **WHEN** Netflix is in front and plays nothing
- **THEN** `media_image_url` shows the banner of Netflix from the TV

### Requirement: A TV without the helper gets its inputs

When the driver's helper program has never run on a TV with ADB, the source list SHALL hold the
inputs of the TV followed by the built-in apps. While it does not run, selecting an input SHALL
work, and the media player SHALL show the app in front and media information as without ADB. The
driver SHALL NOT try the helper again before the next ADB connection.

#### Scenario: The helper cannot run

- **GIVEN** a TV with ADB on which the helper never ran, because Android does not allow it
- **WHEN** the Remote reads the media player
- **THEN** `source_list` starts with the inputs of the TV, followed by the built-in apps

### Requirement: The helper is started again with a limit

When the helper ends while ADB stays connected, the driver SHALL clear what ADB told about playback,
and start the helper again after at least 5 seconds, at most three times in a row. After that it SHALL
wait for the next ADB connection.

#### Scenario: Ended once

- **GIVEN** the helper on the TV is ended by Android
- **WHEN** 10 seconds have passed
- **THEN** the media player shows what the app in front plays again

#### Scenario: Ended while an image was asked for

- **GIVEN** the helper on the TV ends while the driver asks it for the artwork of what plays
- **WHEN** 10 seconds have passed
- **THEN** the helper runs again and the media player shows what plays with its artwork

#### Scenario: Ends again and again

- **WHEN** the helper ends four times in a row soon after its start
- **THEN** it is not started again on this connection and the log says so

### Requirement: A helper whose start ends the connection is left out

When three ADB connections in a row end while the helper is being started, the driver SHALL no longer
start it and SHALL read the inputs without it, until ADB is set up again or the driver starts again. A
connection the driver closes SHALL NOT count. When a connection without the helper ends before the
inputs are read, the driver SHALL start the helper again on the next one.

#### Scenario: The start of the helper ends the connection

- **GIVEN** a TV that ends the ADB connection each time the helper is started
- **WHEN** ADB is connected for the fourth time
- **THEN** the helper is not started, `source_list` holds the inputs of the TV, and the log says so
