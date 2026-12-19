# Design

## Context

See proposal.md for why. Constraints:
- ADR 0003: the owner of a TV's connections decides everything that is policy; protocol clients
  never reconnect.
- ADR 0005: the pattern of a protocol crate. A workspace crate without the SDK, the wire only, a
  core without I/O, stated bounds, typed errors, no secrets in the log.
- ADR 0006: `aws-lc-rs`, passed explicitly.
- ADR 0010 (new with this change): the SHIELD's service is an optional second connection next to
  the Android TV Remote protocol, in its own crate, with the project's own message definitions.

The facts about the service come from two sources, cited this way in the crate and in the
traceability table:
- **The openHAB `androidtv` binding**, `bundles/org.openhab.binding.androidtv` in openhab-addons at
  commit `c4b5f93e` (2026-12-18, version 5.3.0-SNAPSHOT, EPL-2.0), package
  `internal/protocol/shieldtv`. It exchanges fixed byte strings with a SHIELD and matches the
  answers by pattern, so it records the wire format and what real devices answer.
- **The maintainers' analysis of the SHIELD remote service** (2026-12-18). It is not published
  and gives no file of its own to the repository; the crate states its facts in its own words.

Neither has been tested by us on a SHIELD. Everything this design states about the SHIELD is
checked by the device checks of tasks group 8.

### Current State Analysis

