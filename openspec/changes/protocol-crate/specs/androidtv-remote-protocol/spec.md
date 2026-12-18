# Spec Delta

## MODIFIED Requirements

### Requirement: The remote service starts with a negotiation

After the TLS connection to the remote service, the TV sends its configuration with its device
information (manufacturer, model, version) and the features it supports. The client SHALL answer
with the features it wants and the TV supports, and with its own device information. It SHALL
answer the "set active" message of the TV with the same features. The connection is usable a
settle time after "remote start", 200 ms unless the caller sets it.

#### Scenario: Connection becomes usable

- **WHEN** the client has answered configuration and "set active" and the TV sends "remote start"
- **THEN** the connection is usable after the settle time, and manufacturer and model of the TV
  are known

#### Scenario: No key at the start

- **WHEN** the TV has just sent "remote start" (a TV ignores a key sent at once)
- **THEN** the client sends no key press, app link or voice key before the settle time has passed

#### Scenario: Another settle time

- **WHEN** the caller asks for a settle time of 800 ms, or of zero
- **THEN** the connection is usable 800 ms after "remote start", or at "remote start"

### Requirement: Features are a bit set

The features SHALL be encoded as bits: ping 1, key 2, input method 4, voice 8, push-to-talk 16,
power 32, volume 64, app link 512. The client SHALL ask for ping, key, input method, power, volume
and app link, for voice when voice is enabled for the TV, and for push-to-talk only on request,
each only when the TV offers it. Whether the TV granted voice and push-to-talk SHALL be known after
the negotiation.

#### Scenario: TV without voice

- **GIVEN** voice is enabled for the TV
- **WHEN** the TV's configuration does not hold the voice bit
- **THEN** the client does not ask for voice and reports that the TV does not support it

#### Scenario: Push-to-talk not offered

- **GIVEN** push-to-talk is asked for
- **WHEN** the TV's configuration does not hold the bit 16
- **THEN** the client does not ask for push-to-talk, and a push-to-talk start is rejected without sending anything

### Requirement: A voice session is opened by the search key

To start a voice session the client SHALL send a key, `KEYCODE_SEARCH` unless another is asked
for, wait for the TV's "voice begin", which carries a session identifier, and answer it with its
own "voice begin" for that identifier. There SHALL be at most one voice session per connection; a
second start while one is open or being opened SHALL be rejected. A lost connection ends the
session.

#### Scenario: Session opened

- **WHEN** the client sends `KEYCODE_SEARCH` and the TV answers with "voice begin" for session 3
- **THEN** the client sends "voice begin" for session 3 and the session is open

#### Scenario: Second start

- **GIVEN** a voice session is open
- **WHEN** another one is started
- **THEN** the start is rejected and the open session is not affected

### Requirement: Audio is sent in pieces of limited size

Audio SHALL be sent as raw samples in "voice payload" messages, in chunks of one even size, 200
bytes unless another is chosen, without padding. Audio that does not fill a chunk SHALL wait for
more or for the end, when it is sent without an odd last byte, followed by "voice end" for the
session. A legacy mode SHALL send as androidtvremote2: wrapped pieces of at most 20480 bytes, a
shorter one filled with zeros to 8192. Audio SHALL NOT be logged.

#### Scenario: 1050 bytes

- **WHEN** 1050 bytes of audio are sent and the session is ended
- **THEN** five payloads of 200 bytes are sent, then one of 50 bytes, then "voice end"

#### Scenario: 50000 bytes

- **WHEN** 50000 bytes of audio are sent in the legacy mode
- **THEN** three payloads are sent: 20480, 20480 and 9040 bytes

#### Scenario: Short audio

- **WHEN** 3000 bytes of audio are sent in the legacy mode
- **THEN** one payload of 8192 bytes is sent, the audio followed by zero bytes

### Requirement: Apps are opened by a link

The client SHALL ask the TV to open an app with an "app link launch request". A link that starts
with a URI scheme SHALL be sent unchanged. A package identifier, which has no scheme, SHALL be
sent as `market://launch?id=` followed by the identifier. On request the client SHALL also send
the app to open the link in, the Play Store redirect and the start of playback; a field not asked
for SHALL be left out. The TV does not answer the request.

#### Scenario: Link

- **WHEN** the app link `netflix://` is sent
- **THEN** an "app link launch request" with `netflix://` is sent

#### Scenario: Package identifier

- **WHEN** the package identifier `org.jellyfin.androidtv` is sent
- **THEN** an "app link launch request" with `market://launch?id=org.jellyfin.androidtv` is sent

#### Scenario: Market link

