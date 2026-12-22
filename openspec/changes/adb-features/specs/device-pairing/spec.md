# Spec Delta

## ADDED Requirements

### Requirement: Each TV has its own ADB key

The driver SHALL create an RSA key of 2048 bits when ADB is set up for a TV that has none, and use
it for this TV only. It SHALL be separate from the Android TV pairing: neither SHALL change the
other. Setting ADB up again SHALL use the stored key.

#### Scenario: Two TVs

- **WHEN** the user sets up ADB for two TVs
- **THEN** the TVs know different keys

#### Scenario: Paired again

- **GIVEN** a TV with ADB
- **WHEN** the user pairs the TV again
- **THEN** the TV keeps its ADB key

### Requirement: The key is offered to the TV only in the setup

The driver SHALL offer its ADB key to a TV, which makes the TV show a dialog, only while the user is
in the setup action for ADB, and only after the user started it for this TV.

#### Scenario: Normal use

- **WHEN** the driver connects to the ADB of a TV outside the setup
- **THEN** the TV never shows a dialog
