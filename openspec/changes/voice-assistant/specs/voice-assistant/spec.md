# Spec Delta

## MODIFIED Requirements

### Requirement: The entity states the audio it takes

The entity SHALL state as its audio format one channel, a sample rate of 16000 Hz and signed
16-bit samples. The driver SHALL NOT convert audio.

#### Scenario: Entity options

- **WHEN** the Remote reads the voice-assistant entity
- **THEN** its audio configuration is 1 channel, 16000 Hz, signed 16-bit

### Requirement: Starting a session opens the voice search on the TV

For the command `voice_start` with a session identifier the driver SHALL answer "ok" at once.
When the session uses the search key, the driver SHALL then send the key to the TV and send the
Remote the event "ready" for that session only after the TV asked for a voice session. The
Remote sends the audio after "ready", so no audio is lost while the TV starts listening.

#### Scenario: Session starts

- **GIVEN** the driver is connected to a TV without push-to-talk
- **WHEN** the Remote sends `voice_start` with session 7
- **THEN** the result is "ok", the TV receives the search key and shows its voice search, and the Remote receives "ready" for session 7 after the TV asked for a voice session

#### Scenario: Not ready before the TV

- **GIVEN** a TV that asks for the voice session 150 ms after the search key
- **WHEN** the Remote sends `voice_start`
- **THEN** the Remote receives "ready" no earlier than that request

### Requirement: A start that cannot be served is rejected

The driver SHALL answer `voice_start` without a session identifier with "bad request", a
`voice_start` of another Remote while a session of the entity runs with "service unavailable",
and any other command to the entity with "not implemented". When there is no connection to the
TV and none is ready within 3 seconds, the start SHALL be answered "ok" and the session SHALL end
with the error "service unavailable".

#### Scenario: Not connected

- **GIVEN** the driver is not connected to the TV and cannot connect
- **WHEN** the Remote sends `voice_start`
- **THEN** the result is "ok", followed within 3 seconds by the error "service unavailable" for the session

#### Scenario: Connection being made

- **GIVEN** the Remote has just woken up and the driver is connecting to the TV
- **WHEN** the Remote sends `voice_start` and the connection is ready 800 ms later
- **THEN** the session starts on that connection and the Remote receives "ready"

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

When the TV does not ask for the voice session within 2 seconds after the search key, the driver
SHALL send the Remote the error "timeout" for the session. When the TV did not grant voice on the
connection, it SHALL send "service unavailable"; when starting fails for another reason,
"unexpected error". The first attempt after a pause SHALL NOT fail where the second succeeds.

#### Scenario: TV does not answer

- **WHEN** the TV does not ask for the voice session within 2 seconds after the search key
- **THEN** the Remote receives the error "timeout" for the session

#### Scenario: Voice not granted

- **GIVEN** a connected TV that did not grant voice
- **WHEN** the Remote sends `voice_start`
- **THEN** nothing is sent to the TV and the Remote receives the error "service unavailable"

#### Scenario: First press after a while

- **GIVEN** the TV was not used for voice for an hour
- **WHEN** the user holds the microphone button and speaks
- **THEN** the TV receives what was said, at the first attempt

#### Scenario: First press after a wake

- **GIVEN** the Remote was in standby and the driver disconnected from the TV
- **WHEN** the user wakes the Remote, holds the microphone button at once and speaks
- **THEN** the TV receives what was said, at the first attempt

### Requirement: Audio in another format is refused

A session's audio SHALL be one channel of signed 16-bit samples at 8000, 16000, 24000 or 48000
Hz, the rates the TV takes; otherwise the driver SHALL send the Remote the error "invalid audio"
and send nothing to the TV. When the Remote announces another format before its audio than at
the start, the driver SHALL end the voice session on the TV and send "invalid audio".

#### Scenario: 44.1 kHz

