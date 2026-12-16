# driver-runtime Specification

## Purpose

The driver is a process that the Remote starts and supervises, or that a developer runs on a
computer. This capability defines what it presents to a Remote as its identity, which settings of
its environment it honours, how it starts, what it writes to the log and which network
connections it makes, so that an installation that works with the Python driver needs no change.

## Requirements

### Requirement: The driver presents its metadata

The driver SHALL present to a Remote the metadata of the `driver.json` it is installed with:
driver identifier, name, version, the lowest version of the Core API it needs (`0.20.0`), icon,
description, developer and release date, and the introduction of the setup with the note on the
Android TV Remote Service and the link to the support article.

#### Scenario: Remote reads the metadata

- **WHEN** a Remote asks the driver for its metadata
- **THEN** the answer holds identifier, name and version as `driver.json` states them

### Requirement: Every text for a user is available in every language of the Remote

Every text of the driver that a user reads — the description of the driver, the introduction and
all texts of the setup, and the names the driver gives to entities — SHALL be offered to the
Remote in every language the Remote offers for which the driver has a translation, not in a fixed
set of languages. Where a translation is missing, the English text SHALL be used.

#### Scenario: Any language of the Remote

- **GIVEN** the driver has a translation for the language the Remote is set to
- **WHEN** the Remote shows the driver and its setup
- **THEN** description, introduction and setup are shown in that language

#### Scenario: Missing translation

- **GIVEN** the driver has no translation of one text for the language the Remote is set to
- **WHEN** the Remote shows that text
- **THEN** the English text is shown, and the texts that are translated are shown in that language

### Requirement: Texts are kept in catalogs for a translation service

The texts SHALL be kept outside the program code in catalogs, one per language, named by the
language code of the Remote. A text SHALL be ICU MessageFormat, so that parameters and plurals
are part of the text a translator works on. A language SHALL be added, and a text corrected, by
changing a catalog only. The catalogs SHALL be in a form a translation service exchanges.

#### Scenario: New language

- **WHEN** a catalog for a further language is added to the driver
- **THEN** the driver offers its texts in that language without a change to its code

#### Scenario: Text with a parameter

- **GIVEN** a text that names the TV, with the name as a parameter of the text
- **WHEN** the text is shown in a language whose translation puts the name elsewhere than English does
- **THEN** the name stands where that translation places it

### Requirement: Identifier and name are set by the build

The driver SHALL take its identifier and its name from `driver.json` as it finds the file, and
SHALL NOT depend on a particular identifier. In the source they are `androidtv` and `Android TV`,
a default for development; the packaging of the archive and the firmware build set their own.

#### Scenario: From the source tree

- **GIVEN** the driver runs from the source tree
- **WHEN** a Remote asks the driver for its metadata
- **THEN** the answer holds the identifier `androidtv` and the name `Android TV`

#### Scenario: Identifier set by the build

- **GIVEN** a build changed the identifier in `driver.json` to `androidtv_custom`
- **WHEN** a Remote asks the driver for its metadata
- **THEN** the answer holds the identifier `androidtv_custom` and the driver works as before

### Requirement: Directories are given by the environment

The driver SHALL read and write its configuration in the directory named by `UC_CONFIG_HOME` and
its other data in the directory named by `UC_DATA_HOME`. It SHALL NOT write
anywhere else. Data in the data directory can be lost without the loss of a TV or a pairing.

#### Scenario: Data directory emptied

- **GIVEN** a configured and paired TV
- **WHEN** the data directory is emptied and the driver restarts
- **THEN** the TV is configured and connects without pairing

### Requirement: The listening address is given by the environment

The driver SHALL accept connections of Remotes on port 9090 unless `driver.json` or the variable
`UC_INTEGRATION_HTTP_PORT` names another port, the variable winning. It SHALL listen on the
interface named by `UC_INTEGRATION_INTERFACE` and on all IPv4 interfaces otherwise. A value that
is not an address or a port SHALL make the start fail with an error that names the variable. It
SHALL announce itself for discovery by a Remote unless `UC_DISABLE_MDNS_PUBLISH` is `true` or `1`.

#### Scenario: Port from the environment

- **GIVEN** `UC_INTEGRATION_HTTP_PORT=8090`
- **WHEN** the driver starts
- **THEN** it accepts connections on port 8090

### Requirement: The client name is the host name unless set

