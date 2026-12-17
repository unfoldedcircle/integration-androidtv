# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-17
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: app-metadata (M7)

## In-Force ADR Context Reviewed

No ADR is superseded; all nine are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; it is archived after the
  implementation is merged.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - one lookup service task, reached by a bounded
  channel and a `watch`, no shared map behind a lock (design D6); the SDK's artwork is used as it
  is, and image sizes are asked of the SDK (integration-rust-sdk#180), not rewritten in the
  driver; the page request, which the SDK does not cover, was decided by the maintainers on
  2026-12-17, not worked around (design "What the SDK does not provide").
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - applied: the reducer
  of the TV's reports stays the pure part of the device task (item 6) and gains only the package,
  its kind and how its name was found; what the internet adds is merged by a second pure function
  in M3c's updater, so the device task receives nothing from the internet (design D8). Not
  reopened.
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected; the Cast media image (M6b)
  wins over the app icon (design D8).
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - applied and checked: `artwork-download`
  and the driver's `reqwest` use `rustls-no-provider` and the process default the driver installs;
  the built graph for the Remote has no `ring`, OpenSSL or `native-tls` (`cargo deny` bans pass,
  measured 2026-12-17; design CSA, D10).
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - checked: the static
  musl build works with the features; the executable grows from 8.33 MB to 10.89 MB (design CSA);
  enabled by the maintainers' decision of 2026-12-17.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable:
  `google-play-scraper` is not rebuilt; the driver reads the page's structured data in its own
  way (design D5), and there is no parent to track.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected.

## Repository-Level ADRs Created

- None: no major durable architectural decisions were introduced by this change.

## Notes

Spike S6 was answered by the SDK's artwork (SDK ADR 0011) without an ADR of this repository
(PLAN.md, D-AM-7); M7 applies it. Considered and not recorded as an ADR: the source of the
lookup (the store page's structured data, design D5) and the kept names (design D7). Both are
tactical, bound to the one optional feature, and replaceable without touching another change.
