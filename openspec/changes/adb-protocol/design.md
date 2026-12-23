# Design

## Context

See proposal.md for why. Constraints:
- ADR 0003: the owner of a TV's connections decides everything that is policy; protocol clients
  never reconnect.
- ADR 0005: the pattern of a protocol crate. A workspace crate without the SDK, the wire only, a
  core without I/O, stated bounds, typed errors, no secrets in the log.
- ADR 0006: `aws-lc-rs` is the only crypto provider; `ring` and OpenSSL are not built.
- ADR 0010: a vendor's or a further service is an optional connection next to the Android TV
  Remote protocol, in a crate of its own.
- ADR 0011 (new with this change): ADB is such a connection; what it is used for, and what
  running commands on a TV requires of the driver.

**Decisions of the maintainers (2026-12-20).**
- ADB is worth adding, as an optional mode for experienced users: off by default, offered in
  expert mode only.
- Pure Rust: no `adb` program, no ADB server, no C library for the protocol.
- The first version speaks classic ADB over TCP (port 5555, RSA authorisation). The design leaves
  the place for TLS (D5); wireless debugging with pairing is not planned (D5).
- `rsa` 0.10 is accepted as a dependency for the authorisation signature (D4).
- A helper program on the TV (change `adb-helper`) reports app names, banners and media sessions.
- Inputs become sources, device profiles get ADB commands, and the remote entity accepts a shell
  command (change `adb-features`).

**Sources of the facts.**
- **AOSP**: the ADB module of the Android Open Source Project, `packages/modules/adb`
  (Apache-2.0): `protocol.txt`, `adb.h`, `adb.cpp`, `client/auth.cpp`, `daemon/auth.cpp`,
  `shell_protocol.h`, and `libcrypto_utils/android_pubkey.cpp` of `system/core`. The crate is
  written from these descriptions; no code is copied.
- **Reference clients**, read only: the crates `adb_client` 4.0.1 and `libadb` 0.9.0 (MIT), the
  Python library `adb_shell` 0.4.4 (Apache-2.0) that Home Assistant uses, and
  `unfoldedcircle-adbtv` with its library `Theodicean.SharpAdb` (MIT).
- **Reports of users** in #49 and #59 and of the Home Assistant community.

Nothing here has been tested by us on a TV. Everything this design states about TVs is checked by
the device checks of tasks group 8.

### Current State Analysis

Measured against `rust` at `8b7fd19` (#288).

**ADB is not used anywhere.** No crate of the workspace names ADB or port 5555. The Python driver
(`main` at `7a498bb`) has no ADB either; PR 77 was a proof of concept in a fork. The migration
plan lists ADB as backlog after the cutover (`docs/specs/rust-migration/PLAN.md:274`), acceptable
"only as a pure implementation without adb server" (`docs/specs/rust-migration/research.md:171`).

**What the driver has instead.**
- The foreground app comes from the Android TV Remote session and is known only while the input
  method feature is active (`crates/androidtv-remote/src/session.rs:68`).
- Inputs are 14 fixed key codes (`crates/intg-androidtv/src/apps.rs:36`), which most Philips and
  Sony sets ignore (`docs/command_mapping.md`).
- A profile's command is a key code and an action only
  (`crates/intg-androidtv/src/profiles.rs:109`).
- Media information comes from Google Cast only.

None of it changes here.

**What this change can reuse.**

| Area | Where | Use |
|---|---|---|
| Core without I/O | `crates/shield-remote/src/core/session.rs:216`, `:270` (`handle`), `:301` (`deadline`) | The pattern of inputs, time and outputs |
| Errors classified for the owner | `crates/shield-remote/src/error.rs:139`, `:161` | The pattern (D10) |
| RSA key generation with `aws-lc-rs` | `crates/androidtv-remote/src/identity.rs:76-80` (`rcgen`, 2048 bits) | The same call; the new crate has no dependency on `androidtv-remote` (D1) |
| Tests of a crate | `crates/shield-remote/tests/` (`core_has_no_io.rs`, `log.rs`, `session_core.rs`, `simulated_shield.rs`) | The same set |
| Test servers | `crates/fake-tv/src/shield.rs:85`, `:325` | The simulated ADB device is a new module of this crate (D12) |
| Probe | `crates/atv-probe/src/main.rs:257-262` (command group), `src/shield.rs`, `src/files.rs:50-60` (private files) | An `adb` command group (D13) |

**The SDK.** Not used by the crate, and nothing is needed from it.

## Goals / Non-Goals

**Goals:**
- A tested client for everything the changes `adb-helper` and `adb-features` need: authorisation,
  short commands, long-running commands with input, writing the helper's file.
- Facts about real TVs from the probe before the next changes depend on them (D13).
- A place for TLS that needs no change to the core's users.

**Non-Goals:**
- Anything in the driver, the setup or the entities (`adb-features`).
- Interpreting the output of commands, and the helper program (`adb-helper`).
- Reconnecting, retries and backoff: the owner of the connection decides (ADR 0003).
- ADB over TLS and its pairing, ADB over USB, the sync service, port forwarding, app
  installation, screen capture, keys (D14).

## Decisions

### D1 A crate of its own: `adb-client`, written from the protocol description

Two layers, as in `shield-remote` (ADR 0005, ADR 0011):
- a core without I/O: the connection, authorisation, the streams and liveness are state machines.
  Received bytes, a request of the caller or the current time go in. Bytes to send, events,
  results and the end of the connection come out;
- a thin Tokio layer that owns the TCP stream and the timers and only executes.

The crate depends on neither the other protocol crates nor the SDK. It has no generated
definitions: ADB is a binary protocol of fixed headers, written by hand.

*Alternatives.*
- **`adb_client` 4.0.1 (MIT).** Rejected: blocking I/O on `std::net`, and `rustls` and `rcgen`
  fixed to `ring`, which ADR 0006 bans.
- **`libadb` 0.9.0 (MIT).** The closest: Tokio, TLS and pairing. Rejected: `rustls` fixed to
  `ring`, `rsa` 0.9 (RUSTSEC-2023-0071), one author, four months old.
- **`mozdevice`, `forensic-adb`, `radb` and others.** Rejected: they talk to an ADB server and
  need the `adb` program.
- **A rebuild of `adb_shell` under ADR 0008.** Rejected: unmaintained since 2024 and without the
  separated-output protocol or TLS. The protocol description of AOSP is the better source, so
  the crate has no parent.

### D2 Messages

Every message is a header of 24 bytes, six little-endian `u32`, and a body:

| Field | Meaning |
|---|---|
| `command` | four ASCII letters |
| `arg0`, `arg1` | per command |
| `length` | of the body |
| `checksum` | the sum of the body's bytes; 0 from protocol version `0x01000001` on |
| `magic` | `command` with all bits inverted |

| Command | Value | `arg0`, `arg1`, body |
|---|---|---|
| `CNXN` | `0x4e584e43` | version, largest body, the system description |
| `AUTH` | `0x48545541` | type (1 token, 2 signature, 3 public key), 0, the data |
| `STLS` | `0x534c5453` | version, 0; a request for TLS (D5) |
| `OPEN` | `0x4e45504f` | the sender's stream number, 0, the destination with a closing zero byte |
| `OKAY` | `0x59414b4f` | the sender's stream number, the receiver's stream number |
| `WRTE` | `0x45545257` | the same, with data |
| `CLSE` | `0x45534c43` | the same; the stream is closed |

- The client announces version `0x01000001`, a largest body of 256 KiB and the description
  `host::features=shell_v2,cmd`. It does not announce `delayed_ack` or the sync features.
- The TV's description is `device::` followed by `key=value;` pairs (`ro.product.name`,
  `ro.product.model`, `ro.product.device`, `features`). The core reports them; unknown keys are
  kept as text.
- The largest body of the connection is the smaller of both announcements. A TV that announces
  less than 4096 is a protocol error.
- With a TV of version `0x01000000` both sides send and verify the checksum.
- A header whose `magic` does not fit, or whose `length` is over the limit, is a protocol error:
  the stream cannot be resynchronised. An unknown command with a valid header is skipped with its
  body.
- The decoder does not depend on how reads are cut.

### D3 The client's key

