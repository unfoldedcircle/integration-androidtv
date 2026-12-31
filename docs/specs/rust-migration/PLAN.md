# Android TV integration: Python → Rust migration plan

| | |
|---|---|
| **Status** | Approved 2026-12-15 — in execution |
| **Date** | 2026-12-15 |
| **Baseline** | Python driver 0.10.1 (`f413f2d`), `ucapi` 0.8.0, `androidtvremote2` 0.3.3 |
| **Target** | Rust, Tokio, `ucr-integration` SDK (`unfoldedcircle/integration-rust-sdk`, HEAD `7cbc96b` at time of writing) |
| **Companion** | [`research.md`](research.md) — condensed findings this plan is built on |

This file is the migration *method*: stages, order, gates and the decisions that are
still open. It is not an OpenSpec artifact. Once Stage 1 lands, the work is tracked in
`openspec/changes/*` and this file only remains as the roadmap.

---

## 1. Summary

The migration is a rewrite, not a translation. Three things make it bigger than
"port 4,200 lines of Python":

1. **Most device behaviour lives in libraries we cannot take along.**
   `androidtvremote2` (pairing, protobuf framing, keepalive, reconnect, voice chunking),
   `pychromecast` and `google_play_scraper` have no adequate Rust equivalent
   (research §5). The Android TV Remote v2 client has to be written by us.
2. **The SDK is pre-release.** Version 0.1.0, untagged, README says "not ready for use
   yet", breaking API changes within the last days. The only SDK port in the wild
   (Apple TV PR 31) is open, unreviewed and not device-tested.
3. **Existing installations must upgrade without re-pairing.** The entity id (bare MAC)
   and the per-device PEM client certificate are the upgrade contract.

The plan therefore front-loads risk: device-facing spikes run **in parallel** with
requirements capture, and no migration change is written in detail before the spikes
have turned the big unknowns into ADRs.

## 2. Response to the proposed approach

Proposed: gather requirements (code, PRs, issues) → write initial OpenSpec changes →
migrate. I agree with the order, with four adjustments.

| # | Adjustment | Why |
|---|---|---|
| A | Capture current behaviour as **one baseline change that is archived into living specs**, not as a set of changes. | OpenSpec changes are deltas. The migration changes then only carry real behaviour deltas (ADDED/MODIFIED), which makes every intentional difference from Python visible and reviewable. |
| B | Write baseline specs as **observable behaviour only** (what the Remote and the TV see), and give every known bug and open issue an explicit **disposition** (keep / fix during migration / defer / drop). | Otherwise the baseline either enshrines bugs as requirements or silently drops them. The SDK's own `config.yaml` rule ("no file paths or internal names" in specs) fits this. |
| C | Run **risk spikes in parallel** with the baseline, before any migration change is designed. | Four unknowns can invalidate a design: rustls against real TV firmware, loading existing PEM identities, SDK lifecycle fit, Cast crate behaviour. Cheap to test, expensive to discover late. |
| D | Treat the **protocol client as its own crate** with its own specs. | It replaces a third-party library, is SDK-independent, and is the part most worth testing in isolation (fake TV server). |

## 3. Guiding rules

- **No workarounds.** If the SDK does not fit, the answer is an SDK issue/change or a
  question to the maintainer, recorded in the change's design. Never a local hack.
- **Parity first, improvements second.** A migration change either reproduces a baseline
  requirement or carries an explicit spec delta. No silent behaviour change.
- **Python stays releasable** until cutover. The intent is bug fixes only; small additions
  may still happen if the migration takes long. A fix on `main` that matters for the Rust driver
  is recorded on `rust` as an issue or a disposition.
- **The specs describe the rewrite, not the Python driver.** The baseline starts from what the
  Python driver does; where that is a defect or a weakness, it states the intended behaviour and
  a disposition records the difference (maintainer, 2026-12-16).
- **Idiomatic Tokio:** one task per device owning its state, `mpsc` inbox with `oneshot`
  replies, `watch` for state, `CancellationToken`/`JoinSet` for lifetime, futures stay
  `Send`. No `Arc<Mutex<…>>` sprawl, no re-created actor framework, no globals.
- **Typed errors** (`thiserror`) with one mapping to the SDK's `CommandError`/`SetupError`.
- **A rebuilt Python library tracks its parent** (ADR 0008, accepted): its own crate, a manifest with
  the synced version, a CI check for new versions, an agent skill that checks them, and the
  parent's tests where usable.
- **Every dependency is a decision:** licence checked (`cargo deny`), named in the
  proposal, one rustls crypto provider for the whole tree.

## 4. Stages

```
Stage 0  Refine plan, answer open questions            (you + me)
Stage 1  OpenSpec bootstrap                            ─┐
Stage 2  Baseline specs + disposition register          ├─ parallel
Stage 3  Risk spikes → ADRs                            ─┘
   ── Gate G1: baseline approved, spike ADRs accepted ──
Stage 4  Migration changes M1 … M8 (one OpenSpec change each)
   ── Gate G2: parity + upgrade + device matrix ──
Stage 5  Cutover and release
```

### Stage 0 — Refine

Resolve §8. Output: this file updated, status → Approved.

### Stage 1 — OpenSpec bootstrap (change `adopt-openspec`)

