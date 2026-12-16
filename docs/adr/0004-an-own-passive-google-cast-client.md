# ADR 0004 — An own passive Google Cast client behind an own trait

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-16                                                                          |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0002, ADR 0003; [migration plan](../specs/rust-migration/PLAN.md) Q4b, spike S4; baseline `cast-media-info`, `power-and-volume`, dispositions D-CI-1 to D-CI-8 |

## Context

With the option "Google Cast media information", the driver reads what a TV plays through Google
Cast: title, artist, album, artwork, position, playback state. It also seeks, and sets the volume
through Cast. The Python driver uses `pychromecast`, with one thread per TV. It only listens:
- it connects to the receiver;
- it follows the session of the running app;
- it never launches or loads anything.

The plan (Q4b) asks for an existing Rust crate, with an own client only as the fallback. The
rules that decide:
- Tokio only;
- exactly one crypto provider in the tree, `aws-lc-rs`, with no `ring` and no OpenSSL;
- no forked libraries;
- robust against what a TV sends: a bounded frame size, no panic;
- passive observation;
- status that can be traced to the app session that sent it, so that a late status of the app
  before is ignored (#76, #149).

Spike S4 (2026-12-16) compared the candidates on crates.io from source and with `cargo tree` for
aarch64 Linux. Nothing was compiled against a device.

| Crate | Fails on |
|---|---|
| `oxicast` 0.0.5 | **`ring` chosen in code**: `rustls::crypto::ring::default_provider()` (`client/connection.rs:64`); `ring` installed as the process default at connect (`client.rs:178`); `ring` v0.17.14 in `cargo tree` with `default-features = false`. rustls has deprecated that provider. Status without its source session (its issue #38); generic metadata drops artist and album; partial status not merged; 0.0.x with a breaking 1.0 plan; one maintainer. |
| `cast-sender` 0.4.0 | `smol`, not Tokio. TLS through `async-native-tls`, so OpenSSL in the tree. `vec![0; len]` from the wire length (`client.rs:62`). No seek. 97 added crates. |
| `rust_cast` 0.21.0 | Blocking `std::net` I/O and a fixed stream type, so a thread per TV. `Vec::with_capacity(length)` from the wire (`message_manager.rs:250`). A second protobuf stack (`protobuf` 3.7). |
| `fcast-sender-sdk` 0.3.0 | Launches its own receiver app; not passive. `ring`. |
| `tv-rs-cast` 0.7.1 | No heartbeat, no frame limit, `prost` 0.13, `ring`. |
| `vuio-cast` 0.0.4 | A fork of `oxicast`; excluded. |

Closing the gaps of `oxicast` upstream would take four pull requests to a 0.0.x crate whose
maintainer pinned `ring` on purpose:
- passing in our own TLS configuration;
- raw metadata;
- the source session on each status;
- the volume control type.

Until all are merged the crate could not be used.

## Decision

1. **An own minimal Google Cast client, as its own crate in this workspace, behind an own
   trait.** The crate has no dependency on the SDK or the driver. The rest of the driver depends
   only on the trait:
   - events: connection state, receiver status with volume, merged media status;
   - commands: seek, set the volume level, set mute, ask for the status.
2. **Passive only.** The client never sends LAUNCH, LOAD, STOP or queue messages. It connects to
   the receiver, follows the session of the running app, and asks for its status. A test
   enforces this.
3. **One connection, never a reconnect.** The client handles one connection: framing, the
   heartbeat (answers PING, sends PING, liveness timeout), requests with time limits. It reports
   that the connection ended and why. Opening, re-opening and closing belong to the owner of the
   TV's connections (ADR 0003).
4. **TLS of the driver.** The client takes the TLS setup the protocol client already has
   (`aws-lc-rs`, a verifier that accepts the receiver's self-signed certificate and still checks
   the handshake signatures). It installs no process-wide default.
5. **Semantics the specs need:**
   - status is accepted only from the session of the current app, and a late one is dropped;
   - a status without media keeps what is known;
   - a seek does not change the playback state;
   - a volume step is computed from the last receiver status.
6. **Bounds:**
   - frames of at most 64 KiB, a zero length rejected;
   - bounded command and event channels;
   - a time limit per request.

   Exact values are design values of M6. Payloads are never logged; they can hold tokens.
7. **Reuse:** `prost` 0.14, as in the protocol crate. `oxicast` (MIT OR Apache-2.0) is reference
   code for framing, message routing and tests, not a dependency.

### Alternatives considered

- **`oxicast` as it is.** Rejected: `ring` in the tree against the single-provider rule, a
  process-wide provider install, and no way to drop late status of the app before.
- **`oxicast` after upstream changes.** Not rejected for later. The trait keeps the swap cheap if
  a 1.x accepts a caller's TLS configuration without `ring` and carries the source session.
- **A fork of `oxicast`.** Rejected: no forked libraries in the tree.
- **`rust_cast`, `cast-sender`, the others.** Rejected for the reasons in the table.
- **No Google Cast.** Rejected: media information, seek and absolute volume are part of parity.

## Consequences

**Positive**

- No second crypto provider, TLS stack, runtime or protobuf stack.
- The behaviour behind #76, #149 and D-CI-1 is ours to get right, and it is tested against an
  in-process fake receiver without a device.
- One task per connection, as everywhere else in the driver.

**Negative / costs**

- About 900 lines of code and 500 to 700 lines of tests to write and maintain in M6. That is
  effort the plan hoped to buy.
- Protocol corners that `pychromecast` handled over years are ours to find, for example the
  extended status and apps without a media session. Their tests and `oxicast`'s serve as
  fixtures.
- The licence of the Cast message definition we take over is to be confirmed in M6, with a
  NOTICE as for the protocol definitions of the remote service.

### Not verified

Everything on a device:
- which apps report media through Google Cast on SHIELD, onn and Chromecast when they were
  started from the launcher;
- whether setting the receiver volume changes the volume of the TV;
- TLS of the Cast endpoint on older firmware;
- heartbeat timing, and behaviour in standby.

These are device checks of M6.
