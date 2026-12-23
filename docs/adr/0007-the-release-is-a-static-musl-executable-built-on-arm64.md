# ADR 0007 — The release is a glibc executable built natively on arm64 in Debian 12

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-16                                                                          |
| **Amended**    | 2026-12-23: the executable is linked to the Remote's glibc (`aarch64-unknown-linux-gnu`, built natively on arm64 in the Debian 12 image of the toolchain) instead of a static musl executable, because musl does not resolve `.local` names through the system and resolves DNS differently (#314, change `glibc-build`). The file name stays; it was "The release is a static musl executable built natively on arm64" |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0006; [migration plan](../specs/rust-migration/PLAN.md) Q8, spike S3, change M1; baseline `packaging-release`, dispositions D-PK-1 to D-PK-9; change `glibc-build`; integration-home-assistant ADR 0004 (unfoldedcircle/integration-home-assistant#173) |

## Context

The driver runs on the Remote: 64-bit ARM Linux, battery powered, memory shared with the Remote's
own services. A custom-integration archive must run there without anything that is not part of
the archive or of the firmware (`packaging-release`).

The Python driver ships a PyInstaller bundle of 32 MB (84 MB unpacked), linked to the Remote's
glibc. The ways to build a Rust driver for the Remote:

- **gnu with the Remote's Buildroot toolchain** (`ucr2-toolchain` 1.0.1: GCC 10.3, glibc 2.33),
  as the Apple TV and Home Assistant drivers do. It runs on an x86-64 runner. The toolchain is a
  411 MB x86-64 download that needs relocation and a removed `usr` link before cargo can use it,
  and `target-cpu=cortex-a55` is set.
- **gnu natively on an arm64 runner**, in a container whose glibc is not newer than the Remote's.
  The runner's own Ubuntu 24.04 has glibc 2.39; the Debian 12 image of the Rust toolchain
  (`rust:<channel>-bookworm`) has 2.36.
- **Static musl**, as the SDK's template does with `cross` on an x86-64 runner. The same target
  builds natively on an arm64 runner without `cross`. `atv-probe` already builds on hosted arm64
  Linux runners. Hosted macOS runners are not used.

**Spike S3** (2026-12-16) built a skeleton driver with the Buildroot toolchain and with musl: the
SDK at `b4295f0` with the protocol crate, one media-player entity and one session. The
measurements ran in an arm64 Linux container on a developer machine, with a simulated TV and a
simulated Remote. They are not from a Remote, and a skeleton uses less memory than the finished
driver.

| Build | Executable | Compressed | Memory idle | With Remote and TV |
|---|---|---|---|---|
| gnu, Buildroot toolchain | 9.95 MB | 4.0 MB | 7.1 MB | 8.5 MB |
| gnu, Buildroot toolchain, LTO | 8.2 MB | 3.5 MB | 6.3 MB | 7.5 MB |
| musl static, native arm64 | 9.2 MB | 3.9 MB | 4.5 MB | 5.8 MB |
| musl static, native arm64, LTO | 7.8 MB | 3.5 MB | 3.9 MB | 5.3 MB |
| Python driver 0.10.1 (release) | 84 MB bundle | 32 MB | 53 MB | 55 MB |

"LTO" is `lto = true` with one codegen unit, as in the SDK's template. Memory is the resident set
(`VmRSS`). For the gnu builds it includes the shared C library, which on the Remote is shared with
other processes. The gnu build of S3 required `GLIBC_2.33` and the system's `libgcc_s`,
`libpthread`, `libm`, `libdl` and `libc`; the musl build needed nothing, and `aws-lc-sys`
(ADR 0006) built natively with gcc 15.2 in an Alpine container. The firmware of a current Remote
has glibc 2.38 (`ldd (Arm) 2.38`, read on a Remote by the maintainers, 2026-12-16). The Python
bundle needs `GLIBC_2.30`.

From these measurements this ADR first decided a static musl executable (2026-12-16).

**Name resolution** (#314, 2026-12-23) decided against it. musl has no Name Service Switch: it
ignores `/etc/nsswitch.conf`, reads only `/etc/hosts` and asks the DNS servers of
`/etc/resolv.conf` itself. The Remote's `nsswitch.conf` has `mdns4_minimal` (maintainers,
2026-12-23), so a program linked to glibc, as the Python driver is, resolves `.local` names there.
The musl build does not: a TV entered in the advanced setup by a `.local` name cannot be reached,
and a TV the Python driver stored by such a name is not connected after the upgrade. musl's DNS
resolver also differs from glibc's: it asks every name server at once and takes the first answer,
also a "does not exist"; an error for the IPv6 question fails the whole lookup; a name with a dot
gets no search domain. That affects host names of TVs and the driver's internet requests.
integration-home-assistant decided the same for the same reason (its ADR 0004).

The driver at `5a11967`, built both ways (change `glibc-build`, design CSA; measured in arm64
containers, idle without a TV):

