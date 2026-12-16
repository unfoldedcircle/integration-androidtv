# device-discovery Specification

## Purpose

A user should not have to know the network address of a TV. This capability defines how the driver
finds Android TVs in the local network, and how a TV is added that cannot be found that way.

## Requirements

### Requirement: TVs are found by their service announcement

The driver SHALL find Android TVs in the local network by the mDNS service type
`_androidtvremote2._tcp`. A search SHALL last 10 seconds and SHALL return, for every TV found, its
name and one network address. The name SHALL be the instance name of the announcement.

#### Scenario: Two TVs in the network

- **GIVEN** two Android TVs that are switched on and announce the service
- **WHEN** the user starts a new setup
- **THEN** both are offered, each with its name and address

#### Scenario: Nothing found

- **GIVEN** no Android TV announces the service
- **WHEN** the search ends
- **THEN** the setup says that no TV was found and offers to search again, as `driver-setup` defines

#### Scenario: A TV in standby

- **GIVEN** a TV that does not announce the service while in standby
- **WHEN** the user starts the search
- **THEN** that TV is not offered

### Requirement: A TV is offered once

A TV that answers more than once during a search, or announces several addresses, SHALL appear
once in the result.

#### Scenario: Several answers

- **WHEN** a TV announces itself on two network interfaces
- **THEN** the user sees one entry for it

### Requirement: An IPv4 address is preferred

When a TV announces IPv4 and IPv6 addresses, the driver SHALL use an IPv4 address.

#### Scenario: Both families

- **WHEN** a TV announces `192.168.1.20` and a link-local IPv6 address
- **THEN** the TV is offered with `192.168.1.20`

### Requirement: A TV can be added by its address

The advanced setup SHALL accept the address or host name of a TV instead of searching, as
`driver-setup` defines. The driver SHALL then ask the TV at that address for its name and
identifier. A TV that does not answer within 20 seconds SHALL end the setup with the error
"timeout".

#### Scenario: Another subnet

- **GIVEN** a TV in a network segment that mDNS does not reach
- **WHEN** the user chooses the advanced setup and enters its address
- **THEN** the TV is paired without a choice, and stored with the name from its certificate

#### Scenario: Wrong address

- **WHEN** the user enters an address at which no TV answers
- **THEN** the setup ends with "timeout" after about 20 seconds

### Requirement: A failing search is an empty result

When the search cannot be started, for example because the network interface is not ready, the
driver SHALL log the error and treat the search as having found nothing. It SHALL NOT fail in any
other way.

#### Scenario: No network yet

- **GIVEN** the network interface is not up
- **WHEN** a search starts
- **THEN** it ends without a result and the driver keeps running
