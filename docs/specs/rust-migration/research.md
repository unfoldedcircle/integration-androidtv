# Rust migration — research findings (2026-12-15)

Condensed from five research passes. Companion to [`PLAN.md`](PLAN.md). Facts unless
marked *(inferred)*. Limits of each pass are stated so nothing is taken as more
certain than it is. Refs: `#n` = issue, `PR n` = pull request in
`unfoldedcircle/integration-androidtv`; `T#n` = `feature-and-bug-tracker`.

---

## 1. Python driver 0.10.1 — behavioural inventory

Read: all of `src/`, `tests/`, `docs/`, `_issues/`, profiles, workflows. No tests run.

### 1.1 Corrections to common assumptions

- **No backup/restore** exists in the setup flow.
- **`connection_fsm.py` is not wired in.** Nothing imports it; `tv.py` runs the old
  `DeviceState` logic. Spec 001 phase 1 (pure FSM + 33 tests) shipped in 0.10.0;
  phases 2–3 are not implemented (PR 155 open).
- `requests` is listed but unused. `zeroconf` is used but only a transitive dependency.
- The remote entity is commented out. `send_text` is unused.

### 1.2 Behaviour

**Driver events.** Remote `CONNECT`/`EXIT_STANDBY` → connect all devices;
`DISCONNECT`/`ENTER_STANDBY` → disconnect all. Subscribe connects the device;
unsubscribe disconnects devices with no remaining entity. Device `CONNECTED` → entities
UNAVAILABLE→UNKNOWN, `auth_error` cleared. `DISCONNECTED`/`AUTH_ERROR` → UNAVAILABLE
(`auth_error` persisted). `IP_ADDRESS_CHANGED` → address persisted.

**Discovery.** `_androidtvremote2._tcp.local.` only, fixed 10 s browse, no dedupe.

**Setup flow.**
- First screen (from `driver.json`): info label, en/de/fr.
- Non-reconfigure setup **wipes all devices and every `*.pem`**, then discovery.
- Reconfigure: choose device (label `"[! ]name (id) manufacturer model"`, `!` = auth
  error) and action `add` / `configure` (preselected) / `remove` / `reset`.
- Discovery screen: optional `address` (blank = mDNS). Already-configured devices are
  skipped unless they have `auth_error`.
- Device screen: `choice`, `chromecast`, `chromecast_volume`, `volume_step` (1..50,
  default 10), `external_metadata`, `use_voice` — the checkboxes labelled "Preview feature".
- PIN screen → finish pairing → reconnect to read device info and voice support →
  rename default certs to per-device certs → persist.
- Errors: auth → `AUTHORIZATION_ERROR`, timeout → `TIMEOUT`, else `CONNECTION_REFUSED`.
- Constraint (PR 68): user-input screens time out after 3 min, the flow after 5 min.

**Entities.**
- `media_player`: **entity id = bare device id (MAC without colons)**, class TV,
  features and simple commands from the device profile. `on`/`off` send POWER only if
  the state differs (protocol has toggle only). `volume` and `seek` are Cast-only.
- `voice_assistant.<id>`: only if `use_voice` and the device supports voice.
  Audio config 1 channel / 8000 Hz / I16.

**Profiles** (`config/profiles/*.json`): `{description, manufacturer, model, features,
simple_commands, command_map: {cmd: {keycode, action?}}}`. Case-insensitive prefix
match on manufacturer then model, first match wins, `"default"` replaces the built-in.
Resolution: profile map → built-in table → literal `KEYCODE_*` → numeric.
Actions: SHORT, DOUBLE_CLICK, LONG (start, 0.8 s, end), BEGIN, END.
Shipped: default, Google Chromecast, NVIDIA SHIELD, onn, TPV, SEI Robotics (Dune).

**Apps.** 31 hard-coded friendly names → launch URL / `market://launch?id=`; this is
also the source list. Package-id → name maps; 4 homescreen and 2 standby package ids
hard-coded. `select_source` accepts name, input key name, or raw id/deep link.

**State from the TV.** Homescreen/standby app → clear media, state ON/STANDBY; any
other app → state PLAYING. `is_on` callbacks override to ON/OFF. Volume = raw device
level.

