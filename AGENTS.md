# Repository Guidelines for Agents

Project-specific guidance for AI agents and human developers working on the Android TV
integration driver for the Unfolded Circle Remote Two/3.
Also read [README.md](README.md) and [CONTRIBUTING.md](CONTRIBUTING.md).

## State of the project

The driver is being rewritten from Python to Rust
([ADR 0002](docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md),
[migration plan](docs/specs/rust-migration/PLAN.md)).

- **`main`** is the released Python driver (`src/`, Python 3.11). It gets bug fixes and, at most, small additions.
- **`rust`** is the long-lived branch of the Rust driver. Specs (`openspec/`), ADRs (`docs/adr/`) and the migration plan live here; they reach `main` at the cutover.
- The specs state how the Rust driver behaves, not how the Python driver is built: where the Python driver has a defect, the spec states the intended behaviour.

## Rules & Boundaries

### Always

- Keep changes small, focused, and traceable to a single feature, bug, or explicit request.
- Match the existing code style of the language you are working in.
- Run the formatting checks and unit tests before opening a pull request
  ([CONTRIBUTING.md](CONTRIBUTING.md)).
- Add the MPL-2.0 copyright header to every new source file.

### Ask First

- New dependencies. Name the license.
- Large refactors and cross-cutting changes.
- Anything the SDK does not support: ask, do not work around it.

### Never

- Dependencies with a license that is incompatible with shipping on the Remote (GPL and similar).
- Forked libraries in the tree.
- Edit an accepted ADR after the first stable release of the rewrite; from then on supersede it
  with a new one. Until that release an ADR is amended in place (docs/adr/README.md).
- Session links or session IDs of a coding agent in commit messages, pull requests or comments.
  This is a public repository.
- Secrets in logs: pairing PINs, private keys, certificates, values of setup fields.

## Specification workflow

Non-trivial work is planned as an **OpenSpec change** under
[`openspec/changes/<slug>/`](openspec/README.md) before it is implemented. Read
[docs/workflow.md](docs/workflow.md) before creating one.

- **Implementing a change:** read its `proposal.md`, `design.md`, `specs/**/spec.md`, `adr.md` and
  `tasks.md` in full first, and the ADRs in [docs/adr/](docs/adr/README.md). Work through `tasks.md`
  in order and do not exceed its scope. Re-verify every `file:line` reference in `design.md`
  against the current source.
- **Blocked?** If an Open Question in `design.md` blocks you, or an approval a task needs is
  missing, stop and surface it. Fix the change's artifacts in the same pull request instead of
  coding around them.
- **Do not archive a change in its implementation pull request.** Archiving happens after the
  merge: it merges the requirements into the living specs under `openspec/specs/`.
- **Durable decisions** become ADRs in [docs/adr/](docs/adr/README.md): amended in place until the
  first stable release of the rewrite, immutable after it. Anything
  narrower belongs in the change's `design.md`.
- **Authoring needs Node 22.20+** and the pinned CLI (`npx @fission-ai/openspec@2.3.0`). The
  OpenSpec skills for a coding agent are installed per developer
  (`npx @fission-ai/openspec@2.3.0 init --tools <tool> --scope project`) and are not tracked.

`openspec/config.yaml` carries the project's conventions and the CLI injects them into every
artifact.

## Rebuilt libraries

A crate that rebuilds a Python library tracks it as its parent
([ADR 0008](docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md)):
`[package.metadata.parent]` in its `Cargo.toml` and its `PARENT.md` record the synced version,
the ported tests and the deliberate differences. `python3 tools/parent-version.py` checks the
record; `--latest` reports a newer release of the parent.

- **A new release of a parent** is checked with the tracked skill
  [`.agents/skills/parent-sync/`](.agents/skills/parent-sync/SKILL.md). It copies no code; a
  maintainer reviews its result.
- **A test ported from a parent** is written anew and carries the doc comment
  `/// Ported from <package> <version>, tests/<file>::<test>`.

## Commits and releases

- Conventional Commits; the changelog of a release is generated from them.
- `CHANGELOG.md` gets an entry under `## Unreleased` for every user-visible change
  (Keep a Changelog).
- The version in `driver.json` must match the git tag of a release.
