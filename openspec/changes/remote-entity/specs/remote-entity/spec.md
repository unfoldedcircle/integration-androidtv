# Spec Delta

## Purpose

A configured TV also appears on the Remote as a remote entity, next to its media-player entity.
It sends the keys of the TV by name, repeats them at a pace, holds them as a native long press,
and proposes a button mapping and pages that the user can change on the Remote.

## ADDED Requirements

### Requirement: Every configured TV has one remote entity

The driver SHALL offer one remote entity for every configured TV, without a setup option, for a
TV added in the setup as for one imported from the Python driver. Its identifier SHALL be
`remote.` followed by the identifier of the TV. Its name SHALL be the name of the TV with the text
for "Remote" in the language of the Remote, in English ` Remote` after the name.

#### Scenario: Entity of a configured TV

- **GIVEN** a configured TV with the identifier `0123456789ab` and the name `Living room`
- **WHEN** the Remote asks for the available entities
- **THEN** the list holds a remote entity `remote.0123456789ab` whose English name is `Living room Remote`
- **AND** the media-player entity `0123456789ab` is listed as before

#### Scenario: Upgrade from the Python driver

- **GIVEN** a Remote with activities that use the media-player entity of an imported TV
- **WHEN** the driver is upgraded
- **THEN** the remote entity of the TV is available and not configured on the Remote
- **AND** the activities work without a change

#### Scenario: No option in the setup

- **WHEN** a user adds a TV in the advanced setup
- **THEN** no option for the remote entity is offered, and the TV has a remote entity

### Requirement: The remote entity can switch the TV

The remote entity SHALL have the features `send_cmd`, `on_off` and `toggle`. The commands `on`,
`off` and `toggle` SHALL be carried out and answered as the same commands of the media-player
entity of the TV, as the `power-and-volume` capability defines.

#### Scenario: On while on

- **GIVEN** the TV reports that it is on
- **WHEN** the Remote sends `on` to the remote entity
- **THEN** nothing is sent and the result is "ok"

#### Scenario: Toggle

- **WHEN** the Remote sends `toggle` to the remote entity of a connected TV
- **THEN** one short press of the power key is sent

### Requirement: The state of the remote entity follows the TV

The state of the remote entity SHALL be `OFF` while the media-player entity of the TV is `OFF`,
`UNAVAILABLE` while it is `UNAVAILABLE`, `UNKNOWN` while it is `UNKNOWN`, and `ON` in every other
state. It SHALL change when the state of the media-player entity changes, and only then.

#### Scenario: TV plays

- **GIVEN** the media-player entity is `PLAYING`
- **WHEN** the Remote reads the remote entity
- **THEN** its state is `ON`

#### Scenario: Screensaver

- **WHEN** the media-player entity changes from `PLAYING` to `STANDBY`
- **THEN** the remote entity stays `ON` and no change is sent for it

#### Scenario: Connection lost

- **WHEN** the entities of the TV become unavailable
- **THEN** the remote entity is `UNAVAILABLE` too

### Requirement: The remote entity offers the keys of the TV as simple commands

The simple commands of the remote entity SHALL be the names of the media-player commands of the
built-in mapping of the `command-mapping` capability in upper case, `DIGIT_0` to `DIGIT_9`,
`CURSOR_ENTER_LONG`, `HOME_LONG`, `BACK_LONG`, and the simple commands of the device profile of
the TV. The commands `on`, `off` and `toggle` SHALL
NOT be simple commands.

#### Scenario: SHIELD

- **GIVEN** a TV that uses the NVIDIA SHIELD profile
- **WHEN** the Remote asks for the available entities
- **THEN** the simple commands of its remote entity include `CURSOR_UP`, `PLAY_PAUSE`, `VOLUME_UP`, `DIGIT_5`, `CURSOR_ENTER_LONG`, `APPS` and `APP_SWITCHER`

#### Scenario: Default profile

- **GIVEN** a TV that uses the shipped default profile
- **WHEN** the Remote asks for the available entities
- **THEN** the simple commands of its remote entity include `HOME_LONG` and `KEYCODE_A`

### Requirement: A remote command does what the media-player command does

