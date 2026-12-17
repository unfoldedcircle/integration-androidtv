---
name: parent-sync
description: Checks a new release of the Python library a crate of this workspace rebuilds (its parent, ADR 0008), for example androidtvremote2 for crates/androidtv-remote or PyChromecast for crates/google-cast. Use when tools/parent-version.py --latest or the "Parent version" workflow reports a newer release, or when asked to sync a crate with its parent. Reads the changelog and the diff, sorts every change, checks our crate, proposes issues or OpenSpec changes and updates the synced version. Copies no code.
---

# Sync a crate with a new release of its parent

A crate that rebuilds a Python library records that library, its **parent**, in
`[package.metadata.parent]` of its `Cargo.toml` and in its `PARENT.md`
([ADR 0008](../../../docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md)).
This skill checks what a new release of the parent means for the crate. A maintainer reviews the
result; nothing in it is merged without that review.

**Input:** the crate (or the parent) and the new version. Without a version, take the one
`python3 tools/parent-version.py --latest` reports.

**Output:** a sorted change list with a proposal per relevant change (step 5), and a pull request
that updates the synced version (step 7). A run that finds nothing to do still produces both.

## Rules

- **Never copy code of the parent without review.** A fix is written anew for our crate, against
  our specs and our design (a core without I/O, ADR 0003 and 0005), and reviewed like any change.
- **Keep the attribution.** A ported test carries the doc comment
  `/// Ported from <package> <version>, tests/<file>::<test>`; a file taken over unchanged (such
  as the protocol definitions) keeps its origin in a NOTICE next to it (`proto/NOTICE.md`). The
  parent's licence is named in `PARENT.md`.
- **Respect the deliberate differences** listed in `PARENT.md`. A change of the parent that
  touches one of them is recorded, not adopted; undoing a difference needs a new decision (an
  OpenSpec change, or an ADR that supersedes the one named).
- **The specs decide behaviour, not the parent.** The parent tells where to look.
- No clone or copy of the parent in the repository (no forked libraries); work in a temporary
  directory outside it.

## Steps

### 1. Read the record

- `crates/<crate>/Cargo.toml`, `[package.metadata.parent]`: package, index, repository, licence,
  the synced `version` and `commit`.
- `crates/<crate>/PARENT.md`: what was taken over, the ported and the not ported tests with their
  reasons, the deliberate differences.
- Run `python3 tools/parent-version.py` and note what it reports before you change anything.

### 2. Get both versions of the parent

```shell
git clone <repository> "$TMPDIR/parent"
git -C "$TMPDIR/parent" rev-parse "v<synced>^{commit}" "v<new>^{commit}"
```

- The synced tag must resolve to the recorded `commit`; if it does not, stop and report it.
- The tag naming differs between parents (`v0.3.3`, `0.3.3`); if there is no tag, compare the
  sdists from the index (`https://pypi.org/pypi/<package>/<version>/json`).

### 3. Read the changelog

- The release notes (`gh release view v<new> -R <owner>/<repo>`, and every release in between),
  a `CHANGELOG` file if the parent has one, and `git log --oneline v<synced>..v<new>`.
- Note the issue or pull request each entry refers to; it often names the devices affected.

### 4. Read the diff

```shell
git -C "$TMPDIR/parent" diff --stat v<synced> v<new>
git -C "$TMPDIR/parent" diff v<synced> v<new> -- src/        # source
git -C "$TMPDIR/parent" diff v<synced> v<new> -- '*.proto'   # protocol definitions
git -C "$TMPDIR/parent" diff v<synced> v<new> -- tests/      # tests
git -C "$TMPDIR/parent" diff v<synced> v<new> -- tests/ | grep -E '^[+-](async )?def test_'
```

Read every hunk of the source, the protocol definitions and the tests. A changelog entry without a
hunk, or a hunk without an entry, is worth a second look.

### 5. Sort each change

Give every change exactly one category:

| Category | Meaning |
|---|---|
| **Bug fix** | The parent behaved wrongly on the wire or in its state; our crate may share the defect. |
| **Device quirk** | A device behaves differently from the others and the parent adapts to it. |
| **Feature** | New behaviour or a new message the parent supports. |
| **Protocol definition** | A change to the `.proto` files or to constants of the protocol (feature bits, sizes, fixed values). |
| **Not relevant** | Nothing our crate rebuilds: the parent's API facade, Python or asyncio glue, Home Assistant glue, packaging, CI, documentation, the demo. |

For every change that is not "not relevant", record:

- **Our counterpart:** the spec requirement, the design decision or the module of the crate that
  covers the same behaviour, or "none". Name a deliberate difference of `PARENT.md` if it applies.
- **Does our crate have the problem or lack the behaviour?** Check it with a **failing test first**
  where possible: write the test against our core or the simulated TV and run `cargo test --locked
  -p <crate>`. A test that passes shows the crate already behaves as intended; keep it as a
  candidate for porting. A test that fails is the start of the fix. Where no test is possible (a
  device quirk without a simulated device), say why and what device check would show it.
- **Proposal:** for each relevant change, an **issue** (a defect of our crate with a small fix)
  or an **OpenSpec change** (new or changed behaviour, or a protocol definition; see
  `docs/workflow.md`), drafted with the parent's commit and changelog entry, the category, the
  evidence of the test, and the spec or design it touches. A change the crate does not rebuild yet
  (a deferred disposition) gets a note on that disposition instead.

Present the result as one table, sorted by category, then by file:

| Change (parent commit, file) | Category | Our counterpart | Our crate | Proposal |
|---|---|---|---|---|

### 6. Sort the parent's tests

For each test the release adds, renames or removes, decide as ADR 0008 item 4 says: a test that
checks behaviour on the wire or a decision we share is **ported**; a test of the parent's own API,
its threading or its glue is **not ported**, with the reason. A ported test is written anew in
Rust and carries the doc comment of the rules. A renamed test of the parent renames the doc comment
of its port.

### 7. Update the synced version in a pull request

Only after the maintainer has reviewed the change list of step 5:

- `[package.metadata.parent]` in `crates/<crate>/Cargo.toml`: `version` and `commit` of the new
  release.
- `crates/<crate>/PARENT.md`: the synced version and commit, the tables of ported and not ported
  tests (step 6), the deliberate differences if a decision changed them.
- The doc comment `Ported from <package> <synced>, …` of every ported test becomes
  `Ported from <package> <new>, …` once the test was checked against the new version.
- `python3 tools/parent-version.py` passes, and `python3 tools/parent-version.py --latest` reports
  the new version as the latest.
- The pull request lists the change list of step 5 and links the issues and OpenSpec changes it
  proposed. Fixes go in their own pull requests, through their issue or change, not in this one.
