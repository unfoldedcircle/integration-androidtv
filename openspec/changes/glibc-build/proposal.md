# Proposal

## Why

The release archive of the Rust driver holds a static `aarch64-unknown-linux-musl` executable
(ADR 0007). musl has no Name Service Switch: it ignores `/etc/nsswitch.conf`, reads only
`/etc/hosts` and asks the DNS servers of `/etc/resolv.conf` itself. The Remote resolves `.local`
names through `mdns4_minimal` in its `nsswitch.conf` (maintainers, 2026-12-23), and the Python
driver, a PyInstaller bundle linked to the Remote's glibc, resolved them. The Rust driver does not
(#314):

- A TV entered in the advanced setup by a `.local` name ("Enter the IP address or the host name of
  the Android TV") cannot be reached; the setup ends with "timeout".
- A TV the Python driver stored with a `.local` name is not connected after the upgrade, until the
  search for a moved TV replaces the name with an IP address.
- musl's DNS resolver also behaves differently from glibc's: it asks every name server at once and
  takes the first answer, also a "does not exist"; an error for the IPv6 question fails the whole
  lookup; a name with a dot gets no search domain. That affects host names of TVs and the
  driver's internet requests (the Google Play lookup and artwork downloads).

The maintainers decided on 2026-12-23 that the release executable links the Remote's glibc.
integration-home-assistant decided the same for the same reason
(unfoldedcircle/integration-home-assistant#173).

## What Changes

- **The release executable is built for `aarch64-unknown-linux-gnu`** and linked dynamically to
  the C library of the Remote's firmware, instead of a static musl executable. Names are resolved
  by the system, as for the Python driver and every other program on the Remote.
- **It is built natively on the hosted `ubuntu-24.04-arm` runner, in the Debian 12 image of the
  pinned toolchain** (`rust:1.99.1-bookworm`), instead of `rust:1.99.1-alpine`. No Buildroot
  toolchain, no `cross`, no emulation. The image's glibc is 2.36, older than the Remote's 2.38;
  the executable needs `GLIBC_2.34` (design CSA, measured).
- **The CPU target of the Remote** (`target-cpu=cortex-a55`) is set by the release build itself,
  and `.cargo/config.toml` is removed: as an entry for the gnu target there it would also apply to
  the arm64 Linux build of `atv-probe` and to builds on arm64 Linux machines (design D3).
- **The dependency and licence checks** (`deny.toml`, `about.toml`, the licence check of CI,
  `CONTRIBUTING.md`) name `aarch64-unknown-linux-gnu`; `THIRD-PARTY-LICENSES.md` is regenerated
  for it.
- **ADR 0007 is amended in place** (before the first stable release, `docs/adr/README.md`): the
  decision, the alternatives and the consequences; the measurements of spike S3 stay as history.
- No code of the driver changes. The places that resolve a name (the TV connection and pairing,
  the SHIELD's app service, ADB, Google Cast, `reqwest`) already leave it to the system's resolver.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `device-discovery`: ADDED "A TV can be added by its `.local` host name" (an entered or stored
  `.local` name and a name of the local DNS are resolved as on the rest of the Remote).

`packaging-release` is not changed: "The archive runs on the Remote without anything else" allows
a library that is part of the firmware, and the C library is.

## Impact

- **Integration API.** Not affected: the SDK and the messages do not change. The driver needs the
  Core API 0.20.0 (`min_core_api` in `driver.json`), as before.
- **Dependencies.** No new dependency. The C library of the firmware becomes a runtime
  requirement of the archive: glibc 2.34 or newer (design D1), which every firmware the driver
  supports has (maintainers, 2026-12-23).
- **Existing installations.** Nothing stored changes: configuration, pairing identities and entity
  identifiers stay. A TV stored with a `.local` name by the Python driver is connected by that name
  again after the upgrade.
- **Memory.** Higher than with musl: the S3 skeleton measured 7.5 MB against 5.3 MB with a Remote
  and a TV, partly the shared C library; the current driver idle 22.4 MB against 20.3 MB in a
  container. glibc's allocator can grow more under load (design Risks). Checked on a Remote (device
  checks).
- **CI and build.** `.github/workflows/build.yml` (target, image, image check, build step with
  the CPU target, header), `.github/workflows/ci.yml` (licence list), `.cargo/config.toml`
  (removed), `deny.toml`, `about.toml`, `CONTRIBUTING.md`, `THIRD-PARTY-LICENSES.md`. `atv-probe`
  already builds for `-gnu` on Linux; its workflow is not changed, and its build keeps no CPU
  target.
- **Docs.** ADR 0007 (amended) and its title in `docs/adr/README.md`;
  `docs/specs/rust-migration/PLAN.md` (Q8, S3, the crypto provider row); `CHANGELOG.md`.
- **User-visible texts.** None.
