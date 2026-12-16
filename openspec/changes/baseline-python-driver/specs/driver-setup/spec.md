# Spec Delta

## Purpose

The setup flow is how a user adds, changes and removes Android TVs on the Remote. This capability
defines what the user can do in it, which options a TV has, which of them only the advanced setup
offers, and which error ends a setup that cannot be completed. Pairing itself is defined by
`device-pairing`, finding TVs by `device-discovery`.

## ADDED Requirements

### Requirement: The setup starts by explaining what is needed

Before the setup starts, the Remote SHALL show a text of the driver that states which TVs are
supported, that the TV has to be switched on, that a code shown on the TV may have to be entered,
and what to do when pairing keeps failing, with a link to the support article. The text SHALL be
shown in the language of the Remote, as the `driver-runtime` capability defines for every text.

#### Scenario: Language of the Remote

- **WHEN** a user whose Remote is set to any of its languages opens the setup of the integration
- **THEN** the introduction is shown in that language, or in English if the driver has no translation for it

### Requirement: The introduction offers an advanced setup

The introduction SHALL let the user choose the advanced setup. Only the advanced setup SHALL offer
entering the address of a TV, the options of a TV, and configuring a TV. Without that choice the
setup SHALL show none of them.

#### Scenario: Normal setup

- **WHEN** the user starts a setup without choosing the advanced setup
- **THEN** no page of the setup asks for an address or shows an option of the TV

#### Scenario: Advanced setup

- **WHEN** the user chooses the advanced setup and adds a TV
- **THEN** the user can enter the address of the TV instead of searching, and the options are offered for it

### Requirement: A new setup searches for TVs and pairs the chosen one

A setup that is not a reconfiguration SHALL search the network, let the user choose one of the TVs
found and pair it. In the advanced setup the user SHALL be able to enter an address instead of
searching; the TV at that address is then paired without a choice.

#### Scenario: Search

- **WHEN** the user starts a new setup
- **THEN** the driver searches the network and offers the TVs it found

#### Scenario: Address in the advanced setup

- **WHEN** the user chooses the advanced setup and enters the address of a TV
- **THEN** the driver pairs the TV at that address

### Requirement: A search that finds no TV can be repeated

When a search finds no TV that can be offered, the setup SHALL say so, say how to make a TV
findable (switched on, in the same network), and search again when the user continues. It SHALL
NOT end the setup with an error for that reason, and SHALL NOT change the configured TVs.

#### Scenario: TV switched off

- **GIVEN** the only TV in the network is switched off
- **WHEN** the user starts a new setup
- **THEN** the setup says that no TV was found and how to make it findable
- **AND** after the user switched the TV on and continues, the TV is offered

### Requirement: A reconfiguration offers the available actions

A reconfiguration SHALL offer at least: add a TV; remove a TV; pair a TV again; reset the
configuration; and in the advanced setup configure a TV. Every action but add SHALL only be offered
with at least one configured TV. Configure SHALL be preselected when offered, add otherwise. An action for one TV
SHALL apply to the TV the user chooses; with a single configured TV it SHALL apply to that TV,
and only a removal SHALL still be confirmed by choosing it.

#### Scenario: Devices exist

- **GIVEN** two configured TVs
- **WHEN** the user opens the setup of the configured integration in the advanced setup
- **THEN** all five actions are offered, with "configure" preselected
- **AND** after choosing "configure" the user chooses one of the two TVs

#### Scenario: Devices exist, normal setup

- **GIVEN** two configured TVs
- **WHEN** the user opens the setup of the configured integration without the advanced setup
- **THEN** add, remove, pair again and reset are offered, with "add" preselected

#### Scenario: No devices

- **GIVEN** no configured TV
- **WHEN** the user opens the setup of the configured integration
- **THEN** "add" is offered and preselected, and none of the actions for a configured TV

### Requirement: Configured TVs are listed so that they can be told apart

Where the user chooses a configured TV, each TV SHALL be shown with its name and its identifier.

#### Scenario: Two TVs of the same model

- **GIVEN** two configured TVs of the same model, named `Living room` and `Bedroom`
- **WHEN** the user chooses the TV to configure
- **THEN** the two entries differ by name and identifier

### Requirement: A configured TV is not added twice

When a TV is added, a TV that is already configured SHALL NOT be offered. When only configured TVs
are found, at the address too, the setup SHALL say so as for a search that found nothing, naming
the configured TV. When the TV that is paired turns out to be a configured one, the setup SHALL
end with an error that names it. Neither SHALL change anything.

#### Scenario: One of two found TVs is configured

- **GIVEN** a search finds two TVs, one of them already configured
- **WHEN** the user adds a TV
- **THEN** only the other TV is offered

#### Scenario: The only TV is already configured

- **GIVEN** a search finds only a TV that is already configured
- **WHEN** the user adds a TV
- **THEN** the setup says that the TV found is configured already, and searches again when the user continues

#### Scenario: Address of a configured TV

- **GIVEN** the user chose the advanced setup
- **WHEN** the user enters the address of a TV that is already configured
- **THEN** the setup names the configured TV, and nothing is changed

### Requirement: A configured TV can be paired again

The action "pair again" SHALL pair the chosen TV again, as `device-pairing` defines, and keep its
identifier, its entities and its options. A TV that needs pairing SHALL be paired again this way,
not by adding it.

#### Scenario: After the paired remotes were reset on the TV

