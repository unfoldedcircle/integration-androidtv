# Design

## Context

See proposal.md for why. Constraints:
- ADR 0002: one task per TV, channels and `watch` snapshots, no shared state behind locks; when
  the SDK does not fit, ask, do not work around it.
- ADR 0003: one state machine without I/O owns every connection of a TV; protocol clients never
  reconnect.
- ADR 0009: the device task sequences the commands of a TV; a launch is one of them.
- ADR 0010: the SHIELD's service is used next to the Android TV Remote protocol, never instead of
  it, only for the installed apps and the launch by package; optional; its identity is a secret
  specific to one client installation.
- Living specs `app-launching`, `app-metadata`, `connection-lifecycle`, `device-pairing`,
  `driver-setup`, `device-configuration`; the change `shield-protocol` (design D5 identity and
  client identifier, D6 apps and banners, D8 liveness, D9 error kinds, Bounds).

### Decisions of the maintainers (2026-12-19)

| # | Decision | Where |
|---|---|---|
| 1 | **Setup:** pairing with the SHIELD's service is required by default for a SHIELD, with an advanced option to turn it off. Existing, configured SHIELDs are offered it through reconfiguration. | D7, D8 |
| 2 | **Source list:** the SHIELD's enabled apps that have a TV launcher entry replace the static list for that SHIELD. The list need not be monitored constantly; reading it in the setup is probably good, the question is at which further events. | D3, D4, analysis A |
| 3 | **Launch:** by package through the SHIELD's service; the existing link launch as the fallback while the SHIELD's connection is down. | D5 |
| 4 | **Banners:** used as the app image, where `app-metadata` D8 shows the store icon today; verify whether the SDK's artwork cache can hold them or the driver keeps them itself. | D6, analysis B |

### Decisions of the maintainers on #274 (2026-12-19)

| # | Decision | Where |
|---|---|---|
| 5 | **Update strategy (c) of analysis A is decided:** the list is read at each connection of the SHIELD's service, then the SHIELD's reports apply; no timer. | D4 |
| 6 | **The Play Store link is the final fallback of a launch:** by package through the SHIELD; while its connection is down, the built-in table's link where the app has one; otherwise `market://launch?id=<package>`. An advanced option per TV, on by default, turns the last step off; the command is then answered with an error. | D5, D8 |
| 7 | **The SDK manages the banners:** the maintainers filed unfoldedcircle/integration-rust-sdk#193, "ArtworkStore: keep images a driver cannot download again" (`keep(source)`: always replaces, excluded from eviction, its own configurable limit, survives restarts; `remove(key)` for one key). The driver keeps no banner files. | D6, analysis B |
| 8 | **The menu action "Pair the apps of a SHIELD"** is offered to every user, not only in the advanced setup, but only while at least one configured TV is a SHIELD. | D8 |

The facts about the SHIELD come from the change `shield-protocol`, its device checks (tasks group
8 there: a SHIELD TV 2019, P3430, Android 11, SHIELD software 9.2.2) and the sources it cites: the
openHAB `androidtv` binding at `c4b5f93e` and the maintainers' analysis of the SHIELD remote
service (2026-12-18).

### Current State Analysis

