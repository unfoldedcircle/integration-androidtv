# ADR 0005 — The protocol client is a workspace crate with a core without I/O

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-16                                                                          |
| **Amended**    | 2026-12-18: items 4 to 6, after the maintainers' analysis of remote service 7.1 and the device results of a Chromecast HD (change `protocol-crate`, design D5, D6); 2026-12-18: item 6, the settle time is 100 ms by default (change `voice-assistant`, design D11); 2026-12-18: item 4, the full definition of service 7.1 with separate client and TV messages (change `protocol-crate`, design D17); 2026-12-18: item 4, the maintainers' definition of the pairing channel (change `protocol-crate`, design D20) |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0002 (item 2), ADR 0003, ADR 0004; [migration plan](../specs/rust-migration/PLAN.md) Q7, spike S1, change M2; baseline `androidtv-remote-protocol`, dispositions D-RP-1 to D-RP-8 |

## Context

ADR 0002 decided that the client of the Android TV Remote Service v2 protocol is our own crate,
without a dependency on the SDK: no published Rust crate covers pairing, remote control and
voice. What that crate is, and where it stops, was left to spike S1.

Spike S1 built the crate `androidtv-remote` on the `rust` branch:
- framing with a size limit;
- the client identity: generated, or loaded from PKCS#1 or PKCS#8 PEM;
- the certificate of the TV;
- TLS;
- pairing;
- a session (negotiation, pings, idle timeout, state reports, keys, app links);
- key codes;
- the generated protocol types.

It has 29 unit tests and 10 tests against a TV simulated in the test. The test tool `atv-probe`
is built on it and released (`atv-probe-v0.1.0`). Nothing has run against a real TV.

The spike session is one Tokio task with a `select!` loop. The protocol decisions inside it live
in the same loop as the I/O: what to answer, when the connection counts as idle, which state
changed. ADR 0003 decided for the connections of a TV what the maintainers asked for here too:
production-ready and testable without I/O.

## Decision

1. **`androidtv-remote` is a crate of the workspace,** with no dependency on the SDK and no policy
   of the driver. The driver and `atv-probe` use it. Extracting it to its own repository stays
   possible (Q7).
2. **Its scope is the wire.**
   - The client identity: generate; load the PKCS#1 and PKCS#8 PEM forms the Python driver
     stored.
   - Reading the certificate of a TV (name, MAC address, key).
   - Framing with a size limit, and TLS.
   - Pairing, including the local check of a mistyped code.
   - The remote session: negotiation, answers to pings, idle detection, reports of power, app and
     volume, keys, app links, the voice transport.

   **Not in it:**
   - reconnecting, retries and backoff (ADR 0003);
   - discovery, which the driver does through the SDK;
   - Google Cast (ADR 0004);
   - entities and the setup.
3. **A protocol core without I/O, as in ADR 0003.** Pairing and the session are pure state
   machines: a received message, a request of the caller or the current time go in; the messages
   to send, state changes, results and the end of the connection come out. Time is passed in. A
   thin Tokio layer owns the TLS stream and the timers, and only executes. The spike's session
   task is split this way in M2; the spike code is brought up to this ADR and the specs, not
   assumed to meet them.
4. **The protocol definitions: both channels from the analysis, the key code names taken over.**
   - `polo.proto` is the maintainers' definition of the pairing channel of service 7.1: the
     message names and structure of the Android Open Source Project's `polo.proto`
     (Apache-2.0), the payload as a `oneof`, comments on what the TV accepts. Its bytes are those
     of `androidtvremote2` 0.3.3.
   - The key code names (`keycodes.proto`) are taken over unchanged from `androidtvremote2` 0.3.3
     (Apache-2.0).
   - `remotemessage.proto` is the maintainers' full definition of the remote channel of Android
     TV Remote Service 7.1, from their analysis. Each direction has its own envelope: the client
     sends `ClientMessage` and reads `ServerMessage`. Names follow `androidtvremote2` where the
     meaning is the same, and the field numbers of the messages it knows are the same; `[?]`
     marks what is not confirmed. The NOTICE lists the origin of the files and what the parent's
     definition has wrong.
   - The Rust types are generated with `prost-build` 0.14 through `protox` and committed. `prost`
     0.14 is the protobuf crate of the SDK's model crate `uc_api`, so the tree has one protobuf
     stack.
5. **`androidtvremote2` is the reference,** next to the maintainers' analysis of remote service
   7.1. Its tests are ported to the crate in M2, next to the tests against the simulated TV.
   Where the analysis or a real TV shows otherwise, the crate follows them; the difference is
   listed in `PARENT.md` (ADR 0008), and a behaviour of a real TV with the device it was seen on.
6. **Bounds are stated in the crate:**
   - frames of at most 256 KiB (the largest real message is a voice chunk of about 20 KiB);
   - 10 seconds per pairing step and for connecting;
   - 16 seconds without traffic before a session counts as lost;
   - voice chunks of at most 20,480 bytes (200 bytes of raw audio by default);
   - a settle time after "remote start" before the session is ready, 100 ms by default and
     chosen by the caller: a Chromecast HD ignores a key sent at once and takes one sent 50 ms
     after; the driver takes the value from the TV's device profile.

   The crate returns typed errors that tell a rejected identity from a failed connection, and
   never logs a code, a secret or a key.

### Alternatives considered

- **Keep the spike's async session loop.** Rejected: protocol decisions and I/O in one loop are
  what made the Python driver hard to test. The core is small enough to separate now.
- **A crate of the community** (`chromiacast`, `tv-rs-androidtv`). Rejected in ADR 0002: no voice,
  no input method, `ring` hard-wired, unpublished or single-maintainer.
- **The protocol inside the driver crate.** Rejected: `atv-probe` needs it without the SDK, and
  its tests should not need the SDK either.
- **The community definition of `androidtvremote2`, changed where needed.** The first choice,
  replaced on 2026-12-18: its one envelope for both directions needs workarounds (field 31 is
  audio one way and "voice end" the other), and it misreads several of the TV's messages. The
  maintainers' analysis gives the whole definition of service 7.1.

## Consequences

**Positive**

- The protocol is tested in tables of messages and times, without TLS, a runtime or sleeps, and
  end to end against the simulated TV.
- `atv-probe` and the driver share one implementation, so what testers report about a TV holds
  for the driver.

**Negative / costs**

- M2 reworks the spike session into a core and a layer, and ports the reference tests. That is
  more work than keeping the spike.
- A reverse-engineered protocol: TVs may behave in ways neither `androidtvremote2` nor we know.
  `atv-probe` reports and the device checks find them.
- The definition of the remote channel is our own to maintain, with its unconfirmed parts marked
  `[?]`; a sync of the parent compares definitions instead of taking them over.