- **GIVEN** a configured TV that rejects the identity of the driver
- **WHEN** the user chooses "pair again", chooses that TV and enters the code shown on it
- **THEN** the TV is controllable again with the same entity and the same options

### Requirement: A TV has options in the advanced setup

After a TV is paired in the advanced setup, and when a configured TV is configured, the user SHALL
be able to set its options, each marked as a preview feature: media information by Google Cast;
volume control by Google Cast, with its volume step; app names and icons from the internet; and
voice. The volume step SHALL be shown as part of the volume control by Google Cast.

#### Scenario: Normal setup

- **WHEN** the user pairs a TV without the advanced setup
- **THEN** no option is offered, and the TV is stored with the defaults

#### Scenario: Options of an advanced setup

- **GIVEN** a TV configured with Google Cast enabled and a volume step of 5
- **WHEN** the user configures that TV in the advanced setup
- **THEN** the four options and the volume step are offered, with Google Cast enabled and the volume step 5

### Requirement: Options a setup does not show keep their value

An option that a setup does not show SHALL keep its stored value; for a new TV it SHALL have its
default.

#### Scenario: A TV with Google Cast is paired again

- **GIVEN** a TV configured with Google Cast enabled
- **WHEN** the user pairs it again without the advanced setup
- **THEN** Google Cast stays enabled

### Requirement: Options are off unless the user enables them

For a new TV every option that can be switched on or off SHALL be off, and the volume step SHALL
be 10. The volume step SHALL be a whole number from 1 to 50. A value outside that range SHALL be
refused on the same page with a message, and nothing SHALL be stored.

#### Scenario: Defaults

- **WHEN** a user adds a TV without touching the options
- **THEN** the TV is stored with Google Cast, Google Cast volume, internet metadata and voice disabled and a volume step of 10

#### Scenario: Volume step out of range

- **WHEN** the user enters a volume step of 70
- **THEN** the page is shown again with a message, and nothing is stored

### Requirement: Configuring a TV changes its options without pairing again

Configuring a TV SHALL store the changed options and complete the setup. It SHALL NOT pair again
and SHALL NOT change the identifier, name or address of the TV. The changed options SHALL take
effect without a restart of the driver.

#### Scenario: Google Cast is enabled later

- **GIVEN** a configured and connected TV without Google Cast
- **WHEN** the user configures it in the advanced setup and enables media information by Google Cast
- **THEN** the setup completes without a pairing code
- **AND** the media-player entity of the TV offers the Google Cast features afterwards

### Requirement: Removing a TV removes everything that belongs to it

Removing a TV SHALL delete its stored configuration and its identity, close its connection and
remove its entities from the driver. Other TVs SHALL NOT be affected. The setup then completes.

#### Scenario: One of two TVs is removed

- **GIVEN** two configured TVs
- **WHEN** the user removes one
- **THEN** its entities are no longer available from the driver
- **AND** the other TV stays connected and controllable

### Requirement: A new TV replaces the configuration only when it is paired

A new setup, and a reset in a reconfiguration, SHALL continue as adding a TV, and SHALL replace
every configured TV, with its identity and entities, by the new TV only when the new TV is paired
and its options are set. A setup that is aborted or fails before SHALL leave the configured TVs as
they were.

#### Scenario: Reset

- **GIVEN** two configured TVs
- **WHEN** the user chooses to reset the configuration and pairs a third TV
- **THEN** only the third TV is configured afterwards

#### Scenario: Aborted reset

- **GIVEN** two configured TVs
- **WHEN** the user chooses to reset the configuration and aborts before the pairing is complete
- **THEN** both TVs are still configured and connected

### Requirement: A completed setup makes the TV available

When a TV was added, the driver SHALL store it, offer its entities to the Remote, and complete the
setup. The connection to the TV is established as `connection-lifecycle` defines.

#### Scenario: After pairing

- **WHEN** the user entered the right pairing code
- **THEN** the setup completes
- **AND** the media-player entity of the TV can be added on the Remote

### Requirement: A setup that cannot be completed ends with a specific error

The driver SHALL end a failed setup with the error that fits its cause: "timeout" when the TV does
not answer; "authorization error" when the pairing code is wrong; "connection refused" when the
connection to the TV fails or breaks; "other" for any other cause. An aborted setup SHALL change
nothing.

#### Scenario: Wrong code

- **WHEN** the user enters a code that is not the one the TV shows
- **THEN** the setup ends with "authorization error", and nothing is stored

#### Scenario: TV switched off during pairing

- **WHEN** the TV is switched off after the user chose it and before the code was entered
- **THEN** the setup ends with "connection refused" or "timeout", and nothing is stored

### Requirement: The setup is shown in the language of the Remote

Every text the setup shows — titles, labels, options, hints and error texts — SHALL be shown in
the language of the user interface, for every language the Remote offers, as the `driver-runtime`
capability defines for every text of the driver. The setup SHALL NOT hold a text of its own
outside the text catalogs.

#### Scenario: Any language of the Remote

- **GIVEN** the driver has a translation for the language the Remote is set to
- **WHEN** a user configures a TV
- **THEN** the titles, labels and options are shown in that language

#### Scenario: A language added later

- **GIVEN** a catalog for a further language was added to the driver
- **WHEN** a user whose Remote is set to that language runs the setup
- **THEN** every page of the setup is shown in that language

#### Scenario: A language without a translation

- **GIVEN** the driver has no translation for a language the Remote offers
- **WHEN** a user with that language runs the setup
- **THEN** the texts are shown in English
