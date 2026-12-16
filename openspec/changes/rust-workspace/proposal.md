# Proposal

## Why

The `rust` branch holds the protocol crate and `atv-probe` from spike S1, but no driver, no SDK
dependency, no dependency checks and no way to build the archive a Remote installs. Every later
migration change (M2 to M8) builds on a workspace that already enforces the project's rules and
produces an installable archive. M1 sets that up first, so problems with the build, the
dependencies or the SDK pin surface before any driver logic depends on them. Gate G1 is passed
and ADRs 0006 and 0007 decide the parts M1 implements.

## What Changes

- **The driver crate.** A new crate for the driver executable. It depends on `ucr-integration`
  pinned to a git revision (`b4295f0`). It starts, presents the metadata of its `driver.json`,
  serves the Integration API with the SDK's defaults, and logs as the SDK does. It has no
  entities and no setup yet: those are M3 and M4.
- **Workspace rules for every crate.**
  - Lints in `Cargo.toml`: `unsafe_code = forbid`, and clippy with warnings as errors in CI.
  - `rustfmt` and the toolchain pinned in `rust-toolchain.toml`.
  - The MPL-2.0 header in every source file, checked in CI.
- **Dependency checks** with `cargo deny`:
  - licences allowed for shipping on the Remote;
  - sources limited to crates.io and the named git repositories;
  - `ring`, `openssl-sys` and `native-tls` banned in the graph that is built (ADR 0006);
  - duplicate versions reported.
- **The list of third-party licences** is generated from the dependencies the build uses and
  goes into the archive.
- **The release build of ADR 0007.**
  - A static `aarch64-unknown-linux-musl` executable built natively on a hosted arm64 runner,
    with `lto`, one codegen unit, `strip` and `target-cpu=cortex-a55`.
  - Packed into the archive the `packaging-release` spec defines.
  - The version comes from `Cargo.toml`: at most 20 characters, checked against the tag.
- **Pre-release packaging.** Until the cutover, the archive's `driver.json` gets the identifier
  `androidtv_rs` and the name "Android TV (Rust preview)", so it installs next to the Python
  driver. Versions `0.20.0-alpha.N`, `-beta.N`, `-rc.N`.
- **CI** for pull requests and pushes to `rust`:
  - format, lint, tests, dependency checks, header check;
  - the generated protocol types are up to date;
  - an archive as a build artifact of every change.

  A version tag `v0.20.0-…` on `rust` creates a pre-release with the archive and its checksum,
  and does not replace the Python driver's "Development Build". No hosted macOS runners.

Not in M1: the client name of pre-releases (Q14) and the import of the Python configuration
belong to the changes that pair (M4) and store devices (M3). The parent manifest and sync of
ADR 0008 belong to M2.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `packaging-release`: four ADDED requirements, no change to existing ones:
  - a pre-release of the Rust driver is packaged with its own identifier and name;
  - every change of the `rust` branch produces an installable archive, and a version tag there
    creates a pre-release that leaves the Python driver's builds alone;
  - a build fails on a dependency whose licence or source is not allowed, or on a banned crate;
  - the list of third-party licences is generated from the build's dependencies and ships in
    the archive.

## Impact

**Integration API.** The driver serves the Integration API through the SDK, which speaks API
version 0.20.1. Its `driver.json` states the lowest Core API version it needs, 0.20.0, as the
Python driver does. In M1 the driver answers the messages the SDK handles itself (`get_driver_version`,
`get_driver_metadata`, `get_device_state`, `get_available_entities` with an empty list, `get_entity_states`,
entity subscriptions); there are no entity commands yet.

**Stored data and upgrades.** None. A pre-release runs under its own identifier, so the Remote
gives it its own configuration directory, and it stores nothing in M1. The Python driver and its
pairings are not touched. Entity identifiers are not affected.

**New dependencies** (all in the driver crate unless noted):

| Crate | Licence | Why |
|---|---|---|
| `ucr-integration` (git, `unfoldedcircle/integration-rust-sdk` at `b4295f0`) | MIT OR Apache-2.0 | The SDK. Brings `uc_api` (git, `unfoldedcircle/api-model-rs` `v0.24.0`, Apache-2.0) |
| `tokio` | MIT | Runtime (already in the workspace) |
| `tracing` | MIT | Logging (already in the workspace) |

Tools in CI only, not part of the archive: `cargo-deny` (MIT OR Apache-2.0) and a licence-list
generator, chosen in the design (`cargo-about`, MIT OR Apache-2.0, as the Home Assistant driver
uses).

**Code.**
- A new driver crate in `crates/`.
- `Cargo.toml` of the workspace: lints, release profile, workspace dependencies.
- `deny.toml` and the licence-list configuration.
- `.github/workflows/`: a check workflow and a build-and-release workflow next to the existing
  `atv-probe` and OpenSpec workflows.
- A packaging script.
- `driver.json` gains the fields the SDK reads.

**Systems.** Hosted arm64 Linux runners become part of the release path (ADR 0007).