- An RSA key of 2048 bits, generated with `rcgen` on `aws-lc-rs`, as the Android TV Remote
  identity is. Stored as PKCS#8 PEM. PKCS#1 PEM is read as well: it is the form of the `adb`
  program's `adbkey`, so a user can bring a key the TV already knows.
- The public form is the one a TV stores in its `adb_keys`: Base64 of Android's RSA public key
  structure, a space, and a name.

  | Field | Size | Content |
  |---|---|---|
  | modulus size | `u32` | 64 (words of 32 bits) |
  | `n0inv` | `u32` | −1/n mod 2³² |
  | modulus | 256 bytes | little-endian |
  | `rr` | 256 bytes | 2⁴⁰⁹⁶ mod n, little-endian |
  | exponent | `u32` | 65537 |

  All little-endian, 524 bytes. `n0inv` and `rr` are calculated with the integer type `rsa`
  brings; no further dependency.
- The name is the caller's, limited to printable ASCII without spaces, 64 characters.
- The key type prints as `Key { .. }`.

### D4 Authorisation

1. The client sends `CNXN`.
2. A TV without authorisation answers `CNXN`: open.
3. Otherwise the TV sends `AUTH` with a token of 20 bytes. The client answers `AUTH` with the
   signature: RSA PKCS#1 v1.5 with the SHA-1 `DigestInfo` prefix, the token taken as the digest
   and not hashed.
4. The TV answers `CNXN` (open), or a new token: it does not know the key.
5. Only if the caller asked to offer the key for this connection, the client then sends `AUTH`
   with the public form (D3) and a closing zero byte. The TV shows "Allow USB debugging?" with
   the option "Always allow from this computer". When the user allows it, the TV answers `CNXN`.
6. Without that request the attempt ends as **not authorised**. With it, and no answer within the
   caller's wait, it ends as **not confirmed**.

A further token after a signature is answered once with the public key (step 5) and never with a
second signature: the client has one key.

**The signature.** `aws-lc-rs` 1.20 signs a digest passed in (`RsaKeyPair::sign_digest`), but has
no PKCS#1 encoding with SHA-1 for signing; SHA-1 is for verifying only. `ring` has neither. The
crate therefore signs with `rsa` 0.10 (`Pkcs1v15Sign` with the SHA-1 prefix), loaded from the
same PKCS#8 key. The TV chooses the token and can measure the time of the signature, so the
timing fix of 0.10 (RUSTSEC-2023-0071) matters; 0.9 is not acceptable.

*Alternatives.*
- **Our own modular exponentiation.** Rejected: private key arithmetic written by hand.
- **Generate the key with `rsa` too.** Rejected: slow on the Remote, needs a random number crate,
  and `rcgen` is needed for the TLS certificate of D5 anyway.
- **Always offer the key.** Rejected: every reconnect to a TV that forgot the key would put a
  dialog on the screen.

### D5 The place for TLS

A TV with wireless debugging answers `CNXN` with `STLS`. The client would answer `STLS`, do a
TLS 1.3 handshake with a certificate made from the same key, and continue with `CNXN` inside TLS;
`AUTH` is not used. Such a TV accepts the key only after a pairing on another port (a six-digit
code, SPAKE2), and its ports change with every start.

In this change the core ends the attempt as **TLS required** and sends nothing more. The core's
input is bytes and its output is bytes, so the later change adds TLS in the Tokio layer and the
pairing as a module of its own; callers of the crate do not change.

AOSP's classic listener on port 5555 does not ask for TLS on any Android version. Whether a
vendor's build does is device check 8.1.

**Decided after the device checks (2026-12-21): wireless debugging is not supported, and no
change for it is planned.** On a Chromecast with Google TV HD on Android TV 14, port 5555 stays
closed also with USB debugging on, and the port of wireless debugging answers `STLS`. Wireless
debugging is off after every restart of the TV and gets a new port when turned on again, so a
driver could not keep its connection without the user turning it on at the TV after each
restart or update. Such a TV ends as TLS required, and the probe and the driver say that it is
not supported. The core keeps its place for TLS, should that change.