Measured against `rust` at `0df2fce` (#269).

**The SHIELD's service is not used anywhere.** Neither the Python driver (`main` at `7a498bb`)
nor the Rust driver connects to port 8987. A SHIELD appears only as an Android TV Remote device:
- test data in `crates/androidtv-remote/src/device_cert.rs:106`, `:163-167`, `:202-207`;
- the fake TV's certificate form in `crates/fake-tv/src/certificate.rs:26`;
- the device profile `NVIDIA_SHIELD.json`, `crates/intg-androidtv/src/entities/media_player.rs:435`.

**What the driver offers instead of installed apps.** A fixed table of apps and links, loaded
from `apps.json` or the built-in copy (`crates/intg-androidtv/src/apps.rs:138`, `:145`). The
media player's source list is that table (`apps.rs:210`). A source opens a link or a package
(`apps.rs:218`, `entities/plan.rs:88`), and a package becomes a market link in the protocol
crate (protocol-crate design D9). The driver change `shield-apps` replaces the table for a
SHIELD; this change does not touch it.

**What this change can reuse.**

| Area | Where | Use |
|---|---|---|
| TLS client with `aws-lc-rs` | `crates/androidtv-remote/src/tls.rs:46-85` (any server certificate, handshake signature verified), `:93`, `:137-162` (TCP and handshake within one timeout) | The pattern, not the code: the new crate has no dependency on `androidtv-remote` (D1) |
| Core without I/O | `crates/androidtv-remote/src/core/` | The pattern of inputs, time and outputs (ADR 0005 item 3) |
| Generated definitions | `crates/protogen/src/main.rs:16-46` | A new target; `skip_debug` for the pairing result, which holds the private key (D10) |
| Test servers | `crates/fake-tv/src/lib.rs:1-30` | The simulated SHIELD is a new module of this crate (D12) |
| Probe | `crates/atv-probe/src/main.rs:40-236` (commands), `:42-46` (`discover`), `src/files.rs` (private files) | A `shield` command group (D13) |

**The SDK.** Not used by the crate, and nothing is needed from it.

## Goals / Non-Goals

**Goals:**
- A tested client for everything change `shield-apps` needs: pairing, host information, the app
  list, launch, app reports.
- Facts about real SHIELDs from the probe before the driver depends on them: offered services,
  framing, launch results, reports.

**Non-Goals:**
- Anything in the driver, the setup or the entities (`shield-apps`).
- Reconnecting, retries and backoff: the owner of the connection decides (ADR 0003).
- Keys, text, voice, volume, media, power, file transfer and app installation through this
  service (D14).
- Pinning the SHIELD's server certificate. The crate reports its fingerprint; whether to pin it is
  the owner's policy (D5).

## Decisions

### D1 A crate of its own: `shield-remote`

Three layers, as in `androidtv-remote` (ADR 0005, ADR 0010):
- the generated definitions;
- a core without I/O: the session start, pairing, host information, apps, framing and
  liveness are state machines. A received chunk of bytes, a request of the caller or the
  current time go in. Bytes to send, events, results and the end of the connection come out;
- a thin Tokio layer that owns the TCP and TLS stream and the timers and only executes.

The crate depends on neither `androidtv-remote` nor the SDK.

*Alternatives.*
- **A module of `androidtv-remote`.** Rejected: a different protocol with its own port, pairing
  and identity. ADR 0005 limits that crate to the Android TV Remote wire.
- **Inside the driver.** Rejected: `atv-probe` needs it without the SDK.
- **Share a small TLS helper between the two crates.** Rejected for now: about 60 lines, and the
  identities differ (generated by us there, issued by the SHIELD here).

### D2 The project's own definitions, written by hand

`crates/shield-remote/proto/shield.proto` defines only the messages the crate uses, with generic
names chosen by the project and comments in the project's words. `proto/NOTICE.md` says that the
definitions are the project's own (MPL-2.0) and that the wire format is the one the openHAB
binding at `c4b5f93e` exchanges with a SHIELD. The definition never names where a fact comes from
beyond that.

Field numbers and values:

| Message (package `shield`) | Fields | Notes |
|---|---|---|
| `Envelope` | `service` 1 (int32), `payload` 2 (bytes), `service_number` 3 (int32), `size` 4 (int32), `timestamp` 5 (uint64) | Every message on the connection. The client sets `service` and `service_number` to the same number. The SHIELD reads 3 and falls back to 1, and sets both. `size` alone announces the next message (D3); `timestamp` alone is a round-trip message (D8) |
| `Hello` | `command` 1 (1 = hello), `client_name` 2, `platform` 3 (1 = Android), `capabilities` 5 | Service 1. Field 4 is not used |
| `AuthMessage` | `command` 1, `body` 2 (bytes) | Service 10. Commands: 1000 access level (from the SHIELD), 1101 code request, 1103 code shown (from the SHIELD), 1105 code, 2101 pairing result (from the SHIELD), 2200 unpair |
| `AccessLevel` | `level` 1 (1 = none, 1000 = full), `device_name` 2, `capabilities` 3 | Body of command 1000 |
| `PairingCode` | `code` 1, `client_id` 2 | Body of command 1105 |
| `PairingResult` | `result` 1, `message` 2, `private_key` 3 (bytes, PKCS#8 DER), `certificate` 4 (bytes, X.509 DER) | Body of 2101. Results: 1 paired, 2 wrong code, 3 the SHIELD could not create the identity, 4 code expired, 5 code replaced by another client's request, 1000 unknown failure |
| `HostInfoMessage` | `command` 1 (1101 request, 2101 answer), `body` 2 | Service 11 |
| `HostInfo` | `device_name` 1, `address` 2, `port` 3, `device_id` 4, `abis` 5 (repeated) | Body of 2101. `device_id` stays the same until a factory reset |
| `AppsMessage` | `command` 1, `body` 2 | Service 1009. Commands: 0 list request, 1 list, 2 launch, 3 launch result, 4 app added, 5 app removed, 6 app updated |
| `App` | `package` 1, `name` 2, `category` 3, `banner_url` 4, `enabled` 5, `tv_app` 6 | `tv_app`: the app has a launcher entry for TV. Category values: 0 undefined, 1 audio, 2 game, 3 image, 4 maps, 5 news, 6 productivity, 7 social, 8 video |
| `AppList` | `apps` 1 (repeated `App`) | Body of command 1 |
| `Launch` | `package` 1 | Body of command 2 |
| `LaunchResult` | `result` 1 (0 started, 1 no such app) | Body of command 3 |

Capability bits the crate knows: 32 media, 64 host information, 128 framing, 512 code expiry
reports, 1024 round-trip messages, 8192 apps. The client announces 64, 128, 512, 1024 and 8192.
It does not announce text input, so it gets no keyboard reports and never becomes the SHIELD's
keyboard client (D14).

*Alternatives.*
- **Copy the openHAB binding's byte strings.** Rejected: EPL-2.0 code in an MPL-2.0 crate, and
  fixed strings cannot carry other names, lengths or codes. The crate's tests check that its
  messages are the ones the binding sends where both send the same message (task 3.8).
- **No definition file, hand-written `prost` structs.** Rejected: the other crates generate from
  `.proto` files with `protogen`; one way for all three.

### D3 Framing: one write per message, read by field order

The service has no length prefix and no delimiter. The SHIELD treats each chunk it reads from the
TLS socket as one message. A message over 2048 bytes is announced first by an `Envelope` with
only `size`; the SHIELD then collects exactly that many bytes.

**Sending.** Each message is passed to TLS with one write and flushed before the next. A message
over 2048 bytes is preceded by its announcement, also one write. The crate's own messages are far
smaller; the rule is implemented and tested anyway.

**Receiving.** The SHIELD writes the same way, and the client must not rely on how TLS reads are
cut: a read may hold part of a message or several messages. The decoder reads protobuf fields one
by one from its buffer:
- A complete message ends at the first of:
  - its field 3, 4 or 5: the SHIELD writes fields in ascending order, and 3 is the last field of
    its messages, while 4 and 5 always come alone;
  - a field whose number is not greater than the one before, which starts the next message;
  - 100 ms without new bytes, if the buffer holds complete fields.
- After an announcement, exactly `size` bytes are one message.
- A field that is not complete waits for more bytes.
- A wire type the definition cannot hold (groups, field number 0) is a protocol error, and the
  connection ends: the stream cannot be resynchronised.
- A complete message whose payload does not decode is ignored and logged without its content.

Bounds: an announcement of more than 1 MiB, or more than 64 KiB of unannounced bytes without a
complete message, ends the connection as a protocol error.

*Alternatives.*
- **One TLS read is one message**, as the SHIELD itself reads. Rejected: `tokio-rustls` does not
  promise that a read returns exactly one record.
- **Split at a closing `service_number` only**, as the openHAB binding does. Rejected: it fails for
  announcements and round-trip messages, and for any message without field 3.

### D4 Session start and the services the SHIELD offers

After TLS the client sends `Hello` with its name (shown on the TV during pairing) and its
capabilities. The SHIELD answers on service 10 with `AccessLevel`: full, or none. The answer
carries the SHIELD's name and the bits of the services it runs. The core reports the access
level, the name and the offered services.

Before a full level, only host information and pairing are allowed. Any other message would make
the SHIELD close the connection, so the core refuses such a request locally with an error.

A request for a service whose bit the SHIELD does not announce is refused locally in the same
way, for the same reason. The probe shows the offered services, so the device checks show what
current firmware runs (the media service, bit 32, was not running on the devices known so far).

The core never sends a service number above 2000, and never a message for a service it does not
define.

### D5 Pairing and the client identity

1. The client sends a code request. The SHIELD shows six digits on the TV for 60 seconds and
   answers "code shown".
2. The caller passes the code, and the client sends it with the client identifier.
3. The SHIELD answers with a pairing result.

| Result | Core reports | The pairing |
|---|---|---|
| paired | the identity: PKCS#8 private key and X.509 certificate | done; the connection is authorised at once, without a reconnect |
| wrong code | wrong code | the SHIELD closes its code screen; a new code request starts again on the same connection |
| expired | expired | same; sent because the client announces bit 512 |
| replaced | another client asked for a code | same |
| could not create the identity / unknown | failed, with the SHIELD's message | ended |

There is one code at a time across all clients of a SHIELD. A code belongs to the connection that
asked for it: a reconnect between request and code makes the pairing fail. The core never
reconnects (ADR 0003).

**The client identifier.** The SHIELD stores the client's certificate under this identifier. A new
pairing under the same identifier replaces the old certificate, so the old identity stops
working. It must be unique per client installation and stable for it. The caller passes it; the
crate offers a generator of a random identifier (16 hexadecimal digits). The openHAB binding
always sends the same fixed value, so two of its installations replace each other's pairing.

**The identity** is a secret. Its type hides the key in `Debug`, it converts to and from PEM
(`PRIVATE KEY`, `CERTIFICATE`) for storage, and the crate writes no files. On later connections
it is the TLS client certificate. An access level of none on a connection with an identity means
the SHIELD no longer knows it (factory reset, a new pairing under the same identifier, unpair).
That is its own error kind, so the owner can ask for a new pairing (D9).

**The SHIELD's certificate** is self-signed, created on the SHIELD's first start, and replaced by
a factory reset. The client accepts any server certificate and verifies the handshake signature,
as `androidtv-remote` does. The layer reports the certificate's SHA-256 fingerprint, so an owner
can store it at pairing and compare it later. The probe does (D13); the driver decides in
`shield-apps`.

**Unpair.** The client sends unpair only on a connection opened with an identity. The SHIELD then
forgets that certificate. There is no answer, and the connection keeps its level until it
closes. On a connection without an identity the request is refused locally: the SHIELD may fail
on it.

### D6 Apps

- **List.** The client sends the list request. The answer, usually announced (D3), holds one
  entry per launcher entry. Entries are deduplicated by package, keeping the first, and at most
  1000 entries are kept; more are cut with a log line. Names are in the SHIELD's language. The
  home screen app is not in the list. The SHIELD sends nothing for an empty list, so after 10
  seconds without an answer the core reports "no answer" and the owner treats it as unknown.
- **Launch.** The client sends the package. The SHIELD starts the package's TV launcher entry, or
  its normal one, waking the SHIELD and ending the screensaver first, and answers started or no
  such app. Answers carry no request identifier, so the core allows one launch at a time: a second
  launch while one waits is refused as busy, and after 10 seconds the waiting launch is reported
  as unanswered. An answer that arrives later is dropped with a log line.
- **Reports.** Installed, updated and removed apps are events with the `App` (only the package for
  a removal). An update may arrive as removed followed by added.
- **Banner images.** `banner_url` is passed on as it is. It points to plain HTTP on the SHIELD on a
  port that changes, and the server behind it stops 20 seconds after its last request. The crate
  does not load images.

### D7 Host information

Allowed before pairing. The client sends the request and the core reports name, address, port,
device identifier and ABIs. The device identifier lets the owner tell whether the device at an
address is the one it paired with. The answer has no model or MAC address.

### D8 Liveness

The SHIELD sends nothing on its own to keep a connection alive and never closes an idle one.
After the greeting the client sends a round-trip message (`Envelope` with only `timestamp`, the
current time in milliseconds) every 5 seconds. The SHIELD echoes it. With nothing received for
16 seconds, the connection counts as lost. The echo also gives the round-trip time, which the
probe prints.

### D9 Errors are classified by what the owner does with them

As in protocol-crate D7:
- **connection failed:** TCP, TLS or the greeting within 10 s;
- **not paired:** access level none on a connection with an identity;
- **lost:** closed by the SHIELD, a TLS error after the greeting, or 16 s of silence;
- **protocol error:** framing, bounds, a message that breaks the sequence;
- **refused locally:** not authorised, service not offered, busy, unpair without an identity.

Pairing results are D5. The crate never logs a code, a key, a certificate or an identity (D10).

### D10 Nothing secret in the log

Never logged at any level: the code, the client identifier, the private key, the certificate,
the identity and the raw bytes of a pairing result. `PairingResult` gets no derived `Debug`
(`protogen` `skip_debug`); the crate implements a `Debug` that shows only the result and message.
Received messages the core does not handle are logged with service, command and length, never
their content. A test captures the log of a pairing at trace level and checks it.

### D11 Discovery

The SHIELD announces `_nv_shield_remote._tcp.local.` on port 8987. The TXT record `SERVER` holds
the device identifier of D7, and `SERVER_CAPABILITY` the offered services as a decimal number,
taken when the service registered. The crate exports the service type, the port and a parser for
the TXT values; it does not search itself (ADR 0005 item 2). The access level message (D4) is the
authoritative source of the offered services.

### D12 A simulated SHIELD in `fake-tv`

A new module `fake_tv::shield` with `SimulatedShield`, a server on the loopback interface with
its own self-signed certificate:
- It reads as the SHIELD does: each received chunk is one message unless announced.
- It closes the connection for a message before the greeting, for a protected service without
  authorisation and for a service it does not run.
- It authorises a client certificate it issued, pairs with a code the test reads, and returns a
  generated identity.
- It answers host information, the app list (announced when over 2048 bytes, with duplicates on
  request), launches with a chosen result. It pushes app reports on request.
- It echoes round-trip messages, can go silent, and can split or join its writes, to test D3.
- It records what it received.

Its services and their bits are configurable, so the tests cover a SHIELD with and without the
apps service.

### D13 `atv-probe shield`

New subcommands, each taking the SHIELD's address:

| Command | Does |
|---|---|
| `shield discover` | Lists SHIELDs found by mDNS with name, address, device identifier and offered services |
| `shield info <host>` | TLS details, the server certificate fingerprint, host information and access level; pairs nothing |
| `shield pair <host> [--name]` | Pairs. Stores the identity, the client identifier and the server fingerprint in private files next to the Android TV Remote identity |
| `shield apps <host> [--banners <dir>]` | Prints the list: package, name, category, TV app, enabled, banner address; the number of entries before and after deduplication, and whether the answer was announced. With `--banners`, then downloads each app's banner into `<dir>` (see below) |
| `shield launch <host> <package>` | Launches and prints the result and the time it took |
| `shield watch <host> [--seconds]` | Stays connected and prints every report and the round-trip times |
| `shield unpair <host>` | Unpairs and deletes the stored identity |

Every command connected with an identity prints the access level and warns when the server
fingerprint differs from the stored one.

`--banners <dir>` fetches the banners right after the list arrives, since the SHIELD's banner
server stops 20 seconds after its last request (D6): four at a time, `http` and `https` only, no
redirect, 10 seconds and 5 MiB per banner. Each is saved as the package name, made a safe single
file name, with the extension of its type (`png`, `jpg`, `webp`, else `bin`), replacing an
existing file. A banner that fails is reported and counted and does not fail the command. The
HTTP client is the workspace's `reqwest` without a crypto provider of its own; the probe installs
`aws-lc-rs` (ADR 0006). The probe's version becomes 0.8.0. Its README gets a
SHIELD section with working examples and the list of what to report.

### D14 What the crate leaves out, and why

| Service | Why not |
|---|---|
| Keys, mouse, gamepad | The Android TV Remote protocol sends any key code; this service knows 33 keys |
| Text input | Works through the Android TV Remote protocol (protocol-crate D19). Here it would make the SHIELD switch to another keyboard |
| Foreground app by polling the text field | The Android TV Remote protocol reports the app. Polling here replaces the SHIELD's on-screen keyboard while it runs |
| Voice | The audio would travel over a second, unencrypted socket that anyone can connect to; the Android TV Remote protocol carries it inside TLS |
| Volume | Reported by the Android TV Remote protocol; revisit if device check 12.5 of protocol-crate shows a gap |
| Media, private listening, file transfer, app installation | Not running on the SHIELDs known so far. File transfer and installation do not belong in a remote |
| Power | The service cannot report it; any command only wakes a sleeping SHIELD |
| Remote locator, feedback, catalog | Not needed by the driver |

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| TCP, TLS and the greeting's answer | 10 s | connection failed |
| Each pairing step (code shown, result after the code) | 10 s | pairing failed, connection ended |
| Waiting for the user's code | the caller's; the SHIELD's code lives 60 s | the SHIELD reports expired |
| Silence | 16 s, with a round-trip message every 5 s | lost |
| Announced message | 1 MiB | protocol error |
| Unannounced bytes without a complete message | 64 KiB | protocol error |
| Quiet time that ends a message without field 3 | 100 ms | the message is decoded |
| Apps kept from a list | 1000 | the rest are cut, logged |
| App list answer, launch answer, host information answer | 10 s | "no answer" reported; the connection stays |
| Launches waiting | 1 | a second one is refused as busy |
| Requests queued in the Tokio layer | 16 | refused as busy |
| A write the SHIELD does not take | 10 s | lost |

## Risks / Trade-offs

- [The SHIELD's framing differs from what D3 assumes on some firmware] → The decoder does not
  depend on read boundaries. The simulated SHIELD splits and joins writes. Device check 8.3 reads a
  list over 2048 bytes.
- [A message from the client is merged with another or split by TLS] → One write and a flush per
  message; messages from the client are below 2048 bytes. Tested against the simulated SHIELD,
  which reads one chunk per message.
- [A pairing replaces another client's pairing] → A random client identifier per installation
  (D5). The probe and, later, the driver each have their own.
- [The SHIELD is reset and the identity no longer works] → "Not paired" is its own error kind
  (D9). The probe says to pair again.
- [Another device answers at the address with a valid TLS service] → The server fingerprint is
  reported; the probe warns on a change. The driver decides whether to pin it.
- [A request closes the connection because the service is not running] → Requests are checked
  against the offered services and refused locally (D4).
- [A late launch answer is taken for the next launch] → One launch at a time, a late answer is
  dropped (D6). The driver sequences commands anyway (ADR 0009).
- [An app does not launch (reported for Kodi)] → The result "no such app" or "no answer" is
  reported; device check 8.5 tries Kodi. The driver change falls back to a link.
- [The vendor changes or removes the service] → It is optional by ADR 0010; the Android TV Remote
  connection does not depend on it.
- [Secrets in the log] → D10 and its test.

## Migration Plan

Nothing is migrated; the driver does not change. Verification:
- unit tests of the core and the decoder, with property tests of the decoder against any split of
  the byte stream;
- end-to-end tests of the Tokio layer against the simulated SHIELD;
- the log test of D10;
- device checks with `atv-probe shield` on SHIELDs of the maintainers and the community (tasks
  group 8), on the current firmware.

## Open Questions

- Does current firmware run the media service (bit 32)? If it does, a later change may use its
  playback reports. The probe prints the offered services (device check 8.1).
- Does a launch wake a sleeping SHIELD and start the app in one step? Device check 8.5.

## Deviations found while implementing

Recorded with the crate (tasks 1 to 5); none changes behaviour a user, a Remote or a SHIELD
observes, so the spec delta stays as it is.

- **Wire tests compare messages, not bytes (task 3.8).** The openHAB binding writes only field 1
  of the envelope, where the crate writes fields 1 and 3 (D2), and writes some zero values
  explicitly (command 0 of the app list request, field 1 = 0 of its round-trip message), which
  protobuf leaves out. Its bytes are therefore not the crate's. Each test decodes the binding's
  bytes with the crate's definitions and checks that they are the message the crate builds, and,
  where the binding writes no zero value, that the crate's bytes are the binding's followed by
  field 3. The SHIELD's answers the binding matches are fed to the core and give the expected
  results.
- **`PairingCode` has no derived `Debug` either**, besides `PairingResult` (D10): it holds the
  code and the client identifier.
- **Error kinds.** `ErrorKind` has the five classes of D9 and two more: `NoAnswer` for a request
  without an answer in time while the connection stays (D6, D7), and `PairingFailed` for a
  pairing result other than "paired" and for a pairing step without an answer, which also ends
  the connection (Bounds). `PairingFailure::can_retry` tells the wrong, expired and replaced
  codes apart.
- **What the core refuses locally besides D4:** a request before the answer to the greeting (as
  not authorised; the layer returns the client only after the answer), a code that is not six
  ASCII digits, an empty client identifier, a code while no code is shown, an empty package.
- **Expired and replaced codes while nobody waits** (the code is shown and the caller has not
  sent it yet) are an event, `Event::PairingEnded`; a successful pairing and a later access level
  message are `Event::AccessLevel`.
- **A paired result with an identity that cannot be used** answers the code with a protocol
  error; the connection counts as authorised, as the SHIELD authorised it.
- **Requests that wait together share one message.** A host information or app list request
  while one of the same kind waits sends nothing more and gets the same answer.
- **Framing bounds act early.** An announcement of 0 bytes or fewer is a protocol error, like one
  over 1 MiB. A length-delimited field longer than 64 KiB without an announcement is a protocol
  error as soon as its length is read, instead of after 64 KiB have arrived.
- **The timestamp of a round-trip message** is the wall clock the layer passes in when the
  machine is created, plus the time passed since: the core reads no clock.
- **PEM is written by the crate itself.** `rustls-pki-types` reads PEM but does not write it, so
  the identity encodes base64 without a lookup table, as it encodes a private key; no dependency
  is added.
- **The simulated SHIELD drives its TLS server connection itself** and feeds the received bytes to
  `rustls` one TLS record at a time. `tokio-rustls` may return the data of several records in one
  read, which would hide a client that writes two messages at once; one record per chunk is the
  strictest reading of the SHIELD's rule (D3). The identities it issues are RSA keys of 2048 bits
  with a self-signed SHA256withRSA certificate, as the SHIELD's (`rcgen` with `aws-lc-rs`).
