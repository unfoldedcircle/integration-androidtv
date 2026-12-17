# atv-probe

A small command line tool that tests whether an Android TV works with the protocol client and the
Google Cast client of the Rust driver. It exists for devices the maintainers do not have: older TVs in particular, where it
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
atv-probe app 192.168.1.20 com.google.android.youtube.tv
atv-probe voice 192.168.1.20 search.wav   # a spoken search; see below
atv-probe cast 192.168.1.20        # the Google Cast receiver; needs no pairing; see below
```

`pair` creates a client identity and stores it in `atv-probe-cert.pem` and `atv-probe-key.pem` in
the current directory; the later commands use it. The key file is secret; delete both files when done, and remove "atv-probe" from the
paired remotes on the TV if it lists them.

Add `-v` to see protocol details.

`tls` also tries the remote service with the temporary identity, which the TV does not know, and
prints how the TV refuses it, for example `TLS alert CertificateUnknown`. The driver treats such an
alert as "pairing needed", so this line is especially useful in a report.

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

`voice` sends the audio of a WAV file to the TV as a voice search, the way the Remote's microphone
does, and prints how long the TV took to begin the voice session. The file must be PCM, 16-bit,
8 kHz, mono; another format is refused with a hint. To record or convert one:

```shell
say -o search.wav --data-format=LEI16@8000 "YouTube"                    # macOS, spoken by the computer
ffmpeg -i recording.m4a -ar 8000 -ac 1 -c:a pcm_s16le search.wav       # from a recording
sox recording.wav -r 8000 -c 1 -b 16 -e signed-integer search.wav
```

The TV needs to support voice (not every model does). The audio is not stored or logged.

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
   atv-probe 0.4.0 — Google Cast report for 192.168.1.20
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


## What to report

Please send the output of `tls` and `connect` (and of `cast` for a Google TV or a device with
Chromecast built-in), with the make and model of the TV and its Android version. If a command fails, its error output is the interesting part.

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