The driver SHALL resolve a command name of `send_cmd` and `send_cmd_sequence` in this order: an
entry of the profile with exactly that name; a media-player command of that name in any case,
carried out as that command; a name ending in `_LONG` whose rest resolves to one short key press
that is not a power command, as a long press of that key; a `KEYCODE_` name; a key code number.
Any other name SHALL be answered "bad request".

#### Scenario: The profile entry of a media-player command applies

- **GIVEN** a TV that uses the Chromecast with Google TV profile, which maps `context_menu` to a long press of `DPAD_CENTER`
- **WHEN** the Remote sends `send_cmd` with `command: "CONTEXT_MENU"`
- **THEN** a long press of `KEYCODE_DPAD_CENTER` is sent

#### Scenario: Built-in mapping in upper case

- **WHEN** the Remote sends `send_cmd` with `command: "CURSOR_UP"`
- **THEN** one short press of `KEYCODE_DPAD_UP` is sent

#### Scenario: Volume through Google Cast

- **GIVEN** a TV with the options "Google Cast media information" and "Google Cast volume" and a Google Cast connection
- **WHEN** the Remote sends `send_cmd` with `command: "VOLUME_UP"`
- **THEN** the volume is raised through Google Cast by the volume step, as for `volume_up` of the media-player entity

#### Scenario: A long variant of a key

- **GIVEN** a TV that uses the NVIDIA SHIELD profile, which has no entry `CURSOR_ENTER_LONG`
- **WHEN** the Remote sends `send_cmd` with `command: "CURSOR_ENTER_LONG"`
- **THEN** a long press of `KEYCODE_DPAD_CENTER` of the long-press duration of the TV is sent

#### Scenario: Key code number

- **WHEN** the Remote sends `send_cmd` with `command: "243"`
- **THEN** one short press of the key with the code 243 is sent

#### Scenario: Unknown name

- **WHEN** the Remote sends `send_cmd` with `command: "MAKE_COFFEE"`
- **THEN** the result is "bad request" and nothing is sent

### Requirement: A command is checked before anything is sent

The driver SHALL resolve every name of a `send_cmd_sequence` before it sends anything. When one
name cannot be resolved, the driver SHALL answer "bad request" and SHALL NOT send any of the
others.

#### Scenario: One unknown name in a sequence

- **WHEN** the Remote sends `send_cmd_sequence` with `sequence: ["HOME", "MAKE_COFFEE", "CURSOR_ENTER"]`
- **THEN** the result is "bad request"
- **AND** `KEYCODE_HOME` is not sent

### Requirement: Repetitions and sequences keep a pause

The driver SHALL send a command `repeat` times, and a sequence `repeat` times as a whole, in its
order. Between two consecutive commands it SHALL wait the `delay` the Remote gives, measured from
the end of one to the start of the next, or 200 milliseconds when the Remote gives none. A
`repeat` of 0 or a missing one SHALL mean once.

#### Scenario: Repeated command

- **WHEN** the Remote sends `send_cmd` with `command: "VOLUME_DOWN"` and `repeat: 3`
- **THEN** three short presses of the volume-down key are sent, 200 milliseconds apart

#### Scenario: Repeated sequence

- **WHEN** the Remote sends `send_cmd_sequence` with `sequence: ["CURSOR_DOWN", "CURSOR_ENTER"]`, `repeat: 2` and `delay: 500`
- **THEN** down, enter, down, enter are sent in this order, 500 milliseconds apart

### Requirement: A held command is a native long press

For a command with a `hold` time that resolves to one short key press that is not a power
command, the driver SHALL send the start of a long press of that key and its end when the hold
time is over, not a series of short presses. For a command that resolves to anything else, the
driver SHALL carry it out as without a `hold` time.

#### Scenario: Hold the enter key

- **WHEN** the Remote sends `send_cmd` with `command: "CURSOR_ENTER"` and `hold: 1000`
- **THEN** the start of a long press of `KEYCODE_DPAD_CENTER` is sent
- **AND** its end is sent one second later

#### Scenario: Repeated hold

- **WHEN** the Remote sends `send_cmd` with `command: "CURSOR_RIGHT"`, `repeat: 2`, `hold: 500` and `delay: 300`
- **THEN** a long press of half a second is sent, then after 300 milliseconds a second one

