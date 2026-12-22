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
  the entities the driver offers for it, for a SHIELD whether its installed apps are paired, and why the TV needs you
  if it does. A value the TV never reported is left out. The remote service version is the version of the remote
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
    4, 5, 5 … seconds. They apply to every connection of the TV: the remote control, Google Cast and the installed
    apps of a SHIELD. The defaults suit most TVs; short values cost the Remote's battery and network while a TV cannot
    be reached. A change applies from the next delay, without a restart;
  - back up the configured TVs and restore a backup. ‼️ A backup holds the pairing keys of the TVs: keep it private
    and use it only for the Remotes of your household. A restore replaces all configured TVs; they connect without
    pairing. A backup whose pairing cannot be read is refused and nothing changes;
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
- Retrieving the installed applications is not supported, except on an NVIDIA SHIELD paired for its apps in the
  preview (see [Installed apps of an NVIDIA SHIELD](#installed-apps-of-an-nvidia-shield)).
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
