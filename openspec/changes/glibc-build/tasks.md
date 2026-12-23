# Tasks

One implementation pull request, stacked on the plan. Phases 1 and 2 are file-disjoint and can
run in parallel; phase 3 needs both, phase 4 needs the pull request's CI run. Group 5 is for the
maintainers on a Remote.

No phase changes the driver's code, so there is no new unit test: what changes is which C library
resolves names, and that is verified by the archive in phase 4 and on a Remote in group 5.

## 1. The build (`.github/workflows/build.yml`, `.cargo/config.toml`)

- [x] 1.1 `TARGET: aarch64-unknown-linux-gnu`; `RUST_IMAGE: rust:1.99.1-bookworm`; the image check expects `rust:${channel}-bookworm` (design D2).
- [x] 1.2 The build step runs `cargo build --locked --release -p intg-androidtv --target $TARGET` in the image without installing packages, and passes `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-cpu=cortex-a55"` into the container (design D3). Remove `.cargo/config.toml`. Verify that `git grep -n target-cpu -- ':!openspec' ':!docs'` finds only `build.yml`, and that `cargo build -v -p intg-androidtv` for the host passes no `target-cpu`.
- [x] 1.3 The header comment of `build.yml` (`:1-4`): a glibc executable for `aarch64-unknown-linux-gnu` built natively on a hosted arm64 runner in the Debian 12 image of the toolchain, ADR 0007, change `glibc-build`.

## 2. The checks (`deny.toml`, `about.toml`, `.github/workflows/ci.yml`, `CONTRIBUTING.md`, `THIRD-PARTY-LICENSES.md`)

- [x] 2.1 `deny.toml` `targets`: `aarch64-unknown-linux-gnu` instead of `aarch64-unknown-linux-musl` (design D4); verify `cargo deny --locked check licenses sources bans` passes and `cargo tree --locked -p intg-androidtv --target aarch64-unknown-linux-gnu -i ring` (also `openssl-sys`, `native-tls`) finds nothing.
- [ ] 2.2 `about.toml` (`targets` and the command in the comment), the licence step of `ci.yml` and the command in `CONTRIBUTING.md`: `--target aarch64-unknown-linux-gnu`. Regenerate `THIRD-PARTY-LICENSES.md` with `cargo about generate --locked --target aarch64-unknown-linux-gnu -m crates/intg-androidtv/Cargo.toml -o THIRD-PARTY-LICENSES.md about.hbs`; it is expected unchanged (design CSA). Verify the licence step of CI passes on the pull request; if the file changes, commit it and explain the difference in the pull request.
- [x] 2.3 `git grep -n musl -- ':!openspec/changes/archive'` finds only history: ADR 0006 (spike S3), ADR 0007 (the rejected alternative, S3 and its kept file name, also in `docs/adr/README.md`), `PLAN.md` (the spike S3 and the record of the decision), `research.md`, this change, and the checked tasks and decisions of other open changes (design CSA, D5).

## 3. Records (`CHANGELOG.md`, `openspec/changes/glibc-build/`)

Needs phases 1 and 2.

- [x] 3.1 `CHANGELOG.md` under `## Unreleased`, `### Fixed`: preview of the Rust rewrite, a TV can be entered in the advanced setup by its `.local` host name, and a TV the Python driver stored by such a name is connected after the upgrade; host names and the driver's internet requests are resolved by the Remote's system as for the released driver; the executable links the Remote's C library ([#314](https://github.com/unfoldedcircle/integration-androidtv/issues/314)).
- [ ] 3.2 Feed every deviation from this plan back into `design.md` (section Deviations), and the measurements of 4.1 into the CSA where they differ.

## 4. Verification

- [ ] 4.1 From the archive of the pull request's CI build: `file bin/driver`, the libraries needed (`readelf -d`), the highest `GLIBC_` symbol version (`objdump -T`), the sizes of the executable and the archive. Compare with the CSA (`GLIBC_2.34`; `libgcc_s.so.1`, `libm.so.6`, `libc.so.6`) and record them in the pull request.
- [ ] 4.2 Start that executable in an arm64 `debian:12-slim` container (glibc 2.36): it listens on the port of `UC_INTEGRATION_HTTP_PORT` and ends on SIGTERM with exit code 0. With nss-mdns and avahi as in the CSA: a TV stored as `tv-test.local` is resolved and the TCP connection reaches the second container.
- [ ] 4.3 `cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`, `tools/check-headers.sh`, `cargo deny --locked check licenses sources bans`, `python3 tools/openspec-version.py`, `npx --yes @fission-ai/openspec@2.4.1 validate --all --strict --no-interactive`. Verify all pass and report any failure verbatim.

## 5. Device checks

Run by a maintainer on a Remote with the archive of the implementing pull request or the first
pre-release that contains it, with the firmware version and `ldd --version` of the Remote noted in
the pull request; the log at `debug`. On a Remote 3, and on a Remote Two if one is at hand.

- [ ] 5.1 The archive installs as a custom integration and starts (also task 5.1 of the change `rust-workspace`).
- [ ] 5.2 A TV entered by its `.local` host name in the advanced setup is paired and connected. Note the time from "connecting" to the connection in the log.
- [ ] 5.3 With the option "Preview: App names and icons from the internet" on: an app that is not in the built-in list gets its name and icon from Google Play, and the artwork of played media (Google Cast or ADB) is shown.
- [ ] 5.4 The resident set of the driver (`VmRSS` in `/proc/<pid>/status`, or the Remote's process list) after a day with two TVs, against the musl build of `5a11967` under the same use. A difference that matters is a separate decision (design Non-Goals).

## Workflow follow-up

- Archive the change after the implementing pull request has merged, naming that pull request.
