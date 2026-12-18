# Proposal

## Why

The Android TV Remote protocol cannot list the apps installed on a TV, and it opens an app only by
a link: a package identifier becomes `market://launch?id=<package>`, which the TV's Play Store may
answer with the app's store page (protocol-crate design D9, device check 14.5). The driver
therefore offers a fixed list of well-known apps (#59). An NVIDIA SHIELD runs a second remote
service of its own next to the Android TV Remote service. That service lists the installed apps
with their names and starts an app by its package, with a result. This change builds the client
for that service and the test tools for it, so it can be checked on SHIELD devices before the
driver uses it.

## What Changes

- **A new workspace crate `shield-remote`**, the client of the SHIELD's remote service (TCP 8987,
  TLS), built like `androidtv-remote` (ADR 0005): a core without I/O and a thin Tokio layer
  (ADR 0010).
  - Session start: a greeting with the client's name and capabilities. The answer gives the access
    level, the SHIELD's name and the services it offers.
  - Pairing: the TV shows a six-digit code. The SHIELD itself creates the client's private key and
    certificate and returns both. Later connections present them and are authorised at once.
  - Host information before pairing: device name, address and a device identifier that stays the
    same until a factory reset.
  - Apps: the list of installed apps (package, name, category, TV app flag, banner address), app
    launch by package with its result, and reports of installed, updated and removed apps.
  - A keep-alive and the detection of a lost connection. Bounds on every message and every wait.
- **The crate's own message definitions,** written by hand with generic names: only the messages
  the crate uses. The wire format is the one the openHAB `androidtv` binding exchanges with a
  SHIELD (design D2).
- **A simulated SHIELD** in the test crate `fake-tv`, for end-to-end tests of the crate.
- **`atv-probe shield`**, commands to check a SHIELD before the driver uses the service:
  `discover`, `info`, `pair`, `apps`, `launch`, `watch`, `unpair`.

Not in this change: anything in the driver. The driver change `shield-apps` follows after the
device checks: it pairs the SHIELD in the setup, and for a SHIELD the installed apps replace the
static app list (maintainers' decision, 2026-12-19). Also not in this change: keys, text, voice,
volume and media through the SHIELD's service; the Android TV Remote protocol does those (design
D14).

## Capabilities

### New Capabilities

- `shield-protocol`: the client of the NVIDIA SHIELD's own remote service. Covers the connection,
  framing, session start, pairing, host information, the app list, app launch, app reports,
  liveness and what is never logged.

### Modified Capabilities

None. The Android TV Remote protocol and the driver's behaviour do not change.

## Impact

**Integration API.** None. The crate does not speak the Integration API and does not depend on
the SDK; no Integration API message or API version is involved.

**Stored data and upgrades.** Nothing the driver stores changes. `atv-probe` stores the client
identity the SHIELD issues, next to its Android TV Remote identity, in files only the owner can
read.

**New dependencies.** None. The crate uses only crates already in the workspace: `prost`,
`rustls` and `tokio-rustls` with `aws-lc-rs` (ADR 0006), `rustls-pki-types`, `sha2`, `thiserror`,
`tokio`, `tracing`; `proptest` for development.

**Code.**
- `crates/shield-remote`: new crate, its `proto/shield.proto` and `proto/NOTICE.md`.
- `crates/protogen`: a target for the new crate.
- `crates/fake-tv`: a simulated SHIELD.
- `crates/atv-probe`: the `shield` commands, README, version 0.8.0.
- `Cargo.toml`: the new workspace member.

**Systems.** None. Nothing is sent to the internet.

**Licences.** The definitions in the crate are the project's own, under MPL-2.0 (design D2). The
openHAB binding (EPL-2.0) is referenced as the source of the wire format; no code of it is copied.
