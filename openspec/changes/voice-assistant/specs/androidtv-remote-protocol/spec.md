# Spec Delta

## MODIFIED Requirements

### Requirement: The remote service starts with a negotiation

After the TLS connection to the remote service, the TV sends its configuration with its device
information (manufacturer, model, version) and the features it supports. The client SHALL answer
with the features it wants and the TV supports, and with its own device information. It SHALL
answer the "set active" message of the TV with the same features. The connection is usable a
settle time after "remote start", 100 ms unless the caller sets it.

#### Scenario: Connection becomes usable

- **WHEN** the client has answered configuration and "set active" and the TV sends "remote start"
- **THEN** the connection is usable after the settle time, and manufacturer and model of the TV
  are known

#### Scenario: No key at the start

- **WHEN** the TV has just sent "remote start" (a TV ignores a key sent at once)
- **THEN** the client sends no key press, app link or voice key before the settle time has passed

#### Scenario: Another settle time

- **WHEN** the caller asks for a settle time of 800 ms, or of zero
- **THEN** the connection is usable 800 ms after "remote start", or at "remote start"

#### Scenario: Default settle time

- **WHEN** the caller does not set a settle time
- **THEN** the connection is usable 100 ms after "remote start"
