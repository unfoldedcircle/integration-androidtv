# Spec Delta

## Purpose

The installed apps of an NVIDIA SHIELD in the driver: which apps form the source list of a SHIELD
paired for its apps, under which names, how the list stays up to date, how an app is started and
what the answer says, and the banners of the apps as their image.

## ADDED Requirements

### Requirement: A SHIELD's source list holds its installed TV apps

For a SHIELD paired for its installed apps, the driver SHALL report as `source_list` the apps the
SHIELD lists that are enabled and have a TV launcher entry, by the name the SHIELD gives them,
sorted by name regardless of case. The built-in apps and the TV inputs SHALL NOT be added to it.
Until the driver has read the SHIELD's list once, the source list SHALL be that of the built-in
apps.

#### Scenario: Installed apps

- **GIVEN** a SHIELD paired for its apps that lists `Netflix`, `Kodi` and `YouTube`, each enabled with a TV launcher entry
- **WHEN** the Remote reads the entity
- **THEN** `source_list` is `Kodi`, `Netflix`, `YouTube`

#### Scenario: An app without a TV launcher entry

- **GIVEN** a SHIELD that lists a disabled app and an app without a TV launcher entry
- **WHEN** the Remote reads the entity
- **THEN** neither is in `source_list`

#### Scenario: Never read

- **GIVEN** a SHIELD paired for its apps whose list the driver has not read yet
- **WHEN** the Remote reads the entity
- **THEN** `source_list` is the list of the built-in apps

### Requirement: Each name of a SHIELD's source list is unique

When two apps of a SHIELD have the same name regardless of case, the driver SHALL name the one
whose package identifier sorts first by the plain name and every other one by the name followed
by a space and its package identifier in parentheses, so that the same list always gives the
same names.

#### Scenario: Two apps with one name

- **GIVEN** a SHIELD that lists `Kodi` for `org.xbmc.kodi` and `Kodi` for `org.xbmc.kodi.beta`
- **WHEN** the Remote reads the entity
- **THEN** `source_list` holds `Kodi` and `Kodi (org.xbmc.kodi.beta)`

### Requirement: A SHIELD's list is read at every connection of its service

The driver SHALL read the SHIELD's list of apps in the setup that pairs it and each time its
connection to the SHIELD's service is established, and SHALL report the source list that results
when it differs from the one reported. When the SHIELD does not answer the request within 10
seconds, the list SHALL stay as it was.

#### Scenario: An app installed while nobody used the TV

- **GIVEN** an app was installed on the SHIELD while no Remote used it
- **WHEN** a Remote uses the TV again and the SHIELD's service connects
- **THEN** the app is in `source_list` within a few seconds

#### Scenario: No answer

- **WHEN** the SHIELD does not answer the list request within 10 seconds
- **THEN** `source_list` is unchanged

### Requirement: A SHIELD's reports of apps change the list without flicker

While the SHIELD's service is connected, the driver SHALL apply the SHIELD's reports of
installed, updated and removed apps to the source list two seconds after the last report, and no
later than ten seconds after the first. An app reported as removed and then added again within
that time SHALL keep its place in the list and SHALL NOT be reported as removed.

#### Scenario: An app is installed

- **GIVEN** a Remote uses a SHIELD paired for its apps
- **WHEN** the SHIELD reports an installed TV app
- **THEN** the app is in `source_list` about two seconds later

#### Scenario: An update reported as removed, then installed

- **WHEN** the SHIELD reports `com.netflix.ninja` as removed and one second later as installed
- **THEN** `source_list` is reported once at most, and `Netflix` is in it all the time

### Requirement: A SHIELD's list is kept across restarts

The driver SHALL keep the last list of a SHIELD and the banners of its apps in its data
directory, and SHALL use them from its start on, before the SHIELD's service connects. What is
kept SHALL NOT be part of the configuration or of a backup, MAY be deleted at any time, and SHALL
be deleted with the SHIELD's pairing.

#### Scenario: Start without the SHIELD

- **GIVEN** a SHIELD paired for its apps whose list was read before a restart
- **WHEN** the driver starts and the SHIELD is off
- **THEN** `source_list` is the kept list

#### Scenario: Kept list deleted

- **WHEN** the kept files are deleted and the driver starts
- **THEN** the source list is that of the built-in apps until the SHIELD's list is read again

### Requirement: A selected source is looked up in a SHIELD's list first

For `select_source` on a SHIELD with a list of apps, the driver SHALL compare the source with the
names of the source list regardless of case, then with the package identifiers of the list, and
on a match start that app as the next requirements define. A source that matches neither SHALL be
resolved as on any other TV (`app-launching`).

#### Scenario: By package

- **WHEN** the Remote selects the source `org.xbmc.kodi` on a SHIELD that lists it
- **THEN** that app is started as an app of the SHIELD's list