A third-party app on the TV, [ADB Auto-Enable](https://github.com/mouldybread/adb-auto-enable)
(MIT), turns wireless debugging on at every start and switches ADB to the classic port 5555 with
`tcpip:5555`, over its own paired connection to the TV. A TV prepared that way answers on port
5555 like any other, with RSA authorisation, so it needs nothing of this crate. Tested on an
onn 4K Pro with Android TV 14 (2026-12-21): port 5555 answers after every restart, the allowed
key stays known, and a connection stays through 15 minutes of standby. The probe's README
describes it with its risks; the driver change `adb-features` decides whether its setup mentions
it.

### D6 Streams and flow control

- A stream is opened with `OPEN` and the client's stream number: a counter from 1, never reused
  on a connection. The TV answers `OKAY` with its number, or `CLSE`: **refused**.
- After a `WRTE` the sender waits for `OKAY` before the next `WRTE` on that stream. The core
  keeps at most one unacknowledged `WRTE` per stream and queues the rest of a write, bounded.
- A received `WRTE` is acknowledged when the caller has taken its data. A caller that does not
  read therefore stops the TV on that stream only. A short command's output is collected by the
  crate itself, up to the caller's limit.
- At most 8 streams are open. A further one is refused as **busy** without a message.
- `CLSE` from either side ends the stream. A message for a stream that is not open is answered
  with `CLSE`, except a `CLSE`.
- When the connection ends, every stream ends with the connection's error.

### D7 Commands

| Destination | Used for |
|---|---|
| `shell,v2,raw:<command>` | the default, when the TV has the feature `shell_v2` |
| `shell:<command>` | a TV without `shell_v2` (Android 6 and older, Fire OS 5) |

With `shell_v2` the stream carries packets: one byte for the kind, a little-endian `u32` length,
the data. Kinds: 0 standard input, 1 standard output, 2 standard error, 3 exit (one byte, the
code), 4 close standard input. Packets are found regardless of how `WRTE` bodies are cut.

- **A short command**: output and error text are collected separately up to the caller's limit,
  the exit code is returned. Over the limit the stream is closed and the result says **cut**;
  after the caller's time, **no answer**. The connection stays in both cases.
- **A long-running command**: the caller gets an end to read events from (output, error text,
  exit) and an end to write standard input and to close it.
- **Without `shell_v2`**: one combined output through a terminal of the TV (line ends as `\r\n`,
  not changed by the crate), no exit code, no way to close standard input; the result says so.
- The command is passed as the caller wrote it. The crate offers a function that quotes one
  argument for the TV's shell (single quotes); what is run is the caller's responsibility.
- A command is limited to the connection's largest body less the destination's prefix.

### D8 Writing a file

For the helper of `adb-helper`: a few KiB, written rarely. One stream with `shell_v2`:

`cat > '<path>.tmp' && [ "$(wc -c < '<path>.tmp')" -eq <size> ] && chmod <mode> '<path>.tmp' && mv '<path>.tmp' '<path>' || { rm -f '<path>.tmp'; exit 1; }`

The content goes to standard input as it is, then standard input is closed. Exit code 0 is the
confirmation. The size check keeps a part of the content from being moved into place when the
connection breaks. The path may hold only letters, digits, `.`, `_`, `-` and `/`; the content is
at most 1 MiB. A TV without `shell_v2` gets **not supported**.

*Alternatives.*
- **The sync service.** Rejected for now: a further protocol of about 250 lines for one small
  file. It follows if a device check shows the need.
- **Base64 through `printf`**, as `unfoldedcircle-adbtv` does. Rejected: the command length limits
  the file, and standard input carries any byte.

### D9 Liveness

ADB has no ping, and a TV that loses Wi-Fi in standby leaves the TCP connection half open.
- After 10 s without a received message, the core opens a stream to the destination `ping:`,
  which no TV has. The TV answers `CLSE` without starting a process. The round-trip time is an
  event.
- 25 s without any received message: **lost**.
- A write the TV does not take for 10 s: **lost**.

Whether every TV answers an unknown destination with `CLSE` is device check 8.6. The fallback is
the command `:` of the shell, which starts a process on the TV for each round trip.

### D10 Errors classified by what the owner does

| Kind | When | The owner |
|---|---|---|
| connection failed | TCP refused or no answer in 10 s; no `CNXN` or `AUTH` in 10 s | retries with backoff; debugging may be off |
| not authorised | the signature was rejected and the key was not offered | stops and asks the user |
| not confirmed | the key was offered, no answer in the caller's wait | lets the user try again |
| TLS required | `STLS` | stops; says wireless debugging is not supported |
| lost | closed by the TV, silence, a stalled write | reconnects |
| protocol | a header or a state that cannot be | reconnects with backoff, logs |
| closed by the caller | the owner ended the connection itself (Deviations) | nothing; it asked for it |
| refused locally | busy, a path or name that is not allowed, no `shell_v2` for a file | — |
| per command: refused, no answer, cut | D6, D7 | the connection stays |

### D11 Nothing secret in the log

Never logged at any level: the private key, signatures, tokens, the input and output of commands,
file content. Logged at debug: the program name of a command (its first word), sizes, durations,
exit codes, stream numbers, the TV's properties and features. A test runs a session at trace
level and searches the log.

A command's arguments are not logged: a command of a user may hold what they consider private.

### D12 The simulated ADB device in `fake-tv`

`fake_tv::adb::SimulatedAdb`, configured with:
- authorisation: none, a list of allowed public keys, the dialog's answer (allow, deny, none) and
  its delay; or "asks for TLS";
- the protocol version (with or without checksums), the largest body, the features (with or
  without `shell_v2`);
- commands: scripted answers by command text (output, error text, exit code, delay), a command
  that echoes its input, one that writes lines with pauses, one that never ends;
- a small file store behind the command line of D8;
- faults: cuts and joins of writes, a wrong `magic`, an oversized `length`, no `OKAY`, a silent
  connection, an early close.

It verifies signatures with `rsa` and records what it received. It reuses the crate's message
types and nothing of its core, so the two sides are written twice.

### D13 `atv-probe adb`

| Command | Does |
|---|---|
| `adb info <host> [--port]` | Connects without offering the key. Prints the TV's version, largest body, properties and features, whether authorisation was asked, and the result kind |
| `adb authorise <host> [--wait]` | Generates the key if there is none, offers it, and waits for the dialog (60 s by default). Prints what to do on the TV |
| `adb shell <host> <command>` | Runs a command; prints output, error text, exit code and the time |
| `adb push <host> <file> <path>` | Writes a file and reads its size back |
| `adb watch <host> [--seconds]` | Stays connected and prints the round-trip times and the end of the connection; for standby and wake |
| `adb report <host> --out <dir>` | Runs a fixed list of read-only commands and saves each output to a file |

The key is stored in the probe's directory as a private file, next to the other identities.
`--key <file>` takes a key of the `adb` program.

`report` collects what `adb-helper` and `adb-features` are designed from, per TV:
- `getprop` for the Android version, SDK level, manufacturer and model;
- the foreground app: `dumpsys activity activities` and `dumpsys window`, each reduced on the TV
  with `grep` to the lines about the focused or resumed activity;
- media sessions: `dumpsys media_session`, and `cmd media_session list-sessions`;
- inputs: `dumpsys tv_input`;
- apps: `cmd package query-activities --brief` for the Leanback launcher category, and
  `pm list packages -3`;
- power: `dumpsys power` reduced to the wakefulness line;
- whether `app_process` is there, and what the shell user may write in `/data/local/tmp`.

The README says the files can hold names of installed apps and titles of what is playing, so a
user reads them before attaching them to an issue. The probe's version becomes 0.9.0.

### D14 What the crate leaves out, and why

| Left out | Why |
|---|---|
| TLS and pairing for wireless debugging | Not planned (D5): about 700 lines, a further dependency for SPAKE2, and ports that change. Google's own devices on Android 14 need it and turn debugging off at every start, which device check 8.9 confirmed |
| USB | The Remote reaches a TV over the network only |
| Sync service, port forwarding, app installation, screen capture | Not needed; installation and screen capture do not belong in a remote |
| Keys (`input keyevent`) as a function | Up to Android 11 every key starts a Java process on the TV, 0.5 to 1.5 s. The Android TV Remote protocol sends keys. A caller can still run the command |
| An ADB server for other programs | The crate is a client |

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| TCP connect (or the caller's limit); the TV's first answer; the answer to a signature | 10 s each | connection failed |
| The dialog on the TV | the caller's wait, at most 1 h | not confirmed; a longer wait is refused locally |
| The public key sent again for a token while the dialog is awaited | 3 times | further tokens are not answered |
| Largest body announced | 256 KiB | protocol error |
| Largest body the TV may announce at least | 4096 | protocol error |
| Open streams | 8 | busy |
| Opening a stream | 10 s | no answer; the stream is closed |
| A short command's time | the caller's, 10 s by default, at most 1 h | no answer; the stream is closed; a longer time is refused locally |
| A short command's output and error text | the caller's, 256 KiB by default, at most 4 MiB | cut; the stream is closed |
| Data queued for one stream | 1 MiB | the write is refused as busy |
| Data of the TV held for one stream, sent before the data before it was taken | 1 MiB in 256 messages | protocol error |
| A file | 1 MiB | refused locally |
| Writing a file, to the TV's confirmation | 30 s | no answer; the stream is closed |
| Requests queued in the Tokio layer | 16 | busy |
| What a stream keeps for a caller that does not read | the events of 4 messages of the TV, one of them with data | the stream is closed; the connection stays |
| Silence before a round trip | 10 s | a round trip is sent |
| Silence | 25 s | lost |
| A write the TV does not take: on the socket | 10 s | lost |
| A write the TV does not take: on a stream, to its acknowledgement | 30 s | no answer; the stream is closed |

## Risks / Trade-offs

- [The dialog appears on the TV without the user expecting it] → The key is offered only on
  request (D4); the driver will ask for it only in the setup.
- [The TV forgets the key: "Always allow" not ticked, a factory reset, the key expiry of
  Android 11 and later] → "Not authorised" is its own kind (D10); the owner stops and asks the
  user instead of retrying.
- [A TV drops Wi-Fi in standby and the connection hangs] → Liveness (D9); lost after 25 s.
- [The liveness round trip is not answered as expected by a vendor's build] → Device check 8.6;
  the shell command as the fallback (D9).
- [A TV allows only one ADB connection] → The owner opens one. Device check 8.7 runs the probe
  next to another ADB client.
- [An open ADB connection keeps a TV from standby] → Not expected from AOSP; device check 8.8
  watches a TV go to standby and wake with the connection open.
- [A command's output floods the Remote's memory] → Bounded output (D7), acknowledgement only
  after the caller read (D6).
- [A command of the caller damages the TV] → The crate runs what it is given. What the driver
  offers and how a user's own command is entered is decided in `adb-features`; ADR 0011 names the
  rule.
- [ADB on port 5555 is not encrypted and does not authenticate the TV] → Stated in ADR 0011 and
  in the probe's README; the mode is optional. Nothing the client sends is a secret apart from
  what a user's command holds.
- [The signature leaks the key through timing] → `rsa` 0.10, and every signature blinded (D4,
  Deviations).
- [The stream cannot be resynchronised after a bad header] → Protocol error, the owner reconnects.
- [Secrets in the log] → D11 and its test.

## Migration Plan

Nothing is migrated; the driver does not change. Verification:
- unit tests of the messages, the key forms and the core, with time passed in; property tests of
  the decoders against any split of the byte stream;
- the public key form and a signature compared with those of the `adb` program for a fixed test
  key;
- end-to-end tests of the Tokio layer against the simulated ADB device;
- the log test of D11;
- device checks with `atv-probe adb` (tasks group 8) on a Philips TV, a SHIELD, a Chromecast
  with Google TV and what the community reports. Not on a Fire TV: Fire OS has no Android TV
  Remote service, so the integration does not work with it, and ADB only adds to that
  connection (ADR 0011).

## Open Questions

- Which TVs answer port 5555 with a request for TLS, or do not listen there at all? Device
  check 8.1. *Answered for Google TV on Android 14: port 5555 is closed; wireless debugging is
  not supported (D5).*
- Does the TV's dialog show a fingerprint the setup should show too? It is the MD5 of the public
  key on AOSP; the crate has no MD5 today.
- One key per TV or one per installation, in the driver? Decided in `adb-features`; the crate
  takes the key from its caller either way.

**Notes for the driver change `adb-features`.**
- *The dialog's answer can open another client's connection.* On Android 10 and older the daemon
  keeps one transport for the answer of the dialog, for all connections: the first that offered
  a key and is still connected (AOSP `adbd_auth.cpp` of Android 9, the same in
  `adb_auth_client` of Android 5 to 7 and in `daemon/auth.cpp` of Android 10:
  `if (!usb_transport) usb_transport = t;` in `adbd_auth_confirm_key`, and
  `adbd_auth_verified(usb_transport)` when the framework answers `OK`; the variable is
  `adb_transport` in Android 10). If another ADB client offered its key before ours and still
  waits, the user's "allow" for our key opens that client's connection. Ours ends as "not
  confirmed", although the TV has stored our key when "Always allow" was ticked. After "not
  confirmed", one attempt without the offer is therefore worth making before the user is asked
  again: the signature may be accepted. The daemon that asks through `libadbd_auth` (AOSP today;
  the tags of Android 11 and later were not read) ties the answer to the connection that asked
  (`adbd_auth_key_authorized`).
- *A write the TV does not acknowledge.* A write to a command's standard input that the TV does
  not acknowledge within 30 s ends as "no answer" and closes that command; the connection stays
  (Deviations, Bounds). The driver starts the command again if it needs it, and does not take
  it for a lost connection. Only a write the socket does not take ends the connection, as lost.
- *A cancelled dialog says nothing* (device check 8.3, SHIELD). The SHIELD's dialog has Cancel
  and no Deny, and a cancel sends nothing; the dialog stays open after the client gives up and
  shows again at the next offer. The setup cannot tell a cancel from no answer: when its wait
  passes it asks the user to close the dialog on the TV, and offers the key again only when the
  user asks.
- *Standby* (device check 8.8, SHIELD). ADB stays up while the SHIELD sleeps and accepts new
  connections, but the SHIELD resets an open one about 11 minutes after standby. The driver takes
  a lost connection while the TV is off as expected, not as a failure, and connects again when
  the TV wakes; whether it keeps ADB open in standby at all is decided there. An onn 4K Pro
  (Android TV 14, ADB Auto-Enable) kept the connection through 15 minutes of standby.

From the reports of users in #292 (2026-12-21: a Sony BRAVIA XR-77A80J on Android 12, a Philips
48OLED806 on Android 11, two Hisense U7 Google TVs on Android 14 with ADB Auto-Enable):
- *The port is a setting of a TV.* One of the Hisense TVs listens on port 42481, and its user
  asked for the port in the setup. The crate takes the port from its caller.
- *ADB can come up minutes after the TV.* After a full restart, the Hisense with ADB Auto-Enable
  answered on its port only after about 6 minutes (its firmware holds third-party apps back for
  300 s), and the Philips TV was reachable in the network only about 6 minutes after a cold
  start. A connection that fails in that time is "connection failed": the driver keeps retrying
  with its policy and never asks the user to authorise again because of it. Only "not authorised"
  does that.
- *Other ADB clients run next to ours.* On the Sony and the Philips TV, home automation software
  and another integration of a Remote were connected over ADB while the probe ran. The driver is
  not the only client of a TV's ADB; the note on the dialog's answer above applies.
- *The wakefulness before an app is shown.* In standby a Hisense still named the last app as
  resumed, without a focused window. The driver shows the app in front only while the TV is
  awake (change `adb-helper`, design D3).
- *The TV's own input app holds a media session that is not playback.* While an input is shown,
  the Sony TV's input app has a session in the playing state with the input's label as its title
  and no position; the Hisense's has one in the playing state without metadata, also with
  nothing plugged in. The driver takes such a session as the input, not as media (change
  `adb-helper`, design D4).
- *The app in front does not tell the input.* It is the TV's input app for every input; the input
  being shown comes from the TV's input service (change `adb-helper`, design D5). The Android TV
  Remote protocol's input keys were ignored on the Hisense.
- *The choice of the audio output* (the TV's speakers or ARC) was asked for by the Philips user.
  It is a setting of the vendor and not part of the ADB mode as planned; noted, not designed.

**Notes for the change `adb-helper`** (device check 8.11, SHIELD, Android 11):
- `dumpsys activity activities`, filtered on the TV, names the app in front in about 100 ms.
- `dumpsys media_session` gives per session the package, the state as a number (`state=3`),
  the position with the time it was taken (`updated`, elapsed real time) and the speed, and of
  the metadata only its description: title, subtitle and description, often `null`. No duration,
  artist, album or artwork: the helper is needed for them, and for app labels, which the launcher
  query does not give.
- The session that matters is not the first listed: a stopped or paused session of another app
  stays (Spotify with `state=0`), and YouTube reports `state=3` without a title while only open.
  The line "Media button session is …" names the session the system picked last; a session
  without a title is not shown as media.
- The SHIELD has only a 32-bit `app_process`; `/data/local/tmp` is writable for the shell.

Android 14 (onn 4K Pro) prints differently, so the parsers read both forms:
- The state carries its name: `state=PLAYING(3)`, `PAUSED(2)`, `NONE(0)`, `ERROR(7)`; a session
  may have `state=null` (Netflix).
- The app in front is `topResumedActivity=ActivityRecord{…}` (Android 11:
  `mResumedActivity: ActivityRecord{…}`); the line `ResumedActivity: ActivityRecord{…}` is the
  same in both.
- `Display Power` prints an internal object, not `state=ON`; only `mWakefulness` says whether the
  TV is awake.
- More sessions are listed, also inactive ones (Bluetooth in `ERROR(7)`, Netflix without a
  state); `cmd media_session list-sessions` lists only the active ones. The line "Media button
  session is …" is there as on Android 11.
- The home screen is `com.google.android.apps.tv.launcherx` on Google TV, and
  `com.google.android.tvlauncher` on the SHIELD.
- Also only a 32-bit `app_process`; `/data/local/tmp` is writable.

The reports of #292 (2026-12-21: Sony on Android 12, Philips on Android 11, Hisense on
Android 14) are evaluated in the change `adb-helper` itself (design, Current State Analysis and
D3 to D6). All three have only a 32-bit `app_process`, a writable `/data/local/tmp` and
`shell_v2`; Android 12 prints the forms of Android 11 except `Display Power`.

## Deviations found while implementing

Recorded while building the crate (phases 1 to 4: messages, key, core, Tokio layer), with the
review of its core, with the simulated device and its end-to-end tests (phase 5) and with
`atv-probe adb` (phase 6); ordered by design item, then Bounds, then the tests that have no design item. Most are details inside the
crate. These change what is seen from outside:
- *A TV sees* the checksum on the client's `CNXN` and `AUTH` before it said its version (D2),
  the public key again for a further token, up to 3 times (D4), the end of standard input of a
  short command (D7), the liveness stream beyond the caller's 8 (D9), and a stream closed when a
  write on it is not acknowledged for 30 s (D6). None needs the spec delta: each is within what
  a requirement says or below its level.
- *The driver on a Remote sees* the kind "closed by the caller" (D10), in the spec delta since
  this was found; a long-running command on a TV without `shell_v2` that runs with combined
  output and no exit code (D7), now in the spec delta as well; requests refused locally that the
  design did not name (an empty command, a time over 1 h, a key whose exponent is not 65537, an
  empty name; D3, D7, Bounds); and a stream closed when its reader leaves more than 4 batches
  unread (D6). These need no spec change: the spec delta leaves such limits to the bounds.
- *A user of `atv-probe`* sees the options, the key only `authorise` stores and the lines of D13;
  the probe has no spec.

- **The check that the core reads no clock (D1, task 3.1).** `tests/core_has_no_io.rs` also
  refuses `elapsed(`, everything of `SystemTime` and `UNIX_EPOCH`, and `std::io`, threads,
  processes and the environment.
- **The signature is made outside the core (D1, D4, task 3.2).** The core hands the TV's token
  out (`Output::Sign`) and takes the signature back (`Input::Signature`); it never holds the
  private key. Signing draws random numbers for its blinding and takes up to some tens of
  milliseconds on the Remote: this way the core stays a function of its inputs, as ADR 0003 asks
  of the jitter too, and the Tokio layer signs off its event loop, with `tokio::task::spawn_blocking`, and hands the
  signature back as an input. The layer has 10 s for it; a signing thread that broke counts as
  `KeyError::Signing`. A
  signature that cannot be made, or one too long for a message, ends the attempt as a failed
  connection that carries the cause (`Error::AttemptFailed`): the key's error has the kind
  "refused locally", which is not a kind an attempt ends with (D10).
- **The layer has the shape of `shield-remote`'s (D1, tasks 4.1, 4.2).** `Client::connect`,
  a cloneable `Requests` handle with the queue of 16, `events()` as a broadcast, `closed()` and
  `close()`. Where ADB needs otherwise:
  - *The options* carry the key (as `Arc<Key>`, so an owner that reconnects does not copy it),
    the offer and the limit for the TCP connection, which is the caller's (10 s by default).
    `Options::offer_key` makes the core's `KeyOffer`, so a name that is not allowed is refused
    with the options, before anything connects.
  - *Dropping the client is closing it.* Both end the connection with `Input::Shutdown`: every
    waiting request and every stream ends as "closed by the caller", nothing is sent, the socket
    is closed. The task is not aborted; a stop signal ends whatever it waits for, also a write
    the socket does not take, so nothing lingers. `close()` only waits for it in addition.
  - *Requests are numbered by a counter* the handles and the task share, so a number is never
    used twice on a connection, and a caller knows the number of its request to give it up.
  - *A task that ended without a reason* (it broke) counts as a lost connection.
- **Answers and events are handed out before the writes of a call (D1, task 4.1).** The core
  returns what to do in order. The layer first hands out the answers, the events and the reason
  of a close, without waiting, and then writes the messages in their order. A write can wait up
  to 10 s, and the task can be stopped while it writes: this way no answer is lost with it. The
  order on the wire does not change, and once the connection has ended nothing more is written.
  When a write fails, the core gets `Input::ConnectionEnded` and what it returns is handed out
  the same way.
- **The layer's own rules (D1, ADR 0005 item 3).** The layer executes, with three rules of its own
  that need a clock or a caller: the limit of a write on a stream, the bound of what a stream
  keeps for its reader, and giving up for a caller that is gone. Each acts through a request
  of the core (`Cancel`, `Close`); none reads or writes a message itself.
- **`bytes::Bytes` is re-exported (D1, task 4.2).** The streams deliver it and take anything that
  becomes it; a caller needs no dependency of its own to name the type. `tokio` is a dependency
  of the crate now, with the features `net`, `io-util`, `time`, `sync`, `rt` and `macros`.
- **The checksum before the TV's version is known (D2, task 1.2).** The TV's version arrives with
  its `CNXN`, after the client's `CNXN` and after an `AUTH` exchange. AOSP's daemon starts every
  connection at version `0x01000000`: a TV of that version verifies the checksum of the client's
  `CNXN` and `AUTH`, a later TV ignores it. Until the TV's `CNXN` the client therefore sends a
  checksum, and the decoder verifies a received checksum that is not 0 (a later TV sends 0, an
  old one the sum). After it, the rule of D2 applies. The body of a skipped unknown command is not
  verified.
- **The system description has three parts (D2, task 1.3).** The body is
  `<system type>:<serial>:<properties>`, as AOSP's `protocol.txt` describes; `device::` is the
  form with an empty serial. The crate keeps the system type and the serial. Older systems
  (Fire OS 5) end the properties with `;` and the body with a zero byte; both are accepted. A
  property without `=` is kept as an unknown key with an empty value; empty features are dropped.
- **A body longer than the connection allows is refused when the message is encoded (D2, D10).**
  The rule that the client never sends more than the TV announced is checked in one place, as
  "refused locally"; nothing is sent.
- **The `adb` program writes its `adbkey` as PKCS#8 (D3).** D3 names PKCS#1 as the form of that
  file. AOSP's client writes it with `PEM_write_PrivateKey` (`client/auth.cpp` today, and
  `adb_auth_host` of Android 4.2.2, 5.1.1 and 7.1.2), which writes PKCS#8 with OpenSSL 1.0 and
  later and with BoringSSL, and reads it with `PEM_read_RSAPrivateKey`, which takes PKCS#1 too.
  Files of both forms exist, since other ADB clients and `openssl genrsa -traditional` write
  PKCS#1. The crate reads both, as D3 decides; only the reason given there is corrected.
- **`rsa` also reads the key (D3, D4, task 2.1).** Its `encoding` feature decodes PKCS#1 and
  PKCS#8 and encodes PKCS#1 as PKCS#8; no ASN.1 is written by hand. `aws-lc-rs` still generates
  the key. The PEM section is found with `rustls-pki-types`, which skips text around it.
- **A key with a public exponent other than 65537 is refused (D3, task 2.1).** Android's public
  key structure of D3 is written with the exponent 65537; the `adb` program and `aws-lc-rs`
  generate no other. A key that is refused tells why, as `KeyError` of the kind "refused
  locally" (D10): no private key in the PEM (an encrypted one included), not RSA, not 2048 bits,
  another exponent, or parts that do not fit together. The size is checked before `rsa` sees the
  key, so every size is told as such.
- **The name has 1 to 64 characters (D3).** An empty name is refused too: the form would end with
  the space. A refused name is a `NameError` (empty, a character that is not allowed, too long)
  of the kind "refused locally" (D10); it does not carry the name.
- **`rr` and `n0inv` (D3).** `rr` is 1 doubled 4096 times modulo n with the integer type `rsa`
  re-exports; `n0inv` is Newton's iteration on the lowest 32-bit word. No further dependency.
- **The public form is compared with AOSP's own test data (D3, task 2.2).** There is no `adb`
  program where the crate is built, and none is installed for it. The fixed key is the encoded
  RSA key of 2048 bits of AOSP's `libcrypto_utils/tests/android_pubkey_test.cpp` (Apache-2.0),
  which AOSP's encoder is tested against and whose Base64 text is what the `adb` program writes
  to `adbkey.pub`. It is a public key only: the test takes its modulus and compares all 524
  bytes. A second test key with its private part has a public form calculated outside the crate
  with Python integers. `tests/data/README.md` names the origin of each file. A comparison with
  a key pair the `adb` program wrote was left to device check 8.2: a Hisense accepts one (#292,
  2026-12-22).
- **The signature is blinded (D4, task 2.3).** `rsa` 0.10 calculates with integers of constant
  time, and without a source of random numbers it signs unblinded. Its own default is to blind
  every private key operation (the base, the exponents and the primes of both halves), and its
  authors still list constant-time hardening as work in progress. The token is chosen by
  whoever answers at the TV's address on a connection that is not authenticated, so the crate
  does not run `rsa` with less protection than its default: every signature is blinded. The
  random numbers are those of `aws-lc-rs` (ADR 0006), passed to `rsa` through the random number
  traits it re-exports; `aws-lc-rs` becomes a direct dependency of the crate for this, and no
  crate is added to the tree (no `getrandom` feature, no `rand`). Blinding does not change the
  signature. Measured on an Apple M1 in a release build: 1.8 ms for a signature
  instead of 0.9 ms. A signature that cannot be made (no random numbers, or the check of the
  result fails) is `KeyError::Signing`, of the kind "refused locally".
- **A token that is not 20 bytes is a protocol error (D4, task 2.3).** `Key::sign_token` takes
  the token as the TV sent it and refuses another length as `ProtocolError::TokenLength`, so
  the core passes the error on. The function is public: the simulated device's own tests (5.1)
  need signatures before the Tokio layer exists.
- **The signature is compared with OpenSSL's (D4, task 2.3).** For the same reason as the public
  form, the fixed signature of the test key and a fixed token is the one OpenSSL 3.6.0 creates
  (`pkeyutl -sign` with `digest:sha1`), the operation the `adb` program does with its library.
  A second test builds the encoded message of RFC 8017 by hand and raises it to the private
  exponent, without the signature code of `rsa`.
- **The offer of the key belongs to the connection attempt (D4, task 3.2).** A connection is
  created with or without a `KeyOffer`: the public form under the caller's name, and the wait for
  the dialog. It is made from the key before connecting, so a name that is not allowed is refused
  before anything is sent. Without an offer, a TV that does not know the key ends the attempt as
  not authorised.
- **What a token is answered with (D4, task 3.2).** The first token with the signature, a second
  one with the public key or the end as not authorised. A second token before the signature was
  sent cannot be a rejection and is a protocol error. A further token while the dialog is
  awaited is answered with the public key again, up to 3 times, never with a signature; the
  wait for the dialog does not start again. After the third, tokens are not answered and the
  wait goes on, so a TV that keeps asking gets four messages and ends as "not confirmed", not as
  a protocol error. The reason is the daemon of Android 5 to 10 (AOSP `adb_auth_client` of
  5.1.1, 6.0.1 and 7.1.2, `adbd_auth.cpp` of 9.0.0, `daemon/auth.cpp` of 10.0.0): when the part
  of Android that shows the dialog is not connected to the daemon at the time of the offer,
  `adbd_auth_confirm_key` only sets `needs_retry`; when that part connects,
  `adbd_auth_listener` calls `send_auth_request`, a new token, and shows the dialog for the
  public key that answers it. AOSP's client does the same (`send_auth_response` in
  `client/auth.cpp`: with no key left to try, the public key). A client that drops this token
  gets no dialog and ends as "not confirmed". D4's sentence "answered once with the public key"
  is the first offer; the repeats are bounded (Bounds).
