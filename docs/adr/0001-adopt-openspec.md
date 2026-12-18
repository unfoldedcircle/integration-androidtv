# ADR 0001 — Adopt OpenSpec (`spec-driven-with-adr`) as the spec-driven workflow

|                |                                                                                    |
| -------------- | ---------------------------------------------------------------------------------- |
| **Status**     | Accepted                                                                           |
| **Supersedes** | — (none; replaces the `docs/specs/NNN` convention, which was not an ADR)           |
| **Date**       | 2026-12-15                                                                         |
| **Amended**    | 2026-12-18: item 6, ADRs are amended in place until the first stable release        |
| **Deciders**   | integration-androidtv maintainers                                                  |
| **Related**    | [docs/workflow.md](../workflow.md), [openspec/README.md](../../openspec/README.md) |

## Context

Since July 2026 features handed to coding agents were specified in numbered Markdown files under
`docs/specs/` (one so far, 001 on the connection lifecycle). That convention is local to this
repository: it has no tooling, no validation, and no separation between what the driver is
specified to do and the plan of one piece of work.

The driver is about to be rewritten in Rust ([ADR 0002](0002-rewrite-in-rust-on-the-uc-sdk.md)).
A rewrite needs the behaviour of the current driver written down independently of its code, so the
new implementation can be checked against it and every intended difference is visible.

integration-rust-sdk and remote-ui already plan their work with OpenSpec and the
`spec-driven-with-adr` schema, so maintainers and agents know the workflow.

## Decision

Adopt **OpenSpec** with the **`spec-driven-with-adr`** schema, set up as in integration-rust-sdk.

1. **Behaviour lives in `openspec/`.** A unit of work is a _change_,
   `openspec/changes/<kebab-slug>/`, with `proposal.md`, `specs/<capability>/spec.md`, `design.md`,
   `adr.md` and `tasks.md`. Once its pull request has merged, the change is archived, which merges
   its requirements into the living specs under `openspec/specs/`.
2. **The living specs describe the product, not an implementation.** They are written in terms a
   user, a Remote or a TV can observe, and hold for the Python and the Rust driver alike.
3. **The schema is a copy** of the one in integration-rust-sdk,
   `openspec/schemas/spec-driven-with-adr/`. It is not edited here; a new version is taken over
   from there.
4. **The CLI version is pinned** to the version integration-rust-sdk pins, 2.3.0 at adoption.
   Every command names it and a workflow checks that.
5. **Project conventions are in `openspec/config.yaml`**, which the CLI injects into every
   artifact.
6. **Durable decisions are ADRs** at `docs/adr/NNNN-kebab-title.md`. Until the first stable
   release of the rewrite, an accepted ADR is amended in place, with an `Amended` row in its
   header. After that release ADRs are immutable: a decision is revisited by a new ADR whose
   `Supersedes` field names the old one.
7. **`docs/specs/` is frozen.** Spec 001 stays as history; its invariants and failure modes are
   carried into the living `connection-lifecycle` spec. No new numbered specs are added.

Alternatives considered:

- **Keep the `docs/specs/NNN` convention.** Rejected: one document mixes behaviour, design and
  tasks, nothing validates it, and it differs from the other repositories.
- **The built-in `spec-driven` schema.** Rejected: it has no ADR step, and the rewrite makes
  several decisions that must outlive the change that made them.
- **An own copy of the schema with local edits.** Rejected: two copies that drift apart. Project
  specifics go into `config.yaml`.

## Consequences

**Positive**

- One home for behaviour (`openspec/specs/`), one for work in flight (`openspec/changes/`), one
  for decisions (`docs/adr/`).
- The same workflow, schema and CLI version as integration-rust-sdk.
- The rewrite gets a baseline to be measured against, and `openspec validate --strict` checks the
  structure in CI.

**Negative / costs**

- Authoring needs Node 22.20 or newer and the OpenSpec CLI. Reading needs nothing.
- Each developer installs the skills for their own coding agent
  (`openspec init --tools <tool>`); they are not tracked.
- The schema copy and the pinned version follow integration-rust-sdk by hand.
- Five artifacts are more than a trivial fix needs. A trivial fix needs no change, and a small
  change keeps `design.md` and `adr.md` short.