#### Scenario: A profile action is not held

- **GIVEN** the profile maps `HOME_LONG` to key `HOME` with action `LONG`
- **WHEN** the Remote sends `send_cmd` with `command: "HOME_LONG"` and `hold: 3000`
- **THEN** a long press of `KEYCODE_HOME` of the long-press duration of the TV is sent

### Requirement: A long press the driver times lasts the long-press duration of the TV

Whenever the driver decides how long a key is held, for a profile command with the action
`LONG`, a name ending in `_LONG` and the long presses of the proposed button mapping, it SHALL
hold the key for the long-press duration of the TV. A `hold` time the Remote gives, and a button
the user holds, SHALL last as given or as held.

#### Scenario: Default

- **GIVEN** a TV whose long-press duration was never changed
- **WHEN** the Remote sends `send_cmd` with `command: "HOME_LONG"`
- **THEN** the end of the long press of `KEYCODE_HOME` is sent 0.8 seconds after its start

#### Scenario: Changed duration

- **GIVEN** the user set the long-press duration of the TV to 1500 milliseconds
- **WHEN** the user then presses the button mapped to `CURSOR_ENTER_LONG`
- **THEN** the end of the long press of `KEYCODE_DPAD_CENTER` is sent 1.5 seconds after its start, without a restart of the driver

#### Scenario: A hold given by the Remote

- **GIVEN** the long-press duration of the TV is 1500 milliseconds
- **WHEN** the Remote sends `send_cmd` with `command: "CURSOR_ENTER"` and `hold: 2000`
- **THEN** the key is held for 2 seconds

### Requirement: A remote command is bounded

The driver SHALL answer "bad request" and send nothing for a `send_cmd_sequence` with more than
50 names, for a command that would send more than 100 key presses, and for a command whose hold
times and pauses add up to more than 8 seconds.

#### Scenario: Too long

- **WHEN** the Remote sends `send_cmd` with `command: "VOLUME_DOWN"` and `repeat: 50` without a delay
- **THEN** the result is "bad request", since the pauses add up to 9.8 seconds, and nothing is sent

#### Scenario: Shorter pause

- **WHEN** the Remote sends `send_cmd` with `command: "VOLUME_DOWN"`, `repeat: 50` and `delay: 100`
- **THEN** 50 presses are sent within 4.9 seconds

#### Scenario: Too many presses

- **WHEN** the Remote sends `send_cmd_sequence` with 30 names and `repeat: 4` and `delay: 0`
- **THEN** the result is "bad request" and nothing is sent

### Requirement: A long repetition is answered when it has started

The driver SHALL answer a `send_cmd` with a `repeat` over 2 with "ok" once its first key press was
handed to the connection to the TV, or at once when it replaces the same command, and carry out
the rest afterwards; any other remote command once its last key press was handed over. It SHALL
answer "service unavailable" and "conflict" as `command-mapping` defines when the first press
cannot be sent. A later failure SHALL end the command.

#### Scenario: Long command

- **GIVEN** a connected TV
- **WHEN** the Remote sends `send_cmd` with `command: "CURSOR_DOWN"`, `repeat: 10` and `delay: 500`
- **THEN** the result "ok" arrives before the second press is sent

#### Scenario: Sequence

- **WHEN** the Remote sends `send_cmd_sequence` with `sequence: ["HOME", "CURSOR_DOWN"]`
- **THEN** the result "ok" arrives after `KEYCODE_DPAD_DOWN` was sent

#### Scenario: The same command again

- **GIVEN** the remote entity carries out `send_cmd` with `command: "VOLUME_DOWN"` and `repeat: 4`
- **WHEN** the Remote sends the same command again
- **THEN** the result "ok" arrives at once, and its presses follow at the pace of the first

#### Scenario: Not connected

- **GIVEN** the connection to the TV is being established
- **WHEN** the Remote sends `send_cmd` with `command: "HOME"`
- **THEN** the result is "service unavailable" and the key is not sent once the connection is back

### Requirement: The commands of a TV are sent in the order they arrive

