# ADR 0007 — The release is a static musl executable built natively on arm64

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Proposed                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-16                                                                          |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0006; [migration plan](../specs/rust-migration/PLAN.md) Q8, spike S3, change M1; baseline `packaging-release`, dispositions D-PK-1 to D-PK-9 |

## Context

The driver runs on the Remote: 64-bit ARM Linux, battery powered, memory shared with the Remote's
own services. A custom-integration archive must run there without anything that is not part of
the archive or of the firmware (`packaging-release`).

The Python driver ships a PyInstaller bundle of 32 MB (84 MB unpacked). Two ways to build a Rust
driver for the Remote are in use:

- **gnu with the Remote's Buildroot toolchain** (`ucr2-toolchain` 1.0.1: GCC 10.3, glibc 2.33),
  as the Apple TV and Home Assistant drivers do. It runs on an x86-64 runner. The toolchain is a
  411 MB x86-64 download that needs relocation and a removed `usr` link before cargo can use it,
  and `target-cpu=cortex-a55` is set.
- **Static musl**, as the SDK's template does with `cross` on an x86-64 runner. The same target
  builds natively on an arm64 runner without `cross`. `atv-probe` already builds on hosted arm64
  Linux runners. Hosted macOS runners are not used.

Spike S3 built a skeleton driver both ways: the SDK at `b4295f0` with the protocol crate, one
media-player entity and one session. The measurements ran in an arm64 Linux container on a
developer machine, with a simulated TV and a simulated Remote. They are not from a Remote, and a
skeleton uses less memory than the finished driver.

| Build | Executable | Compressed | Memory idle | With Remote and TV |
|---|---|---|---|---|
| gnu, Buildroot toolchain | 9.95 MB | 4.0 MB | 7.1 MB | 8.5 MB |
| gnu, Buildroot toolchain, LTO | 8.2 MB | 3.5 MB | 6.3 MB | 7.5 MB |
| musl static, native arm64 | 9.2 MB | 3.9 MB | 4.5 MB | 5.8 MB |
| musl static, native arm64, LTO | 7.8 MB | 3.5 MB | 3.9 MB | 5.3 MB |
| Python driver 0.10.1 (release) | 84 MB bundle | 32 MB | 53 MB | 55 MB |

"LTO" is `lto = true` with one codegen unit, as in the SDK's template. Memory is the resident set
(`VmRSS`). For the gnu builds it includes the shared C library, which on the Remote is shared with
other processes.

What the builds need:
- **The gnu build** requires `GLIBC_2.33` and the system's `libgcc_s`, `libpthread`, `libm`,
  `libdl` and `libc`. The firmware of a current Remote has glibc 2.38 (`ldd (Arm) 2.38`, read on a
  Remote by the maintainers, 2026-12-16), so it runs there. The Python bundle needs `GLIBC_2.30`.
- **The musl build** needs nothing: `aws-lc-sys` (ADR 0006) built natively with gcc 15.2 in an
  Alpine container.

## Decision

1. **The archive holds one statically linked executable** for `aarch64-unknown-linux-musl`. It
   does not depend on the C library of the firmware.
2. **It is built natively on a hosted arm64 Linux runner,** with the C compiler of a musl system
   (an Alpine container on the runner, or `musl-tools`). No `cross`, no toolchain download, no
   x86-64 emulation.
3. **The release profile** is `lto = true`, `codegen-units = 1`, `strip = true`, built with
   `-C target-cpu=cortex-a55`. Production builds for the Remote have used that CPU target from the
   start (maintainers, 2026-12-16). `panic` is not set to `abort`, because the SDK relies on
   unwinding to isolate panics.
4. **The archive follows `packaging-release`:**
   - `bin/driver`, `driver.json`, `LICENSE` and `version.txt`, plus `config/` only for data files
     the driver ships as files;
   - named `uc-intg-androidtv-<version>-aarch64.tar.gz`, with a SHA-256 hash file;
   - a version of at most 20 characters, taken from `Cargo.toml`;
   - the driver identifier and name written into `driver.json` by the packaging (`androidtv_rs`
     and "Android TV (Rust preview)" until the cutover).
5. **The firmware build is not changed by this.** It builds the built-in driver with its own
   toolchain. A custom archive built another way is fine as long as it is compatible, and better
   if it needs no Buildroot toolchain (maintainers, 2026-12-16). The code stays portable Rust that
   also builds for `aarch64-unknown-linux-gnu`; the spike showed this with the Buildroot
   toolchain.

### Alternatives considered

- **gnu with the Buildroot toolchain, as the reference drivers.** Not chosen:
  - The binary is tied to the glibc of the firmware (2.33 or newer; a Remote has 2.38 today), so
    a firmware update is one more thing that can break it.
  - CI needs a 411 MB x86-64 toolchain with a relocation and a removed link before cargo works.
  - It measured more memory, partly from the shared C library.

  It stays the fallback if the maintainers want the custom archive built like the firmware.
- **musl with `cross` on x86-64, as the SDK's template.** It produces the same kind of
  executable, through Docker images that `cross` maintains. Building `aws-lc-sys` in those images
  was not tried in the spike. Not needed while arm64 runners are available.
- **gnu natively on an arm64 runner.** Rejected: the runner's glibc (2.35 and newer) is newer
  than the Remote's.

## Consequences

**Positive**

- About a tenth of the memory and of the archive size of the Python driver, by the skeleton's
  measure.
- One executable without library dependencies. The same archive works on any aarch64 Linux, also
  for a container image later (D-PK-8).
- A simple CI build with no external toolchain to keep current.

**Negative / costs**

- musl's memory allocator is slower than glibc's under contention. A driver with a few
  connections does not contend; if profiling on a Remote shows otherwise, an allocator is a
  separate decision with its own dependency.
- It differs from the Apple TV and Home Assistant drivers, whose CI uses the Buildroot toolchain.
- Hosted arm64 runners are a dependency of the release. If they fail, `cross` on x86-64 is the
  fallback.

### Not verified

- **On a Remote:** that the archive installs and starts, its memory and CPU, and the number of
  Tokio worker threads, which follows the core count. The skeleton runs on a Remote in M3; M1
  confirms with a pre-release.
- The musl builds of the spike were measured without `target-cpu`; the effect of `cortex-a55` on
  size and memory is expected to be small and is measured in M1.
- Older firmware versions than the one read (glibc 2.38). It matters only for the fallback.