Mirror the SDK setup so both repos work the same way (research §3):

- `openspec/config.yaml` with schema `spec-driven-with-adr`, project context and rules
  adapted from the SDK (CSA against a named commit, failure mode analysis, phased
  file-disjoint tasks).
- `openspec/schemas/spec-driven-with-adr/` copied from the SDK.
- `docs/adr/` with `README.md` index and the SDK's ADR format.
- CLI pinned like the SDK (`@fission-ai/openspec@2.4.1`, `tools/openspec-version.py`).
  Note: the locally installed CLI is 1.14.1.
- CI job: `openspec validate --changes --strict` and `--specs --strict`.
- `AGENTS.md` with the workflow and the project boundaries.
- `docs/specs/` frozen as history; its README points to `openspec/`. Spec 001 is not
  deleted; its invariants are carried into the baseline (Stage 2).

First ADRs:

| ADR | Decision |
|---|---|
| 0001 | Spec-driven development with OpenSpec + ADRs (supersedes the `docs/specs/NNN` convention) |
| 0002 | Rewrite in Rust on `ucr-integration`, Tokio only, no Actix |

### Stage 2 — Baseline specs (change `baseline-python-driver`)

Source material: the Python code at `f413f2d`, `docs/`, spec 001, 58 issues,
74 non-dependabot PRs, tracker issues (research §1, §2).

Proposed capabilities (one `openspec/specs/<name>/spec.md` each):

| Capability | Covers |
|---|---|
| `device-discovery` | mDNS browse, manual address, address re-resolution after IP change |
| `device-pairing` | PIN pairing, client identity, auth-error detection and re-pairing |
| `driver-setup` | Setup and reconfigure flows, per-device options, error mapping |
| `device-configuration` | Persisted device data, legacy formats that must still load |
| `connection-lifecycle` | Connect, reconnect, standby/wake, availability reporting (from spec 001) |
| `media-player-entity` | Features, attributes, state mapping, entity identity |
| `command-mapping` | Device profiles, keycode resolution, key actions, simple commands |
| `app-launching` | Source list, friendly names, deep links, current-app reporting |
| `power-and-volume` | Toggle-based on/off, key volume, optional Cast volume, volume step |
| `cast-media-info` | Optional now-playing data, seek, artwork URL handling |
| `app-metadata` | Optional Play Store name/icon lookup, caching, offline behaviour |
| `voice-assistant` | Voice entity, session handling, audio format, error reporting |
| `driver-runtime` | Environment variables, logging, driver metadata |
| `packaging-release` | Archive layout, versioning, driver id variants |
| `androidtv-remote-protocol` | What we previously got from `androidtvremote2`: framing, TLS identity, pairing, session, keepalive, feature negotiation, voice transport |

Two deliverables besides the specs:

- **Traceability matrix:** requirement → evidence (source file, issue, PR, test).
- **Disposition register:** every known defect, quirk and open issue with a decision.
  Starting list is in research §1.4 and §2.3. Proposed defaults in §7 below.

Review is by capability, so it can be done in sittings. After approval the change is
archived and the specs become the living contract.

### Stage 3 — Risk spikes

The deliverable of each spike is an **ADR** and, where the SDK falls short, an **SDK
issue**. Spike code is throwaway on scratch branches, with one exception:

**S1 ships a small diagnostic CLI** (working name `atv-probe`) for community testers
with hardware we do not have (Philips/TPV, Sony, older firmware). Scope: discover,
report the TLS handshake result (protocol version, cipher suite, server certificate
subject and key type), pair with a PIN, send one key, optionally connect with an
existing PEM identity; output is a copy-pasteable report without secrets. It is built
on the first cut of the protocol crate, needs prebuilt binaries for Linux and Windows (no
hosted macOS runners, #204), and stays in the workspace as a support tool.

Own test devices: NVIDIA Shield, onn streamer, Chromecast.

| Spike | Question | Feeds |
|---|---|---|
| S1 Protocol + TLS | Can a rustls client pair, connect and send keys on each test device, including the oldest firmware? Does an existing Python-generated PEM identity connect **without re-pairing**? | ADR: own protocol crate; ADR: crypto provider (ring vs aws-lc-rs) |
| S2 SDK fit | Skeleton driver on a real Remote: does `Wanted`/`Supervisor` express spec 001's invariants (single reconnect owner, flicker grace, terminal auth error, wake behaviour, command before wake #108)? Is `avahi-browse` usable in the custom-integration sandbox? | ADR: connection lifecycle on the SDK; SDK issues |
| S3 Build + footprint | Cross-build, install archive, binary size and RSS against the Python baseline (20–30 MiB bundle). Buildroot-SDK gnu toolchain (as Apple TV/HA) vs `cross` musl (SDK template). | ADR: toolchain and packaging |
| S4 Cast | Which existing crate (`oxicast`, `rust_cast`, `cast-sender`) observes media status passively without disturbing playback, and fits Tokio + the single rustls provider? | ADR: Cast crate |
| S5 Voice | End-to-end: SDK `VoiceSession` → protocol voice transport on Shield and Chromecast. Is buffering still needed (#133, PR 120)? | Answered in the M5 design (`voice-assistant` D15): raw 16 kHz audio in 200-byte chunks streamed in real time, no buffering; the other devices are M5 device checks |
| S6 Artwork | App icons are sent today as base64 data URIs; SDK limits messages to 256 KiB and serves no HTTP. Data URI, own listener, or SDK helper? | ADR: image delivery; possibly SDK issue |

**Gate G1:** baseline specs approved, ADRs from S1–S3 accepted. S4–S6 only gate their
own migration change.

### Stage 4 — Migration changes

Each is one OpenSpec change (proposal → spec deltas → design → ADR review → tasks) and
one or a few PRs. Order is by dependency; M5–M7 are independent of each other. M3 is split in three
(decided 2026-12-17): M3b and M3a first, then M3c; M6a (the Cast client crate) needs no driver and
can run in parallel. M3d, a remote entity per TV, was added by the maintainers on 2026-12-17; it
follows M3c. The change `sdk-update` (2026-12-17) pins the SDK at `54b7799`: M3a's machine uses the
SDK's retry policy, the store prepares the mark of a TV that needs the user and the check of a
backup for M4 (D-DS-15 unblocked), M4 keeps the SDK's backup note, which warns about credentials,
and the SDK's artwork is available for M7. The change `sdk-update-2` (2026-12-19) pins it at
`c2158c2`: the SDK holds a command while its TV connects (#108, D-CL-1), voice waits as long (1.5
s), "Pair the apps of a SHIELD" lists only SHIELDs, and the SDK keeps the images M9b's banners need.
The change `connect-wait` (2026-12-20) pins it at `3c871f4`: the SDK holds the commands of each TV
by the TV's own connection wait (unfoldedcircle/integration-rust-sdk#208). The change
`reconnect-policy` (2026-12-20) pins it at `4889755`: a retry policy that drivers can set
(unfoldedcircle/integration-rust-sdk#212, #213), which the machine builds from the reconnection
settings of each TV.

| Change | Content | Spec impact |
|---|---|---|
| **M1** `rust-workspace` | Cargo workspace, lints (`unsafe_code = forbid`, clippy `-D warnings`), rustfmt, `cargo deny`, MPL-2.0 headers, CI (fmt, clippy, test, deny, openspec), cross-build and packaging per S3, pinned SDK rev | `packaging-release` MODIFIED |
| **M2** `protocol-crate` | Framing, committed prost types from the upstream protos (Apache-2.0, with NOTICE), TLS identity incl. loading legacy PKCS#1 PEM, pairing, session task, keepalive/idle timeout, state events, key/app-link commands. Tested against an in-process fake TV; `androidtvremote2`'s test suite ported as the reference. | `androidtv-remote-protocol` (none if parity) |
| **M3a** `device-connection` | The device task with the connection state machine of ADR 0003 on the SDK's device lifecycle: connecting and retrying, the end reasons of the protocol crate, the mark "needs pairing", the search for a new address, the availability of the entities | `connection-lifecycle` (none if parity) |
| **M3b** `device-store` | The stored TVs with their client identities (D-DC-1) in the SDK's device store; the one-time import of `config.json` and the PEM files, the files left unchanged; a damaged configuration kept apart (D-DC-8) | `device-configuration` (none if parity) |
| **M3c** `media-player` | The media-player entity, profiles and command mapping, power, key volume, app launching and sources | `media-player-entity`, `command-mapping`, `power-and-volume`, `app-launching` (none if parity) |
| **M3d** `remote-entity` | A remote entity per TV next to the media-player entity (decided 2026-12-17); **its implementation waits for integration-rust-sdk#170** (press-and-hold for remote entities, decided 2026-12-17): the TV's keys as simple commands through M3c's command mapping, repeat and delay as the API's repeat mode, `hold` and a held button (`Hold`/`Release`) as the protocol's native long press (#91), an expert option for the long-press duration (#165), a default button mapping and pages; the commands of a TV sequenced in its device task (ADR 0009; PR 90, #98) | `remote-entity` ADDED; `command-mapping`, `driver-setup`, `device-configuration` MODIFIED |
| **M4** `setup-flow` | Discovery, manual address, PIN pairing, reconfigure, per-device options, auth-error re-pairing, translations via SDK catalog (#9); the mark of a TV that needs the user on the device page (D-DS-15, the SDK's `DeviceSetup::attention` with the store's `Tv::attention`) and the check of a backup before a restore (`check_restore` with the store's `check_backup`), both prepared by `sdk-update` | `driver-setup` MODIFIED; backup/restore ADDED (does not exist today); the delta of D-DS-15 |
| **M5** `voice-assistant` | Voice-assistant entity and transport: 16 kHz streamed while speaking without a buffer (S5), the voice profiles "Push-to-talk" (where the TV offers it) and "Voice search", the voice start sequenced in the TV's task (ADR 0009), a settle time of 100 ms per device profile | `voice-assistant` MODIFIED and ADDED; `androidtv-remote-protocol`, `command-mapping`, `device-configuration`, `device-pairing`, `driver-setup` MODIFIED |
| **M6a** `cast-client` | The own passive Google Cast client of ADR 0004 as a crate of its own, with its parent `pychromecast` (ADR 0008) | new protocol capability if needed |
| **M6b** `cast-media-info` | Cast status, metadata, seek and Cast volume in the driver, through the client of M6a | per S4 |
| **M7** `app-metadata` | Play Store lookup, icon cache, image delivery per S6; the SDK's artwork (SDK ADR 0011, features `artwork` and `artwork-download`) is available on the pinned SDK since `sdk-update` | per S6 |
| **M8** `cutover` | Switch to the real driver id and client name (remove the preview suffix ` (Preview)` of M4), release pipeline, docs and README, changelog, version; take a maintenance branch off `main` and merge `rust` into `main` | `driver-runtime`, `packaging-release` |
| **M9a** `shield-protocol` | The client of the NVIDIA SHIELD's own remote service (ADR 0010): a crate of its own with the project's own message definitions, pairing, host information, installed apps, launch by package, app reports; a simulated SHIELD; `atv-probe shield`. Beyond parity, not a gate of the release (#59) | `shield-protocol` ADDED |
| **M9b** `shield-apps` | After the device checks of M9a: SHIELD pairing in the setup (by default, off in the advanced setup, a menu action for configured SHIELDs), the second connection supervised by the TV's machine while the remote connection is up, the installed apps as the source list of a SHIELD replacing the static list, read at every connection and updated by the SHIELD's reports, launch by package with the built-in link and then the Play Store link as fallbacks (the last one an option, on by default), the banners as the app image, kept by the SDK (unfoldedcircle/integration-rust-sdk#193) | `shield-apps` ADDED; `app-launching`, `app-metadata` MODIFIED; `driver-setup`, `device-pairing`, `connection-lifecycle`, `device-configuration` ADDED |
| **M10** `adb-protocol`, `adb-helper`, `adb-features` | ADB as an optional further connection of a TV (ADR 0011, ADR 0012; #49, #59, #292), beyond parity, not a gate of the release: the ADB client in a crate of its own with a simulated device and `atv-probe adb` (`adb-protocol`, #289, #290), the queries of a TV, the ways to show an input and a helper program on the TV that only reads (`adb-helper`, #295, #297, #298, #303), and ADB in the driver (`adb-features`, #300) in five pull requests: the connection (#301), inputs and installed apps as sources (#304), the setup with which a user turns ADB on, then the app in front with what plays and the images, and the user's own commands | `adb-protocol`, `adb-device-info`, `adb-helper`, `adb-mode` ADDED; `app-launching`, `app-metadata`, `command-mapping` MODIFIED; `connection-lifecycle`, `device-configuration`, `device-pairing`, `driver-setup`, `remote-entity` ADDED |

Pre-releases are custom-integration archives under a distinct `driver_id`, installable
next to the Python driver: alphas from M3/M4, betas once M5–M7 are in. The final
release requires full parity and switches to the real id (M8).

Proposed workspace layout (to be confirmed in M1's design):

```
crates/
  androidtv-remote/     # protocol client; no SDK dependency
  intg-androidtv/       # the driver binary
    src/{main, config, setup/, device/, entities/, profiles, apps, cast, metadata, voice, error}.rs
openspec/  docs/adr/  config/profiles/  driver.json
```

### Stage 5 — Cutover

**Gate G2**, all required:

- Every baseline requirement is either covered by a test or by a signed-off item in the
  device test checklist; every delta is in a spec.
- **Upgrade test:** real (sanitised) Python config directories of each historic shape
  load, keep entity ids, and connect without re-pairing.
- **Device matrix** passed on real hardware (Q9), incl. standby/wake and a multi-day
  reconnect soak.
- Footprint (binary size, RSS, idle CPU) measured and not worse than Python.
- SDK dependency pinned to a **tagged** SDK release (Q1b).
- One **release candidate under the real `androidtv` id** has upgraded a Python
  installation in place (Q15).

Then: release, with Python kept on a maintenance branch for one release cycle as rollback.

## 5. Verification strategy

| Level | What |
|---|---|
| Unit | Pure logic: profile matching, keycode resolution, state mapping, pairing secret, framing (incl. split varints), config import. Port the existing Python tests (FSM table, profiles, util, Plex URL rewrite). |
| Protocol | Fake TV server (tokio TLS) for pairing, reconnect, idle timeout, auth failure, voice. Property tests on parsers of untrusted input. |
| Driver | SDK `TestRemote` and `SetupScript` driving the real driver in-process; paused Tokio time for backoff and timeouts. |
| Upgrade | Fixture config directories from Python versions. |
| Device | Checklist per vendor, executed and recorded per change. |

## 6. Technical direction (provisional, confirmed by spikes)

| Area | Direction | Status |
|---|---|---|
| ATV Remote v2 client | Own workspace crate `androidtv-remote`, no SDK dependency, the wire only; pairing and session as a core without I/O, a thin Tokio layer. | ADR 0005 accepted |
| Protobuf | `prost` 0.14, the same crate and version as the SDK's model crate `uc_api` 0.24.0 (one protobuf stack in the tree; checked 2026-12-16). Generated code is committed, as in `uc_api`; it is generated with `prost-build` 0.14 from `protox` (pure Rust), so no `protoc` is needed. | Decided |
| TLS | `tokio-rustls` with custom server-cert verifier; `x509-parser` for peer key and name/MAC | Confirm in S1 |
| Crypto provider | Exactly one: `aws-lc-rs`, installed as the process default by the driver; CI checks the built graph for `ring`, OpenSSL, `native-tls`. rustls deprecated its `ring` provider in 0.23.48. `aws-lc-sys` builds for aarch64 musl natively and with the Buildroot gnu toolchain (S3), and for aarch64 gnu natively in Debian 12 (`glibc-build`). | ADR 0006 accepted |
| mDNS | Through the SDK's discovery API (`mdns-sd`, same daemon) | Confirm in S2 |
| Cast | Own minimal passive client behind our own trait: no existing crate fits the single crypto provider, Tokio and passive observation (spike S4). `oxicast` is reference code. | ADR 0004 accepted |
| Connection state machine | One state machine per TV that owns all its connections (remote service and Google Cast), without I/O: events and the current time in, effects out; time and jitter injected; a generation per attempt so that late events of an ended connection are dropped. A thin Tokio task executes the effects and holds no policy. Model: `ucr-ws-client` (`core::Machine`, `driver.rs`). `rust-fsm` only if it fits that model (Q3c). How it composes with the SDK's `Wanted` and `Supervisor` is spike S2. | Decided 2026-12-16; ADR in S2 |
| Play Store | Own minimal fetch of the app's page, reading only its structured data (schema.org `SoftwareApplication`: name and icon address); best-effort, kept in `app_names.json`, optional per TV, failures paused (M7 `app-metadata` design D5 to D7) | Decided by M7 |
| Images | The SDK's artwork (SDK ADR 0011, features `artwork` and `artwork-download`): loading, scaling to 480 × 480, the cache (16 MB), serving on the driver's port, size rules of image servers; the driver has no image code of its own (M7 design D2) | Decided by M7 |
| HTTP client | `reqwest` 0.13 with `rustls-no-provider` (the process default `aws-lc-rs`, ADR 0006): through the SDK's artwork for images, and a direct dependency for the store's page (M7 design D10, "What the SDK does not provide") | Decided by M7 |
| Setup flow | SDK standard `DeviceSetupFlow` unless it cannot express the current flow | Q5 |

## 7. Proposed dispositions (defaults, to be confirmed in Stage 2)

| Item | Proposal |
|---|---|
| Spec 001 FSM phases 2–3 in Python (PR 155) | Do not finish in Python; carry invariants INV-1..7 and failure modes into `connection-lifecycle` and implement once in Rust (Q3) |
| Destructive first-time setup (wipes all devices and `*.pem`) | Replace with SDK standard flow behaviour; spec delta in M4 |
| IP re-resolution by device **name** (#109) | Fix: match on stable identity (MAC / certificate) |
| Stale media info on app switch (#76, #149), artwork retry without limit (#81) | Fix in M6/M7 |
| Every foreground app reported as PLAYING; raw un-normalised key volume | Decide per item in Stage 2; both are user-visible |
| Command before wake (#108) | Decide in S2 |
| Setup strings not translatable (#9) | Fix in M4 via SDK catalog |
| User-editable app list (#50), text input (#163), custom profiles uploaded by a user | Out of scope for the migration; backlog after cutover. Custom profiles (decided 2026-12-17): M3c keeps profiles as files and leaves room for them (its design D3). The remote entity and press-and-hold (PR 90, #91, #98) were taken into the migration on 2026-12-17 as M3d; its implementation waits for integration-rust-sdk#170. |
| HDMI input "test function" | Keep as is or drop; decide in Stage 2 |

## 8a. Decisions taken (2026-12-15)

| # | Decision | Consequence for the plan |
|---|---|---|
| Q1 | Build on the moving SDK with a **pinned revision**. | Rev bumps are deliberate, one per change at most. Whether cutover additionally waits for a tagged SDK release is still open (Q1b). |
| Q2 | **Long-lived branch** for the Rust work. | Supersedes the side-by-side recommendation. Python stays alone on `main`. OpenSpec bootstrap and baseline specs (Stages 1–2) also land on the branch unless decided otherwise (Q2b). `main` is merged into the branch regularly; M8 merges the branch into `main`. See "Branches" below. |
| Q3 | Connection management uses an **explicit state machine**. | The Rust driver carries spec 001's pure FSM (states, triggers, intents, INV-1..7) rather than relying only on the SDK `Supervisor`. Spike S2 determines how the two compose (FSM driving `DeviceHandle::set_connection` directly, or FSM inside a `Supervisor` link); if they conflict, that is an SDK question, not a workaround. Fate of Python PR 155 still open (Q3b). |
| Q5 | **SDK standard setup flow**, with additional screens only where required. | Screens and field ids change; backup/restore is added. M4 lists each extra screen with its justification. |
| Q6 | **Pairing may be part of the backup.** | Client certificate and key move into the device record. One-time import from `config.json` + PEM files; old files left untouched for rollback. Backup text contains secrets — to be stated in the setup UI text and the docs. |
| Q9 | Test devices: **NVIDIA Shield, onn streamer, Google TV**. | These define the spike targets and the G2 matrix. No Sony or Philips/TPV TV in the matrix: the "old firmware vs rustls" risk and the TPV profile are then verified only by community beta testers (see Q9b). |

Second round (2026-12-15):

| # | Decision | Consequence for the plan |
|---|---|---|
| Q1b | Final release waits for a **tagged SDK release**. | Part of gate G2. |
| Q2b | ~~OpenSpec bootstrap and baseline specs land on `main`.~~ **Revised 2026-12-16: they land on `rust`.** | The specs describe the Rust driver, which `main` does not hold; on `main` they would contradict the code next to them, and archiving the baseline there would claim behaviour `main` never had. #198 and #199 were moved to `rust`. Specs, ADRs and plan reach `main` at the cutover. |
| Q3b | **Park Python PR 155.** Python gets bug fixes; small additions are not ruled out (2026-12-15). | The state machine is implemented once, in Rust. (Until 2026-12-16: additions on `main` carry a spec delta; dropped with the revision of Q2b.) |
| Q3c | If a state machine **crate** is used, it is the **same one the SDK uses** (`rust-fsm`, used there for the standard setup flow). | M3's design decides crate vs. plain `enum` + `match`. To check there: spec 001's transitions emit a *list* of intents per transition, which must map cleanly onto the crate's output model; if it does not, the choice comes back as a question. |
| Q3d | **The connection lifecycle is production-ready and testable without I/O** (2026-12-16). It was the biggest problem of the Python driver: several reconnection mechanisms (driver loop, `androidtvremote2`, `pychromecast`) that did not know of each other. | One sans-io state machine per TV for both connections, after `ucr-ws-client` (§6). The baseline states one owner per TV (D-CL-16); M3 builds it; S2 decides with an ADR how it uses the SDK's supervisor. |
| Q4 | **Full parity at the final release**; **alpha and beta releases** before it. | Alphas from M3/M4, betas once M5–M7 are in. |
| Q4b | Google Cast: use an **existing Rust crate; which one is TBD**. | S4 compares the candidates (`oxicast`, `rust_cast`, `cast-sender`; research §5) on runtime fit, TLS backend, passive status listening and maintenance. Writing an own client is only the fallback if none is acceptable. |
| Q7 | Protocol client is a **workspace crate** in this repo. | Extraction to its own repo stays possible. |
| Q9b | "Google TV" = **Chromecast**. No Philips or Sony TV available; a **small test CLI** will be given to the developer community. | S1 produces a kept, releasable CLI instead of throwaway code — see Stage 3. |
| Q10 | **`Cargo.toml` is the version source**; the tag check stays in CI. | `driver.json` version is injected at packaging. |
| Q11 | Stay **MPL-2.0** with file headers. | Upstream protos keep their own attribution (NOTICE). |
| Q12 | **Distinct driver id for now**, so the Rust driver installs as a custom integration in parallel to the Python one. | Raises Q14–Q16 below. The switch to the real id is part of M8. |
| Q13 | Plan stays under `docs/specs/rust-migration/`. | — |

### Branches (decided 2026-12-15)

- **`rust` shares its history with `main`, and the Python driver is removed from it at the
  start** (PR #202), not at the cutover. The tree of the rewrite shows the rewrite; the Python
  code is read on `main`.
- What both drivers share stays on `rust`: device profiles, `driver.json`, the user
  documentation, the changelog and the licence. `openspec/`, `docs/adr/` and this plan live on
  `rust` only (Q2b, revised 2026-12-16).
- **Merging `main` into `rust`** brings shared files that changed on `main`. A Python fix on `main`
  then conflicts ("modified there, deleted here"); the resolution is always to keep the deletion.
- **Cutover:** a maintenance branch (`python`) is taken off `main`, then `rust` is merged into
  `main` with every conflict resolved in favour of `rust`. `main` keeps one continuous history
  and every link to it keeps working.
- Rejected: an orphan branch with a new history (loses history and blame of what is shared, and
  `main` could not be merged into it), and a new repository (loses issues and releases).

## 8. Open questions for refinement

All questions are answered (§8a and below). Third round (2026-12-15):

| # | Decision | Consequence for the plan |
|---|---|---|
| Q14 | Rust pre-releases pair under a **distinct client name** (hostname + suffix) while the driver id is distinct. | With a distinct id the Rust driver has its own config directory and must pair itself; #39 showed a second pairing under the same client name invalidates the first. S1 verifies on Shield and Chromecast that both pairings coexist. At cutover the client name reverts to the Python driver's, so imported identities stay valid. |
| Q15 | Upgrade path is tested with **fixtures plus one release candidate under the real id**. | The legacy import (`config.json` + PEM) only runs under the `androidtv` id, so parallel-installed pre-releases cannot exercise it. The RC is part of gate G2. |
| Q16 | Pre-release driver id **`androidtv_rs`**, name **"Android TV (Preview)"** (was "Android TV (Rust preview)" until 2026-12-17: a user does not know what Rust is; the client name for pairing is `<host> (Preview)`, M4). | Set in M1; switched in M8. |
| Q17 | Versions **`0.20.0-alpha.N`**, **`-beta.N`**, **`-rc.N`**, final **`0.20.0`**. | Fits the 20-character archive limit. |

From the review of the baseline (2026-12-15):

| Decision | Consequence for the plan |
|---|---|
| **Texts for a user are available in every language of the Remote**, not in English, German and French only. They are kept outside the code in catalogs, one per language, in ICU MessageFormat, in a form a translation service exchanges. | Stated in the baseline (`driver-runtime`, `driver-setup`, `voice-assistant`; D-DS-6, D-VA-7). M4 uses the catalog support of the SDK (its ADR 0009); it covers the setup, the texts of `driver.json` and the entity names the driver adds. |
| **The driver identifier is set by the build**: `driver.json` is rewritten by the packaging of the custom archive and by the firmware build; `androidtv` in the source is a development default. | The driver does not depend on its identifier (D-PK-3). The one-time import of the Python configuration (Q15) is therefore not tied to the identifier `androidtv`: M3 defines what triggers it, for the firmware build and for the custom archive. |
| **No hosted macOS runners in CI.** | `atv-probe` is built for Linux and Windows (#204); the same holds for the driver's workflows in M1. |

**Q8 toolchain:** from the S3 measurements (2026-12-16), ADR 0007 (accepted) decided a static `aarch64-unknown-linux-musl` executable built natively on a hosted arm64 runner. Amended 2026-12-23 (#314, change `glibc-build`): the executable is linked to the Remote's glibc (`aarch64-unknown-linux-gnu`, needs glibc 2.34), built natively on a hosted arm64 runner in the Debian 12 image of the toolchain, because musl does not resolve `.local` names through the system and resolves DNS differently. Every firmware the driver supports has glibc 2.34 or newer (maintainers, 2026-12-23).

## 9. Risks

| Risk | Mitigation |
|---|---|
| Own protocol client meets device quirks that `androidtvremote2` solved over years | S1 on several vendors; port its tests; read its changelog for field fixes |
| rustls rejects a TV the Python driver reaches. Narrowed 2026-12-16: Python's TLS already needs TLS 1.2 with forward secrecy; the gap is CBC suites, finite-field DHE, renegotiation and RSA keys < 2048 (D-RP-1) | `atv-probe tls` on older TVs by community testers **before** G1 |
| Users must re-pair after upgrade | S1 legacy-identity test; upgrade fixtures in G2 |
| SDK API churn or missing features | Pinned rev; gaps go upstream; cutover gated on a tag |
| Cast crate immaturity | Trait boundary; own passive client as planned fallback |
| Memory/CPU on the Remote | S3 baseline; image limits; no extra threads per device |
| Play Store page changes | Optional, cached, fails soft |
| Two crypto providers or protobuf stacks in the tree | `default-features = false` everywhere; CI check on the dependency tree |

## 10. Progress

| Stage | State |
|---|---|
| 1 OpenSpec bootstrap | Merged to `rust` (#198) |
| 2 Baseline specs | Merged to `rust` (#199) and archived into the living specs `openspec/specs/` (15 capabilities, 186 requirements). Open disposition: D-RP-1. D-DS-15 is resolved by M4 (`setup-flow`). |
| 3 Spikes | S1: merged to `rust` (#200) — protocol crate and `atv-probe`, tested against a simulated TV only. Device runs are open, see below. S1 ADRs 0005 (protocol crate) and 0006 (crypto provider) accepted 2026-12-16. S2: ADR 0003 accepted 2026-12-16 (one state machine without I/O per TV, the SDK's device lifecycle without its `Supervisor`); the skeleton and a run on a Remote verify it in M3. S4: ADR 0004 accepted 2026-12-16 (own passive Cast client, its own crate). S6: answered by the SDK's artwork (SDK ADR 0011; D-AM-7), no own ADR. S3: ADR 0007 accepted 2026-12-16 (static musl executable built on arm64; skeleton 7.8 MB, 3.9 MB memory idle against 53 MB for Python 0.10.1, measured in a container), amended 2026-12-23 to a glibc executable built on arm64 in Debian 12 (#314, change `glibc-build`). S5: answered by the M5 design (`voice-assistant` D15) after the analysis of remote service 7.1 and a Chromecast HD; no own ADR. |
| — Python removed from `rust` | Merged (#202) |
| 4 Migration changes | Gate G1 passed 2026-12-16. Every migration change is implemented and merged: M1 `rust-workspace` (#214; the tag path is open), M2 `protocol-crate` (#216; the full message definition of remote service 7.1, #257; the volume, keys and text input of `atv-probe` 0.7.0, #262, #263, #265; the pairing definition, #266), M3a `device-connection` (#227), M3b `device-store` (#224), M3c `media-player` (#244), M3d `remote-entity` (#250), M4 `setup-flow` (#243, #248), M5 `voice-assistant` (plan #256, #258; S5 answered), M6a `cast-client` (#221), M6b `cast-media-info` (#251), M7 `app-metadata` (#254). Their device checks wait for the maintainers with the preview archive; each change is archived in its own pull request after them. M8 (cutover) waits for the maintainers' tests (2026-12-18). M9a `shield-protocol` is planned (#270) and implemented: the client `shield-remote` with a simulated SHIELD (#271, merged) and `atv-probe shield` in `atv-probe` 0.8.0 (#272, merged; released as the pre-release `atv-probe-v0.8.0` on 2026-12-20). Its device checks passed on 2026-12-19 except 8.6 (two clients), which waits for the maintainers. M9b `shield-apps` is planned (#274) with the maintainers' decisions of 2026-12-19 and implemented in four pull requests: PR 1 merged (#275; the stored pairing, the list, the SHIELD's app service in the TV's machine, the keeper and the removal, without a change a user sees); PR 3 merged (#276; the setup: the SHIELD pairing after the Android TV pairing, the menu action "Pair the apps of a SHIELD", the settings fields and the mark, the texts in all 15 languages, the records); PR 2 merged (#277; the media player: the SHIELD's source list, the launch by package with its fallbacks, the name of the foreground app). PR 4 merged (#280; the banners of a SHIELD's apps as their image, with unfoldedcircle/integration-rust-sdk#193): every implementation pull request of M9b is merged, and its device checks (tasks group 8) wait for the maintainers with the preview archive; first results on 2026-12-20 (setup, banners, launch). The SDK update `sdk-update-2` is merged (#279: the SDK at `c2158c2`; #108 fixed through the SDK, D-CL-1; voice waits 1.5 s; "Pair the apps of a SHIELD" lists only SHIELDs; the test client `TestRemote`) and archived on 2026-12-20 after its device check 7.1; 7.2 is in the open tasks. The change `connect-wait` (a connection wait per TV in the advanced setup, 0 to 5000 ms, 1500 by default, for a SHIELD that missed the key press that wakes the Remote in 7.1 of `sdk-update-2`) is planned (#284) with the maintainers' decisions of 2026-12-20 and implemented (#285, stacked on it) with the SDK at `3c871f4`, which resolves unfoldedcircle/integration-rust-sdk#208 (its PR #210); its device checks (tasks group 8) wait for the maintainers with the preview archive. The change `reconnect-policy` (reconnection settings per TV in the advanced setup: initial delay, maximum delay and growth factor, 500 ms, 5000 ms and 2.0 by default, the maintainers' decision of 2026-12-20) is planned (#287) after the SDK change `retry-policy-settings` (unfoldedcircle/integration-rust-sdk#212, implemented in #213) and implemented (#288) with the SDK at `4889755`; its device checks (tasks group 7) wait for the maintainers with the preview archive. The change `voice-by-support` (voice for every TV that supports it: the option "Google voice commands" removed; the entities of a TV from its stored record alone, without a connection at a start; voice support added by a connection and removed only by the reading after a pairing; "Configure a device" in every setup, with a page about the TV from what is stored; the maintainers' decisions of 2026-12-21) is planned (#294) and implemented (#296); its device checks (tasks group 8) wait for the maintainers with the preview archive. The change `glibc-build` (the release executable linked to the Remote's glibc, built on arm64 in Debian 12, so that `.local` host names resolve, #314; ADR 0007 amended on 2026-12-23) is planned (#315); it waits for the maintainers' answer on the oldest firmware and its glibc. |

A pull request is a draft while a decision or an open point waits for the maintainers; otherwise it is
ready for review. Work that can only be done later, such as a device check that needs a later
change, is not an open point of the pull request.

### Open tasks

| Task | Note |
|---|---|
| **Find community developers with older Android TV devices** to run `atv-probe` | The priority of S1: older TVs (Sony, Philips/TPV and similar) are where rustls may fail (disposition D-RP-1). CI builds the binaries for Linux and Windows (#204); a tag `atv-probe-v<version>` publishes them as a pre-release, the latest `atv-probe-v0.8.0`. Outstanding: the call for testers, asking above all for the output of `atv-probe tls` (D-RP-1, narrowed 2026-12-16). `atv-probe` pairs on its own; testers need nothing from an existing installation. |
| Run `atv-probe` on SHIELD, onn and Chromecast | Expected to work; still needed for the existing-pairing check and the parallel-pairing check (Q14). Not possible at the moment. |
| Open dispositions of the baseline | D-RP-1 (TLS gap of older TVs; waits for `atv-probe` reports). A change that resolves one carries a spec delta. |
| **A TV whose certificate has no MAC address** (unfoldedcircle/feature-and-bug-tracker#658, baseline D-DP-2) | A Skyworth "UHD Google TV STB" (Android TV 12) presents a certificate without a MAC address, so the Python driver aborts its setup. The Rust driver takes the identifier the same way (`DeviceCertificate::device_id`, the last part of the common name) and does not check it: such a TV would be stored with an empty identifier, or with whatever text ends the common name, and a second such TV would get the same one. Options: the `bt` address of the TV's mDNS announcement (what Home Assistant uses; not for a TV entered by its address), an identifier derived from the TV's key (changes when the TV is reset, so pairing it again would not keep its entities), or refusing such a TV in the setup with a clear message. The reporter no longer has the device; the output of `atv-probe tls` from another such TV would show the name and MAC address its certificate carries. Decision for the maintainers. |
| Device check 7.2 of the archived `sdk-update-2` (maintainers) | A TV switched off at the mains, the Remote in standby: a key press that wakes the Remote is answered without a hang on the Remote (within about 2 s), and nothing reaches the TV once it is back. 7.1 passed on 2026-12-20. |
| M8: remove the preview suffix of the client name | The preview pairs as `<host> (Preview)` (M4 design D4, Q14). M8 removes the constant `PREVIEW_SUFFIX` with the switch of the driver identifier, so that the identities imported from the Python driver stay valid, and removes the requirement "A preview pairs under a client name of its own". |