The driver SHALL send the commands of all entities of a TV in the order they arrive. A command
that arrives while a remote command is carried out SHALL be sent after the last key press of that
command, unless it replaces it or the command is a held button. A waiting command the Remote no
longer waits for SHALL NOT be sent.

#### Scenario: Media-player command during a repetition

- **GIVEN** the remote entity carries out `VOLUME_DOWN` with `repeat: 5`
- **WHEN** the Remote sends `cursor_up` to the media-player entity of the same TV
- **THEN** `KEYCODE_DPAD_UP` is sent after the fifth volume-down press

#### Scenario: A sequence after a sequence

- **WHEN** the Remote sends two `send_cmd_sequence` commands one right after the other
- **THEN** every key of the first is sent before the first key of the second

### Requirement: The same command again replaces what is left of it

When a `send_cmd` arrives while a `send_cmd` with the same command name and the same `hold` time
is carried out, the driver SHALL drop what is left of the earlier one and carry out the new one
at the pace of the earlier one, without a burst of presses.

#### Scenario: A held volume button

- **GIVEN** the Remote sends `send_cmd` with `command: "VOLUME_DOWN"` and `repeat: 4` again and again while a button is held
- **WHEN** the user lets the button go
- **THEN** no volume-down press is sent later than 0.8 seconds after the last of these commands arrived

#### Scenario: Another command does not replace

- **GIVEN** the remote entity carries out `VOLUME_DOWN` with `repeat: 4`
- **WHEN** the Remote sends `send_cmd` with `command: "VOLUME_UP"`
- **THEN** the four volume-down presses are sent first, then volume up

### Requirement: A started long press is always ended

When a command or a held button that holds a key ends early, because no Remote uses the TV any
longer, the TV is removed or the driver stops, the driver SHALL send the end of the long press
before it closes the connection. A key SHALL NOT be held after the end of a command or a hold.

#### Scenario: The Remote enters standby during a hold

- **GIVEN** the remote entity holds `CURSOR_ENTER` for 5 seconds
- **WHEN** the only Remote enters standby after one second
- **THEN** the end of the long press is sent, then the connection is closed

#### Scenario: The driver stops during a hold

- **GIVEN** the remote entity holds a key
- **WHEN** the driver is asked to stop
- **THEN** the end of the long press is sent before the driver ends

### Requirement: A remote command does not outlive the connection

When the connection to the TV ends while a remote command is carried out, the driver SHALL send
nothing more of it, also not after the connection is back.

#### Scenario: Connection lost during a sequence

- **GIVEN** the remote entity carries out a sequence of five commands
- **WHEN** the connection is lost after the second
- **THEN** the other three are not sent, neither now nor after the reconnection

### Requirement: The remote entity proposes a button mapping

The remote entity SHALL propose the button mapping of the table below for the physical buttons
of the Remote. It SHALL NOT map the voice button.

#### Scenario: Buttons

- **WHEN** the Remote reads the options of the remote entity
- **THEN** the button mapping is

| Button | Short press | Long press |
|---|---|---|
| `BACK` | `BACK` | — |
| `HOME` | `HOME` | `HOME_LONG` |
| `DPAD_UP`, `DPAD_DOWN`, `DPAD_LEFT`, `DPAD_RIGHT` | `CURSOR_UP`, `CURSOR_DOWN`, `CURSOR_LEFT`, `CURSOR_RIGHT` | — |
| `DPAD_MIDDLE` | `CURSOR_ENTER` | `CURSOR_ENTER_LONG` |
| `VOLUME_UP`, `VOLUME_DOWN` | `VOLUME_UP`, `VOLUME_DOWN` | — |
| `MUTE` | `MUTE_TOGGLE` | — |
| `CHANNEL_UP`, `CHANNEL_DOWN` | `CHANNEL_UP`, `CHANNEL_DOWN` | — |
| `PREV` | `PREVIOUS` | `REWIND` |
| `PLAY` | `PLAY_PAUSE` | — |
| `NEXT` | `NEXT` | `FAST_FORWARD` |
| `STOP` | `STOP` | — |
| `RECORD` | `RECORD` | — |
| `MENU` | `CONTEXT_MENU` | — |
| `RED`, `GREEN`, `YELLOW`, `BLUE` | `FUNCTION_RED`, `FUNCTION_GREEN`, `FUNCTION_YELLOW`, `FUNCTION_BLUE` | — |
| `POWER` | `toggle` | — |