- **Taking the TV's data is an input of the core (D6, task 3.4).** The core hands out the body
  of a `WRTE` as an event and sends `OKAY` when it is told that the caller took it
  (`Input::DataTaken`). One body per stream is handed out at a time. Data of the TV before the
  `OKAY` for the data before is held, at most 1 MiB in 256 messages for a stream; more is a
  protocol error, so a TV that ignores the flow control cannot fill the Remote's memory. A
  `WRTE` without data is acknowledged at once.
  *Until 2026-12-23 the first such data was a protocol error, which was wrong:* when the command
  behind a stream ends, Android's daemon reads its socket without waiting for `OKAY` ("we fake a
  read", AOSP 11 `fdevent_poll.cpp` and `fdevent_epoll.cpp`), sends what is left (a few hundred
  KiB at most, the size of the socket) and closes the stream; AOSP's client takes it. It shows
  only when the reader is slow. On a Philips TV (#292) the computer of the probe stood still for
  more than two minutes, the helper ended itself after 90 s, and the whole connection ended with
  it. The close of a stream with held data is told with the last of it; its unfinished writes end
  at once, and nothing more is acknowledged on it. The helper's
  client therefore does not take such a write for the end of the helper: it reads on to the exit
  code. **For phase 4:** one
  `DataTaken` per received body, given when the caller took every event of that stream from the
  call; a stream's number is valid only for the machine that issued it; the end of file of the
  socket comes as `Input::ConnectionEnded`, a read of no bytes is ignored.
- **The socket is read once more before the silence ends a connection (D9; #292, 2026-12-23).** When the computer slept or
  the program was held, the limit of the silence has passed when it goes on, and what the TV sent
  meanwhile waits in the socket. The task of the connection took one of the two by chance, and so
  ended a connection that was alive. Before the core hears of a time after
  that limit, the task reads the socket for up to 100 ms. Only preferring the read was not enough: the
  runtime may not have asked the system for new bytes yet. A TV that closed the connection
  meanwhile is noticed as before.
- **A write is done when the TV acknowledged all of it (D6, task 3.4).** Its result comes with
  the last `OKAY`, which is what lets a caller wait for the TV. The bound of 1 MiB counts the
  bytes that wait behind the `WRTE` on its way; a write that does not fit is refused whole.
  Writes that are not done when their stream is closed end as "the stream is closed".
- **A stream that is not opened in time has nothing to close (D6, Bounds, task 3.4).** `CLSE`
  needs the TV's number, which only its `OKAY` brings. After 10 s the stream is closed for the
  client and nothing is sent; an `OKAY` that comes late is answered with `CLSE`, as for every
  stream that is not open.
- **What "a stream that is not open" covers (D6, task 3.4).** Also an `OKAY` or `WRTE` that
  names an open stream of the client with another number of the TV; the open stream is not
  touched. A message without a number of the TV (0) is not answered: there is nothing to close.
  An `OPEN` of the TV is refused with `CLSE` from stream 0. A `CLSE` with 0 as the TV's number
  closes an open stream too: older daemons send it, and AOSP's client accepts it.
- **A request can be given up (D6, Bounds).** `Request::Cancel` names a request by its number. A
  short command, a file write, an `Open` or a start the TV did not answer end with
  `Error::Cancelled` (kind "refused locally"): the stream is closed, or forgotten if the TV did
  not open it yet, and its late `OKAY` is answered with `CLSE`. A long-running command is
  closed by the request that started it, also after it was answered, so a layer that gave the
  request up need not know the stream. A write, or a close of standard input, the TV did not
  acknowledge ends as cancelled and takes its stream with it (`Event::Closed` with the same
  error): what the TV took of the write is not known, so nothing can follow it. The place of
  the stream is free at once. The cancel is answered with `Reply::Cancelled`, also when there
  was nothing to give up. After the cancel of a file the path holds the earlier file or none, or
  the whole new one if the TV was done already, never a part; the temporary file may stay if the
  TV kills the command.
- **A write on a stream has a limit in the layer, not in the core (D6, D9, Bounds; tasks 3.4,
  4.1).** A TV that answers the round trips and does not acknowledge a `WRTE` is not gone: a
  command that does not read its input leaves its standard input unacknowledged once its pipe is
  full, while the TV answers everything else. The core adds no timer: a `Write` or `CloseInput`
  ends with the TV's `OKAY`, the close of its stream, a cancel or the connection. The row "a
  write the TV does not take" of D9 is therefore two rows. *On the socket*, 10 s:
  the connection ends as lost (`Error::WriteStalled`). *On a stream*, 30 s from the moment the
  task takes the request to the TV's acknowledgement of all of its data: the layer gives the
  write up with `Request::Cancel`, the write ends as `Error::NoAnswer`, and the connection
  stays. The cancel closes the stream, as the core decided (what the TV took is not known); its
  reader is told `NoAnswer` too, not "cancelled", and the other writes on it "the stream is
  closed". The close of standard input has the same limit. The limit counts the whole write,
  since the core tells only its end: a caller writes what a command can take in 30 s
  (10 s until 2026-12-23: shorter than the 25 s of silence that end the connection, so a pause of
  the TV's network ended the command; `adb-helper`, Deviations). The
  core's own writes are not under it: the content of a file has the file's 30 s, the end of a
  short command's standard input the command's time.
- **A caller that is gone gives up (D6, Bounds, task 4.2).** Dropping the future of a short
  command, a file, a start or an open sends `Request::Cancel`, so its stream is closed and its
  place is free. A request the task did not take from its queue yet is not made at all. An
  answer that opened a stream and that nobody took closes that stream when it is dropped, and
  so does the handle of a stream (`Request::Close`). **A write is not taken back by dropping
  its future:** the core can only cancel a write by closing its stream, and a caller that
  writes inside `tokio::select!` would close its command with every event that comes first. The
  write is sent, its limit is the layer's, and only its result is not told.
- **What the handles told comes before the next request (D6, task 4.2).** Requests wait in the
  queue of 16; what a handle tells without waiting (data taken, a request given up, a handle
  dropped) has a queue of its own, which needs no bound of its own: each handle and each waiting
  request adds a few entries at most. Before the task takes a request it empties that queue, so
  a place a caller just gave up is free for the request it makes next.
- **Reading is the flow control (D6, task 4.2).** The events one call of the core returns for a
  stream go to its handle as one batch, and `Input::DataTaken` is given when the caller took
  the last event of the batch. A stream keeps 4 batches for a caller that does not read. A TV
  that keeps the flow control fills two or three: one message with data, an exit code, the
  close. Messages without output (an exit packet) are acknowledged by the core itself, so a TV
  can send more of them; the fifth ends the stream (`Request::Close`, the reader gets "the
  stream is closed" after what was kept), not the connection. New row of Bounds.
- **The packets of `shell_v2` are not held whole (D7, task 3.5).** Output is handed out in the
  pieces it arrives in, as parts of the received body without a copy; only the five bytes of a
  header are kept across bodies. A packet's length therefore needs no bound of its own: what the
  TV sends at once is bounded by the largest body and the flow control (D6), what a command may
  write by its caller. AOSP's reader does the same with a packet longer than its buffer. The exit
  code is the first byte of its packet (AOSP sends one); an exit packet without data is a
  protocol error (`ProtocolError::EmptyExit`) and ends the connection, as a state that cannot be
  (D10). Packets of other kinds, the window size among them, are skipped with their data; the
  client never sends one. Standard input is cut into packets of at most the largest body less
  the header.
- **What a short command returns (D7, task 3.6).** `Reply::CommandOutput` with the output, the
  error text, the exit code, whether it was cut, and whether the TV has `shell_v2`. The limit
  counts output and error text together, and a cut keeps exactly the limit. The command is done
  at its exit packet: the core closes the stream then and does not wait for the TV's `CLSE`. A
  TV with `shell_v2` that closes the stream without an exit packet gives the output without an
  exit code, not an error. The caller's time counts from the request, so it covers the opening
  of the stream too. A limit over 4 MiB is refused as an invalid request. The core takes the
  data of the stream itself; a `DataTaken`, `Close` or `Write` of the caller for its number
  changes nothing.
- **A short command reads the end of standard input (D7, task 3.6).** With `shell_v2` the core
  sends the packet that closes standard input as soon as the TV opened the stream. Without it a
  command that reads its input (`cat`, `sh`, a `read`) waited until the caller's time; the `adb`
  program closes the input of `adb shell <command> < /dev/null` the same way. The TV's `OKAY`
  for the packet is not a result. Without `shell_v2` nothing can be sent, and such a command
  ends with the caller's time.
- **An empty command is refused (D7).** A command that is empty or white space only, for a
  short or a long-running command, is an invalid request and nothing is sent: for a destination
  without a command the TV starts an interactive shell, which never ends.
- **A long-running command (D7, task 3.7).** Its output comes as `Event::Output` with the
  channel, its end as `Event::Exit` and then `Event::Closed`. One `DataTaken` covers all the
  output of one received body; a body without output (an exit only, a window size) is
  acknowledged by the core. `Request::Write` on its stream writes standard input (as packets
  with `shell_v2`), `Request::CloseInput` closes it and is answered when the TV acknowledged it.
  Without `shell_v2` the command runs as a raw stream: combined output as standard output, input
  as it is, no exit event, and `CloseInput` is not supported; `Reply::CommandStarted` says so
  with `separated: false`. Refusing it would leave Fire OS 5 without commands such as `logcat`,
  and D7 already describes the combined output. The spec delta's requirement of a long-running
  command says so too.
- **The end of a stream is what reading it returns (D7, task 4.2).** `CommandStream::recv`
  gives output and the exit code as events, then `Ok(None)` when the TV closed the stream, or
  the error it ended with; the end is told again by every later call. `RawStream::recv` gives
  the bytes of a stream of `Request::Open` the same way. Both have `writer()`, a cloneable
  handle for the write side that does not keep the stream open, for a task that writes while
  another reads.
- **"Not supported" and the TV's answer to a file are errors of their own (D7, D8, D10).**
  `Error::NotSupported`, of the kind "refused locally": a file, or closing standard input, on a
  TV without `shell_v2`; and closing standard input on a stream of `Request::Open`, which is a
  stream of bytes and not a command (its caller writes the close packet of `shell,v2` itself if
  that is its destination). It was answered as "the stream is closed", which it is not.
  `Error::FileNotWritten` with the exit code, of the kind "refused": the command that writes
  the file ended with another code than 0, or without one.
- **The file write (D8, task 3.8).** The size is compared as `[ $(wc -c < '<path>.tmp') -eq
  <size> ]`, without the quotes of the design: some `wc` put spaces before the number, which the
  shell's word splitting removes and a quoted operand of `-eq` may not take; when `wc` fails,
  `[` fails, and the temporary file is removed. Device check 8.5 confirms it. The path may in
  addition not be empty, start with `-` (an option for `chmod` and `mv`) or end with `/`; the
  permission bits are at most `0o7777` and written in octal. The write has a limit of 30 s from
  the request, a new row of Bounds: liveness ends a TV that is gone, not one whose command
  hangs; after it, the stream is closed and the result is "no answer". The content and the close
  of standard input go as one write as soon as the TV opened the stream; with the packet headers
  it fits the queue of a stream (D6) for every largest body. Output and error text of the
  command are read and not kept. The path is logged at debug: it is limited to the characters of
  the rule and chosen by the driver, not typed by a user. What the command line promises is
  tried with the shell of the build host (`tests/file_command.rs`, on Unix): the whole content
  gives exit code 0, the content and the permission bits; a part, nothing or too much gives exit
  code 1, the earlier file as it was and no temporary file. The shell and tools of a TV (mksh,
  toybox) stay device check 8.5.
- **Liveness has a slot of its own (D9, task 3.9).** The round trip opens its stream beyond the 8
  streams of the caller. Without the slot, eight quiet long-running commands would leave no room
  for it, and a healthy connection would end as lost after 25 s; the caller never gets "busy"
  because of the round trip. Bytes on any stream count as an answer, so a connection with
  traffic needs no round trip. An `OKAY` to `ping:` answers too, and the stream is closed at
  once. A round trip without an answer is given up after the limit for opening a stream (10 s);
  the next one follows 10 s after the last was sent, so a silent TV gets round trips at 10 s and
  20 s and is lost at 25 s. Unlike the other limits, the silence is checked after received
  bytes are counted: bytes are proof of life however late the layer hands them to the core (a
  busy event loop, a suspended process), and a connection that just spoke is not ended as idle.
  The limits of requests still act before the input. The end is `Error::Idle` itself, of the
  kind "lost". A write the TV does not take for 10 s is the Tokio layer's to see (task 4.1). An
  open connection now always has a deadline.
- **A message that cannot come in a phase is a protocol error (D10, task 3.2).** Before the
  connection is open: `OPEN`, `OKAY`, `WRTE`, `CLSE`, an `AUTH` that is not a token, and `CNXN`
  while the token is being signed. On an open connection: `CNXN`, `AUTH` and `STLS`; the TV
  started over, and the streams cannot be trusted. `STLS` at any time before the connection is
  open is "TLS required".
- **How a connection ends, and with which kind (D10, task 3.1).** The end of the connection
  before it is open is a failed connection, also while the dialog waits: only the caller's wait
  that passed is "not confirmed". What a TV does when the user denies the dialog is device check
  8.3. Once the connection is open, every end the layer reports is "lost", with the layer's error
  inside. No connection and no attempt ends with "refused locally", "refused" or "no answer":
  those tell of one request. Where an error of another kind ends a connection (an error of the
  layer before the connection is open; the client's own: a signature that cannot be made, a
  message that cannot be encoded, which the streams never make), the reason carries it:
  `Error::AttemptFailed`, of the kind "connection failed", before the connection is open,
  `Error::Lost` after. `ErrorKind::ends_connection` names the kinds, and the core checks it where
  a connection ends.
- **The close is the last output, once (D10).** `Output::Close` is added in one place, at the
  end of the call in which the connection ended, so no result and no event follows it: also not
  the answer to a request that arrives after a limit has passed. Nothing is sent once the
  connection has ended. Results a request collected are answered with the reason if the
  connection ended while it was handled; no input of the machine reaches that today (a request
  that sends a message with a body collects no result), a test inside the module forces it.
- **Closed by the caller (D10).** `Input::Shutdown` ends a connection, open or not: every stream
  and every waiting request ends with `Error::Closed`, and the reason of the end is the same,
  of the kind "closed by the caller". Nothing is sent; the TV ends the streams when the socket
  closes. Without it the layer could only report the end of the socket, which an open connection
  tells as "lost", and the owner would reconnect a connection it closed itself. The kind is a
  seventh row of D10's table, and the spec delta names it: a connection its owner closes ends as
  closed, which is not a failure.
- **The error kinds (D10, task 3.1).** As in the table of D10, "busy" has the kind "refused
  locally". The kinds of a single stream are "refused" (the TV answered `OPEN` with `CLSE`, or
  the stream of a request is closed) and "no answer". "Cut" is a result of a short command (task
  3.6), not an error of the core. An I/O error is kept as its kind (`std::io::ErrorKind`), so
  errors stay comparable and can be handed to every stream.
- **The decoder's debug print (D11).** It showed the bytes it holds; it shows their number now.
  The same for what the core keeps of a file being written (its content as packets) and of the
  users of its streams, which printed their bytes through a derived `Debug`, and for the five
  header bytes the packet decoder holds. None of them was reachable from a public type's print.
- **The simulated device in `fake-tv` (D12, tasks 5.1, 5.2).** `fake_tv::adb::SimulatedAdb` takes
  the messages, the decoder and the system description of `adb-client`, and nothing of its core;
  `fake-tv` depends on `adb-client`, which takes `fake-tv` for its tests only, as `shield-remote`
  does. Where D12 leaves the choice, it does what AOSP's daemon does:
  - *It reads independently of its writes.* A task of each connection writes, and the
    connection's loop never waits for it, so a transfer in both directions does not stall.
  - *Checksums.* Every checksum the client sends is verified until the client's `CNXN`, then as
    the smaller of both versions decides; a message that does not decode closes the connection.
  - *Authorisation.* A rejected signature gets a new token; tokens are made from a counter with
    SHA-256, different for every one, not random. A public key is checked whole, `n0inv` and
    `rr` included, which the verifier of old Android versions calculated with. "Deny" sends
    nothing, as the daemon does; the dialog can also stay unanswered. "Always allow" stores the
    key. The further token of Android 5 to 10 after the first public key is an option.
  - *Streams.* Its numbers count from 1 over all its connections and are never used twice. It
    closes a stream once its command ended and the client acknowledged all of its output; it does
    not answer the client's `CLSE`, nor a message for a stream it does not know.
  - *Commands.* Besides the scripted ones, `echo <text>` writes the text, an empty command is an
    interactive shell that does not end, and any other command fails with exit code 127 and the
    error text of the TV's shell. Output is cut into packets of at most 64 KiB, and the packets
    across the bodies of the connection's largest size. Without `shell_v2`, `shell,v2,raw:` is a
    service it does not have.
  - *Faults.* Besides those of D12, a wrong checksum and an unknown command. The early close is
    a close at once, or once a stream received a number of bytes of standard input, before they
    are acknowledged: the latter is how a connection lost during a file write is tried.
  - *The file store.* `cat` creates the temporary file with the permission bits 0644 and writes
    to it as standard input arrives, so it stays with a part of the content when the connection
    is lost, as on a TV; the path keeps the earlier file.
- **The end-to-end tests (D12, task 5.3).** `tests/simulated_adb.rs` has a module per requirement of
  the spec delta, named after it, with its title in the doc comment, and a test per scenario; a
  few tests add what a requirement says beyond its scenarios (a wrong `magic`, an unknown
  command, bodies within what the TV announced, the further token of Android 5 to 10, a denied
  dialog, a TV without `shell_v2`, a stream closed by its caller, a write the TV does not
  acknowledge, the size check of a file). The scenario of the log is task 5.4. They run on the
  real clock and skip the limits as the tests of the layer do, after the simulator has seen the
  request whose limit is skipped. They found no fault in the crate.
- **The options of `atv-probe adb` (D13, task 6.1).** Every command takes `--port` (5555 by
  default), `--dir` and `--key`, not `info` alone. Added where D13 leaves the value to the probe:
  `authorise --name` (the name stored with the key on the TV, `atv-probe` by default; `std` has
  no host name and no crate is added for `atv-probe@<hostname>`), `shell --seconds` (10 s, up to
  1 h) and `--max-output` (in KiB, 256 by default, up to 4096: the crate's bounds; device check
  8.4 needs 1 MiB), and `push --mode` (octal, 644 by default). `shell` joins the words after the
  options with spaces, as the `adb` program does; a command with quotes or pipes of its own is
  given as one argument. The probe ends with the command's exit code, and with failure when
  `watch` sees the connection end before its time: that end is what a standby check is for, and
  it is printed with its kind before the error line.
- **A key only `authorise` stores (D13, task 6.1).** Without a stored key and without `--key`,
  `info`, `shell`, `push`, `watch` and `report` connect with a key created for the run and not
  stored: a TV without authorisation answers them, one with authorisation ends as "not
  authorised", which `info` is for. Only `authorise` creates the stored key, before it connects,
  so a dialog that is not confirmed in time leaves the key for the next attempt. The key file is
  created with `create_new` and the bits 0600, as the other identities; a file of `--key` is only
  read. A key that cannot be read is told by its file and the kind of `KeyError`, never by its
  content.
- **One line per failed result, with what to do (D13, D10).** As the `shield` commands do: the
  result in words, what to do (not authorised: the `authorise` command line with the same
  `--port`, `--dir` and `--key`; TLS required: wireless debugging is not supported;
  connection failed: network debugging or, on most Philips and Sony TVs, USB debugging, and the
  port), and the kind.
- **`push` reads the size back with `wc -c < '<path>'` (D13, task 6.1).** The path is quoted with
  `adb_client::quote`; a size that differs from the local file's is a failure. The content itself
  is not compared: that needs a hash on both sides, and the crate's write already checks the
  size on the TV before it moves the file into place (D8).
- **The commands of `report` (D13, task 6.2).** The five properties come from one command, a
  loop that prints `<name>=<value>` for each; `getprop` takes one name at a time. Whether the
  shell may write in `/data/local/tmp` is tried by creating and removing a file of its own
  (`atv-probe-check`), the only command of the list that writes. Each command has 20 s and
  4 MiB, and one that fails, is cut or gets no answer does not stop the others. Files are
  `<NN>-<name>.txt`, with `<NN>-<name>.stderr.txt` only for error text; a command without an
  answer has neither, and `summary.txt` says why. The summary holds the probe's version and what
  `info` prints, so a directory tells which TV it came from.
- **The tests of the probe (D13, tasks 6.1, 6.2).** As the `shield` commands: the functions behind the
  commands write into a buffer and run against `fake_tv::adb::SimulatedAdb`, with the test key
  of `adb-client` as the stored key where the TV has to know it. `authorise` is tried with a new
  key that the simulated TV stores ("Always allow") and knows at the next `authorise` and `info`,
  and with a dialog left unanswered. The command of `report` without an answer has its 20 s
  skipped on a paused clock after the simulator saw the stream and its opening was answered.
  The round-trip summary of `shield watch` is shared with `adb watch`.
- **The limits of connecting (Bounds, task 3.2).** The limit for the first answer counts from the
  client's `CNXN`, the one for the answer to the signature from the signature. Until the TV's
  `CNXN` the client sends bodies of at most 4096 bytes, the least a TV takes; its own are smaller.
- **The times a caller gives have a maximum (Bounds).** A short command's time and the wait for
  the dialog are at most 1 h each; more is refused as an invalid request, when the request is
  made and when the offer is created. A time without a bound, added to the current time, is a
  time that cannot be, and ended the program. These two are the only times of a caller the core
  adds to the clock; the others are constants.
- **The tests of the core share their helpers (tasks 3.5 to 3.9).** `tests/common/mod.rs` holds
  the machine with its time and the readers of its outputs, for `connection_core.rs` and
  `commands_core.rs`. Four tests of tasks 3.2 and 3.4 waited 10 s or more on an open connection;
  with liveness they now wait less or expect the round trip.
- **The tests of the layer (task 4.1).** They run against a scripted TV in the test, on the
  loopback interface, on the real clock: a paused clock that runs by itself jumps to the next
  limit whenever the tasks wait, also for bytes that are on their way, and ends connections as
  idle. Where a limit has to pass, the clock is paused, advanced by the limit and resumed. No
  address takes a TCP connection and never answers on every build host, so the limit of
  connecting is tried on the function that connects, with a connection that is never made;
  "refused" is tried on a closed port. For the write the socket does not take, the TV stops
  reading and every stream writes its largest message, 2 MiB together: macOS takes about
  400 KiB on the loopback interface whatever buffer sizes are asked for.
