# Proposal

## Why

The protocol crate `androidtv-remote` from spike S1 pairs, connects, sends keys and app links
against a simulated TV, but it was built to answer the spike's questions, not to the specs and
ADRs accepted since. ADR 0005 requires a protocol core without I/O, the living
`androidtv-remote-protocol` spec requires behaviour the spike lacks (the voice transport, a
mistyped code that keeps the pairing open, undecodable messages that are ignored), and ADR 0008
requires the crate to record and follow its parent `androidtvremote2`. M3 (driver core), M4
(setup) and M5 (voice) build on this crate, so it has to meet its contract first.

## What Changes

- **A protocol core without I/O (ADR 0005).** Pairing and the remote session become state
  machines: a received message, a request of the caller or the current time go in; the messages
  to send, reports, results and the end of the connection come out. A thin Tokio layer owns the
  TLS stream and the timers and only executes. The spike's session loop is replaced.
- **The gaps to the `androidtv-remote-protocol` spec are closed:**
  - the voice transport: a session opened by the search key, audio in pieces of at most
    20,480 bytes with the last one filled to 8,192, the session ended by "voice end";
  - a remote message whose content cannot be decoded is ignored instead of ending the
    connection;
  - a mistyped pairing code is reported without ending the pairing;
  - a TLS alert before "remote start" is a rejected identity; afterwards the connection is lost,
    not rejected (any error alert counts, a clean close does not; design D8, decided with the
    maintainers);
  - nothing secret and no audio in the log, at any level, checked by a test.
- **Typed results for the owner of the connection (ADR 0003):** every way a connection ends is
  classified as a rejected identity, a failed connection, a lost connection or a protocol error,
  so M3 decides without matching on error texts.
- **The bounds of ADR 0005 are enforced and tested:** frames of at most 256 KiB, 10 seconds for
  connecting and per pairing step, 16 seconds of silence, voice pieces of at most 20,480 bytes.
  New: a write the TV does not take within 10 seconds ends the connection.
- **The parent is recorded and followed (ADR 0008):**
  - a parent manifest for `androidtvremote2` 0.3.3 (Apache-2.0): what was taken over, the
    ported and the not ported tests, the deliberate differences with the disposition that
    decided each;
  - the parent's tests that check the wire or a shared decision are ported and name their
    origin;
  - a CI check that fails its weekly and manual runs when PyPI has a newer release than the
    synced one, and only warns on pull requests (design D13);
  - a tracked agent skill for syncing with a new parent release.
- **`atv-probe`** moves to the new API, reports the TLS alert of a rejected identity, and gains a
  voice command so the voice transport can be checked on a device before M5.
- **Wire behaviour of app links (design D9, decided: keep).** The Python
  driver sends a package identifier as `market://launch?id=<identifier>` through
  `androidtvremote2`; the living spec says the identifier is sent unchanged. The spike does what
  the Python driver does. The spec delta states that behaviour.

Not in M2: reconnecting, discovery, Google Cast, entities, setup (ADR 0003, 0004, 0005); text
input (D-RP-6); the TLS gap of older TVs (D-RP-1 stays open until `atv-probe` reports arrive).
M1 owns workspace dependencies, lints, `cargo deny`, CI and packaging; M2 adds only what is
specific to this crate.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `androidtv-remote-protocol`: MODIFIED "Apps are opened by a link": a link with a scheme is
  sent unchanged, an identifier without a scheme is sent as a market link, as the Python driver
  does today. MODIFIED "A TV that rejects the identity is told apart": an error alert counts, a
  clean close (`close_notify`) does not. Everything else in this change brings the crate up to
  requirements that already exist.

## Impact

**Integration API.** None. The crate does not speak the Integration API and does not depend on
the SDK (ADR 0005); no Integration API message or API version is involved.

**Stored data and upgrades.** None changed. The crate keeps loading identities in PKCS#1 PEM (as
the Python driver stored them) and PKCS#8 PEM, and the pairing exchange and secret are
unchanged, so an existing pairing stays valid. The crate writes no files; storing identities is
the driver's (M3, M4). Entity identifiers are not affected: the device identifier still comes
from the MAC address in the TV's certificate.

**New dependencies** (development only, none in the archive):

| Crate | Licence | Why |
|---|---|---|
| `proptest` (dev) | MIT OR Apache-2.0 | Property tests of the parsers of what a TV sends: framing, the pairing and the session core (plan §5) |
| `tracing-subscriber` (dev) | MIT | Captures the log in the test that no secret and no audio is logged; already in the workspace through `atv-probe` |

Removed from the protocol crate: `tokio-util` (MIT), once framing is a plain decoder.

**Code.**
- `crates/androidtv-remote`: a core module for pairing, session and voice; a Tokio layer;
  framing without `tokio-util`; typed errors; ported tests; a parent manifest file.
- `crates/atv-probe`: the new API, the alert in its report, a voice command.
- `tools/` and `.github/workflows/`: the parent version check.
- A tracked agent skill for the parent sync (location decided in design D12).

**Systems.** CI reads the PyPI JSON API for the parent version check.
