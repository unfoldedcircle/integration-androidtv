# Outputs of the queries

What the queries of `src/core/query/` print on TVs, for the tests of the parsers and of the client
(change `adb-helper`, tasks 1.2 to 1.7). The driver's tests of its source list
(`crates/intg-androidtv/src/adb/sources.rs`) read some of them, too.

The files were made from the `atv-probe adb report` folders of five devices, which are not
committed: they hold what people watch and which apps they have. A file keeps the structure, the
numbers and the vendor's own identifiers (its input services, its input app, its launcher).
Everything else is invented text of the same shape:

- titles, subtitles, descriptions and the labels of inputs;
- the names of connected devices;
- every package that is not part of the TV's own software or of Android, as `com.example.<n>`,
  with the classes of an app that are outside its package as `com.example.<n>.app`; the number
  stands for the same app in every file;
- the names of media sessions that name an app, and the names of custom actions, which got commas
  and brackets;
- session identifiers; the hashes of Android's objects are numbered anew, equal ones stay equal.

Lists are cut to a few entries. There is no build fingerprint and no address in them.

## Devices

| Name | Device |
|---|---|
| `shield` | NVIDIA SHIELD TV, Android 11 |
| `philips` | Philips 48OLED806, Android 11 |
| `sony` | Sony XR-77A80J, Android 12 |
| `onn` | onn 4K Pro, Android 14 |
| `hisense` | Hisense U7 with Google TV, Android 14; its tester had removed the names of some apps |

## `foreground-*.txt`

The lines of `02-activity.txt` and the `mWakefulness=` line of `09-power.txt` of a report, in the
order the query prints them.

| File | State |
|---|---|
| `foreground-shield-home.txt` | the launcher |
| `foreground-shield-app.txt` | a video app |
| `foreground-philips-app.txt` | a live TV app (the only state reported from this TV) |
| `foreground-sony-input.txt` | an HDMI input: the TV's input app |
| `foreground-sony-app.txt` | a video app |
| `foreground-onn-home.txt` | the launcher |
| `foreground-onn-app.txt` | a video app |
| `foreground-hisense-app.txt` | reported as the home screen; an app whose name the tester removed |
| `foreground-hisense-input.txt` | an HDMI input: the TV's input app |
| `foreground-hisense-playing.txt` | a video app |
| `foreground-asleep.txt` | invented: `foreground-hisense-playing.txt` with the wakefulness `Asleep` |
| `foreground-dreaming.txt` | invented: `foreground-sony-app.txt` with a screensaver and `Dreaming` |
| `foreground-dozing.txt` | invented: `Dozing` and no line for the activity |

## `media-*.txt`

`04-media-session.txt` of a report after a clock line. The reports have no clock line: it is
invented, a few seconds after the newest update of a session. The list of the apps that played
last is left out.

| File | State |
|---|---|
| `media-shield-home.txt` | no session for the media keys; a music app without media, with custom actions |
| `media-shield-playing.txt` | a video plays; its title has a comma |
| `media-shield-paused.txt` | a video and a music app, both paused |
| `media-shield-lines.txt` | a video whose description has several lines; the two lines that look like fields are invented |
| `media-philips-live.txt` | a live TV app whose position is the time of day (a round number here); the TV's input app, inactive; two sessions without a state |
| `media-sony-input.txt` | an HDMI input: the session of the TV's input app, with the input's label as title |
| `media-sony-playing.txt` | a video plays, and the TV prints no title |
| `media-onn-home.txt` | no session for the media keys; two Bluetooth sessions with an error text |
| `media-onn-playing.txt` | a video plays |
| `media-onn-paused.txt` | a video is paused |
| `media-hisense-app.txt` | the session of the media keys is the last one, inactive and without a state |
| `media-hisense-input.txt` | an HDMI input: the session of the TV's input app, playing without metadata |
| `media-hisense-playing.txt` | a video plays |

## `inputs-*.txt`

`06-tv-input.txt` of a report. The inputs and their hardware are complete; the lists of clients,
services, callbacks and connections, which are not read, are cut.

| File | State |
|---|---|
| `inputs-sony-input.txt` | HDMI 3 is shown; a device is connected there |
| `inputs-sony-app.txt` | a video app is in front; the device is still connected |
| `inputs-philips-app.txt` | a live TV app is in front (the only state reported from this TV); no device told by HDMI-CEC |
| `inputs-hisense-app.txt` | an app is in front; nothing plugged in |
| `inputs-hisense-input.txt` | HDMI 2 is shown; a device is connected there |
| `inputs-hisense-playing.txt` | a video app is in front; the device is still connected |
| `inputs-shield-home.txt`, `inputs-onn-home.txt` | the launcher; inputs of apps only |

## `apps-*.txt`

`07-launcher-apps.txt` of a report, cut to six to eight activities; the number at the top is that
of the file. `apps-shield.txt`, `apps-philips.txt`, `apps-sony.txt`, `apps-onn.txt`: the list does
not depend on the state of the TV. The Hisense tester had removed the list.

## `input-labels.txt`

Invented as a whole: no report holds the two settings yet. The form is that of AOSP
(`TvInputInfo.TvInputSettings`, the same in Android 11, 12 and 14), with the inputs of
`inputs-sony-input.txt`: three inputs with a label, one of them with the separators of the setting
in it, and two hidden inputs.
