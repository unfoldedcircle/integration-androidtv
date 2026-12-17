# Proposal

## Why

The Rust driver has stored TVs (M3b) and connects to them (M3a), but no setup: nobody can add,
pair, configure, back up or remove a TV with it. M4 builds the setup on the SDK's standard device
setup flow (decision Q5), fixes the defects the baseline recorded against the Python setup (a
first setup that deletes every pairing, a search that ends in an error, texts written into the code
in a fixed set of languages, #9), and resolves the last open disposition the driver can resolve, D-DS-15: a TV that
needs pairing is marked where the user chooses a TV. The SDK now offers all of it (`attention`,
`check_restore`, the backup note, the catalogs of its ADR 0009), and the store prepared the
reasons and the check of a backup (change `sdk-update`).

## What Changes

- **The setup is the SDK's standard flow** with the driver's part: the search, the pairing as a
  conversation, one settings page, an own menu action "pair again", the mark of a TV that needs
  the user, and the check of a backup before a restore. The pages, their ids and their order are
  the SDK's; the driver adds no page of its own beyond the pairing conversation (design D1).
  The screens and field ids of the setup change (D-DS-1); nothing stored changes.
- **Search.** `_androidtvremote2._tcp` for 10 seconds; every TV found is identified by the
  certificate it presents on the pairing port, so a configured TV is recognised by its
  identifier, not by name or address (D-DS-3, #109). A search that finds nothing says how to make
  a TV findable and searches again (D-DS-13).
- **Address entry only in the advanced setup** (D-DS-11). An address at which no TV answers shows
  the address page again with a message instead of ending the setup.
- **Pairing** with the code the TV shows: a mistyped code is asked again while the TV keeps
  showing it (D-DP-3), a code the TV refuses ends the setup with "authorization error", the
  identity belongs to the pairing in progress and is stored with the TV (D-DP-1), and a TV whose
  device information cannot be read right after pairing is stored nonetheless (D-DP-7).
- **The preview pairs under a client name of its own** (Q14): the host name followed by
  ` (Rust preview)`, so a TV keeps the pairing of the Python driver; M8 reverts it.
- **Pair again** is an own action for a configured TV; it keeps the identifier, the entities and
  the options, finds the TV at a new address, and preselects a TV that needs pairing (D-DS-14).
- **The mark of a TV that needs the user** (D-DS-15): `! <name> (<identifier>): <reason>` on the
  page where a TV is chosen, with the reason "pair again" or "not paired".
- **A first setup and a reset replace the configured TVs only when the new TV is paired** (D-DS-2,
  D-DP-5): nothing is deleted before.
- **Options** only in the advanced setup, still marked as preview (D-DS-12): Google Cast media
  information, Google Cast volume with its volume step, app names and icons from the internet,
  voice, and the long-press duration of M3d; the options of M3c if it adds any.
- **Backup and restore** in the advanced setup (new): the configured TVs with their pairings as
  text, with the SDK's warning that it holds pairing keys (Q6); a restore replaces the TVs, and a
  backup whose pairing does not load is refused with the TV named and nothing changed.
- **The log level** in the advanced setup, as `driver-runtime` already requires.
- **Texts in every language of the Remote** (D-DS-6, #9): one catalog per language the SDK
  offers (15 at `3dea021`), each with every text, in ICU MessageFormat, built into the driver;
  a CI test fails the build when the SDK has a language without a catalog or a catalog lacks a
  key. The texts of `driver.json` (the introduction with the checkbox of the advanced setup, the
  description) come from the same catalogs (open decision, design D10).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `driver-setup`: the advanced setup also offers backup, restore and the log level; the actions of
  a reconfiguration include them; ADDED: backup, restore, a refused backup, the mark of a TV that
  needs the user (D-DS-15), pairing again finds a TV at a new address.
- `device-discovery`: a TV at an entered address that does not answer shows the address page
  again; ADDED: a found TV is identified by its certificate before it is offered.
- `device-pairing`: ADDED: the preview pairs under a client name of its own (Q14).
- `driver-runtime`: every text of the driver in every language the SDK's standard setup offers;
  English only for a language added after a release, until the next one (closes "for which the
  driver has a translation").
- `driver-setup` (also): the language requirement of the setup, likewise.

## Impact

- **Code.** A new module `crates/intg-androidtv/src/setup/` (the `DeviceSetup` of the driver, the
  search, the pairing conversation, the settings page, the client name, the texts); the catalogs
  in `crates/intg-androidtv/locales/`; `build.rs` (the catalogs into the binary); `main.rs` (the
  flow, the log level); `driver.json` (the introduction with `uc.expert`, its texts from the
  catalog); `crates/fake-tv` (a simulated TV that pairs). M3a's device module and M3b's store are
  used through their existing seams (`TvStore::devices`, `Tv::merge`, `Tv::attention`,
  `check_backup`, `TvNetwork`); M3a's device task is not changed.
- **Integration API.** `setup_driver`, `set_driver_user_data`, `driver_setup_change` (pages,
  confirmations, `OK`, `ERROR` with `NOT_FOUND`, `CONNECTION_REFUSED`, `AUTHORIZATION_ERROR`,
  `TIMEOUT`, `INVALID_INPUT`, `ALREADY_CONFIGURED`, `OTHER`) and `get_driver_metadata`, Integration
  API 0.20.1 through the SDK (`uc_api` `v0.24.0`); `min_core_api` stays `0.20.0`.
- **SDK.** Planned against integration-rust-sdk `3dea021` (the pin the open build change moves
  to); M4 uses nothing newer than `54b7799` and does not move the pin.
- **Dependencies.** None new. The host name is read from the kernel (`/proc/sys/kernel/hostname`),
  the formatter of the catalogs is the SDK's (`formatjs_icu_messageformat`, already in the build).
- **Existing installations.** Nothing stored changes: the record of a TV, its identity and its
  entity identifiers are read and written as M3b defines. A TV imported from the Python driver
  without a usable identity is now marked "not paired" in the setup and can be paired again
  there. The preview's pairings are its own (Q14); at the cutover (M8) the client name reverts,
  so the identities imported from the Python driver stay valid.
- **Docs.** `docs/settings.md` (the options and the advanced setup), `CHANGELOG.md`, the migration
  plan's progress.
