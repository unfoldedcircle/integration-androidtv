# Spec Delta

## MODIFIED Requirements

### Requirement: The driver only contacts what the user configured

The driver SHALL open network connections only to the TVs the user configured or is setting up,
to those TVs over Google Cast when that option is enabled, and to the Google Play store and
Google's image server for app icons when the option for app names and icons is enabled for a TV.
Discovery uses multicast DNS on the local network. It SHALL NOT send usage data anywhere.

#### Scenario: All options off

- **GIVEN** one configured TV with all options disabled
- **WHEN** the driver runs for a day
- **THEN** it opened connections to that TV only

#### Scenario: App names and icons

- **GIVEN** one configured TV with only the option for app names and icons enabled
- **WHEN** an app the driver has not looked up comes to the foreground
- **THEN** it opens connections to that TV, to `play.google.com` and to `play-lh.googleusercontent.com` only, over https
