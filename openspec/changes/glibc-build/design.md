# Design

## Context

See proposal.md for why. Constraints: ADR 0007 (the release build, amended in place by this
change), ADR 0006 (`aws-lc-sys` builds for the target with a C compiler), the living spec
`packaging-release` ("The archive runs on the Remote without anything else"), and the change
`rust-workspace` (design D3, D5, D6, D7: the release profile, the build job, `cargo deny`, the
licence list), which is implemented and waits only for its device checks.

### Decision of the maintainers (2026-12-23)

The release executable is built for `aarch64-unknown-linux-gnu`, dynamically linked to the
Remote's glibc, instead of a static `aarch64-unknown-linux-musl` executable. The Remote's
`/etc/nsswitch.conf` has `mdns4_minimal`, so a program linked to glibc resolves `.local` names
there. Not open for discussion; this design decides how.

### Current State Analysis

Measured against `rust` at `5a11967` (#313), the SDK `integration-rust-sdk` at `4889755`
(`Cargo.toml:64-65`), and the CI build of that commit (run 51383592870, archive
`uc-intg-androidtv-0.20.0-alpha.0g5a119-aarch64.tar.gz`). There is no Python code to replace: the
Python driver is a PyInstaller bundle linked to the Remote's glibc, and `getaddrinfo` of that glibc
resolved its names.

**The build.**
- `.github/workflows/build.yml:1-4`: the header names "a static aarch64-unknown-linux-musl
  executable built natively on a hosted arm64 runner".
- `:32` `TARGET: aarch64-unknown-linux-musl`; `:38-39` `RUST_IMAGE: rust:1.99.1-alpine`, "Must
  match rust-toolchain.toml".
- `:80-83` the check `[ "$RUST_IMAGE" = "rust:${channel}-alpine" ]`.
- `:85-92` the build: `docker run` of the image on the `ubuntu-24.04-arm` runner (`:44`),
  `apk add --no-cache build-base`, then `cargo build --locked --release -p intg-androidtv
  --target $TARGET`.
- `:94-102` packaging from `target/$TARGET/release/intg-androidtv` with `tools/package.sh`.
- `rust-toolchain.toml:3` `channel = "1.99.1"`. `Cargo.toml:78-81` the release profile: `lto =
  true`, `codegen-units = 1`, `strip = true`.
- `.cargo/config.toml:1-4`: `-C target-cpu=cortex-a55` for `[target.aarch64-unknown-linux-musl]`
  only, "so tests and builds for the host are not affected".

**The checks.**
- `deny.toml:5-9`: the graph `cargo deny` checks is that of `aarch64-unknown-linux-musl`,
  `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc`.
- `about.toml:1-3` (the command in a comment) and `:18` (`targets`), `.github/workflows/ci.yml:129-133`
  (the licence list check) and `CONTRIBUTING.md:69-72` (the command for contributors) name
  `aarch64-unknown-linux-musl`.
- `git grep -n musl` outside `openspec/changes/archive/` finds, besides these: ADR 0006 `:33`
  (spike S3, history), ADR 0007, `docs/adr/README.md:39` (its title),
  `docs/specs/rust-migration/PLAN.md:255`, `:342`, `:363`, `docs/specs/rust-migration/research.md:248`
  (research of the SDK's template, history), and the artifacts of the open changes. In those
  changes every line that names musl is a checked task or the record of a decision taken then
  (`rust-workspace` design D3, D5, tasks 1.2, 3.2, 4.1; `app-metadata` design, tasks 1.1;
  `connect-wait` and `reconnect-policy` tasks 1.3; `setup-flow` design :535; the `adr.md` of every
  open change). No open task runs a command with the musl target.

**`atv-probe`.** `.github/workflows/atv-probe.yml:55-73` builds it with `--target
aarch64-unknown-linux-gnu` on an arm64 runner, among others. It is built with the repository's
`.cargo/config.toml`, so a `[target.aarch64-unknown-linux-gnu]` entry there would apply to it.

**Where the driver resolves a name.** Each one hands the TV's address, an IP address or a host
name, to the system:
- the TV connection and the pairing: `TcpStream::connect((host, port))`,
  `crates/androidtv-remote/src/tls.rs:153`;
- the SHIELD's app service: the same, `crates/shield-remote/src/tls.rs:196`;
- ADB: `crates/adb-client/src/client.rs:497`;
- Google Cast: `tokio::net::lookup_host`, `crates/intg-androidtv/src/device/task.rs:2653-2670`;
- the internet: `reqwest` with its default resolver, which calls `getaddrinfo` on a blocking thread
  (`crates/intg-androidtv/src/metadata/mod.rs:267`, and the SDK's artwork download).

The advanced setup asks for "the IP address or the host name of the Android TV"
(`crates/intg-androidtv/locales/en_US.json:139`), accepts letters, digits and `.-:_%`
(`src/setup/search.rs:561-567`) and stores the address as entered. Each attempt of the remote
connection is bounded by `ATTEMPT_LIMIT` = 10 s, the lookup included
(`src/device/machine.rs:34`); the setup by `ADDRESS_LIMIT` = 20 s (`src/setup/search.rs:41`).

**What the musl build does with a name** (measured, 2026-12-23, arm64 containers on a developer
machine; Debian 12 with `libnss-mdns` 0.15.1 and `avahi-daemon` 0.8, `hosts: files
mdns4_minimal [NOTFOUND=return] dns`; a second container announcing `tv-test.local` by mDNS and
accepting TCP on 6466; a Python driver configuration with a TV at `tv-test.local` and a
throwaway identity; a script in the place of the Remote subscribing to the entities):
- `getent hosts tv-test.local` resolves it to the second container.
- The CI archive of `5a11967` (musl): every attempt fails after 5 s with "connection failed:
  failed to lookup address information: Try again"; no TCP connection reaches the second
  container.
- The same commit built for gnu (D1): the TCP connection reaches the second container on 6466
  ("the TV closed the connection", since it is no TV).

**The gnu build of `5a11967`** (D1, built locally in `rust:1.99.1-bookworm` on arm64 as D2 does,
with `-C target-cpu=cortex-a55`, packaged with `tools/package.sh`):

| | musl (CI, `5a11967`) | gnu, Debian 12 |
|---|---|---|
| `bin/driver` | 14,833,832 bytes, static | 15,489,504 bytes, dynamic, interpreter `/lib/ld-linux-aarch64.so.1` |
| Archive | 6,973,351 bytes | 7,006,779 bytes |
| Libraries needed | none | `libgcc_s.so.1`, `libm.so.6`, `libc.so.6` |
| Highest symbol versions | — | `GLIBC_2.34`, `GCC_4.2.0` |
| Resident set, idle, no TV, 4 CPUs | 20.3 MB | 22.4 MB |

`GLIBC_2.34` comes from `__libc_start_main`, `dlsym` and the `pthread_*` functions, which glibc
2.34 moved into `libc.so.6`; every executable linked against glibc 2.34 or newer needs it. The
next lower versions are `GLIBC_2.33`, `2.32`, `2.30` and `2.29`. The image has glibc 2.36 and
gcc 12.2. The resident set was read from `/proc/<pid>/status` 8 s after the start in
`debian:12-slim` with `--cpuset-cpus=0-3`, twice each, the same both times; the gnu figure
includes the pages of the shared C library. The skeleton of spike S3 used less (ADR 0007); the
driver holds its built-in tables now.

`cargo tree -e normal` of `intg-androidtv` is the same for both targets, and `ring`,
`openssl-sys` and `native-tls` are not in the gnu graph. `cargo about` gives the same
`THIRD-PARTY-LICENSES.md` for both targets.

**What the driver needs of the firmware.** `driver.json:4` declares `"min_core_api": "0.20.0"`, as
the Python driver does on `main`; the SDK at the pin speaks the Integration API 0.20.1
(`ucr-integration` `src/lib.rs:49`). Neither this repository nor the Core API's changelog names the
firmware that brought the Core API 0.20.0, or the glibc of a firmware. Known: a current Remote has
glibc 2.38 (ADR 0007, read by the maintainers on 2026-12-16); the Remote's Buildroot toolchain
`ucr2-toolchain` 1.0.1 has glibc 2.33, so a firmware built with it may have 2.33; the Python
bundle needs `GLIBC_2.30` (ADR 0007). The maintainers confirmed on 2026-12-23 that glibc 2.34 is
fine: every firmware the driver supports has it or a newer one.

**Toolchain images.** Docker Hub has `rust:1.99.1-bookworm` for arm64 (Debian 12, glibc 2.36),
and `-trixie` (Debian 13, glibc 2.41, newer than the Remote's). The Debian 11 images end with
`rust:1.98.0-bullseye` (2026-08-25); there is none for 1.99.1.

### Traceability

| Requirement (`device-discovery`) | Evidence |
|---|---|
| A TV can be added by its `.local` host name | #314; the Remote's `nsswitch.conf` with `mdns4_minimal` (maintainers, 2026-12-23); the Python driver takes what is entered in its field "IP address" as the address (`main`, `src/setup_flow.py:78-79`, `:359`) and connects with `asyncio` (`androidtvremote2`), which resolves through the glibc of the Remote; the Rust driver's setup text "Enter the IP address or the host name of the Android TV" (`locales/en_US.json:139`); the CSA's measurement |

## Goals / Non-Goals

**Goals:**
- The release executable resolves names as every other program on the Remote does.
- A build as simple as today's: hosted arm64 runner, the toolchain's own image, no external
  toolchain.
- The requirement on the firmware is measured and written down.

**Non-Goals:**
- No change of the driver's code; no resolver of the driver's own.
- No allocator crate and no tuning of glibc's allocator by environment variables. If the memory on
  a Remote calls for it, that is a separate decision with its own dependency.
- No change of `atv-probe` or its workflow.
- No container image and no other architecture (D-PK-8 stays deferred).

## Decisions

### D1 The target is `aarch64-unknown-linux-gnu`, linked to the firmware's glibc

`TARGET: aarch64-unknown-linux-gnu` in `build.yml`. The executable is dynamically linked: the C
library, `libm` and `libgcc_s` of the firmware, the interpreter `/lib/ld-linux-aarch64.so.1`. It
needs `GLIBC_2.34` or newer (CSA). Every lookup of a host name goes through the system's
`getaddrinfo` and its `nsswitch.conf`: `.local` names through `mdns4_minimal`, DNS with glibc's
rules. No code changes for it (CSA, "Where the driver resolves a name").

*Alternatives:* keep musl and resolve `.local` names in the driver by mDNS: the DNS differences
of #314 stay, and it is a resolver of the driver's own for what the system does already. glibc
statically linked: it loads the NSS modules only from the same glibc version at run time, so it
would depend on the firmware's glibc anyway.

### D2 Built natively on arm64 in the Debian 12 image of the pinned toolchain

`RUST_IMAGE: rust:1.99.1-bookworm` on the `ubuntu-24.04-arm` runner, as today with Alpine. The
image has gcc for `aws-lc-sys` (ADR 0006) and the target installed as its host, so the build step
is `cargo build --locked --release -p intg-androidtv --target $TARGET` without installing
anything. The step that compares the image with `rust-toolchain.toml` expects
`rust:${channel}-bookworm`.

Debian 12's glibc (2.36) is older than the Remote's (2.38). The executable takes the symbol
versions of the glibc it is linked against, so a newer Debian image can raise the requirement; the
image's Debian release is raised only to one whose glibc the Remote has. Debian 13 (glibc 2.41)
is not.

*Alternatives:*
- *The runner's own Ubuntu 24.04 (glibc 2.39)*: newer than the Remote's.
- *The Buildroot toolchain on x86-64* (glibc 2.33, ADR 0007): a 411 MB download with manual
  steps, not needed: every firmware the driver supports has glibc 2.34 or newer (maintainers,
  2026-12-23).
- *`cross`*: an x86-64 runner with emulation or a cross C compiler for `aws-lc-sys`; nothing gained
  over a native build.

### D3 `target-cpu=cortex-a55` is set by the release build, not in `.cargo/config.toml`

Production builds for the Remote use `-C target-cpu=cortex-a55` (ADR 0007 item 3). Today the
setting is in `.cargo/config.toml` for the musl target, which only the release build uses. Moved to
`[target.aarch64-unknown-linux-gnu]` there, it would also apply to:
- the `aarch64-unknown-linux-gnu` build of `atv-probe` (`atv-probe.yml:57`), a tool users run on
  any 64-bit ARM Linux computer, also on one whose processor lacks instructions of the Cortex-A55,
  such as a Raspberry Pi 4 (Cortex-A72);
- every build and test on an arm64 Linux machine without `--target`, build scripts included.

So the release build sets it itself: the `docker run` of the build step passes
`CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-cpu=cortex-a55"`, and
`.cargo/config.toml` is removed (it holds nothing else). With `--target` Cargo applies these flags
to the code of the executable, not to build scripts and procedural macros, which run on the build
machine. integration-home-assistant decided the same split
(its ADR 0004 item 4).

*Alternative:* keep it in `.cargo/config.toml` and turn it off in the workflow of `atv-probe`: that
changes `atv-probe`'s build, and still affects builds on arm64 Linux machines.

### D4 The dependency and licence checks name the gnu target

- `deny.toml` `targets`: `aarch64-unknown-linux-gnu` instead of `-musl`, so `cargo deny` checks the
  graph that is built for the Remote. The bans of ADR 0006 are checked against it.
- `about.toml` (`targets` and the comment), `ci.yml` and `CONTRIBUTING.md`: `cargo about generate
  --locked --target aarch64-unknown-linux-gnu …`.
- `THIRD-PARTY-LICENSES.md` is regenerated; it is expected unchanged, because the graph and the
  licences are the same for both targets (CSA). The C library of the firmware is not shipped in the
  archive and is not listed, as it was not for the Python bundle's use of it.

### D5 Records

- ADR 0007 is amended in place (`docs/adr/README.md`): an `Amended` row, the decision, the
  alternatives (static musl becomes a rejected alternative, with the name-resolution reason; gnu
  natively on arm64 is no longer rejected, because the Debian 12 image's glibc is older than the
  Remote's) and the consequences. The measurements of spike S3 stay as history. The file name stays
  (ADRs are linked); the title inside and in the index changes.
- ADR 0006 is not changed: its context says what spike S3 built, which stays true; `aws-lc-sys`
  builds in the Debian 12 image (CSA).
- The artifacts of other open changes are not edited: every line there that names musl records
  what was done or decided then (CSA). The change `rust-workspace` waits for its device check 5.1,
  which this change's archive now serves.
- `docs/specs/rust-migration/PLAN.md` (Q8, the S3 line, the row of the crypto provider) and the
  header of `build.yml` state the new decision.

### Bounds

None new. The lookup of a name stays inside the bounds that cover it today: an attempt of the
remote connection, and of the Cast, SHIELD and ADB connections, takes at most 10 s, the lookup
included (`ATTEMPT_LIMIT`, `CAST_ATTEMPT_LIMIT`, `SHIELD_ATTEMPT_LIMIT`, `ADB_ATTEMPT_LIMIT`,
`src/device/machine.rs:34-59`); the setup's address 20 s (`ADDRESS_LIMIT`). A lookup that takes longer fails the attempt as a timeout, and the next attempt
follows the reconnection policy.

### What the SDK does not provide

Nothing. The SDK does not choose the C library; its template builds static musl with `cross`. The
artwork download of the SDK uses `reqwest`'s default resolver and so resolves through the system as
well.

## Risks / Trade-offs

- [A firmware with glibc older than 2.34] → the archive does not start there ("version
  `GLIBC_2.34' not found"). Every firmware the driver supports has 2.34 or newer (maintainers,
  2026-12-23); the current Remote has 2.38.
- [A firmware update changes the C library] → glibc keeps its old symbol versions, so a newer glibc
  runs the executable; only an older one breaks it. The firmware build itself is linked to glibc.
- [More memory than musl] → the S3 skeleton used 7.5 MB against 5.3 MB with a Remote and a TV, the
  current driver idle 22.4 MB against 20.3 MB (CSA), partly the shared C library. glibc's allocator
  keeps arenas per thread and can grow more under load: integration-home-assistant measured 17.7 MB
  against 6.7 MB after 20 reads of 2,000 entities (#173). This driver holds little data and few
  threads (Tokio's workers follow the core count), but it is unmeasured on a Remote. Device check:
  the resident set after a day with two TVs, against the musl build. A remedy (an allocator crate,
  `MALLOC_ARENA_MAX`) is a separate decision.
- [The lookup of a `.local` name is slow] → `nss-mdns` asks the network's DNS server whether it
  serves `.local` before it asks by mDNS. In the containers above, whose DNS server did not answer
  that question, each lookup took 8 s; with a DNS server that answers, 5 ms. The Python driver had
  the same. A lookup inside the 10 s of an attempt leaves less time for the connection; one that
  takes longer fails the attempt as a timeout, and the driver tries again. Device check: the time
  from "connecting" to the connection with a `.local` name.
- [The Debian 12 image is no longer built for a newer toolchain] → the image and the toolchain are
  raised together; the CI step fails when they differ. A newer Debian has a newer glibc (D2), so a
  toolchain without a Debian 12 image needs a new decision (an older glibc through the Buildroot
  toolchain, or a Remote with a newer glibc).
- [`atv-probe` or a developer's arm64 build gets the Remote's CPU target] → not set in
  `.cargo/config.toml` (D3).

## Migration Plan

One implementation pull request, stacked on the plan: the workflows, `deny.toml`, `about.toml`,
`CONTRIBUTING.md`, `.cargo/config.toml` removed, `THIRD-PARTY-LICENSES.md` regenerated, the
`CHANGELOG.md` entry. Nothing stored changes, so an installation keeps its TVs and pairings; a TV
stored by a `.local` name is connected by it again.

Verification target:
- the gates of CI (`cargo fmt`, `cargo clippy`, `cargo test`, `cargo deny`, the licence list, the
  headers, OpenSpec);
- the archive build of CI on the pull request: `file`, the libraries needed, the highest symbol
  version, the sizes, compared with the CSA;
- the executable from the CI archive started in an arm64 Debian 12 container: it listens and ends
  on SIGTERM; and the `.local` test of the CSA with it;
- device checks on a Remote (tasks): installation and start, a TV added by its `.local` name, the
  Google Play lookup and artwork, the resident set after a day against the musl build. There is no
  unit test: no code changes, and what changes is which C library resolves.

## Deviations

Recorded by the implementing pull request.

- **None from the decisions.** The CI build of the implementation (run 51409276915, commit
  `eb7f2c5`) matches the CSA: `bin/driver` 15,489,504 bytes, "ELF 64-bit LSB pie executable, ARM
  aarch64, dynamically linked, interpreter /lib/ld-linux-aarch64.so.1, for GNU/Linux 3.7.0,
  stripped"; `NEEDED` `libgcc_s.so.1`, `libm.so.6`, `libc.so.6`; highest versions `GLIBC_2.34` and
  `GCC_4.2.0`; archive 7,006,897 bytes. The CPU target reaches the build from the workflow: the
  executable has the same instructions of the Cortex-A55 (`ldapr`, LSE atomics) as the musl build
  of `5a11967`. In `debian:12-slim` on arm64 it listens and ends on SIGTERM with exit code 0
  (22.4 MB resident, idle); with nss-mdns and avahi it resolves a TV stored as `tv-test.local` and
  reaches it.
- **`THIRD-PARTY-LICENSES.md` is unchanged**: the licence check of CI passes with the gnu target.
- **CI of the stacked pull request** runs by `workflow_dispatch` on its branch, because the
  workflows run on pull requests against `rust` only.

## Open Questions

None. The oldest firmware the driver must run on was answered by the maintainers on 2026-12-23:
glibc 2.34 is fine, every firmware the driver supports has it or a newer one (CSA).
