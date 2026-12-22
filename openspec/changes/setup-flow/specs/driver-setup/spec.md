# Spec Delta

## MODIFIED Requirements

### Requirement: The introduction offers an advanced setup

The introduction SHALL let the user choose the advanced setup. Only the advanced setup SHALL offer
entering the address of a TV, the options of a TV, configuring a TV, backing up and restoring the
configured TVs, and changing the log level. Without that choice the setup SHALL show none of them.

#### Scenario: Normal setup

- **WHEN** the user starts a setup without choosing the advanced setup
- **THEN** no page of the setup asks for an address or shows an option of the TV

#### Scenario: Advanced setup

- **WHEN** the user chooses the advanced setup and adds a TV
- **THEN** the user can enter the address of the TV instead of searching, and the options are offered for it

#### Scenario: A first setup in the advanced setup

- **GIVEN** no configured TV
- **WHEN** the user starts the setup with the advanced setup chosen
- **THEN** the user can choose to search the network, to enter an address, or to restore a backup

### Requirement: A reconfiguration offers the available actions

A reconfiguration SHALL offer at least: add a TV; remove a TV; pair a TV again; reset the
configuration; and configure a TV, in every setup. Every action but add SHALL only be offered
with at least one configured TV. Configure SHALL be preselected when offered, add otherwise. An action for one TV
SHALL apply to the TV the user chooses; with a single configured TV it SHALL apply to that TV,
and only a removal SHALL still be confirmed by choosing it.

#### Scenario: Devices exist

- **GIVEN** two configured TVs
- **WHEN** the user opens the setup of the configured integration in the advanced setup
- **THEN** configure, add, remove, pair again and reset are offered, and back up, restore and change the log level, with "configure" preselected
- **AND** after choosing "configure" the user chooses one of the two TVs

#### Scenario: Devices exist, normal setup

- **GIVEN** two configured TVs
- **WHEN** the user opens the setup of the configured integration without the advanced setup
- **THEN** configure, add, remove, pair again and reset are offered, with "configure" preselected
- **AND** neither back up, restore nor the log level is offered

#### Scenario: No devices

- **GIVEN** no configured TV
- **WHEN** the user opens the setup of the configured integration
- **THEN** "add" is offered and preselected, and none of the actions for a configured TV

### Requirement: The setup is shown in the language of the Remote

Every text the setup shows — titles, labels, options, hints and error texts — SHALL be shown in
the language of the user interface, in every language the SDK's standard setup offers, as the
`driver-runtime` capability defines for every text of the driver. The setup SHALL NOT hold a text
of its own outside the text catalogs.

#### Scenario: Any language of the Remote

- **GIVEN** the Remote is set to Polish
- **WHEN** a user configures a TV
- **THEN** the titles, labels, options, hints and error texts of the driver and the pages of the setup are shown in Polish

#### Scenario: A language added later

- **GIVEN** a catalog for a further language was added to the driver
- **WHEN** a user whose Remote is set to that language runs the setup
- **THEN** every page of the setup is shown in that language

#### Scenario: A language without a translation

- **GIVEN** the Remote and the SDK offer a language added after the release of the driver
- **WHEN** a user with that language runs the setup
- **THEN** the driver's texts are shown in English until the next release of the driver

## ADDED Requirements

### Requirement: The configured TVs can be backed up

In the advanced setup with at least one configured TV, the user SHALL be able to show a backup:
the configured TVs with their options and pairings as one text to copy. The page SHALL warn that
the text holds the pairing keys and is to be kept private. Showing the backup SHALL change
nothing.

#### Scenario: Backup of two TVs

- **GIVEN** two configured and paired TVs
- **WHEN** the user chooses to back up the configuration
- **THEN** a text is shown that holds both TVs with their options and pairings, with the warning
- **AND** the TVs stay configured and connected as before

### Requirement: A backup can be restored

In the advanced setup, in a first setup and in a reconfiguration, the user SHALL be able to paste
a backup. Its TVs SHALL replace all configured TVs, with their identifiers, options and pairings,
and SHALL connect without pairing. A TV of the backup without a pairing SHALL be configured and
marked as not paired. Values this version does not know SHALL be kept.

#### Scenario: Restore on a new Remote

- **GIVEN** a backup of two paired TVs, taken on another Remote
- **WHEN** the user restores it in a first setup
- **THEN** both TVs are configured with their identifiers and options, and connect without pairing

#### Scenario: Restore replaces the configuration

- **GIVEN** three configured TVs and a backup of one of them
- **WHEN** the user restores the backup
- **THEN** only that TV is configured afterwards, and the entities of the other two are no longer available from the driver

### Requirement: A backup that cannot be used is refused

A text that is not a backup of this driver, a backup that lists a TV twice or without an
identifier, and a backup with a pairing that cannot be read SHALL be refused on the same page with
a message, and nothing SHALL change. The message SHALL name the TV where there is one, and SHALL
NOT quote a value of the backup.

#### Scenario: A damaged pairing

- **GIVEN** a backup in which the pairing key of the TV `Living room` was cut short
- **WHEN** the user restores it
- **THEN** the restore page is shown again with a message that names `Living room` and its identifier
- **AND** the configured TVs are unchanged

#### Scenario: Not a backup

- **WHEN** the user pastes a text that is not a list of TVs
- **THEN** the restore page is shown again with a message, and the configured TVs are unchanged

### Requirement: A TV that needs the user is marked where a TV is chosen

Where the user chooses a configured TV, a TV that rejected its pairing SHALL be shown as
`! <name> (<identifier>): <reason>` with a reason that says to pair it again, and a TV without a
pairing with a reason that says it is not paired, in the language of the Remote. "Pair again"
SHALL preselect the first marked TV.

#### Scenario: The pairing was removed on the TV

- **GIVEN** two configured TVs, `Bedroom` marked as needing pairing
- **WHEN** the user chooses "pair again"
- **THEN** `Bedroom` is listed with the mark and the reason, and is preselected
- **AND** the other TV is listed with its name and identifier only

#### Scenario: Imported without a pairing

- **GIVEN** a TV imported from the Python driver whose pairing files could not be read
- **WHEN** the user chooses a TV to remove
- **THEN** that TV is listed with the mark and the reason that it is not paired

### Requirement: Pairing again finds a TV at a new address

When a TV that is paired again does not answer at its stored address, the setup SHALL search the
network for the TV with the same identifier and pair it at the address found, and SHALL store
that address. When the TV is not found, the setup SHALL end with "timeout".

#### Scenario: New address after a router change

- **GIVEN** a configured TV marked as needing pairing, which got another address since
- **WHEN** the user chooses to pair it again
- **THEN** the TV shows the pairing code, and after the code the TV is configured at its new address
