# ADR 0008 — A rebuilt Python library is a crate that tracks its parent

|                |                                                                                     |
| -------------- | ----------------------------------------------------------------------------------- |
| **Status**     | Proposed                                                                            |
| **Supersedes** | — (none)                                                                            |
| **Date**       | 2026-12-16                                                                          |
| **Deciders**   | integration-androidtv maintainers                                                   |
| **Related**    | ADR 0004, ADR 0005; [migration plan](../specs/rust-migration/PLAN.md) M2, M6, M7    |

## Context

The Rust driver rebuilds what the Python driver took from libraries:
- `androidtvremote2` (Apache-2.0, 0.3.3) becomes the protocol crate (ADR 0005);
- `pychromecast` (MIT, 14.1.1) becomes the Google Cast client (ADR 0004);
- the app lookup of M7 may rebuild part of `google-play-scraper` (MIT, 1.4.0).

These libraries keep changing after the migration. Their users, Home Assistant above all, find
device quirks and protocol corners that our test devices never show, and the fixes land in the
library. A rebuilt module that does not follow its parent loses those fixes silently.

Their tests also hold protocol knowledge that took years to collect. Writing our own tests from
scratch would rediscover it slowly.

## Decision

A module of the Rust driver that rebuilds a Python library (its **parent**) follows four rules.

1. **Its own crate in the workspace,** one per parent, without a dependency on the SDK or the
   driver.
2. **The parent is recorded.** A tracked manifest in the repository names, for each such crate:
   - the parent: package, repository, licence;
   - the version or commit the crate is synced to;
   - what was taken over from it, such as protocol definitions and tests;
   - what the crate deliberately does differently, with the disposition or ADR that decided it.
3. **New parent versions are noticed and checked.**
   - **A CI check** compares each synced version with the latest release of the parent and fails
     when a newer one exists, as the OpenSpec version check does.
   - **An agent skill, tracked in the repository,** is run for a new version. It:
     - reads the parent's changelog and the diff between the synced and the new version
       (source, protocol definitions, tests);
     - sorts each change as a bug fix, a device quirk, a new feature, a protocol definition, or
       not relevant to us (for example Home Assistant glue);
     - checks whether our crate has the problem, with a failing test first where possible;
     - proposes for each relevant change an issue or an OpenSpec change;
     - updates the synced version in the manifest in a pull request.

     A maintainer reviews the result. The skill does not copy code without that review, and a
     port keeps the parent's attribution.
4. **The parent's tests are used where they are usable.** A test of the parent that checks
   behaviour on the wire, or a decision we share, is ported, and names its origin (file and test
   name). The sync then finds its counterpart. Tests of the parent's own API, its threading or
   its integration glue are not ported. The manifest lists which tests were ported and which were
   not, with the reason.

### Alternatives considered

- **Port once and diverge.** Rejected: field fixes of the parent would be found again only by our
  users' bug reports.
- **Watch the parent by hand.** Rejected: it is forgotten after the first busy release.
- **Mirror the parent's code closely, line by line.** Rejected: the crates are built differently
  (a core without I/O, ADR 0003 and 0005), and the specs decide behaviour, not the parent.

## Consequences

**Positive**

- Fixes found by the larger community of each parent reach the driver as reviewed changes.
- The ported tests carry their origin, so a reader knows which behaviour comes from the parent
  and which from our specs.

**Negative / costs**

- Work per parent release: a skill run and a review, even when the result is "nothing to do".
- The CI check's scheduled run only fires on the default branch, so on `rust` it runs on pull
  requests and by hand until the cutover.
- Where our specs decided against the parent's behaviour (a disposition "Fix"), the sync has to
  keep that difference rather than undo it. The manifest's list of deliberate differences is
  there for that.