- **WHEN** the Remote starts a session with 44100 Hz
- **THEN** nothing is sent to the TV and the Remote receives the error "invalid audio"

#### Scenario: Stereo

- **WHEN** the Remote starts a session with two channels at 16000 Hz
- **THEN** nothing is sent to the TV and the Remote receives the error "invalid audio"

#### Scenario: 16 kHz

- **WHEN** the Remote announces one channel at 16000 Hz, signed 16-bit, as the entity asks
- **THEN** the session is not refused, and the TV is told 16000 Hz when the session begins

#### Scenario: 8 kHz

- **WHEN** the Remote starts a session with one channel at 8000 Hz, signed 16-bit
- **THEN** the TV is told 8000 Hz when the session begins, and the audio reaches it unchanged

#### Scenario: Announced format differs

- **GIVEN** a session started with 16000 Hz is open on the TV
- **WHEN** the Remote announces 8000 Hz before its audio
- **THEN** the voice session on the TV is ended and the Remote receives the error "invalid audio"

### Requirement: The audio is passed to the TV

The driver SHALL pass the audio of a session to the TV as it arrives, in the order received,
unchanged and at the sample rate it told the TV. When the Remote ends the audio, the driver SHALL
end the voice session on the TV and send the Remote the event "finished".

#### Scenario: Spoken search

- **GIVEN** a session that is ready
- **WHEN** the user says a search term and releases the microphone button
- **THEN** the TV runs the search and the Remote receives "finished"

#### Scenario: The TV hears while the user speaks

- **GIVEN** a session that is ready
- **WHEN** the Remote sends audio for 3 seconds
- **THEN** the TV receives the first audio within a fraction of a second, not after the end

## ADDED Requirements

### Requirement: Push-to-talk is used where the TV offers it

When push-to-talk is enabled for the TV, the TV granted it on the connection and the session's
sample rate is 8000 or 16000 Hz, the driver SHALL send "ready" at once and begin a push-to-talk
session on the TV, without a key, when the first audio arrives. Otherwise it SHALL use the search
key. A session that ends without audio SHALL NOT reach the TV and SHALL end with "finished".

#### Scenario: Push-to-talk

- **GIVEN** a TV with push-to-talk enabled and granted
- **WHEN** the Remote sends `voice_start` and then audio
- **THEN** the Remote receives "ready" at once, and the TV receives a push-to-talk session with the audio and no key

#### Scenario: A tap without audio

- **GIVEN** a TV with push-to-talk enabled and granted
- **WHEN** the Remote sends `voice_start` and ends the audio before any audio
- **THEN** nothing is sent to the TV and the Remote receives "finished"

#### Scenario: Option off

- **GIVEN** a TV that offers push-to-talk, with push-to-talk disabled
- **WHEN** the Remote sends `voice_start`
- **THEN** the session uses the search key

#### Scenario: A rate push-to-talk cannot take

- **GIVEN** a TV with push-to-talk enabled and granted
- **WHEN** the Remote starts a session at 24000 Hz
- **THEN** the session uses the search key

### Requirement: A rejected push-to-talk session ends with an error

When the TV reports that it cannot start a push-to-talk session, the driver SHALL send the Remote
the error "service unavailable" for the session and use the search key for the later sessions on
the same connection. The connection SHALL stay open.

#### Scenario: Assistant cannot start

- **GIVEN** a push-to-talk session is open on the TV
- **WHEN** the TV reports that it cannot start it
- **THEN** the Remote receives the error "service unavailable", the connection stays open, and the next session uses the search key

### Requirement: The TV can end a session

When the TV stops listening before the Remote ends the audio, the driver SHALL send the Remote the
event "finished" for the session and SHALL NOT pass further audio of the session to the TV.

#### Scenario: The TV stops listening

- **GIVEN** a session that is ready
- **WHEN** the TV ends the voice session while the Remote still sends audio
- **THEN** the Remote receives "finished" and no further audio reaches the TV
