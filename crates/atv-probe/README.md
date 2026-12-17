# atv-probe

A small command line tool that tests whether an Android TV works with the protocol client of the
Rust driver. It exists for devices the maintainers do not have: older TVs in particular, where it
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
atv-probe key 192.168.1.20 DPAD_CENTER --long
atv-probe app 192.168.1.20 com.google.android.youtube.tv
atv-probe voice 192.168.1.20 search.wav   # a spoken search; see below
```

`pair` creates a client identity and stores it in `atv-probe-cert.pem` and `atv-probe-key.pem` in
the current directory; the later commands use it. The key file is secret; delete both files when done, and remove "atv-probe" from the
paired remotes on the TV if it lists them.

Add `-v` to see protocol details.

`tls` also tries the remote service with the temporary identity, which the TV does not know, and
prints how the TV refuses it, for example `TLS alert CertificateUnknown`. The driver treats such an
alert as "pairing needed", so this line is especially useful in a report.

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

## What to report

Please send the output of `tls` and `connect`, with the make and model of the TV and its Android
version. If a command fails, its error output is the interesting part.

## Optional: testing an identity of the Python driver

This is not needed for a device test. To check that an existing pairing of the Python driver keeps working, copy its two files from the
driver's configuration directory and pass them:

```shell
atv-probe connect 192.168.1.20 --cert androidtv_<id>_remote_cert.pem --key androidtv_<id>_remote_key.pem
```

This must connect without pairing again.
