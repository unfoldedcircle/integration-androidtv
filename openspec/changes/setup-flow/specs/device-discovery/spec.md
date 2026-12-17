# Spec Delta

## MODIFIED Requirements

### Requirement: A TV can be added by its address

The advanced setup SHALL accept the address or host name of a TV instead of searching, as
`driver-setup` defines. The driver SHALL then ask the TV at that address for its name and
identifier. When no TV answers there within 20 seconds, the setup SHALL show the address page
again with a message, so that the user can correct the address, and SHALL change nothing.

#### Scenario: Another subnet

- **GIVEN** a TV in a network segment that mDNS does not reach
- **WHEN** the user chooses the advanced setup and enters its address
- **THEN** the TV is paired without a choice, and stored with the name from its certificate

#### Scenario: Wrong address

- **WHEN** the user enters an address at which no TV answers
- **THEN** after about 20 seconds the address page is shown again with a message that no Android TV answered there
- **AND** after the user corrected the address, the TV at the new address is paired

## ADDED Requirements

### Requirement: A found TV is identified before it is offered

After the search, the driver SHALL read the identifier from the certificate each TV found
presents, within 10 seconds per TV, and SHALL offer a TV under that identifier, so that a
configured TV is recognised also with another name or address. A TV that does not present it in
time SHALL NOT be offered; when no TV is left, the setup SHALL say that the TVs found did not answer.

#### Scenario: A configured TV with a new address and name

- **GIVEN** a configured TV that got another address and was renamed on the TV
- **WHEN** the user adds a TV
- **THEN** that TV is not offered, because its identifier is configured

#### Scenario: Two TVs of the same name

- **GIVEN** two TVs in the network that announce the same name, neither configured
- **WHEN** the user adds a TV
- **THEN** both are offered

#### Scenario: A TV that does not answer

- **GIVEN** a search that finds one TV, which shows an old pairing dialog and does not answer
- **WHEN** 10 seconds have passed after the search
- **THEN** the setup says that the TV found did not answer and how to fix it, and searches again when the user continues
