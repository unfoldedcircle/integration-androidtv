# Design

## Context

See proposal.md for why. Constraints: ADR 0002 (the SDK at a pinned revision, no workarounds,
the upgrade keeps pairings), ADR 0003 (one task per TV owns its connections and receives the
changes of the stored device as events; the mark "needs pairing" is its policy), ADR 0005 (the
protocol crate loads the PKCS#1 and PKCS#8 PEM forms), Q6 and D-DC-1 (the identity is part of
the record), D-DC-3 (one-time import, Python files untouched), D-DC-7 (atomic writes by the
SDK), D-DC-8 (a damaged file kept apart by the driver), Q15 and the decision of the baseline
review (the import does not depend on the driver identifier), and the living specs
`device-configuration`, `device-pairing`, `connection-lifecycle` ("A rejected identity stops
the attempts") and `driver-setup`.

### Current State Analysis

Measured against `rust` at `6274256` (#215), the SDK at `b4295f0`, and the Python driver on
`main` at `7a498bb` (0.10.1 plus dependency updates).

**The driver crate stores nothing.** `crates/intg-androidtv/src/main.rs:24` builds the
integration from the metadata alone; `src/lib.rs:27-29` reads `driver.json`. No setup, no
device, no file in the configuration directory. Its dependencies are `rustls`, `tokio`,
`tracing` and `ucr-integration` (`Cargo.toml:13-17`); `serde_json` is a dev-dependency
(`:20`).

**The protocol crate's identity.** `crates/androidtv-remote/src/identity.rs:111-117`
`Identity::from_pem(certificate, key)` reads PKCS#1 and PKCS#8 keys; `:65` `generate` returns the
PEM text of certificate and key (`:50-52`), the key as PKCS#8. It does not check that the key
belongs to the certificate. M2 (#216) keeps this API. `tests/data/python_driver_*.pem` is an
identity in the Python form that connects to the simulated TV (`tests/fake_tv.rs:645`).

**The SDK's store** (`crates/ucr-integration/src/config/`):

| What | Where | What it means here |
|---|---|---|
| Configuration directory | `mod.rs:21-23` | `UC_CONFIG_HOME`, else the current directory |
| Atomic write | `mod.rs:170-178`, `:218-251` | Temporary file `<name>.tmp`, `fsync`, rename, directory sync; mode `0600` (`:233-237`) |
| Load | `mod.rs:150-161` | Whole file read with no size limit; missing file is `None` |
| Format error | `mod.rs:53-61`, `:210-214` | Names file, line and column, never content |
| `DeviceConfig` | `devices.rs:38-55` | `id`, `name`, `matches` (default: equal ids) |
| `DeviceStore::open` | `devices.rs:170-194` | A missing file is an empty list; an unreadable one is an error and the decision is the driver's |
| Update in place | `devices.rs:251-270` | Closure on the stored device under the write lock |
| No write without a change | `devices.rs:394-400` | The new list is compared with the current one |
| Replace | `devices.rs:303-311` | All devices in one write; the first of an id twice wins, with a warning |
| Changes | `devices.rs:437-494` | `Added` for each stored device first, then `Added`/`Updated{old,new}`/`Removed` |
| Backup | `setup/devices/runner.rs:719-724` | The stored list as pretty JSON in field `uc.config` |
| Restore | `setup/devices/runner.rs:746-777` | `serde_json::from_str::<Vec<D>>`; refuses empty id and an id twice; error shows line and column only; replaces all devices without `merge` |
| `merge` | `setup/devices/mod.rs:309-349` | The setup's device against the stored one; the driver keeps its own changes |
| Backup note | `locales/en_US.json:18-20` | "Copy the text below to keep a backup of the configured devices." No word on secrets |

**What M3b replaces from the Python driver** (`main` at `7a498bb`):

| Python | Where | In M3b |
|---|---|---|
| `AtvDevice` | `src/config.py:46-71` | The record (D3) |
| `Devices.load` | `src/config.py:253-284` | The import's reader (D6); the own file is the SDK's |
| `Devices.store` (written in place) | `src/config.py:238-251` | The SDK's atomic write (D-DC-7) |
| `Devices.update` (volume step 0 → 10) | `src/config.py:156-171` | Normalisation of the volume step (D3) |
| PEM file names | `src/config.py:173-187` | The import's identity lookup (D6) |
| `assign_default_certs_to_device` (renames the shared files) | `src/config.py:348-390` | The single-device identity, taken by reading only (D6) |
| `migration_required`, `migrate` at start and in the setup | `src/config.py:286-346`; `src/driver.py:422-425`; `src/setup_flow.py:154-155` | The file part is the import; the network part (manufacturer and model) moves to M3a's connection (D-DC-5) through `complete_device_info` (D9) |
| Address, mark set and cleared | `src/driver.py:196-202`, `:184-190`, `:166-168` | Updates in place (D9) |
| `clear`, `remove_certificates` (delete `*.pem`) | `src/config.py:189-236` | The same deletions, for the Python files a TV was imported from (D14); the identity itself is in the record |

**The historic forms of `config.json`** (from the history of `config.py`; every version writes a
JSON array with `json.dump`, `ensure_ascii=False`):

| Versions | Members | Identity files |
|---|---|---|
| 0.4.x | `id`, `name`, `address` | `androidtv_remote_cert.pem`, `androidtv_remote_key.pem` |
| 0.5.0 – 0.6.x | + `manufacturer`, `model`; from 0.5.0 (`1e6e3f2`) `auth_error` | `androidtv_<id>_remote_cert.pem`, `…_key.pem`; the shared files of 0.4 are renamed to the first TV without its own |
| 0.7.0 – 0.7.2 | + `use_chromecast`, `use_external_metadata` | per TV |
| 0.7.3 – 0.7.x | + `use_chromecast_volume`, `volume_step` (a `float` in the unreleased `7f15814`, `int` from `44d7096`) | per TV |
| 0.8.0 – 0.10.1 | + `use_voice` | per TV |

The keys are PKCS#1 (`BEGIN RSA PRIVATE KEY`), written by `androidtvremote2`'s certificate
generator. Local builds may carry more members (`backoff_*`, D-DC-6).

## Goals / Non-Goals

**Goals:**
- Every requirement of `device-configuration` that concerns storing and importing is met and
  covered by a test; the four delta requirements of this change included.
- Each historic form of the Python directory has a fixture and an import test; the Python files
  are byte for byte unchanged afterwards.
- M3a can be written against a stable API without touching the store's files: read the record,
  follow the changes, load the identity, change address, mark and device information in place.
- M4 gets the record, `merge` and the `DeviceStore` for the SDK's standard flow.

**Non-Goals:**
- Connecting, retrying, setting the mark at the right moment, asking the TV for its device
  information (M3a).
- Entities and their identifiers (M3c); M3b only keeps the TV identifier unchanged.
- Setup pages, backup and restore pages, their texts and the warning about secrets (M4).
- Cleaning up the Python files (Open Questions).

## Decisions

### D1 One module of the driver crate, `store`

`crates/intg-androidtv/src/store/`:

- `mod.rs`: `TvStore`, the start sequence (D5) and the API for the other modules (D9).
- `record.rs`: the record `Tv`, `Options`, `StoredIdentity`, `merge` (D10) and `Changed` (D11).
  Pure, no I/O.
- `python.rs`: the import (D6). A pure part that turns the bytes of `config.json` and the PEM
  files into records and a report, and a thin part that reads the files with their bounds.
- `aside.rs`: keeping a damaged file apart (D7).

Tests: unit tests in each file; `tests/store.rs` with the fixtures (D13); `tests/backup.rs`
with the SDK's `SetupScript` (D13). `main.rs` opens the store before the integration is built
and logs what the start found; nothing else uses it until M3a.

Alternative: a crate of its own. Rejected: the record is the driver's, it uses SDK types, and
ADR 0008 keeps crates for rebuilt libraries.

### D2 The own file is `devices.json`

The SDK's store keeps a bare JSON array of objects with an `id`, the same shape as the Python
`config.json`. Opening the store on `config.json` would read the Python file as the driver's
own and overwrite it at the first change, against "The files of the Python driver are left
unchanged" and the downgrade. The file is `devices.json` in the configuration directory, the
name of the SDK's examples. The Python driver never reads it, and a Python first setup deletes
only `*.pem` and `config.json`.

Alternatives: `config.json` (rejected, above); a subdirectory (rejected: nothing else to keep
apart; `UC_CONFIG_HOME` is the place the spec names).

### D3 The record and its stored form

One JSON object per TV. Members, all but `id` optional with their default:

| Member | Type | Default | From the Python member |
|---|---|---|---|
| `id` | text, required | — | `id`, unchanged (the entity identifiers derive from it) |
| `name` | text | the `id` | `name` |
| `address` | text | empty: M3a searches by identifier | `address` |
| `manufacturer` | text | empty | `manufacturer` |
| `model` | text | empty | `model` |
| `needs_pairing` | bool | `false` | `auth_error` |
| `cast_media_info` | bool | `false` | `use_chromecast` |
| `cast_volume` | bool | `false` | `use_chromecast_volume` |
| `volume_step` | whole number 1–50 | 10 | `volume_step` |
| `internet_metadata` | bool | `false` | `use_external_metadata` |
| `voice` | bool | `false` | `use_voice` |
| `identity` | object `{certificate, key}`, PEM text each, or absent | absent | the two PEM files (D6) |
| `python_files` | list of file names | empty | the names of the PEM files the identity was read from (D14); not shown in the setup |

Rules for every version that follows (the contract of "A backup of another version of the
driver can be restored"):

- A member is only added, with a default. Its type and meaning never change; a new meaning
  gets a new name. Removing a member means leaving it unread, not reusing its name.
- **Members the version does not know are kept**: `#[serde(flatten)]` into a JSON map that is
  written back unchanged. A downgrade within the Rust driver, a change of the address, and an
  upgrade again keep a newer option.
- A `volume_step` outside 1–50 reads as 10, in the own file, in a backup and in the import, as
  the Python driver did for 0 (`src/config.py:168`). The setup refuses such a value anyway.
- No `deny_unknown_fields`, no version number. The file of the SDK is a bare array, so there is
  no place for a file version; a version per record would only tell what the rules above
  already make unnecessary, and an older driver could not do more with it than ignore it.

Member names are new, not the Python ones: `auth_error` is the mark and `use_chromecast` is
media information only; the import maps them once (D6). Keeping the Python names would make a
Python `config.json` pass as a backup on the restore page, without identities, which helps
nobody.

`Debug` of `StoredIdentity` prints neither certificate nor key; the record is never logged as a
whole.

Alternatives: options nested in an object (rejected: a second level of unknown members to keep,
for no reader that needs it); strict parsing of the own file (rejected: one wrong value would
set aside every TV, D7).

### D4 The identity is PEM text in the record, as it was read

`identity.certificate` and `identity.key` hold the PEM text the identity was read or generated
with: PKCS#1 from the Python driver stays PKCS#1; a pairing in M4 stores the PKCS#8 text of
`GeneratedIdentity`. `StoredIdentity::load()` turns it into the protocol crate's `Identity`
when a connection needs it.

- **Validated at the import and at use, not when the file is read.** The import checks each
  identity with `Identity::from_pem` (D6). The own file and a restored backup are read without
  that check: a broken identity must not make the whole file unreadable (all TVs set aside) or
  a restore fail with a line and column the user cannot act on. A TV whose identity does not
  load is treated by M3a like a TV without one: no connection attempt, marked as needing
  pairing (D9).
- An identity is optional: a TV imported without usable files, or restored from a backup
  without one, is stored without it and needs pairing.

Alternatives: base64 DER (rejected: both producers write PEM and `from_pem` reads it; PEM is
recognisable in a backup); keeping PEM files next to the record (rejected by Q6: the backup
would not carry the pairing); encrypting the key (rejected: the Remote has no key store, the
key would sit next to the file).

### D5 The start: own file, import, or a file set aside

`TvStore::open(config_dir)` runs once in `main`, before the integration is bound, so no setup
can run during it:

| `devices.json` | `config.json` | What happens |
|---|---|---|
| readable | any | The own list. No import, also when it is empty. |
| damaged content (`ConfigError::Format`) | any | Set aside (D7), then `[]` stored at once, start without TVs. No import. |
| cannot be read (`ConfigError::Io`) | any | Set aside as above. If the rename fails as well, the driver stops with an error that names the file (FMA). |
| absent | absent | Empty list, nothing written. |
| absent | present and readable | Import (D6): all imported TVs in one `replace`, one write. |
| absent | damaged | Nothing imported, nothing written, the reason logged; the next start tries again. |

The trigger is the absence of the own file, not an empty list: the SDK stores `[]` when every
TV is removed or the configuration is reset (`devices.rs:293-295`), so the import runs only
until the driver has stored once. That is the MODIFIED requirement. A `devices.json.tmp`
left by a crash before the first rename counts as absent; the import is repeated, which is the
same result.

The trigger does not look at the driver identifier. Which directory the driver gets was
confirmed by the maintainers on 2026-12-17:
- **Built-in driver:** the firmware keeps the configuration directory when it replaces the Python
  driver by the Rust one, so the import finds the Python files.
- **Custom archive:** the directory is kept only when the archive is installed as an **update**
  of the custom Python driver with the **same driver identifier**. A new installation, or another
  identifier such as the pre-release `androidtv_rs`, gets a new directory without `config.json`:
  nothing is imported and the TVs are paired again. The release notes say how to update.

A failed write of the import (a full disk) leaves `devices.json` absent: the driver starts
without TVs, logs it, and imports again at the next start.

Alternatives: import while the list is empty (rejected: the TVs return after the user removed
them all); a marker file (rejected: the own file is the marker); import again after a set-aside
(rejected: "imported once", D-DC-8 asks for a start without TVs, and the import could bring
back an identity that was replaced by a later pairing; the user's way back is a backup).

### D6 The import of the Python configuration

Reading only: every file is opened read-only, nothing in the directory is renamed, written or
deleted but `devices.json`.

1. **`config.json`**, at most 64 KiB. Parsed as JSON into an untyped value, so that one bad
   member does not lose the TV. Not JSON, not an array, or too large: the list is damaged,
   nothing is imported ("A damaged device list of the Python driver is not imported").
2. **Each element.** Not an object, or no non-empty text `id`: left out and logged with its
   position. Each known member is read with its type; a wrong type takes the default and is
   logged by member name. `volume_step` accepts a whole number, also written as `5.0`; outside
   1–50 it is 10. Unknown members (`backoff_*`) are ignored, not kept: they are the Python
   driver's, not values of a later Rust version. An `id` twice keeps the first, as the SDK does.
3. **The identity of a TV**: `androidtv_<id>_remote_cert.pem` and `…_key.pem`, each at most
   16 KiB, both present and accepted by `Identity::from_pem`. Otherwise, for the first TV of the
   list without its own pair, the shared `androidtv_remote_cert.pem` and `…_key.pem` under the
   same checks; Python 0.5.0 renamed them to that same TV (`src/config.py:304-306`,
   `:362-374`). A TV left without an identity is imported with `needs_pairing` set.
4. **Store**: one `replace` with all TVs. An empty result (an empty array, or every element left
   out) stores nothing.
5. **Log**: one line with the number of TVs imported and the identifiers of those without an
   identity; one line per element or member left out or replaced. Never a value, a PEM text or
   the content of a damaged file. The error of `serde_json` is reduced to line and column, as the
   SDK does, because its text can quote the value.

### D7 A damaged own file is kept apart

The file is renamed in the configuration directory to
`devices.json.damaged-<UTC time, YYYYMMDDTHHMMSSZ>` (a counter is added if the name exists),
keeping its mode `0600`. At most three such files are kept: before a fourth, the oldest is
removed. Then `[]` is stored, so the next start finds a readable list and neither sets aside nor
imports. The log names the file it was renamed to and the position of the problem.

D-DC-8 decided this is the driver's work: the SDK reports the error and leaves the decision to
the driver. A user cannot reach the files on the Remote; the kept file is for support, the
user's way back is a backup restored in the setup.

Alternatives: one fixed name (rejected: a second damage would overwrite the first or not be
kept); unbounded (rejected: every start after a damage would add none, but a disk that damages
every write would fill the directory).

### D8 What is written when

| Change | By | How |
|---|---|---|
| TV added, configured, paired again, removed; reset; restore | the SDK's standard flow (M4) | the flow's own writes, with `merge` (D10) for a stored TV |
| New address | M3a | `set_address` (D9), in place |
| Mark "needs pairing" set or removed | M3a | `mark_needs_pairing`, `clear_needs_pairing` (D9), in place, only for the identity that was used |
| Manufacturer, model, voice support completed | M3a | `complete_device_info` (D9), in place, only while the manufacturer is empty |
| Import | start | one `replace` (D5) |
| Set-aside | start | `[]` (D7) |

The SDK writes nothing when the list does not change (`devices.rs:398-400`); an address learned
again or a mark set twice costs no write. A write that fails returns `ConfigError` and leaves the
list as it was; the caller logs it and goes on.

### D9 The API for M3a, M3c and M4

```rust
pub struct TvStore { /* DeviceStore<Tv> */ }          // cheap to clone, the same list

impl TvStore {
    pub async fn open(config_dir: &Path) -> Result<(TvStore, Opened), StoreError>;
    pub fn devices(&self) -> &DeviceStore<Tv>;            // for DeviceSetupFlow::new (M4)
    pub fn changes(&self) -> DeviceChanges<Tv>;           // Added for each stored TV first
    pub fn get(&self, id: &str) -> Option<Tv>;
    pub fn all(&self) -> Vec<Tv>;

    pub async fn set_address(&self, id: &str, address: &str) -> Result<bool, ConfigError>;
    /// Sets the mark only if the stored identity is still `used`.
    pub async fn mark_needs_pairing(&self, id: &str, used: Option<&StoredIdentity>)
        -> Result<bool, ConfigError>;
    /// Removes the mark only if the stored identity is still `used`.
    pub async fn clear_needs_pairing(&self, id: &str, used: &StoredIdentity)
        -> Result<bool, ConfigError>;
    /// Only while the stored manufacturer is empty; `voice: Some(false)` turns voice off.
    pub async fn complete_device_info(&self, id: &str, info: DeviceInfo)
        -> Result<bool, ConfigError>;
}

impl Tv {
    pub fn id(&self) -> &str;  pub fn name(&self) -> &str;  pub fn address(&self) -> &str;
    pub fn manufacturer(&self) -> &str;  pub fn model(&self) -> &str;
    pub fn needs_pairing(&self) -> bool;
    pub fn options(&self) -> &Options;                    // the five options
    pub fn identity(&self) -> Option<&StoredIdentity>;
    pub fn changed(&self, old: &Tv) -> Changed;           // D11
    pub fn merge(before: Option<&Tv>, stored: &Tv, edited: Tv) -> Tv;  // D10, for M4
}

impl StoredIdentity {
    pub fn new(certificate_pem: String, key_pem: String) -> Self;     // M4, after pairing
    pub fn load(&self) -> Result<androidtv_remote::identity::Identity, IdentityError>;
}
```

`Tv` implements the SDK's `DeviceConfig`: `id`, `name`, and `matches`, which compares
identifiers without regard to case and to `:` or `-`, so that a TV found by M4 with its
address written another way is still recognised as configured (D-DS-3). The stored `id` itself
is never rewritten.

`Opened` tells `main` what the start did (own list, imported with counts, set aside with the
name, empty) for the log; nothing else depends on it.

**Why the mark is tied to the identity.** M3a learns that the TV rejected an identity some time
after it read the record. If the user paired the TV again meanwhile, the new identity is stored
and the mark must not be set for it. `update` runs on the device as it is stored, so the
comparison is exact. The same holds for removing the mark after a connection with an identity
that was replaced since.

**What M3a needs from M3b, and gets:**

- the record of a TV at the start and on every change, with `Changed` to decide whether to
  connect again (address or identity) or only to pass on options and names;
- the identity to connect with, and the rule that a missing or unloadable identity means
  "needs pairing" without an attempt; M3a sets the mark with `mark_needs_pairing(id, None)` or
  with the identity that did not load;
- an empty address means "search by identifier";
- in-place updates for address, mark and device information that never overwrite a setup that
  stored meanwhile;
- write errors as `ConfigError`, never a panic.

**What M3a decides, not M3b:** when the mark is set and removed, when an address counts as
found, when the device information is asked for, and what a failed write changes in the
machine (nothing: the next event writes again).

### D10 `merge` for the setup (M4)

`Tv::merge(before, stored, edited)` keeps what the running driver stored during a setup:

- **Address, manufacturer, model**: `edited` where the setup changed it against `before`, else
  `stored`.
- **Mark**: if `edited` has another identity than `stored`, the mark of `edited` (a new pairing
  starts without mark); else as the address.
- **Name, options, identity**: `edited`; the setup owns them.
- **The names of the Python files** (D14): `stored` while `edited` has the stored identity, else
  `edited` (a new pairing has none).
- **Unknown members**: `stored`, with those of `edited` over them.

The SDK calls `merge` for a configured TV after the settings pages, an own action ("pair
again") and a pairing in a reset; not for a restore (`mod.rs:327-328`).

### D11 What changed, for the followers of the store

`Tv::changed(&self, old) -> Changed` with flags: `connection` (address or identity), `mark`,
`device_info` (manufacturer, model), `entities` (name, options). M3a connects again only on
`connection`; M3c redefines entities on `entities` and `device_info` (the profile depends on
manufacturer and model). Its own updates come back through `changes()` as well; the flags let it
see that only the mark or the address it stored changed.

### D12 Secrets

- The file is written `0600` by the SDK; the record is never logged; `StoredIdentity` has a
  redacting `Debug`; errors carry positions and identifiers, not values.
- **The backup text holds the private keys.** M3b states no requirement for the warning: the
  warning is a text of the setup's backup page. Since the SDK at `54b7799`
  (integration-rust-sdk#168, change `sdk-update` D5), the SDK's own `setup.devices.backup.note`
  says in all its catalogs that the text can contain credentials such as pairing keys and is to
  be kept private, so M4 keeps the SDK's note and needs no override; it adds the warning to the
  docs, as Q6 and D-DC-1 assign to it. No window without the warning: the backup page exists only
  from M4 on.
- The Python PEM files stay on disk after the import, for a downgrade, until no TV uses them any
  more (D14).

### D14 Deleting a Python file when no TV uses it any more

Decided by the maintainers on 2026-12-17, the rule settled on the same day (option B of #224):
**a Python identity file is deleted as soon as no configured TV uses it any more; `config.json`
is deleted together with the last one.** A TV uses a file while its stored identity is still the
one read from it.

- **Why this rule and not "as the Python driver did".** The Python driver deleted a TV's two PEM
  files with the TV and, on a reset, `config.json` and every PEM file (`src/config.py:189-236`).
  The SDK does not tell the driver about a reset: its reset is a first setup that stores the newly
  paired TVs in place of all others in one write (`setup/devices/runner.rs:826`, `:844`,
  `replace_merged`), the store reports only `Added`, `Updated` and `Removed`, and `DeviceSetup` has
  no callback for it. The list never becomes empty in a reset, so "on a reset" cannot be seen. The
  rule above needs no such signal and covers the three cases with one: removing a TV, pairing it
  again, and a reset (its removed TVs and its TVs paired again).
- **What is remembered:** the import records, per TV, the names of the Python files its identity
  came from, in a member of the record (`python_files`, never shown, carried by the backup like
  any member). A TV's own files are recorded whenever they exist, also when they do not load; the
  shared pair of the single-device forms only for the TV that takes it. A TV paired in the Rust
  driver has none.
- **The record lists only the files of its current identity.** Changing the identity of a `Tv`
  (`set_identity` with another one) drops its `python_files`; `merge` (D10) keeps the stored
  `python_files` only while the setup's identity is the stored one. The SDK calls `merge` for a
  TV paired again, also in a reset (`replace_merged`), so a new pairing stores the TV without the
  names.
- **When files are deleted** (the store's changes): on `Removed`, the TV's recorded files; on
  `Updated`, the files the old record lists and the new one does not. Of those, each file that no
  stored TV lists is deleted. When afterwards no stored TV lists a file any more, `config.json`
  and the remaining files of the Python driver's own names (`androidtv_*_remote_cert.pem`,
  `androidtv_*_remote_key.pem`, `androidtv_remote_cert.pem`, `androidtv_remote_key.pem`) are
  deleted. A change that releases no file deletes nothing: removing a TV paired in the Rust driver
  never touches the Python files. Unlike the Python driver's reset, no other `*.pem` of the
  directory is touched.
- **Only exact names** in the configuration directory, and a recorded name only if it is one of
  those names (a backup can carry any text); a symbolic link is removed as a link, never followed.
  A file that is already gone is fine; a file that cannot be deleted is logged with its name and
  the error kind and left (nothing retries it; the start does not fail).
- **Why not keep them:** they hold private keys that no TV uses any more; the Python driver did not
  keep them either. **Why not earlier:** a file still in use keeps the downgrade to the Python
  driver working for that TV.
- A downgrade after a removal or a new pairing finds that TV in `config.json` without identity
  files; the Python driver then asks to pair it. After the last file is gone it finds nothing.
- An import whose TVs had no identity files records none, so `config.json` is then never deleted
  by this rule. Accepted: it holds no secret.

### D13 Fixtures and tests

`crates/intg-androidtv/tests/fixtures/python/<form>/`, invented data, one directory per form:

| Fixture | Content |
|---|---|
| `v0.4-single` | `[{"id","name","address"}]`, the two shared PEM files |
| `v0.5-profiles` | + `manufacturer`, `model`, `auth_error`; per-TV files; two TVs, one marked |
| `v0.7-cast` | + `use_chromecast`, `use_external_metadata` |
| `v0.7.3-volume` | + `use_chromecast_volume`, `volume_step` (one written `5.0`) |
| `v0.10-voice` | the full form of the spec scenario "Import of one TV", plus a second TV |
| `leftover-shared` | per-TV files and leftover shared files (D-DC-4): the TV keeps its own |
| `two-without-identity` | two TVs without own files plus shared files (ADDED scenario) |
| `missing-and-broken` | a TV without files, a TV with an empty key file |
| `odd-entries` | an element without `id`, a number as element, `volume_step: "5"`, `backoff_max` |
| `damaged` | `config.json` cut off in the middle |

The identities are generated for the fixtures only, PKCS#1 as the Python driver wrote them, with
the commands in the fixtures' `README.md` (`openssl req -x509 -newkey rsa:2048 -nodes … -subj
"/CN=fixture"`, then `openssl rsa -traditional`). Never an identity from a real installation.

Each fixture test copies the directory to a fresh temporary directory (a small helper as the
SDK's `TestDir`, no new dependency), runs `TvStore::open`, compares the records, checks that each
identity loads, and checks that every Python file is byte for byte unchanged and the only new
file is `devices.json` (mode `0600`). A second `open` checks "Second start", "All TVs removed"
and "Damaged own configuration". One test connects with an identity imported from
`v0.10-voice` to the simulated TV of the workspace crate `fake-tv` (`SimulatedTv`), which M2's
test support became; the session becomes ready without a pairing.

`tests/backup.rs` drives the SDK's standard flow with `SetupScript` and a test `DeviceSetup`
that only stores: backup of two TVs with identities, restore of that text, restore of a text
from an "earlier version" (members missing) and from a "later version" (an unknown member that
survives a following `set_address`).

### Bounds

| What | Bound | When exceeded |
|---|---|---|
| `config.json` read for the import | 64 KiB (a TV is about 330 bytes) | Damaged: nothing imported, logged |
| One PEM file of the import | 16 KiB (a 2048-bit certificate is about 1.1 KB, its key 1.7 KB) | No identity from it: the TV is imported needing pairing |
| Files kept apart | 3 | The oldest is removed |
| The own file | No bound of the driver; the SDK reads it whole | Accepted (SDK gaps) |
| Size of a TV in the backup | About 3.5 KB with identity | 256 KiB per message: about 70 TVs fit in a backup page. M4 decides whether the setup limits the number of TVs |

No queue, timer or retry is added. The import reads local files only; it never waits for a TV
(D-DC-5).

### What the SDK does not provide

| Gap | Resolution |
|---|---|
| Setting a damaged file aside | Done by the driver, as D-DC-8 decided. A helper in the SDK could serve other drivers; a suggestion, not needed. |
| A check of a restored backup by the driver (`DeviceSetup` has no hook) | Resolved by the SDK at `54b7799`: `DeviceSetup::check_restore` (integration-rust-sdk#167). The store's `check_backup` refuses a backup whose identity does not load (change `sdk-update` D4); M4 plugs it in. Lenient reading and normalisation (D3, D4) stay. |
| The backup note does not warn that a backup can hold credentials | Resolved by the SDK at `54b7799` (integration-rust-sdk#168): its note warns; M4 needs no override (D12). |
| No size limit when the store reads its file | Accepted: the file is written by the driver or by a restore that passed the 256 KiB message limit. Maintainer decision asked in review. |
| No way to get an empty store when the file cannot be read | Not needed: the driver sets the file aside and opens again (D5, D7). |

## Risks / Trade-offs

Failure Mode Analysis (files written to the configuration directory, pairing identities):

- [Power loss while the import stores] → One `replace`; the SDK's write is atomic. Either no
  `devices.json` (the import runs again) or the complete one.
- [Power loss while the driver stores an address or the mark] → Atomic write; the old or the new
  list.
- [The import writes to `config.json` or a PEM file by mistake] → The own file has another name
  (D2); the import opens files read-only; the fixture tests compare every Python file byte for
  byte after the import.
- [The import runs again after the user removed all TVs] → The trigger is the absence of the own
  file (D5); test "All TVs removed".
- [`devices.json` damaged] → Set aside, `[]` stored, start without TVs, logged (D7); the Python
  list is not imported again.
- [`devices.json` cannot be read and cannot be renamed] → The driver stops with an error naming
  the file. Starting without TVs would let a setup fail at its first write or, worse, overwrite
  a file that was only unreadable for a moment. A directory that refuses reading and renaming
  holds no configuration; the requirement "A damaged configuration does not stop the driver"
  covers a file that can be moved aside. Reviewers: confirm.
- [A crash between set-aside and the store of `[]`] → Next start: own file absent, so the import
  could run. Accepted: the window is a rename and one write; the result is the Python
  configuration of the upgrade, which is what an upgrade gives anyway. Logged.
- [A PEM file of the Python driver is unreadable or does not match] → `from_pem` fails: the TV is
  imported needing pairing, keeps its entities. A key that parses but does not belong to the
  certificate passes `from_pem` and fails at the TLS handshake; how M3a classifies that is
  M2's end reason (Open Questions).
- [The shared single-device files are leftovers of an aborted pairing (D-DC-4)] → Used only for
  the first TV without own files; a wrong identity is rejected by the TV and the TV is marked
  (M3a); the same outcome as no identity.
- [Two TVs in `config.json` with the same `id`] → The first is kept, a warning names the id.
- [A huge or hostile `config.json` or PEM file] → 64 KiB and 16 KiB bounds; parsed into memory
  once at the start; the content never reaches the log.
- [A private key in the log] → Redacting `Debug`; no logging of records; the error text of
  `serde_json` reduced to a position; a test captures the log of an import with a damaged
  member and searches it for PEM markers and the member's value.
- [Secrets in the backup] → The SDK's note warns (D12); M4's docs repeat it. The backup is shown
  only in the advanced setup.
- [A downgrade to Python, changes there, an upgrade again] → The Rust driver keeps its own file;
  changes made in Python are lost to it. A TV paired again in Python has a new identity; the
  Rust driver's old one is then rejected (#39), the TV is marked and paired again. Stated in
  the release notes of the cutover (M8).
- [A restore of a backup with a broken identity] → The store's `check_backup` refuses it through
  the SDK's `check_restore` once M4 plugs it in (change `sdk-update` D4), naming the TV; nothing
  is replaced. Until M4, no restore exists.
- [A newer member kept by an older version has a value the newer version no longer accepts] →
  The rules of D3 forbid changing a member's type or meaning.
- [The setup and M3a write the same TV at once] → The SDK serialises writes; updates in place
  and `merge` work on the stored device; the mark is tied to the identity (D9).
- Trade-off: keeping unknown members means a record can carry data no version reads any more.
  Accepted; it is small and the alternative loses user settings on a downgrade.
- Trade-off: the Python PEM files, with their private keys, stay after the import until no TV
  uses them any more (rollback; D14).

## Migration Plan

Nothing of an existing installation is changed but the new `devices.json`. Order: M3b can be
implemented on `rust` as it is; it uses `Identity::from_pem`, which M2 (#216) keeps. If #216 is
merged first, M3b builds on it unchanged.

Rollback: reverting the pull request. A `devices.json` left behind is ignored by the Python
driver; a later Rust version reads it.

Verification target:
- **Unit tests**: record defaults, normalisation, unknown members kept, redacting `Debug`,
  `merge`, `Changed`, `matches`, the import's pure part, the start table of D5, set-aside naming
  and the limit of three, the in-place updates with the identity condition.
- **Fixture tests**: each historic form (D13), files unchanged, second start, all TVs removed,
  damaged own file, damaged Python file.
- **SDK setup tests**: backup and restore round trips with `SetupScript` (D13).
- **The SDK's test client**: none needed in M3b; the driver has no entities yet. M3a and M3c drive
  the imported TVs through it.
- **Device checks, later**: the upgrade of a Remote with the Python driver 0.10.1 and paired TVs
  (SHIELD, onn, Chromecast) to a release candidate under the real identifier, which is the RC
  test of gate G2 (Q15). It needs M3a, M3c and M4; M3b lists it and does not run it.

## Open Questions

- Resolved on 2026-12-17: a Python file is deleted when no TV uses it any more (D14); the
  firmware keeps the built-in driver's directory, and a custom archive gets it on an update with
  the same identifier (D5); a key that does not belong to its certificate is refused by
  `Identity::from_pem` since #216, so such an identity is imported as needing pairing.
- **SDK issues**, filed: integration-rust-sdk#167 (a check of a backup before it is restored) and
  integration-rust-sdk#168 (the backup note does not say that a backup can hold credentials).
  Neither blocks M3b. Both are resolved in the SDK at `54b7799`, which the change `sdk-update`
  pins.

## Deviations found while implementing

Found while implementing tasks 1.2 to 6.3 (branch `impl/m3b`), against the SDK at `b4295f0`.

**Did not fit, decided by the maintainers:**

- **The spec scenario "Reset" was not met by the first rule of D14** ("all files when the list
  becomes empty"). The SDK's reset is a first setup that stores the newly paired TVs in place of
  all others in one write (`setup/devices/runner.rs:826`, `:844`, `replace_merged`); the list
  never becomes empty and the driver is not told that it was a reset (no hook in `DeviceSetup`,
  the store reports only `Added`, `Updated`, `Removed`). After a reset, `config.json`, the shared
  pair and the files of a TV paired again stayed. **Decided on 2026-12-17 (option B of #224):** a
  Python key file is deleted as soon as no configured TV uses it any more, `config.json` together
  with the last one. D14, the requirement "The files of the Python driver are kept while a TV uses
  them" and task 5.3 were rewritten to it; the scenarios "A removed TV", "A TV paired again",
  "Reset" (through the SDK's real reset with the SDK's test client) and "A TV added in the Rust
  driver" are met and tested.

**Decided while implementing, within the design:**

- **The backup tests use the SDK's test client, not `SetupScript`** (D13, task 6.3). `SetupScript`
  records the ids of a page's fields but not their values, so the text of the backup page cannot
  be read with it. `tests/backup.rs` runs the standard flow through `RemoteSimulator` and reads
  `uc.config` from `driver_setup_change`, as the Remote gets it.
- **Task 6.4 is not done.** The simulated TV is still a test file of the protocol crate
  (`crates/androidtv-remote/tests/fake_tv.rs`), not usable from the driver crate without copying
  it; M3a moves it into a crate. Until then the protocol crate's own test
  `an_identity_stored_by_the_python_driver_connects` covers the PKCS#1 key form.
- **Which files a TV records** (D6, D14): a TV's own identity files whenever they exist, also when
  they do not load (the Python driver deleted them with the TV as well); the shared pair only for
  the TV that takes it. They are dropped from the record when its identity changes (D14, D10).
- **Only names of the Python driver are deleted, only plain file names are read** (D6, D14).
  `python_files` travels in a backup, so a restored text could name any file: a recorded name is
  deleted only if it is `androidtv_<id>_remote_cert.pem`, `…_key.pem` or one of the shared pair,
  without a directory. A TV identifier that would put a directory into an identity file name
  reads no file at the import.
- **Lenient reading of the own file** (D3): a member of the wrong type takes its default and is
  not kept as an unknown member (it would be written twice); an `identity` without both texts is
  absent; an empty `name` reads as the identifier, like a missing one. Only a missing `id`, or one
  that is not a text, makes the file unreadable.
- **The empty list after a set-aside is stored with `ConfigStore::store`** (D7). `DeviceStore`
  writes nothing when the list does not change, and an empty store replaced by an empty list does
  not change; `ConfigStore` is the SDK's own atomic write of the same file.
- **The own file that can neither be read nor renamed stops the driver also when its content is
  damaged** (`ConfigError::Format`), not only for `ConfigError::Io` (D5 table): storing the empty
  list would replace the damaged file the set-aside was to keep.
- **The deletion of D14 runs in a task that holds a clone of the device store** for as long as
  the driver runs, to tell which files the stored TVs still list. `DeviceChanges::next`
  therefore never returns `None` while the driver runs.
- **The tests capture the log with a minimal `tracing` subscriber** of their own, instead of a
  dependency on `tracing-subscriber` for the driver crate.
- **The CSA's references to the protocol crate moved**: `Identity::from_pem` is at
  `crates/androidtv-remote/src/identity.rs:123` and `generate` at `:76`; since #216 `from_pem`
  refuses a key that does not belong to its certificate (as Open Questions says). The references
  into the SDK are unchanged.

**The API of D9 as built.** The names and signatures of D9 are kept. Added: `Tv::new(id)`, the
setters `set_name`, `set_address`, `set_manufacturer`, `set_model`, `set_needs_pairing`,
`options_mut`, `set_identity`, and `Tv::python_files()`; `Options` with the public flags
`cast_media_info`, `cast_volume`, `internet_metadata`, `voice` and `volume_step()` /
`set_volume_step()` (outside 1–50 it becomes 10); `Changed::any()`; `DeviceInfo { manufacturer,
model, voice: Option<bool> }`; `StoreError::path()`; the constants `FILE_NAME`,
`DEFAULT_VOLUME_STEP`, `VOLUME_STEPS`. `IdentityError` is the protocol crate's `Error`. The
`bool` of the in-place updates means "the stored TV changed" (false for an unknown identifier, an
unchanged value, or an identity that is no longer stored). `Opened` is `#[non_exhaustive]`; a
damaged Python list and a failed write of the import give `Opened::Empty`.