Measured against `rust` at `8b3ddd5` (#272) and the SDK at `a27ce7a` (the pin, `Cargo.toml:53`).
The Python driver (`main` at `7a498bb`) has nothing for the SHIELD's service: no Python code is
replaced. Its static app table is the one `apps.json` carries today.

**The client.** `crates/shield-remote`: `Client::connect(host, port, Options)`
(`src/client.rs:291`), `request_code`/`send_code` (`:404`, `:413`), `apps` (`:452`), `launch`
(`:473`), `unpair` (`:482`), `events` (`:374`, `Event::AppAdded/AppUpdated/AppRemoved`,
`src/core/model.rs:332-346`), `closed` (`:490`) with `Error::kind()` (`src/error.rs:139-156`:
`ConnectionFailed`, `NotPaired`, `Lost`, `Protocol`, `RefusedLocally`, `NoAnswer`,
`PairingFailed`). `App { package, name, category, banner_url, enabled, tv_app }`
(`src/core/model.rs:264-279`); `Identity` with PEM (`src/identity.rs`), `new_client_id`. Bounds
(`src/core/session.rs:31-43`): connect 10 s, answer 10 s, round trip every 5 s, idle 16 s, 1000
apps. The probe pairs with up to three codes (`crates/atv-probe/src/shield.rs:33`, `:520-575`) and
downloads banners four at a time, 10 s and 5 MiB each, without redirects
(`crates/atv-probe/src/banners.rs:22-26`).

**The driver.**

| Area | Where | Today |
|---|---|---|
| The machine | `src/device/machine.rs:569-597` `Machine`; `:88-109` `Target`; `:141-153` `Route`; `:400` `Effect` | The remote connection and Google Cast as a second part: `CastState` (`:518-536`), `start_cast`/`open_cast`/`stop_cast` (`:1416-1464`), the SDK's retry policy (`:1500-1517`), generations (`:52`, `:725`) |
| The task | `src/device/task.rs:961-971` (`OpenCast`), `:66-69` (`CAST_COMMAND_LIMIT` 5 s) | Executes the machine's effects; Cast commands answered within 5 s, below the SDK's 10 s |
| The network seam | `src/device/network.rs:99-131` | Remote connect, identify, search, the Cast connector |
| Registry | `src/device/registry.rs:179` `updated`, `:196-217` `removed` (task ended, device removed, `hooks.removed(…, tv)`) | The removed record is at hand after the task ended |
| App table | `src/apps.rs:210` `source_list`, `:218-236` `select`, `:241-258` `name`/`table_name` | One table for every TV; inputs never in the list |
| Entity | `src/entities/media_player.rs:120` (`select_source`), `:266-279` `artwork_source`, `:289-353` the updater; `src/entities/present.rs:50-75` `present`; `src/entities/state.rs:127`, `:347` the source list in the state | Source list fixed per driver; picture order media image → store icon → Android TV image |
| Store | `src/store/record.rs:172-186` `Tv`, `:347-360` `changed`, `:374-420` `merge`; `src/store/checks.rs:14-30` `Attention`, `:105` `check_backup` | No SHIELD member; unknown members are written back unchanged |
| Setup | `src/setup/mod.rs:130-150` (`attention`, `menu_actions`, `action`), `src/setup/pairing.rs` (`pair`, `pair_again`), `src/setup/settings.rs` | One own action, `pair_again` |
| Artwork | `src/main.rs:22` `ARTWORK_CACHE_MB` = 16, `:64` | The SDK's cache, 16 MB |
| Texts | `crates/intg-androidtv/locales/*.json`, 15 languages | — |

**The SDK** (`crates/ucr-integration/` at `a27ce7a`): analysis B. Setup: `SetupUi::ask`,
`ask_again`, `confirm`, `wait_for`, `expert` (`src/setup/devices/ui.rs:131-191`); a declined
confirmation ends the setup (`:152-162`); `MenuAction::for_device` (`:332`); `attention`
preselects the first marked device (`src/setup/devices/mod.rs:280-292`). `CommandError` has
`NotFound`, `Timeout`, `ServiceUnavailable` (`src/entity/mod.rs:242-266`).

## Goals / Non-Goals

**Goals:**
- The installed apps of a paired SHIELD as its source list, right from the driver's start, up to
  date without a timer, launched with the SHIELD's answer.
- No SHIELD failure ever costs the user the remote control, the TV's setup or an activity's
  button.

**Non-Goals:**
- Anything else through the SHIELD's service (ADR 0010; `shield-protocol` D14).
- The media service of the SHIELD (bit 32): not offered by current firmware (device check 8.1).
- A list of installed apps for other TVs; a user-edited list (#50).
- Pinning the SHIELD's certificate (D9).

## Decisions

### D1 Modules

| Module | What | Pure |
|---|---|---|
| `src/device/machine.rs` | the SHIELD part of the machine (D2) | yes |
| `src/device/network.rs`, `task.rs` | the SHIELD connector on the seam; the task executes its effects and forwards the list and the reports to the keeper (D2, D4) | — |
| `src/shield/list.rs` (new) | which apps, names, order, lookup by name or package, the fallback link, the quiet time of reports (D3, D5) | yes |
| `src/shield/keeper.rs` (new) | per TV: the kept list and its file, the banner downloads into the SDK's kept images, the published `watch<Arc<ShieldApps>>` (D4, D6) | — |
| `src/shield/setup.rs` (new) | the conversation of the SHIELD pairing, used by `pair` and the new action (D7, D8) | — |
| `src/entities/…` | source list, `select_source`, name and picture from the keeper's snapshot (D5, D6) | `present` stays pure |
| `src/store/record.rs`, `checks.rs` | the member `shield`, `merge`, `changed`, the mark, the backup check (D9) | yes |
| `src/device/registry.rs` | unpair, the kept list and the TV's artwork scope removed after a removal or when the apps are turned off (D10) | — |

The import test of the machine (`tests/machine_has_no_io.rs`) is extended to `shield/list.rs`.

### D2 The SHIELD's connection is a third part of the TV's machine (analysis C)

A part like Google Cast (device-connection D8), with its own states and failure count, the same
generations, the SDK's retry policy and the same 10 s attempt limit:

| State | Means |
|---|---|
| `Off` | not wanted: no SHIELD identity, the remote connection is not up, or nobody uses the TV |
| `Connecting { generation, started }` | an attempt runs (TCP, TLS, greeting) |
| `Connected { generation, since }` | ready; the task reads the list |
| `Waiting { until }` | the delay after a failure |
| `Stopped` | the SHIELD answered "not paired": no attempt until a new SHIELD identity |

- **Wanted** while the target has a SHIELD identity without the mark, the remote connection is
  `Connected` and the TV is used. Unlike Google Cast, the SHIELD part does not sleep while the TV
  reports that it is off: a launch wakes the SHIELD (`shield-protocol` device check 8.5), and the
  SHIELD answers in standby.
- **Events:** `ShieldConnected { generation }`, `ShieldEnded { generation, end }` with `end` from
  `Error::kind()`: `NotPaired` → `Stopped` and `Store(ShieldNeedsPairing(true))`; `Lost` of a
  connection up ≥ 30 s → at once; anything else → the delay (D4 of device-connection).
  `Configured` with another SHIELD identity fingerprint → `failed = 0`, out of `Stopped`, and a
  running connection is replaced.
- **Effects:** `OpenShield { generation, address }` (the address of the remote connection),
  `Stop { generation }`, `Store(ShieldNeedsPairing(bool))`, `Execute` for the routes of D5,
  `Notice` for the log. Never a `Link`: the SHIELD never changes what the SDK is told
  (`connection-lifecycle` "The SHIELD's service never makes entities unavailable").
- **Late events.** Each attempt has a new generation; an event of another generation is dropped
  without an effect, as for Google Cast. The task holds at most one SHIELD client and drops it at
  `Stop`, so its reports end with it.
- **What the entity shows** when only the remote connection is up: everything as usual, the
  source list the keeper published last (D4), launches by the fallback (D5). The SHIELD's
  connection is never up without the remote connection.

*Alternatives.*
- **A small supervisor of its own per SHIELD**, outside the machine. Rejected: ADR 0003 puts every
  connection of a TV in one machine, which also gives the rules "only while the remote connection
  is up" and "one generation counter" for free and testable without I/O.
- **Connect per launch** (analysis A, option e): rejected there.

### D3 The source list of a SHIELD

`shield::list::ShieldApps::from(apps)`, pure:
- Keeps the apps with `enabled` and `tv_app`; the crate has removed duplicates of a package and
  cut at 1000 (`shield-protocol` D6).
- Name: the SHIELD's, trimmed, control characters removed, cut at 100 characters; an empty name
  becomes the package.
- Order: by the name in lower case, then by the package. Names that are equal in lower case: the
  first package keeps the name, each other one gets ` (<package>)` (`shield-apps` "Each name …
  is unique").
- Lookups: name → package (ignoring case), package → name, and the fallback link of D5.
- Inputs: a SHIELD has none of the TV inputs of `apps.rs:36-51`; they stay out of the list
  as on every TV (`app-launching` "TV inputs can be selected by name") and still resolve, so a
  button with `HDMI 1` behaves as before.
- The home screen is not in the SHIELD's list (`shield-protocol` D6); `Kind` of the foreground app
  still comes from `apps.json`.

### D4 Keeping the list up to date (analysis A)

**Decided (2026-12-19, decision 5): the list follows the SHIELD's connection, which follows the
remote connection** (option c of analysis A):
- **In the setup** the list is read right after the pairing, with the banners once D6 is in (D7).
- **At every SHIELD connection** (a Remote wakes and uses the TV, a reconnect after a loss) the
  task asks for the list once. `NoAnswer` after 10 s keeps the list (the SHIELD sends nothing for
  an empty list).
- **While connected**, the SHIELD's reports go to the keeper, which applies them **2 s after the
  last report, at most 10 s after the first** (`list::Pending`). `AppRemoved(p)` followed by
  `AppAdded(p)` within that time is an update: the app keeps its place, its name and banner are
  replaced. One `source_list` update per batch, only if it differs.
- **No timer, no polling, no refresh action.** A new app appears about 2 s after its
  installation while a Remote uses the TV, otherwise at the next wake within a few seconds of the
  SHIELD's connection (analysis A).
- **After "not found"** from a launch (D5), the list is read again.
- **Kept** in `<data dir>/shield/<tv id>/apps.json`:
  `{"version": 1, "read": "<RFC 3339>", "apps": [{"package", "name"}]}`,
  at most 1 MiB, written atomically (temporary file, `fsync`, rename) after each change of the
  list; read when the keeper starts, so the source list is the SHIELD's from the driver's start
  (`shield-apps` "… kept across restarts"). Damaged, too large or another version: ignored with a
  `warn` and replaced at the next read. Only the kept fields; never the banner address.
- **The keeper** is a Tokio task per SHIELD TV started by the device task with the TV's data
  directory; it owns the file and the banner downloads and publishes `watch<Arc<ShieldApps>>` for the
  entity's handler and updater. Bounded input channel of 16; a full channel drops a report batch
  and marks the list for a re-read at the next connection (`debug`).

### D5 Launch: by package through the SHIELD, then the link, then the Play Store

`select_source(source)` on a SHIELD with a list (`app-launching` MODIFIED, `shield-apps`):
1. Source = a name of the list (ignoring case) or a package of the list → `Command::LaunchShield
   { package, fallback }`. `fallback` is the first of these that applies:
   - **the link of the built-in app** of the same name: `apps.json` `packages[package]` →
     `sources[name].link` (`apps.rs:249-258`, `:218`), only when it is not a store link (not
     `market://…`, not `https://play.google.com/…`). Netflix → `netflix://`, YouTube →
     `https://www.youtube.com`;
   - **the Play Store link** of the package, while the TV's option `store_fallback` is on (D8):
     the package handed to the remote connection unchanged, which the protocol crate turns into
     `market://launch?id=<package>` (protocol-crate D9), as `app-launching` "Any link or package
     identifier can be opened" does today. Kodi (whose built-in entry is
     `market://launch?id=org.xbmc.kodi`) and every app outside the table get this one;
   - **none** while the option is off and there is no link.
2. Otherwise the resolution of `app-launching` as on any TV.

The machine routes `LaunchShield` by `Route::ShieldOrLink` (as `CastVolumeOrKey`,
`machine.rs:1169-1193`): the SHIELD's generation while it is `Connected`; else the remote
generation if there is a fallback and the remote connection is up; else `Answer` "service
unavailable" ("the app service of the SHIELD is not connected" when the remote connection is up).

The task executes on the SHIELD with `client.launch(package)` and answers within
**`SHIELD_COMMAND_LIMIT` = 5 s** (as `CAST_COMMAND_LIMIT`, below the SDK's 10 s):
`Started` → ok; `NoSuchApp` → "not found" and a re-read (D4); `NoAnswer`, or 5 s passed →
"timeout". **No fallback after a launch was sent and answered or timed out**: the SHIELD may have
started the app, and a second start by link would open it twice or open the store; an app the
SHIELD does not have is not in the store's hands either. `Busy` cannot happen: the device task
runs one command of a TV at a time (ADR 0009). A connection lost before the launch was sent →
the fallback, as when it is down.

**What the user sees with the Play Store step.** On a SHIELD, `market://launch?id=<package>` goes
to the Play Store, which, depending on the device and its Play Store version, opens the app or
**shows the app's store page with "Open"** (`crates/atv-probe/README.md:373`, #268; protocol-crate
device check 14.5). The user then presses "Open" with the Remote. That is why the step is last,
used only while the SHIELD's service is not connected and the app has no link of its own, and why
a user who prefers an error to the store page can turn it off. It is on by default (decision 6):
for most users an app that opens with one more press is better than a button that does nothing.

### D6 Banners: kept by the SDK (analysis B, unfoldedcircle/integration-rust-sdk#193)

Decision 7: the SDK manages the banners through the kept images of
unfoldedcircle/integration-rust-sdk#193. The driver keeps no banner files. This part depends on
#193 and on a pin of the SDK that contains it; it is the last implementation pull request (tasks
phase 7). Everything else of this change does not wait for it.

- **Download** right after a list or a report names an app without a kept banner, or an app
  reported installed or updated: `ArtworkStore::fetch(ImageRequest::new(url))` (SDK
  `artwork/mod.rs:446`, its limits: 8 MiB, 10 s, `download.rs:17-23`, the type checked by
  `Image::from_bytes`). Only `http://<the address of the SHIELD connection>:<port>/…`; any other
  host or scheme is not loaded (`shield-apps` "Banners are loaded only from the SHIELD"). At most
  **4 at a time**, because the SDK's 10 s include the wait for its own 4 slots (`download.rs:18`).
  Larger than **5 MiB** → not kept.
- **Kept** with #193's `keep(source)`: `ArtworkSource::from(bytes).with_key(package)`
  (`source.rs:72-77`, `:141-163`) in the TV's scope, `artwork.scoped(<tv id>)` (`mod.rs:476`).
  `keep` replaces an earlier image under the key, so an updated banner replaces the old one. A
  removed app → `remove(package)` in the scope. The TV removed or its apps turned off → the scope
  is cleared (`clear()`, `mod.rs:491`; D10). The limit of kept images is the SDK's, configured by
  the driver (`ArtworkConfig`, as #193 provides it) at **16 MB**: a SHIELD's banners fitted to
  480 × 270 are about 1.5–2 MB, so this holds several SHIELDs.
- **Shown:** `Picture::Banner(package)` between `Media` and `Icon` in `present`
  (`present.rs:66-70`): media image → banner → store icon (with the option `internet_metadata`) →
  Android TV image. `artwork_source` gives the source of the kept key in the TV's scope, `.or(next)`
  with the rest of the chain, as #193 provides it. A key that is not kept falls through to the next
  picture.
- **Until #193 was in the pinned SDK** (phases 1 to 6), a SHIELD app showed the existing picture
  chain of `app-metadata` D8: the media image, then the store icon (with the option), then the
  Android TV image; no banner was downloaded.
- **Without an option and without the internet:** the banner is the SHIELD's.

### D7 The SHIELD pairing in the setup

In `TvSetup::pair`, after the reading (setup-flow D6) and before the TV is returned:
1. **Is it a SHIELD?** The reading reported manufacturer `NVIDIA` (the `NVIDIA_SHIELD.json`
   profile matches `NVIDIA`/`SHIELD`, `profiles.rs:1039-1045`). Other TVs: nothing changes, no
   connection to port 8987.
2. **Advanced setup only:** `ui.ask` a page `shield.offer` with a note and the checkbox
   `shield_apps`, checked. Cleared → done, the TV without SHIELD apps.
3. `ui.wait_for("Connecting to the SHIELD", connect + request_code)`: `Client::connect(address,
   8987, Options::new(client_name))` (setup-flow D4's client name), the access level must offer
   the apps (`Services::APPS`), then the code request.
4. **The code page** `shield.code`: a text field `shield_code` with the pattern `^[0-9]{6}$`.
   `send_code(code, client_id)`: the client identifier of the TV if it has one (D9), else
   `new_client_id()`. Wrong, expired or replaced (`PairingFailure::can_retry`) → a new
   `request_code` on the same connection, then `ui.ask_again` with the matching text; the
   SHIELD's `Event::PairingEnded` while the page waits is handled the same way. At most **5
   codes**.
5. **Paired:** the identity, the client identifier, the fingerprint of the connection
   (`ConnectionInfo::tls`). Then `ui.wait_for("Reading the apps", …)`: the list (10 s), written to
   the TV's data directory (D4), and, once D6 is in, the banners (4 at a time, the rest of a total
   of **30 s**) kept by the SDK. Banners not loaded in time are loaded at the next connection.
6. **Any failure** of steps 3–5 (no answer, the apps not offered, `PairingFailed`, 5 codes, the
   SHIELD closed the connection): `ui.confirm` a page `shield.failed` with the reason and
   "Continue without the installed apps". Continue → the TV without SHIELD apps; decline → the
   setup ends (the SDK), nothing stored. A failure of the list read after the pairing keeps the
   pairing: the list is read at the next connection.

Abort at any point drops the client, which closes the connection; files written for a TV the
setup does not store are removed at the next start (D10).

A first setup or reset that pairs a configured SHIELD again starts from its record (setup-flow
D6) and so reuses its client identifier.

### D8 Reconfiguration: the menu action, the option, the mark

- **Menu action** `pair_shield`, "Pair the apps of a SHIELD", `MenuAction::for_device`, not
  advanced, so every user of a configured SHIELD finds it (decision 8). **It applies only to the
  configured TVs that are SHIELDs** (their stored manufacturer is `NVIDIA`): the driver answers the
  SDK's `DeviceSetup::action_applies` (unfoldedcircle/integration-rust-sdk#194, in the SDK since
  `c2158c2`, adopted with the change `sdk-update-2`) for `pair_shield` with "is a SHIELD", without
  I/O. The SDK then lists only the SHIELDs on the action's device page, shows no device page when
  there is one SHIELD, and leaves the action out of the menu while no SHIELD is configured;
  `menu_actions` returns the action always. For the chosen TV: steps 3–6 of D7 at
  its stored address, without the Android TV pairing and the offer page; the TV returned with the
  new SHIELD member and the mark removed, stored through `merge`. A SHIELD whose service does not
  offer the apps → `SetupError::other` with `error.not_shield`; a TV that does not report `NVIDIA`,
  a choice the SDK no longer offers, is answered the same way.
  For a failure the confirmation of step 6 ends the action without a change.
- **The option on the settings page** (advanced, setup-flow D7): the checkbox `shield_apps`,
  shown only for a TV with a SHIELD member, checked. Cleared → `apply_settings` removes the member;
  the registry unpairs and removes what is kept (D10). Turning it on again is the menu action: a
  settings page cannot hold a pairing conversation.
- **The option `store_fallback`** (decision 6) on the same page, shown only for a TV with a SHIELD
  member, after `shield_apps`: "Open an app through the Play Store when the SHIELD's app service is
  not connected", **on** by default and for every TV that gets a SHIELD member. Off → the last
  step of D5 is left out and such a launch is answered "service unavailable". Stored in
  `Options` (`record.rs:85-96`) as `store_fallback`; a record without it reads it as on. It is the
  one option that is on by default (`driver-setup` "Options are off unless the user enables them"
  MODIFIED).
- **The mark** `attention.shield_pair_again` ("pair the apps of the SHIELD again: the SHIELD no
  longer knows the pairing") when the member has the mark and the TV has no mark of its own
  (`Tv::attention` gains `ShieldNotPaired` after the existing ones, `checks.rs:26-30`). The SDK
  preselects the first marked TV on the device page of every own action.
- `pair_again` (the Android TV pairing) leaves the SHIELD member as it is.

*Alternatives.* A stored option `shield_apps` independent of the pairing. Rejected: an option on
without a pairing is a state the user cannot fix on the settings page; the member is the option.
Mark every SHIELD without apps on the device page. Rejected: the mark means "needs the user", and
it would preselect the TV for "pair again" of the Android TV pairing.

### D9 What is stored

`Tv` gains `shield: Option<ShieldPairing>`, stored as the member `shield`:

```json
"shield": {"client_id": "0123456789abcdef", "certificate": "-----BEGIN CERTIFICATE-----…",
           "key": "-----BEGIN PRIVATE KEY-----…", "fingerprint": "34aa…75", "needs_pairing": false}
```

- **Client identifier per TV**, created at its first SHIELD pairing and kept for every later one
  (`shield-protocol` D5: unique per client installation; one Remote is one installation, and a
  per-TV value needs no other file). A new pairing replaces the old certificate on the SHIELD, and
  a second Remote or the probe has its own identifier (device check 8.6 of `shield-protocol`,
  repeated here as 8.4).
- **Fingerprint** of the SHIELD's certificate at the pairing. Compared at each connection; a
  difference is logged at `warn` once per run and changes nothing else: a SHIELD that accepts the
  identity it issued is the SHIELD that issued it, and a reset SHIELD answers "not paired" anyway.
- **Secrets:** the key and the certificate are never logged (`Debug` hides them, as
  `StoredIdentity`), are in a backup like the Android TV identity (the SDK's backup note,
  setup-flow D11), and `check_backup` also loads the SHIELD identity (`checks.rs:105`).
- `changed()`: another SHIELD member → `connection`; `merge`: the setup's member, as the identity.
- Unknown to an older driver: kept as an unknown member (`record.rs:185`), so a downgrade keeps it.

### D10 Removal and turning off

The registry sees the removed record (`registry.rs:196-217`) and the old one of an update
(`:179`). When a SHIELD member disappears (TV removed, apps turned off, a restore without it): a
detached, bounded job connects with the old identity at the TV's address, sends `unpair`, closes,
all within **5 s**, and, whatever the result, deletes `<data dir>/shield/<tv id>/` and clears the
TV's artwork scope (`artwork.scoped(<tv id>).clear()`, `mod.rs:491`; the entities of a removed TV
are gone by then, as `clear` asks); `debug` on failure. At most 4 such jobs at a time. At the
start, the keeper's directories of TVs that are not configured are deleted.

### D11 Texts

New keys in all 15 catalogs, English source below. "SHIELD" and "Android TV" are never
translated. German and French are written with care, the other 13 are initial translations
listed in the implementing PR for review; no test counts languages or keys.

| Key | English |
|---|---|
| `shield.offer.title` | Installed apps of the SHIELD |
| `shield.offer.note` | This NVIDIA SHIELD can list its installed apps and start them directly. It shows a second code on the TV for this. |
| `shield.offer.label` | Use the installed apps of the SHIELD |
| `shield.connecting.title` / `.message` | Connecting to the SHIELD / Asking {name} for a code for its installed apps. |
| `shield.code.title` / `.note` / `.label` | SHIELD code / Enter the code shown on {name} for its installed apps. / Code |
| `shield.code.wrong` / `.expired` / `.replaced` | This was not the code: {name} shows a new one. / The code expired: {name} shows a new one. / Another device asked for a code: {name} shows a new one. |
| `shield.reading.title` / `.message` | Reading the apps / Reading the installed apps of {name}. |
| `shield.failed.title` / `.message` | Installed apps not available / The installed apps of {name} could not be set up: {reason} Continue to use the TV with the built-in app list. You can pair the apps later with "Pair the apps of a SHIELD". |
| `shield.reason.unreachable` / `.no_apps` / `.refused` / `.too_many` | The SHIELD did not answer. / The SHIELD does not offer its apps. / The SHIELD refused the pairing. / Too many wrong codes. |
| `menu.pair_shield` | Pair the apps of a SHIELD |
| `error.not_shield` | {name} is not an NVIDIA SHIELD that offers its installed apps. |
| `attention.shield_pair_again` | pair the apps of the SHIELD again: the SHIELD no longer knows the pairing |
| `settings.shield_apps` | Installed apps of the SHIELD (clear to remove the pairing) |
| `settings.store_fallback` | Open an app through the Play Store when the SHIELD's app service is not connected (the Play Store may show the app's page first) |

