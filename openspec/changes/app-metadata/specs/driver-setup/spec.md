# Spec Delta

## ADDED Requirements

### Requirement: The option for app names and icons says what it sends

Where the setup offers the option "app names and icons from the internet", it SHALL show next to
it, in the language of the setup, that with the option the driver sends the package name of each
app that comes to the foreground on the TV to Google, and loads the app's icon from Google.

#### Scenario: Options of an advanced setup

- **GIVEN** a Remote set to German
- **WHEN** the user configures a TV in the advanced setup
- **THEN** a German text next to the option says that the package names of the apps used are sent to Google
