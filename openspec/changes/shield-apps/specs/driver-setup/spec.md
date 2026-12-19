# Spec Delta

## MODIFIED Requirements

### Requirement: Options are off unless the user enables them

For a new TV every option that can be switched on or off SHALL be off, except the option for the
Play Store of a SHIELD's apps, which SHALL be on. The volume step SHALL be 10. The volume step
SHALL be a whole number from 1 to 50. A value outside that range SHALL be refused on the same
page with a message, and nothing SHALL be stored.

#### Scenario: Defaults

- **WHEN** a user adds a TV without touching the options
- **THEN** the TV is stored with Google Cast, Google Cast volume, internet metadata and voice disabled and a volume step of 10

#### Scenario: Volume step out of range

- **WHEN** the user enters a volume step of 70
- **THEN** the page is shown again with a message, and nothing is stored

#### Scenario: A SHIELD with its apps

- **WHEN** a user adds a SHIELD with its installed apps without touching the options
- **THEN** the option for the Play Store of its apps is on

## ADDED Requirements

### Requirement: A SHIELD with apps has the option for the Play Store

The settings page of a TV paired for its SHIELD apps SHALL offer an option to open an app through
the Play Store when the SHIELD's service is not connected and the app has no link, on by default,
with a note that the Play Store may show the app's page first. It SHALL NOT be shown for others.

#### Scenario: Turned off

- **GIVEN** the advanced setup configures a SHIELD paired for its apps
- **WHEN** the user turns the option for the Play Store off
- **THEN** a launch that would need the Play Store is answered "service unavailable"

### Requirement: A SHIELD is paired for its installed apps in the setup

After a TV is paired and reports the manufacturer NVIDIA, the setup SHALL connect to the SHIELD's
own service at the TV's address and, when it offers the installed apps, pair it as well with the
code the SHIELD shows (`device-pairing`), then read its list of apps. This SHALL be the default;
the TV SHALL be stored with both pairings.

#### Scenario: New SHIELD

- **GIVEN** a new setup that paired a SHIELD
- **WHEN** the SHIELD's service answers and offers the installed apps
- **THEN** the setup asks for the code the SHIELD shows next
- **AND** after the code the TV is stored with its installed apps as its source list

#### Scenario: Another TV

- **WHEN** the paired TV reports another manufacturer than NVIDIA
- **THEN** the setup does not connect to port 8987 and continues as before

### Requirement: The advanced setup can leave a SHIELD's apps out

In the advanced setup, before it asks the SHIELD for a code, the setup SHALL show a page that
says what the installed apps give and that a second code follows, with a checkbox to use them,
checked. Without the checkbox the TV SHALL be stored without the SHIELD's apps.

#### Scenario: Left out

- **GIVEN** the advanced setup of a SHIELD
- **WHEN** the user clears the checkbox for the installed apps
- **THEN** no second code is asked for and the TV has the built-in apps as its source list

### Requirement: A failed SHIELD pairing does not lose the TV

When the SHIELD's service does not answer, does not offer the apps, refuses the pairing, or five
codes did not pair it, the setup SHALL show a page with the reason and the choice to
continue without the installed apps. Continuing SHALL store the TV with its Android TV pairing;
declining SHALL end the setup and store nothing.

#### Scenario: Service not reachable

- **GIVEN** a setup that paired a SHIELD whose service does not answer
- **WHEN** the user continues on the page that says so
- **THEN** the TV is stored with the built-in apps as its source list

### Requirement: A configured SHIELD can be paired for its apps

While at least one configured TV is a SHIELD, a reconfiguration SHALL offer, also outside the
advanced setup, an action to pair the installed apps of a configured SHIELD without pairing the
Android TV Remote service again. The action SHALL offer only the configured TVs that are SHIELDs.
For a SHIELD that does not offer its apps it SHALL end with a message that says so. It SHALL
replace an earlier pairing and read the list of apps.

#### Scenario: A SHIELD set up before this version

- **GIVEN** a SHIELD configured without its apps
- **WHEN** the user chooses the action for it and enters the code the SHIELD shows
- **THEN** the TV keeps its pairing and entities and has its installed apps as its source list

#### Scenario: Another TV next to a SHIELD

- **GIVEN** two SHIELDs and a TV of another manufacturer are configured
- **WHEN** the user chooses the action
- **THEN** the TVs offered for it are the two SHIELDs

#### Scenario: One SHIELD next to another TV

- **GIVEN** one SHIELD and a TV of another manufacturer are configured
- **WHEN** the user chooses the action
- **THEN** the pairing of the SHIELD's apps begins without a choice of the TV

#### Scenario: A SHIELD without the apps service

- **GIVEN** a configured SHIELD whose remote service does not offer its apps
- **WHEN** the user chooses the action for it
- **THEN** the setup ends with a message that the TV is not a SHIELD with installed apps

#### Scenario: No SHIELD configured

- **GIVEN** no configured TV is a SHIELD
- **WHEN** the user opens the reconfiguration menu
- **THEN** the action to pair the apps of a SHIELD is not offered

### Requirement: A SHIELD's apps can be turned off

The settings page of a TV paired for its SHIELD apps SHALL show a checkbox for them, checked.
Clearing it SHALL remove the SHIELD pairing as `device-configuration` defines and give the TV
the built-in apps as its source list. The checkbox SHALL NOT be shown for other TVs.

#### Scenario: Turned off

- **GIVEN** the advanced setup configures a SHIELD paired for its apps
- **WHEN** the user clears the checkbox for the installed apps
- **THEN** the source list becomes the list of the built-in apps

### Requirement: A SHIELD that forgot the apps pairing is marked

When the SHIELD no longer accepts the pairing of its apps, the device page of every action SHALL
mark the TV with a reason that names the installed apps, unless the TV is marked for its Android
TV pairing. The mark SHALL go with a new pairing of the apps.

#### Scenario: SHIELD reset

- **GIVEN** a SHIELD paired for its apps that was reset to factory settings
- **WHEN** the user opens the device page of the action to pair the apps of a SHIELD
- **THEN** the TV is marked with the reason and preselected
