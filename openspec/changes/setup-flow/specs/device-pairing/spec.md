# Spec Delta

## ADDED Requirements

### Requirement: A preview pairs under a client name of its own

While the driver is a preview that is installed next to the released driver, the client name
SHALL be the host name of the Remote without its domain followed by ` (Rewrite preview)`, unless
`UC_CLIENT_NAME` is set, whose value is then used unchanged. A TV paired with both drivers SHALL
stay paired with both.

#### Scenario: Preview next to the released driver

- **GIVEN** a TV paired with the released driver on the Remote `remote-3`
- **WHEN** the user pairs the same TV with the preview
- **THEN** the TV shows `remote-3 (Rewrite preview)` as the device asking to pair
- **AND** the released driver stays paired and controls the TV

#### Scenario: Override in a preview

- **GIVEN** `UC_CLIENT_NAME` is set to `Kitchen Remote`
- **WHEN** a TV is paired with the preview
- **THEN** the TV shows `Kitchen Remote`