**Cast (optional).** Same host, port 8009. Title, artist, album, duration, position
(throttled to 30 s), artwork passed as URL (Plex transcode URLs rewritten to ≤ 480 px),
seek, absolute and step volume.

**External metadata (optional).** Play Store title + icon; icon resized to 240×240 PNG,
cached on disk without expiry; no negative cache.

**Images.** No HTTP server. App icons and the homescreen icon are sent as
`data:image/png;base64,…`; Cast artwork as a remote URL.

**Voice.** `voice_start` → send KEYCODE_SEARCH, wait ≤ 2 s for the TV's voice-begin →
READY/ERROR event. The whole utterance is **buffered**, 4096 zero bytes appended, sent
at once (library splits into ≤ 20 KB chunks, pads < 8 KB chunks). True streaming was
disabled as unreliable.

**Connection (live code).** Connect loop with 10 s timeout; backoff 0.5 s × 1.5, cap
30 s, minus attempt duration; every 10th failure runs a 10 s mDNS rediscovery **by
name**. After connect, the library owns reconnection (0.1 s doubling to 30 s, 16 s idle
watchdog). Commands while not live → SERVICE_UNAVAILABLE; auth problem → CONFLICT; bad
keycode → BAD_REQUEST.

**Environment.** `UC_CONFIG_HOME`, `UC_DATA_HOME`, `UC_CLIENT_NAME` (cert CN / client
name, default short hostname), `UC_LOG_LEVEL`, `INVOCATION_ID` (journald format); via
ucapi: `UC_INTEGRATION_INTERFACE`, `UC_INTEGRATION_HTTP_PORT`,
`UC_DISABLE_MDNS_PUBLISH`, `UC_MDNS_LOCAL_HOSTNAME`.

### 1.3 On-disk formats (upgrade contract)

- `$UC_CONFIG_HOME/config.json` — JSON array:
  ```json
  [{"id":"AABBCCDDEEFF","name":"…","address":"<ip>","manufacturer":"Google","model":"Chromecast HD",
    "auth_error":false,"use_external_metadata":false,"use_chromecast":true,
    "use_chromecast_volume":false,"volume_step":10,"use_voice":true}]
  ```
  Missing keys default (`""`, `false`, `10`); older files lack `manufacturer` and later
  keys; unknown keys must be tolerated.
- Client identity, same directory: `androidtv_<id>_remote_cert.pem`,
  `androidtv_<id>_remote_key.pem`; legacy/pre-pairing `androidtv_remote_{cert,key}.pem`.
  Self-signed RSA-2048, SHA-256, CN+SAN = client name; key is unencrypted **PKCS#1**.
  A pairing is only valid with the original cert and key.
- `$UC_CONFIG_HOME/profiles/*.json`, `$UC_CONFIG_HOME/icons/androidtv.png`.
- `$UC_DATA_HOME/external_cache/app_metadata.json` and `…/icons/<package>.png` (disposable).
- Release archive: `bin/driver`, `driver.json`, `config/`, `LICENSE`, `version.txt`.

### 1.4 Known defects and quirks in the current tree

- Every transport blip emits DISCONNECTED → UI flicker to unavailable.
- Library maps any SSL error to "invalid auth" → spurious terminal auth error (spec F10);
  reconnect task can die silently (F11).
- `volume`/`seek` with missing params raise; `volume_set` needs Cast even if Cast volume
  is off; `volume_level` returns 0 instead of unknown; key volume not normalised.
- Every non-launcher app reported as PLAYING.
- Built-in default profile has VOLUME, shipped `default.json` (which replaces it) has not.
- Reconfigure drops the configured entities and does not reconnect until the next
  subscribe *(inferred)*.
- `migrate()` always resets `use_external_metadata` to false; leftover default certs
  trigger migration on every start; manual-IP probe connection is never closed.
- After setup all entities show "off" until refreshed (`_issues/open_issues.md`).
- Two different defaults for `UC_CONFIG_HOME` in the code base.
- Driver id: `driver.json` `androidtv`; README names the embedded one
  `uc_androidtv_driver`; CI patches artifacts to `androidtv_custom`.

### 1.5 Existing tests

