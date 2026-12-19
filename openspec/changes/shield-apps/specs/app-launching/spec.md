# Spec Delta

## MODIFIED Requirements

### Requirement: The entity offers a list of apps as sources

The media-player entity SHALL report as `source_list` the names of the apps the driver knows a
link for, in the order of the table of built-in apps. The list SHALL be the same for every TV and
SHALL NOT depend on which apps are installed. The one exception is an NVIDIA SHIELD paired for its
installed apps, whose source list is defined by the `shield-apps` capability.

#### Scenario: Source list

- **GIVEN** a connected TV
- **WHEN** the Remote reads the entity
- **THEN** `source_list` starts with `YouTube`, `Prime Video`, `Plex`, `Netflix`

#### Scenario: App not installed

- **GIVEN** a TV without the Plex app
- **WHEN** the Remote reads the entity
- **THEN** `source_list` still holds `Plex`

#### Scenario: A SHIELD paired for its apps

- **GIVEN** a SHIELD paired for its installed apps whose list the driver has read
- **WHEN** the Remote reads the entity
- **THEN** `source_list` holds the SHIELD's apps as `shield-apps` defines

### Requirement: A selected source is resolved in a fixed order

For `select_source` the driver SHALL first look the source up in a SHIELD's list of apps, where
`shield-apps` defines one. Otherwise it SHALL compare the source with the names of the built-in
apps and, on a match, ask the TV to open the link of that app. Otherwise it SHALL compare the
source with the names of the TV inputs and, on a match, send the key of that input. Otherwise it
SHALL ask the TV to open the source as it was given. Names SHALL match regardless of case.

#### Scenario: Built-in app

- **WHEN** the Remote selects the source `Disney+`
- **THEN** the TV is asked to open `https://www.disneyplus.com`

#### Scenario: Input

- **WHEN** the Remote selects the source `HDMI 2`
- **THEN** one short press of `KEYCODE_TV_INPUT_HDMI_2` is sent

#### Scenario: Different case

- **WHEN** the Remote selects the source `netflix`
- **THEN** the TV is asked to open `netflix://`

#### Scenario: A button stored with an earlier name

- **GIVEN** a button that selects the source `Youtube`, stored with the Python driver
- **WHEN** the user presses it
- **THEN** the TV is asked to open `https://www.youtube.com`

#### Scenario: An app of a SHIELD

- **GIVEN** a SHIELD whose list names `org.xbmc.kodi` `Kodi`, with its service connected
- **WHEN** the Remote selects the source `kodi`
- **THEN** the SHIELD is asked to start `org.xbmc.kodi`

#### Scenario: An app of a SHIELD while its service is down

- **GIVEN** a SHIELD whose list names `org.xbmc.kodi` `Kodi`, its service not connected and the option for the Play Store on
- **WHEN** the Remote selects the source `Kodi`
- **THEN** the TV is asked to open `market://launch?id=org.xbmc.kodi`, as `shield-apps` defines

#### Scenario: A built-in app the SHIELD does not have

- **GIVEN** a SHIELD paired for its apps without the HBO Max app
- **WHEN** the Remote selects the source `HBO Max`, stored on a button before the pairing
- **THEN** the TV is asked to open `https://play.hbomax.com`

### Requirement: The result of a selection tells whether it was sent

The driver SHALL answer `select_source` with "ok" when the request was handed to the connection
to the TV, and as the `command-mapping` capability defines for any command when there is no
usable connection or the TV no longer accepts the pairing. "ok" SHALL NOT mean that the app
started: the TV does not confirm it. An app started through a SHIELD's service is the exception:
its result is the SHIELD's, as `shield-apps` defines.

#### Scenario: Unknown link

- **GIVEN** the driver is connected to the TV
- **WHEN** the Remote selects the source `nosuchapp://`
- **THEN** the result is "ok" and the foreground app does not change

#### Scenario: Not connected

- **GIVEN** the driver is not connected to the TV
- **WHEN** the Remote selects the source `Netflix`
- **THEN** the result is "service unavailable"

#### Scenario: Started by the SHIELD

- **GIVEN** a SHIELD paired for its apps with its service connected
- **WHEN** the Remote selects the source `Netflix` and the SHIELD reports that it started the app
- **THEN** the result is "ok"

### Requirement: The foreground app is named in a fixed order

The driver SHALL name the foreground app by the first that applies: on a SHIELD with a list of
installed apps, the name of the app in its source list (`shield-apps`); the name the table of
known package identifiers holds for its identifier; the name of the first entry of the table of
name parts that is contained in its identifier; the name found on the internet, as the
`app-metadata` capability defines; the package identifier itself.

#### Scenario: Known identifier

- **WHEN** the TV reports `com.netflix.ninja` as the foreground app
- **THEN** the source is `Netflix`

#### Scenario: Name part

- **WHEN** the TV reports `com.plexapp.android` as the foreground app
- **THEN** the source is `Plex`

#### Scenario: Unknown app

- **GIVEN** a TV without the option for app names from the internet
- **WHEN** the TV reports `com.example.unknown` as the foreground app
- **THEN** the source is `com.example.unknown`

#### Scenario: An app of a SHIELD's list

- **GIVEN** a SHIELD whose list names `com.example.unknown` `Example`
- **WHEN** the TV reports `com.example.unknown` as the foreground app
- **THEN** the source is `Example`
