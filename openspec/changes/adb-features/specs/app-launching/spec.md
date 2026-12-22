# Spec Delta

## MODIFIED Requirements

### Requirement: The entity offers a list of apps as sources

The media-player entity SHALL report as `source_list` the names of the apps the driver knows a
link for, in the order of the table of built-in apps. The list SHALL be the same for every TV and
SHALL NOT depend on which apps are installed. There are two exceptions: an NVIDIA SHIELD paired for
its installed apps, whose source list is defined by the `shield-apps` capability, and a TV with ADB,
whose source list is defined by the `adb-mode` capability.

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

#### Scenario: A TV with ADB

- **GIVEN** a TV with ADB whose lists the driver has read
- **WHEN** the Remote reads the entity
- **THEN** `source_list` holds the inputs and apps of the TV as `adb-mode` defines

### Requirement: A selected source is resolved in a fixed order

For `select_source` the driver SHALL look the source up in this order: a SHIELD's list of apps
(`shield-apps`); the lists of a TV with ADB (`adb-mode`); the names of the built-in apps, where it
SHALL ask the TV to open the link of the app; the names of the TV inputs, where it SHALL send the
key of the input. Otherwise it SHALL ask the TV to open the source as it was given. Names SHALL
match regardless of case.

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

#### Scenario: An app of a TV with ADB

- **GIVEN** a TV with ADB connected whose list holds `Kodi`
- **WHEN** the Remote selects the source `kodi`
- **THEN** the TV is asked over ADB to start Kodi

### Requirement: TV inputs can be selected by name

The driver SHALL send the key of a TV input when the input is selected as a source by one of
the names of the table below. The inputs SHALL NOT be part of `source_list`. A TV with ADB is the
exception: its inputs are part of `source_list` and are shown through ADB, as the `adb-mode`
capability defines.

#### Scenario: Every input

- **WHEN** the Remote selects a source by a name in the left column
- **THEN** one short press of the key in the right column is sent

| Name | Key |
|---|---|
| HDMI 1 to HDMI 4 | `KEYCODE_TV_INPUT_HDMI_1` to `KEYCODE_TV_INPUT_HDMI_4` |
| Toggle Antenna / Cable | `KEYCODE_TV_ANTENNA_CABLE` |
| Toggle Network | `KEYCODE_TV_NETWORK` |
| Satellite | `KEYCODE_TV_SATELLITE` |
| Analog TV | `KEYCODE_TV_TERRESTRIAL_ANALOG` |
| Digital TV | `KEYCODE_TV_TERRESTRIAL_DIGITAL` |
| Composite 1, Composite 2 | `KEYCODE_TV_INPUT_COMPOSITE_1`, `KEYCODE_TV_INPUT_COMPOSITE_2` |
| Component 1, Component 2 | `KEYCODE_TV_INPUT_COMPONENT_1`, `KEYCODE_TV_INPUT_COMPONENT_2` |
| VGA 1 | `KEYCODE_TV_INPUT_VGA_1` |

#### Scenario: Satellite

- **WHEN** the Remote selects the source `Satellite`
- **THEN** one short press of `KEYCODE_TV_SATELLITE` is sent

#### Scenario: A TV with ADB

- **GIVEN** a TV with ADB connected that has an input at the HDMI port 2
- **WHEN** the Remote selects the source `HDMI 2`
- **THEN** the TV is asked over ADB to show that input and no key is sent through the Android TV Remote connection

### Requirement: The result of a selection tells whether it was sent

The driver SHALL answer `select_source` with "ok" when the request was handed to the connection
to the TV, and as the `command-mapping` capability defines for any command when there is no
usable connection or the TV no longer accepts the pairing. "ok" SHALL NOT mean that the app
started: the TV does not confirm it. An app started through a SHIELD's service or through ADB is
the exception: its result is the TV's, as `shield-apps` and `adb-mode` define.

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

#### Scenario: Refused over ADB

- **GIVEN** a TV with ADB connected
- **WHEN** the Remote selects an app of its list and the TV does not start it
- **THEN** the result is "not found"

### Requirement: The foreground app is named in a fixed order

The driver SHALL name the foreground app by the first that applies: on a SHIELD with a list of
installed apps, the name of the app in its source list (`shield-apps`); on a TV with ADB, the name
of the app in its source list (`adb-mode`); the name the table of known package identifiers holds
for its identifier; the name of the first entry of the table of name parts that is contained in its
identifier; the name found on the internet (`app-metadata`); the package identifier itself.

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

#### Scenario: An app of a TV with ADB

- **GIVEN** a TV with ADB whose list names `com.example.unknown` `Example`
- **WHEN** the TV reports `com.example.unknown` as the foreground app
- **THEN** the source is `Example`
