# Spec Delta

## MODIFIED Requirements

### Requirement: Apps are opened by a link

The client SHALL ask the TV to open an app with an "app link launch request". A link that starts
with a URI scheme SHALL be sent unchanged. A package identifier, which has no scheme, SHALL be
sent as `market://launch?id=` followed by the identifier. The TV does not answer the request.

#### Scenario: Link

- **WHEN** the app link `netflix://` is sent
- **THEN** an "app link launch request" with `netflix://` is sent

#### Scenario: Package identifier

- **WHEN** the package identifier `org.jellyfin.androidtv` is sent
- **THEN** an "app link launch request" with `market://launch?id=org.jellyfin.androidtv` is sent

#### Scenario: Market link

- **WHEN** the link `market://launch?id=org.xbmc.kodi` is sent
- **THEN** an "app link launch request" with `market://launch?id=org.xbmc.kodi` is sent, without a second prefix