#### Scenario: Not in the list

- **WHEN** the Remote selects the source `HDMI 1` on a SHIELD
- **THEN** one short press of `KEYCODE_TV_INPUT_HDMI_1` is sent, as on any TV

### Requirement: A SHIELD app is started by its package

When `select_source` names an app of a SHIELD's list while its service is connected, the driver
SHALL ask the SHIELD to start that package and SHALL answer with the SHIELD's result: "ok" when
it started the app, "not found" when it has no such app, and "timeout" when it did not answer
within 5 seconds. After "not found" the driver SHALL read the list again.

#### Scenario: Started

- **GIVEN** the SHIELD's service is connected
- **WHEN** the Remote selects the source `Netflix`
- **THEN** the SHIELD is asked to start `com.netflix.ninja`
- **AND** the result is "ok" when the SHIELD reports that it started

#### Scenario: Removed meanwhile

- **WHEN** the Remote selects an app that was removed from the SHIELD and the SHIELD answers that it has no such app
- **THEN** the result is "not found" and the list is read again

#### Scenario: From standby

- **GIVEN** the SHIELD is in standby and its service is connected
- **WHEN** the Remote selects the source `YouTube`
- **THEN** the SHIELD wakes and starts YouTube

### Requirement: Without the SHIELD's service an app opens by its link or the Play Store

When `select_source` names an app of a SHIELD's list while the SHIELD's service is not connected
and the Android TV Remote connection is, the driver SHALL open the link of the built-in app of
the same name if it has one that does not lead to an app store; otherwise, while the TV's option
for the Play Store is on, the app's Play Store link; otherwise answer "service unavailable".

#### Scenario: A built-in app

- **GIVEN** the SHIELD's service is not connected and the remote connection is
- **WHEN** the Remote selects the source `Netflix`
- **THEN** the TV is asked to open `netflix://`

#### Scenario: An app without a link

- **GIVEN** the SHIELD's service is not connected, the remote connection is, and the option for the Play Store is on
- **WHEN** the Remote selects the source `Kodi`, whose built-in entry is a store link
- **THEN** the TV is asked to open `market://launch?id=org.xbmc.kodi`, which may show the app's store page

#### Scenario: Play Store turned off

- **GIVEN** the SHIELD's service is not connected and the option for the Play Store is off
- **WHEN** the Remote selects the source `Kodi`
- **THEN** the result is "service unavailable" and nothing is sent

### Requirement: A sent launch has no fallback

When the SHIELD's service received a launch, the driver SHALL NOT open the app by a link or the
Play Store afterwards, whether the SHIELD answered that it started the app, that it has no such
app, or did not answer in time.

#### Scenario: No answer

- **WHEN** the SHIELD does not answer a launch within 5 seconds
- **THEN** the result is "timeout" and no link is opened

### Requirement: A SHIELD's banners are the image of its apps

For a SHIELD paired for its apps, `media_image_url` SHALL be the banner of the app in the
foreground while there is no image of the played media, before the icon of `app-metadata`. The
banner SHALL be served by the driver as the SDK serves artwork, without the internet and without
any option. Without a kept banner the order of `app-metadata` SHALL apply.

#### Scenario: App with a banner

- **GIVEN** a SHIELD whose banner of Netflix is kept, and no media information
- **WHEN** Netflix comes to the foreground
- **THEN** `media_image_url` shows the banner of Netflix, served by the driver

#### Scenario: Media image first

- **GIVEN** Google Cast reports an image of the played media
- **WHEN** the Remote reads the entity
- **THEN** `media_image_url` shows the media image, not the banner

### Requirement: Banners are loaded only from the SHIELD, once

The driver SHALL load a banner only over HTTP from the address of the SHIELD it is connected to,
right after the list or the report that names it, at most four at a time, each within 10 seconds
and at most 5 MiB, and SHALL load it again only for an app reported as installed or updated or
whose banner is not kept. A banner that fails SHALL leave the app without one.

#### Scenario: Banner at another host

- **WHEN** the SHIELD lists an app whose banner address names another host
- **THEN** the banner is not loaded and the app has no banner

#### Scenario: Updated app

- **WHEN** the SHIELD reports an app as updated
- **THEN** its banner is loaded again and replaces the kept one

### Requirement: The foreground app of a SHIELD is named by its list

For a SHIELD with a list of apps, the driver SHALL report as `source` of a foreground app that is
in the list its name in the source list, so that the Remote can mark it there.

#### Scenario: Kodi runs

- **GIVEN** a SHIELD whose list names `org.xbmc.kodi` `Kodi`
- **WHEN** the TV reports `org.xbmc.kodi` as the foreground app
- **THEN** `source` is `Kodi`
