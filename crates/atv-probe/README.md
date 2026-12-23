# atv-probe

A small command line tool that tests whether an Android TV works with the protocol client and the
Google Cast client of the Rust driver, an NVIDIA SHIELD with the client of its own remote
service, and the ADB service of a TV with the driver's ADB client. It exists for devices the maintainers do not have: older TVs in particular, where it
is not known whether the TLS library of the driver can talk to them at all.

It prints a report that can be pasted into an issue. The report contains no keys and no pairing
code, and shortens the MAC address.

## Get it

Prebuilt binaries for Linux (x86-64, arm64) and Windows (x86-64) are attached to the `atv-probe`
pre-releases of
[integration-androidtv](https://github.com/unfoldedcircle/integration-androidtv/releases).
Unpack the archive and run `atv-probe` in a terminal from the unpacked folder. Nothing is
installed.

- Windows: run `atv-probe.exe` in PowerShell or the command prompt.
- macOS: there is no prebuilt binary at the moment; build it as described below.

To build it yourself, with Rust and a C compiler installed:

```shell
cargo build --release -p atv-probe
```

## What you need

Only the TV and a computer in the same network. `atv-probe` pairs with the TV itself and creates
its own identity for that; nothing from an existing installation of the integration is needed.

## Use

The TV has to be switched on and in the same network.

```shell
atv-probe discover                 # find TVs
atv-probe tls 192.168.1.20         # what TLS negotiates; does not pair, stores nothing
atv-probe pair 192.168.1.20        # pair; enter the code the TV shows
atv-probe connect 192.168.1.20     # what the TV supports; watches power, app and volume for 20 s
atv-probe key 192.168.1.20 HOME    # send a key press
atv-probe key 192.168.1.20 DPAD_CENTER --long          # a long press of 0.8 s
atv-probe key 192.168.1.20 VOLUME_DOWN --hold 3000     # a long press of 3 s; see below
atv-probe app 192.168.1.20 https://www.youtube.com   # open YouTube by its link; see below
atv-probe volume 192.168.1.20      # the volume and the output device the TV reports; see below
atv-probe keys 192.168.1.20        # send what you type as key presses until Ctrl+C; see below
atv-probe text 192.168.1.20 "big buck bunny" --submit   # type into the focused text field; see below
atv-probe voice 192.168.1.20 search.wav   # a spoken search; see below
atv-probe cast 192.168.1.20        # the Google Cast receiver; needs no pairing; see below
atv-probe shield info 192.168.1.20 # an NVIDIA SHIELD's own remote service; see below
atv-probe adb info 192.168.1.20    # the ADB service (network debugging); optional, see below
```

`pair` creates a client identity and stores it in `atv-probe-cert.pem` and `atv-probe-key.pem` in
the current directory; the later commands use it. The key file is secret; delete both files when done, and remove "atv-probe" from the
paired remotes on the TV if it lists them.

Add `-v` to see protocol details.

`tls` also tries the remote service with the temporary identity, which the TV does not know, and
prints how the TV refuses it, for example `TLS alert CertificateUnknown`. The driver treats such an
alert as "pairing needed", so this line is especially useful in a report.

### The first key after connecting

The TV says "remote start" when the connection is set up, but a Chromecast HD ignores a key that
arrives right then: keys sent 0 or 7 ms after it were lost, keys sent 50 ms or more after it
arrived. So `connect`, `key`, `keys`, `app`, `voice` and `volume` wait 100 ms after "remote start" before the first
message. `--settle <ms>` (0 to 5000) changes that wait:

```shell
atv-probe key 192.168.1.20 DPAD_RIGHT --settle 0      # as soon as the TV says "remote start"
atv-probe key 192.168.1.20 DPAD_RIGHT --settle 50
atv-probe key 192.168.1.20 DPAD_RIGHT --settle 1000
```

Please report the smallest value at which the key works every time (try each value three times),
and whether 100 ms is not enough on your device. The driver takes the wait from the device profile
of the TV (`settle_ms`, see [command mapping](../../docs/command_mapping.md)), and waits the same
100 ms for a TV whose profile sets none.

### Holding a key

`key --hold <ms>` holds the key as one native long press of the protocol: it sends the start of
the long press, waits the given milliseconds (1 to 10000), then sends its end, and prints when it
sent each. `--long` is the same as `--hold 800`, the long press of the driver; the two cannot be
given together.

```text
sent KEYCODE_MEDIA_FAST_FORWARD (90) as a long press
  START_LONG sent at      2 ms
  END_LONG   sent at   3004 ms
  held for            3002 ms
```

It answers two questions about a TV without the driver: whether the TV keeps acting after the end
of a long press, and whether a held key speeds up as with the TV's own remote
([#98](https://github.com/unfoldedcircle/integration-androidtv/issues/98)). Please report, with
the make, model and Android version of the TV:

1. **Seek:** start a video in YouTube, then hold `MEDIA_FAST_FORWARD` for 1, 3 and 6 seconds
   (`--hold 1000`, `--hold 3000`, `--hold 6000`). Does the seek speed up the longer it is held,
   as with the TV's own remote? Does it stop at the end?
2. **After-run:** hold `VOLUME_DOWN` for 1, 3 and 6 seconds, with the TV's own speakers and, if
   there is one, with an AV receiver over HDMI-CEC. Note how long the volume keeps falling after
   the `END_LONG` line was printed.
3. **Long-press menu:** hold `DPAD_CENTER` on an app tile for 1 second: does the tile's long-press
   menu open? If it does not, try longer holds and note the shortest that works.

### A spoken search

`voice` sends the audio of a WAV file to the TV as a voice search, the way a microphone would, and
reports for each attempt what was sent and how the TV reacted. It is meant to find out what makes
voice reliable on a device.

By default it follows the maintainers' analysis of the TV's Android TV Remote Service 7.1
(December 2026, not yet tested on a TV): the search key; when
the TV asks for a voice session, "voice begin" with 16 kHz, mono and 16-bit set explicitly; then
the raw audio in chunks of 200 bytes (6.25 ms), one chunk per 6.25 ms; then "voice end". The TV
may end the session itself when it stops listening; the probe then stops sending.

`--legacy` sends as androidtvremote2 and the Python driver do, for comparison: no audio format in
"voice begin" (the TV assumes 8 kHz), the whole file at once, wrapped in messages of 8 to 20 KB.

The file must be PCM with 16-bit samples, mono or stereo. Stereo is mixed to mono, and a sample
rate that is an integer factor away from the chosen one is converted (8 or 48 kHz files work for
16 kHz); 44.1 kHz, 22.05 kHz, 8-bit and compressed files are refused with a hint. To record or
convert one:

```shell
say -o search.wav --data-format=LEI16@16000 "YouTube"                   # macOS, spoken by the computer
ffmpeg -i recording.m4a -ar 16000 -ac 1 -c:a pcm_s16le search.wav      # from a recording
sox recording.wav -r 16000 -c 1 -b 16 -e signed-integer search.wav
```

The TV needs to offer voice (not every model does). The audio is not stored or logged.

| Option | Default | What it does |
|---|---|---|
| `--rate <Hz>` | 16000 | The sample rate the TV is told: 8000, 12000, 16000, 24000 or 48000. 44100 and 32000 are refused: they probably crash the TV's remote service. |
| `--chunk <bytes>` | 200 | Audio bytes per message, even, 2 to 20480. |
| `--pace realtime\|fast` | realtime | One chunk per its duration, as a microphone; or all at once. |
| `--legacy` | | androidtvremote2's way, see above. Not with `--rate`, `--chunk`, `--pace`, `--tail`. |
| `--voice-key search\|assist\|voice-assist` | search | The key that opens the assistant: `KEYCODE_SEARCH` (84), `KEYCODE_ASSIST` (219) or `KEYCODE_VOICE_ASSIST` (231). (Not `--key`: that is the identity's key file.) |
| `--ptt` | | Push-to-talk instead of a key: the probe begins a session of its own (a negative id), without a key press. Only if the TV offers it (`push-to-talk offered` in the report; a TV offers it only while Google's assistant is its default). 8000 or 16000 Hz only. |
| `--home` | | Press HOME and wait 2 s before each attempt, in case a voice search was left open. |
| `--wait <ms>` | 2000 | How long the TV may take to ask for the session after the key. |
| `--repeat <n>` | 1 | Attempts on one connection, with a summary at the end. |
| `--pause <ms>` | 3000 | Pause between attempts. |
| `--tail <ms>` | 0 | After the file, keep the microphone open: silence in real time for at most this long, or until the TV ends the session. 0 ends the session right after the file. |

The report starts with what the TV offers, including `push-to-talk`, its `voice codecs` and the
version of its remote service (`remote service`), then for each attempt, with the milliseconds
since the attempt started:

```text
voice: 16000 Hz, raw, 200-byte chunks (6.25 ms), in real time; started by KEYCODE_SEARCH (84)
attempt 1 of 3
  [     0 ms] KEYCODE_SEARCH (84) sent
  [   435 ms] voice session 1 began, 435 ms after the key
  [   435 ms] session 1: the app recording is com.google.android.katniss
  [  1690 ms] voice end sent, 1255 ms after the begin
  [  1690 ms] sent about 101 message(s), 20064 bytes, 0.63 s of audio at 16000 Hz
…
summary of 3 attempt(s): 2 began, 1 did not; ended by the TV 1, by the client 1, push-to-talk rejected 0
  begin after the key: 435 ms, -, 512 ms
```

Other lines say when the TV ended a session (`field 31`), asked for a session nobody started
(the probe declines it), could not start push-to-talk (error 8), or reported an error by name, for
example `INVALID_ARGUMENT (7) about voice_begin`.

#### What to try, and what to report

Run these in this order and note for each whether the TV showed and ran the search, and whether
the spoken words were recognised:

```shell
atv-probe connect <host>                                        # push-to-talk offered? remote service version?
atv-probe voice <host> search.wav --repeat 5 --pause 5000       # the new way
atv-probe voice <host> search.wav --repeat 5 --pause 5000 --legacy   # the old way, to compare
atv-probe voice <host> search.wav --repeat 5 --pause 5000 --home     # a search left open?
atv-probe voice <host> search.wav --repeat 3 --tail 8000        # does the TV end the session itself?
atv-probe voice <host> search.wav --ptt --repeat 3              # only if push-to-talk is offered
```

If the new way fails where the old one works, try `--rate 8000` (an older remote service may
ignore the rate) and `--voice-key assist`. Please send the whole output of each run with the
make, model and Android version of the TV, and what the TV showed.

### Interactive keys

`keys` connects once and then sends every key typed on the keyboard to the TV as a key press,
until **Ctrl+C** or **Ctrl+D**. It prints a short legend at the start, each key it sends
(`→ DPAD_UP`), and what the TV reports meanwhile (`← power off`, `← app com.google.android.youtube.tv`,
`← volume 12 (range 0 to 100)`, errors of the TV). A key the table below does not map is printed as
`not mapped: <key>` and nothing is sent.

```text
→ DPAD_DOWN
→ DPAD_CENTER
← app com.google.android.youtube.tv
→ Y
→ T with SHIFT_LEFT held
not mapped: Ctrl+X
```

Holding a key sends the terminal's key repeats, each as a short press: a held arrow key moves on,
as with the TV's remote, at the repeat rate of the computer. The terminal is in raw mode while the
command runs and is restored when it ends, also after an error or a lost connection.

| Keyboard | TV key |
|---|---|
| ↑ ↓ ← → | `DPAD_UP`, `DPAD_DOWN`, `DPAD_LEFT`, `DPAD_RIGHT` |
| Enter | `DPAD_CENTER` |
| Esc | `BACK` |
| Backspace, Delete | `DEL`, `FORWARD_DEL` |
| Tab (Shift+Tab: with Shift held) | `TAB` |
| Home, End, Insert | `HOME`, `MENU`, `CAPTIONS` |
| Page Up, Page Down | `CHANNEL_UP`, `CHANNEL_DOWN` |
| `a`–`z`, `0`–`9`, space | `A`–`Z`, `0`–`9`, `SPACE` |
| `,` `.` `-` `=` `/` `\` `;` `'` `` ` `` `[` `]` | `COMMA`, `PERIOD`, `MINUS`, `EQUALS`, `SLASH`, `BACKSLASH`, `SEMICOLON`, `APOSTROPHE`, `GRAVE`, `LEFT_BRACKET`, `RIGHT_BRACKET` |
| `*` `+` `#` `@` | `STAR`, `PLUS`, `POUND`, `AT` |
| `A`–`Z` | the letter with `SHIFT_LEFT` held |
| `!` `$` `%` `^` `&` `(` `)` | `1`, `4`, `5`, `6`, `7`, `9`, `0` with `SHIFT_LEFT` held |
| `_` `:` `"` `<` `>` `?` `{` `}` `\|` `~` | `MINUS`, `SEMICOLON`, `APOSTROPHE`, `COMMA`, `PERIOD`, `SLASH`, `LEFT_BRACKET`, `RIGHT_BRACKET`, `BACKSLASH`, `GRAVE` with `SHIFT_LEFT` held |
| F1, F2, F3 | `SETTINGS`, `INFO`, `GUIDE` |
| F4, F5, F6 | `SEARCH`, `ASSIST`, `TV_INPUT` |
| F7, F8, F9 | `MEDIA_PREVIOUS`, `MEDIA_PLAY_PAUSE`, `MEDIA_NEXT` |
| F10, F11, F12 | `VOLUME_MUTE`, `VOLUME_DOWN`, `VOLUME_UP` |
| Shift+F1 to Shift+F4 | `PROG_RED`, `PROG_GREEN`, `PROG_YELLOW`, `PROG_BLUE` |
| Shift+F7, Shift+F8, Shift+F9 | `MEDIA_REWIND`, `MEDIA_STOP`, `MEDIA_FAST_FORWARD` |
| Ctrl+C, Ctrl+D | end the command |

- The function keys follow a laptop's media row: F7 to F12 media and volume, F4 search and F5
  dictation (the assistant) as on a Mac. On a Mac, hold Fn for a function key, or turn on "Use F1,
  F2, etc. keys as standard function keys". A terminal may keep some function keys for itself (F1
  help, F10 menu, F11 full screen): change its settings, or use another terminal.
- Characters follow the TV's keyboard layout, which is a US layout: `!` is Shift+1 there. A
  character the TV has no key for (`ä`, `€`) is not mapped. Holding Shift around a key (the start
  and the end of a long press of `SHIFT_LEFT`) is not tested on a TV yet; please report whether a
  search field gets upper-case letters and `!`.
- Other combinations with Ctrl or Alt are not mapped. `q` is the letter Q, not the end.
- In a text field of the TV, characters go through the TV's input method instead: see
  [Text input](#text-input). `--ime-mode off` keeps the table above everywhere.

### Text input

In a text field the TV's on-screen keyboard takes the key presses: the D-pad moves over the
keyboard, letters do nothing. Text has to go through the TV's input method, which `keys` and
`text` do.

**What the TV reports**, printed by `keys` and `text`:

```text
← text field: hint "Search", input type 0x1 (text), enter action 3 (search), text "", app com.google.android.youtube.tv
← keyboard shown
→ set text "c"
← text "c" (this client's edit)
← text "cat" (changed on the TV)
← no text field
← a key came from elsewhere: the text on the TV may have changed
```

- **text field:** the field that has the focus: its hint and label, its input type (text,
  number, password, …), the action of its enter key (go, search, send, next, done, previous, a
  custom one, or `no enter action`), its text and its app. A password is printed as dots.
- **text:** the field's text as the TV confirms it: `this client's edit` is the TV's echo of
  what the probe set, `changed on the TV` is typed elsewhere.
- **keyboard shown / hidden**, and `no text field` when the focus left the field.

**`keys` and its modes.** `--ime-mode` chooses how characters reach the TV's text input;
**Ctrl+T** switches to the next mode while the command runs and prints it. Arrows, Esc and the
function keys stay key presses in every mode, so the D-pad still moves.

| Mode | In a focused field | Keyboard shown, no field known | Otherwise |
|---|---|---|---|
| `text` (default) | The probe keeps the field's text (starting from the TV's) and sets the whole text after each key; Backspace deletes, Enter runs the field's action | Typed blind | Key presses |
| `type` | Typed blind; Enter runs the field's action | Typed blind | Typed blind |
| `key` | Each character as an input-method key (no Shift: upper case is not mapped); Backspace `DEL`, Enter `ENTER` | The same | Key presses |
| `off` | Key presses | Key presses | Key presses |

"Typed blind" sends the text for no known field, which the TV types as key events; Backspace is
the input-method key `DEL`. It is meant for a keyboard that shows without the TV reporting its
field. A field without an enter action gets the `ENTER` key instead of an action.

```shell
atv-probe keys 192.168.1.20                     # text mode
atv-probe keys 192.168.1.20 --ime-mode key      # compare: input-method keys
atv-probe text 192.168.1.20 "big buck bunny" --submit
```

**`text <host> <TEXT>`** waits for a focused text field (10 s, `--wait <s>`), sets its text and
prints what the TV confirms within 3 s; `--submit` then runs the field's action (for example the
search) and prints what the TV reports. Without a field it ends with `open a search field on the
TV first`.

#### What to report

With the make, model and Android version of the TV, for each field you try (the search of
YouTube or another app, the TV's own search, a login or password field):

1. the `← text field:` line the probe printed (it shows no password);
2. per mode (`text`, `type`, `key`): whether the text appeared in the field, and whether the TV
   confirmed it (`this client's edit`);
3. upper case, `é`, `ü` and an emoji: did they arrive as typed?
4. Backspace, and Enter: which action ran (did the search start?);
5. typing fast: does the text stay right?
6. when the keyboard shows but no `text field` line appears: does `text` mode type blind, and does
   a key of the TV's own remote print `a key came from elsewhere`?

### Volume

`volume` shows the volume the TV reports through the remote protocol, with the output device it
plays on, and sends the volume requests of the protocol: a level, mute, or a step. It is meant to
find out what a TV takes before the driver uses these requests, in particular when the sound goes
to an AV receiver or a soundbar.

```shell
atv-probe volume 192.168.1.20                       # what the TV reports, then end
atv-probe volume 192.168.1.20 --watch 60            # and every change for 60 s
atv-probe volume 192.168.1.20 --set 10              # level 10, in the TV's units
atv-probe volume 192.168.1.20 --mute on             # or --mute off; --set 10 --mute off sends both at once
atv-probe volume 192.168.1.20 --adjust up --times 3 # three steps up, 0.3 s apart
atv-probe volume 192.168.1.20 --adjust down
atv-probe volume 192.168.1.20 --adjust mute         # toggles mute
```

It prints the volume line once at the start, after each request, and on each change, with the
seconds since the start:

```text
[   0.0 s] volume 20 (range 0 to 50), muted no, control variable; output device 7, type 10 (HDMI ARC), name "AV receiver"
[   0.0 s] sent set volume: level 35, muted yes
[   0.0 s] volume 35 (range 0 to 50), muted yes, control variable; output device 7, type 10 (HDMI ARC), name "AV receiver"
```

- **level, range:** the level and the minimum and maximum, in the TV's own units (not percent).
- **control:** `variable` (a level can be set), `incremental` (up and down only; the TV sends no
  level, range or mute state, shown as `not reported`), `none` (the volume cannot be changed, also printed when the TV does not
  say), or `unknown (<n>)`.
- **output device:** its id, its type as Android numbers it (2 built-in speaker, 9 HDMI, 10 HDMI
  ARC, 29 HDMI eARC, …) and its name. Each request names this device; the TV ignores a request
  for another one. Without a volume report the probe sends nothing and says why.

After each request the probe waits up to 3 s for the TV's next volume report and prints it; when
none comes it prints `no change reported within 3 s: the TV may ignore it`. A level outside the
reported range, or a level for a control that is not `variable`, is noted and sent anyway: what the
TV does with it is the question. Mind the loudness of a level you set.

#### What to report

With the make, model and Android version of the TV, for each sound output you can try (the TV's
speakers, a soundbar or receiver over HDMI ARC or eARC, an AV receiver controlled through CEC):

1. the volume line of `atv-probe volume <host>`;
2. `--set` with a level in the range and one outside it, `--mute on`, `--mute off`,
   `--adjust up --times 3`, `--adjust down` and `--adjust mute`: whether the TV (or the receiver)
   changed, and the line the probe printed after each;
3. `--watch 30` while changing the volume with the TV's own remote: which lines appear.

### App launch

`app` opens an app, prints exactly what it sent, and then for a few seconds the app the TV reports
in the foreground, with every change, so that you see which app opened.

The protocol opens apps only by a **link**; there is no "start this package" message. What you
give is sent like this:

| You give | Sent as link | What the TV does |
|---|---|---|
| A link the app handles: `https://www.youtube.com`, `netflix://`, `plex://` | unchanged | Opens the app that handles the link: this is how the driver opens its built-in apps |
| A package identifier: `com.google.android.youtube.tv` | `market://launch?id=com.google.android.youtube.tv` | The TV's Play Store handles the link. Depending on the device and its Play Store version it opens the app, or **shows the app's store page with "Open"** |
| Any other link: `market://details?id=…`, a deep link | unchanged | Whatever app handles that link |

To open an app directly, give a link it handles. The driver's links for its built-in apps:

```shell
atv-probe app 192.168.1.20 https://www.youtube.com          # YouTube
atv-probe app 192.168.1.20 netflix://                       # Netflix
atv-probe app 192.168.1.20 https://app.primevideo.com       # Prime Video
atv-probe app 192.168.1.20 plex://                          # Plex
atv-probe app 192.168.1.20 "https://www.youtube.com/watch?v=aqz-KE-bpKQ"   # a YouTube video
atv-probe app 192.168.1.20 com.google.android.youtube.tv    # by package: may show the store page
```

```text
app before: com.google.android.apps.tv.launcherx
→ app link launch request
    app_link                "https://www.youtube.com"
    package_name            not sent
    redirect_to_play_store  not sent
    start_playback          not sent
waiting 5 s for the app the TV reports …
[   0.8 s] ← app com.google.android.youtube.tv
app after 5 s: com.google.android.youtube.tv
```

`not sent` means the field was left out of the request. The TV does not answer the request: the
app lines are all there is. When the app that opens is already in the foreground, no change is
reported.

#### Experiments: the request's other fields

The request has three more fields that the driver does not send. Nobody knows yet what each TV
does with them; these options set them to find out:

- `--package <PACKAGE>`: open the link in this app. The TV ignores it when the app is not
  installed.
- `--play-store` (needs `--package`): when that app is not installed, open its Play Store page
  instead; otherwise nothing happens.
- `--start-playback`: ask the app to start playing what the link names.
- `--dpad-up`: send a short `DPAD_UP` press right before the link, for example to wake the TV or
  dismiss the screensaver.
- `--full`: all four: the package is the app itself when you give a package identifier (a link
  needs `--package`), both flags set, the `DPAD_UP` press first.
- `--wait <s>`: how long to print the app the TV reports, 5 s by default, 0 to end at once.

```shell
# 1. A video link alone, then in the YouTube app with playback: does it start playing?
atv-probe app 192.168.1.20 "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
atv-probe app 192.168.1.20 "https://www.youtube.com/watch?v=aqz-KE-bpKQ" \
    --package com.google.android.youtube.tv --start-playback
# 2. A package identifier alone, then with the package field set: app or store page?
atv-probe app 192.168.1.20 com.google.android.youtube.tv
atv-probe app 192.168.1.20 com.google.android.youtube.tv --package com.google.android.youtube.tv
atv-probe app 192.168.1.20 com.google.android.youtube.tv --full
# 3. An app that is not installed, without and with --play-store
atv-probe app 192.168.1.20 org.videolan.vlc --package org.videolan.vlc
atv-probe app 192.168.1.20 org.videolan.vlc --package org.videolan.vlc --play-store
# 4. With the screensaver running: the link alone, then with --dpad-up
atv-probe app 192.168.1.20 https://www.youtube.com
atv-probe app 192.168.1.20 https://www.youtube.com --dpad-up
```

#### What to report

With the make, model and Android version of the TV, for each experiment above (choose an app that
is not installed for the third):

1. the lines the probe printed;
2. which app opened, and on which screen (the video, the app's start screen, the Play Store);
   for a package identifier, whether `--package` makes it open the app instead of the store page;
3. whether playback started by itself, with and without `--start-playback`;
4. what `--play-store` did for an app that is not installed, and what happened without it;
5. with the TV's screensaver running: whether the link opens with and without `--dpad-up`.

### Google Cast

`cast` connects to the Google Cast receiver of the device (port 8009) the way the driver does:
TLS without a client certificate, then the receiver's status and the media status of the app that
plays. It needs no pairing and stores nothing. It only reads, and on request seeks or sets the
volume: it never starts, loads or stops an app.

```shell
atv-probe cast 192.168.1.20                  # watch for 20 s
atv-probe cast 192.168.1.20 --watch 600      # watch for 10 minutes
atv-probe cast 192.168.1.20 --seek 120       # seek what plays to 2:00
atv-probe cast 192.168.1.20 --volume 30      # volume 30 % (level 0.30)
atv-probe cast 192.168.1.20 --mute on        # or --mute off
```

It prints:

- what TLS negotiated: protocol, cipher suite, and whether the receiver asked for a client
  certificate (none is sent);
- on every change, with the seconds since the start: the receiver status (app id and name,
  whether the app lists the media namespace, standby, active input, volume level, mute, control
  type, step) and the media status of the app (player state, position, duration, title, artist,
  album, metadata type, and of the first image its host and path only);
- the result of `--volume`, `--mute` and `--seek`, in this order; `--seek` waits up to 10 s for
  the app's media status first;
- how the connection ended, with its kind (`Lost`, `Unreachable`, `Protocol`, `Closed`).

Nothing else of a message is printed: no image query (it can hold a token), no `contentId`, no
`customData`, no session id. A value the device does not report is printed as `not reported`.
`-v` adds the message types and sizes, not their content.

The app count of a receiver status is not printed: the client keeps the first app only.

#### The device checks

What the maintainers check with `cast` before the driver uses the client (change `cast-client`,
tasks phase 8), and what to look at. The output below is from the simulated receiver of the tests;
a device prints its own values.

1. **TLS and the receiver status:** `atv-probe cast <host>`.

   ```text
   atv-probe 0.7.0 — Google Cast report for 192.168.1.20
   port 8009: TLS handshake ok
     protocol        TLSv1_3
     cipher suite    TLS13_AES_256_GCM_SHA384
     client cert     none sent; the receiver did not ask for one
   [   0.1 s] connected: the receiver sent its status
   [   0.1 s] receiver: app "CC1AD845" "Default Media Receiver" (lists the media namespace)
   [   0.1 s]   standby no, active input yes
   [   0.1 s]   volume level 0.50, muted no, control type attenuation, step 0.05
   [   0.1 s] media: none
   [   0.1 s] watching for 20 s; use the device's own remote to change app, playback or volume …
   [   0.2 s] media: PAUSED, position 42.0 s, duration 600.0 s
   [   0.2 s]   title "A Film", artist not reported, album not reported, type movie
   [   0.2 s]   image img.example.com/poster.jpg (1 of 1)
   [  20.1 s] still connected after 20 s; closing
   [  20.1 s] ended: the connection was closed (kind Closed)
   ```

2. **Media of the apps:** start YouTube, Netflix, Plex, Spotify and one more from the launcher,
   play something, run `atv-probe cast <host>` and note which `media:` lines and fields appear.
   Compare with a session cast from a phone. An app without the media namespace shows
   `does not list the media namespace` and `media: none`.
3. **Passive only:** run `cast` while a video plays: it keeps playing, no app starts or stops.
4. **App switch:** during `--watch 60` switch from one playing app to another. After the
   `receiver: app …` line of the new app no `media:` line of the first app may follow; the new
   app's media starts with `media: none` or a line ending in `(a new session)`.
5. **Seek:** `--seek 120` while playing and while paused, in two apps.

   ```text
   [   0.2 s] seek to 120.0 s: ok
   [   0.3 s] media: PAUSED, position 120.0 s, duration 600.0 s
   ```

   A paused video must stay `PAUSED`. Without a media session:
   `seek to 120.0 s: failed: nothing plays on the Cast receiver that could be sought (kind NoMediaSession)`.
6. **Volume and mute:** `--volume 30`, `--mute on`, `--mute off`; note whether the TV (or the
   HDMI-CEC device) changes, and the `control type` of the receiver line (`fixed` is of interest).

   ```text
   [   0.1 s]   volume level 0.30, muted no, control type attenuation, step 0.05
   [   0.1 s] volume 30 % (level 0.30): ok
   ```

   A refusal prints `failed: the Cast receiver refused the request: … (kind Refused)`.
7. **Standby:** put the device in standby with its own remote during `--watch 120`; note the
   `standby` and `app` lines and whether and how the connection ends. Then run `cast` again: does
   port 8009 accept a connection in standby?
8. **Network loss:** unplug the device's network during `--watch 120`. Expected about 20 s later:

   ```text
   [  31.4 s] ended: no heartbeat from the Cast receiver for 20s (kind Lost)
   ```

9. **Long connection:** `--watch 600` with something playing: `still connected after 600 s`.


### NVIDIA SHIELD

A SHIELD runs a remote service of its own next to the Android TV Remote service: TLS on port
8987, with a pairing of its own. It lists the installed apps and launches an app by its package,
which the Android TV Remote protocol cannot. The driver does not use it yet; `atv-probe shield`
checks it on SHIELDs first. The commands above (`pair`, `connect`, `key`, …) are unchanged and
still talk to the Android TV Remote service of a SHIELD.

```shell
atv-probe shield discover                            # find SHIELDs
atv-probe shield info 192.168.1.20                   # TLS, access level, services, host information; pairs nothing
atv-probe shield pair 192.168.1.20                   # pair; enter the code the TV shows
atv-probe shield info 192.168.1.20                   # again: access level full
atv-probe shield apps 192.168.1.20                   # the installed apps
atv-probe shield apps 192.168.1.20 --banners banners # and each app's banner image, into ./banners
atv-probe shield launch 192.168.1.20 com.netflix.ninja   # launch an app by its package
atv-probe shield watch 192.168.1.20 --seconds 600    # reports of installed, updated and removed apps for 10 minutes
atv-probe shield unpair 192.168.1.20                 # the SHIELD forgets this client; the identity is deleted
```

`shield pair` stores four files in the current directory, or in the directory of `--dir <DIR>`,
which every `shield` command takes:

| File | Holds |
|---|---|
| `atv-probe-shield-key.pem` | The private key the SHIELD created for this client. Secret |
| `atv-probe-shield-cert.pem` | The certificate the SHIELD issued with it |
| `atv-probe-shield-client-id.txt` | The client identifier the SHIELD keeps the certificate under. A new pairing under it replaces the earlier one; it stays after `unpair` |
| `atv-probe-shield-fingerprint.txt` | The SHA-256 fingerprint of the SHIELD's certificate at pairing |

Only the owner can read them. They are a single set, like the Android TV Remote identity: one
SHIELD at a time, or a `--dir` per SHIELD. `pair --name <NAME>` sets the name the TV shows while
pairing (`atv-probe` by default). The report prints no key, no certificate, no client identifier
and no code.

What each command prints:

- **`discover`**: per SHIELD found by mDNS (`_nv_shield_remote._tcp`): its name, port and
  addresses, the device identifier and the services it announces.
- **`info`**: TLS (protocol, cipher suite, the fingerprint of the SHIELD's certificate, whether it
  is the one stored at pairing, whether the stored identity was sent), the access level (`full`
  when paired, else `none`) with the SHIELD's name, the services it offers (by name, unknown bits
  in hexadecimal, and the number), whether the media (32) and apps (8192) services are offered,
  and the host information: name, address, port, device identifier and ABIs. It uses the stored
  identity if there is one; if the SHIELD no longer knows it, `info` says so and connects
  without it.
- **`pair`**: the TLS and access level lines of `info`, then asks for the code. A mistyped code,
  an expired code (the TV shows it for 60 seconds) or a code replaced by another client's request
  asks the TV for a new code, up to three codes. Then the files it stored and `access level now
  full`.
- **`apps`**: a table of package, name, category, TV app (the app has a TV launcher entry),
  enabled and banner address; then how many entries the SHIELD sent, how many are left after
  duplicates are removed, whether the answer was announced (a long answer is), and how long it
  took. With `--banners <DIR>` it then downloads each app's banner into DIR (created if missing)
  as `<package>.png`, `.jpg` or `.webp` after its type (`.bin` for any other), replacing an
  existing file: a line per app with the file and its size, or why it failed, then how many were
  saved, skipped (no banner address) and failed. The SHIELD serves the banners only for 20 seconds
  after its last request, so they are fetched right after the list, four at a time, each within 10
  seconds and at most 5 MiB, without following redirects. A failed banner does not fail the
  command.
- **`launch`**: `started` or `no such app`, and the time to the SHIELD's answer. Without an answer
  in 10 seconds it ends with `no answer`.
- **`watch`**: with the seconds since the start, every installed, updated and removed app, the
  round-trip time about every 5 seconds, and at the end how many round trips with the shortest,
  longest and average time. An update may come as a removal followed by an installation.
- **`unpair`**: that the request was sent (the SHIELD does not answer it), and the files deleted.

`apps`, `launch`, `watch` and `unpair` need the stored identity. Each connects with it and prints
its access level. Each command that connects warns when the SHIELD's certificate is not the one
stored at pairing:

```text
WARNING: the SHIELD's certificate is not the one stored at pairing (…): another device answers at this address, or the SHIELD was reset
```

An error is one line with its kind, for example
`the SHIELD does not know the stored identity: …; pair again: atv-probe shield pair 192.168.1.20 (kind NotPaired)`
after a factory reset or an `unpair` from another computer with the same files.

The output of `info` after pairing and of `apps`, here from the simulated SHIELD of the tests; a
SHIELD prints its own values:

```text
atv-probe 0.10.3 — SHIELD report for 192.168.1.20
identity: stored in .
port 8987: TLS handshake ok
  protocol        TLSv1_3
  cipher suite    TLS13_AES_256_GCM_SHA384
  fingerprint     e7ecd8b82b6d4e872542a50b41a28b160001204596de17c2965089802c668f6c
  at pairing      the same
  client cert     the stored identity
access level      full
  device name     "SHIELD"
  services        host_info framing code_expiry round_trip apps +0x11817 (81623)
  media (32)      not offered
  apps (8192)     offered
host information
  device name     "SHIELD"
  address         192.168.1.20
  port            8987
  device id       0123456789abcdef
  ABIs            arm64-v8a, armeabi-v7a, armeabi
```

```text
atv-probe 0.10.3 — SHIELD apps for 192.168.1.20
connected with the stored identity: TLSv1_3, access level full, SHIELD "SHIELD"
  package                        name     category  TV app  enabled  banner
  com.google.android.youtube.tv  YouTube  video     yes     yes      http://192.168.1.20:40123/com.google.android.youtube.tv
  com.netflix.ninja              Netflix  video     yes     yes      http://192.168.1.20:40123/com.netflix.ninja
  org.xbmc.kodi                  Kodi     video     yes     yes      http://192.168.1.20:40123/org.xbmc.kodi
3 entries received, 3 after removing duplicates (at most 1000); the answer was not announced; 21 ms
```

`-v` adds what the client logs: messages it ignored or did not expect, with their service,
command and length, and why a connection ended; never a code, key, certificate or client
identifier.

#### The device checks

What the maintainers check with `shield` before the driver uses the service (change
`shield-protocol`, tasks group 8), on a SHIELD TV (2015, 2017 or 2019 model):

1. `discover` and `info`: the SHIELD is found; the host information and the offered services are
   printed. Is the media service (32) offered?
2. `pair`: the code shows on the TV and the pairing succeeds. Type a wrong code once: it is
   reported and a new code works in the same run. After a reboot of the SHIELD, `info` reports
   `access level full`.
3. `apps`: compare the list with the SHIELD's apps screen. Is it complete, are the names in the
   SHIELD's language, was the answer announced?
4. `watch --seconds 600` while an app is installed, updated and removed on the SHIELD: each is
   reported, the round-trip times are printed, and the connection stays for the 10 minutes.
5. `launch`: YouTube (`com.google.android.youtube.tv`), Netflix (`com.netflix.ninja`), a package
   that is not installed, and Kodi (`org.xbmc.kodi`) if it is installed; once with the SHIELD
   asleep. Did the app start, also from sleep?
6. Two clients: pair from two computers (each with its own files); both stay paired.
7. `atv-probe connect <host> --watch 600` and `atv-probe shield watch <host> --seconds 600` at the
   same time: neither affects the other.
8. `unpair`, then `info`: `access level none`.

#### What to report

The model of the SHIELD (2015, 2017 or 2019, Pro or not) and its software version, then for
each check above the lines the probe printed and what you saw on the TV. Of `apps`, the summary
line and a few rows are enough; say which apps were missing or doubled. The device identifier and
the fingerprint identify the SHIELD; shorten them if you like.

### ADB

ADB (Android Debug Bridge) is the service of a TV for developers: once debugging is turned on,
a client in the network can run commands on the TV. It gives what the Android TV Remote protocol
cannot: the names of the installed apps, the app in the foreground, what plays, and the TV's
inputs. The driver does not use it yet; `atv-probe adb` checks it on TVs first: the connection,
what the TV's shell tells, showing an input and opening an app, and a small helper program on the
TV for what the shell does not tell. It is optional and meant for advanced users:
debugging has to be turned on on the TV, and the TV has to allow this computer's key once. The
commands above (`pair`, `connect`, `key`, …) do not need it.

ADB only adds to the Android TV Remote connection; it does not replace it. Amazon Fire TV has no
Android TV Remote service, so the integration does not work with it, with or without ADB.

**Security.** With debugging on, every device in the network whose key the TV allowed can run
commands on the TV, and anyone near the TV can allow a new one in the dialog. Turn debugging off
when you no longer need it. Only classic ADB on port 5555 is supported.

#### Turning on network debugging

- **Android TV and Google TV**: Settings → Device Preferences → About → select Build 7 times
  until "You are a developer" shows. Then Settings → Device Preferences → Developer options →
  turn on USB debugging, and Network debugging (or ADB over network) if the TV lists it. The TV
  shows its address there or under Settings → Network.
- **NVIDIA SHIELD**: turn on Developer options as above (Settings → Device Preferences → About →
  Build), then Developer options → Network debugging.
- **Philips and Sony TVs**: most sets have no separate network switch: USB debugging alone
  opens port 5555 in the network.
- **Google TV on Android 14** (Google TV Streamer, Chromecast with Google TV, onn 4K Pro): only
  wireless debugging (a pairing code and a port that changes), which is not supported: the TV
  turns it off at every restart. Port 5555 stays closed, also with USB debugging on; `adb info`
  on the port of wireless debugging says `TLS required`. A third-party app can open port 5555 on
  such a TV; see below.

`Settings → Developer options → Revoke USB debugging authorisations` makes the TV forget every
allowed key, this one included.

##### Port 5555 on Google TV with Android 14: ADB Auto-Enable

[ADB Auto-Enable](https://github.com/mouldybread/adb-auto-enable) (MIT, not part of this project)
is an Android app for the TV, Android 14 and later. At every start of the TV it turns wireless
debugging on again, connects to the TV's own ADB, and switches ADB to the classic port 5555
(`adb tcpip 5555`). The probe, and later the driver, then reach the TV on port 5555 as on any
other TV, with the dialog to allow the key.

**Tested on an onn 4K Pro with Android TV 14:** port 5555 answers after every restart, the
allowed key stays known, and `adb watch` stays connected through 15 minutes of standby. Other
devices are not tested yet. The app's own README describes the setup:

1. Install the app's APK from its releases on the TV, and open it once: it shows an access code.
2. In a browser, open `https://<TV address>:9093` (a self-signed certificate: accept the warning)
   and enter the access code.
3. On the TV: Developer options → Wireless debugging → Pair device with pairing code. Enter the
   code and the pairing port in the app's web page and pair. Allow wireless debugging on this
   network with "Always allow on this network".
4. Optional, so the app can turn wireless debugging on by itself: grant it the permission to
   change secure settings from a computer with the `adb` program:
   `adb shell pm grant com.tpn.adbautoenable android.permission.WRITE_SECURE_SETTINGS`.
5. Restart the TV, wait about a minute, then run `atv-probe adb info <TV address>` and, once,
   `atv-probe adb authorise <TV address>`.

Before you use it:

- Port 5555 is classic ADB, unencrypted, and open to every device in the network that the TV once
  allowed, as on other TVs with network debugging on. The app itself keeps full ADB rights on the
  TV and a web page on port 9093. Use it only in a network you trust.
- The app's README says port 5555 can be unreachable after the TV sleeps, depending on the TV's
  power saving (on the onn it stayed); check it with `adb watch` across a standby (device
  check 8.8).
- Android 11 and later forget an allowed key after 7 days without a connection, unless the
  developer option that disables this timeout is set.

What to report when you try it: the TV's model and Android version, `adb info` after a restart,
`adb watch` across a standby of 15 minutes, and `adb info` again after a few days.

#### The commands

```shell
atv-probe adb info 192.168.1.20                       # what the TV answers on port 5555; shows nothing on the TV
atv-probe adb authorise 192.168.1.20                  # offer the key; allow it on the TV within 60 s
atv-probe adb authorise 192.168.1.20 --wait 300       # with more time to reach the TV
atv-probe adb info 192.168.1.20                       # again: "the TV knows the key"
atv-probe adb shell 192.168.1.20 getprop ro.build.version.release
atv-probe adb shell 192.168.1.20 "dumpsys window | grep mCurrentFocus"
atv-probe adb shell 192.168.1.20 --seconds 30 --max-output 2048 "dumpsys media_session"
atv-probe adb push 192.168.1.20 test.bin /data/local/tmp/test.bin   # write a file and read its size back
atv-probe adb watch 192.168.1.20 --seconds 1800       # stay connected for 30 minutes; for standby and wake
atv-probe adb report 192.168.1.20 --out report-mytv   # the fixed list of read-only commands, into ./report-mytv
atv-probe adb info 192.168.1.20 --port 5556           # a TV that listens on another port
```

Further commands, each with a section below:

```shell
atv-probe adb foreground 192.168.1.20                 # the app in front, and whether the TV is awake
atv-probe adb media 192.168.1.20                      # what plays, with state, position and title
atv-probe adb inputs 192.168.1.20                     # the TV's inputs, and the one it shows
atv-probe adb apps 192.168.1.20                       # the apps of the TV's launcher
atv-probe adb input 192.168.1.20 "HDMI 2"             # show an input, the way this TV needs
atv-probe adb launch 192.168.1.20 com.example.video   # open an app
atv-probe adb helper info 192.168.1.20                # start the helper program and see what it can do
```

`authorise` creates a key on its first run and stores it in `atv-probe-adb-key.pem` in the current
directory, or in the directory of `--dir <DIR>`, which every `adb` command takes. Only the owner
can read it; it is secret, and nothing prints it. `--key <FILE>` uses a key of the `adb` program
instead, for example `~/.android/adbkey`, which a TV may know already; it is only read. Without
a stored key and without `--key`, the other commands connect with a temporary key the TV does not
know, which is enough for a TV that asks for no authorisation. `authorise --name <NAME>` sets the
name stored with the key on the TV (`atv-probe` by default).

On the TV, `authorise` brings up the dialog "Allow USB debugging?" with the fingerprint of the key.
Tick "Always allow from this computer", then select Allow. Without the tick the TV allows the key
for this connection only, and the next `info` ends as not authorised.

What each command prints:

- **`info`**: how the TV let the probe in (it did not ask, or it knows the key), the protocol
  version (`0x01000000` with checksums, `0x01000001` without), the largest message, the
  properties (product, model, device) and features, and whether the TV has `shell_v2` (separate
  output and error text, exit codes; files need it). `info` never offers the key, so nothing shows
  on the TV.
- **`authorise`**: what to do on the TV, then `confirmed (KeyConfirmed)` after the dialog was
  allowed, `known (KnownKey)` if the TV knew the key already, or `not confirmed` if the wait
  passed. A cancelled dialog looks the same as an unanswered one: the TV sends nothing. The
  dialog stays open on the TV after the probe gives up; close it there.
- **`shell`**: the command, its output, its error text after `--- stderr ---`, the exit code and
  the time it took. The probe ends with the command's exit code. Options go before the command;
  everything after the address is the command. A command may take 10 seconds (`--seconds`, up to
  3600) and write 256 KiB (`--max-output` in KiB, up to 4096); more ends it, and the output says
  it was cut. The words of the command are joined with spaces, so quote a command that has
  quotes, pipes or redirections of its own as one argument. A command gets no input.
- **`push`**: the size, path and permission bits written (`--mode`, octal, 644 by default), the
  time, and the size the TV reports for the file. A file may be 1 MiB; the path may hold letters,
  digits, `.`, `_`, `-` and `/`. `/data/local/tmp` is the place a shell may write to.
- **`watch`**: with the seconds since the start, the round-trip time after every 10 seconds
  without traffic, and how the connection ended, for example when the TV went to standby; at the
  end how many round trips with the shortest, longest and average time.
- **`report`**: see below.

An error is one line with what to do and its kind, for example

```text
error: not authorised: the TV does not know the key and asks for it to be allowed; nothing was shown on the TV. Offer it and allow it on the TV: atv-probe adb authorise 192.168.1.20 (kind NotAuthorised)
error: cannot reach ADB at 192.168.1.20 port 5555: connection failed: connection refused; check that network debugging (or USB debugging, on most Philips and Sony TVs) is on, and the port (kind ConnectionFailed)
error: TLS required: the TV offers wireless debugging (with a pairing code) only, which is not supported. Turn on network debugging or USB debugging instead, if the TV has it (kind TlsRequired)
```

The output of `adb info` after `authorise`, here from the simulated TV of the tests; a TV prints its
own values:

```text
atv-probe 0.10.3 — ADB report for 192.168.1.20 port 5555
key: stored in ./atv-probe-adb-key.pem
authorisation     the TV knows the key
  version         0x01000001 (without checksums)
  largest body    262144 bytes
  system type     device
  product         sabrina
  model           Chromecast
  device          sabrina
  features        shell_v2, cmd, stat_v2, ls_v2, fixed_push_mkdir, apex, abb, fixed_push_symlink_timestamp, abb_exec, remount_shell, track_app, sendrecv_v2
  shell_v2        yes: output and error text apart, exit codes, files can be written
```

`-v` adds what the client logs: sizes, times, exit codes, the first word of a command and the
TV's properties; never a key, a signature, the rest of a command or its output.

#### `report`

`report --out <DIR>` runs a fixed list of commands that only read, each for at most 20 seconds
and 4 MiB, and saves the output of each in a file of its own in DIR (created if missing), the
error text next to it as `.stderr.txt` if there is any. A command that fails does not stop the
others. `summary.txt` holds the probe's version, what `info` prints, and per command its text,
exit code, sizes and time; the probe prints it at the end.

| File | Command |
|---|---|
| `01-properties.txt` | `getprop` of the Android version, SDK level, manufacturer, model and build fingerprint |
| `02-activity.txt` | `dumpsys activity activities`, only the lines of the resumed activity |
| `03-window.txt` | `dumpsys window`, only the lines of the focused window and app |
| `04-media-session.txt` | `dumpsys media_session` |
| `05-media-session-list.txt` | `cmd media_session list-sessions` |
| `06-tv-input.txt` | `dumpsys tv_input` |
| `07-launcher-apps.txt` | `cmd package query-activities` for the apps of the TV launcher |
| `08-packages.txt` | `pm list packages -3`: the installed apps that are not part of the system |
| `09-power.txt` | `dumpsys power`, only the wakefulness and display power lines |
| `10-app-process.txt` | `ls -l /system/bin/app_process*` |
| `11-id.txt` | `id`: the user and groups of the shell |
| `12-tmp-writable.txt` | whether the shell may write in `/data/local/tmp` (a file is created and removed) |
| `13-uptime.txt` | `cat /proc/uptime`: the TV's clock, from which the position of what plays is worked out |
| `14-input-labels.txt` | `settings get secure` of `tv_input_custom_labels` and `tv_input_hidden_inputs`: the names you gave the inputs, and the inputs you hid |

**Read the files before you attach them to an issue.** They hold the names of the installed apps,
the title of what plays, the name of the TV's inputs and the names you gave them, and the build fingerprint identifies the
TV's software. Remove what you do not want to share.

#### What the TV's shell tells: `foreground`, `media`, `inputs`, `apps`

These four ask the TV once with commands that only read, and print the answer in words with the
time it took. They write nothing to the TV.

> **Read the output before you share it.** The titles, app names, device names and labels that
> these commands and the `helper` commands print are yours: they show what you watch and what you
> installed. Replace what you do not want in a public issue; the rest of a line is still useful.

The examples leave out the first lines (version, key, connection). Names and titles are invented.

`foreground`: the app in front, its activity, and whether the TV is awake. In standby a TV still
names the last app; the wakefulness tells the difference.

```text
asked the TV's shell for the app in front: 58 ms
in front       com.example.video
  activity     com.example.video.tv.MainActivity
wakefulness    Awake: the TV is in use
```

`media`: every media session of the TV. `*` marks the one the TV sends media keys to. An app sets
its position only when something changes; the probe works out where it is now by the TV's clock.

```text
asked the TV's shell for the media sessions: 71 ms
the TV's clock (/proc/uptime): 5:12:44 since its start
2 media sessions in the TV's order; * marks the one the TV sends media keys to
* com.example.video
    session         player
    active          yes
    state           playing
    position        0:12:31 now; the app set 0:12:04 27.0 s before, at speed 1
    title           An Invented Film
    subtitle        Example Pictures
  com.example.music
    session         music
    active          no
    state           none
```

`inputs`: every input with what it is and its HDMI port, its state, and its identifier for
`adb input`. Below it, if there is any: the connected device, and the name you gave the input or
that you hid it in the TV's settings. `*` marks the input the TV shows. A streaming box has no
inputs, or only those of apps.

```text
asked the TV's shell for the inputs: 64 ms
asked the TV's shell for your labels of the inputs: 122 ms
the TV's settings hold 1 labels you gave and 1 inputs you hid
3 inputs in the TV's order; * marks the one the TV shows
  tuner             connected                     com.example.tvinput/.TunerInputService/HW0
    hidden          yes, by you in the TV's settings
* HDMI 1            connected                     com.example.tvinput/.HdmiInputService/HW2
    device          Example Box
    your label      Games console
  HDMI 2            standby or nothing plugged in com.example.tvinput/.HdmiInputService/HW3
shown now: HDMI 1 (com.example.tvinput/.HdmiInputService/HW2)
```

`apps`: the package and activity of every app in the TV's launcher. The shell does not tell their
names; `adb helper apps` does.

```text
asked the TV's shell for the launcher's apps: 83 ms
2 activities in the TV's launcher; the shell does not tell their names: atv-probe adb helper apps 192.168.1.20
  com.example.video  com.example.video.tv.MainActivity
  com.example.music  com.example.music.MainActivity
```

A TV may print an answer in a form the probe does not know. That is a result worth reporting: the
error names the command and the file of `report` to attach.

```text
error: the TV's answer to the query "inputs" of `adb inputs` is not recognised: this TV prints it in another form, or does not have the service. Run `atv-probe adb report 192.168.1.20 --out report` and attach 06-tv-input.txt to your report (kind Unrecognised)
```

#### Showing an input and opening an app: `input`, `launch`

```shell
atv-probe adb input 192.168.1.20 "HDMI 2"                                      # the input of an HDMI port
atv-probe adb input 192.168.1.20 HW3                                           # the last part of an identifier
atv-probe adb input 192.168.1.20 com.example.tvinput/.HdmiInputService/HW2     # the identifier from `adb inputs`
atv-probe adb input 192.168.1.20 "HDMI 2" --method tv-app                      # this way only, and no other
atv-probe adb launch 192.168.1.20 com.example.video                            # the package from `adb apps`
atv-probe adb launch 192.168.1.20 com.example.video --activity com.example.video.tv.MainActivity
atv-probe adb launch 192.168.1.20 com.example.phoneapp --launcher              # an app that is not in the TV's launcher
```

Without `--activity`, `launch` first asks the TV for the app's activity in its launcher. Both print
the command they run, the TV's own answer and its time, and ask the TV 2 seconds later what it
shows. **Look at the TV as well:** not every TV tells which input it shows.

**TVs need different ways to show an input.** `input` asks the TV who made it and tries what is
known for it, which is what the driver is to do:

| `--method` | What it does | Tried by itself (`auto`, the default) |
|---|---|---|
| `address` | views the address of the input and leaves the rest to the TV | on every TV; on a Philips or Sony TV as the last |
| `tv-app` | views the same address with the TV's own TV app | on a Philips or Sony TV first |
| `key` | presses the key of HDMI 1 to 4 | on a Sony TV that does not have the TV app |

The next method is tried only when the TV answers that it started nothing. If the TV took one
and shows something else, the probe does not go on: you choose the next with `--method`. A TV does
not say whether it took a key, so nothing follows a key by itself. `--method passthrough` of version
0.10.0 is `address`.

On a Philips TV:

```text
asked the TV's shell for its manufacturer and model: 41 ms
asked the TV's shell for the inputs: 64 ms
input: HDMI 2 (com.mediatek.tvinput/.hdmi.HDMIInputService/HW6)
this is a Philips TV (manufacturer TPV, model 2021/22 Philips UHD Android TV); methods: tv-app, address
`tv-app`: the address of the input, with the TV's own TV app org.droidtv.playtv/.PlayTvActivity
$ am start -a android.intent.action.VIEW -d 'content://android.media.tv/passthrough/com.mediatek.tvinput%2F.hdmi.HDMIInputService%2FHW6' -n 'org.droidtv.playtv/.PlayTvActivity' -f 0x10000000
Starting: Intent { act=android.intent.action.VIEW dat=content://android.media.tv/... }
---
the TV took the command after 231 ms (exit code 0)
after 2 s the TV shows: HDMI 2 (com.mediatek.tvinput/.hdmi.HDMIInputService/HW6): the input you asked for
method used: tv-app
```

With a device connected by HDMI-CEC, a TV may name that device as what it shows (`device on HDMI
2`). It counts as the input of its port.

If the TV starts nothing by any method, its answers are still printed, and the last line is an
error with `(kind NotStarted)` that says what to check. A name that is no input of the TV, or more
than one, ends with `(kind NoSuchInput)` and the inputs there are; a method that this TV or input
does not have ends with `(kind NoMethod)`. An app without an activity in the launcher ends with
`(kind NoActivity)`. In these cases nothing is started.

**Which method works on your TV?** Tell us, above all for a TV that is not a Hisense. Start from
another input or an app each time, and look at the TV:

1. `atv-probe adb input <host> "HDMI 2"`: the whole output, and whether the TV showed the input.
2. The same with `--method address`, `--method tv-app` (Philips and Sony) and `--method key`: for
   each, did the TV show the input?

#### The helper program: `helper`

**What it is.** The shell does not tell everything: no names and banners of apps, no labels of
inputs, no artist, album, duration or artwork, and nothing by itself when something changes. For
that the probe can run a small program of this project on the TV, the helper. It is no app: nothing
is installed, and it does not show in the TV's app list. The `helper` commands start it, ask it,
and end it.

**What it may do.** It only reads. It opens no network connection, writes no file, changes no
setting, presses no key and starts no app. It has the rights of the TV's ADB shell and asks for no
more; a TV may refuse it some things, which `helper info` shows. It runs only while a `helper`
command runs: it ends with the command, and by itself when it hears nothing from the probe. Its
source is in [`tools/adb-helper`](../../tools/adb-helper); the rules are in
[ADR 0012](../../docs/adr/0012-a-helper-program-on-the-tv-only-reads-and-is-a-committed-dex.md).

**What stays on the TV.** One file of about 50 KB,
`/data/local/tmp/uc-adb-helper-<16 characters>.dex`. The probe writes it when a `helper` command
first needs it; a newer version replaces it. **`atv-probe adb helper remove <host>` deletes it.**

It needs Android 11 or later and `shell_v2` (see `adb info`). It may work on Android 8 to 10; a
report of `helper info` from such a TV is welcome.

```shell
atv-probe adb helper info 192.168.1.20                          # does it start, and what can it do on this TV
atv-probe adb helper apps 192.168.1.20                          # the apps with their names
atv-probe adb helper apps 192.168.1.20 --banners banners        # and their banners or icons, into ./banners
atv-probe adb helper banner 192.168.1.20 com.example.video --out video.png          # one banner
atv-probe adb helper banner 192.168.1.20 com.example.video --out icon.png --icon    # the icon instead
atv-probe adb helper inputs 192.168.1.20                        # the inputs with the TV's labels and yours
atv-probe adb helper watch 192.168.1.20                         # what plays and the app in front, until Ctrl+C
atv-probe adb helper watch 192.168.1.20 --seconds 600 --artwork artwork   # for 10 minutes, saving artwork
atv-probe adb helper remove 192.168.1.20                        # delete the helper's file from the TV
```

`helper info`, on a TV that refuses the media sessions:

```text
starting the helper on the TV …
its file: /data/local/tmp/uc-adb-helper-0123456789abcdef.dex, written now
it greeted after 870 ms
helper version    0.1.0
protocol          1
size of its file  49220 bytes
Android API level 30
what it can do on this TV:
  apps        yes  the apps with their names
  images      yes  the banners and icons of the apps
  inputs      yes  the inputs with the TV's labels
  foreground  yes  the app in front as it changes
  media       NO   what plays as it changes: no-permission: the TV refuses it to the user of ADB; `adb media` asks for it
  artwork     NO   the artwork of what plays: no-permission: the TV refuses it to the user of ADB; nothing else tells it
```

A `NO` is not an error of yours or of the probe: it is what we want to know. If the helper does
not start at all, or ends while a command runs, the probe prints the helper's own error text
between `--- the helper's error text ---` and `---`; send all of it. A line "… entries or events
were left out" means that the TV names an app, an input or a media session in a way the driver
does not take; send that too.

`helper apps --banners banners`:

```text
2 apps after 412 ms:
  banner  com.example.video  Example Video
          activity com.example.video.tv.MainActivity
  icon    com.example.music  Example Music
          activity com.example.music.MainActivity
saving the banner, or else the icon, of each app into banners …
  com.example.video: banner 320 x 180 pixels, png, 18211 bytes, 64 ms: saved as banners/com.example.video-banner-3121103eeb6d51dd.png
  com.example.music: icon 192 x 192 pixels, png, 9120 bytes, 41 ms: saved as banners/com.example.music-icon-f8ee7e19860dac1e.png
images: 2 saved, 0 there already, 0 failed; per image 41 to 64 ms, 52 ms on average
```

The files are named by the package and by the content of the image, and no file is ever
overwritten: run it again and the same images are "there already". `helper banner` without
`--activity` asks for the image of the app as a whole; if there is none, give the activity that
`helper apps` lists.

`helper inputs` lists the inputs like `adb inputs`, with the TV's own label:

```text
* HDMI 1            connected                     com.example.tvinput/.HdmiInputService/HW2
    TV's label      HDMI 1 (ARC)
    your label      Games console
    device          Example Box
```

`helper watch` prints a line for each change, with the seconds since it began to watch:

```text
watching until Ctrl+C; the current state comes first …
[    0.02 s] media 1 com.example.music: playing at 0:01:02 of 0:03:45, gets the media keys; title "Morning Demo"; artist "The Examples"; album "Invented Songs"; artwork 82396ec9191a2292, 40312 bytes
[    0.02 s] in front: com.example.music/com.example.music.MainActivity; the TV is in use
[    0.11 s] artwork 82396ec9191a2292: artwork 480 x 480 pixels, jpeg, 40312 bytes, 88 ms: saved as artwork/com.example.music-artwork-82396ec9191a2292.jpg
[    9.47 s] media 1 com.example.music: paused at 0:01:11 of 0:03:45, gets the media keys; title "Morning Demo"; artist "The Examples"; album "Invented Songs"; artwork 82396ec9191a2292, 40312 bytes
[   31.90 s] in front: com.example.video/com.example.video.tv.MainActivity; the TV is in use
[   44.18 s] stopped; closing
2 lines of the app in front, 2 of media, 0 sessions gone, 0 events missed, 1 artworks transferred
round trips: 2, 7 to 9 ms, 8 ms on average
the helper was asked to exit and its command is closed, after 12 ms
```

End it with Ctrl+C: the probe then ends the helper on the TV and says so in the last line.

The computer has to stay awake during a watch, so turn its automatic standby off for a long one.
"this program stood still for about … s" says that the probe itself did not run for that time:
the helper ends itself when it hears nothing for 90 seconds, and the TV may close the connection,
so an end after that line says nothing about the TV. A round trip is the time the TV takes to
answer the connection, asked after 10 seconds without traffic; one of a second or more has a line
of its own. `adb watch` tells both as well.

#### The device checks of the connection

What the maintainers and testers check with `adb` before the driver uses it (change
`adb-protocol`, tasks group 8), on a Philips TV, a Sony TV, a SHIELD TV and a Chromecast with
Google TV if possible:

1. `info`: does port 5555 answer, with authorisation, with `TLS required`, or not at all; the
   version, largest body and features.
2. `authorise`: the dialog shows; with "Always allow" a second `info` knows the key without a
   dialog; without it, `info` ends as not authorised and shows no dialog.
3. `authorise` with the dialog denied, and left unanswered: the result, and what the TV does at
   the next attempt.
4. `shell`: `"echo hello"`, `"exit 3"`, a command with 1 MiB of output
   (`--max-output 2048 "yes | head -c 1048576" > out.txt`, then the last lines of `out.txt`);
   the time of a short command.
5. `push` of a file of 6000 random bytes to `/data/local/tmp`; the size read back.
6. `watch --seconds 600`: every round trip is answered; the times.
7. `watch` while the `adb` program of a computer connects to the same TV: do both stay connected?
8. `watch --seconds 1800` while the TV goes to standby and is woken after 15 minutes: when and how
   the connection ends, and whether the TV reaches its standby as without ADB.
9. After a restart of the TV, and after 8 days without a connection: is the key still allowed, is
   debugging still on?
10. `atv-probe connect <host> --watch 600` and `adb watch <host> --seconds 600` at the same time:
    neither affects the other.
11. `report` on every device.

#### The device checks of the queries and the helper

These are for version 0.10.3 (change `adb-helper`, tasks group 8). Run `authorise` once before
(see above). Every number is one result: do as many as you like, in any order, and leave out what
your device does not have. `<host>` is the address of the TV. The number in brackets is the task.

**On every device** (streaming box or TV set):

1. On the home screen, and again with an app playing: `adb foreground <host>`,
   `adb media <host>`, `adb inputs <host>`, `adb apps <host>`. Does each agree with what the TV
   shows? If one says "not recognised", send the file of `report` it names. (8.1)
2. `adb foreground <host>` with the screensaver on, and in standby. (8.2)
3. `adb media <host>` while a video plays: is the line "the TV's clock" there, and is the position
   "now" within 2 seconds of the player's? (8.3)
4. `adb launch <host> <package>` with a package that `adb apps` lists, then again with
   `--activity <activity>`: does the app open? Try it also from the screensaver. (8.6)
5. `adb helper info <host>`: the whole output, also if the helper does not start. (8.7)
6. `adb helper apps <host> --banners banners`: are the names those of the TV's launcher, in the
   TV's language? Do the images open, and are they the right ones? The line that starts with
   "images:" has the times. (8.8)
7. `adb helper watch <host> --artwork artwork` during playback in YouTube, in a film or series app,
   in a music app and in a live TV app. Compare title, artist, album, duration and position with
   the screen. Press pause, play and next: how long until the line comes? Is the artwork saved,
   and is the same image saved only once? Which app shows nothing? (8.10)
8. `adb helper watch <host>` while you change between apps, then put the TV in standby and wake it
   after 15 minutes: is there a line for the app in front each time, does "not in use (standby)"
   come, does the watch survive, and does the TV go to standby as it does without it? (8.11)
9. The end of the helper: stop `adb helper watch` with Ctrl+C, then run
   `adb shell <host> "ps -A | grep uc-adb-helper"`. It has to print no process and end with
   exit code 1. Do the same after you cut the computer's network during a watch: wait 90 seconds,
   connect again, and look. Then `adb shell <host> "ls -la /data/local/tmp"`: only the one file
   of the helper is there. At last `adb helper remove <host>` and the same `ls` again: it is
   gone. (8.12)

**On a TV set with HDMI inputs, also:**

10. `adb inputs <host>` with each HDMI input shown in turn, chosen with the TV's own remote: is
    the right one marked with `*`? Do kind, port and device agree with the TV's input menu? (8.4)
11. `adb input <host> "HDMI <port>"`: from the home screen, from an app, and from
    another input. Does the TV show it, and how long does it take? If it does not: is there a
    command that works on this TV, for example from another ADB integration? (8.5)
12. `adb launch <host> <package>` while an HDMI input is shown. (8.6)
13. `adb helper inputs <host>`: is "TV's label" the name in the TV's input menu? Then rename one
    input in the TV's settings, hide another one if the TV can, and run `adb helper inputs <host>`
    and `adb report <host> --out report` again: do "your label" and "hidden" show it? Please send
    `14-input-labels.txt` as well: no TV has shown us its form yet. (8.9)
14. `adb helper watch <host>` while you change between an app and an HDMI input. (8.11)

**If you like to look deeper:**

15. After 10 minutes of `adb helper watch`, in a second terminal: the memory and processor use of
    the helper, with `adb shell <host> "ps -A -o PID,RSS,NAME | grep uc-adb-helper"` and
    `adb shell <host> "top -b -n 1 | grep uc-adb-helper"`. (8.13)
16. Two `adb helper watch` at the same time, or one next to another program that uses ADB: do both
    work, and does one go on when the other ends? (8.14)
17. A device with Android 8 to 10: `adb helper info <host>` alone.

When you are done, `adb helper remove <host>` deletes the helper's file, and you can turn
debugging off again.

#### What to report

The make and model of the TV, its Android version and how debugging was turned on,
then for each check above its number, the lines the probe printed and what you saw on the TV. For
`report`, the directory as a zip file, after reading it. Titles, app names and labels in the output
are yours: replace them before you share it if you do not want them in public. Banners and artwork
need not be sent; say whether they were the right images.

## What to report

Please send the output of `tls` and `connect` (and of `cast` for a Google TV or a device with
Chromecast built-in, of the `voice` runs above for voice, of the `volume` runs above for the
volume, of the text input runs above, and of the app launch runs above, of `shield` for a SHIELD, and of `adb` if you turned debugging on), with the make and model of the TV
and its Android version. If a command fails, its error output is the interesting part.

## Optional: testing an identity of the Python driver

This is not needed for a device test. To check that an existing pairing of the Python driver keeps working, copy its two files from the
driver's configuration directory and pass them:

```shell
atv-probe connect 192.168.1.20 --cert androidtv_<id>_remote_cert.pem --key androidtv_<id>_remote_key.pem
```

This must connect without pairing again.

## Licence

`atv-probe` is licensed under the MPL-2.0 (`LICENSE`). The archive's `THIRD-PARTY-LICENSES.md`
lists the licences of the software it contains, including the protocol definitions compiled into
it.
