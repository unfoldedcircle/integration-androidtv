# Proposal

## Why

The driver is being rewritten in Rust ([ADR 0002](../../../docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md)).
What the driver does today is only described by its Python code, by the libraries it uses and by
five years of issues and pull requests. A rewrite built from that loses behaviour users rely on
and cannot show where it differs on purpose.

This change writes the behaviour of the Python driver 0.10.1 down as living specs, so the Rust
driver is built and checked against them.

## What Changes

- No code changes. This change adds specs only.
- The behaviour of the released Python driver becomes the baseline of `openspec/specs/`.
- Behaviour that comes from the libraries (`androidtvremote2`, `pychromecast`,
  `google_play_scraper`) is specified as far as a user, a Remote or a TV can observe it, because
  the Rust driver has to provide it itself.
- Known defects are **not** written as requirements. Each is listed in
  [dispositions.md](dispositions.md) with a decision: keep, fix in the migration, defer or drop.
  Where a defect is fixed in the migration, the baseline states the intended behaviour and the
  disposition names the Python behaviour that differs.
- Each requirement names its evidence in [traceability.md](traceability.md).

The change is written and reviewed in batches, one pull request per batch. Batch 1 is
`command-mapping`, to agree on the form.

## Capabilities

### New Capabilities

- `command-mapping`: device profiles, how an entity command becomes key presses on the TV, key
  press actions, and the result reported to the Remote.
- `device-discovery`: finding Android TVs on the network, entering an address by hand, and
  finding a known TV again after its address changed.
- `device-pairing`: the client identity, pairing with a PIN, and detecting and recovering from a
  pairing the TV no longer accepts.
- `driver-setup`: the setup and reconfiguration flows, the options of a device, and the errors
  shown to the user.
- `device-configuration`: what is stored for a device, and the stored formats of earlier
  versions that must still be read.
- `connection-lifecycle`: connecting, reconnecting, standby and wake of the Remote, and how
  availability is reported.
- `media-player-entity`: identity, features, attributes and states of the media-player entity.
- `app-launching`: the source list, launching apps by name, identifier or link, and reporting
  the app in the foreground.
- `power-and-volume`: switching on and off with a toggle-only protocol, volume by key presses,
  optional volume by Google Cast, and the volume step.
- `cast-media-info`: optional now-playing information, artwork and seeking with Google Cast.
- `app-metadata`: optional lookup of an app's name and icon, its cache, and behaviour without
  internet access.
- `voice-assistant`: the voice-assistant entity, a voice session, the audio format and error
  reporting.
- `driver-runtime`: environment variables, logging and the driver metadata.
- `packaging-release`: the installation archive, versioning and driver identifiers.
- `androidtv-remote-protocol`: the Android TV Remote Service v2 client: framing, the TLS
  identity, pairing, the session with keep-alive, feature negotiation, and voice transport.

### Modified Capabilities

None. There are no living specs yet.

## Impact

- `openspec/specs/` gets its first fifteen capabilities when this change is archived.
- No effect on the released driver, on stored data or on the Integration API messages used
  (Integration API 0.20.x, as today).
- No new dependencies.
- The migration changes (M1 to M8 of the [plan](../../../docs/specs/rust-migration/PLAN.md)) are
  written as deltas against these specs.
- `docs/specs/001-connection-lifecycle-state-machine.md` is the main source of
  `connection-lifecycle`; it stays unchanged as history.
