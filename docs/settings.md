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
- **Advanced setup.** Tick *Advanced setup* on the first page of the setup to:
  - enter the IP address or host name of a TV instead of searching, for a TV in another network segment;
  - set the options of a TV, after the pairing or with *Configure a device*: media information and volume through
    Google Cast with the volume step, app names and icons from the internet, and
    [Google voice commands](#google-voice-commands). Options marked *Preview* are new and may change;
  - set the *long-press duration* of a TV, 500 to 3000 milliseconds, 800 by default: how long the driver holds a key
    for a long press whose length it decides (a `LONG` action of a device profile, a `_LONG` command of the
    [remote entity](command_mapping.md#remote-entity)). Raise it in steps of 200 ms for a TV that does not recognise a
    long press, for example of OK; it applies at once;
  - back up the configured TVs and restore a backup. ‼️ A backup holds the pairing keys of the TVs: keep it private
    and use it only for the Remotes of your household. A restore replaces all configured TVs; they connect without
    pairing. A backup whose pairing cannot be read is refused and nothing changes;
  - change the log level of the driver, for finding errors.

## Google voice commands

With the option *Google voice commands* of a TV, the Remote's microphone button opens the voice search of the TV. The
driver streams what is said to the TV while the button is held, at 16 kHz, so the TV hears the words as they are
spoken; nothing is buffered. The option asks the TV for voice when the driver connects; a TV without voice ends a voice
command with an error.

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

A voice command waits up to 3 seconds for the TV's connection, for example right after the Remote wakes up. A TV that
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
- Retrieving the installed applications is not supported.
  - The shown apps in the input selection list are a pre-defined list of common applications.
- Some devices, like TCL, become unavailable after they are turned off, unless you activate the `Screenless service`.  
  - Activate it under: Settings, System, Power and energy: Screenless service
- Voice commands are a recently reverse-engineered feature and may not work on all devices. See
  [Google voice commands](#google-voice-commands).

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
