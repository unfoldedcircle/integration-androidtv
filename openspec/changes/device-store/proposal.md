# Proposal

## Why

The driver crate of M1 stores nothing. The connection task (M3a), the entities (M3c) and the
setup (M4) all need the configured TVs: the record of a TV with its options, its mark "needs
pairing" and the client identity it was paired with. An upgrade from the Python driver must
not cost a user a TV or a pairing (ADR 0002, gate G2). M3b is the stored TV and the way into
it: the SDK's device store, the record with the identity inside it (Q6, D-DC-1), the one-time
import of the Python driver's files (D-DC-3), and a damaged file that does not stop the driver
(D-DC-8). It comes first because M3a builds on its API and the upgrade fixtures are the first
part of gate G2 that can be tested.

## What Changes

- **The stored TV.** A record per TV in the SDK's device store, in a file of its own in the
  configuration directory: identifier, name, address, manufacturer, model, the mark "needs
  pairing", the options (Google Cast media information, Google Cast volume with the volume
  step, app names and icons from the internet, voice) and the client identity as PEM text.
  Because the identity is part of the record, the SDK's backup of the advanced setup carries
  the pairing.
- **A stable stored form.** Fixed member names, defaults for every member but the identifier,
  values the driver does not know kept when the TV is stored again. A backup of an earlier or a
  later version can be restored.
- **Atomic writes through the SDK.** The setup stores through the device store; the driver's
  own changes (a new address, the mark "needs pairing", manufacturer and model completed from
  the TV) are changed in place on the stored TV. A changed value is stored at once; an
  unchanged one writes nothing.
- **The one-time import of the Python driver's configuration.** When the driver has never
  stored a configuration of its own and finds `config.json`, it imports the TVs of every
  historic form with their identities (`androidtv_<id>_remote_*.pem`, or the files of the
  first single-device versions), independent of the driver identifier. The import only reads
  the Python files. They are deleted as the Python driver did: a TV's PEM files when the user
  removes it, `config.json` and the rest when the user resets or removes the last TV.
- **A damaged configuration.** The driver's own file that cannot be read is kept under another
  name, the driver starts without TVs and logs the reason. A damaged `config.json` is not
  imported and not changed.
- **The API M3a, M3c and M4 build on**: the record, the changes of the store, the identity
  loaded for a connection, and the in-place updates of address, mark and device information
  (design D9).
- **Upgrade fixtures**: an invented Python configuration directory for each historic form,
  with identities generated for the tests.

Not in M3b: the connection task and its use of the mark (M3a), the entities (M3c), the setup
pages, the backup and restore pages and their texts (M4).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `device-configuration`:
  - RENAMED and MODIFIED "The files of the Python driver are left unchanged" to "… are kept
    until the user removes the TVs": deleted as the Python driver did, the files of a removed
    TV, and all of them on a reset or when the last TV is removed (decided 2026-12-17).
  - MODIFIED "The configuration of the Python driver is imported once": the import runs only
    while the driver has never stored a configuration of its own; an emptied list and a
    configuration kept apart after damage do not import again.
  - ADDED: a Python TV without a usable identity is imported as needing pairing, and the
    identity of the single-device versions goes to one TV at most.
  - ADDED: an entry of the Python device list that cannot be used is left out, a member of the
    wrong type takes its default.
  - ADDED: a backup of an earlier or a later version of the driver can be restored, and values
    the running version does not know are kept.

## Impact

**Integration API.** No message is added or changed; the driver still speaks API 0.20.1
through the SDK. The record's stored form becomes the text of the backup and restore pages
(field `uc.config` of the page a `driver_setup_change` event asks for, and of the answer in
`set_driver_user_data`), which M4 offers. Until M4 the driver has no setup, so there is no backup.

**Stored data and upgrades.** This is the change that defines what an installation stores.

- A pre-release under `androidtv_rs` has its own configuration directory: no `config.json`
  there, nothing imported; it stores its own file from M4 on.
- An installation under the real identifier (the release candidate of gate G2, Q15) imports
  `config.json` and the PEM files on its first start. Entity identifiers stay: the TV
  identifier is taken over unchanged, and the entities are derived from it as before (M3c).
  Pairings stay: the PEM text is taken over as it was written, PKCS#1 included.
- The Python files stay as they were, so a downgrade finds the TVs as they were at the upgrade.
  An upgrade after a downgrade keeps the Rust driver's own file: what was changed in the
  Python driver meanwhile is not imported again.
- The new file holds private keys. The SDK writes it readable by the driver's user only. The
  backup text holds them too: M4 says so on the backup page and in the docs (D-DC-1, Q6).

**New dependencies.** None new to the tree. The driver crate takes, from the workspace:
`serde` with `derive` (MIT OR Apache-2.0), `serde_json` (MIT OR Apache-2.0, today a
dev-dependency), `time` (MIT OR Apache-2.0), `androidtv-remote` (this workspace, MPL-2.0) to
check the imported identities, and the `testing` feature of `ucr-integration` for its tests.

**Code.** `crates/intg-androidtv`: a new module for the store and the import, the start of the
store in `main`, fixtures and tests. No change to the protocol crate or the SDK pin.
