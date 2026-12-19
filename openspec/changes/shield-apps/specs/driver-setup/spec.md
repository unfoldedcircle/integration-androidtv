# Spec Delta

## ADDED Requirements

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

A reconfiguration SHALL offer an action to pair the installed apps of a configured TV, without
pairing the Android TV Remote service again. For a TV that is not a SHIELD offering its apps it
SHALL end with a message that says so. For a SHIELD paired before it SHALL replace that pairing,
and it SHALL read the list of apps.

#### Scenario: A SHIELD set up before this version

- **GIVEN** a SHIELD configured without its apps
- **WHEN** the user chooses the action for it and enters the code the SHIELD shows
- **THEN** the TV keeps its pairing and entities and has its installed apps as its source list

#### Scenario: Not a SHIELD

- **WHEN** the user chooses the action for a TV of another manufacturer
- **THEN** the setup ends with a message that the TV is not a SHIELD with installed apps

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