The name the driver gives a TV for pairing SHALL be the value of `UC_CLIENT_NAME` when it is set,
and otherwise the host name of the device the driver runs on, without its domain. The name is
defined further by the `device-pairing` capability.

#### Scenario: Default

- **GIVEN** `UC_CLIENT_NAME` is not set and the host name is `remote-3.local`
- **WHEN** a TV is paired
- **THEN** the TV shows the name `remote-3`

#### Scenario: Set

- **GIVEN** `UC_CLIENT_NAME=Living room remote`
- **WHEN** a TV is paired
- **THEN** the TV shows the name `Living room remote`

### Requirement: The log level is given by the environment

The default log level SHALL be the level in `RUST_LOG`, else the one in `UC_LOG_LEVEL` (`trace`,
`debug`, `info`, `warn` or `warning`, `error`, in any case), else info. `RUST_LOG` SHALL also set
levels per part, such as `mdns_sd=trace`. The level SHALL apply to the driver and to the parts it
is built from.

#### Scenario: Warnings only

- **GIVEN** `UC_LOG_LEVEL=warning`
- **WHEN** a TV connects without a problem
- **THEN** nothing is logged

### Requirement: The log level can be changed in the advanced setup

The advanced setup SHALL let the user override the default log level, also debug for the driver
alone, and set it back. The chosen level SHALL apply at once and SHALL be kept across restarts,
whatever `UC_LOG_LEVEL` says.

#### Scenario: Debug for a while

- **WHEN** the user chooses debug in the advanced setup and the driver restarts
- **THEN** the driver logs at debug until the user sets the level back

### Requirement: The log fits where the driver runs

When the driver runs as a service of the Remote (its output goes to the system journal), each
message SHALL reach the journal with the priority 3 for an error, 4 for a warning, 5 for info and 6
for debug, and without a time of its own: the journal adds it. Otherwise each line SHALL carry date
and time, the level and the message. Every line that concerns a TV SHALL name the TV.

#### Scenario: On the Remote

- **GIVEN** the driver runs under systemd
- **WHEN** it logs a warning
- **THEN** the journal records it with the priority 4 and without a time of the driver's own

#### Scenario: On a computer

- **GIVEN** the driver is started from a terminal
- **WHEN** it logs a warning
- **THEN** the line begins with date and time

### Requirement: The driver starts without the network and without a TV

The driver SHALL start and accept connections of Remotes when no TV is configured, when no TV is
reachable and when there is no network yet. Its start SHALL NOT wait for a TV or for the
internet. Every configured TV SHALL be an available entity before a Remote asks, with the state
the `media-player-entity` capability defines.

#### Scenario: Start before the network is up

- **GIVEN** two configured TVs and no network
- **WHEN** the driver starts
- **THEN** it accepts the connection of the Remote at once and lists the entities of both TVs

#### Scenario: Nothing configured

- **GIVEN** no configuration
- **WHEN** the driver starts
- **THEN** it runs and offers the setup

### Requirement: The driver serves more than one Remote connection

The driver SHALL accept connections of several clients at a time, for example a Remote and the
web configurator, and SHALL report changes of entities to each client that subscribed to them.
When a TV is needed is defined by the `connection-lifecycle` capability.

#### Scenario: Remote and web configurator

- **GIVEN** a Remote is connected and subscribed to the entity of a TV
- **WHEN** the web configurator connects and runs the setup for another TV
- **THEN** the Remote keeps receiving the changes of its TV

### Requirement: The driver only contacts what the user configured

The driver SHALL open network connections only to the TVs the user configured or is setting up,
to those TVs over Google Cast when that option is enabled, and to the Google Play store when the
option for app names and icons is enabled. Discovery uses multicast DNS on the local network. It
SHALL NOT send usage data anywhere.

#### Scenario: All options off

- **GIVEN** one configured TV with all options disabled
- **WHEN** the driver runs for a day
- **THEN** it opened connections to that TV only

### Requirement: An error in one part does not end the driver

A failure while handling a TV, a command, a setup or a client SHALL be logged and SHALL NOT end
the driver or affect another TV or client. The driver SHALL end when it is asked to (termination
signal) and SHALL then close its connections to TVs.

#### Scenario: Faulty message of a TV

- **WHEN** handling a message of one TV fails
- **THEN** the driver keeps running and the other TV keeps working

#### Scenario: Stop

- **WHEN** the Remote stops the driver
- **THEN** the driver closes its connections and ends within a few seconds
