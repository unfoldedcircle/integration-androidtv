# atv-probe

A small command line tool that tests whether an Android TV works with the protocol client of the
Rust driver. It exists for devices the maintainers do not have: older TVs in particular, where it
is not known whether the TLS library of the driver can talk to them at all.

It prints a report that can be pasted into an issue. The report contains no keys and no pairing
code, and shortens the MAC address.

## Build

```shell
cargo build --release -p atv-probe
```

A C compiler is needed (for the TLS library). The binary is `target/release/atv-probe`.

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

`pair` stores the client identity in `atv-probe-cert.pem` and `atv-probe-key.pem` in the current
directory. The key file is secret; delete both files when done, and remove "atv-probe" from the
paired remotes on the TV if it lists them.

Add `-v` to see protocol details.

## What to report

Please send the output of `tls` and `connect`, with the make and model of the TV and its Android
version. If a command fails, its error output is the interesting part.

## Testing an identity of the Python driver

To check that an existing pairing of the Python driver keeps working, copy its two files from the
driver's configuration directory and pass them:

```shell
atv-probe connect 192.168.1.20 --cert androidtv_<id>_remote_cert.pem --key androidtv_<id>_remote_key.pem
```

This must connect without pairing again.