- **WHEN** the link `market://launch?id=org.xbmc.kodi` is sent
- **THEN** an "app link launch request" with `market://launch?id=org.xbmc.kodi` is sent, without a second prefix

#### Scenario: Link with the other fields

- **WHEN** the link `https://www.youtube.com/watch?v=abc` is sent with the app `com.google.android.youtube.tv` and the start of playback
- **THEN** an "app link launch request" with that link, `package_name` `com.google.android.youtube.tv` and `start_playback` true is sent, without `redirect_to_play_store`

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

### Requirement: Messages are protobuf messages with a length prefix

On both services every message SHALL be sent as its length, encoded as a protobuf varint,
followed by the encoded message. The pairing service uses the message `OuterMessage` of
`polo.proto`; on the remote service the client sends `ClientMessage` and the TV `ServerMessage`,
both of `remotemessage.proto`. A receiver SHALL cope with messages that arrive in parts or
several at once, the split being anywhere, also inside the length.

#### Scenario: Message in two parts

- **WHEN** a message arrives split after the first byte of a two-byte length
- **THEN** it is handled once it is complete

#### Scenario: Two messages at once

- **WHEN** two messages arrive in one read
- **THEN** both are handled, in order

### Requirement: Keys are sent with a direction

A key press SHALL be sent as a "key inject" message with an Android key code and a direction:
short (press and release), start of a long press, or end of a long press. Key codes are those of
`RemoteKeyCode` in `keycodes.proto`. A key SHALL be accepted by name, with or without the
prefix `KEYCODE_` and in any case, or by number. A name that is not known SHALL be rejected
before anything is sent.

#### Scenario: Name without prefix

- **WHEN** the key `home` is sent
- **THEN** a "key inject" with `KEYCODE_HOME` and the direction short is sent

#### Scenario: Unknown name

- **WHEN** the key `KEYCODE_NOSUCHKEY` is sent
- **THEN** the client reports an invalid key and nothing is sent

### Requirement: The TV reports power, app and volume

The client SHALL take the power state from "remote start", the foreground app's package from the
input-method message with app information, and from "set volume level" the level, minimum,
maximum, mute state and volume control with the output device's id, type and name. It SHALL
report each change, but not the TV's placeholder `com.google.android.tv.remote.service` as an app.
The foreground app is only reported by a TV granted the input-method feature.

#### Scenario: App change

- **WHEN** the TV sends an input-method message with the app `com.netflix.ninja`
- **THEN** the client reports `com.netflix.ninja` as the foreground app

#### Scenario: The TV's keyboard reports

- **GIVEN** the foreground app is `com.netflix.ninja`
- **WHEN** the TV sends an input-method message with the package
  `com.google.android.tv.remote.service`
- **THEN** the foreground app stays `com.netflix.ninja`

#### Scenario: Standby

- **WHEN** the TV sends "remote start" with started false
- **THEN** the client reports the TV as off and the connection stays up

#### Scenario: Volume through a receiver

- **WHEN** the TV sends "set volume level" with level 12 of 0 to 100, variable control and the
  output device 23 of type HDMI ARC named "AV receiver"
- **THEN** the client reports that volume with the output device 23, its type and its name

#### Scenario: Volume without levels

- **WHEN** the TV sends "set volume level" with incremental control and no level, range or mute
  state
- **THEN** the client reports the volume control and the output device with level, range and
  mute state unknown, not as 0 or not muted

## ADDED Requirements

### Requirement: The TV's text field is reported

With the input-method feature granted, the client SHALL report from "start input" whether a text
field has the focus (an editor id and an input type, both not 0) with its editor information and
text, and report the keyboard shown or hidden, each text change with whether it echoes the
client's own edit, the selection, and a key from elsewhere after blind typing. Positions SHALL
count UTF-16 code units.

#### Scenario: A search field gets the focus

- **WHEN** the TV sends "start input" with the editor 7, input type 1 and the text "ab" with id 3
- **THEN** the client reports the focused field with the editor 7 and the text "ab" with id 3

#### Scenario: No field

- **WHEN** the TV sends "start input" with only a package
- **THEN** the client reports that no text field has the focus

### Requirement: Text is set through the input method

The client SHALL replace the whole text of the focused field with one "batch edit" for its editor
and the newest text id received, replacing from 0 to the current text's length in UTF-16 code
units. It SHALL run the field's action as an "editor action", or send the enter key for a field
without one, and type blind for no known field with the editor 0. Without the input-method
feature, or without a focused field for an edit, it SHALL refuse and send nothing.

#### Scenario: Replacing an emoji

