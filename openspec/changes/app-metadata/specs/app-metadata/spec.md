# Spec Delta

## MODIFIED Requirements

### Requirement: What was found is kept

The driver SHALL keep the name and the icon of an app it found in its data directory and SHALL
use them from then on without looking the app up again, also after a restart. An icon that the
artwork cache dropped SHALL be loaded again from where it was found. The kept icons SHALL stay
within the size limit of the SDK's artwork cache. What is kept SHALL NOT be part of the
configuration and MAY be deleted at any time; the driver then looks the apps up again.

#### Scenario: Second time

- **GIVEN** an app was looked up before
- **WHEN** it comes to the foreground again, with the internet unreachable
- **THEN** its name and icon are shown

#### Scenario: Kept data deleted

- **GIVEN** the kept names and icons were deleted
- **WHEN** the driver starts
- **THEN** it starts without an error and looks apps up as they come to the foreground

#### Scenario: Icon dropped from the cache

- **GIVEN** an app whose name was kept and whose icon the full artwork cache dropped
- **WHEN** the app comes to the foreground
- **THEN** the icon is loaded again from Google's image server and the store's page is not asked

#### Scenario: Upgrade from the Python driver

- **GIVEN** an installation of the Python driver that kept names and icons of apps it found
- **WHEN** the driver is upgraded and one of these apps comes to the foreground
- **THEN** the app is looked up again and the files the Python driver kept are left unchanged

### Requirement: A failed lookup has no other effect

A lookup that fails, for whatever reason, SHALL leave the app with the name the `app-launching`
capability gives it and without an icon. It SHALL NOT affect the connection to the TV or the
report of the foreground app, and SHALL be limited in how often it is repeated for the same app.

#### Scenario: No internet

- **GIVEN** a TV with the option and no access to the internet
- **WHEN** an unknown app comes to the foreground
- **THEN** the source is the package identifier and commands keep working

#### Scenario: App not in the store, opened often

- **GIVEN** an app that the store does not know
- **WHEN** the user switches to it ten times in a minute
- **THEN** the store is not asked ten times

#### Scenario: A page the driver does not understand

- **GIVEN** the store changed its page so that it no longer holds the name and icon where the driver reads them
- **WHEN** an unknown app comes to the foreground
- **THEN** the source is the package identifier and the log has a warning that the store's page was not understood

## ADDED Requirements

### Requirement: The foreground app is reported without waiting for a lookup

The driver SHALL report a new foreground app at once, with the name and image it has for it at
that moment. A name or icon that a lookup finds later SHALL be reported when the lookup ends, as
long as that app is still in the foreground.

#### Scenario: Unknown app, first time

- **GIVEN** a TV with the option
- **WHEN** an app the driver has no name for comes to the foreground for the first time
- **THEN** the source is the package identifier at once
- **AND** it becomes the title of the app in the store when the lookup ends

#### Scenario: Another app before the lookup ends

- **GIVEN** a lookup for an app runs
- **WHEN** the user switches to another app before it ends
- **THEN** the name and icon found are not shown for the other app

### Requirement: A failed lookup waits before it is repeated

When the store does not know an app, the driver SHALL NOT ask for that app again for 7 days, also
after a restart. After any other failure it SHALL NOT ask for that app again for 15 minutes. At
most one lookup SHALL run at a time for all TVs together.

#### Scenario: App not in the store

- **GIVEN** the store answered that it does not know an app
- **WHEN** the app comes to the foreground again a day later, after a restart of the driver
- **THEN** the store is not asked

#### Scenario: Store unreachable for a moment

- **GIVEN** a lookup of an app failed because the store did not answer
- **WHEN** the app comes to the foreground again 20 minutes later
- **THEN** the store is asked again

### Requirement: Only package names are looked up

The driver SHALL look up only identifiers that are Android package names: at most 255 characters,
two or more parts separated by dots, each part starting with a letter and holding only letters,
digits and underscores. Any other identifier SHALL be treated as an app the store does not know,
without a request.

#### Scenario: Identifier with other characters

- **GIVEN** a TV with the option
- **WHEN** the TV reports the foreground app `com.example.app/.Main`
- **THEN** no request leaves the driver and the source is `com.example.app/.Main`
