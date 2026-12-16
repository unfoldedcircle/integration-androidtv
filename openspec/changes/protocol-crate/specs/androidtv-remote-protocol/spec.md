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

### Requirement: A TV that rejects the identity is told apart

When the TV ends the TLS connection to the remote service with an error alert, during the
handshake or before "remote start", the client SHALL report that the identity is not accepted and
pairing is needed. A clean close (`close_notify`) is not an error alert. A connection that cannot
be opened, is refused, times out or is closed without an error alert SHALL be reported as a
connection failure, not as a pairing problem.

#### Scenario: Pairing removed on the TV

- **GIVEN** the user cleared the data of the remote service on the TV
- **WHEN** the client connects with its identity
- **THEN** the client reports that pairing is needed

#### Scenario: TV off

- **WHEN** the connection is refused
- **THEN** the client reports a connection failure

#### Scenario: Clean close before "remote start"

- **GIVEN** the TLS handshake with the remote service succeeded
- **WHEN** the TV closes the connection with `close_notify` before "remote start"
- **THEN** the client reports a connection failure, not that pairing is needed