Entity-id parsing; FSM transition table (33); Plex URL rewrite; profile loading and
command resolution; log masking of data URIs and the UNAVAILABLE→UNKNOWN rule.
Nothing covers `tv.py`, `driver.py`, the setup flow, persistence, discovery or voice.

---

## 2. Issue and PR history

Read: all 58 issues, 74 non-dependabot PRs, 24 tracker issues. Long threads only in
excerpt; Discord and attached logs not accessible.

### 2.1 Requirements already implemented (must survive)

| Area | Requirement | Refs |
|---|---|---|
| Discovery | mDNS or manual IP; re-resolve address after repeated failures | #12, #10, PR 15, 18 |
| Pairing | Client name unique per Remote (else a second Remote invalidates the first) | #39, T#362, PR 36 |
| Pairing | Per-device identity files; detect auth errors, mark device, re-pair without deleting the entity | PR 35, 36, T#603, T#457 |
| Setup | Same options in setup and reconfigure; reconfigure lists the user-given name | PR 73, T#464 |
| Connection | Driver never crashes; backoff deducting attempt time; real status codes; liveness check before send | #2, #7, #11, #28, PR 5, 15, 36 |
| Connection | Single owner of reconnection; "connected" derived from the live transport; no delay after standby | PR 26, 83, 153 |
| Power | Toggle only → check state before sending | T#218 |
| Commands | Full media-player feature set, any `KEYCODE_*` or number as command, digits as `KEYCODE_0..9` | #27, #33, #42, PR 34 |
| Profiles | Data-driven per manufacturer/model; integer keycodes; synthetic long press | #29, #38, #41, #165 |
| Volume | Configurable step; key volume default, Cast volume opt-in | PR 71, 73, #72 |
| Apps | Source accepts name, app id or deep link; optional Play Store lookup, async, cached | #47, #58, PR 51, 60, 67 |
| Media | Artwork as URL, not base64; emit only changes; Plex URL ≤ 480 px; `media_position_updated_at` | PR 62, 99, 115, 123, 124 |
| Voice | Opt-in entity gated on device support; 8 kHz mono PCM, buffered | #87, PR 120 |
| Runtime | `UC_CONFIG_HOME`/`UC_DATA_HOME`; data dir disposable; journald priority prefixes | PR 66, 126, 127 |
| Release | `driver.json` version = tag; custom archive with different driver id | #17, PR 19, 53, 144 |

### 2.2 Maintainer decisions worth preserving

