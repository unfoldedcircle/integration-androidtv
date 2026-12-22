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
shell command SHALL count as 5 seconds. A held button SHALL run its shell command once.

#### Scenario: Two in one sequence

- **WHEN** the Remote sends `send_cmd_sequence` with two shell commands
- **THEN** the result is "bad request" and nothing is sent

#### Scenario: One with key presses

- **WHEN** the Remote sends `send_cmd_sequence` with `HOME` and one shell command
- **THEN** the key is sent and then the command is run

#### Scenario: Held

- **WHEN** the user holds a button with a shell command for 3 seconds
- **THEN** the command is run once

### Requirement: The text of a shell command is never logged

The driver SHALL NOT write the text of a user's shell command or its output to the log at any level,
in whole or in part. It MAY log that such a command was run, its length, its duration and its exit
code. The raw messages of the Remote, which the program writes only when everything is logged at
trace, are not covered.

#### Scenario: Debug log

- **GIVEN** the log level debug
- **WHEN** a button with `ADB:settings put global example 1` is pressed and held
- **THEN** the log says that a shell command was run, and holds neither `settings` nor `example`
