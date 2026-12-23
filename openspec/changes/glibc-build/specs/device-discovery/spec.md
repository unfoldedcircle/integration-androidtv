# Spec Delta

## ADDED Requirements

### Requirement: A TV can be added by its `.local` host name

The driver SHALL resolve the host name of a TV as the Remote resolves names for its other
programs: a `.local` name that the TV announces in the local network, and a name of the local
DNS, also one that needs the network's search domain. This SHALL hold for a name entered in the
advanced setup and for a name stored with a TV, also by the Python driver.

#### Scenario: Entered by its `.local` name

- **GIVEN** a TV that announces itself in the local network as `living-room-tv.local`
- **WHEN** the user chooses the advanced setup and enters `living-room-tv.local`
- **THEN** the TV is paired and connected

#### Scenario: Stored by its `.local` name

- **GIVEN** a TV that the Python driver stored with the address `living-room-tv.local`
- **WHEN** the driver starts after the upgrade
- **THEN** it connects to the TV by that name, without waiting for a search to find the TV at an
  IP address
