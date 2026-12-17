# Traceability

Evidence for the requirements this change modifies or adds. The Python driver is `main` at
`7a498bb`; `androidtvremote2` is 0.3.3 (tag `v0.3.3`, commit `f95bfb4`); the SDK is
`integration-rust-sdk` at `b4295f0`.

## connection-lifecycle

| Requirement | Evidence | Disposition |
|---|---|---|
| A short interruption does not make entities unavailable (MODIFIED) | SDK `supervisor.rs:288-300` (immediate only after a connection up for `STABLE_AFTER`, 30 s), SDK spec `connection-supervisor` "A lost connection is tried again with a growing delay"; Python: every loss makes the entities unavailable (`src/driver.py:173-182`), and the library reconnects after 0.1 s (`androidtv_remote.py:299`) | D-CL-5 (fix the SDK's way); this change adds the 30 s condition the SDK applies (ADR 0003 item 4, design D4) |
| A connection that ends soon counts as a failed attempt (ADDED) | SDK `supervisor.rs:291-300` (`failed + 1` when not stable, delay from the end of the connection); Python: no such rule, the library's delay restarts at 0.1 s after every successful reconnect (`androidtv_remote.py:299-308`) | New in the Rust driver (design D4) |
| Another device at the address is not a pairing problem (ADDED) | Python marks every `InvalidAuth` as an authentication error (`src/tv.py:535-538`, `:570-577`, `src/driver.py:184-194`); the certificate read it uses for the identifier (`src/tv.py:279-284`, `androidtv_remote.py:344-361`); #109 (identical boxes swap addresses) | New in the Rust driver (design D5); follows D-CL-9 |
| An address that was found is tried at once (ADDED) | Python takes the address and lets the running loop use it at its next attempt (`src/tv.py:657-672`, `:682-692`) | New in the Rust driver (design D6) |
| A TV without a usable identity is not connected (ADDED) | Python: a missing identity is generated anew before the connection (`src/tv.py:265`), which the TV then rejects as an authentication error (`src/tv.py:535-538`); the import of `device-store` reports such a TV as needing pairing (`Opened::Imported`, `without_identity`) | New in the Rust driver (design D3, D11, "Deviations found while implementing" item 2) |
| A TV without an address is searched at once (ADDED) | The stored record allows an empty address, "search by identifier" (design D11 item 1); Python: the address is a required member of a configured TV (`src/config.py:54`) and is connected to as it is | New in the Rust driver (design D6, "Deviations found while implementing" item 3) |
