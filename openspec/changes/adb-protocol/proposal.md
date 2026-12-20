# Proposal

## Why

The Android TV Remote protocol leaves gaps that users keep asking about (#49, #59):
- It cannot list the installed apps; only a SHIELD has a service for that (change `shield-apps`).
- It reports the foreground app only while the input method feature is active, and it has no
  information about what an app plays. Google Cast covers cast content only, not Netflix, Disney+
  or Kodi playing on the TV itself.
- Most TV sets (Philips, Sony) ignore its input keys, so HDMI inputs and settings such as ARC
  cannot be switched.

The Android Debug Bridge (ADB) of a TV can do all of this: it runs commands on the TV. It needs
the developer options and network debugging turned on at the TV, so it can only ever be an
optional mode for experienced users. This change builds the ADB client and the test tools for it,
so it can be checked on TVs before the driver uses it.

## What Changes

- **A new workspace crate `adb-client`**, a client of a TV's ADB service over TCP (port 5555),
  built like `androidtv-remote` and `shield-remote` (ADR 0005): a core without I/O and a thin
  Tokio layer (ADR 0011). It talks to the TV directly; no `adb` program and no ADB server.
  - The connection: the ADB messages, their checks and bounds, the TV's description and features.
  - Authorisation with an RSA key: a key the TV knows is accepted without anything on the screen.
    A new key is offered to the TV only when the caller asks for it, because the TV then shows
    its "Allow USB debugging?" dialog.
  - The client's key: generated, stored as PEM, and its public form as the TV stores it.
  - Commands: run a command and get its output and exit code; keep a long-running command open
    and exchange lines with it; write a small file to the TV.
  - Several streams at once, with the protocol's flow control, a liveness check and bounds on
    every message, output and wait.
  - A TV that asks for the TLS form of ADB ("wireless debugging" with a pairing code) is told
    apart; that form is a later change (design D5).
- **A simulated ADB device** in the test crate `fake-tv`, for end-to-end tests of the crate.
- **`atv-probe adb`**, commands to check a TV before the driver uses ADB: `info`, `authorise`,
  `shell`, `push`, `watch`, and `report`, which collects what the following changes need to know
  about a TV (design D13).
- **ADR 0011**: ADB is an optional further connection of a TV, in a crate of its own.

Not in this change: anything in the driver. Two changes follow after the device checks (decisions
of the maintainers, 2026-12-20):
- `adb-helper`: a small helper program that runs on the TV and reports app names, banners and
  media sessions (title, duration, artwork), with commands of the TV's shell as the fallback.
- `adb-features`: the driver. ADB as an option in the setup; the foreground app, installed apps
  and inputs as sources; media information of local playback; ADB commands in device profiles
  and through the remote entity.

Also not in this change: ADB over TLS with a pairing code, ADB over USB, file transfer by the
sync service, port forwarding, app installation, and keys over ADB (design D14).

## Capabilities

### New Capabilities

- `adb-protocol`: the client of a TV's ADB service. Covers the connection, the messages and their
  bounds, authorisation and the client's key, commands and streams, writing a file, liveness, how
  a connection ends, and what is never logged.

### Modified Capabilities

None. The Android TV Remote protocol and the driver's behaviour do not change.

## Impact

**Integration API.** None. The crate does not speak the Integration API and does not depend on
the SDK; no Integration API message or API version is involved.

**Stored data and upgrades.** Nothing the driver stores changes. `atv-probe` stores its ADB key
next to its other identities, in a file only the owner can read.

**New dependencies.**
- `rsa` 0.10 (MIT OR Apache-2.0), with its dependencies from the RustCrypto project
  (`crypto-bigint`, `pkcs1`, `pkcs8`, among others; the same licences). ADB authorises a client
  by an RSA PKCS#1 v1.5 signature with the SHA-1 prefix over a token the TV sends. `aws-lc-rs`
  does not create signatures with SHA-1 (design D4). Version 0.10 has the fix for
  RUSTSEC-2023-0071.
- `sha1` 0.11 (MIT OR Apache-2.0), already in the lock file: only the identifier of SHA-1 for
  that signature; nothing is hashed with it.

Everything else is in the workspace: `rcgen` with `aws-lc-rs` (key generation), `bytes`,
`thiserror`, `tokio`, `tracing`; `proptest` for development. `ring` and OpenSSL stay out
(ADR 0006).

**Code.**
- `crates/adb-client`: new crate.
- `crates/fake-tv`: a simulated ADB device.
- `crates/atv-probe`: the `adb` commands, README, version 0.9.0.
- `Cargo.toml`: the new workspace member and the two dependencies.
- `docs/adr`: ADR 0011; a note in ADR 0006.

**Systems.** None. Nothing is sent to the internet.

**Licences.** The crate is written from the protocol description of the Android Open Source
Project (`packages/modules/adb`, Apache-2.0); no code of it is copied. The crates `adb_client`
and `libadb` (both MIT) were read as references and are not dependencies (design D1).