### Requirement: The remote entity proposes pages without words

The remote entity SHALL propose two pages: one with icon buttons for commands that have no
physical button, among them `SETTINGS`, `SEARCH` and `INFO`, and one with the digits 1 to 9 and 0
that send `DIGIT_1` to `DIGIT_9` and `DIGIT_0`. The buttons of the pages SHALL show icons or
digits only, because the Remote takes one text for every language.

#### Scenario: Numbers

- **WHEN** the user presses the button `7` on the numbers page
- **THEN** one short press of `KEYCODE_7` is sent

#### Scenario: Functions

- **WHEN** the Remote reads the options of the remote entity
- **THEN** a page holds icon buttons for `SETTINGS`, `SEARCH` and `INFO`, and no button with a word on it

### Requirement: A held button holds the key on the TV

While the user holds a button of the remote entity on a screen of the Remote that reports a held
button, the driver SHALL send the start of a long press of its key once, and the end of the long
press when the hold ends. The requests the Remote sends to keep the hold alive SHALL NOT send
anything more. A hold SHALL last as long as the user holds the button.

#### Scenario: Held enter key on the remote screen

- **WHEN** the user holds `CURSOR_ENTER` on the remote screen of the Remote for 3 seconds
- **THEN** one start of a long press of `KEYCODE_DPAD_CENTER` is sent
- **AND** its end is sent when the user lets the button go

#### Scenario: A long hold

- **WHEN** the user holds `FAST_FORWARD` on the remote screen for 20 seconds
- **THEN** the TV receives one long press of `KEYCODE_MEDIA_FAST_FORWARD` that lasts 20 seconds

#### Scenario: Not connected

- **GIVEN** the connection to the TV is being established
- **WHEN** the user holds a button of the remote entity
- **THEN** the result is "service unavailable" and nothing is sent, also not at the release

### Requirement: A hold ends when nobody keeps it

The driver SHALL send the end of a held button's long press when the Remote reports the release,
when no request keeps the hold alive for 300 milliseconds, when the Remote disconnects or enters
standby, when another command for the TV arrives, and when the driver stops. Another command SHALL
be sent after the end.

#### Scenario: Release

- **GIVEN** the user holds `CURSOR_RIGHT` on the remote screen
- **WHEN** the user lets the button go
- **THEN** the end of the long press is sent

#### Scenario: The release is lost

- **GIVEN** a held button whose release never reaches the driver
- **WHEN** 300 milliseconds pass without a request that keeps the hold alive
- **THEN** the end of the long press is sent

#### Scenario: Another command during a hold

- **GIVEN** the user holds `VOLUME_DOWN` on the remote screen
- **WHEN** the Remote sends `cursor_up` to the media-player entity of the same TV
- **THEN** the end of the volume-down long press is sent, then `KEYCODE_DPAD_UP`

### Requirement: A held command that is not one key is sent once

When the user holds a button whose command does not resolve to one short key press, the driver
SHALL carry out the command once at the start of the hold, as `send_cmd` would, answer once it has
started, and SHALL send nothing at its end; the end of the hold SHALL NOT cut the command short.

#### Scenario: Profile action held

- **GIVEN** the profile maps `HOME_LONG` to key `HOME` with action `LONG`
- **WHEN** the user holds `HOME_LONG` on the remote screen for 3 seconds
- **THEN** one long press of `KEYCODE_HOME` of 0.8 seconds is sent

### Requirement: A release stops a repeated command

When the Remote reports the release of a button while a `send_cmd` of the remote entity is still
repeating, the driver SHALL send nothing more of that command. A release while nothing is held or
repeated SHALL be answered "ok".

#### Scenario: Held button on the activity screen

- **GIVEN** the user holds `VOLUME_DOWN` on a screen that sends `send_cmd` with `repeat: 4` while the button is held
- **WHEN** the user lets the button go
- **THEN** no volume-down press is sent after the release reached the driver

#### Scenario: Release with nothing held

- **WHEN** the Remote sends `stop_send` to the remote entity and nothing is held
- **THEN** the result is "ok" and nothing is sent
