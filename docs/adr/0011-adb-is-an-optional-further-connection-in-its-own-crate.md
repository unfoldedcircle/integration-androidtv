# ADR 0011 — ADB is an optional further connection of a TV, in its own crate

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-20                                                                          |
| **Amended**    | 2026-12-21: item 6 and its cost, `rsa` also reads and writes the key's PKCS#1 and PKCS#8 forms, and the signature is blinded with random numbers of `aws-lc-rs`, a direct dependency of `adb-client` (change `adb-protocol`, design D3, D4); item 7, TLS with pairing is not supported, after the device checks on a Chromecast with Google TV on Android 14 (design D5); 2026-12-21: item 5 and the costs, the helper program's file is the one file the driver writes on a TV, and the helper only reads (ADR 0012, change `adb-helper`); 2026-12-22: item 5, a user's own command is logged with its text, for support (change `adb-features`, design D10); 2026-12-22: item 1, the keys of HDMI 1 to 4 are the one kind of key that is sent over ADB, to show an input on a TV that needs them (change `adb-helper`, design D7) |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0003, ADR 0005, ADR 0006, ADR 0010, ADR 0012; change `adb-protocol` (design D1, D3, D4, D5, D14); issues #49, #59 |

## Context

The Android TV Remote protocol cannot list installed apps, reports the foreground app only while
its input method feature is active, knows nothing about what an app plays, and its input keys are
ignored by most TV sets. Users ask for these functions (#49, #59), and other integrations get
them through the Android Debug Bridge (ADB).

ADB runs commands on the TV as its shell user. That is far more than a remote needs:
- The user must turn on the developer options and network debugging at the TV, and confirm a
  dialog.
- On port 5555 the traffic is not encrypted, and the TV is not authenticated.
- A TV with network debugging on is open to every device in the network that it once allowed, and
  on a TV without authorisation to all of them.
- Google's own devices on Android 14 offer only "wireless debugging": TLS, a pairing code, ports
  that change, and debugging turned off at every start.
- Getting state from a TV means running its diagnostic commands, whose output differs between
  Android versions and vendors.

The existing Rust crates for ADB either need an ADB server, or are blocking, or depend on `ring`
(change `adb-protocol`, design D1). The migration research accepted ADB "only as a pure
implementation without adb server".

## Decision

1. **ADB is used in addition to the Android TV Remote protocol, never instead of it.** The
   Android TV Remote connection stays the primary connection of every TV. ADB is used for what
   that protocol lacks: the foreground app, installed apps, media information of local playback,
   inputs and settings. Keys, text, volume, power and voice stay with the Android TV Remote
   protocol, with one exception: the keys of HDMI 1 to 4 may be sent over ADB to show an input the
   user selected, because TVs ignore them from the Android TV Remote protocol and a Sony TV takes
   them over ADB. There is no command for any other key.
2. **It is optional and off by default.** It is offered in the setup's expert mode only, with a
   text that says what turning on debugging means. A TV without it, or whose ADB connection
   fails, works as it does today.
3. **Its client is a workspace crate of its own, `adb-client`**, built as ADR 0005 describes: no
   dependency on the SDK or on the other protocol crates, the wire only, a core without I/O, a
   thin Tokio layer, stated bounds, typed errors, no secrets in the log. It never reconnects; the
   owner of the TV's connections does (ADR 0003). It speaks to the TV directly: no `adb` program,
   no ADB server, no C library for the protocol.
4. **The client's key is a secret**, stored and protected like the Android TV Remote identity.
   The key is offered to a TV only while the user is in the setup, because the TV then shows a
   dialog.
5. **What the driver runs on a TV is fixed and read-only, apart from what the user asks for.**
   The driver's own commands read state or do what the user selected (open an app, switch an
   input). A command a user wrote themselves is run as written, only from a place the user put it.
   It is logged with its text, because support is almost impossible without it; the guide says
   so. The one file the driver writes on a TV is its helper program,
   which only reads (ADR 0012).
6. **The signature of classic ADB is made with the crate `rsa`** (0.10 or later), because
   `aws-lc-rs` does not sign with SHA-1. `rsa` also reads and writes the key's PKCS#1 and PKCS#8
   forms. Every signature is blinded with random numbers of `aws-lc-rs`, which `adb-client`
   depends on directly. This is not a second crypto provider in the sense of ADR 0006: TLS, key
   generation, random numbers and everything else stay on `aws-lc-rs`.
7. **Classic ADB over TCP only; TLS with pairing is not supported.** The crate tells a TV that
   requires TLS apart, so the user gets a clear answer. Wireless debugging is off after every
   restart of such a TV and changes its port, so a driver could not keep its connection (device
   checks of `adb-protocol`, 2026-12-21).

### Alternatives considered

- **No ADB; wait for vendors' services** such as the SHIELD's (ADR 0010). Rejected: only NVIDIA
  has one that is known, and it has no media information and no inputs.
- **A separate ADB integration**, as `unfoldedcircle-adbtv`. Rejected: two entities for one TV,
  and the two connections cannot be combined into one state (foreground app from one, keys from
  the other).
- **An existing crate or the `adb` program.** Rejected: `ring`, blocking I/O or a server process
  on the Remote.
- **Replace the Android TV Remote protocol where ADB is on.** Rejected: keys are slow over ADB up
  to Android 11, and the user would lose control when debugging is turned off.

## Consequences

**Positive**

- Installed apps, the foreground app, media information and inputs for TVs of any vendor, for
  users who accept debugging.
- The protocol can be checked on devices with `atv-probe` before the driver depends on it.
- One owner supervises all connections of a TV; ADB sleeps and wakes with it.

**Negative / costs**

- A further connection per TV to supervise, and a further setup step with a dialog on the TV.
- Parsing the output of diagnostic commands, which changes between Android versions; a helper
  program on the TV (ADR 0012, change `adb-helper`) reduces this and adds a part that is not
  Rust.
- A new dependency, `rsa`, with its integer arithmetic and its key encodings.
- Support questions about a mode whose reliability depends on the TV. The mode is documented as
  advanced, with the list of devices it was checked on.
- Users are asked to turn on a function that weakens the TV's security in their network. The
  setup says so.
