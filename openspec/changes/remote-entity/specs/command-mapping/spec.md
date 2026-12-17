# Spec Delta

## MODIFIED Requirements

### Requirement: Key press actions

A key mapping SHALL be sent with the action it names: `SHORT` is one press; `DOUBLE_CLICK` is two
presses in direct succession; `LONG` is a press that is held for the long-press duration of the
TV and then released; `BEGIN` starts a held press without releasing it; `END` releases a held
press. Without an action the key SHALL be sent as `SHORT`.

#### Scenario: Short press

- **WHEN** a command resolves to key `HOME` without an action
- **THEN** one short press of `KEYCODE_HOME` is sent

#### Scenario: Double click

- **WHEN** a command resolves to key `HOME` with action `DOUBLE_CLICK`
- **THEN** two short presses of `KEYCODE_HOME` are sent

#### Scenario: Long press

- **GIVEN** a TV whose long-press duration was never changed
- **WHEN** a command resolves to key `DPAD_CENTER` with action `LONG`
- **THEN** the start of a long press of `KEYCODE_DPAD_CENTER` is sent
- **AND** its end is sent 0.8 seconds later
- **AND** the command is answered after the end was sent

#### Scenario: Long press with a changed duration

- **GIVEN** the user set the long-press duration of the TV to 1500 milliseconds
- **WHEN** a command of the media-player entity resolves to key `DPAD_CENTER` with action `LONG`
- **THEN** its end is sent 1.5 seconds after its start

#### Scenario: Begin and end

- **GIVEN** a profile maps `FF_HOLD` to key `MEDIA_FAST_FORWARD` with action `BEGIN` and `FF_RELEASE` to the same key with action `END`
- **WHEN** the Remote sends `FF_HOLD` and later `FF_RELEASE`
- **THEN** the start of a long press is sent for the first command and its end for the second