### D12 Logging

`info`: the SHIELD's connection up and lost (first failure in a row, as Google Cast), a list read
(the number of apps, whether it changed), "not paired". `debug`: reports, the quiet time, each
banner (package, size, or why not), each launch by fallback (link or Play Store). `warn`: a
damaged kept list, a changed fingerprint. Never: the code, the client identifier, the key, the certificate, a banner
address (it carries the SHIELD's port only, but is not needed).

### Bounds

| Bound | Value | When exceeded |
|---|---|---|
| SHIELD attempt (TCP, TLS, greeting) | 10 s (crate) | failed; the delay of the SDK's policy |
| Retry delay | the SDK's policy, 0.5 s doubling to 30 s | — |
| List answer | 10 s (crate) | the list stays as it was |
| Apps in a list | 1000 (crate), then only `enabled` and `tv_app` | the rest cut by the crate, logged |
| A name | 100 characters | cut at a character boundary |
| Quiet time of reports | 2 s after the last, at most 10 s after the first | applied |
| Keeper input | 16 batches | a batch dropped, the list read again at the next connection |
| `apps.json` | 1 MiB | ignored with a `warn`, read again from the SHIELD |
| Banner | 5 MiB kept (the SDK's download: 8 MiB, 10 s) | not kept |
| Banner downloads at a time | 4 | wait |
| Kept banners of all TVs | the SDK's limit of kept images (#193), set by the driver to 16 MB | as #193 defines; the banner is then not shown and the next picture of D6 is |
| Launch answer | 5 s in the driver (crate: 10 s) | "timeout", no fallback |
| Launch fallbacks | the link of the built-in app, then the Play Store link while `store_fallback` is on | "service unavailable" |
| Codes in one pairing | 5 (each lives 60 s on the SHIELD) | the confirmation of D7 step 6 |
| List and banners in the setup | 30 s | the rest at the next connection |
| Unpair at removal | 5 s, 4 jobs at a time | the kept list and the TV's artwork scope removed anyway |

### What the SDK does not provide

- **Images a driver cannot download again.** The SDK's cache can hold bytes under a stable key
  but evicts any image no entity shows, cannot replace a key, and cannot remove one key (analysis
  B). Resolved by the maintainers: unfoldedcircle/integration-rust-sdk#193 (`keep(source)`,
  `remove(key)`), filed 2026-12-19. **Adopted:** the SDK at `c2158c2` (change `sdk-update-2`) has
  `ArtworkStore::keep`, `remove`, `cached` and `clear` of a scope, and
  `ArtworkConfig::kept_size_mb` (10 MB by default, 0 keeps none) for the kept images in
  `<cache dir>/kept`. Phase 7 keeps the banners with it (D6), with the limit at 16 MB.
- **A source that only names a kept image** (found in phase 7). An `ArtworkSource` names an
  image by the key of a URL or of bytes; there is no source of a key alone, which would load only
  what is kept under it. The driver gives the banner's place in the picture chain an empty source
  of bytes with the package as its key: the SDK looks for the kept image of the key first and,
  without one, the empty bytes fail and the next picture is shown. Raised as an open point for the
  SDK in the implementing pull request.
- **A download that stays at its host** (found in phase 7). `ArtworkStore::fetch` follows up to 5
  redirects to any host; the driver checks the banner address before the download, not where a
  redirect leads. A SHIELD's banner server does not redirect; a device that answers at the
  SHIELD's address and redirects a download elsewhere is bounded by the SDK's 8 MiB and 10 s,
  the image check and the driver's 5 MiB. Not an issue, as decided by the maintainers: no SDK
  request.
- **The driver's handle in a device setup's conversation** (found in phase 7). `SetupUi` gives
  `DeviceSetup::pair` no access to the driver's handle, and so none to its artwork store, which
  exists only once the integration is bound, after the setup flow was given to the builder. The
  setup therefore cannot keep banners (D7 step 5, see the deviations of phase 7). Raised as an
  open point for the SDK.
- **An own action for some of the devices.** The device page of an own action listed every
  configured device; only the library's `configure` was filtered. The maintainers filed
  unfoldedcircle/integration-rust-sdk#194 on 2026-12-19, "DeviceSetup: an own menu action for some
  of the configured devices". **Adopted:** the SDK at `c2158c2` has
  `DeviceSetup::action_applies(&self, action, device) -> bool` (default `true`, without I/O, like
  `attention`) and documents that `menu_actions` is read each time the menu is shown; the change
  `sdk-update-2` moved the pin there, and the driver answers `action_applies` for `pair_shield` with
  "is a SHIELD" (D8). `error.not_shield` stays as the answer for a choice that should not happen.

- Nothing else: the menu action, the attention mark, `fetch` and the bytes source exist at
  `a27ce7a`.

## Analysis A: keeping the app list up to date

**The cost of a connection that stays open** (D8 of `shield-protocol`: a round-trip message every
5 s while connected). From the crate:
- The message is an `Envelope` with only field 5, the time in milliseconds (`core/message.rs:105`):
  tag 1 byte + varint of about 1.8 × 10¹² (41 bits) 6 bytes = **7 bytes**.
- TLS 1.3 record: 5 bytes header + 1 byte content type + 16 bytes tag = 22 bytes → **29 bytes**.
- TCP/IPv4 with timestamps: 52 bytes header → **81 bytes per packet**; a pure ACK is 52 bytes.
- Per 5 s: the message (81), its echo carrying the ACK (81), the driver's delayed ACK (52):
  **3 packets, 214 bytes**; 4 packets, 266 bytes if the SHIELD acknowledges on its own.
- **Per second: 43–53 bytes, 0.6–0.8 packets. Per hour: 154–192 KB, 2 160–2 880 packets**, link
  framing not counted.
- **Timers and wakeups:** one timer every 5 s and one read of the echo: 0.4 wakeups per second per
  SHIELD; the 16 s idle limit is a deadline, not a wakeup. The machine gets no event from it.
- **Memory**, measured with the simulated SHIELD (release build on macOS, idle clients after the
  greeting, rustls 0.23.49, tokio-rustls 0.26.6): **74 KiB** per connection with 100 connections,
  **115 KiB** with 10, by the process's resident size. On the Remote: about 0.1 MiB per SHIELD.

**For comparison**, connections the driver already holds while a Remote uses the TV:
- the Android TV Remote connection: the TV pings every 5 s (`androidtv-remote`
  `core/session.rs:35`), a ping of about 12 bytes and an answer of about 6 inside TLS: the same
  3–4 packets and about 200–260 bytes per 5 s;
- Google Cast (when enabled): a PING every 10 s (`google-cast` `lib.rs:94`), about 88 bytes each
  way inside TLS: about 3 packets and 380 bytes per 10 s, 38 bytes per second.

The SHIELD's connection roughly doubles the keep-alive traffic of a SHIELD without Google Cast:
about 0.15–0.2 MB per hour, only while a Remote uses the TV; nothing in standby.

**The cost of one list read:** about 110 bytes per app (package, name, category, banner address,
flags), so **60 apps ≈ 6.6 KB**, announced and sent as one TLS record, about 5 TCP segments.
**A reconnect:** TCP (3 packets) and a TLS 1.3 handshake with a client certificate (the SHIELD's
and the client's RSA-2048 certificates, about 0.8 KB each) ≈ **3–4 KB in about 10 packets, 2
round trips, one RSA-2048 signature** by the driver, plus the greeting (0.2 KB). A reconnect with
a list read: **about 11 KB**. Banners only when new or updated (D6); their size is device check
8.5.

**The options**, from a user's view, reliability and simplicity first:

| Option | A new app appears | Launch by package | Cost | Verdict |
|---|---|---|---|---|
| (a) setup only | after a new setup or the menu action | needs (c) or (e) anyway | none after the setup | stale lists; users must know to re-run the setup |
| (b) every hour / day | up to an hour / a day later | needs (c) or (e) anyway | a reconnect and a read: ≈ 11 KB per read; a timer per SHIELD also while nobody uses it | a timer for nothing while (c) is open anyway; still late |
| (c) at every connection, plus the SHIELD's reports while connected | about 2 s after the installation while used; else at the next wake | immediate on the open connection | ≈ 170 KB/h while used; ≈ 11 KB per wake | **recommended** |
| (d) on demand (a menu action "read the apps again") | when the user thinks of it | — | as (b) | not needed beside (c); the action of D8 re-reads anyway |
| (e) connect per launch, read then | at the next launch | +1 reconnect per launch: 2 round trips, an RSA signature, the SHIELD's TLS setup | ≈ 11 KB per launch | a slower launch, a failure point at every press, and still no reports |

**Recommendation (c), D4; decided by the maintainers (decision 5).** The connection is needed for decision 3 anyway, and it costs about as
much as the connection the driver already keeps. It is tied to the TV's wanted lifecycle like
Google Cast: open while a Remote uses the TV, closed in standby. The list is right after each
wake, updates come within 2 s while used, and there is no timer. Updates that the SHIELD reports
as removed, then added, are merged by the quiet time (D4) and do not flicker; the probe saw
exactly that (`shield-protocol` device check 8.4). The last list is kept, so the source list is
right before the SHIELD answers.

## Analysis B: banners and the SDK's artwork

SDK facts (`crates/ucr-integration/src/` at `a27ce7a`; book `docs/book/artwork.md`):
- **Bytes under a stable key:** `ArtworkSource::from(Bytes | Vec<u8>)` (`artwork/source.rs:141-163`),
  `.with_key(k)` (`:72-77`); without a key the key is the hash of the bytes (`:40`, `:64`).
  `store.scoped(scope)` (`artwork/mod.rs:476`) separates TVs; `cached(key)` finds an image after a
  restart without downloading (`:458-472`).
- **On disk** in `<data dir>/artwork`, indexed at the first use, so it survives restarts
  (`mod.rs:211-213`, `cache.rs:93-127`); it stores the image fitted to 480 × 480, not the original
  (`image.rs:300-313`).
- **Eviction:** least recently used by file time (`cache.rs:229-270`) within the size limit,
  100 MB by default (`mod.rs:75`), **16 MB in this driver** (`src/main.rs:22`) for app icons, Cast
  images and the Android TV image. Protected: only images an entity shows now and their fallbacks
  (`mod.rs:852-863`). `MAX_SOURCES` = 1000 (`mod.rs:77`) bounds the remembered sources of
  deferred artwork, not the cache.
- **No replace, no remove of one key:** an existing key wins and new bytes are ignored
  (`mod.rs:679-683`); `clear()` removes a whole scope (`mod.rs:491`).
- **No closure or later request:** the only lazy form is `defer` of a URL (`mod.rs:421`), useless
  here, since the banner URL dies 20 s after the last request (`shield-protocol` D6) on a port
  that changes.
- **Download** `fetch(ImageRequest)` without scaling or caching, 8 MiB, 10 s including the wait
  for 4 slots, at most 5 redirects (`mod.rs:446`, `download.rs:17-23`).

**Could the SDK's cache alone hold the banners?** Mostly: loaded with a key per package, they
survive restarts. But a banner no entity shows can be evicted whenever icons and Cast images fill
the 16 MB, and it cannot be loaded again until the next list read with that app reported new; an
updated banner needs a new key, and the old one stays until evicted. A SHIELD's 60 banners fitted
to 480 × 270 are about 1.5–2 MB, so eviction is realistic over months of Cast images.

**Two ways were compared:** the driver's own files of the original bytes in its data directory,
handed to the SDK when an app is in front; or the SDK keeping the images itself. The first needs
no SDK change; the second keeps one place for images, one limit and no second copy, and serves
other drivers with the same problem. **Decided (decision 7): the SDK keeps them**, through
unfoldedcircle/integration-rust-sdk#193, filed by the maintainers on 2026-12-19:

> **ArtworkStore: keep images a driver cannot download again.** `keep(source)` always stores
> (replaces) the image under its key, excludes it from eviction, counts it against its own
> configurable limit, and keeps it across restarts; `remove(key)` removes one key.

D6 uses it: `keep` with the package as the key in the TV's scope, `remove` for a removed app,
`clear` of the scope for a removed TV. The driver keeps no banner files. Until #193 is in the
pinned SDK, a SHIELD app shows the picture chain of `app-metadata` D8.

## Analysis C: where the SHIELD's connection lives

Answered by D2: a third part of the TV's machine, beside Google Cast, with its own generation per
attempt, wanted only while the remote connection is up, never a `Link`. When only the remote
connection is up the entity is fully usable with the kept list and the fallbacks of D5; the
SHIELD's connection is never up alone. On "not paired" the machine stores the mark and stops; the
setup shows the mark on the device page (D8) and the menu action pairs again, like `pair_again`
for the Android TV pairing. No endless retry: `Stopped` ends only with a new SHIELD identity.

## Risks / Trade-offs

Failure Mode Analysis (pairing and identities, a second connection and its reconnect, standby and
wake, files in the data directory, the setup):
- [The SHIELD's service is down or slow while the TV works] → Never a `Link`; the kept list and
  the fallbacks; retries with the SDK's policy (D2, D5).
- [The Play Store shows the app's page instead of opening it] → The last fallback only, logged;
  the option `store_fallback` turns it off (D5, D8); device check 8.7.
- [The SHIELD forgot the pairing (reset, unpair on the SHIELD, another pairing under the same
  identifier)] → `NotPaired` → mark, `Stopped`, device page, the menu action (D2, D8).
- [A launch is answered late and also opened by link] → No fallback after a sent launch; 5 s then
  "timeout" (D5).
- [An update flickers the source list] → Quiet time, remove+add merged (D4); device check 8.3.
- [A report batch is lost (keeper input full, connection lost)] → The list is read at every
  connection (D4).
- [The source list differs from names on stored buttons] → Lookup by name, then package, then the
  built-in names and links (`app-launching` MODIFIED): buttons made before the pairing keep
  working.
- [Two apps with the same name] → Deterministic suffix with the package (D3).
- [A banner address points elsewhere (a device impersonating the SHIELD)] → Only the address of
  the connection, plain HTTP, 5 MiB, image formats only (D6).
- [The SHIELD's banner server is gone when a banner is fetched] → Fetched right after the list or
  report; a failure leaves the app without one and it is tried at the next list read (D6).
- [The data directory fills] → 1 MiB list per TV; banners within the SDK's limit of kept images;
  both removed with the TV (D6, D10).
- [#193 is late or changes shape] → Only the banners wait (tasks phase 7); the app-metadata
  picture chain is shown meanwhile (D6).
- [The menu offers "Pair the apps of a SHIELD" for a TV that is not one] → The SDK lists only the
  SHIELDs and leaves the action out without one (`action_applies`, unfoldedcircle/integration-rust-sdk#194,
  D8); a TV given anyway ends with `error.not_shield`.
- [A damaged `apps.json`] → Ignored with a `warn`, read again from the SHIELD (D4).
- [The second pairing fails in the setup] → The user continues without it; the TV is stored (D7).
- [A pairing of a second Remote or of the probe replaces this one] → A client identifier per TV
  pairing (D9); device check 8.4.
- [A removed TV stays paired on the SHIELD] → Unpair within 5 s, best effort; the SHIELD's own
  menu can remove it (D10).
- [A backup restored on another Remote shares the SHIELD identity] → As for the Android TV
  identity (setup-flow D11); unpairing on one Remote stops the other, which is then marked.
- [Secrets in the log] → D9, D12; the log test of `shield-protocol` D10 plus a driver test that
  captures a setup with a SHIELD pairing at trace level.
- [The vendor changes or removes the service] → ADR 0010: optional; the static list returns
  when the member is removed; the Android TV Remote connection does not depend on it.
- [Extra load on the Remote] → ≈ 0.1 MiB and 0.4 wakeups per second per SHIELD while used,
  nothing in standby (analysis A).

## Migration Plan

Nothing is migrated: every stored TV starts without the SHIELD member and behaves as today. Users
opt in per SHIELD with the menu action; new setups of a SHIELD pair by default. Rollback: an
older driver keeps the member as unknown and shows the static list.

Verification:
- unit tests: `shield::list` (filter, names, order, duplicates, lookups, fallback links, the quiet
  time), the machine's SHIELD part (states, generations, never a `Link`, not wanted without the
  remote connection, `Stopped` on "not paired", routes), the record (member, merge, changed,
  backup check, `Debug`), the keeper's file format and bounds;
- the task and the keeper against the simulated SHIELD of `fake-tv` (list at connect, reports
  with the quiet time, launch results and the 5 s limit, the fallbacks with and without
  `store_fallback`, a lost connection, "not paired"; after #193, banners from its HTTP server);
- the setup with the SDK's test client (`ucr_integration_testing::TestRemote`): a new SHIELD,
  the advanced page, a wrong and an expired code, a failure and "continue", the menu action with
  and without a configured SHIELD, its device page with SHIELDs only, the checkbox, the option,
  the mark;
- the media player with the test client: source list, `select_source` with each result and the
  fallback, name and picture;
- device checks on a SHIELD TV (tasks group 8), with the model and firmware named.

## Open Questions

None. The questions of the first version of this plan were answered by the maintainers on #274
(decisions 5 to 8). The SDK issue for an own action limited to some devices,
unfoldedcircle/integration-rust-sdk#194, is resolved and adopted ("What the SDK does not provide").

## Deviations found while implementing

**Decided while implementing phases 1 to 4, within the design:**

- **The record writes `store_fallback` only when it is off** (D8, D9). A record without the member
  reads it as on, so writing the default would change every record of an earlier version at its
  first write; written only when off, an older record round-trips unchanged
  (`tests/fixtures/own/devices.json`, task 1.5).
- **`Store(ShieldNeedsPairing { identity })` instead of `Store(ShieldNeedsPairing(bool))`** (D2). The
  driver only sets the mark; a new SHIELD pairing from the setup replaces the member with one
  without it. Like `Store::NeedsPairing`, the effect names the SHIELD identity the attempt used,
  and the store sets the mark only while that pairing is still stored
  (`TvStore::mark_shield_needs_pairing`), so a pairing made meanwhile is never marked. A mark of
  the same pairing that comes with the record (a restore) stops a running connection too.
- **A launch whose connection ends while it is in flight has no fallback** (D5). The protocol
  crate answers a launch on a connection that ended with the same `Lost`, whether the request was
  written or not. The task opens the fallback when the connection had ended before the launch was
  handed over (the crate reports the end at once); a loss while the launch is in flight is
  answered "service unavailable" without a fallback, since the SHIELD may have started the app
  (`shield-apps` "A sent launch has no fallback"). Another result of the SHIELD than "started" or
  "no such app" is answered "failed" (500), and a request the crate refuses locally "service
  unavailable".
- **Reports are handed to the keeper one by one; the quiet time is the keeper's** (D4). A full
  input of 16 drops one report (`debug`); the list is read at every connection anyway, so no
  mark for a re-read is kept. Reports the task's receiver lost (the crate's broadcast lagged) make
  the task read the list again at once.
- **The keeper's list reaches the entities through the view** (D4). The device task passes each
  list the keeper publishes to `TvView::shield_apps`, also the kept one at its start, and an empty
  list when the member is removed; phase 5 keeps it where the handler and the updater read it. The
  task starts the keeper when the record has a SHIELD member and stops it, waiting for a write
  that runs, when the member goes or the task ends.
- **At the start, the kept lists of every TV without a SHIELD member are deleted** (D10: "TVs that
  are not configured"). A keeper may still write while its member is removed; deleting the
  directories of configured TVs without a member too removes such a leftover at the next start.
- **The artwork scope of a removed TV is not cleared yet** (D10). It holds the banners, which come
  with phase 7 (D6, #193); until then the removal job unpairs and deletes the kept list only.
  Phase 7 clears it (below).

**Decided while implementing phase 6, within the design:**

- **"A SHIELD" is the TV's manufacturer after the reading** (D7 step 1, D8). The setup asks after
  the reading of the Android TV pairing: the manufacturer the reading reported, or the stored one
  of a configured TV when the reading failed. The menu action asks the stored manufacturer. Both
  compare `NVIDIA` without regard to case.
- **The SHIELD's service is reached through the setup's network seam** (D7 step 3):
  `PairingNetwork::connect_shield`, so that the tests route it to the simulated SHIELD as they do
  the TVs. A TV of another manufacturer never reaches it.
- **A code the SHIELD no longer shows** (D7 step 4): `send_code` answered "invalid request" means
  the code ended while the user typed it; the page asks for the new code with the reason the
  SHIELD reported for the end (expired or replaced), else as for a wrong code. The receiver of the
  SHIELD's events is subscribed again before each new code, so that the end of an earlier code is
  not taken for the end of the new one. The connection ending while the code page waits shows the
  page after a failure at once.
- **A configured SHIELD in a first setup or a reset** (D7): leaving the apps out on the offer page,
  or continuing after a failure, stores the TV without the SHIELD pairing, as for a new TV; the
  registry then asks the SHIELD to forget the earlier pairing (D10). The menu action instead ends
  without a change after a failure (D8).
- **The reading in the setup takes the list only** (D7 step 5): the banners come with the change's
  last pull request, which waits for unfoldedcircle/integration-rust-sdk#193. Phase 7 keeps it so
  (below).
- **The log level "debug for this driver only"** includes the target `shield_remote`, as it
  includes the Android TV and Google Cast clients.
- **The log of the WebSocket library** (D12): at trace level for all targets, `tungstenite` writes
  every raw frame of the Remote's connection, also the values a user enters in the setup, a code
  among them; the SDK's own message trace leaves them out. This is the transport's log, not the
  driver's, and applies to the Android TV code as well; the log test of task 6.6 checks every other
  line. Raised as an open point for the SDK in the implementing pull request.

**Decided while implementing phase 7, within the design unless stated:**

- **The media player shows its picture through the TV's artwork scope** (D6). A source names the
  image of a key in the scope of the store that shows it, so the kept banner in the TV's scope can
  only be in the chain of a player of that scope; the updater uses `artwork.scoped(<tv id>)`. The
  media image and the icon are therefore loaded into the TV's scope as well: an icon the lookup
  service loaded into the driver's scope to check it (`app-metadata` D3) is loaded once more for
  each TV that shows it, and an image shown by two TVs is cached twice. Within the limit of the
  cache; in exchange a removed TV leaves no image behind (D10).
- **A banner is in the chain only once it is kept** (D6). The keeper's worker publishes which
  packages have a kept banner; the keeper marks them in the published list (`ShieldApps`), whose
  file is unchanged, so `present` stays pure: `Picture::Banner(package)` after the media image and
  before the icon, `Presented::banner` as the fallback of a media image. A banner kept or removed
  while its app is in front changes the picture at once. The kept image is named by an empty
  source of bytes with the package as its key ("What the SDK does not provide").
- **The worker of the banners** (D6). A task of the keeper takes its jobs in order (at most 16
  waiting; a further one is dropped and the next list read makes up for it): at a list, the
  banners of packages no longer listed are removed and those of listed apps without a kept banner
  loaded; at a batch of reports, an app installed or updated and listed has its banner loaded
  again and replaced, any other app of the batch has it removed; at the start, the packages of the
  kept list with a kept banner are found with `cached`. Downloads run 4 at a time with
  `ArtworkStore::fetch`; each one is kept as it comes, unless it is over 5 MiB. A stop ends the
  worker within a second, after the banner it is keeping.
- **The SHIELD's address is the address the connection was opened to** (D6; `shield-apps`
  "Banners are loaded only from the SHIELD"): the TV's address of the attempt, carried with the
  list and each report to the keeper. A banner address is loaded only with the scheme `http`, no
  user information, and that host: an IP address compared as an address (IPv6 with or without
  brackets), a name regardless of case; any port. A list that arrives after its connection ended
  has no address, and its banners are loaded at the next list.
- **Turned off: the banners are removed one by one, not the scope cleared** (D6, D10). `clear()`
  also removes the images an entity shows now; the TV and its media player stay, and the scope
  now holds its picture too. The task stops the keeper with `Keeper::forget`, which ends the
  worker and removes the banners of the listed apps and every kept one. The TV removed: the
  registry clears the scope once its task has ended and its entities are removed. At the start,
  before any TV is added, the scope of each TV whose kept list is deleted (D10) is cleared as
  well, so that banners of a pairing that went while the driver did not run do not stay.
- **The setup keeps no banners** (D7 step 5; deviates from the design). The setup's conversation
  has no access to the driver's artwork store ("What the SDK does not provide"). The setup reads
  and keeps the list as in phase 6; the keeper loads the banners after the list read of the
  connection that follows the setup, seconds later. A setup that keeps them waits for the SDK.
- **The simulated SHIELD serves banners only when asked** (task 7.2): with `ShieldConfig::banners`
  it starts a banner server (`fake_tv::banners`) for each list and each report, on a port of its
  own that stops 20 s after its last request, and names each app's banner there: a PNG of one
  colour per number, one over 5 MiB, a 404, or an address at another host. Without it the apps
  keep the banner addresses they were given, as the tests of `atv-probe` need.
