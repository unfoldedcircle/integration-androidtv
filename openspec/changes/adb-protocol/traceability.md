# Traceability

Evidence for the requirements this change adds. "AOSP" is the ADB module of the Android Open
Source Project, `packages/modules/adb` (Apache-2.0); its files are named without that path.
`android_pubkey.cpp` is in `system/core/libcrypto_utils`. The reference clients are the crates
`adb_client` 4.0.1 and `libadb` 0.9.0 (MIT) and `Theodicean.SharpAdb` 0.0.11 (MIT), read only.
Nothing here has been tested by us on a TV yet; the device checks are tasks 8.x.

## adb-protocol

| Requirement | Evidence | Disposition |
|---|---|---|
| The TV's ADB service is reached over TCP | AOSP: `protocol.txt` (the connection message, the system description), `adb.h` (`A_VERSION`, `A_VERSION_SKIP_CHECKSUM`, `MAX_PAYLOAD`); #49 (port 5555 on a Philips TV) | new (design D2); device check 8.1 |
| Messages are checked and bounded | AOSP: `protocol.txt` (header, `magic`), `adb.cpp` (checksum skipped from version `0x01000001`, the smaller of both sizes) | new; our own limit of 256 KiB (design D2, Bounds) |
| A key the TV knows is authorised by its signature | AOSP: `protocol.txt` (`AUTH` types), `client/auth.cpp` (the signature over the token of 20 bytes, SHA-1 prefix, not hashed), `daemon/auth.cpp` | new (design D4); device check 8.2 |
| A new key is offered only on request | AOSP: `daemon/auth.cpp` (the dialog after a public key); the reference clients offer a connection without the public key | new; the offer is the caller's choice (design D4); device checks 8.2, 8.3 |
| The client's key is an RSA key in two forms | AOSP: `android_pubkey.cpp` (the structure of 524 bytes), `client/auth.cpp` (key size, the name after the key) | new (design D3) |
| A TV that requires TLS is told apart | AOSP: `adb.cpp` (`A_STLS` answered to the connection message of a TLS transport), `daemon/auth.cpp`; reports of Chromecast with Google TV on Android 14 in the Home Assistant community | new; TLS itself is not supported (design D5); device check 8.1 confirmed it on Google TV with Android 14 |
| A command returns its output and exit code | AOSP: `shell_protocol.h` (packet kinds), `SERVICES.TXT` (`shell:`), the feature `shell_v2` | new (design D7); device check 8.4 |
| A long-running command is a stream in both directions | AOSP: `shell_protocol.h` (standard input, close of standard input), `protocol.txt` (`WRTE`, `OKAY`) | new (design D6, D7) |
| Several streams run at once, within a limit | AOSP: `protocol.txt` (stream numbers, one `WRTE` until `OKAY`, `CLSE` as the answer to `OPEN`) | new; the limit of 8 is ours (design D6) |
| A small file is written to the TV | `unfoldedcircle-adbtv` writes its helper through a shell command; AOSP: `shell_protocol.h` (standard input carries any byte) | new; standard input instead of Base64 (design D8); device check 8.5 |
| A silent connection counts as lost | Home Assistant's documentation of its Android TV integration (TVs that drop Wi-Fi in standby); `unfoldedcircle-adbtv` (a command as the liveness check); AOSP: `adb.cpp` (an unknown destination is closed) | new; a round trip without a process (design D9); device checks 8.6, 8.8 |
| The end of a connection says what to do next | ADR 0003; the living spec `connection-lifecycle` (the owner reconnects) | new (design D10) |
| Nothing secret is logged | the living spec `androidtv-remote-protocol` (the same rule for the Android TV Remote protocol) | new; command input and output count as private (design D11) |
