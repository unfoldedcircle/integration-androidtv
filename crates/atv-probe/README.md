# atv-probe

A small command line tool that tests whether an Android TV works with the protocol client of the
Rust driver. It exists for devices the maintainers do not have: older TVs in particular, where it
is not known whether the TLS library of the driver can talk to them at all.

It prints a report that can be pasted into an issue. The report contains no keys and no pairing
code, and shortens the MAC address.

## Get it

Prebuilt binaries for Linux (x86-64, arm64), macOS (Apple silicon, Intel) and Windows (x86-64)
are attached to the `atv-probe` pre-releases of
[integration-androidtv](https://github.com/unfoldedcircle/integration-androidtv/releases).
Unpack the archive and run `atv-probe` in a terminal from the unpacked folder. Nothing is
installed.

- macOS: the binary is not signed. If macOS refuses to run it, remove the download mark first:
  `xattr -d com.apple.quarantine atv-probe`.
- Windows: run `atv-probe.exe` in PowerShell or the command prompt.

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
```

`pair` creates a client identity and stores it in `atv-probe-cert.pem` and `atv-probe-key.pem` in
the current directory; the later commands use it. The key file is secret; delete both files when done, and remove "atv-probe" from the
paired remotes on the TV if it lists them.

Add `-v` to see protocol details.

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