- **Offline first**: core function works without internet; online features optional and cached (#58).
- **Preview features default off**, opt-in per device.
- **No forked libraries in-tree**; **no GPLv3 dependencies** (PR 77).
- Prefer URL rewrite over local image processing or base64 (PR 114).
- Do not patch wake-up network races in the driver; core guarantees a routable network (PR 112).
- ADB acceptable only as a pure implementation without adb server (#49).
- One PR, one concern.

### 2.3 Open and relevant

| Ref | Ask |
|---|---|
| #9 | Translatable setup strings |
| #13 | Expose IME option |
| #40 | Lost connection never reconnects (still open) |
| #48 | Short press dropped after a long-press macro |
| #49, PR 77 | ADB: inputs, audio output, installed apps |
| #50 | User-editable app list |
| #59 | Shield API for installed apps |
| #76, #149 | Stale media info on app switch / home |
| #78 | Apps missing until restart |
| #81 | Artwork retry limit and backoff |
| #91, #98, PR 90 | Remote entity, native press-and-hold (blocked on core) |
| #104, T#719 | Seek |
| #108 | Command arrives before exit-standby → connect on demand |
| #109 | Rediscovery by name swaps identical devices → needs stable id |
| #133 | Shield voice needs two presses |
| #162 | Add an app |
| T#526, T#658, T#808, T#809, T#827 | Shield stops responding; third device fails setup; on-screen keyboard; dictation; vendor buttons |
| PR 155 | FSM phase 2 |
| PR 194 | Strip the bundle (30.7 → 20.1 MiB) |

### 2.4 Protocol limits (not solvable by a rewrite)

Installed-app list; HDMI input switching on most TVs; discrete power; reliable
press-and-hold on Shield; local-playback metadata for Netflix/Prime; field-bound dictation.

**Dominant defect class: reconnection** (#2, #28, #40, #82, #108, T#34, T#283, T#526,
T#603; PRs 5, 15, 16, 26, 36, 83, 112, 153–155).

---

## 3. `integration-rust-sdk` (HEAD `7cbc96b`)

Based on the cookbook, ADRs, specs, changelog and signature greps; the engine core was
not read line by line.

- **Maturity:** 0.1.0, unreleased, no tags seen, README: "under development and not
  ready for use yet". All archived changes dated 2026-12-11…15; breaking changes in the
  last days. Git dependency only (depends on git-only `uc_api` v0.24.0).
- Edition 2024, MSRV 1.92. **Tokio + tokio-tungstenite, no Actix** (ADR 0002).
  Integration API 0.20.1. Features: `logging`, `mdns` (default), `journald`, `tls`, `testing`.
- **Bootstrap:** `Integration::builder(DriverMetadata::from_json(..)).setup(flow).bind().await?`.
- **Entities:** typed `Entity<K>` builders; all kinds incl. MediaPlayer, Remote,
  VoiceAssistant. `EntityHandle::update(..)`; the library owns state, diffs, replays
  after standby.
- **Commands:** `CommandHandler<K>`; serial per device, 10 s deadline → long work must
  be spawned. Typed `CommandError` (400/404/408/409/501/503/500). Remote `stop_send` unsupported.
- **Setup:** own `async fn(SetupContext)` or standard `DeviceSetupFlow` over a
  `DeviceSetup` trait (`discover`, `pair`, `settings_form`, `apply_settings`); the
  library provides menu (configure/add/remove/reset/backup_restore/log_level), pages,
  storage, and **backup/restore** of the `DeviceStore` JSON. Field ids fixed.
- **Lifecycle:** no connect/standby callbacks. `DeviceHandle::wanted()`,
  `set_connection(Disconnected|Connecting|Connected|Unreachable)`, and
  `Supervisor::run(|link| …)` with backoff and `ConnectError::{Unreachable, Unauthorized}`.
- **Config:** `config_dir()`, `data_dir()`, `ConfigStore<T>`, `DeviceStore<T>` with
  change stream; atomic writes.
- **Discovery:** `handle.discovery().find(MdnsQuery::new("_x._tcp"), dur)`; tries
  `avahi-browse` first, then in-process `mdns-sd`.
- **i18n:** `Text` language maps, ICU MessageFormat catalogs, 15 locales shipped.
- **Testing:** `RemoteSimulator`, `SetupScript`.
- **Not provided:** HTTP/image serving; TLS/crypto for device protocols.
- `panic = "abort"` must not be set (panic isolation relies on unwinding).

**OpenSpec in the SDK:** `openspec/config.yaml` (schema `spec-driven-with-adr`, context,
rules), `openspec/schemas/spec-driven-with-adr/`, `openspec/specs/<capability>/spec.md`
(23), `openspec/changes/archive/YYYY-MM-DD-<slug>/{proposal,design,adr,tasks}.md + specs/`,
ADRs in `docs/adr/NNNN-slug.md` (immutable, supersede). CLI
`@fission-ai/openspec@2.4.1` pinned by `tools/openspec-version.py`; CI validates
`--strict`. Skills `/openspec-propose`, `/openspec-apply-change`, `/openspec-archive-change`.
`template/` ships **no** OpenSpec, AGENTS.md, deny.toml, lints or licence headers.

**Template build:** `cross` 0.2.5, `aarch64-unknown-linux-musl`, archive `bin/driver` +
`driver.json`; version from `Cargo.toml` (≤ 20 chars), `driver.json` version empty; no
tag check.

**Fit questions for this driver:** artwork delivery; lifecycle remodelling onto
`Wanted`/`Supervisor`; driver-wide device state no longer derived from device
connection; legacy config import and whether certificates belong in the backup; fixed
standard-flow field ids; availability of `avahi-browse` in the sandbox; crypto provider
and musl build; API churn.

---

## 4. Reference projects

- **`uc-intg-appletv` PR 31** — open, no reviews, device checklist unchecked,
  +17k/−17k, pins SDK `7cbc96b`. One actor task per device (mpsc/oneshot/watch), link
  task bridging to SDK handles, `Wanted` drives connect/disconnect, linear async setup
  behind a `Network` trait for tests, own minimal HTTP listener for artwork.
  **Not to copy:** `device/actor/ctx.rs` (1,050 lines re-implementing Actix scheduling),
  `current_thread` + `LocalSet` + `!Send`.
  Friction reported: no HTTP serving, no `stop_send`, no null volume, stale position
  replay after wake, `Connecting` flickers entities, stricter parameter parsing, 20-char
  version limit, invalid env values abort startup, long commands block the device lane.
- **`uc-intg-denonmarantz`** — still Actix; useful for CI, tests and layout only.
- **`integration-home-assistant`** — Actix; useful for the Buildroot-SDK cross build
  (`aarch64-unknown-linux-gnu`, `target-cpu=cortex-a55`), `cargo-about` licence report,
  `git describe` versioning.
- **CI worth adopting (Apple TV):** fmt, clippy all targets `-D warnings`, lints in
  `Cargo.toml`, `cargo deny` + audit, MSRV job, sha256-pinned toolchain, archive
  `bin/driver` + `driver.json` + `LICENSE`, changelog-section gate on release,
  provenance attestation, coverage gate.
- **None of the three uses OpenSpec or ADRs.**

---

## 5. Rust ecosystem (checked 2026-12-15; nothing built or measured)

| Area | Finding | Direction |
|---|---|---|
| ATV Remote v2 | No published crate covers pairing + remote + voice. `chromiacast` (MIT, 303 downloads, ring hard-wired, no voice/IME) and unpublished `tv-rs-androidtv` are reference code only. | Own crate |
| Reference lib | `tronikos/androidtvremote2` 0.3.3, **Apache-2.0**, ~1,470 lines + ~2,400 lines of tests; protos `remotemessage.proto` (reverse-engineered, via louis49, ISC) and `polo.proto` (Google/AOSP) | Port tests as spec; keep attribution + NOTICE |
| Protocol facts | Varint length-prefixed protobuf; pairing secret `SHA256(client mod ‖ exp ‖ server mod ‖ exp ‖ code[2:])`, check `hash[0] == code[0:2]`; voice = raw PCM chunks ≤ 20 KB, padded to ≥ 8 KB (Shield) | — |
| Protobuf | `prost` 0.14; `prost-build` needs `protoc` → commit generated code or use `protox` | Commit generated |
| Cert | `rcgen` 0.14 (RSA keygen only with aws-lc-rs) or RustCrypto `rsa` for keygen; legacy PKCS#1 PEM loads via rustls-pki-types | S1 |
| TLS | `tokio-rustls` 0.26 + custom verifier; rustls has no TLS < 1.2, no RSA key exchange, no CBC suites, no finite-field DHE, no SHA-1 handshake signatures, no renegotiation. **Update 2026-12-16:** the Python driver's own TLS (Python 3.11 `SSLContext` defaults) already requires TLS 1.2, forward secrecy and no SHA-1, so the gap is only CBC suites, DHE, renegotiation and possibly RSA keys < 2048 (D-RP-1) | S1 on old firmware; `atv-probe tls` |
| Crypto provider | aws-lc-rs: default, C build, larger; ring: simpler cross-build, no release in 21 months. Exactly one must be installed. **Update from spike S1:** rustls 0.23.48 deprecated its ring provider. | aws-lc-rs |
| Cast | `oxicast` 0.0.5 (tokio, rustls+ring, passive join, single maintainer); `rust_cast` blocking; `cast-sender` smol + native-tls | S4 |
| Play Store | No usable crate. Python lib: GET details page, regex `AF_initDataCallback` blobs, fixed JSON indices — brittle | Own, best-effort |
| Images | `image` 0.25 with png/jpeg/webp only; decode with limits off the runtime | — |
| mDNS | `mdns-sd` (what the SDK uses) | Via SDK |
| HTTP | `reqwest` 0.13, rustls, minimal features; root certs source on the Remote to confirm | — |

Risk ranking from this pass: (1) device quirks in an own protocol client, (2) rustls vs
old firmware, (3) credential continuity, (4) Cast crate immaturity, (5) provider and
duplicate-dependency sprawl, (6) memory, (7) Play Store breakage, (8) cross-build with C
dependencies.
