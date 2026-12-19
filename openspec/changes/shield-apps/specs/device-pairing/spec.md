# Spec Delta

## ADDED Requirements

### Requirement: A SHIELD's apps are paired with the code the SHIELD shows

The driver SHALL ask the SHIELD's service for a code, which the SHIELD shows on the TV for 60
seconds, and ask the user for its six digits. The identity the SHIELD returns SHALL be stored
with the TV as the identity of its apps; it is separate from the Android TV identity, and neither
pairing SHALL change the other.

#### Scenario: Paired

- **WHEN** the user enters the six digits the SHIELD shows
- **THEN** the SHIELD returns an identity and the driver stores it with the TV

#### Scenario: Not a code

- **WHEN** the user enters `12345a`
- **THEN** the Remote refuses the value before it is sent

### Requirement: A wrong or expired SHIELD code is followed by a new one

When the SHIELD reports a wrong code, an expired code, or a code replaced by another client's
request, the driver SHALL ask the SHIELD for a new code on the same connection and ask the user
again with a message that says which of these happened. After five codes it SHALL stop.

#### Scenario: Wrong code

- **WHEN** the user enters a wrong code
- **THEN** the SHIELD shows a new code and the page asks for it with a message that the code was wrong

#### Scenario: Expired

- **WHEN** the user waits longer than 60 seconds
- **THEN** the page asks for the new code the SHIELD shows, with a message that the code expired

### Requirement: Each SHIELD pairing has its own client identifier

The driver SHALL create a random client identifier at the first SHIELD pairing of a TV, store it
with the TV, and use it again for every later pairing of that TV, so that a new pairing replaces
the old one on the SHIELD and a pairing of another Remote or tool is not replaced.

#### Scenario: Paired again

- **GIVEN** a SHIELD paired for its apps
- **WHEN** it is paired again
- **THEN** the same client identifier is sent and the earlier identity stops working on the SHIELD

#### Scenario: Two Remotes

- **WHEN** two Remotes pair the same SHIELD for its apps
- **THEN** both pairings keep working
