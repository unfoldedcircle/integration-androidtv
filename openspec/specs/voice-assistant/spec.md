# voice-assistant Specification

## Purpose

A Remote with a microphone can pass what the user says to the voice search of the TV. This
capability defines the voice-assistant entity the driver offers for that, the course of a voice
session from the press of the microphone button to the end of the audio, and what the Remote is
told when a session cannot be completed. The feature is marked as a preview in the setup.

## Requirements

### Requirement: A TV with voice has a voice-assistant entity

The driver SHALL offer a voice-assistant entity for a TV when the option "voice" is enabled for it
and the TV has not reported that it does not support voice. The identifier of the entity SHALL be
`voice_assistant.` followed by the identifier of the TV. Its name SHALL be the name of the TV
with the text for "voice command" in the language of the Remote, in English ` Voice Command`
after the name. The entity SHALL have no optional features: it takes speech and gives no answer.

#### Scenario: Option enabled

- **GIVEN** a TV `0123456789ab` named `Living room` with the option "voice"
- **WHEN** the Remote asks for the available entities
- **THEN** the list holds a voice-assistant entity `voice_assistant.0123456789ab` whose English name is `Living room Voice Command`

#### Scenario: Option disabled

- **GIVEN** a TV without the option "voice"
- **WHEN** the Remote asks for the available entities
- **THEN** there is no voice-assistant entity for the TV

### Requirement: The entity states the audio it takes

The entity SHALL state as its audio format one channel, a sample rate of 8000 Hz and signed
16-bit samples. The driver SHALL NOT convert audio.

#### Scenario: Entity options

- **WHEN** the Remote reads the voice-assistant entity
- **THEN** its audio configuration is 1 channel, 8000 Hz, signed 16-bit

### Requirement: The state follows the TV

The state of the voice-assistant entity SHALL be `OFF` while the media-player entity of the TV is
`OFF`, `UNAVAILABLE` while it is `UNAVAILABLE`, `UNKNOWN` while it is `UNKNOWN`, and `ON` in every
other state.

#### Scenario: TV plays

- **GIVEN** the media-player entity is `PLAYING`
- **WHEN** the Remote reads the voice-assistant entity
- **THEN** its state is `ON`

#### Scenario: Connection lost

- **WHEN** the entities of the TV become unavailable
- **THEN** the voice-assistant entity is `UNAVAILABLE` too

### Requirement: Starting a session opens the voice search on the TV

For the command `voice_start` with a session identifier the driver SHALL answer "ok" at
once and then ask the TV to start a voice session. When the TV is ready, the driver SHALL send the
Remote the event "ready" for that session, after which the Remote sends the audio.

#### Scenario: Session starts

- **GIVEN** the driver is connected to the TV
- **WHEN** the Remote sends `voice_start` with session 7
- **THEN** the result is "ok", the TV shows its voice search, and the Remote receives "ready" for session 7

### Requirement: A start that cannot be served is rejected

The driver SHALL answer `voice_start` without a session identifier with "bad request", a
`voice_start` of another Remote while a session of the entity runs with "service unavailable",
and any other command to the entity with "not implemented". When there is no connection to the
TV, the start SHALL be answered "ok" and the session SHALL end at once with the error "service
unavailable".

#### Scenario: Not connected

- **GIVEN** the driver is not connected to the TV
- **WHEN** the Remote sends `voice_start`
- **THEN** the result is "ok", followed by the error "service unavailable" for the session

#### Scenario: No session identifier

- **WHEN** the Remote sends `voice_start` without a session identifier
- **THEN** the result is "bad request"

#### Scenario: A second Remote

- **GIVEN** a voice session of one Remote runs
- **WHEN** a second Remote sends `voice_start` for the same entity
- **THEN** the result is "service unavailable" and the running session continues

#### Scenario: Another command

- **WHEN** the Remote sends a command other than `voice_start` to the entity
- **THEN** the result is "not implemented"

### Requirement: A TV that does not get ready ends the session with an error

When the TV does not start the voice session within 2 seconds, the driver SHALL send the Remote
the error "timeout" for the session. When starting fails for another reason, including a voice
session that is already open on the TV, it SHALL send the error "unexpected error". The first
attempt after a pause SHALL NOT fail where the second succeeds.

#### Scenario: TV does not answer

- **WHEN** the TV does not start the voice session within 2 seconds
- **THEN** the Remote receives the error "timeout" for the session

#### Scenario: First press after a while

- **GIVEN** the TV was not used for voice for an hour
- **WHEN** the user holds the microphone button and speaks
- **THEN** the TV receives what was said, at the first attempt

### Requirement: Audio in another format is refused

When the audio the Remote announces for a session is not one channel, 8000 Hz, signed 16-bit, the
driver SHALL end the voice session on the TV and send the Remote the error "invalid audio".

#### Scenario: 16 kHz

- **WHEN** the Remote announces audio with 16000 Hz
- **THEN** the session on the TV is ended and the Remote receives the error "invalid audio"

### Requirement: Audio without a session is ignored

Audio the Remote sends for a session that does not run SHALL be ignored and SHALL NOT reach the
TV.

#### Scenario: Start failed, audio arrives

- **GIVEN** the start of session 7 ended with an error
- **WHEN** the Remote sends audio for session 7
- **THEN** nothing is sent to the TV and no further event is sent for session 7

### Requirement: The audio is passed to the TV

The driver SHALL pass the audio of a session to the TV in the order received and unchanged. When
the Remote ends the audio, the driver SHALL end the voice session on the TV and send the Remote
the event "finished".

#### Scenario: Spoken search

- **GIVEN** a session that is ready
- **WHEN** the user says a search term and releases the microphone button
- **THEN** the TV runs the search and the Remote receives "finished"

### Requirement: An interrupted audio stream ends the session

When the audio of a session ends without its regular end, the driver SHALL end the voice session
on the TV. When the Remote disconnected, nothing SHALL be sent. Otherwise the Remote SHALL
receive one event: the error "timeout" when the audio stopped arriving, and "unexpected error"
in any other case.

#### Scenario: Remote disconnects

- **WHEN** the Remote disconnects while it sends audio
- **THEN** the voice session on the TV is ended

#### Scenario: Audio stops

- **WHEN** no audio arrives any more and the session times out
- **THEN** the voice session on the TV is ended and the Remote receives the error "timeout"

### Requirement: A new start of the same Remote replaces the running session

When the Remote that started a running session sends `voice_start` for the same entity again, the
driver SHALL end the running session, including the voice session on the TV, before it starts the
new one. A TV SHALL NOT be left with an open voice session by a session the Remote gave up.

#### Scenario: Start repeated

- **GIVEN** session 7 was started and no audio followed
- **WHEN** the same Remote sends `voice_start` with session 8
- **THEN** the voice session on the TV for session 7 is ended and a new one is started for session 8
