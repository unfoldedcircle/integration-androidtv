# Spec Delta

## ADDED Requirements

### Requirement: The volume through Google Cast is reported as Google Cast reports it

While the volume of a TV is changed through Google Cast, as the requirement "Google Cast volume
changes the volume by a step" defines, the driver SHALL report `volume` and `muted` as Google
Cast reports them, `volume` as a percentage of the full range. Otherwise it SHALL report them as
the remote connection reports them.

#### Scenario: Set through Google Cast

- **GIVEN** both options enabled and a Google Cast connection
- **WHEN** the Remote sends `volume` with the value 30 and Google Cast reports the level 0.3
- **THEN** the entity reports `volume` 30

#### Scenario: Changed with the TV's own remote

- **GIVEN** both options enabled and a Google Cast connection
- **WHEN** the user raises the volume with another remote and Google Cast reports the level 0.55
- **THEN** the entity reports `volume` 55

### Requirement: Volume commands fall back to keys when Google Cast cannot change the volume

When Google Cast reports that the volume of the TV is fixed, or reports no volume level, the
driver SHALL send `volume_up`, `volume_down` and `mute_toggle` as key presses, as without a
Google Cast connection, and SHALL answer `volume` with "service unavailable".

#### Scenario: Sound through an AV receiver

- **GIVEN** both options enabled, a Google Cast connection, and Google Cast reports a fixed volume
- **WHEN** the Remote sends `volume_up`
- **THEN** one short press of the volume-up key is sent and the result is "ok"

#### Scenario: Setting a fixed volume

- **GIVEN** both options enabled, a Google Cast connection, and Google Cast reports a fixed volume
- **WHEN** the Remote sends `volume` with the value 30
- **THEN** the result is "service unavailable" and no key is sent

### Requirement: Mute toggle follows the mute state Google Cast reports

Through Google Cast, `mute_toggle` SHALL unmute when Google Cast last reported the TV as muted,
and mute otherwise, also when the mute state was changed with another remote.

#### Scenario: Muted with another remote

- **GIVEN** both options enabled, a Google Cast connection, and the user muted the TV with its own remote
- **WHEN** the Remote sends `mute_toggle`
- **THEN** the TV is unmuted through Google Cast

### Requirement: Volume steps through Google Cast add up

Each `volume_up` or `volume_down` through Google Cast SHALL start from the volume Google Cast
reported after the step before, so that commands sent in a row each change the volume by one
step. The volume SHALL stay within 0 and 100 percent.

#### Scenario: Two steps in a row

- **GIVEN** both options enabled, a volume step of 5, and the volume at 40 percent
- **WHEN** the Remote sends `volume_up` twice in a row
- **THEN** the volume is 50 percent

#### Scenario: At the top

- **GIVEN** both options enabled, a volume step of 10, and the volume at 95 percent
- **WHEN** the Remote sends `volume_up`
- **THEN** the volume is set to 100 percent
