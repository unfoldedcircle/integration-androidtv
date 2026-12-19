# Spec Delta

## ADDED Requirements

### Requirement: What is stored for a SHIELD's apps

For a SHIELD paired for its apps, the driver SHALL store with the TV the identity the SHIELD
issued, the client identifier of the pairing, the fingerprint of the SHIELD's certificate at the
pairing, and the mark that the apps need pairing. A TV without them has
no SHIELD apps. They SHALL be part of a backup and SHALL never be logged.

#### Scenario: Upgrade

- **GIVEN** a configuration written before this version
- **WHEN** the driver starts
- **THEN** every TV is read without SHIELD apps and keeps its pairing and entities

#### Scenario: Restore

- **WHEN** a backup with a SHIELD paired for its apps is restored
- **THEN** the TV has its SHIELD apps pairing again, and its source list once its list is read

### Requirement: Removing a SHIELD's apps removes the pairing on the SHIELD

When a TV paired for its SHIELD apps is removed, or its apps are turned off, the driver SHALL try
for at most 5 seconds to remove its pairing on the SHIELD, and SHALL delete the stored identity,
the kept list and the kept banners of that TV whether or not that succeeded.

#### Scenario: TV removed

- **GIVEN** a SHIELD paired for its apps that answers
- **WHEN** the user removes the TV
- **THEN** the SHIELD forgets the pairing and the kept list and banners are deleted

#### Scenario: SHIELD off

- **WHEN** the user removes a SHIELD that does not answer
- **THEN** the TV is removed within 5 seconds and the kept files are deleted

### Requirement: The Play Store option of a SHIELD is stored with the TV

The driver SHALL store with the TV whether a SHIELD app may open through the Play Store, and SHALL
read a TV stored without that value as allowing it.

#### Scenario: Configuration of an earlier version

- **GIVEN** a SHIELD stored before this version and paired for its apps afterwards
- **WHEN** the driver reads its configuration
- **THEN** the option for the Play Store is on
