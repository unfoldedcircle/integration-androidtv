# Android TV integration for Remote Two/3 Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased
_Changes in the next release_

### Fixed
- Preview of the Rust rewrite: after a seek in YouTube the time on the Remote is no longer 1 to 3 seconds ahead of the TV ([#324](https://github.com/unfoldedcircle/integration-androidtv/issues/324)). While the video loads, Google Cast reports it as playing at speed 0; the entity shows `BUFFERING` for that time.
- Preview of the Rust rewrite: a video that was left with the back button is no longer shown as playing ([#149](https://github.com/unfoldedcircle/integration-androidtv/issues/149)). YouTube does not report that through Google Cast, so the app is asked every 5 seconds while something plays or is paused. `atv-probe cast` shows these answers, too.
- Preview of the Rust rewrite: the button press that wakes the Remote is no longer lost when the driver finds out at that moment that the TV supports voice, for example at the first connection after an import from the Python driver ([#108](https://github.com/unfoldedcircle/integration-androidtv/issues/108)). The driver then connects a second time, and the press now waits for that connection.
- Preview of the Rust rewrite, and `atv-probe` 0.10.3: the end of a command or of the helper program on a TV no longer ends the whole ADB connection with "protocol error: data on stream … before the data sent before was acknowledged" when its output is read late, for example after the computer slept ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). Android sends the rest of the output of a command that ended without waiting for the client; the client keeps it now, at most 1 MiB, until it is read.
- Preview of the Rust rewrite, and `atv-probe` 0.10.3: after the computer or the program stood still, an ADB connection that is still alive no longer ends by chance with "nothing received from the TV for 25s" ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). What the TV sent meanwhile is read before.
- Preview of the Rust rewrite: a TV can be entered in the advanced setup by its `.local` host name, and a TV imported from the released driver with such a name is connected ([#314](https://github.com/unfoldedcircle/integration-androidtv/issues/314)). The executable is now linked to the C library of the Remote (glibc 2.34 or newer), like the released driver, so host names and the driver's internet requests are resolved by the Remote's system: names announced in the local network, and names of the network's DNS server with the same rules as the Remote's other programs. Before, it was a static executable with its own resolver, which did not resolve `.local` names and failed with some DNS servers.
- Preview of the Rust rewrite, and `atv-probe`: a pause in the network of a TV no longer ends the helper program that tells what the TV shows and plays over ADB, as long as the connection itself is not lost ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). A pause of 10 seconds was enough before, less than the 25 seconds after which the connection counts as lost; the driver starts an ended helper again only three times in a row. `atv-probe adb helper watch` (0.10.2) also prints why the helper ended next to the events, so the reason is in a file the output is written to.
- Preview of the Rust rewrite, compared with the released driver: a button press that wakes the Remote from standby reaches the TV once the driver has connected to it, within 1.5 seconds, instead of failing until the second press ([#108](https://github.com/unfoldedcircle/integration-androidtv/issues/108)); a TV that is not connected by then is answered "service unavailable" as before. The SDK holds the command while the TV connects.
- Preview of the Rust rewrite: the app shown for a TV no longer changes to `com.google.android.tv.remote.service` when the TV's own keyboard reports; that package is a placeholder of the TV, not an app.
- The preview presents itself to the Remote with the identifier and name of its archive (`androidtv_rs`, "Android TV (Preview)") also once it runs, not as the built-in Android TV driver.
- Preview of the Rust rewrite, compared with the released driver: the Google Cast media of the app before is no longer shown after a switch to another app, and shows again when that app returns ([#76](https://github.com/unfoldedcircle/integration-androidtv/issues/76), [#149](https://github.com/unfoldedcircle/integration-androidtv/issues/149)); a lost Google Cast connection is opened again while the TV is used, instead of only after the TV was switched off and on; the mute toggle and the volume steps through Google Cast start from what the TV reports, so a mute with the TV's own remote is undone and two steps in a row add up.
- Protocol crate of the Rust rewrite: `Session::closed()` is cancel-safe. A wait for the end of a session that is dropped, for example in a `select!`, no longer loses why the session ended; every call returns the reason.
- `atv-probe` archives contain `THIRD-PARTY-LICENSES.md`: the licences of the crates the program is built from and the notices of the Android TV and Google Cast protocol definitions compiled into it. Archives up to 0.2.0 had only the project's own licence.

### Added
- Preview of the Rust rewrite: your own shell commands on a TV with ADB ([#49](https://github.com/unfoldedcircle/integration-androidtv/issues/49), [#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). A command of the remote entity that starts with `ADB:`, for example `ADB:settings get global device_name`, is run by the shell of the TV as written, from a button, a macro or an activity. It is answered with the result of the command, and is ended after 5 seconds. A button held on the remote screen or on a page runs its command once; on the activity screen press it only shortly, because the repetitions the Remote sends there are refused. A device profile can hold such commands too, in an entry with `adb`; the shipped profiles have none. The text of a command is in the log, so do not put a password into one; what the TV answered is logged only when a command fails. The setup of ADB says that buttons can run commands on the TV. Examples and bounds are in `docs/command_mapping.md`.
- Preview of the Rust rewrite: with ADB set up for a TV, the media player shows what the app in front plays, for every app that tells Android what it plays and not only for Google Cast: title, artist, album, duration, position, the state (playing, paused, buffering) and the picture, which comes from the TV itself ([#49](https://github.com/unfoldedcircle/integration-androidtv/issues/49)). Between two videos, when an app such as YouTube tells no title for a moment, the title and the picture stay for up to 2 seconds. A TV with ADB has the features for artist, album, position and duration; seeking stays with Google Cast. With the option "Media information from Google Cast", what Google Cast reports comes first when it has a title, and the two are never mixed; a seek is refused while another app than the one Google Cast reports, or an input, is shown. While the TV shows one of its inputs, the name of that input is the source and the title, also after the input was switched with the remote of the TV, which the Remote follows within about 10 seconds ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). The app in front is the one that the Android TV Remote Service or ADB reported last, so a TV that does not report its app gets it from ADB. While nothing with a picture plays, the picture is the one the TV shows for the app, its banner or its icon: loaded from the TV once, kept by the driver (within the 16 MB of the kept images), and deleted with the app or when ADB is turned off. Tested against a simulated TV only so far.
- Preview of the Rust rewrite: the inputs and the installed apps of a TV as its source list, through ADB (Android Debug Bridge, network debugging), for TVs with Android 11 or newer ([#49](https://github.com/unfoldedcircle/integration-androidtv/issues/49), [#59](https://github.com/unfoldedcircle/integration-androidtv/issues/59), [#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). It is off until the new action "Set up ADB for a TV" of the advanced setup turns it on: it says what network debugging means for the TV, takes the port, has the driver's key allowed on the TV, and checks that the TV keeps it. The source list then has the inputs by the names they have on the TV, and the installed apps by theirs; it is read at every connection and kept for the time ADB does not answer. Selecting an input shows it also on TVs that ignore the input keys: a Philips or Sony TV is asked through its own TV app, a Sony TV without that app by the key of the HDMI port, any other TV by the address of the input. Existing buttons keep working, and while ADB is not connected, apps and inputs are opened as before. A TV that no longer knows the key is marked in the setup, and its remote control keeps working. ADB is turned off on the options page of the TV. The driver has been tested with ADB only against a simulated TV so far; the guide (`docs/settings.md`) names the devices that were read with `atv-probe`.
- `atv-probe` 0.10.3: `adb helper watch` and `adb watch` say when the program itself stood still, for example because the computer slept, so that the end of a connection after it is not taken for a fault of the TV ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). `adb helper watch` also shows how fast the TV answers: a line for an answer that took a second or longer, and the shortest, longest and average time at the end.
- `atv-probe` 0.10.2: on a Sony TV `adb input` names the TV's own TV app first, and presses the key of HDMI 1 to 4 only if the TV does not have it ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). A TV answers for its app, but not whether it took a key.
- `atv-probe` 0.10.1: `adb input` shows an input on Philips and Sony TVs too, which need a way of their own ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292), [#49](https://github.com/unfoldedcircle/integration-androidtv/issues/49)). It asks the TV for its manufacturer and model and picks the methods known for it: on a Philips TV the address of the input with the TV's own TV app, then the address alone; on a Sony TV the key of HDMI 1 to 4, for another input its TV app, then the address alone; on every other TV the address alone, as before. The next method is tried only when the TV answered that nothing was started. `--method address|tv-app|key` tries one of them alone (`passthrough` still works for `address`), and the output says which one was used, for a report. The input can be given as `HDMI 2`, or by the last part of its identifier (`HW3`). With a device connected by HDMI-CEC the check no longer says "NOT the input you asked for" when the TV names the device instead of its port.
- `atv-probe` 0.10.0: `adb` shows what the driver will read from a TV over ADB, for the checks of TVs before the driver uses it ([#292](https://github.com/unfoldedcircle/integration-androidtv/issues/292)). From the TV's own commands: `adb foreground <host>` the app in front and whether the TV is awake, `adb media <host>` what plays with state, position and title, `adb inputs <host>` the inputs with kind, HDMI port, connected device, the label you gave them and the one the TV shows, `adb apps <host>` the apps of the TV's launcher. `adb input <host> <input>` shows an input and `adb launch <host> <package>` opens an app, and each prints 2 seconds later what the TV shows. `adb helper …` checks a small helper program that the probe writes to the TV as one file in `/data/local/tmp` and runs there only while a command needs it. It only reads: `helper info` says whether it starts and what it can do on this TV, or why not; `helper apps [--banners <dir>]` lists the apps with their names and saves their banners or icons; `helper banner` saves one image; `helper inputs` lists the inputs with the TV's labels; `helper watch [--seconds <n>] [--artwork <dir>]` prints the app in front and what plays with title, artist, album, duration and artwork as they change; `helper remove` deletes the file. When the helper cannot start or ends, the probe prints the helper's own error text for a report. `adb report` saves two more outputs, the TV's uptime and the labels of the inputs. Android 11 and later.
- ADB client of the Rust rewrite, crate `adb-client`: what a TV tells and does over ADB. Fixed read-only queries of the TV's shell for the app in front with the wakefulness, the media sessions with state, position and title, the inputs with kind, HDMI port, state, connected device and the one being shown, the labels the user gave the inputs and the inputs the user hid, and the launcher's apps; an output the crate does not recognise is told apart from "nothing". Two switches: show an input by its identifier, in the way a TV needs (its address, its address with the TV app of Philips or Sony, or the key of HDMI 1 to 4), and open an app by its package. And the client of a helper program on the TV (`tools/adb-helper`, a Java program built into one committed dex file that the crate embeds; `cargo build` needs no JDK): it lists the apps with their names, delivers banners, icons and artwork as bounded images named by a hash, lists the inputs with their labels, and pushes the app in front and the media sessions with title, artist, album, duration and position as they change. The helper only reads, runs as long as its ADB stream, says what it can do on a TV, and ends itself when Android's system process restarts; the crate never starts it again by itself and classifies every end for its owner. With a simulated helper in `fake-tv` for the tests. Tested on two streaming boxes so far, a SHIELD TV with Android 11 and an onn 4K Pro with Android 14; the driver does not use it yet.
- `atv-probe` 0.9.0: `adb` checks a TV's ADB service (Android Debug Bridge, port 5555), which gives what the remote protocol cannot: the names of the installed apps, the app in the foreground, what plays and the TV's inputs ([#49](https://github.com/unfoldedcircle/integration-androidtv/issues/49)). It needs network debugging (USB debugging on most Philips and Sony TVs) turned on in the TV's developer options; wireless debugging with a pairing code, the only form on Google TV with Android 14, is not supported. `adb info <host>` reports the protocol, the TV's properties and features without offering a key, so nothing shows on the TV; only `adb authorise <host>` offers the probe's key, which the TV asks to allow in a dialog, and stores it in a file only the owner can read; `adb shell` runs a command with its output, error text and exit code, `adb push` writes a file to `/data/local/tmp`, `adb watch` keeps the connection and reports how it ends, for example at standby. `adb report <host> --out <dir>` saves the output of a fixed list of read-only commands into files for an issue: read them before you share them, they hold the names of the installed apps, the title of what plays and the names of the TV's inputs.
- ADB client of the Rust rewrite: a new crate `adb-client` that connects to a TV's ADB with the user's consent on the TV, with a simulated device for its tests. The driver does not use it yet.
- Preview of the Rust rewrite: the installed apps of an NVIDIA SHIELD as its source list, instead of the built-in list ([#59](https://github.com/unfoldedcircle/integration-androidtv/issues/59)). After the Android TV pairing, the setup pairs a SHIELD's apps with a second code the SHIELD shows, asks for a new code after a wrong, expired or replaced one, and offers to continue without the apps when the SHIELD does not answer or does not pair; the advanced setup can leave them out. A SHIELD configured before gets them with the new menu action "Pair the apps of a SHIELD", offered while a SHIELD is configured and listing only the SHIELDs, which also pairs again a SHIELD that forgot the pairing (marked on the device page). The source list is the SHIELD's enabled TV apps by their names, read at every connection, updated about 2 seconds after the SHIELD reports an installed, updated or removed app, and kept across restarts. A selected app is started by the SHIELD, which answers whether it started it; while the SHIELD's app service is not connected, an app opens by the built-in app's link, or else through the Play Store, which may show the app's page first. The advanced option "Open an app through the Play Store …" of a SHIELD, on by default, turns that last step off. The settings page of a paired SHIELD can turn the installed apps off; the SHIELD is then asked to forget the pairing, as when the TV is removed. The pairing is stored with the TV and is part of a backup. The app in front shows its banner as the SHIELD shows it, after the image of the played media and before the app icon, without an option: the banners are loaded from the SHIELD itself after each list and report and kept by the driver across restarts (at most 16 MB for all SHIELDs), and removed with the app, the SHIELD's apps or the TV.
- SHIELD client of the Rust rewrite: a new crate `shield-remote` for the NVIDIA SHIELD's own remote service (TLS on port 8987), used next to the Android TV Remote protocol. It pairs with a six-digit code shown on the TV (the SHIELD issues the client's key and certificate), reads the host information also before pairing, lists the installed apps with name, category and banner address, launches an app by its package with a result, and reports installed, updated and removed apps; with a simulated SHIELD for its tests. Not tested on a SHIELD yet; the driver uses it for the installed apps of a SHIELD.
- `atv-probe` 0.8.0: `shield` checks the NVIDIA SHIELD's own remote service with that client before the driver uses it. `shield discover` finds SHIELDs with their device identifier and announced services; `shield info <host>` reports TLS, the fingerprint of the SHIELD's certificate, the access level, the offered services and the host information without pairing; `shield pair <host> [--name]` pairs with the code the TV shows, asks for a new code after a wrong, expired or replaced one, and stores the issued key and certificate, a client identifier and the SHIELD's fingerprint in files only the owner can read (`--dir`, the current directory by default); `shield apps <host>` lists the installed apps with category, TV app, enabled and banner address, and how many entries came before duplicates were removed, and with `--banners <dir>` downloads each app's banner image into a directory; `shield launch <host> <package>` prints the result and the time it took; `shield watch <host> [--seconds]` prints installed, updated and removed apps and the round-trip times; `shield unpair <host>` makes the SHIELD forget this client and deletes the identity. Every command warns when the SHIELD's certificate is not the one stored at pairing.
- Preview of the Rust rewrite: a voice-assistant entity for each TV that supports voice, `voice_assistant.<identifier>`, named after the TV in the language of the Remote. What is said is streamed to the TV's voice search at 16 kHz while the microphone button is held, with nothing buffered. The entity offers the voice profiles "Push-to-talk" (only where the TV offers it, then preferred) and "Voice search" (the TV's search key), chosen on the Remote in the Web Configurator per activity or globally. A voice command right after a wake waits up to 1.5 seconds for the TV's connection, as long as a button press does; a TV that rejects push-to-talk ends that command with an error and gets the search key for the rest of the connection. Whether a TV offers push-to-talk is learned at the pairing and kept up to date at every connection.
- Preview of the Rust rewrite: "Configure a device" in every setup, also without the advanced setup, preselected in the menu. Its first page shows what is stored for the TV, without connecting to it: name, identifier, address, manufacturer, model, the TV's Android version and the version of its Android TV Remote Service where the TV reported them, voice and push-to-talk support, the entities the driver offers, for a SHIELD whether its apps are paired, and why the TV needs the user. The versions are stored at the pairing and at every connection where they changed. In the advanced setup the options page follows.
- Preview of the Rust rewrite: a device profile can set the settle time after connecting, `settle_ms` from 0 to 2000 milliseconds, for a TV that misses the first key.
- `atv-probe` 0.7.0: `volume <host>` shows the volume the TV reports through the remote protocol with its output device (id, type, name), its control (none, incremental, variable) and its range, and every change (`--watch`); `--set <level>`, `--mute on|off` and `--adjust up|down|mute` (`--times <n>`) send the protocol's volume requests and print what the TV reports afterwards, to find out what a TV takes before the driver uses them. `keys <host>` sends every key typed on the keyboard as a key press until Ctrl+C or Ctrl+D (arrows to the D-pad, Enter OK, Esc back, letters, digits and punctuation, the function keys for the remote's other buttons) and prints what the TV reports meanwhile. In a text field of the TV, `keys` types through the TV's input method, as `--ime-mode text|type|key|off` says and Ctrl+T switches: by default it sets the field's whole text after each key, Backspace deletes and Enter runs the field's action (search, go, …); it prints the field, the keyboard and the text the TV confirms. `text <host> <TEXT> [--submit]` sets the text of the focused field and runs its action. `app <host> <app>` prints exactly what it sent and then, for `--wait <s>` seconds, the app the TV reports; `--package`, `--play-store`, `--start-playback`, `--dpad-up` (a D-pad press right before the link) and `--full` (all of them) set the other fields of the protocol's app link request, to find out what they do on a TV.
- Protocol crate of the Rust rewrite: an app link can also name the app to open it in, open that app's Play Store page when it is not installed, and ask the app to start playback (`launch_app_with`); `launch_app` is unchanged. The driver does not use them yet.
- Protocol crate of the Rust rewrite: text input through the TV's input method. The session reports the focused text field, its text and the keyboard, sets the whole text of the field in UTF-16 units with the newest ids, runs the field's action, types blind when no field is known, and sends input-method keys and keyboard requests. The driver does not use it yet.
- Protocol crate of the Rust rewrite: the volume report carries the output device, the volume control and the minimum, and level, range and mute state only when the TV sends them (only for an output device with a variable volume); the media-player entity no longer shows "not muted" for a TV whose sound goes through a receiver that reports no mute state. The session sets the volume level or mute and steps the volume for that output device. The driver does not use the requests yet.
- `atv-probe` 0.6.0: `--settle` is 100 ms by default, as the driver's settle time.
- Preview of the Rust rewrite: the media-player entity shows an image, served by the driver itself so that the Remote needs no access to the image's server: the image of the media Google Cast reports, scaled to the size the Remote shows (a Plex poster is asked for in that size), else the app's icon, else the Android TV image; the entity offers the image feature for every TV, also where its profile has none. With the option "App names and icons from the internet" of a TV, an app the driver has no name for is shown by its package name at once and by its name in the Google Play store as soon as it is found, with the store's icon; what was found is kept, and an app the store does not know is asked for again after 7 days, after any other failure after 15 minutes ([#81](https://github.com/unfoldedcircle/integration-androidtv/issues/81)). The setup says next to the option that Google receives the package name of each app that opens on the TV and the internet address of the network.
- Preview of the Rust rewrite: a setup on the Remote's standard setup flow. It searches the network and identifies each Android TV found by its certificate, pairs a TV with the code the TV shows, and pairs a TV again whose pairing was removed; a TV that needs pairing is marked with the reason where a TV is chosen. The advanced setup adds the address of a TV, the options of a TV, a backup and a restore of the configured TVs with their pairings, and the log level. Every text of the driver is shown in every language of the Remote ([#9](https://github.com/unfoldedcircle/integration-androidtv/issues/9)). The preview pairs as `<host name> (Preview)`, so that a TV keeps the pairing of the released driver.
- Preview of the Rust rewrite: a remote entity for each configured TV, `remote.<identifier>`, named after the TV in the language of the Remote. Its simple commands are the TV's keys (the media-player commands in upper case, the digits, `CURSOR_ENTER_LONG`, `HOME_LONG`, `BACK_LONG` and the profile's commands); any key code name or number and any `<key>_LONG` work too. `send_cmd` and `send_cmd_sequence` keep a pause of 200 ms unless the Remote gives one, a `hold` is one native long press, and a button held on the remote screen or a page holds the key on the TV until it is let go. A held button on the activity screen stops soon after it is let go, and a long press is always ended. With "Google Cast volume", its volume keys `VOLUME_UP`, `VOLUME_DOWN` and `MUTE_TOGGLE` go through Google Cast as for the media-player entity, and a held volume button is one step. It proposes a button mapping and two pages without words. Thanks to albaintor for the first remote entity in [#90](https://github.com/unfoldedcircle/integration-androidtv/pull/90) ([#91](https://github.com/unfoldedcircle/integration-androidtv/issues/91), [#23](https://github.com/unfoldedcircle/integration-androidtv/issues/23)).
- Preview of the Rust rewrite: a long-press duration per TV in the advanced setup, 500 to 3000 milliseconds, 800 by default, for TVs that do not recognise the driver's long press ([#165](https://github.com/unfoldedcircle/integration-androidtv/issues/165)).
- Preview of the Rust rewrite: reconnection settings per TV in the advanced setup, for expert users: the initial delay, 50 to 10000 milliseconds, 500 by default; the maximum delay, 50 to 300000 milliseconds, 5000 by default and not less than the initial delay; and the growth factor, 1.0 to 4.0, 2.0 by default. They apply to every connection of the TV (remote control, Google Cast, the installed apps of a SHIELD) from the next delay, without a restart, and are part of a backup. A TV stored before gets the defaults, so a TV that cannot be reached is tried about every 5 seconds instead of every 30 while a Remote uses it.
- Preview of the Rust rewrite: a connection wait per TV in the advanced setup, 0 to 5000 milliseconds, 1500 by default, 0 for none: how long a button press that wakes the Remote waits for the TV's connection, for a TV such as an NVIDIA SHIELD that misses that press with the 1.5 seconds every TV waited before. A voice command right after a wake waits as long. A changed value applies at once; it is part of a backup. The driver uses the SDK's new wait per device ([integration-rust-sdk#208](https://github.com/unfoldedcircle/integration-rust-sdk/issues/208)).
- Preview of the Rust rewrite: a media-player entity for each configured TV, with the identifier of the Python driver, so that activities, pages and button mappings keep working. It offers power (`on` and `off` only when needed, `toggle` always), the keys of the device's profile with short, long and double presses, the volume keys, apps by name, link or package, and the TV inputs. It shows the TV's state, the app in the foreground as source and title, the volume and mute, and the list of apps from the start. A long press is ended before the driver disconnects; a simple command of a profile with a name the Remote does not accept is left out and logged. Device profiles and the app list are files that ship with the driver.
- Preview of the Rust rewrite: the driver connects to the configured TVs while a Remote uses them, and reconnects with one retry policy: at once after a wake, then with growing delays up to 5 seconds by default. It finds a TV at a new address by the identifier in its certificate, and marks a TV whose pairing was removed on the TV instead of retrying.
- Preview of the Rust rewrite: the configured TVs are stored with their pairings in a file of the driver's own. On its first start in the configuration directory of the Python driver, it imports that driver's TVs and pairings once, without changing its files; each is deleted once no configured TV uses it any more. A damaged configuration is kept apart and the driver starts without TVs.
- `atv-probe` 0.5.0: `voice` sends voice as the maintainers' analysis of Android TV Remote Service 7.1 describes it (not yet tested on a TV): the audio format in "voice begin" (16 kHz by default), the raw audio in chunks of 200 bytes in real time, and a session the TV ends itself is stopped. Options to find out what makes voice reliable on a device: `--rate`, `--chunk`, `--pace realtime|fast`, `--legacy` (as androidtvremote2 sends, for comparison), `--voice-key search|assist|voice-assist`, `--ptt` (push-to-talk, where the TV offers it), `--home`, `--repeat` with `--pause`, `--tail` (silence until the TV ends the session); it reports per attempt what was sent, when the TV began and ended the session and its errors by name, and a summary. A WAV file in stereo or at 8 or 48 kHz is converted. `connect` and `voice` show whether the TV offers push-to-talk, its voice codecs and the version of its remote service; `connect --ptt` asks for push-to-talk. `--settle <ms>` on `connect`, `key`, `app` and `voice` sets how long after the TV's start the first key is sent (200 ms by default). Every command closes its connection gracefully.
- Protocol crate of the Rust rewrite: the TV's Android version is kept when it reports one (`DeviceInfo::os_version`).
- Protocol crate of the Rust rewrite: voice after the maintainers' analysis of Android TV Remote Service 7.1 (configurable sample rate and chunk size, raw audio, the TV's end of a session, declining a session nobody started, push-to-talk where offered, the TV's error codes by name); the former way stays as a legacy mode. The driver does not use voice yet. A session is ready 200 ms after the TV's start (a setting of the caller), since a Chromecast HD ignores a key sent at once; `atv-probe key` and a key press that connects the TV are no longer lost.
- `atv-probe` 0.4.0: `key --hold <ms>` holds a key as one native long press of 1 to 10000 milliseconds and prints when the start and the end of the long press were sent, to check how a TV handles a held key ([#98](https://github.com/unfoldedcircle/integration-androidtv/issues/98)); `--long` is the same as `--hold 800`.
- `atv-probe` 0.3.0: the `cast` command connects to the Google Cast receiver of a device (port 8009) without pairing, reports the TLS version and cipher suite, watches the receiver and media status, and can seek, set the volume and mute (`--seek`, `--volume`, `--mute`), for the device checks of the Google Cast client.
- `atv-probe` 0.2.0: the `voice` command sends a spoken search from a WAV file and reports how long the TV takes to begin the voice session; `tls` names the TLS alert with which a TV refuses an unknown identity.
- Preview of the Rust rewrite: an archive `Android TV (Preview)` (`androidtv_rs`) for every change of the `rust` branch, installable next to the Python driver.
- Preview of the Rust rewrite: Google Cast media information with the option of a TV: title, artist, album, media type, duration, the position and the playback state (playing, paused, buffering) of what the app in the foreground casts; `seek` through Google Cast, keeping the playback state. With "Google Cast volume", `volume_up` and `volume_down` change the volume by the TV's volume step, `mute_toggle` toggles the mute state Google Cast reports, `volume` sets the level, and the entity shows the volume Google Cast reports; the volume keys are pressed instead while Google Cast is not connected or reports a fixed volume.

### Known issues
- Preview of the Rust rewrite: a TV whose volume range disappears while it is connected, for example when its sound moves to an AV receiver, keeps showing its last volume: the Integration API has no value for "no volume".

### Changed
- Preview of the Rust rewrite: the option "Google voice commands" is removed. Every TV whose setup finds voice has its voice-assistant entity; a TV whose connection reports voice for the first time gets it then, without a restart or a setup, and is connected once more to use voice. A TV configured with an earlier preview whose option was on keeps its entity; one whose option was off gets it at its next connection, with nothing to do.
- Preview of the Rust rewrite and protocol crate: the driver waits 100 ms instead of 200 ms after connecting before the first key; a device profile can change it.
- Protocol crate of the Rust rewrite: it uses the full message definition of Android TV Remote Service 7.1, from the maintainers' analysis, with separate messages for each direction, instead of the shared message of androidtvremote2. Nothing the TV or the driver sees changes.
- Preview of the Rust rewrite, compared with the released driver's setup: a first setup or a reset no longer deletes the configured TVs before a new TV is paired, an aborted setup changes nothing; a search that finds nothing says how to make a TV findable and searches again instead of ending the setup; a mistyped code is asked again while the TV keeps showing it; the code field is empty; the address of a TV and the options are in the advanced setup only.
- Development: SDK updated to a retry policy that drivers can set ([integration-rust-sdk#213](https://github.com/unfoldedcircle/integration-rust-sdk/pull/213)); the preview builds it from the reconnection settings of each TV.
- Development: SDK updated again (a command that waits while its TV connects, own setup actions for some TVs only, a setup that ends once the driver has added a new TV's entities, images kept for the SHIELD's banners, the test client `TestRemote`).
- Development: SDK updated (its retry policy, the mark of a device that needs the user, the check of a backup before a restore, a backup note that warns about credentials); the preview retries with the SDK's retry policy, with the same timings.
- Development: plan work with OpenSpec and Architecture Decision Records; add the roadmap for the migration to Rust.

---

## v0.10.1 - 2026-12-07
### Changed
- Update ucapi to 0.8.0.
- Update androidtvremote2 to 0.3.3 ([#188](https://github.com/unfoldedcircle/integration-androidtv/pull/188)).
- Update pychromecast to 14.1.1 ([#183](https://github.com/unfoldedcircle/integration-androidtv/pull/183), [#186](https://github.com/unfoldedcircle/integration-androidtv/pull/186)).
- Update pillow to 13.0.0 ([#179](https://github.com/unfoldedcircle/integration-androidtv/pull/179)).
- Update sanitize-filename to 1.3.0 ([#184](https://github.com/unfoldedcircle/integration-androidtv/pull/184), [#192](https://github.com/unfoldedcircle/integration-androidtv/pull/192)).
- Update PyInstaller build image to 0.8.1.
- Ignore pyee >= 14 in dependabot (dropped Python 3.11 support).
- Update GitHub Actions dependencies ([#175](https://github.com/unfoldedcircle/integration-androidtv/pull/175), [#176](https://github.com/unfoldedcircle/integration-androidtv/pull/176), [#177](https://github.com/unfoldedcircle/integration-androidtv/pull/177), [#181](https://github.com/unfoldedcircle/integration-androidtv/pull/181), [#187](https://github.com/unfoldedcircle/integration-androidtv/pull/187)).
- Update pylint to 4.1.4 ([#178](https://github.com/unfoldedcircle/integration-androidtv/pull/178), [#191](https://github.com/unfoldedcircle/integration-androidtv/pull/191)).

## v0.10.0 - 2026-10-19
### Changed
- Update pyinstaller, websockets and zeroconf packages ([#174](https://github.com/unfoldedcircle/integration-androidtv/pull/174)).
- Update androidtvremote2 to 0.3.2 ([#170](https://github.com/unfoldedcircle/integration-androidtv/pull/170)).
- Update GitHub Actions dependencies and CI configuration ([#156](https://github.com/unfoldedcircle/integration-androidtv/pull/156), [#157](https://github.com/unfoldedcircle/integration-androidtv/pull/157), [#158](https://github.com/unfoldedcircle/integration-androidtv/pull/158), [#159](https://github.com/unfoldedcircle/integration-androidtv/pull/159), [#160](https://github.com/unfoldedcircle/integration-androidtv/pull/160), [#161](https://github.com/unfoldedcircle/integration-androidtv/pull/161), [#169](https://github.com/unfoldedcircle/integration-androidtv/pull/169), [#173](https://github.com/unfoldedcircle/integration-androidtv/pull/173)).

### Added
- Pure connection lifecycle state machine `src/connection_fsm.py` with full unit-test coverage
  ([spec 001](docs/specs/001-connection-lifecycle-state-machine.md), Phase 1). Not yet wired into the driver.
- Seek commands (fast-forward and rewind) for NVIDIA Shield TV profile ([#168](https://github.com/unfoldedcircle/integration-androidtv/pull/168)).

### Fixed
- Reconnection is now owned by the androidtvremote2 library alone: the command path no longer spawns competing reconnect tasks.
- Connected-check is based on the live transport instead of the stale `is_on` attribute.
- A changed device IP address is rediscovered while reconnecting, so the library can reconnect after a DHCP address change.
- Background tasks are tracked, cancelled on disconnect and their exceptions are logged instead of being swallowed.
- Chromecast connection no longer blocks the asyncio event loop (all devices could stall up to 10s per connect) ([#152](https://github.com/unfoldedcircle/integration-androidtv/pull/152)).
- Added type checks for icon and MEDIA_IMAGE_URL to prevent errors with unexpected data types.

## v0.9.0 - 2026-07-01
### Changed
- Use pinned GitHub Actions dependencies ([#151](https://github.com/unfoldedcircle/integration-androidtv/pull/151)).
- Update dependencies.
- Update PyInstaller Docker image to 3.11.13-0.7.0

## v0.8.5 - 2026-05-11
### Fixed
- App icon extraction error handling. Contributed by @albaintor, thanks! ([#142](https://github.com/unfoldedcircle/integration-androidtv/pull/142)).

### Changed
- Update ucapi to 0.6.0 ([#143](https://github.com/unfoldedcircle/integration-androidtv/pull/143)).
- Custom driver_id and name for non-release artifacts ([#144](https://github.com/unfoldedcircle/integration-androidtv/pull/144)).

## v0.8.4 - 2026-04-27
### Changed
- Update PyInstaller build image: PyInstaller 6.20.0 and updated dependencies.
- Update dependencies and GitHub actions.

## v0.8.3 - 2026-02-21
### Changed
- Update ucapi to 0.5.2 ([#129](https://github.com/unfoldedcircle/integration-androidtv/pull/129)).
- Update pyee to 13.0.1  ([#130](https://github.com/unfoldedcircle/integration-androidtv/pull/130)).
- Update Docker build image ([#131](https://github.com/unfoldedcircle/integration-androidtv/pull/131)).
- Update pillow to 12.1.1 ([#132](https://github.com/unfoldedcircle/integration-androidtv/pull/132)).

## v0.8.2 - 2026-01-15
### Changed
- Adapt journald log levels until the Remote supports native debug levels ([#127](https://github.com/unfoldedcircle/integration-androidtv/pull/127)).

## v0.8.1 - 2025-12-24
### Added
- New FULL_SCREEN command in Dune HD Homatic Profile ([#125](https://github.com/unfoldedcircle/integration-androidtv/pull/125)).

### Changed
- Use journald log levels if running as a systemd service ([#126](https://github.com/unfoldedcircle/integration-androidtv/pull/126)).

## v0.8.0 - 2025-12-22
### Added
- Google voice commands ([#120](https://github.com/unfoldedcircle/integration-androidtv/pull/120)).

### Changed
- Optimize Plex artwork image loading ([#80](https://github.com/unfoldedcircle/integration-androidtv/issues/80), [#113](https://github.com/unfoldedcircle/integration-androidtv/issues/113)).

### Fixed
- Improve media information handling if Chromecast is enabled ([#124](https://github.com/unfoldedcircle/integration-androidtv/pull/124)).

## v0.7.7 - 2025-12-04
### Fixed
- Fixed infinite update of media image url update using chromecast. Contributed by @albaintor, thanks! ([#115](https://github.com/unfoldedcircle/integration-androidtv/pull/115)).

### Changed
- If a client disconnects, the connections to the Android TV devices are no longer closed ([#111](https://github.com/unfoldedcircle/integration-androidtv/pull/111)).

## v0.7.6 - 2025-11-21
### Fixed
- Potential reconnection failures in some scenarios. Contributed by @albaintor, thanks! ([#83](https://github.com/unfoldedcircle/integration-androidtv/pull/83)).
- Crash when Chromecast publishes an artwork. Contributed by @albaintor, thanks! ([#99](https://github.com/unfoldedcircle/integration-androidtv/pull/99)).

### Changed
- Update androidtvremote2 library to 0.3.0 ([#107](https://github.com/unfoldedcircle/integration-androidtv/pull/107)).
- Update pychromecast library to 14.0.9 ([#101](https://github.com/unfoldedcircle/integration-androidtv/pull/101)).
- Update ucapi to 0.3.2 ([#100](https://github.com/unfoldedcircle/integration-androidtv/pull/100)).
- CI: bump GitHub Actions to newer major versions: actions/checkout v6, actions/setup-node v6, actions/download-artifact v6, actions/upload-artifact v5 ([#110](https://github.com/unfoldedcircle/integration-androidtv/pull/110), [#103](https://github.com/unfoldedcircle/integration-androidtv/pull/103), [#105](https://github.com/unfoldedcircle/integration-androidtv/pull/105), [#106](https://github.com/unfoldedcircle/integration-androidtv/pull/106)).

## v0.7.5 - 2025-09-18
### Added
- Identify Projectivity launcher as a home screen app ([#89](https://github.com/unfoldedcircle/integration-androidtv/pull/89)).
### Changed
- onn. Streaming Device 4K pro: using the default settings key instead of a long home press to access the settings menu ([#88](https://github.com/unfoldedcircle/integration-androidtv/pull/88)).
- Update the embedded Python runtime to 3.11.13 ([#97](https://github.com/unfoldedcircle/integration-androidtv/pull/97)).
- Enabled GitHub dependabot.
### Fixed
- qemu installation instructions.

## v0.7.4 - 2025-05-15
### Fixed
- Sporadic media image URL replacement with an invalid URL ([#75](https://github.com/unfoldedcircle/integration-androidtv/pull/75)).

## v0.7.3 - 2025-05-13
### Added
- Configurable volume step when using Google Cast volume control. Contributed by @albaintor, thanks! ([#72](https://github.com/unfoldedcircle/integration-androidtv/pull/71))
### Fixed
- Normal volume control with Android TV keycodes (regression in v0.7.0) ([#72](https://github.com/unfoldedcircle/integration-androidtv/issues/72)).
### Changed
- Pre-select configure action in setup-flow if a device exists ([#73](https://github.com/unfoldedcircle/integration-androidtv/pull/73)).

## v0.7.2 - 2025-04-27
### Changed
- Sanitize metadata icon filename for file operations.

## v0.7.0 - 2025-04-26
### Added
- Google Cast for media info & seeking support. Contributed by @albaintor, thanks! ([#57](https://github.com/unfoldedcircle/integration-androidtv/pull/57))
  - This is currently a preview feature and must be enabled in the device configuration of the integration setup.
- External app name and icon metadata from Google Play. Contributed by @thomasm789, thanks! ([#60](https://github.com/unfoldedcircle/integration-androidtv/pull/60), [#67](https://github.com/unfoldedcircle/integration-androidtv/pull/67), [#66](https://github.com/unfoldedcircle/integration-androidtv/pull/66)).
- myCANAL application ([#55](https://github.com/unfoldedcircle/integration-androidtv/pull/55)).
- Set media player attribute "media_position_updated_at" ([feature-and-bug-tracker#443](https://github.com/unfoldedcircle/feature-and-bug-tracker/issues/443)).

### Changed
- Add a support article link and change the setup description in the first setup flow screen [#61](https://github.com/unfoldedcircle/integration-androidtv/pull/61).
- Update the embedded Python runtime to 3.11.12 and upgrade common Python libraries like zeroconf and websockets [#65](https://github.com/unfoldedcircle/integration-androidtv/pull/65)..
- Project structure refactoring and initial unit tests [#66](https://github.com/unfoldedcircle/integration-androidtv/pull/66).

## v0.6.3 - 2024-12-08
### Added
- Add device profile for "onn. Streaming Device 4K pro". 

## v0.6.2 - 2024-07-23
### Changed
- Create a one-folder bundle with pyinstaller instead a one-file bundle to save resources.
- Change archive format to the custom integration installation archive.
- Change default `driver_id` value in `driver.json` to create a compatible custom installation archive.

## v0.6.1 - 2024-07-21
### Fixed
- Add missing stop feature to Nvidia & Chromecast profiles ([#52](https://github.com/unfoldedcircle/integration-androidtv/issues/52)).

## v0.6.0 - 2024-06-14
### Added
- Allow manual URL / app-id option for app launch ([#47](https://github.com/unfoldedcircle/integration-androidtv/issues/47)).
- Quickline TV app. Added by @splattner, thanks! 
### Changed
- Update androidtvremote2 library to 0.1.1 ([#51](https://github.com/unfoldedcircle/integration-androidtv/pull/51)).

## v0.5.1 - 2024-05-14
### Added
- Profiles for TPV (Philips) TV and Dune HD Homatics media player. Contributed by @Kat-CeDe, thanks! ([#43](https://github.com/unfoldedcircle/integration-androidtv/pull/43))
- Apps 1und1 TV (Germany) and Arte.
- Special apps for TPV (Philips TV):
  - DVB-C/T/S switch to internal tuner
  - ATV Inputs opens a menu to change channels and inputs
  - ATV PlayFI open PlayFI Settings (Philips only)
  - ATV Now on TV opens an overview what is show on internal tuner
  - ATV Media opens a menu to browse connected media and play them
  - ATV Browser opens the web browser
### Fixed
- Update androidtvremote2 library to fix connection error. Discovered and fixed by @albaintor, thanks! ([#40](https://github.com/unfoldedcircle/integration-androidtv/issues/40)).

## v0.5.0 - 2024-04-01
### Added
- Support multiple Android TV instances and French translation. Contributed by @albaintor, thanks! ([#14](https://github.com/unfoldedcircle/integration-androidtv/issues/14)).
- New media-player features and device profiles (generic, Google Chromecast, NVIDIA Shield TV) ([#34](https://github.com/unfoldedcircle/integration-androidtv/pull/34)).
- Additional Google Android TV app mappings.
- Kodi app mapping and German setup translation. Contributed by @Kat-CeDe, thanks!
### Fixed
- Same Android TV device cannot be controlled by multiple Remote Two devices ([#39](https://github.com/unfoldedcircle/integration-androidtv/issues/39)).
- Improved reconnection handling ([#28](https://github.com/unfoldedcircle/integration-androidtv/issues/28)).
- Re-authenticate a configured device with an invalid certificate ([#36](https://github.com/unfoldedcircle/integration-androidtv/pull/36)).
- Power on/off command handling based on device state.
### Changed
- Enable logging for the androidtvremote2 module ([#28](https://github.com/unfoldedcircle/integration-androidtv/issues/28)).

## v0.4.6 - 2024-02-17
### Fixed
- Remove reconnect delay after standby. Requires new Remote Two firmware ([unfoldedcircle/feature-and-bug-tracker#320](https://github.com/unfoldedcircle/feature-and-bug-tracker/issues/320)).

## v0.4.5 - 2024-01-09
### Added
- More app mappings

## v0.4.4 - 2023-11-18
### Added
- Manual setup mode

## v0.4.3 - 2023-11-15
### Fixed
- Remove configured device if removed from configuration
- Set correct version in driver.json

## v0.4.2 - 2023-11-15
### Fixed
- Discovery exception during reconnect

## v0.4.1 - 2023-11-08
### Changed
- Use Python 3.11 and update dependencies

## v0.4.0 - 2023-11-07
### Added
- media-player features: menu, color_buttons, ff, rewind
- show device IP in setup discovery

### Fixed
- handle abort driver setup event
- setup flow retry handling

### Changed
- Use integration library 0.1.1 from PyPI
- Connection and state handling code refactoring, simplify media-player command handling
