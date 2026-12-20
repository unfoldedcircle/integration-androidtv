# ADR Review Manifest

## ADR Review Completed

- Date: 2026-12-20
- Reviewer: integration-androidtv maintainers (prepared by Claude)
- Change: reconnect-policy

## In-Force ADR Context Reviewed

No ADR is superseded; all ten are in force.

- docs/adr/0001-adopt-openspec.md - this change follows the workflow; ADR 0003 is amended in
  place before the first stable release (item 6); the open change `device-connection` is amended
  in place by the implementation (tasks 5.1); the change is archived after the merge.
- docs/adr/0002-rewrite-in-rust-on-the-uc-sdk.md - followed: a retry policy a driver can set is
  asked of the SDK (its change `retry-policy-settings`), and the implementation waits for it; no
  formula of the driver's own meanwhile (design "What the SDK does not provide").
- docs/adr/0003-one-sans-io-state-machine-owns-the-connections-of-a-tv.md - **amended in place**
  (2026-12-20, item 4 and its cost under Consequences): the machine applies the SDK's
  `RetryPolicy` built from the TV's initial delay, maximum delay and growth factor (500 ms, 5 s
  and 2 by default) instead of the library's default, and builds it anew when they change; the
  jitter, the stable uptime and the 50 ms floor stay the SDK's. The machine still owns the policy
  and has no I/O (design D1, D2).
- docs/adr/0004-an-own-passive-google-cast-client.md - not affected: the client still never
  reconnects; the machine re-opens Google Cast with the TV's delays.
- docs/adr/0005-the-protocol-client-is-a-workspace-crate-with-a-core-without-io.md - not affected.
- docs/adr/0006-aws-lc-rs-is-the-only-crypto-provider.md - not affected: no crate is added.
- docs/adr/0007-the-release-is-a-static-musl-executable-built-on-arm64.md - not affected.
- docs/adr/0008-a-rebuilt-python-library-is-a-crate-that-tracks-its-parent.md - not applicable.
- docs/adr/0009-the-device-task-sequences-the-key-presses-of-a-tv.md - not affected: the
  sequencer does not retry connections.
- docs/adr/0010-the-shield-service-is-an-optional-second-connection-in-its-own-crate.md - not
  affected: the SHIELD's app service is re-opened by the machine with the TV's delays, as before
  with the SDK's.

## Repository-Level ADRs Created

- None: the change amends ADR 0003 in place (ADR 0001 item 6). Per-TV options and where the
  policy is built are decisions of this change's design (D1 to D5).

## Notes

The formula of the delays, the jitter, the stable uptime and the 50 ms floor are the SDK's (its
change `retry-policy-settings`); the driver chooses the initial delay, the maximum delay and the
growth factor of each TV from the user's options (design D1, D3).
