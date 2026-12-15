# Spec Delta

## Purpose

The setup flow is how a user adds, changes and removes Android TVs on the Remote. This capability
defines what the user can do in it, which options a TV has, and which error ends a setup that
cannot be completed. Pairing itself is defined by `device-pairing`, finding TVs by
`device-discovery`.

## ADDED Requirements

### Requirement: The setup starts by explaining what is needed

Before the setup starts, the Remote SHALL show a text of the driver that states which TVs are
supported, that the TV has to be switched on, that a code shown on the TV may have to be entered,
and what to do when pairing keeps failing, with a link to the support article. The text SHALL be
shown in the language of the Remote, as the `driver-runtime` capability defines for every text.

#### Scenario: German user interface

- **WHEN** a user with a German user interface opens the setup of the integration
- **THEN** the introduction is shown in German

### Requirement: A new setup leads to adding a TV

A setup that is not a reconfiguration SHALL ask how to find the TV: by searching the network, or
by an address the user enters. It SHALL then continue with choosing a TV and pairing it.

#### Scenario: Search

- **WHEN** the user starts a new setup and leaves the address empty
- **THEN** the driver searches the network and offers the TVs it found

#### Scenario: Address

- **WHEN** the user starts a new setup and enters an address
- **THEN** the driver offers the TV at that address

### Requirement: A reconfiguration offers the available actions

A reconfiguration SHALL show the configured TVs and the actions add a TV, configure the selected
TV, remove the selected TV, and reset the configuration. With at least one configured TV,
"configure" SHALL be preselected. Without a configured TV, only "add" SHALL be offered.

#### Scenario: Devices exist

- **GIVEN** two configured TVs
- **WHEN** the user opens the setup of the configured integration
- **THEN** both TVs are listed and all four actions are offered, with "configure" preselected

#### Scenario: No devices

- **GIVEN** no configured TV
- **WHEN** the user opens the setup of the configured integration
- **THEN** only "add a new device" is offered

### Requirement: Configured TVs are listed so that they can be told apart

The list of configured TVs SHALL show for each TV its name, its identifier, and its manufacturer
and model. A TV that is marked as needing pairing SHALL be marked visibly in the list.

#### Scenario: Two TVs of the same model

- **GIVEN** two configured TVs of the same model, named `Living room` and `Bedroom`
- **WHEN** the list is shown
- **THEN** the two entries differ by name and identifier

#### Scenario: A TV needs pairing

- **GIVEN** a configured TV that rejected the identity of the driver
- **WHEN** the list is shown
- **THEN** the entry of that TV is marked, the others are not

### Requirement: A configured TV is not offered again

When a TV is added, a TV that is already configured SHALL NOT be offered, unless it is marked as
needing pairing. When nothing is left to offer, the setup SHALL end with the error "not found".
When the user enters the address of a TV that is already configured and paired, the setup SHALL
end with an error.

#### Scenario: One of two found TVs is configured

- **GIVEN** a search finds two TVs, one of them already configured and paired
- **WHEN** the user adds a TV
- **THEN** only the other TV is offered

#### Scenario: The only TV is already configured

- **GIVEN** a search finds only a TV that is already configured and paired
- **WHEN** the user adds a TV
- **THEN** the setup ends with "not found"

#### Scenario: A configured TV that needs pairing

- **GIVEN** a search finds a configured TV that is marked as needing pairing
- **WHEN** the user adds a TV
- **THEN** that TV is offered

### Requirement: A TV has five options

When a TV is added, and when a configured TV is configured, the user SHALL be able to set the same
options: media information by Google Cast, volume control by Google Cast, the volume step,
app names and icons from the internet, and voice. The three Google Cast, internet and voice
options SHALL be marked as preview features.

#### Scenario: Options when adding

- **WHEN** the user chooses a TV to add
- **THEN** the five options are offered together with the choice

#### Scenario: Options when configuring

- **GIVEN** a TV configured with Google Cast enabled and a volume step of 5
- **WHEN** the user configures that TV
- **THEN** the five options are offered with Google Cast enabled and the volume step 5

### Requirement: Options are off unless the user enables them

For a new TV every option that can be switched on or off SHALL be off, and the volume step SHALL
be 10. The volume step SHALL be a whole number from 1 to 50.

#### Scenario: Defaults

- **WHEN** a user adds a TV without touching the options
- **THEN** the TV is stored with Google Cast, Google Cast volume, internet metadata and voice disabled and a volume step of 10

### Requirement: Configuring a TV changes its options without pairing again

Configuring a TV SHALL store the changed options and complete the setup. It SHALL NOT pair again
and SHALL NOT change the identifier, name or address of the TV. The changed options SHALL take
effect without a restart of the driver.

#### Scenario: Google Cast is enabled later

- **GIVEN** a configured and connected TV without Google Cast
- **WHEN** the user configures it and enables media information by Google Cast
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

### Requirement: Resetting removes every TV and continues with adding one

Resetting the configuration SHALL remove every configured TV with its identity and entities, and
SHALL then continue as a new setup.

#### Scenario: Reset

- **GIVEN** two configured TVs
- **WHEN** the user chooses to reset the configuration
- **THEN** both TVs are removed and the user is asked how to find a TV

### Requirement: A completed setup makes the TV available

When a TV was added, the driver SHALL store it, offer its entities to the Remote, and complete the
setup. The connection to the TV is established as `connection-lifecycle` defines.

#### Scenario: After pairing

- **WHEN** the user entered the right pairing code
- **THEN** the setup completes
- **AND** the media-player entity of the TV can be added on the Remote

### Requirement: A setup that cannot be completed ends with a specific error

The driver SHALL end a failed setup with the error that fits its cause: "not found" when no TV can
be offered; "timeout" when the TV does not answer; "authorization error" when the pairing code is
wrong; "connection refused" when the connection to the TV fails or breaks; "other" for an action
that cannot be carried out.

#### Scenario: Removing a TV that is gone

- **GIVEN** the list of TVs is shown
- **WHEN** the user removes a TV that was removed in the meantime
- **THEN** the setup ends with the error "other"

#### Scenario: No TV found

- **WHEN** a search finds nothing
- **THEN** the setup ends with the error "not found"

### Requirement: The setup is shown in the language of the Remote

Every text the setup shows — titles, labels, options, hints and error texts — SHALL be shown in
the language of the user interface, for every language the Remote offers, as the `driver-runtime`
capability defines for every text of the driver. The setup SHALL NOT hold a text of its own
outside the text catalogs.

#### Scenario: French user interface

- **WHEN** a user with a French user interface configures a TV
- **THEN** the titles, labels and options are shown in French

#### Scenario: A language added later

- **GIVEN** a catalog for Italian was added to the driver
- **WHEN** a user with an Italian user interface runs the setup
- **THEN** every screen of the setup is shown in Italian

#### Scenario: A language without a translation

- **GIVEN** the driver has no translation for a language the Remote offers
- **WHEN** a user with that language runs the setup
- **THEN** the texts are shown in English
