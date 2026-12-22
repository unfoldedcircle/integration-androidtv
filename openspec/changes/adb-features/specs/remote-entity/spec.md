# Spec Delta

## ADDED Requirements

### Requirement: A user can run a shell command on a TV with ADB

For a TV with ADB, a command name of `send_cmd` or `send_cmd_sequence` that starts with `ADB:`, in
any case, SHALL be run by the shell of the TV: the text after the colon, as it was written. This comes
before the order in which every other command name is resolved. For a TV without ADB the driver SHALL
answer "bad request" and send nothing.

#### Scenario: A command from a button

- **GIVEN** a TV with ADB connected
- **WHEN** the Remote sends `send_cmd` with `command: "ADB:input keyevent 26"`
- **THEN** the TV runs `input keyevent 26` in its shell

#### Scenario: Without ADB

- **GIVEN** a TV without ADB
- **WHEN** the Remote sends `send_cmd` with `command: "ADB:reboot"`
- **THEN** the result is "bad request"

### Requirement: The result of a shell command

The driver SHALL answer a shell command with "ok" when it ended with the exit code 0, with an error
that names the exit code when it ended with another, with "timeout" when it did not end within 5
seconds, and with "service unavailable" when ADB is not connected. It SHALL throw the output away.

#### Scenario: The command fails

- **WHEN** a shell command ends with the exit code 127
- **THEN** the result is an error whose message holds 127

#### Scenario: The command does not end

- **WHEN** a shell command runs longer than 5 seconds
- **THEN** the result is "timeout" and the driver closes the command

#### Scenario: ADB not connected

- **GIVEN** a TV with ADB whose ADB does not answer
- **WHEN** the Remote sends a shell command
- **THEN** the result is "service unavailable" and nothing is sent

### Requirement: Shell commands are bounded

The driver SHALL answer "bad request" and send nothing for a shell command without a text, with more
than 1000 characters or with a NUL character. In the limit of 8 seconds for a remote command, each
shell command SHALL count as 5 seconds. A held button SHALL run its shell command once, also when the
Remote sends a tap before it reports the held button, and SHALL be answered when the command was sent,
or at once when it waits behind another command.

#### Scenario: Two in one sequence

- **WHEN** the Remote sends `send_cmd_sequence` with two shell commands
- **THEN** the result is "bad request" and nothing is sent

#### Scenario: One with key presses

- **WHEN** the Remote sends `send_cmd_sequence` with `HOME` and one shell command
- **THEN** the key is sent and then the command is run

#### Scenario: Held

- **WHEN** the user holds a button with a shell command for 3 seconds
- **THEN** the command is run once

#### Scenario: Held, with a tap before

- **WHEN** the Remote sends `send_cmd` with a shell command and reports the same button as held 0.6 seconds later
- **THEN** the command is run once

#### Scenario: Held, with a gap

- **GIVEN** a held button whose shell command ended 2 seconds ago
- **WHEN** no sign of the button arrives for 0.4 seconds, or another command of the TV arrives, and the button is then still held
- **THEN** the command is not run again

#### Scenario: Released and held again

- **GIVEN** a held button whose shell command ended 2 seconds ago
- **WHEN** the user releases the button and holds it again
- **THEN** the command is run again

### Requirement: Shell commands are in the log

The driver SHALL log the text of a user's shell command, its duration and its exit code at debug. A
shell command that failed, had no answer or was refused SHALL be logged at info, with its text, the
reason and at most 200 characters of what the TV wrote. The output of a command that ended with the
exit code 0 SHALL NOT be logged. The same shell command refused again within 2 seconds MAY be logged at
debug only.

#### Scenario: A command that fails

- **GIVEN** the log level info
- **WHEN** a button with `ADB:setings list global` is pressed and the TV answers that `setings` is not found
- **THEN** the log holds the text `setings list global`, the exit code and the TV's error text

#### Scenario: A command that works

- **GIVEN** the log level debug
- **WHEN** a button with `ADB:settings get global device_name` is pressed
- **THEN** the log holds the text of the command and its duration, and not what the TV answered
