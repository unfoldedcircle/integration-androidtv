# ADR 0010 — The SHIELD's remote service is an optional second connection in its own crate

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-19                                                                          |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0003, ADR 0005, ADR 0006; change `shield-protocol` (design D1, D2, D14); issue #59 |

## Context

The Android TV Remote protocol cannot list installed apps and opens an app only by a link; a
package identifier may open the Play Store page instead of the app. The driver therefore offers a
fixed list of well-known apps (#59).

An NVIDIA SHIELD runs a second remote service of its own, next to the Android TV Remote service:
TCP 8987 with TLS, its own mDNS name, its own pairing (the SHIELD issues the client's identity),
and its own messages. It lists the installed apps and launches an app by its package with a
result. It cannot replace the Android TV Remote protocol: it knows 33 keys, does not report the
power state, reports the foreground app only at the cost of the SHIELD's on-screen keyboard, and
carries voice audio over an unencrypted socket.

The service is not documented by its vendor. The openHAB `androidtv` binding talks to the service
with captured byte strings, and the maintainers have an analysis of it that is not published.

## Decision

1. **The SHIELD's service is used in addition to the Android TV Remote protocol, never instead
   of it.** The Android TV Remote connection stays the primary connection of every TV, a SHIELD
   included. The SHIELD's service is used only for what the other protocol lacks: the installed
   apps and launching an app by its package. It is optional. A
   SHIELD that is not paired for it, or whose service fails, works as it does today.
2. **Its client is a workspace crate of its own, `shield-remote`**, built as ADR 0005 describes
   for `androidtv-remote`: no dependency on the SDK or on the other protocol crate, the wire only,
   a core without I/O, a thin Tokio layer, stated bounds, typed errors, no secrets in the log,
   `aws-lc-rs` (ADR 0006). It never reconnects; the owner of the TV's connections does (ADR 0003).
3. **The message definitions are the project's own.** They are written by hand, hold only the
   messages the crate uses, use generic names and the project's own comments, and are licensed
   like the rest of the repository. The wire format is the one the openHAB binding exchanges
   with a SHIELD; the binding is referenced by its commit, and none of its code is copied.
4. **The identity the SHIELD issues is a secret**, stored and protected like the Android TV Remote
   identity, and specific to one client installation: a pairing under the same client identifier
   replaces the earlier one.

### Alternatives considered

- **Replace the Android TV Remote protocol on a SHIELD.** Rejected: fewer keys, no power state,
  the keyboard and voice drawbacks above.
- **Take over the openHAB binding's implementation.** Rejected: EPL-2.0 code, fixed byte strings
  and pattern matching, a fixed client identifier that makes installations replace each other's
  pairing.
- **Stay with the fixed app list.** Rejected by #59: users want their installed apps.

## Consequences

**Positive**

- A SHIELD gets its installed apps as sources, launched by package without the Play Store page.
- The service can be checked on devices with `atv-probe` before the driver depends on it.
- Other vendors' services can follow the same pattern: optional, next to the Android TV Remote
  connection, in a crate of their own.

**Negative / costs**

- A second pairing for SHIELD owners who want their apps, with a second code on the TV.
- A second connection per SHIELD for the driver to supervise.
- An undocumented service that the vendor may change. Firmware differences are found by the
  device checks and `atv-probe` reports; the driver falls back to the Android TV Remote protocol.