- **GIVEN** the focused field 7 has the text "a😀" with id 5
- **WHEN** the text "x" is set
- **THEN** a "batch edit" for the editor 7 and the text 5 replaces 0 to 3 with "x"

#### Scenario: No field has the focus

- **WHEN** a text is set while no text field has the focus
- **THEN** the client reports an invalid request and nothing is sent

#### Scenario: A field without an action

- **GIVEN** the focused field has no enter action
- **WHEN** its action is run
- **THEN** a short press of `KEYCODE_ENTER` is sent

### Requirement: Volume requests name the TV's output device

The client SHALL set the volume level, the mute state or both with "set volume level", and step
the volume (raise, lower, toggle mute) with "adjust volume level", each naming the output device
of the volume the TV reported last, since the TV ignores a request for another device. Before the
TV reported a volume, or without the volume feature granted, the client SHALL refuse the request
and send nothing.

#### Scenario: Level for the current output device

- **GIVEN** the TV reported its volume with the output device 23
- **WHEN** the level 30 is set
- **THEN** a "set volume level" with the device 23, the level 30 and no mute state is sent

#### Scenario: No volume reported yet

- **WHEN** a volume step is asked for before the TV reported its volume
- **THEN** the client reports an invalid request and nothing is sent

### Requirement: The audio format is stated when the session begins

The client's "voice begin" SHALL state the sample rate, mono (16) and 16-bit (2). The rate SHALL
be 8000, 12000, 16000, 24000 or 48000 Hz, 16000 unless another is chosen; any other, 44100 and
32000 in particular, SHALL be refused before anything is sent. The legacy mode SHALL state no
format, which the TV takes as 8000 Hz.

#### Scenario: Default format

- **WHEN** the TV asks for session 1 after the search key
- **THEN** the client's "voice begin" for session 1 states 16000 Hz, mono and 16-bit

#### Scenario: 44.1 kHz

- **WHEN** a voice configuration with 44100 Hz is made
- **THEN** it is refused as an invalid request

### Requirement: The TV can end the voice session

A "voice payload" from the TV SHALL be read as "voice end" for the session it names: the TV stopped
listening. When it names the open session, the client SHALL close it, drop its pending audio,
tell its caller, send no "voice end" and refuse further audio for it.

#### Scenario: TV stops listening

- **GIVEN** voice session 4 is open
- **WHEN** the TV sends a "voice payload" that holds "voice end" for session 4
- **THEN** the caller is told that the TV ended session 4, and audio for session 4 is refused

### Requirement: A voice session nobody started is declined

When the TV asks for a voice session while no start waits for one, the client SHALL decline it
with "voice end" for that session and tell its caller. A request while a session is open SHALL be
told and not answered; a request for session 0 SHALL NOT be answered.

#### Scenario: An app on the TV records

- **GIVEN** no voice start waits
- **WHEN** the TV sends "voice begin" for session 3
- **THEN** the client sends "voice end" for session 3

### Requirement: Push-to-talk begins a session without a key

When push-to-talk was granted and is asked for, the client SHALL begin a voice session of its own,
with a negative identifier (-1, then -2, …) and without a key, at 8000 or 16000 Hz. Error code 8
from the TV SHALL end that session and leave the connection open.

#### Scenario: Push-to-talk

- **GIVEN** the TV granted push-to-talk
- **WHEN** a push-to-talk session is started
- **THEN** the client sends "voice begin" for session -1 and no key, and the session is open

#### Scenario: Assistant cannot start

- **GIVEN** push-to-talk session -1 is open
- **WHEN** the TV sends error code 8
- **THEN** the session ends, the caller is told, and the connection stays open

### Requirement: Errors of the TV are read by their code

The client SHALL read the TV's error report as an error code and tell its caller the code by name
(for example `INVALID_ARGUMENT`) and the kind of message it is about. It SHALL NOT send ping
requests, and SHALL ask only for features the TV offers: the TV answers both with an error and
closes the connection.

#### Scenario: Invalid argument

- **WHEN** the TV sends an error with code 7 about a "voice begin"
- **THEN** the caller is told `INVALID_ARGUMENT` about `voice_begin`

### Requirement: A session can be closed gracefully

The crate SHALL let its caller close a session gracefully: the messages already handed over are
written, the TV gets the TLS close message, and what the TV still sends is read until it closes
its side, each step within one second. Dropping the session SHALL still end the connection at
once.

#### Scenario: The last key reaches the TV

- **WHEN** the caller sends a key and closes the session while the TV still sends a message
- **THEN** the TV reads the key
- **AND** the connection ends with the TLS close message, not with a reset
