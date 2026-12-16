# app-metadata Specification

## Purpose

The driver knows the names of a few dozen apps; every other app would show on the Remote as a
package identifier and without an icon. With the option "app names and icons from the internet"
the driver looks an app up in the Google Play store. This capability defines what is looked up,
what is kept, and that nothing leaves the network of the user unless the option is enabled.

## Requirements

### Requirement: Nothing is looked up unless the option is enabled

The driver SHALL contact the internet for app names and icons only for TVs with the option "app
names and icons from the internet" enabled. The option is off unless the user enables it.

#### Scenario: Option disabled

- **GIVEN** a TV without the option
- **WHEN** an unknown app comes to the foreground
- **THEN** no request leaves the driver and the source is the package identifier

### Requirement: Name and icon are looked up by package identifier

With the option enabled, the driver SHALL look up the app in the foreground in the Google Play
store by its package identifier and take its title as the name and its icon. Home screen and
screensaver SHALL NOT be looked up. Where the name is used is defined by the `app-launching`
capability: names the driver knows come first.

#### Scenario: Unknown app

- **GIVEN** a TV with the option
- **WHEN** an app comes to the foreground that the driver has no name for
- **THEN** the source is the title of the app in the Google Play store

#### Scenario: Known app

- **GIVEN** a TV with the option
- **WHEN** Netflix comes to the foreground
- **THEN** the source is `Netflix`, the name the driver knows, and the icon is the one from the store

### Requirement: The icon of the app is shown while there is no artwork

With the option enabled, `media_image_url` SHALL be the icon of the app in the foreground while
there is no image of the played media. The icon SHALL be served to the Remote by the driver, in
the form and size the SDK chooses for artwork, so that the Remote does not need access to the
internet. Without an icon the image SHALL be the Android TV image of the driver.

#### Scenario: App with an icon

- **GIVEN** a TV with the option and no media information
- **WHEN** an app comes to the foreground whose icon was found
- **THEN** `media_image_url` shows the icon, served by the driver

#### Scenario: App not in the store

- **GIVEN** a TV with the option
- **WHEN** an app comes to the foreground that the store does not know
- **THEN** the source is the package identifier and the image is the Android TV image of the driver

### Requirement: What was found is kept

The driver SHALL keep the name and the icon of an app it found in its data directory and SHALL
use them from then on without a request, also after a restart. The kept icons SHALL stay within
the size limit of the SDK's artwork cache. What is kept SHALL NOT be part of the configuration and
MAY be deleted at any time; the driver then looks the apps up again.

#### Scenario: Second time

- **GIVEN** an app was looked up before
- **WHEN** it comes to the foreground again, with the internet unreachable
- **THEN** its name and icon are shown

#### Scenario: Kept data deleted

- **GIVEN** the kept names and icons were deleted
- **WHEN** the driver starts
- **THEN** it starts without an error and looks apps up as they come to the foreground

### Requirement: A failed lookup has no other effect

A lookup that fails, for whatever reason, SHALL leave the app with the name the `app-launching`
capability gives it and without an icon. It SHALL NOT delay the report of the foreground app by
more than 10 seconds, SHALL NOT affect the connection to the TV, and SHALL be limited in how often
it is repeated for the same app.

#### Scenario: No internet

- **GIVEN** a TV with the option and no access to the internet
- **WHEN** an unknown app comes to the foreground
- **THEN** the source is the package identifier and commands keep working

#### Scenario: App not in the store, opened often

- **GIVEN** an app that the store does not know
- **WHEN** the user switches to it ten times in a minute
- **THEN** the store is not asked ten times

### Requirement: The Android TV image comes with the driver

The driver SHALL bring an image that stands for Android TV, built into it, and SHALL serve it to
the Remote as it serves an icon wherever these specs name "the Android TV image of the driver".

#### Scenario: Home screen

- **WHEN** the home screen comes to the foreground
- **THEN** `media_image_url` shows the Android TV image, served by the driver

### Requirement: Image data is not written to the log

The driver SHALL NOT write image data to the log. Where an attribute that holds image data is
logged, the data SHALL be replaced by a placeholder.

#### Scenario: Debug log

- **GIVEN** the log level is debug
- **WHEN** an update with an image as image data is sent to the Remote
- **THEN** the log line shows `data:***` in place of the image
