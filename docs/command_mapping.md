# Command Mapping

The following feature set is defined for the exposed
[Remote Two/3 media-player entity](https://github.com/unfoldedcircle/core-api/blob/main/doc/entities/entity_media_player.md)
in the default device profile: 

| Feature          | Command(s)                                                            | Android remote keycode(s)                                    | Comments                                                                                                                                                                                                        |
|------------------|-----------------------------------------------------------------------|--------------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| on_off           | on, off                                                               | POWER                                                        | No dedicated on- and off-commands. State is handled in driver.                                                                                                                                                  |
| toggle           | toggle                                                                | POWER                                                        |                                                                                                                                                                                                                 |
| volume_up_down   | volume_up, volume_down                                                | VOLUME_UP, VOLUME_DOWN                                       |                                                                                                                                                                                                                 |
| mute_toggle      | mute_toggle                                                           | VOLUME_MUTE                                                  |                                                                                                                                                                                                                 |
| play_pause       | play_pause                                                            | MEDIA_PLAY_PAUSE                                             |                                                                                                                                                                                                                 |
| stop             | stop                                                                  | MEDIA_STOP                                                   |                                                                                                                                                                                                                 |
| next             | next                                                                  | MEDIA_NEXT                                                   |                                                                                                                                                                                                                 |
| previous         | previous                                                              | MEDIA_PREVIOUS                                               |                                                                                                                                                                                                                 |
| fast_forward     | fast_forward                                                          | MEDIA_FAST_FORWARD                                           |                                                                                                                                                                                                                 |
| rewind           | rewind                                                                | MEDIA_REWIND                                                 |                                                                                                                                                                                                                 |
| media_duration   | -                                                                     | -                                                            | Only with Google Cast enabled and supported applications.                                                                                                                                                       |
| media_position   | -                                                                     | -                                                            | Only with Google Cast enabled and supported applications.                                                                                                                                                       |
| media_title      | -                                                                     | -                                                            | Returned attribute, usually the running application ID or friendly name if available. With Google Cast enabled: media title if supported.                                                                       |
| media_artist     | -                                                                     | -                                                            | Only with Google Cast enabled and supported applications.                                                                                                                                                       |
| media_album      | -                                                                     | -                                                            | Only with Google Cast enabled and supported applications.                                                                                                                                                       |
| media_image_url  | -                                                                     | -                                                            | Only with Google Cast enabled and supported applications.                                                                                                                                                       |
| media_type       | -                                                                     | -                                                            | Only with Google Cast enabled and supported applications.                                                                                                                                                       |
| dpad             | cursor_up, cursor_down,<br>cursor_left, cursor_right,<br>cursor_enter | DPAD_UP, DPAD_DOWN,<br>DPAD_LEFT, DPAD_RIGHT,<br>DPAD_CENTER |                                                                                                                                                                                                                 |
| numpad           | digit_0 ... digit_9                                                   | 0 ... 9                                                      |                                                                                                                                                                                                                 |
| home             | home, back                                                            | HOME, BACK                                                   |                                                                                                                                                                                                                 |
| menu             | menu, back                                                            | MENU, BACK                                                   | Alternative might be TV_CONTENTS_MENU, TV_MEDIA_CONTEXT_MENU                                                                                                                                                    |
| context_menu     | context_menu                                                          | TV_MEDIA_CONTEXT_MENU                                        | On Chromecast & Shield mapped to DPAD_CENTER long-press                                                                                                                                                         |
| guide            | guide, back                                                           | GUIDE, BACK                                                  |                                                                                                                                                                                                                 |
| info             | info, back                                                            | INFO                                                         |                                                                                                                                                                                                                 |
| color_buttons    | function_red, function_green,<br>function_yellow, function_blue       | PROG_RED, PROG_GREEN,<br>PROG_YELLOW, PROG_BLUE              |                                                                                                                                                                                                                 |
| channel_switcher | channel_up, channel_down                                              | CHANNEL_UP, CHANNEL_DOWN                                     |                                                                                                                                                                                                                 |
| select_source    | select_source                                                         | -                                                            | Launch application from a predefined list (see [apps.py](../intg-androidtv/apps.py)).<br>Switching TV inputs with `TV_INPUT_*` keycodes doesn't seem to work on most TVs (negative feedback for Philips, Sony). |
| eject            | eject                                                                 | MEDIA_EJECT                                                  |                                                                                                                                                                                                                 |
| open_close       | open_close                                                            | MEDIA_CLOSE                                                  |                                                                                                                                                                                                                 |
| audio_track      | audio_track                                                           | MEDIA_AUDIO_TRACK                                            |                                                                                                                                                                                                                 |
| subtitle         | subtitle                                                              | CAPTIONS                                                     |                                                                                                                                                                                                                 |
| record           | record                                                                | MEDIA_RECORD                                                 |                                                                                                                                                                                                                 |
| settings         | settings                                                              | SETTINGS                                                     | Profile mapping for Chromecast: MENU long-press, Shield: BACK long-press                                                                                                                                        |
| search           | search                                                                | SEARCH                                                       | Limited usability without keyboard or voice input                                                                                                                                                               |
| seek             | seek                                                                  | -                                                            | Only available with Google Cast.                                                                                                                                                                                |

- Available Android remote keycodes are defined in: https://github.com/tronikos/androidtvremote2/blob/v0.0.14/src/androidtvremote2/remotemessage.proto#L90

## Remote Entity

The preview of the Rust rewrite exposes a
[remote entity](https://github.com/unfoldedcircle/core-api/blob/main/doc/entities/entity_remote.md) per Android TV
device, `remote.<identifier of the TV>`, named `<name of the TV> Remote` in the language of the Remote. It has the
features `send_cmd`, `on_off` and `toggle`, and reports a held button (`stop_send`). `on`, `off` and `toggle` do what
they do on the media-player entity; its state is `ON` while the TV is on, whatever plays.

### Command names

A command name of `send_cmd` and `send_cmd_sequence` that starts with `ADB:` is a
[shell command of your own](#shell-commands-of-your-own). Any other name is resolved in this order:

1. An entry of the device profile with exactly that name, for example `APPS` on the NVIDIA SHIELD.
2. A media-player command of the table above in any case, carried out as that command with the device profile:
   `CURSOR_UP`, `VOLUME_DOWN`, `CONTEXT_MENU` (a long press of `DPAD_CENTER` on a Chromecast), `DIGIT_5`.
3. A name ending in `_LONG` whose rest is one short key press: a long press of that key, of the
   [long-press duration](settings.md#setup-of-the-preview) of the TV, for example `CURSOR_ENTER_LONG`, `HOME_LONG` or
   `KEYCODE_F12_LONG`. A power command has no long variant.
4. An Android remote keycode name starting with `KEYCODE_`, for example `KEYCODE_TAB`.
5. A keycode number, for example `243`.

Any other name is answered "bad request", and a sequence with one such name sends nothing at all. The simple commands
the Remote offers are the upper-case media-player commands without `ON`, `OFF` and `TOGGLE`, `DIGIT_0` to `DIGIT_9`,
`CURSOR_ENTER_LONG`, `HOME_LONG`, `BACK_LONG`, and the simple commands of the device profile.

### Repeat, delay and hold

- `repeat` sends a command, or a whole sequence, that many times; `delay` is the pause between two commands, from
  the end of one to the start of the next. Without a `delay` the pause is 200 ms; `delay: 0` means none.
- `hold` holds a command that is one short key press as one native long press of that length: the start of the long
  press, the hold time, its end. Any other command (a profile action, a long variant, power) ignores `hold`.
- A `send_cmd` with a `repeat` over 2 is answered once its first key press was sent, and the rest follows. The same
  `send_cmd` again replaces what is left of it, at the same pace, and a `stop_send` ends it: a button held on the
  activity screen stops soon after it is let go.
- A button held on the remote screen or on a page holds its key on the TV as one long press until it is let go. A held
  command that is not one key press, such as `HOME_LONG` or `APPS`, is sent once.
- Bounds: at most 50 commands in a sequence, 100 key presses and 8 seconds of holds and pauses per command. A command
  over a bound is answered "bad request" and nothing is sent. A longer sequence belongs in a macro of the Remote.
- The commands of both entities of a TV are sent in the order they arrive: a command waits until a running repetition
  or sequence is done, and ends a held button first.

### Shell commands of your own

For a TV with [ADB](settings.md#inputs-and-installed-apps-with-adb), a command name that starts with `ADB:` is run by the
shell of the TV: the text after the colon, exactly as you wrote it. Enter it as the command of a button, of a macro or of
an activity, wherever the Remote takes a command of the remote entity. `ADB:` can be written in any case.

‼️ A shell command can change or damage the TV, and the driver does not check what it does. Everybody who can use the
Remote, its activities or its API can run the commands you put there. Try a new command with care.

Commands that change nothing for good:

| Command | What it does |
|---|---|
| `ADB:settings get global device_name` | Reads the name of the TV. A good first try: the answer "ok" says that commands work |
| `ADB:input keyevent KEYCODE_WAKEUP` | Wakes the TV up, but only a TV that keeps ADB open in standby. Otherwise the answer is "service unavailable": use the power command |
| `ADB:am start -a android.settings.SETTINGS` | Opens the settings of the TV |

A user of a Philips TV reported these two, which work on that TV. Other TVs may differ:

| Command | What it does |
|---|---|
| `ADB:settings put global hdmi_system_audio_control_enabled 1` | Turns ARC on |
| `ADB:settings put global hdmi_system_audio_control_enabled 0` | Turns ARC off |

These two change a setting of the TV, which stays as it is until you change it back.

**The answer:**

| | |
|---|---|
| The command ended with the exit code 0 | ok. What the command wrote is thrown away: the Remote does not show it |
| It ended with another exit code, or wrote more than 256 KiB | an error that names the reason |
| It did not end within 5 seconds | "timeout". The driver closes it and does not run it again; what the TV did is not known |
| ADB is not connected, or the connection ended meanwhile | "service unavailable". A command that ends the connection itself, such as `ADB:reboot`, is answered like this although it worked |
| The TV has no ADB; the command has no text, more than 1000 characters or a NUL character | "bad request", and nothing is sent |

**Bounds:** each shell command counts as 5 seconds of the 8 seconds a command of the Remote may take (see
[above](#repeat-delay-and-hold)). So one fits into a sequence with some keys; two, or one with a `repeat`, are answered
"bad request". Put more commands into one with `;` or `&&`, such as `ADB:input keyevent 3; sleep 1; input keyevent 20`,
or use a macro of the Remote. The other commands of the TV wait until a shell command has ended.

**A held button.** A normal, short press runs the command everywhere. What happens when you hold the button depends on
where it is:

| Button | When it is held |
|---|---|
| On the remote screen or on a page of the remote entity | The command runs once |
| A physical button on the activity screen | The command runs once, when you press it. The Remote then asks for it again and again while you hold it, and the driver refuses that |
| A button on the display of the activity screen | The command may not run at all: the Remote asks only for repetitions, and the driver refuses them |

So press a button with a shell command only shortly on the activity screen. Where a held button runs its command, the
answer comes when the command is sent, so a later failure is only in the log. A button that is held again within a
second after its command ended counts as the same press.

**The log** holds the text of your commands, because we cannot help without it: do not put a password into a command.
With the log level *debug* it holds each command with its time and exit code. A command that failed or was not run is
there also with the level *info*, with the reason and the first 200 characters of what the TV wrote; when the same one
is refused again and again, only the first time. What a command that
worked wrote is never in the log.

### Proposed button mapping and pages

When the remote entity is added on the Remote, it proposes a mapping of the physical buttons (`HOME` long:
`HOME_LONG`, `DPAD_MIDDLE` long: `CURSOR_ENTER_LONG`, `PREV`/`NEXT` long: `REWIND`/`FAST_FORWARD`, `MENU`:
`CONTEXT_MENU`, `POWER`: `toggle`; the voice button is left to the voice-assistant entity) and two pages: icon buttons
for settings, search, info, guide, subtitles, audio track, live TV and recordings, and the digits. Both can be changed
on the Remote.

## Device Profiles

Unfortunately, the keycode support of Android TV devices is very limited and device- (and probably even app-) specific.

Device profiles allow better support of the available features and different key-mappings:

- Definition of available [media-player features](https://github.com/unfoldedcircle/core-api/blob/main/doc/entities/entity_media_player.md#features).
- Definition of additional simple commands, which either specify a keycode or map a command:
  - Android remote keycode name, starting with `KEYCODE_`, for example: `"KEYCODE_F12"`.
  - Android remote keycode as string, for example: `"142"`. This is intended for testing, see below.
  - Uppercase name which maps to a keycode and optional key action (`SHORT`, `LONG`, `DOUBLE_CLICK`).
  - Uppercase name which maps to a [shell command](#shell-commands-in-a-profile) (preview of the Rust rewrite only).

Available profiles:

- Google Chromecast with Google TV, HD and 4k: [Google_Chromecast.json](../config/profiles/Google_Chromecast.json)
- NVIDIA SHIELD TV (Pro): [NVIDIA_SHIELD.json](../config/profiles/NVIDIA_SHIELD.json)
- Default, if no profile matches: [default.json](../config/profiles/default.json)

Pull requests for additional devices are greatly appreciated. 

### Device Profile Matching

Profiles are matched based on the manufacturer name and device model, which is returned in the
[device information](https://github.com/tronikos/androidtvremote2/blob/v0.0.14/src/androidtvremote2/androidtv_remote.py#L101)
from the androidtvremote2 library.

Each device profile is defined in a separate JSON file in [config/profiles](../config/profiles). All profiles are read
during driver startup and sorted alphabetically.

- Manufacturer and model fields in the profile file are treated as prefixes.
- Matching against the returned information from the device is performed case-insensitive.
- Manufacturer is mandatory, model is optional (empty field).

For example, profile `manufacturer = "foo"`, `model = "bar"` will match the following device information:

- foo / bar
- FOO / Bart
- Foot / Barista

### Shell commands in a profile

An entry of the `command_map` can have `adb` in place of `keycode` and `action`: the text of a
[shell command](#shell-commands-of-your-own), without `ADB:`. The Remote offers it as a simple command of the
media-player and the remote entity, only for a TV with ADB. For example, for the Philips TV above:

```json
{
  "manufacturer": "Acme",
  "model": "TV",
  "features": ["on_off", "dpad", "home"],
  "simple_commands": ["AUDIO_ARC", "AUDIO_TV"],
  "command_map": {
    "AUDIO_ARC": { "adb": "settings put global hdmi_system_audio_control_enabled 1" },
    "AUDIO_TV": { "adb": "settings put global hdmi_system_audio_control_enabled 0" }
  }
}
```

- The name has the characters the Remote accepts for a simple command: upper-case letters, digits and some signs, no
  space.
- The same bounds, answers and log lines apply as for a shell command of your own.
- An entry with both a key and `adb`, or with a command over the bounds, is ignored with a warning in the log; the rest
  of the profile is used.
- None of the shipped profiles has such an entry.

### Settle time after connecting

The TV says "remote start" when the connection to it is set up, but some devices ignore a key that arrives right then:
a Chromecast HD lost keys sent 0 or 7 ms after it and took every key sent 50 ms or more after it. The Rust rewrite
therefore waits a settle time after "remote start" before it sends the first key, app link or voice key on a
connection. A profile can set it with `settle_ms`:

- A whole number of milliseconds from 0 to 2000.
- Without `settle_ms` the driver waits 100 ms; none of the shipped profiles sets it.
- A value outside 0 to 2000, or one that is not a whole number, is ignored with a warning in the log that names the
  profile file; the rest of the profile is used, and the TV gets 100 ms.
- The value applies from the next connection to the TV.

Raise it for a device that loses the first key after connecting, for example the first press of the microphone button
or of a key right after the Remote woke up. To find the value, use `atv-probe` with `--settle` (see the
[atv-probe documentation](../crates/atv-probe/README.md#the-first-key-after-connecting)): try a key or a voice search
three times at each value, in steps of 50 ms, and take the smallest value that works every time, with a margin. For
example:

```json
{
  "manufacturer": "Acme",
  "model": "Streamer",
  "features": ["on_off", "dpad", "home"],
  "simple_commands": [],
  "command_map": {},
  "settle_ms": 300
}
```


## Testing Keycodes

To simplify testing and identifying working keycodes, the [available keycodes](https://github.com/tronikos/androidtvremote2/blob/v0.0.14/src/androidtvremote2/remotemessage.proto#L90)
can be sent directly with the Core-API to the Remote Two/3 or Core Simulator.
Either as name (including the `KEYCODE_` prefix), or as numeric value string.

Example:
```console
curl --location --request PUT '$IP/api/entities/uc_androidtv_driver.main.012345678912/command' \
--header 'Content-Type: application/json' \
-u web-configurator:$PIN \
--data '{"cmd_id": "KEYCODE_TAB"}'
```

With numeric keycode: `{"cmd_id": "61"}`
