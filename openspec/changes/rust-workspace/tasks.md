# Tasks

Phases 1 to 3 change different files and can run in parallel; phase 4 needs 1 to 3; phase 5 needs
4. Every task is verified by the command or check it names. The verification lines of the project
context (`cargo fmt --all -- --check`, `cargo clippy --locked --all-targets -- -D warnings`,
`cargo test --locked`, `cargo deny check licenses sources bans`) pass at the end of every phase.

## 1. Workspace

- [x] 1.1 Add `[workspace.dependencies]` for the shared crates, switch the member crates to `workspace = true`, and verify that `cargo build --locked --workspace` and `cargo test --locked` pass with an unchanged set of versions in `Cargo.lock` (apart from removed duplicates).
- [x] 1.2 Set the release profile (`lto = true`, `codegen-units = 1`, `strip = true`), add `clippy::all = "deny"` to the workspace lints, and add `.cargo/config.toml` with `target-cpu=cortex-a55` for `aarch64-unknown-linux-musl` only; verify `cargo clippy --locked --all-targets -- -D warnings` passes and `cargo build -v` for the host passes no `target-cpu`.
- [x] 1.3 Add `tools/check-headers.sh` (design D8) and verify it passes on the tree and fails on a test file without the header.

## 2. Driver crate

- [x] 2.1 Create `crates/intg-androidtv` (design D1) with the SDK pinned to `b4295f0c479d89918156b121813476bee5e4d033`, the provider install, logging, the stop signal and the metadata from `driver.json`; verify `cargo run -p intg-androidtv` starts locally and answers a WebSocket connection.
- [x] 2.2 Add the build script that passes the build version to the code (design D2, D4); verify with a unit test that the presented version is `CARGO_PKG_VERSION` without `UC_VERSION`, and `UC_VERSION` when it is set.
- [x] 2.3 Set `driver.json` `version` to `0.0.0` (design D2) and add a unit test that loads the real `driver.json` through `DriverMetadata::from_json`; a field the SDK refuses is raised with the SDK, not changed in meaning.
- [x] 2.4 Add a test with the SDK's `RemoteSimulator` that `get_driver_version` and `get_driver_metadata` return the build version and the metadata of `driver.json`; verify with `cargo test --locked -p intg-androidtv`.

## 3. Dependency and licence checks

- [x] 3.1 Add `deny.toml` (design D6): allowed licences from `cargo deny list`, the two git sources, the bans of ADR 0006; verify `cargo deny check licenses sources bans` passes, and fails when `ring` is enabled through a feature in a scratch change.
- [x] 3.2 Add `about.toml` and its template (design D7), generate `THIRD-PARTY-LICENSES.md` for the driver crate on `aarch64-unknown-linux-musl`, and verify it lists `ucr-integration`, `tokio` and `aws-lc-rs` with their licences.
- [x] 3.3 Document in `CONTRIBUTING.md` how to regenerate the licence list and what to do when `cargo deny` refuses a licence; verify the commands run as written.

## 4. Packaging and workflows

- [x] 4.1 Add `tools/package.sh` (design D5): archive layout, rewritten `driver.json` (`androidtv_rs`, `Android TV (Rust preview)`, version, release date), `version.txt`, `THIRD-PARTY-LICENSES.md`, the hash file, the 20-character check; verify by building locally in `rust:1.99.1-alpine` and reading back the archive's `driver.json` and file list.
- [x] 4.2 Add `.github/workflows/ci.yml` (design D9) and remove the check job from `atv-probe.yml`; verify the pull request runs every check green and `atv-probe` still builds.
- [x] 4.3 Add `.github/workflows/build.yml` (design D9) with the version derivation of design D4; verify the pull request's run uploads `uc-intg-androidtv-<version>-aarch64.tar.gz` with a version that names the commit.
- [x] 4.4 Add the tag path of `build.yml` (tag check against `Cargo.toml`, pre-release with archive and hash file); verify the tag check with `tools/test-build-version.sh` (matching and non-matching tags in a throwaway repository), the workflow with `actionlint`, and the release steps (hash check, refused release tag) against an archive of `tools/package.sh`; pull requests and pushes build as before.
- [ ] 4.5 Run of the tag path on GitHub, by the maintainers: the first tag `v0.20.0-alpha.1` (or a dry run on a fork) creates a pre-release with the archive and `uc-intg-androidtv.hash`, not marked "Latest"; a tag that differs from `Cargo.toml` fails the run.

## 5. Device check and records

- [ ] 5.1 Device check by a maintainer, on a Remote 3 and a Remote Two: install the archive of the pull request; it starts, is listed as `Android TV (Rust preview)` with the build version next to the Python driver, the log export shows its start lines; note the memory from the Remote's process list in the pull request.
- [x] 5.2 `CHANGELOG.md`: an entry under "Unreleased" for the preview archive of the Rust driver.
- [x] 5.3 Feed every deviation found while implementing back into `design.md` and, where behaviour changed, into the spec delta, in the same pull request; verify `npx @fission-ai/openspec@2.3.0 validate --changes --strict` passes.

## Workflow follow-up

- Merge the implementation pull request after review and the device check.
- Archive the change (`openspec archive rust-workspace`) in its own pull request after that merge, naming the implementation pull request.
- Tag `v0.20.0-alpha.1` only when the maintainers ask for a pre-release.