| Build | Executable | Archive | Libraries | Memory idle |
|---|---|---|---|---|
| musl static, CI | 14.8 MB | 6.97 MB | none | 20.3 MB |
| gnu, `rust:1.99.1-bookworm` | 15.5 MB | 7.01 MB | `libgcc_s.so.1`, `libm.so.6`, `libc.so.6`; `GLIBC_2.34` | 22.4 MB |

`GLIBC_2.34` is the version of `__libc_start_main` and the thread functions, which glibc 2.34
moved into `libc.so.6`; every executable linked against glibc 2.34 or newer needs it.

## Decision

1. **The archive holds one executable for `aarch64-unknown-linux-gnu`, dynamically linked to the C
   library of the firmware.** It needs glibc 2.34 or newer. Host names are resolved by the system,
   as for every other program on the Remote.
2. **It is built natively on a hosted arm64 Linux runner, in the Debian 12 image of the pinned
   Rust toolchain** (`rust:<channel>-bookworm`). Its glibc (2.36) is older than the Remote's
   (2.38). The image's Debian release is raised only to one whose glibc the Remote has. No `cross`,
   no toolchain download, no x86-64 emulation.
3. **The release profile** is `lto = true`, `codegen-units = 1`, `strip = true`, built with
   `-C target-cpu=cortex-a55`. Production builds for the Remote have used that CPU target from the
   start (maintainers, 2026-12-16). The release build sets it for the driver; it is not set in
   `.cargo/config.toml`, where it would also apply to `atv-probe`'s arm64 Linux build and to builds
   on arm64 Linux machines. `panic` is not set to `abort`, because the SDK relies on unwinding to
   isolate panics.
4. **The archive follows `packaging-release`:**
   - `bin/driver`, `driver.json`, `LICENSE` and `version.txt`, plus `config/` only for data files
     the driver ships as files;
   - named `uc-intg-androidtv-<version>-aarch64.tar.gz`, with a SHA-256 hash file;
   - a version of at most 20 characters, taken from `Cargo.toml`;
   - the driver identifier and name written into `driver.json` by the packaging (`androidtv_rs`
     and "Android TV (Rust preview)" until the cutover).
5. **The firmware build is not changed by this.** It builds the built-in driver with its own
   toolchain, also linked to glibc. A custom archive built another way is fine as long as it is
   compatible, and better if it needs no Buildroot toolchain (maintainers, 2026-12-16). The code
   stays portable Rust that also builds for `aarch64-unknown-linux-musl`.

### Alternatives considered

- **Static musl, natively on arm64** (decided first, 2026-12-16). Rejected 2026-12-23: it does
  not resolve `.local` names through the system, and its DNS resolver fails where glibc's
  succeeds (#314). It used less memory and did not depend on the firmware's C library.
- **musl, with `.local` names resolved by the driver through mDNS.** The DNS differences stay, and
  it is a resolver of the driver's own for what the system already does.
- **gnu with the Buildroot toolchain, as the reference drivers.** Not chosen: CI needs a 411 MB
  x86-64 toolchain with a relocation and a removed link before cargo works. It stays the option if
  a firmware the driver supports has a glibc older than 2.34: the executable then needs 2.33.
- **gnu on the runner's own Ubuntu.** Rejected: its glibc (2.39) is newer than the Remote's.
- **musl with `cross` on x86-64, as the SDK's template.** The same name resolution as static musl.

## Consequences

**Positive**

- Names are resolved as for the Python driver and every other program on the Remote: `.local`
  names, and DNS with glibc's rules.
- The same C library as the firmware build and the Python driver.
- A simple CI build with no external toolchain to keep current.
- Still a fraction of the memory and of the archive size of the Python driver.

**Negative / costs**

- The archive depends on the firmware's glibc: 2.34 or newer. A newer glibc keeps the old symbol
  versions; an older firmware cannot run it.
- More memory than musl: in the measurements above about 2 MB idle, partly the shared C library.
  glibc's allocator keeps arenas per thread and can grow more under load (integration-home-assistant
  measured 17.7 MB against 6.7 MB for a driver that read 2,000 entities 20 times). An allocator or
  allocator tuning is a separate decision.
- The Debian release of the build image and the toolchain are raised together, and not beyond the
  Remote's glibc. A toolchain without a Debian 12 image needs a new decision.
- It differs from the Apple TV and Home Assistant drivers of today, whose CI uses the Buildroot
  toolchain.
- Hosted arm64 runners are a dependency of the release.

### Not verified

- **On a Remote:** that the archive installs and starts, a TV added by its `.local` name, its
  memory after a day compared with the musl build, and the number of Tokio worker threads, which
  follows the core count (change `glibc-build`, device checks).
- **The oldest firmware the driver supports and its glibc** (change `glibc-build`, open question).
  A current Remote has 2.38; a firmware built with the Buildroot toolchain may have 2.33.
- The effect of `cortex-a55` on size and memory; the spike's builds were measured without it.
