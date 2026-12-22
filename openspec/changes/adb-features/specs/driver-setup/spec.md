# Spec Delta

## ADDED Requirements

### Requirement: ADB is set up in the advanced setup

The menu of the advanced setup SHALL offer an action to set up ADB for a configured TV. It SHALL
offer the TVs with Android 11 or newer and those whose version is not known. It SHALL NOT be offered
outside the advanced setup, and adding a TV SHALL NOT set up ADB.

#### Scenario: Offered

- **GIVEN** a configured TV with Android 14
- **WHEN** the user opens the menu of the advanced setup
- **THEN** the action to set up ADB is offered

#### Scenario: Normal setup

- **WHEN** the user opens the menu without the advanced setup
- **THEN** the action to set up ADB is not offered

#### Scenario: Old Android version

- **GIVEN** a configured TV with Android 9 and one with Android 12
- **WHEN** the user chooses the action
- **THEN** only the TV with Android 12 can be chosen

### Requirement: The setup says what ADB means before it connects

Before the driver connects to the ADB of a TV, the setup SHALL show that every device allowed once
can control the TV completely, that the connection is not encrypted, that whoever has the driver's
key, also from a backup, can do the same, and that commands of the Remote can run any shell command
on the TV. The page SHALL ask for the port, from 1 to 65535, with 5555 or the stored port as its
value.

#### Scenario: Another port

- **GIVEN** a TV whose ADB listens on port 42481
- **WHEN** the user enters 42481
- **THEN** the driver connects to that port, now and later

#### Scenario: Port out of range

- **WHEN** the user enters 70000
- **THEN** the page is shown again with a message and nothing is stored

### Requirement: The user allows the key on the TV

When the TV does not know the key, the setup SHALL ask the user to tick "Always allow from this
computer" and allow the connection on the TV, and wait 120 seconds for it. When the TV already knows
the key, the setup SHALL NOT ask. After three dialogs without success it SHALL end without a change.

#### Scenario: Allowed

- **WHEN** the user ticks "Always allow" and allows the connection on the TV
- **THEN** the TV is stored with ADB

#### Scenario: Port changed only

- **GIVEN** a TV with ADB that knows the key
- **WHEN** the user runs the action again with another port
- **THEN** no dialog shows on the TV and the new port is stored

#### Scenario: No answer

- **WHEN** nobody answers the dialog for 120 seconds
- **THEN** the setup asks the user to close the dialog on the TV, and offers the key again only when the user asks for it

### Requirement: The setup checks that the TV keeps the key

After the user allowed the connection, the setup SHALL connect once more without a dialog. When the
TV does not know the key then, the setup SHALL say that "Always allow from this computer" was not
ticked and ask again, and SHALL NOT store ADB for the TV.

#### Scenario: Always allow not ticked

- **WHEN** the user allows the connection without the tick
- **THEN** the setup says so and the dialog is offered again

### Requirement: A failed ADB setup says why and changes nothing

The setup SHALL tell these failures apart: nothing answers at the port, with the notes that network
debugging has to be on and that a TV can take several minutes after a restart; the TV offers only
wireless debugging with a pairing code, which is not supported; the dialog was not confirmed. The TV
SHALL keep what was stored for it.

#### Scenario: Debugging off

- **GIVEN** a TV without network debugging
- **WHEN** the user runs the action
- **THEN** the page is shown again with the message that nothing answers at the port

#### Scenario: Wireless debugging only

- **WHEN** the port the user entered asks for an encrypted connection
- **THEN** the message says that this kind of debugging is not supported

### Requirement: ADB can be turned off

The options page of a TV with ADB SHALL show a checkbox for ADB, checked. Clearing it SHALL remove
ADB from the TV as `device-configuration` defines. The checkbox SHALL NOT be shown for other TVs.

#### Scenario: Turned off

- **GIVEN** the advanced setup configures a TV with ADB
- **WHEN** the user clears the checkbox
- **THEN** the source list is that of a TV without ADB

### Requirement: A TV that does not know the ADB key is marked

When a TV does not accept the ADB key any more, the device page SHALL mark the TV with a reason that
names ADB, unless it is marked for another pairing. The device page of a TV with ADB SHALL show
whether ADB is set up or not authorised. The mark SHALL go when ADB is set up again.

#### Scenario: Key expired

- **GIVEN** a TV with ADB that forgot the key after a long holiday
- **WHEN** the user opens the device page of the action to set up ADB
- **THEN** the TV is marked with the reason and preselected
