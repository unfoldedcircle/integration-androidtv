# Requirements and Settings

## Requirements

- Only devices running the [Android TV Remote Service](https://play.google.com/store/apps/details?id=com.google.android.tv.remote.service)
  are supported.
  - ‼️ This service does not work on Fire TV devices.
- Only devices in the same network can be discovered.
- The mDNS protocol must be allowed in your network.
  - In most consumer networks the mDNS protocol is allowed and when the Remote and the Android TV device(s) are on the
  same network, the Remote should have no difficulties finding the device(s).
  - When using mesh networking or professional networking gear, mDNS may be disabled or only specific mDNS services may
    be allowed.  
    In such cases, please check the manufacturer's documentation on how to enable mDNS or specific mDNS services.
- When using DHCP: a static IP address reservation for the Android TV devices is recommended.  
  A fixed IP address can speed up reconnection after the Remote wakes up from standby.

## Setup of the preview

This section describes the setup of the preview of the rewritten driver, *Android TV (Preview)*. It runs on the
Remote's standard setup flow and is shown in the language of the Remote.

- **Search and pairing.** The setup searches the network for 10 seconds and lists every Android TV that answers, with
  its name and address. A TV that was found but does not answer, usually because an old pairing dialog is still open on
  it, is named; close the dialog or restart the TV, then select *Next* to search again. Enter the code the TV shows; a
  mistyped code is asked again while the TV keeps showing it.
- **The name on the TV.** The preview pairs as `<host name of the Remote> (Preview)`, so a TV keeps the pairing of the
  released driver and both drivers can control it.
- **Pair again.** A later setup offers *Pair a TV again*. A TV whose pairing was removed on the TV, or that has no
  pairing, is listed as `! <name> (<identifier>): <reason>` and preselected. Pairing again keeps the TV's identifier,
  name, options and entities, and finds the TV at a new address.
- **Configure a device.** A later setup offers *Configure a device*, in every setup, and preselects it. Its first page,
  *About this TV*, shows what is stored for the TV: its name, identifier and address, manufacturer and model, its
  Android version and the version of its Android TV Remote Service, whether it supports voice and offers push-to-talk,
  the entities the driver offers for it, for a SHIELD whether its installed apps are paired, for a TV with ADB whether
  the TV still knows the key, and why the TV needs you if it does. A value the TV never reported is left out. The remote service version is the version of the remote
  control service on the TV, not the TV's firmware. The page does not connect to the TV, so it shows the same while the
  TV is off. In the advanced setup the page with the TV's options follows.
- **Advanced setup.** Tick *Advanced setup* on the first page of the setup to:
  - enter the IP address or host name of a TV instead of searching, for a TV in another network segment;
  - set the options of a TV, after the pairing or with *Configure a device*: media information and volume through
    Google Cast with the volume step, and app names and icons from the internet. Options marked *Preview* are new and
    may change. Voice is not an option: see [Google voice commands](#google-voice-commands);
  - set the *long-press duration* of a TV, 500 to 3000 milliseconds, 800 by default: how long the driver holds a key
    for a long press whose length it decides (a `LONG` action of a device profile, a `_LONG` command of the
    [remote entity](command_mapping.md#remote-entity)). Raise it in steps of 200 ms for a TV that does not recognise a
    long press, for example of OK; it applies at once;
  - set the *connection wait* of a TV, 0 to 5000 milliseconds, 1500 by default, 0 for none: how long a key press that
    wakes the Remote waits for the TV's connection. Raise it for a TV that misses the key press that wakes the Remote,
    for example a SHIELD. Over 1500 the Remote may show a timeout while the key still reaches the TV. It applies at
    once;
  - set the *reconnection settings* of a TV, for expert users: the *initial delay*, 50 to 10000 milliseconds, 500 by
    default; the *maximum delay*, 50 to 300000 milliseconds, 5000 by default and not less than the initial delay; and
    the *growth factor*, 1.0 to 4.0 with one decimal, 2.0 by default. While a Remote uses a TV that cannot be reached,
    the driver tries again after the initial delay, then after a delay that grows by the factor with each failed
    attempt, up to the maximum, each shortened at random by up to a fifth. With the defaults that is about 0.5, 1, 2,
    4, 5, 5 … seconds. They apply to every connection of the TV: the remote control, Google Cast, the installed
    apps of a SHIELD and ADB. The defaults suit most TVs; short values cost the Remote's battery and network while a TV cannot
    be reached. A change applies from the next delay, without a restart;
  - set up ADB for a TV, for its inputs and installed apps: see [Inputs and installed apps with
    ADB](#inputs-and-installed-apps-with-adb);
  - back up the configured TVs and restore a backup. ‼️ A backup holds the pairing keys of the TVs: keep it private
    and use it only for the Remotes of your household. A restore replaces all configured TVs; they connect without
    pairing. A backup with a pairing or an ADB key that cannot be read is refused and nothing changes;
  - change the log level of the driver, for finding errors.

## Installed apps of an NVIDIA SHIELD

An NVIDIA SHIELD has a service of its own that lists its installed apps and starts them. The preview uses it next to
the Android TV Remote Service, only for the apps; the remote control does not depend on it.

- **Setup.** After the pairing, a TV that reports the manufacturer NVIDIA shows a second code, a six-digit *SHIELD
  code*, for its installed apps. A wrong or expired code, or one replaced by another device's request, is followed by a
  new code on the TV; after five codes the setup stops asking. In the advanced setup a page before the second code
  offers the installed apps with a checkbox; clear it to keep the built-in app list.
- **When it fails.** If the SHIELD does not answer, does not offer its apps, refuses the pairing, or five codes did not
  pair it, the setup says why and offers to continue without the installed apps: the TV is stored with its Android TV
  pairing and the built-in app list.
- **SHIELDs configured before.** While a SHIELD is configured, a later setup offers *Pair the apps of a SHIELD*, also
  outside the advanced setup. It pairs the installed apps of the chosen TV without pairing the TV again; its entities,
  options and buttons stay. Choosing another TV ends with a message that it is not a SHIELD with installed apps. The
  same action pairs the apps again when the SHIELD no longer knows the pairing, for example after a factory reset: the
  TV is then listed as `! <name> (<identifier>): pair the apps of the SHIELD again: the SHIELD no longer knows the
  pairing` and preselected.
- **The source list** of a paired SHIELD is its apps screen: the enabled apps with a TV launcher entry, by the names
  the SHIELD gives them, sorted by name. It is read at every connection and follows the SHIELD's reports of installed,
  updated and removed apps while a Remote uses it; the last list is kept, so it is there right after a restart. Until
  the first list is read, the built-in list is shown. Buttons and activities made with built-in app names keep working.
- **Starting an app** goes through the SHIELD, which answers whether it started the app. While the SHIELD's app service
  is not connected, an app opens by the link of the built-in app list, or else through the Play Store, which may show
  the app's page with *Open* first. The advanced option *Open an app through the Play Store when the SHIELD's app
  service is not connected* is on by default; turned off, such a command fails instead.
- **Turning them off.** In the advanced setup, *Configure a device* shows *Installed apps of the SHIELD* for a paired
  SHIELD; clear it to remove the pairing. The driver also asks the SHIELD to forget it and deletes the kept list.
  Removing the TV does the same.
- **What is stored.** With the TV: the key and certificate the SHIELD issued, a client identifier of the pairing (one
  per TV and Remote, so that another Remote's pairing stays), the fingerprint of the SHIELD's certificate, the mark that
  the SHIELD forgot the pairing, and the option for the Play Store. ‼️ A backup holds the SHIELD's pairing as well as
  the Android TV pairing. The kept list is in the driver's data directory and not in a backup; it is read again from
  the SHIELD.

## Inputs and installed apps with ADB

ADB (Android Debug Bridge, network debugging) tells what the Android TV Remote Service does not: the inputs of the TV,
its installed apps, and what plays. The preview can use it next to the Android TV Remote Service. It is off until you set it up for a
TV, and the remote control does not depend on it: without ADB, or while ADB does not answer, the TV works as before.

### What you get

- **The source list** of the TV is its inputs, by the names you gave them on the TV, followed by its installed apps, by the
  names the TV shows for them. An input you hid on the TV is not in the list; an input with nothing plugged in is. The
  list is read each time the driver connects and when the TV wakes up, so a new app is there after that. The last list
  is kept for the time ADB does not answer. A SHIELD whose apps are paired keeps the
  [apps of that pairing](#installed-apps-of-an-nvidia-shield) and gets nothing more from ADB, since it has no inputs.
- **Selecting an input** shows it on the TV, also on many TVs that ignore the input keys of a remote. Philips and Sony
  TVs need a way of their own, which the driver knows; every other TV is asked in the way of Android. If your TV does
  not show the input, please [tell us](https://github.com/unfoldedcircle/integration-androidtv/issues/292).
- **Opening an app** starts it directly. An app that Android archived to save space is in the list like the others;
  opening it installs it again, as on the TV itself.
- **What plays** in the app in front is shown by the media player: title, artist, album, duration, position, whether it
  plays or is paused, and its picture, for every app that tells Android what it plays. What an app plays in the
  background is not shown. ADB cannot seek.
  - With the option *Media information from Google Cast*, what Google Cast reports comes first when it has a title;
    otherwise what ADB tells is shown. The two are never mixed.
  - Seeking needs that option, and works while the app in front is the one Google Cast reports. While another app, an
    input or the home screen is shown, a seek is refused: it would move something else than what you see, for example a
    paused video of Google Cast in an app behind.
  - The picture of what plays comes from the TV itself. Not every app gives one.
- **The input the TV shows** is the source and the title of the media player while the TV shows one of the inputs of its
  source list. The TV does not tell when its input changes, so the driver asks it: when another app comes to the front,
  after the Remote selected an input, and every 10 seconds while an input is shown. If you switch from one input to
  another with the remote of the TV, the Remote follows within about 10 seconds.
- **The picture of the app in front**, while nothing with a picture plays, is the one the TV shows for the app: its
  banner, or its icon. The pictures are loaded from the TV once, kept by the driver, and deleted with the app or when you
  turn ADB off. They need no internet.
- **Your own shell commands** on buttons, in macros and in activities: a command of the remote entity such as
  `ADB:settings get global device_name` is run on the TV. See
  [Shell commands of your own](command_mapping.md#shell-commands-of-your-own) for examples, the bounds and the log.
- Buttons and activities made before keep working, for example `HDMI 2` or the name of a built-in app. While ADB is not
  connected, an app opens by its link and an input by its key, as without ADB.

### What it means for the TV

‼️ Turn network debugging on only in a network you trust:

- Every device in the network that the TV once allowed can control the TV completely: install and remove apps, change
  settings, see the screen.
- Buttons, macros and activities of the Remote can run any command on the TV. The driver runs only the commands that you
  put there, as you wrote them. Their text is in the log of the driver: do not put a password into one.
- The connection is not encrypted, and the driver cannot check that it talks to the right TV.
- The driver makes a key for each TV. The key is stored with the TV and is in the backups of the driver: keep them
  private.
- The driver puts one small program on the TV, in its directory for temporary files. The program only reads, and is
  deleted when you turn ADB off.

### Prepare the TV

ADB needs Android 11 or newer. Fire TV and TVs older than Android 11 are not supported. The names of the menus differ
between TVs.

1. Turn on the developer options: open *Settings*, *System* (or *Device Preferences*), *About*, and select *Android TV OS
   build* (or *Build*) seven times.
2. Open *Developer options*, in *System* or *Device Preferences*, and turn on debugging:
   - **NVIDIA SHIELD**: *Network debugging*.
   - **Philips, Sony and many other TVs**: *USB debugging*. There is no separate switch for the network on most of them;
     if there is one, such as *Network debugging* or *ADB over network*, turn it on as well.
   - **Google TV with Android 14**, for example a Google TV Streamer, a Chromecast with Google TV or an onn 4K Pro:
     these offer only *Wireless debugging* with a pairing code. The driver does not support it, because the TV turns it
     off at every restart and changes its port. See below.
3. Give the TV a fixed address in your router, as for the remote control.

**An app that opens the port on Android 14.** [ADB Auto-Enable](https://github.com/mouldybread/adb-auto-enable) is an
example of an app for the TV that switches its debugging to port 5555 after every start. It is made by another
developer. We do not check or support it, and use it at your own risk: the app keeps full ADB rights on the TV and has a
web page of its own in your network. Its README describes the setup. After a restart such a TV can need several minutes
until ADB answers.

### Set it up

Start the setup of the integration, tick *Advanced setup*, and select *Set up ADB for a TV*. The TV has to be on.

1. **The port** is 5555 on most TVs. Change it for a TV that listens on another one.
2. **Allow the connection.** The TV asks *Allow USB debugging?*. Tick *Always allow from this computer* first, then allow
   it, within two minutes. If the TV already knows the key, it does not ask. The question shows only during this setup,
   never while you use the TV.
3. The driver checks that the TV keeps the key. Without the tick it does not, and the TV asks again. After three
   questions without success the setup ends, and nothing has changed.

If you cancel the setup while the TV asks, close the question on the TV as well. Allowing it then has no use: a new setup
makes another key, and the TV asks again.

| The setup says | What to do |
|---|---|
| ADB does not answer at the port | Check that debugging is on and the port is right. After a restart, wait some minutes |
| The TV offers only wireless debugging | See *Prepare the TV*, Google TV with Android 14 |
| The connection was not allowed on the TV | Close the question on the TV if it still shows, then select *Next* |

Run the same action again to change the port, or to allow the driver again.

### When the TV no longer knows the key

The TV is then listed as `! <name> (<identifier>): set up ADB again: the TV no longer knows the key` and preselected in
*Set up ADB for a TV*. The remote control keeps working. It happens after a factory reset, after the allowed keys were
cleared on the TV, and when the driver did not connect for 7 days, for example during a holiday: Android 11 and newer
forget a key after that time. *Disable ADB authorization timeout* in the developer options of the TV turns this limit off.

### Turn it off

In the advanced setup, *Configure a device* shows the checkbox *ADB* for a TV with ADB. Clear it to turn ADB off: the
driver deletes its key, its lists and its program on the TV; a TV that is off keeps the program, which does nothing by
itself. Removing the TV does the same.

The TV keeps the driver's key in its list of allowed keys, since ADB cannot remove it. To remove it, select *Revoke USB
debugging authorizations* in the developer options of the TV. This removes every allowed key, also those of other
programs. If nothing else needs it, turn off debugging on the TV as well.

### Checked devices

These devices were read with our test tool `atv-probe`, and not yet with the driver:

| Device | Android | |
|---|---|---|
| Philips 48OLED806 | 11 | inputs shown |
| Sony XR-77A80J | 12 | inputs shown |
| Hisense U7 | 14 | inputs shown; with ADB Auto-Enable |
| NVIDIA SHIELD TV | 11 | has no inputs |
| onn 4K Pro | 14 | has no inputs; with ADB Auto-Enable |

Other TVs may work. Your report is welcome in
[issue #292](https://github.com/unfoldedcircle/integration-androidtv/issues/292).

## Google voice commands

A TV that supports voice has a voice-assistant entity: the Remote's microphone button opens the voice search of the TV.
The driver streams what is said to the TV while the button is held, at 16 kHz, so the TV hears the words as they are
spoken; nothing is buffered. There is no option for it.

The driver finds out by itself whether a TV supports voice: when it pairs the TV, and at a connection where the TV
reports voice for the first time. The entity is added then, without a restart and without a setup, and the TV is
connected once more to use voice. A connection never removes it: a TV that no longer offers voice keeps its entity, and
a voice command then ends with an error. Only *Pair a TV again*, when the TV then reports no voice, removes it; the
media-player and remote entities stay.

TVs configured with an earlier version: a TV whose option *Google voice commands* was on keeps its voice-assistant
entity. Any other TV that supports voice gets it at its next connection, with nothing to do; so does a TV imported from
the Python driver without voice.

The voice entity of a TV offers two voice profiles:

- **Push-to-talk**: the TV listens as soon as the first words arrive, without opening a search screen first. Offered
  only for a TV that offers it; the driver learns this when it pairs with the TV and at every connection. Where it is
  offered, it is the preferred profile.
- **Voice search**: the driver presses the TV's search key and the Remote starts listening once the TV asks for the
  audio. Offered for every TV.

The profile is chosen on the Remote in the Web Configurator, globally or per activity, as for the profiles of other
voice assistants. Without a choice, the preferred profile is used. Choose *Voice search* for a TV
on which push-to-talk opens the Google Assistant instead of the voice search, or on which push-to-talk fails: a TV that
rejects push-to-talk ends that voice command with an error, and the driver uses the search key for the rest of the
connection.

A voice command waits for the TV's connection as long as a key press does, up to the TV's connection wait (1.5 seconds
by default), for example right after the Remote wakes up. A TV that
misses the first key after connecting can get a longer settle time in its
[device profile](command_mapping.md#settle-time-after-connecting).

## Limitations and Known Issues

- During the setup process, you have to enter a PIN code shown on your Android TV.
  - Please make sure that your Android TV is powered on and that no old pairing request is shown.
  - If pairing continuously fails, reboot your Android TV device and try again.
  - If sending commands doesn't work after pairing or the integration is repeatedly disconnected, try rebooting the
    Android TV device.
- Verify with the Google TV mobile app or the Google Home mobile app to send commands to the Android TV device.
  - If these don't work, neither will this integration.
- Not every app will work or supports all keycodes.
  - For example, some IP-TV apps don't support channel-up & down commands.  
- Retrieving the installed applications is not supported, except in the preview on an NVIDIA SHIELD paired for its apps
  (see [Installed apps of an NVIDIA SHIELD](#installed-apps-of-an-nvidia-shield)) and on a TV with ADB (see
  [Inputs and installed apps with ADB](#inputs-and-installed-apps-with-adb)).
  - The shown apps in the input selection list are a pre-defined list of common applications.
- Some devices, like TCL, become unavailable after they are turned off, unless you activate the `Screenless service`.  
  - Activate it under: Settings, System, Power and energy: Screenless service
- Voice commands need a TV whose Android TV Remote Service offers voice; the driver finds out when it pairs or connects
  to the TV. See [Google voice commands](#google-voice-commands).

See also the known issues of [Home Assistant's Android TV Remote Integration](https://www.home-assistant.io/integrations/androidtv_remote/#limitations-and-known-issues),
since it is using the same communication library.

## Application Settings

### Kodi

If navigation doesn't work within the Kodi app, an additional input controller needs to be configured first with the
original Android TV remote:

1. Start Kodi
2. Go to Settings, System, Input: `Configure attached controllers`
3. Select `Get more...`
4. Scroll down and select `TV Remote`
5. Configure buttons: select a button in the list with the original remote, then confirm it with the corresponding
   Remote Two button.
