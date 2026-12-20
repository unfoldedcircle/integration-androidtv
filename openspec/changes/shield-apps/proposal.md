# Proposal

## Why

The driver offers every TV the same fixed list of well-known apps (#59). A selected app opens by a
link, and a package identifier becomes a Play Store link that may show the store page instead of
the app. An NVIDIA SHIELD can do better: its own remote service lists the installed apps with
their names and banner images and starts an app by its package, with a result. The client for
that service, `shield-remote`, is built and its device checks passed (change `shield-protocol`,
#271, #272). This change puts it to use in the driver: for a SHIELD, the installed apps replace
the static list.

## What Changes

- **Setup.** After the Android TV pairing, a TV that reports the manufacturer NVIDIA and whose
  SHIELD service answers is paired for its installed apps as well: a second, six-digit code on
  the TV. This is the default; the advanced setup can leave it out. A failure of this second
  pairing never costs the user the TV: the setup offers to continue without the installed apps.
  Configured SHIELDs get it through a new menu action, "Pair the apps of a SHIELD", offered to
  every user while a SHIELD is configured and listing only SHIELDs, which also pairs again a SHIELD that has forgotten the
  pairing. The settings page of a paired SHIELD can
  turn the installed apps off again (the pairing is forgotten and removed from the SHIELD).
- **The source list of a SHIELD** is the SHIELD's enabled apps that have a TV launcher entry,
  sorted by name, each name once. It is read in the setup, at every connection of the SHIELD's
  service, and changed by the SHIELD's own reports of installed, updated and removed apps while
  connected, with a quiet time so that an update does not make the list flicker. The last list is
  kept in the data directory, so the source list is right at the start before the SHIELD answers.
- **Launch** of a SHIELD app goes by its package through the SHIELD's service and is answered
  with the SHIELD's result. While that service is not connected, the app opens by the link of
  the built-in app table where it has one that is not a store link; otherwise by its Play Store
  link, which may show the app's store page first. An advanced option per SHIELD, on by default,
  turns that last step off; the command is then answered "service unavailable".
- **The SHIELD's connection** is a third part of the TV's connection machine next to the Android
  TV Remote connection and Google Cast: open while the remote connection is up (a Remote uses
  the TV), closed with it, retried with the SDK's policy, never a reason for the entities to be
  unavailable. A SHIELD that no longer knows the pairing is marked on the device page and not
  retried.
- **Banners** of the apps are downloaded once, kept by the SDK's artwork store as images it does
  not evict (unfoldedcircle/integration-rust-sdk#193), and shown as the image of the app in the
  foreground, before the store icon of `app-metadata`. They need no internet and no option. This
  part waits for #193 and is the last pull request; until then a SHIELD app shows the
  `app-metadata` picture chain.
- **The foreground app's name** comes from the SHIELD's list first, so that `source` matches the
  source list.
- New texts for the setup in all 15 languages of the driver.

Not in this change: anything else through the SHIELD's service (keys, text, voice, volume, power;
ADR 0010, `shield-protocol` D14); a user-editable app list (#50); a list of installed apps for
other TVs, which the Android TV Remote protocol cannot read.

## Capabilities

### New Capabilities

- `shield-apps`: the installed apps of an NVIDIA SHIELD in the driver: which apps form its source
  list and under which names, how the list is kept up to date and kept across restarts, how an
  app is started and what the answer says, and the banners as the image of an app.

### Modified Capabilities

- `app-launching`: MODIFIED "The entity offers a list of apps as sources", "A selected source is
  resolved in a fixed order", "The result of a selection tells whether it was sent", "The
  foreground app is named in a fixed order" (each gains the SHIELD's list as its first step or
  its exception).
- `app-metadata`: MODIFIED "The icon of the app is shown while there is no artwork" (a SHIELD's
  banner comes before the icon).
- `driver-setup`: MODIFIED "Options are off unless the user enables them" (the Play Store option
  of a SHIELD is on); ADDED the SHIELD's pairing in the setup, leaving it out in the advanced
  setup, continuing without it after a failure, the menu action, turning it off, the option for
  the Play Store, the mark.
- `device-pairing`: ADDED the SHIELD's code, a new code after a wrong or expired one, the client
  identifier of a SHIELD pairing.
- `connection-lifecycle`: ADDED the SHIELD's connection while the remote connection is up, never
  a reason for unavailable entities, retried, stopped when the SHIELD forgot the pairing.
- `device-configuration`: ADDED what is stored for a SHIELD's pairing, the Play Store option, and
  that removing a TV or turning the apps off removes the pairing from the SHIELD and the kept
  apps.

## Impact

**Integration API.** Through the SDK (`ucr-integration` at `a27ce7a`; Integration API 0.20.1,
model `uc_api` 0.24.0): `entity_change` and `get_entity_states` with `source_list`, `source`,
`media_title` and `media_image_url` of the media player; `entity_command` `select_source` with
the results "ok", "not found", "timeout" and "service unavailable"; `setup_driver`,
`set_driver_user_data` and `driver_setup_change` for the new setup pages, the menu action and the
settings field; the SDK's `/artwork/…` on the driver's port for the banners. No new message.

**Stored data and upgrades.** Entity identifiers and the Android TV pairing do not change.
`devices.json` gains, for a SHIELD paired for its apps, an optional member `shield` with the
identity the SHIELD issued (a secret, like the Android TV identity), its client identifier, the
SHIELD's certificate fingerprint at the pairing, and the mark "needs pairing". The options gain
`store_fallback`, read as on when absent. A record
without it is a TV without the SHIELD's apps, as every TV is after the upgrade; an older driver
keeps the member as an unknown one (device-store D3), so a downgrade and an upgrade keep the
pairing. The member is part of a backup. New files in the data directory, not in a backup and
deletable at any time: `shield/<tv id>/apps.json`; the banners in the SDK's artwork directory
(after #193). Existing
SHIELDs keep the static list until the user pairs their apps with the new menu action.

**New dependencies.** None. `shield-remote` is a workspace crate; the banners are downloaded with
the SDK's `ArtworkStore::fetch` (feature `artwork-download`, enabled since `app-metadata`). The
last pull request moves the SDK pin to a revision with unfoldedcircle/integration-rust-sdk#193.

**Code.**
- `crates/intg-androidtv/src/device/`: the SHIELD part of the machine, the network seam, the task.
- `crates/intg-androidtv/src/shield/` (new): the app list (pure), the keeper of the list and the
  banners, the setup conversation.
- `crates/intg-androidtv/src/entities/`: the source list, `select_source`, the name and the image.
- `crates/intg-androidtv/src/setup/`, `src/store/`, `locales/*.json`.
- `crates/fake-tv`: the simulated SHIELD learns banners, a configurable launch result per package
  and the reports the driver tests need.
- `CHANGELOG.md`, `docs/specs/rust-migration/PLAN.md`, the driver's README.

**Systems.** Only the SHIELD in the local network: TCP 8987 (TLS) and the plain HTTP server of
the banners at the SHIELD's address. Nothing is sent to the internet.

**Dependencies between changes.** Needs the merged `shield-protocol` (crate and probe),
`device-connection`, `device-store`, `media-player`, `setup-flow`, `app-metadata` and
`cast-media-info`, all implemented on `rust`. Device check 8.6 of `shield-protocol` (two
clients) is open; it does not block this plan, and this change's device checks repeat it with
the driver and the probe as the two clients.
